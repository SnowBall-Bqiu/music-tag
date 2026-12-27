//! Compose real, independently matched records, retaining provenance per field.
//! This module only produces a preview; the existing save transaction owns writes.
//! v1 had separate Seq/Enabled source lists for text, lyrics and pictures. The new
//! preference map makes the same fallback rule explicit for each supported field.

use crate::error::{Error, Result};
use music_tag_providers::SearchResult;
use music_tag_taglib::Picture;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashSet},
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

pub const FIELDS: [&str; 10] = [
    "TITLE",
    "ARTIST",
    "ALBUM",
    "DATE",
    "TRACKNUMBER",
    "DISCNUMBER",
    "GENRE",
    "COMMENT",
    "LYRICS",
    "COVER",
];
pub type Priority = BTreeMap<String, Vec<String>>;
pub type Tags = BTreeMap<String, Vec<String>>;

#[derive(Clone, Debug, Deserialize)]
#[serde(default)]
pub struct MergeOptions {
    pub query: String,
    pub existing: Tags,
    pub has_cover: bool,
    pub mode: String,
    pub selected: Vec<SearchResult>,
    pub providers: Vec<String>,
    pub priority: Option<Priority>,
    pub include_lyrics: bool,
    pub include_cover: bool,
    /// Batch matching can expand a confirmed anchor with independently matched
    /// candidates. The manual UI defaults to the explicitly selected records.
    pub expand_selected: bool,
    pub lyric_translation_mode: Option<String>,
    pub lyric_cleanup: Option<crate::lyrics::DownloadCleanup>,
}
impl Default for MergeOptions {
    fn default() -> Self {
        Self {
            query: String::new(),
            existing: Tags::new(),
            has_cover: false,
            mode: "fill_empty".into(),
            selected: vec![],
            providers: vec![],
            priority: None,
            include_lyrics: true,
            include_cover: true,
            expand_selected: false,
            lyric_translation_mode: None,
            lyric_cleanup: None,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FieldSource {
    pub provider: String,
    pub id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}
impl From<&SearchResult> for FieldSource {
    fn from(value: &SearchResult) -> Self {
        Self {
            provider: value.provider.clone(),
            id: value.id.clone(),
            title: value.title.clone(),
            url: value.url.clone(),
        }
    }
}
#[derive(Clone, Debug, Serialize)]
pub struct CandidateAssessment {
    pub candidate: SearchResult,
    pub score: f64,
    pub accepted: bool,
    pub reason: String,
    pub reason_code: String,
}
#[derive(Default, Debug, Serialize)]
pub struct MergeOutput {
    pub updates: Tags,
    pub field_sources: BTreeMap<String, FieldSource>,
    pub pictures: Option<Vec<Picture>>,
    pub cover_url: Option<String>,
    pub warnings: Vec<String>,
    pub candidates: Vec<CandidateAssessment>,
    pub selected: Vec<SearchResult>,
    pub query: String,
    pub cancelled: bool,
}

/// Settings validation is shared with settings_save; omitted fields inherit the
/// enabled provider order, while an explicitly empty list disables that field.
pub fn validate_preferences(settings: &Value) -> Result<()> {
    if let Some(value) = settings.get("source_field_priority") {
        let priority: Priority = serde_json::from_value(value.clone())
            .map_err(|_| Error::new("source_priority", "每字段来源必须是字段名到来源数组的对象"))?;
        validate_priority(&priority)?;
    }
    if let Some(mode) = settings.get("composition_mode") {
        validate_mode(mode.as_str().unwrap_or(""))?;
    }
    Ok(())
}
fn validate_mode(mode: &str) -> Result<()> {
    if matches!(mode, "fill_empty" | "overwrite") {
        Ok(())
    } else {
        Err(Error::new(
            "source_priority",
            "组合模式必须是 fill_empty 或 overwrite",
        ))
    }
}
fn validate_priority(priority: &Priority) -> Result<()> {
    let known = music_tag_providers::available_providers();
    for (field, providers) in priority {
        if !FIELDS.contains(&field.as_str()) {
            return Err(Error::new(
                "source_priority",
                format!("不支持独立来源的字段：{field}"),
            ));
        }
        if providers.len() > known.len() {
            return Err(Error::new(
                "source_priority",
                format!("{field} 来源数量超过可用来源数量"),
            ));
        }
        let mut seen = HashSet::new();
        for provider in providers {
            if !known.iter().any(|info| &info.id == provider) || !seen.insert(provider) {
                return Err(Error::new(
                    "source_priority",
                    format!("{field} 含未知或重复来源：{provider}"),
                ));
            }
        }
    }
    Ok(())
}

pub async fn preview(root: &Path, options: MergeOptions, cancelled: &AtomicBool) -> Result<Value> {
    Ok(serde_json::to_value(
        compose(root, options, cancelled).await?,
    )?)
}

/// Returns one atomic preview. Cancellation clears all proposed edits, including
/// downloaded pictures, so a UI never applies a partially completed composition.
pub async fn compose(
    root: &Path,
    options: MergeOptions,
    cancelled: &AtomicBool,
) -> Result<MergeOutput> {
    match compose_inner(root, options, cancelled).await {
        Err(error) if error.code == "cancelled" => Ok(MergeOutput {
            cancelled: true,
            warnings: vec!["组合已取消，编辑区资料未更改。".into()],
            ..Default::default()
        }),
        result => result,
    }
}

async fn compose_inner(
    root: &Path,
    mut options: MergeOptions,
    cancelled: &AtomicBool,
) -> Result<MergeOutput> {
    check_cancelled(cancelled)?;
    validate_mode(&options.mode)?;
    if options.selected.len() > 8 || options.existing.len() > 128 {
        return Err(Error::new(
            "composition",
            "组合仅接受一个文件及每来源一个候选",
        ));
    }
    let settings = crate::settings::for_composition(root)?;
    let priority = match options.priority.take() {
        Some(priority) => priority,
        None => settings
            .get("source_field_priority")
            .cloned()
            .map(serde_json::from_value::<Priority>)
            .transpose()?
            .unwrap_or_default(),
    };
    validate_priority(&priority)?;
    if options.providers.is_empty() {
        options.providers = settings["providers"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect();
    }
    let known = music_tag_providers::available_providers();
    let mut seen = HashSet::new();
    if options.providers.is_empty()
        || options.providers.len() > 8
        || options
            .providers
            .iter()
            .any(|id| !known.iter().any(|info| &info.id == id) || !seen.insert(id))
    {
        return Err(Error::new("composition", "请选择有效且不重复的在线来源"));
    }
    let providers = options.providers.clone();
    let progress = crate::progress::Scope::new("source_merge_preview", Some(providers.len() + 2));
    let order = |field: &str| -> Vec<String> {
        priority
            .get(field)
            .unwrap_or(&providers)
            .iter()
            .filter(|id| providers.contains(id))
            .cloned()
            .collect()
    };
    let mut manual_providers = HashSet::new();
    for candidate in &options.selected {
        validate_candidate(candidate)?;
        if !providers.contains(&candidate.provider)
            || !manual_providers.insert(candidate.provider.clone())
        {
            return Err(Error::new(
                "composition",
                "人工候选必须来自已启用来源，每来源只能选择一首歌曲",
            ));
        }
    }
    let manual = !options.selected.is_empty();
    let reference = if let Some(candidate) = options.selected.first() {
        candidate.clone()
    } else {
        SearchResult {
            title: first(&options.existing, "TITLE"),
            artists: values(&options.existing, "ARTIST"),
            album: first(&options.existing, "ALBUM"),
            year: values(&options.existing, "DATE").into_iter().next(),
            track: values(&options.existing, "TRACKNUMBER").into_iter().next(),
            ..Default::default()
        }
    };
    let query = if options.query.trim().is_empty() {
        [
            &reference.title,
            &reference.artists.join(" "),
            &reference.album,
        ]
        .iter()
        .filter(|part| !part.trim().is_empty())
        .map(|v| v.as_str())
        .collect::<Vec<_>>()
        .join(" ")
    } else {
        options.query.trim().to_owned()
    };
    if query.chars().count() > 512 || query.contains('\0') {
        return Err(Error::new("composition", "搜索词不得超过512字符或含NUL"));
    }
    let mut output = MergeOutput {
        query: query.clone(),
        ..Default::default()
    };
    let overwrite = options.mode == "overwrite";
    let need_lyrics =
        options.include_lyrics && (overwrite || !has_value(&options.existing, "LYRICS"));
    let need_cover = options.include_cover && (overwrite || !options.has_cover);
    let query_providers: Vec<_> = providers
        .iter()
        .filter(|provider| {
            if manual && options.expand_selected && manual_providers.contains(provider.as_str()) {
                return false;
            }
            FIELDS.iter().any(|field| {
                let needed = match *field {
                    "LYRICS" => need_lyrics,
                    "COVER" => need_cover,
                    _ => overwrite || !has_value(&options.existing, field),
                };
                needed && order(field).contains(provider)
            })
        })
        .cloned()
        .collect();
    if query_providers.is_empty() && !manual {
        output
            .warnings
            .push("所选字段已有值或其来源已全部禁用，无需获取在线资料。".into());
        return Ok(output);
    }
    let mut pool = options.selected.clone();
    {
        let _search_item = progress.item("搜索同一歌曲候选");
        if (!manual || options.expand_selected) && !query_providers.is_empty() {
            if query.is_empty() {
                output
                    .warnings
                    .push("缺少搜索关键词，未组合在线资料。".into());
                return Ok(output);
            }
            crate::settings::require_online(root)?;
            let response = crate::cancellable(
                cancelled,
                crate::online_application::search(&query, &query_providers, &settings),
            )
            .await??;
            for error in response.errors {
                output.warnings.push(format!(
                    "{} 搜索失败，已有字段保留：{}",
                    error.provider, error.message
                ));
            }
            let mut ids: HashSet<_> = pool
                .iter()
                .map(|song| (song.provider.clone(), song.id.clone()))
                .collect();
            for song in response.results {
                if providers.contains(&song.provider)
                    && ids.insert((song.provider.clone(), song.id.clone()))
                {
                    pool.push(song);
                }
            }
        }
    }
    // An arbitrary query or title alone cannot prove a recording's identity.
    // It may display candidates, but requires a manual anchor before composing.
    let has_identity = !normalized(&reference.title).is_empty()
        && reference
            .artists
            .iter()
            .any(|artist| !normalized(artist).is_empty());
    let mut ranked: Vec<_> = pool
        .into_iter()
        .map(|song| (score(&reference, &song), song))
        .collect();
    ranked.sort_by(|(left, _), (right, _)| right.total_cmp(left));
    let anchor = if manual {
        Some(reference.clone())
    } else if has_identity {
        let mut selected = None;
        let mut anchor_order = order("TITLE");
        for provider in &providers {
            if !anchor_order.contains(provider) {
                anchor_order.push(provider.clone());
            }
        }
        for provider in anchor_order {
            if let Some((_, song)) = ranked.iter().find(|(_, song)| {
                song.provider == provider
                    && same_recording(&reference, song)
                    && reference_release_agrees(&reference, song)
            }) {
                selected = Some(song.clone());
                break;
            }
        }
        selected
    } else {
        None
    };
    let Some(anchor) = anchor else {
        output.candidates = ranked
            .into_iter()
            .map(|(score, candidate)| CandidateAssessment {
                candidate,
                score,
                accepted: false,
                reason_code: if !has_identity {
                    "missing_identity"
                } else {
                    "title_artist_mismatch"
                }
                .into(),
                reason: if !has_identity {
                    "缺少可核对的曲名/艺术家，请人工选定候选。"
                } else {
                    "曲名或艺术家未能严格一致，请人工核对。"
                }
                .into(),
            })
            .collect();
        output
            .warnings
            .push("未找到能确认同一歌曲的候选，所有已有资料保持不变。".into());
        return Ok(output);
    };
    let reference_album = normalized(&reference.album);
    let album_variants: HashSet<_> = ranked
        .iter()
        .filter(|(_, song)| song.provider == anchor.provider && same_recording(&anchor, song))
        .map(|(_, song)| normalized(&song.album))
        .filter(|album| !album.is_empty())
        .collect();
    let release_trusted = manual
        || (reference_release_agrees(&reference, &anchor)
            && known_reference_release_present(&reference, &anchor)
            && ((!reference_album.is_empty() && reference_album == normalized(&anchor.album))
                || (reference_album.is_empty() && album_variants.len() == 1)));
    if !release_trusted {
        output.warnings.push(
            "候选有多个或未明确的专辑版本，专辑/年份/音轨/封面保留已有值，请人工选择发行版本。"
                .into(),
        );
    }
    let mut chosen = BTreeMap::<String, SearchResult>::new();
    // A manually selected provider record always wins over another search hit
    // from that same provider. It still has to agree with the manual anchor.
    for song in &options.selected {
        if same_recording_or_id(&anchor, song) {
            chosen.insert(song.provider.clone(), song.clone());
        }
    }
    for (candidate_score, song) in ranked {
        let same = same_recording_or_id(&anchor, &song);
        let manual_conflict = options
            .selected
            .iter()
            .find(|item| item.provider == song.provider)
            .is_some_and(|item| item.id != song.id);
        let accepted = same && !manual_conflict;
        let reason = if manual_conflict {
            "同来源已人工选择其他记录，未采用此候选。"
        } else if !same {
            "曲名、艺术家或版本标识不一致，已隔离，不能与主候选组合。"
        } else if !release_matches(&anchor, &song, release_trusted) {
            "歌曲身份一致，发行版本不明确：仅允许标题/艺术家/歌词，专辑资料不混用。"
        } else {
            "曲名与艺术家一致，发行版本可核对。"
        };
        let reason_code = if manual_conflict {
            "provider_duplicate"
        } else if !same {
            "identity_mismatch"
        } else if !release_matches(&anchor, &song, release_trusted) {
            "release_ambiguous"
        } else {
            "verified_release"
        };
        if accepted {
            chosen
                .entry(song.provider.clone())
                .or_insert_with(|| song.clone());
        }
        output.candidates.push(CandidateAssessment {
            candidate: song,
            score: candidate_score,
            accepted,
            reason: reason.into(),
            reason_code: reason_code.into(),
        });
    }
    // Preserve the explicit anchor even when it has no artist credit (e.g.
    // VGMdb). Such a record cannot automatically establish cross-source identity.
    chosen.insert(anchor.provider.clone(), anchor.clone());
    for provider in &providers {
        let _provider_item = progress.item(provider);
        check_cancelled(cancelled)?;
        let Some(song) = chosen.get(provider) else {
            continue;
        };
        output.warnings.extend(song.warnings.clone());
    }
    let mut details_attempted = HashSet::<String>::new();
    let _compose_item = progress.item("组合字段与获取封面");
    for provider in &providers {
        let Some(song) = chosen.get_mut(provider) else {
            continue;
        };
        let can_fill = match provider.as_str() {
            "netease" => &["DISCNUMBER"][..],
            "qq" => &["DISCNUMBER", "GENRE", "COMMENT"][..],
            _ => &[][..],
        };
        if can_fill.iter().any(|field| {
            (overwrite || !has_value(&options.existing, field))
                && order(field).contains(provider)
                && field_values(song, field).is_empty()
        }) && details_attempted.insert(provider.clone())
        {
            enrich(
                root,
                song,
                need_lyrics,
                &settings,
                cancelled,
                &mut output.warnings,
            )
            .await?;
        }
    }
    if need_lyrics {
        let mode = options
            .lyric_translation_mode
            .as_deref()
            .or_else(|| settings["online_application_options"]["lyric_translation_mode"].as_str())
            .or_else(|| settings["lyric_translation_mode"].as_str())
            .unwrap_or("original");
        let connector = settings["lyric_translation_connector"]
            .as_str()
            .unwrap_or(" / ");
        let cleanup = match options.lyric_cleanup {
            Some(value) => value,
            None => settings["online_application_options"]
                .get("lyric_cleanup")
                .map(|value| serde_json::from_value(value.clone()))
                .transpose()?
                .unwrap_or_default(),
        };
        for provider in order("LYRICS") {
            let Some(song) = chosen.get_mut(&provider) else {
                continue;
            };
            let needs_text = song.lyrics.as_deref().unwrap_or("").trim().is_empty()
                || (mode != "original"
                    && song
                        .translated_lyrics
                        .as_deref()
                        .unwrap_or("")
                        .trim()
                        .is_empty());
            if needs_text
                && known
                    .iter()
                    .any(|info| info.id == provider && info.supports_lyrics)
                && details_attempted.insert(provider.clone())
            {
                enrich(root, song, true, &settings, cancelled, &mut output.warnings).await?;
            }
            // The general lyric editor permits a useful original-text fallback.
            // An online write must not present that fallback as a translation
            // and overwrite the user's existing lyrics with the wrong form.
            if mode != "original"
                && song
                    .translated_lyrics
                    .as_deref()
                    .unwrap_or("")
                    .trim()
                    .is_empty()
            {
                output.warnings.push(format!(
                    "{provider} 没有译文，未采用所选译文/双语模式；已有歌词保留。"
                ));
                continue;
            }
            match crate::lyrics::prepare_downloaded(
                song.lyrics.as_deref().unwrap_or(""),
                song.translated_lyrics.as_deref().unwrap_or(""),
                mode,
                connector,
                &cleanup,
            ) {
                Ok(text)
                    if !text.trim().is_empty()
                        && !text.contains('\0')
                        && text.len() <= 2_097_152 =>
                {
                    output.updates.insert("LYRICS".into(), vec![text]);
                    output
                        .field_sources
                        .insert("LYRICS".into(), FieldSource::from(&*song));
                    break;
                }
                Ok(text) if text.contains('\0') || text.len() > 2_097_152 => output
                    .warnings
                    .push(format!("{provider} 歌词包含无效字符或过大，已有歌词保留。")),
                Ok(_) => {}
                Err(error) => output
                    .warnings
                    .push(format!("{provider} 歌词未采用：{}", error.message)),
            }
        }
    }
    if need_cover {
        for provider in order("COVER") {
            let Some(song) = chosen.get_mut(&provider) else {
                continue;
            };
            if !release_matches(&anchor, song, release_trusted) {
                continue;
            }
            if song.cover_url.is_none()
                && !matches!(provider.as_str(), "musicbrainz" | "itunes")
                && details_attempted.insert(provider.clone())
            {
                enrich(
                    root,
                    song,
                    false,
                    &settings,
                    cancelled,
                    &mut output.warnings,
                )
                .await?;
            }
            if !release_matches(&anchor, song, release_trusted) {
                continue;
            }
            let Some(url) = song
                .cover_url
                .as_deref()
                .filter(|url| !url.trim().is_empty())
            else {
                continue;
            };
            crate::settings::require_online(root)?;
            let downloaded = crate::cancellable(cancelled, crate::covers::download(url)).await?;
            match downloaded.and_then(|picture| crate::covers::prepare_for_write(root, &picture)) {
                Ok(picture) => {
                    output.pictures = Some(vec![picture]);
                    output.cover_url = Some(url.to_owned());
                    output
                        .field_sources
                        .insert("COVER".into(), FieldSource::from(&*song));
                    break;
                }
                Err(error) if error.code == "download" => output
                    .warnings
                    .push(format!("{provider} 封面下载失败，尝试后续来源：{error}")),
                Err(error) => output.warnings.push(format!(
                    "{provider} 封面未采用，尝试后续来源：{}",
                    error.message
                )),
            }
        }
    }
    // Detail lookups made for needed lyrics/artwork may also fill missing text.
    // Evaluate text priorities afterwards so a newly available high-priority
    // value is not hidden by an earlier low-priority search-only value.
    for field in [
        "TITLE",
        "ARTIST",
        "ALBUM",
        "DATE",
        "TRACKNUMBER",
        "DISCNUMBER",
        "GENRE",
        "COMMENT",
    ] {
        if !overwrite && has_value(&options.existing, field) {
            continue;
        }
        for provider in order(field) {
            let Some(song) = chosen.get(&provider) else {
                continue;
            };
            if matches!(field, "ALBUM" | "DATE" | "TRACKNUMBER" | "DISCNUMBER")
                && !release_matches(&anchor, song, release_trusted)
            {
                continue;
            }
            let values = field_values(song, field);
            if !values.is_empty() {
                output.updates.insert(field.into(), values);
                output
                    .field_sources
                    .insert(field.into(), FieldSource::from(song));
                break;
            }
        }
    }
    output.selected = chosen.into_values().collect();
    for field in FIELDS {
        let wanted = match field {
            "LYRICS" => need_lyrics,
            "COVER" => need_cover,
            _ => overwrite || !has_value(&options.existing, field),
        };
        if wanted && !order(field).is_empty() && !output.field_sources.contains_key(field) {
            output
                .warnings
                .push(format!("{field} 没有可安全采用的资料，已有值保留。"));
        }
    }
    let mut seen = HashSet::new();
    output
        .warnings
        .retain(|message| seen.insert(message.clone()));
    check_cancelled(cancelled)?;
    Ok(output)
}

fn check_cancelled(cancelled: &AtomicBool) -> Result<()> {
    if cancelled.load(Ordering::Relaxed) {
        Err(Error::new("cancelled", "组合已取消"))
    } else {
        Ok(())
    }
}
async fn enrich(
    root: &Path,
    song: &mut SearchResult,
    include_lyrics: bool,
    settings: &Value,
    cancelled: &AtomicBool,
    warnings: &mut Vec<String>,
) -> Result<()> {
    crate::settings::require_online(root)?;
    match crate::cancellable(
        cancelled,
        music_tag_providers::fetch_details_with_credentials(
            &song.provider,
            &song.id,
            include_lyrics,
            settings["lastfm_api_key"].as_str(),
            settings["itunes_country"].as_str(),
        ),
    )
    .await?
    {
        Ok(details)
            if details.provider == song.provider
                && details.id == song.id
                && detail_agrees(song, &details) =>
        {
            merge_details(song, details);
            warnings.extend(song.warnings.clone());
        }
        Ok(_) => warnings.push(format!(
            "{} 详情与选定歌曲不符，已拒绝替换；保留搜索结果。",
            song.provider
        )),
        Err(error) => warnings.push(format!(
            "{} 详情不可用，保留搜索结果及已有字段：{error}",
            song.provider
        )),
    }
    Ok(())
}
fn validate_candidate(song: &SearchResult) -> Result<()> {
    if !music_tag_providers::available_providers()
        .iter()
        .any(|info| info.id == song.provider)
        || song.id.is_empty()
        || song.id.len() > 4096
        || song.id.contains('\0')
        || song.title.trim().is_empty()
        || song.title.len() > 16_384
        || song.artists.len() > 64
        || song
            .artists
            .iter()
            .any(|value| value.len() > 4096 || value.contains('\0'))
        || song.album.len() > 16_384
        || song.lyrics.as_ref().is_some_and(|v| v.len() > 2_097_152)
        || song
            .translated_lyrics
            .as_ref()
            .is_some_and(|v| v.len() > 2_097_152)
    {
        return Err(Error::new(
            "composition",
            "人工候选不是有效的来源歌曲记录或字段过大",
        ));
    }
    Ok(())
}
fn first(tags: &Tags, key: &str) -> String {
    values(tags, key).into_iter().next().unwrap_or_default()
}
fn values(tags: &Tags, key: &str) -> Vec<String> {
    tags.get(key)
        .into_iter()
        .flatten()
        .filter(|v| !v.trim().is_empty())
        .cloned()
        .collect()
}
fn has_value(tags: &Tags, key: &str) -> bool {
    tags.get(key)
        .is_some_and(|values| values.iter().any(|value| !value.trim().is_empty()))
}
fn normalized(text: &str) -> String {
    text.chars()
        .filter(|character| character.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}
fn same_recording(left: &SearchResult, right: &SearchResult) -> bool {
    let title = normalized(&left.title);
    let left_artists: HashSet<_> = left
        .artists
        .iter()
        .map(|artist| normalized(artist))
        .filter(|artist| !artist.is_empty())
        .collect();
    let right_artists: HashSet<_> = right
        .artists
        .iter()
        .map(|artist| normalized(artist))
        .filter(|artist| !artist.is_empty())
        .collect();
    !title.is_empty()
        && title == normalized(&right.title)
        && !left_artists.is_empty()
        && left_artists == right_artists
}
fn same_recording_or_id(left: &SearchResult, right: &SearchResult) -> bool {
    (!left.provider.is_empty()
        && left.provider == right.provider
        && !left.id.is_empty()
        && left.id == right.id)
        || same_recording(left, right)
}
fn detail_agrees(search: &SearchResult, details: &SearchResult) -> bool {
    normalized(&search.title) == normalized(&details.title)
        && (search.artists.is_empty()
            || details.artists.is_empty()
            || same_recording(search, details))
}
fn release_matches(anchor: &SearchResult, song: &SearchResult, trusted: bool) -> bool {
    if !trusted {
        return false;
    }
    if anchor.provider == song.provider && anchor.id == song.id {
        return true;
    }
    let album = normalized(&anchor.album);
    !album.is_empty()
        && album == normalized(&song.album)
        && optional_release_value_matches(anchor.year.as_deref(), song.year.as_deref(), false)
        && optional_release_value_matches(anchor.track.as_deref(), song.track.as_deref(), true)
        && optional_release_value_matches(anchor.disc.as_deref(), song.disc.as_deref(), true)
}
fn reference_release_agrees(reference: &SearchResult, song: &SearchResult) -> bool {
    let album = normalized(&reference.album);
    (album.is_empty() || album == normalized(&song.album))
        && optional_release_value_matches(reference.year.as_deref(), song.year.as_deref(), false)
        && optional_release_value_matches(reference.track.as_deref(), song.track.as_deref(), true)
        && optional_release_value_matches(reference.disc.as_deref(), song.disc.as_deref(), true)
}
fn known_reference_release_present(reference: &SearchResult, song: &SearchResult) -> bool {
    (reference
        .year
        .as_deref()
        .is_none_or(|v| v.trim().is_empty())
        || song.year.as_deref().is_some_and(|v| !v.trim().is_empty()))
        && (reference
            .track
            .as_deref()
            .is_none_or(|v| v.trim().is_empty())
            || song.track.as_deref().is_some_and(|v| !v.trim().is_empty()))
}
fn optional_release_value_matches(left: Option<&str>, right: Option<&str>, track: bool) -> bool {
    let normalize = |value: &str| {
        if track {
            value
                .split('/')
                .next()
                .and_then(|value| value.trim().parse::<u32>().ok())
                .map(|value| value.to_string())
                .unwrap_or_else(|| normalized(value))
        } else {
            let text = value.trim();
            let year = text
                .get(..4)
                .filter(|year| year.bytes().all(|byte| byte.is_ascii_digit()));
            if text.len() == 4
                || text
                    .as_bytes()
                    .get(4)
                    .is_some_and(|byte| matches!(byte, b'-' | b'/' | b' '))
            {
                year.map(str::to_owned).unwrap_or_else(|| normalized(text))
            } else {
                normalized(text)
            }
        }
    };
    match (left, right) {
        (Some(left), Some(right)) if !left.trim().is_empty() && !right.trim().is_empty() => {
            normalize(left) == normalize(right)
        }
        _ => true,
    }
}
fn score(reference: &SearchResult, candidate: &SearchResult) -> f64 {
    let artist = reference
        .artists
        .iter()
        .flat_map(|left| {
            candidate
                .artists
                .iter()
                .map(move |right| similarity(left, right))
        })
        .fold(0.0, f64::max);
    similarity(&reference.title, &candidate.title) * 0.70
        + artist * 0.25
        + similarity(&reference.album, &candidate.album) * 0.05
}
fn similarity(left: &str, right: &str) -> f64 {
    let left: Vec<_> = normalized(left).chars().take(256).collect();
    let right: Vec<_> = normalized(right).chars().take(256).collect();
    if left.is_empty() || right.is_empty() {
        return 0.0;
    }
    let mut previous: Vec<_> = (0..=right.len()).collect();
    for (i, a) in left.iter().enumerate() {
        let mut row = vec![i + 1; right.len() + 1];
        for (j, b) in right.iter().enumerate() {
            row[j + 1] = (row[j] + 1)
                .min(previous[j + 1] + 1)
                .min(previous[j] + usize::from(a != b));
        }
        previous = row;
    }
    1.0 - previous[right.len()] as f64 / left.len().max(right.len()) as f64
}
fn field_values(song: &SearchResult, field: &str) -> Vec<String> {
    let mut values = match field {
        "TITLE" => vec![song.title.clone()],
        "ARTIST" => song.artists.clone(),
        "ALBUM" => vec![song.album.clone()],
        "DATE" => song.year.clone().into_iter().collect(),
        "TRACKNUMBER" => song.track.clone().into_iter().collect(),
        "DISCNUMBER" => song.disc.clone().into_iter().collect(),
        "GENRE" => song.genre.clone().into_iter().collect(),
        "COMMENT" => song.comment.clone().into_iter().collect(),
        _ => vec![],
    };
    values.retain(|value| !value.trim().is_empty() && !value.contains('\0'));
    values
}
fn merge_details(search: &mut SearchResult, details: SearchResult) {
    if search.title.trim().is_empty() {
        search.title = details.title;
    }
    if search.artists.is_empty() {
        search.artists = details.artists;
    }
    // Search-selected edition remains authoritative: a detail endpoint may
    // describe a different release of the same recording (notably MusicBrainz).
    let same_album =
        search.album.trim().is_empty() || normalized(&search.album) == normalized(&details.album);
    if same_album {
        if search
            .url
            .as_deref()
            .is_none_or(|url| url.trim().is_empty())
        {
            search.url = details.url;
        }
        if search.album.trim().is_empty() {
            search.album = details.album;
        }
        if search.year.is_none() {
            search.year = details.year;
        }
        if search.track.is_none() {
            search.track = details.track;
        }
        if search.disc.is_none() {
            search.disc = details.disc;
        }
        if search.cover_url.is_none() {
            search.cover_url = details.cover_url;
        }
    }
    if search.genre.as_deref().unwrap_or("").trim().is_empty() {
        search.genre = details.genre;
    }
    if search.comment.as_deref().unwrap_or("").trim().is_empty() {
        search.comment = details.comment;
    }
    if search.lyrics.as_deref().unwrap_or("").trim().is_empty() {
        search.lyrics = details.lyrics;
    }
    if search
        .translated_lyrics
        .as_deref()
        .unwrap_or("")
        .trim()
        .is_empty()
    {
        search.translated_lyrics = details.translated_lyrics;
    }
    search.warnings.extend(details.warnings);
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn field_source_preserves_legacy_shape_and_prefers_the_selected_page() {
        let old = json!({"provider":"itunes","id":"3","title":"Fixture"});
        let origin: FieldSource = serde_json::from_value(old.clone()).unwrap();
        assert!(origin.url.is_none());
        assert_eq!(serde_json::to_value(origin).unwrap(), old);

        let mut search = SearchResult {
            provider: "itunes".into(),
            id: "3".into(),
            title: "Fixture".into(),
            album: "Edition".into(),
            ..Default::default()
        };
        let details = SearchResult {
            url: Some("https://music.apple.com/us/album/example/2?i=3".into()),
            ..search.clone()
        };
        merge_details(&mut search, details.clone());
        assert_eq!(FieldSource::from(&search).url, details.url);
        let selected = "https://music.apple.com/gb/album/example/2?i=3";
        search.url = Some(selected.into());
        merge_details(&mut search, details);
        assert_eq!(FieldSource::from(&search).url.as_deref(), Some(selected));
    }

    #[test]
    fn composition_reports_the_actual_source_of_each_field_after_fallback() {
        let anchor = SearchResult {
            provider: "musicbrainz".into(),
            id: "00000000-0000-4000-8000-000000000001".into(),
            title: "Fixture".into(),
            artists: vec!["Artist".into()],
            album: "Edition".into(),
            lyrics: Some("original without translation".into()),
            url: Some(
                "https://musicbrainz.org/recording/00000000-0000-4000-8000-000000000001".into(),
            ),
            ..Default::default()
        };
        let alternate = SearchResult {
            provider: "itunes".into(),
            id: "3".into(),
            url: Some("https://music.apple.com/us/album/example/2?i=3".into()),
            lyrics: Some("alternate original".into()),
            translated_lyrics: Some("alternate translation".into()),
            genre: Some("Sample genre".into()),
            ..anchor.clone()
        };
        // Both records are supplied by the caller. No remote lookup is needed.
        let options = MergeOptions {
            providers: vec![anchor.provider.clone(), alternate.provider.clone()],
            selected: vec![anchor.clone(), alternate.clone()],
            existing: Tags::from([("ARTIST".into(), vec!["Local".into()])]),
            include_cover: false,
            lyric_translation_mode: Some("translation".into()),
            ..Default::default()
        };
        let root = std::env::temp_dir().join(crate::unique_id());
        let result = tokio::runtime::Runtime::new()
            .unwrap()
            .block_on(preview(&root, options, &AtomicBool::new(false)))
            .unwrap();
        let fields = &result["field_sources"];
        assert_eq!(fields["TITLE"], json!(FieldSource::from(&anchor)));
        assert_eq!(fields["GENRE"], json!(FieldSource::from(&alternate)));
        assert_eq!(fields["LYRICS"], json!(FieldSource::from(&alternate)));
        assert!(fields.get("ARTIST").is_none());
        assert!(fields.get("COVER").is_none());
        assert_eq!(
            result["updates"]["LYRICS"],
            json!(["alternate translation"])
        );
        assert_eq!(result["updates"]["TITLE"], json!(["Fixture"]));
        assert!(result["updates"].get("COMMENT").is_none());
    }
}
