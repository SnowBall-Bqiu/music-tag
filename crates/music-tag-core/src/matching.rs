use crate::{
    error::{Error, Result},
    files,
};
use music_tag_providers::SearchResult;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    future::{Future, poll_fn},
    path::Path,
    pin::Pin,
    sync::atomic::{AtomicBool, Ordering},
    task::Poll,
};

pub async fn preview(
    root: &Path,
    paths: &[String],
    providers: &[String],
    network_concurrency: usize,
    cancelled: &AtomicBool,
) -> Result<Value> {
    let settings = crate::settings::read(root)?;
    let mut matches = Vec::new();
    let mut errors = Vec::new();
    let progress = crate::progress::Scope::new("batch_match", Some(paths.len()));
    let limit = music_tag_providers::create_network_limit(network_concurrency);
    let results = bounded_map(
        paths.iter().enumerate().collect(),
        network_concurrency,
        |(index, path)| {
            let limit = limit.clone();
            let settings = &settings;
            let progress = &progress;
            async move {
                let result = music_tag_providers::network_scope(limit, async {
                    if cancelled.load(Ordering::Relaxed) {
                        return Ok(None);
                    }
                    let _item = progress.item(path);
                    preview_one(path, providers, settings, cancelled)
                        .await
                        .map(Some)
                })
                .await;
                (index, path, result)
            }
        },
    )
    .await;
    let mut results = results;
    results.sort_by_key(|(index, _, _)| *index);
    for (_, path, result) in results {
        match result {
            Ok(Some((matched, item_errors))) => {
                matches.push(matched);
                errors.extend(item_errors);
            }
            Ok(None) => {}
            Err(error) if error.code == "cancelled" => {}
            Err(error) => errors.push(json!({"path":path,"message":error.message})),
        }
    }
    Ok(json!({"matches":matches,"errors":errors,"cancelled":cancelled.load(Ordering::Relaxed)}))
}

async fn preview_one(
    path: &str,
    providers: &[String],
    settings: &Value,
    cancelled: &AtomicBool,
) -> Result<(Value, Vec<Value>)> {
    let mut errors = Vec::new();
    let audio = match files::read_summary(Path::new(path)) {
        Ok(audio) => audio,
        Err(error) => return Err(error),
    };
    let tag = |key: &str| {
        audio
            .tags
            .get(key)
            .and_then(|v| v.first())
            .cloned()
            .unwrap_or_default()
    };
    let mut title = tag("TITLE");
    let mut artist = tag("ARTIST");
    if title.trim().is_empty() || settings["search_use_filename"].as_bool().unwrap_or(false) {
        artist.clear();
        let stem = Path::new(path)
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy();
        if let Some((left, right)) = stem.split_once(" - ") {
            artist = left.trim().into();
            title = right.trim().into();
        } else {
            title = stem.into_owned();
        }
    }
    let album = tag("ALBUM");
    let query = [
        title.as_str(),
        if settings["search_use_artist"].as_bool().unwrap_or(true) {
            &artist
        } else {
            ""
        },
        if settings["search_use_album"].as_bool().unwrap_or(true) {
            &album
        } else {
            ""
        },
    ]
    .into_iter()
    .filter(|v| !v.trim().is_empty())
    .collect::<Vec<_>>()
    .join(" ");
    match crate::online_application::reference_from_tags(&audio.tags) {
        Ok(Some(reference)) if providers.contains(&reference.provider) => {
            match crate::online_application::fetch_reference(&reference, settings, cancelled).await
            {
                Ok(candidate) => {
                    return Ok((
                        json!({"path":path,"query":query,"candidate":candidate,"score":1.0,
                            "reference":reference,
                            "alternatives":[{"score":1.0,"candidate":candidate}]}),
                        errors,
                    ));
                }
                Err(error) if error.code == "cancelled" => return Err(error),
                Err(error) => errors.push(
                    json!({"path":path,"provider":reference.provider,"message":error.message}),
                ),
            }
        }
        Err(error) => errors.push(json!({"path":path,"message":error.message})),
        _ => {}
    }
    let response = crate::cancellable(
        cancelled,
        crate::online_application::search(&query, providers, settings),
    )
    .await??;
    for error in response.errors {
        errors.push(json!({"path":path,"provider":error.provider,"message":error.message}));
    }
    let mut candidates = response
        .results
        .into_iter()
        .map(|candidate| {
            let title_score = similarity(&title, &candidate.title);
            let artist_score = if artist.is_empty() {
                title_score
            } else {
                candidate
                    .artists
                    .iter()
                    .map(|v| similarity(&artist, v))
                    .fold(0.0f64, f64::max)
            };
            // Without an artist, a matching title alone is too ambiguous to
            // automatically select. Album evidence can strengthen a match.
            let base = title_score * 0.70 + artist_score * 0.25;
            let score = if artist.is_empty() {
                title_score * 0.85
            } else if album.is_empty() {
                base / 0.95
            } else {
                base + similarity(&album, &candidate.album) * 0.05
            };
            (score, candidate)
        })
        .collect::<Vec<_>>();
    candidates.sort_by(|(a, _), (b, _)| b.total_cmp(a));
    let (score, candidate) = candidates
        .first()
        .map(|(score, candidate)| (*score, Some(candidate.clone())))
        .unwrap_or((0.0, None));
    Ok((
        json!({"path":path,"query":query,"candidate":candidate,"score":score,
            "alternatives":candidates.iter().take(5).map(|(score,candidate)|json!({"score":score,"candidate":candidate})).collect::<Vec<_>>() }),
        errors,
    ))
}

