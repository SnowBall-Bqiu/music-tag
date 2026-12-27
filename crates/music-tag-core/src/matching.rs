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
    let settings = crate::settings::network(root)?;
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
                    let version = files::preview_version(Path::new(path))?;
                    let (mut matched, errors) =
                        preview_one(root, path, providers, settings, cancelled).await?;
                    if version != files::preview_version(Path::new(path))? {
                        return Err(Error::new(
                            "stale_preview",
                            "匹配期间文件已变化，请重新匹配",
                        ));
                    }
                    matched["source_version"] = json!(version);
                    matched["status"] = json!(if !matched["candidate"].is_null() {
                        "matched"
                    } else if errors.is_empty() {
                        "no_candidate"
                    } else {
                        "failed"
                    });
                    Ok(Some((matched, errors)))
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
            Err(error) if error.code == "local_only" => return Err(error),
            Err(error) => errors.push(json!({"path":path,"message":error.message})),
        }
    }
    let found = matches
        .iter()
        .filter(|row| !row["candidate"].is_null())
        .count();
    let unmatched = matches
        .iter()
        .filter(|row| row["status"] == "no_candidate")
        .count();
    Ok(
        json!({"matches":matches,"errors":errors,"matched":found,"no_candidate":unmatched,"cancelled":cancelled.load(Ordering::Relaxed)}),
    )
}

async fn preview_one(
    root: &Path,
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
            crate::settings::require_online(root)?;
            match crate::online_application::fetch_reference(&reference, settings, cancelled).await
            {
                Ok(candidate) => {
                    return Ok((
                        json!({"path":path,"query":query,"candidate":candidate,"score":1.0,
                            "reference":reference,"auto_select":compatible(&title,&album,audio.duration_ms,&candidate),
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
    crate::settings::require_online(root)?;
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
            let score = if compatible(&title, &album, audio.duration_ms, &candidate) {
                score
            } else {
                score.min(0.85)
            };
            (score, candidate)
        })
        .collect::<Vec<_>>();
    candidates.sort_by(|(a, _), (b, _)| b.total_cmp(a));
    let (score, candidate) = candidates
        .first()
        .map(|(score, candidate)| (*score, Some(candidate.clone())))
        .unwrap_or((0.0, None));
    let close = candidates
        .get(1)
        .is_some_and(|(second, _)| score - second < 0.04);
    let auto_select = score >= 0.90 && !close;
    Ok((
        json!({"path":path,"query":query,"candidate":candidate,"score":score,"auto_select":auto_select,"ambiguous":close,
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
    pub retry: Option<crate::exports::Retry>,
    pub path: String,
    pub source_version: Option<String>,
    pub reviewed: Option<crate::online_application::Reviewed>,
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
    let mut unique = std::collections::HashSet::new();
    for item in &matches {
        if !unique.insert(crate::store::path_key(&item.path)) {
            return Err(Error::new(
                "duplicate",
                "同一歌曲不能同时提交多个匹配结果，请保留一条",
            ));
        }
    }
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
    let mut interrupted = Vec::new();
    let operation_id = files::begin_batch_operation(root, "save")?;
    let progress = crate::progress::Scope::new("batch_apply", Some(matches.len()));
    for matched in matches {
        if cancelled.load(Ordering::Relaxed) {
            break;
        }
        let _item = progress.item(&matched.path);
        let mut file_policy = policy.clone();
        if matched.reviewed_lyrics.is_some()
            && let Some(lyrics) = file_policy
                .field_options
                .get_mut("LYRICS")
                .filter(|field| field.enabled)
        {
            lyrics.overwrite = true;
        }
        let mut warnings = Vec::<String>::new();
        let result = async {
            if let Some(retry) = matched.retry {
                if retry.path != matched.path {
                    return Err(Error::new("argument", "旁挂重试与原歌曲不匹配"));
                }
                return retry.apply(root, cancelled);
            }
            let path = Path::new(&matched.path);
            let version = files::preview_version(path)?;
            let frozen = matched.reviewed.is_some();
            if matched
                .source_version
                .as_deref()
                .is_some_and(|v| v != version)
                || (frozen && matched.source_version.is_none())
            {
                return Err(Error::new(
                    "stale_preview",
                    "匹配的原文件已变化，请重新匹配",
                ));
            }
            let merged = if let Some(review) = matched.reviewed {
                review.checked(
                    root,
                    &matched.path,
                    &version,
                    &matched.candidate,
                    policy,
                    matched.reviewed_lyrics.as_deref(),
                )?
            } else {
                let original = files::read(path)?;
                let stem = path.file_stem().and_then(|v| v.to_str());
                crate::online_application::prepare_reviewed(
                    root,
                    &original,
                    matched.candidate,
                    &file_policy,
                    stem,
                    matched.reviewed_lyrics.as_deref(),
                    cancelled,
                )
                .await?
            };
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
                intent: crate::files::SaveIntent {
                    prepared: frozen,
                    output_versions: merged.output_versions,
                    picture_mode: crate::files::PictureMode::ReplaceFront,
                    ..Default::default()
                },
                clear: false,
                id3v2_version: None,
                keep_modified_time: None,
            };
            if cancelled.load(Ordering::Relaxed) {
                return Err(Error::new("cancelled", "任务已取消"));
            }
            files::save_with_field_policy_in_versioned_operation(
                root,
                options,
                cancelled,
                &file_policy.fill_empty_fields(),
                file_policy.fill_empty_cover(),
                Some(&merged.exports),
                &operation_id,
                &version,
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
                interrupted.extend(
                    result["interrupted"]
                        .as_array()
                        .cloned()
                        .unwrap_or_default(),
                );
                uncertain.extend(result["uncertain"].as_array().cloned().unwrap_or_default());
            }
            Err(error) if error.code == "cancelled" => {
                interrupted
                    .push(json!({"path":matched.path,"code":"cancelled","phase":"preparing"}));
                break;
            }
            Err(error) => {
                failed.push(json!({"path":matched.path,"code":error.code,"message":error.message}))
            }
        }
    }
    // Keep every receipt if a mixed batch also committed local changes.
    if succeeded.is_empty()
        && uncertain.is_empty()
        && interrupted.is_empty()
        && !cancelled.load(Ordering::Relaxed)
        && !failed.is_empty()
        && failed.iter().all(|row| row["code"] == "local_only")
    {
        return Err(crate::settings::local_only_error());
    }
    Ok(
        json!({"operation_id":operation_id,"succeeded":succeeded,"failed":failed,"uncertain":uncertain,"interrupted":interrupted,"cancelled":cancelled.load(Ordering::Relaxed)}),
    )
}

fn compatible(title: &str, album: &str, duration_ms: u64, candidate: &SearchResult) -> bool {
    if !album.trim().is_empty()
        && !candidate.album.trim().is_empty()
        && normalized(album) != normalized(&candidate.album)
    {
        return false;
    }
    if duration_ms > 0
        && candidate
            .duration_ms
            .is_some_and(|n| n > 0 && n.abs_diff(duration_ms) > 5000_u64.max(duration_ms / 30))
    {
        return false;
    }
    let title = title.to_lowercase();
    let other = candidate.title.to_lowercase();
    ![
        "live",
        "现场",
        "remix",
        "混音",
        "伴奏",
        "instrumental",
        "acoustic",
        "remaster",
        "翻唱",
        "demo",
        "radio edit",
        "karaoke",
        "纯音乐",
    ]
    .iter()
    .any(|marker| title.contains(marker) != other.contains(marker))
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