// A bounded set of borrowed futures avoids spawning untracked tasks and keeps
// one shared HTTP semaphore for every song/provider in the request.
async fn bounded_map<I, F, Fut, T>(items: Vec<I>, limit: usize, mut work: F) -> Vec<T>
where
    F: FnMut(I) -> Fut,
    Fut: Future<Output = T>,
{
    let mut queue = items.into_iter();
    let mut pending: Vec<Pin<Box<Fut>>> = Vec::new();
    let mut output = Vec::new();
    loop {
        while pending.len() < limit.clamp(1, 12) {
            let Some(item) = queue.next() else {
                break;
            };
            pending.push(Box::pin(work(item)));
        }
        if pending.is_empty() {
            break;
        }
        let completed = poll_fn(|context| {
            for index in 0..pending.len() {
                if let Poll::Ready(value) = pending[index].as_mut().poll(context) {
                    drop(pending.swap_remove(index));
                    return Poll::Ready(value);
                }
            }
            Poll::Pending
        })
        .await;
        output.push(completed);
    }
    output
}

#[derive(Deserialize)]
pub struct Match {
    pub path: String,
    pub candidate: SearchResult,
    #[serde(default)]
    pub reviewed_lyrics: Option<String>,
}

pub async fn apply(
    root: &Path,
    matches: Vec<Match>,
    options: crate::online_application::ApplicationOptions,
    cancelled: &AtomicBool,
) -> Result<Value> {
    options.validate()?;
    music_tag_providers::with_network_concurrency(
        options.network_concurrency,
        apply_inner(root, matches, &options, cancelled),
    )
    .await
}
async fn apply_inner(
    root: &Path,
    matches: Vec<Match>,
    policy: &crate::online_application::ApplicationOptions,
    cancelled: &AtomicBool,
) -> Result<Value> {
    let mut succeeded = Vec::new();
    let mut failed = Vec::new();
    let mut uncertain = Vec::new();
    let operation_id = files::begin_batch_operation(root, "save")?;
    let progress = crate::progress::Scope::new("batch_apply", Some(matches.len()));
    for matched in matches {
        if cancelled.load(Ordering::Relaxed) {
            break;
        }
        let _item = progress.item(&matched.path);
        let mut file_policy = policy.clone();
        if matched.reviewed_lyrics.is_some() {
            if let Some(lyrics) = file_policy
                .field_options
                .get_mut("LYRICS")
                .filter(|field| field.enabled)
            {
                lyrics.overwrite = true;
            }
        }
        let mut warnings = Vec::<String>::new();
        let result = async {
            let original = files::read(Path::new(&matched.path))?;
            let settings = crate::settings::read(root)?;
            let use_filename = settings["search_use_filename"].as_bool().unwrap_or(false)
                || original
                    .tags
                    .get("TITLE")
                    .is_none_or(|values| values.iter().all(|value| value.trim().is_empty()));
            let local_title = use_filename.then(|| {
                Path::new(&matched.path)
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned()
            });
            let merged = crate::online_application::prepare_reviewed(
                root,
                &original.tags,
                !original.pictures.is_empty(),
                matched.candidate,
                &file_policy,
                local_title.as_deref(),
                matched.reviewed_lyrics.as_deref(),
                cancelled,
            )
            .await?;
            if merged.cancelled {
                return Err(Error::new("cancelled", "任务已取消"));
            }
            warnings.extend(merged.warnings);
            let updates = merged
                .updates
                .into_iter()
                .map(|(key, values)| (key, Some(values)))
                .collect();
            let pictures = merged.pictures;
            let options = files::SaveOptions {
                paths: vec![matched.path.clone()],
                updates,
                pictures,
                clear: false,
                id3v2_version: None,
                keep_modified_time: None,
            };
            if cancelled.load(Ordering::Relaxed) {
                return Err(Error::new("cancelled", "任务已取消"));
            }
            files::save_with_field_policy_in_operation(
                root,
                options,
                cancelled,
                &file_policy.fill_empty_fields(),
                file_policy.fill_empty_cover(),
                Some(&merged.exports),
                &operation_id,
            )
        }
        .await;
        match result {
            Ok(result) => {
                let mut completed = result["succeeded"].as_array().cloned().unwrap_or_default();
                for item in &mut completed {
                    if !warnings.is_empty() {
                        let mut all = item["warnings"].as_array().cloned().unwrap_or_default();
                        all.extend(warnings.iter().map(|v| json!(v)));
                        item["warnings"] = json!(all);
                    }
                }
                succeeded.extend(completed);
                failed.extend(result["failed"].as_array().cloned().unwrap_or_default());
                uncertain.extend(result["uncertain"].as_array().cloned().unwrap_or_default());
            }
            Err(error) if error.code == "cancelled" => break,
            Err(error) => failed.push(json!({"path":matched.path,"message":error.message})),
        }
    }
    Ok(
        json!({"operation_id":operation_id,"succeeded":succeeded,"failed":failed,"uncertain":uncertain,"cancelled":cancelled.load(Ordering::Relaxed)}),
    )
}

fn normalized(value: &str) -> Vec<char> {
    value
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .take(256)
        .collect()
}
fn similarity(left: &str, right: &str) -> f64 {
    let left = normalized(left);
    let right = normalized(right);
    if left.is_empty() || right.is_empty() {
        return 0.0;
    }
    let mut previous: Vec<usize> = (0..=right.len()).collect();
    for (index, a) in left.iter().enumerate() {
        let mut current = vec![index + 1; right.len() + 1];
        for (j, b) in right.iter().enumerate() {
            current[j + 1] = (current[j] + 1)
                .min(previous[j + 1] + 1)
                .min(previous[j] + usize::from(a != b));
        }
        previous = current;
    }
    1.0 - previous[right.len()] as f64 / left.len().max(right.len()) as f64
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scoring_handles_unicode_and_mismatch() {
        assert_eq!(similarity("晴天", "晴天"), 1.0);
        assert!(similarity("晴天", "稻香") < 0.1);
        assert_eq!(similarity("Artist A", "artist-a"), 1.0);
    }
    #[test]
    fn song_work_is_bounded_by_one_batch_limit() {
        use std::sync::atomic::AtomicUsize;
        let active = AtomicUsize::new(0);
        let peak = AtomicUsize::new(0);
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let output = runtime.block_on(bounded_map((0..9).collect(), 3, |index| {
            let active = &active;
            let peak = &peak;
            async move {
                let current = active.fetch_add(1, Ordering::SeqCst) + 1;
                peak.fetch_max(current, Ordering::SeqCst);
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
                active.fetch_sub(1, Ordering::SeqCst);
                index
            }
        }));
        assert_eq!(output.len(), 9);
        assert_eq!(peak.load(Ordering::SeqCst), 3);
        assert_eq!(active.load(Ordering::SeqCst), 0);
    }
}
