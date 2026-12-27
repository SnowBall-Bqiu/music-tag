//! One field policy for manual online previews and automatic matching.
//! This module never writes audio or sidecars; files owns the final transaction.
use crate::{
    error::{Error, Result},
    source_composition::{self, MergeOptions, Priority, Tags},
};
use music_tag_providers::SearchResult;
use music_tag_taglib::Picture;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

pub const FIELDS: [&str; 10] = [
    "COVER",
    "LYRICS",
    "TITLE",
    "ARTIST",
    "ALBUM",
    "DATE",
    "TRACKNUMBER",
    "DISCNUMBER",
    "GENRE",
    "COMMENT",
];

fn search_limits(settings: &Value) -> Result<music_tag_providers::SearchLimits> {
    use music_tag_providers::{DEFAULT_SEARCH_LIMIT, MAX_SEARCH_LIMIT, SearchLimits};

    let parse = |key: &str, value: &Value| -> Result<usize> {
        value
            .as_u64()
            .filter(|limit| (1..=MAX_SEARCH_LIMIT as u64).contains(limit))
            .map(|limit| limit as usize)
            .ok_or_else(|| {
                Error::new(
                    "online_search_limit",
                    format!("{key} 必须为 1–{MAX_SEARCH_LIMIT} 的整数"),
                )
            })
    };
    let default = settings
        .get("online_search_limit")
        .map(|value| parse("online_search_limit", value))
        .transpose()?
        .unwrap_or(DEFAULT_SEARCH_LIMIT);
    let mut limits = SearchLimits {
        default,
        providers: BTreeMap::new(),
    };
    if let Some(value) = settings.get("online_provider_search_limits") {
        let values = value.as_object().ok_or_else(|| {
            Error::new(
                "online_search_limit",
                "各来源搜索数量须为在线来源到整数的设置",
            )
        })?;
        let known = music_tag_providers::available_providers();
        for (provider, value) in values {
            if !known.iter().any(|source| source.id == *provider) {
                return Err(Error::new(
                    "online_search_limit",
                    format!("未知的在线来源：{provider}"),
                ));
            }
            limits
                .providers
                .insert(provider.clone(), parse(provider, value)?);
        }
    }
    Ok(limits)
}

pub(crate) fn validate_search_limits(settings: &Value) -> Result<()> {
    search_limits(settings).map(|_| ())
}

pub(crate) async fn search(
    query: &str,
    providers: &[String],
    settings: &Value,
) -> Result<music_tag_providers::SearchResponse> {
    let limits = search_limits(settings)?;
    Ok(music_tag_providers::search_with_limits(
        query,
        providers,
        settings["lastfm_api_key"].as_str(),
        settings["itunes_country"].as_str(),
        &limits,
    )
    .await)
}

pub(crate) async fn cover_search(
    query: &str,
    kind: &str,
    providers: &[String],
    settings: &Value,
) -> Result<Value> {
    if !matches!(kind, "song" | "album" | "artist") {
        return Err(Error::new(
            "cover_search",
            "封面查找类型须为 song、album 或 artist",
        ));
    }
    let (mut response, modes) = music_tag_providers::search_artwork(
        query,
        kind,
        providers,
        settings["lastfm_api_key"].as_str(),
        settings["itunes_country"].as_str(),
        &search_limits(settings)?,
    )
    .await;
    filter_cover_results(&mut response.results, query, kind);
    Ok(
        serde_json::json!({"results":response.results,"errors":response.errors,"search_modes":modes}),
    )
}

fn filter_cover_results(results: &mut Vec<SearchResult>, query: &str, kind: &str) {
    let query = query.trim().to_lowercase();
    let includes = |value: &str| value.to_lowercase().contains(&query);
    let mut seen = std::collections::HashSet::new();
    results.retain(|song| {
        let Some(url) = song.cover_url.as_deref().filter(|value| !value.is_empty()) else {
            return false;
        };
        let field_matches = match kind {
            "album" => includes(&song.album),
            "artist" => song.artists.iter().any(|artist| includes(artist)),
            _ => includes(&song.title),
        };
        (field_matches || song.id.starts_with("artwork:")) && seen.insert(url.to_owned())
    });
}

const TRACK_REFERENCE_TAG: &str = "RIFFDEN_TRACK_REFERENCE";

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub(crate) struct TrackReference {
    pub provider: String,
    pub id: String,
}

impl TrackReference {
    fn new(provider: &str, id: &str) -> Result<Self> {
        let provider = provider.trim();
        let id = id.trim();
        if !music_tag_providers::available_providers()
            .iter()
            .any(|source| source.id == provider)
        {
            return Err(Error::new("track_reference", "请选择有效的在线来源"));
        }
        if id.is_empty()
            || id.starts_with("artwork:")
            || id.len() > 4096
            || id.chars().any(char::is_control)
        {
            return Err(Error::new("track_reference", "在线曲目标识无效"));
        }
        Ok(Self {
            provider: provider.to_owned(),
            id: id.to_owned(),
        })
    }
}

pub(crate) fn reference_from_tags(tags: &Tags) -> Result<Option<TrackReference>> {
    let Some(values) = tags.get(TRACK_REFERENCE_TAG) else {
        return Ok(None);
    };
    let [value] = values.as_slice() else {
        return Err(Error::new("track_reference", "文件含有多个曲目关联标识"));
    };
    let stored: TrackReference = serde_json::from_str(value)
        .map_err(|_| Error::new("track_reference", "曲目关联标签格式无效"))?;
    TrackReference::new(&stored.provider, &stored.id).map(Some)
}

fn reference_from_file(root: &Path, args: &Value) -> Result<(String, Option<TrackReference>)> {
    let path = crate::files::normalized(Path::new(crate::string(args, "path")?))?;
    crate::files::ensure_no_pending_move(root, &path)?;
    let audio = crate::files::read_summary(&path)?;
    Ok((audio.path, reference_from_tags(&audio.tags)?))
}

pub(crate) fn track_reference(root: &Path, args: &Value) -> Result<Value> {
    let path = Path::new(crate::string(args, "path")?);
    let version = crate::files::preview_version(path)?;
    let data = crate::files::read_summary(path)?;
    if crate::files::preview_version(path)? != version {
        return Err(Error::new("stale_preview", "文件已变化，请重新读取关联"));
    }
    let mut row = serde_json::json!({"path":data.path,"source_version":version,"reference":null});
    match reference_from_tags(&data.tags) {
        Ok(reference) => row["reference"] = serde_json::to_value(reference)?,
        Err(error) => {
            row["invalid_values"] = serde_json::json!(data.tags.get(TRACK_REFERENCE_TAG));
            row["reference_error"] = serde_json::json!(error.message);
        }
    }
    let _ = root;
    Ok(row)
}

pub(crate) fn write_track_reference(
    root: &Path,
    args: &Value,
    cancelled: &AtomicBool,
) -> Result<Value> {
    let path = crate::string(args, "path")?;
    let reference = match (&args["provider"], &args["id"]) {
        (Value::String(provider), Value::String(id)) => Some(TrackReference::new(provider, id)?),
        (Value::Null, Value::Null)
            if args.get("provider").is_some() && args.get("id").is_some() =>
        {
            None
        }
        _ => {
            return Err(Error::new(
                "track_reference",
                "请同时提供来源和曲目标识，清空时两项均须为 null",
            ));
        }
    };
    let value = reference
        .as_ref()
        .map(|reference| serde_json::to_string(reference).map(|value| vec![value]))
        .transpose()?;
    let mut result = crate::files::save(
        root,
        crate::files::SaveOptions {
            paths: vec![path.to_owned()],
            updates: BTreeMap::from([(TRACK_REFERENCE_TAG.to_owned(), value)]),
            pictures: None,
            intent: crate::files::SaveIntent {
                source_versions: args["source_version"]
                    .as_str()
                    .map(|version| BTreeMap::from([(path.to_owned(), version.to_owned())]))
                    .unwrap_or_default(),
                ..Default::default()
            },
            clear: false,
            id3v2_version: None,
            keep_modified_time: None,
        },
        cancelled,
    )?;
    result["requested_reference"] = serde_json::to_value(&reference)?;
    if result["failed"].as_array().is_some_and(Vec::is_empty)
        && result["uncertain"].as_array().is_some_and(Vec::is_empty)
        && result["succeeded"]
            .as_array()
            .is_some_and(|v| !v.is_empty())
    {
        result["reference"] = serde_json::to_value(reference)?;
    }
    Ok(result)
}

pub(crate) async fn fetch_reference(
    reference: &TrackReference,
    settings: &Value,
    cancelled: &AtomicBool,
) -> Result<SearchResult> {
    crate::cancellable(
        cancelled,
        music_tag_providers::fetch_details_with_credentials(
            &reference.provider,
            &reference.id,
            false,
            settings["lastfm_api_key"].as_str(),
            settings["itunes_country"].as_str(),
        ),
    )
    .await?
    .map_err(|message| Error::new("provider", message))
}

pub(crate) async fn resolve_track_reference(
    root: &Path,
    args: &Value,
    cancelled: &AtomicBool,
) -> Result<Value> {
    let (path, reference) = reference_from_file(root, args)?;
    let reference =
        reference.ok_or_else(|| Error::new("track_reference", "文件尚未关联在线曲目"))?;
    let settings = crate::settings::network(root)?;
    let track = fetch_reference(&reference, &settings, cancelled).await?;
    Ok(serde_json::json!({"path":path,"reference":reference,"track":track}))
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum WriteMode {
    #[default]
    Tag,
    File,
    Both,
}
impl WriteMode {
    pub fn tag(self) -> bool {
        matches!(self, Self::Tag | Self::Both)
    }
    pub fn file(self) -> bool {
        matches!(self, Self::File | Self::Both)
    }
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default)]
pub struct FieldOption {
    pub enabled: bool,
    pub write_mode: WriteMode,
    pub overwrite: bool,
}
impl Default for FieldOption {
    fn default() -> Self {
        Self {
            enabled: true,
            write_mode: WriteMode::Tag,
            overwrite: false,
        }
    }
}
pub type FieldOptions = BTreeMap<String, FieldOption>;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default)]
pub struct ApplicationOptions {
    pub field_options: FieldOptions,
    pub lyric_translation_mode: String,
    pub lyric_cleanup: crate::lyrics::DownloadCleanup,
    pub network_concurrency: usize,
    pub skip_instrumental_lyrics: bool,
    pub combine_sources: bool,
}
impl Default for ApplicationOptions {
    fn default() -> Self {
        Self {
            field_options: FIELDS
                .into_iter()
                .map(|key| (key.into(), FieldOption::default()))
                .collect(),
            lyric_translation_mode: "original".into(),
            lyric_cleanup: crate::lyrics::DownloadCleanup::default(),
            network_concurrency: 4,
            skip_instrumental_lyrics: true,
            combine_sources: false,
        }
    }
}
impl ApplicationOptions {
    pub fn validate(&self) -> Result<()> {
        if !(1..=12).contains(&self.network_concurrency) {
            return Err(Error::new("online_options", "网络并发数必须为1–12"));
        }
        if !matches!(
            self.lyric_translation_mode.as_str(),
            "original"
                | "translation"
                | "interleave"
                | "same_line"
                | "translation_first"
                | "delayed_translation"
        ) {
            return Err(Error::new("online_options", "未知的歌词翻译合并方式"));
        }
        for (key, option) in &self.field_options {
            if !FIELDS.contains(&key.as_str()) {
                return Err(Error::new(
                    "online_options",
                    format!("未知在线应用字段：{key}"),
                ));
            }
            if !matches!(key.as_str(), "LYRICS" | "COVER") && option.write_mode != WriteMode::Tag {
                return Err(Error::new(
                    "online_options",
                    format!("{key} 仅支持写入标签"),
                ));
            }
        }
        Ok(())
    }
    pub fn fill_empty_fields(&self) -> Vec<String> {
        self.field_options
            .iter()
            .filter(|(key, value)| {
                key.as_str() != "COVER"
                    && value.enabled
                    && value.write_mode.tag()
                    && !value.overwrite
            })
            .map(|(key, _)| key.clone())
            .collect()
    }
    pub fn fill_empty_cover(&self) -> bool {
        self.field_options
            .get("COVER")
            .is_some_and(|value| value.enabled && value.write_mode.tag() && !value.overwrite)
    }
}

pub fn validate_settings(settings: &Value) -> Result<()> {
    for key in ["online_application_options", "auto_match_options"] {
        if let Some(value) = settings.get(key) {
            let options: ApplicationOptions = serde_json::from_value(value.clone())
                .map_err(|error| Error::new("online_options", format!("{key}：{error}")))?;
            options.validate()?;
        }
    }
    Ok(())
}

/// New field options win; legacy batch booleans keep their previous meaning.
pub fn request_options(root: &Path, args: &Value) -> Result<ApplicationOptions> {
    application_options(root, args, "auto_match_options")
}
pub fn preview_options(root: &Path, args: &Value) -> Result<PreviewOptions> {
    let mut preview: PreviewOptions = serde_json::from_value(args.clone())?;
    preview.options = application_options(
        root,
        args,
        if preview.path.is_some() {
            "auto_match_options"
        } else {
            "online_application_options"
        },
    )?;
    Ok(preview)
}
fn application_options(root: &Path, args: &Value, preference: &str) -> Result<ApplicationOptions> {
    let settings = crate::settings::read(root)?;
    let mut value = settings
        .get(preference)
        .cloned()
        .unwrap_or(serde_json::to_value(ApplicationOptions::default())?);
    let object = value
        .as_object_mut()
        .ok_or_else(|| Error::new("online_options", "auto_match_options必须是对象"))?;
    for key in [
        "field_options",
        "lyric_translation_mode",
        "lyric_cleanup",
        "network_concurrency",
        "skip_instrumental_lyrics",
        "combine_sources",
    ] {
        if let Some(value) = args.get(key) {
            if key == "lyric_cleanup"
                && value.is_object()
                && object.get(key).is_some_and(Value::is_object)
            {
                object
                    .get_mut(key)
                    .unwrap()
                    .as_object_mut()
                    .unwrap()
                    .extend(value.as_object().unwrap().clone());
            } else {
                object.insert(key.into(), value.clone());
            }
        }
    }
    let mut options: ApplicationOptions = serde_json::from_value(value)?;
    if args.get("field_options").is_none()
        && ["overwrite", "include_lyrics", "include_cover"]
            .iter()
            .any(|key| args.get(key).is_some())
    {
        options.field_options = ApplicationOptions::default().field_options;
        for (key, option) in &mut options.field_options {
            option.overwrite = args["overwrite"].as_bool().unwrap_or(false);
            option.enabled = match key.as_str() {
                "LYRICS" => args["include_lyrics"].as_bool().unwrap_or(true),
                "COVER" => args["include_cover"].as_bool().unwrap_or(true),
                _ => true,
            };
        }
    }
    options.validate()?;
    Ok(options)
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct OnlineExport {
    pub field: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<Picture>,
    #[serde(default)]
    pub overwrite: bool,
}
impl OnlineExport {
    pub fn validate(&self) -> Result<()> {
        match self.field.as_str() {
            "LYRICS"
                if self.picture.is_none()
                    && self
                        .text
                        .as_ref()
                        .is_some_and(|text| !text.contains('\0') && text.len() <= 2_097_152) =>
            {
                Ok(())
            }
            "COVER" if self.text.is_none() && self.picture.is_some() => {
                crate::covers::picture(self.picture.as_ref().unwrap().data.clone())?;
                Ok(())
            }
            _ => Err(Error::new(
                "online_export",
                "在线导出仅接受有效的LYRICS文本或COVER图片",
            )),
        }
    }
}
#[derive(Default, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Prepared {
    #[serde(skip)]
    pub(crate) output_versions: crate::exports::OutputVersions,
    pub field_sources: BTreeMap<String, source_composition::FieldSource>,
    pub updates: Tags,
    pub pictures: Option<Vec<Picture>>,
    pub exports: Vec<OnlineExport>,
    pub warnings: Vec<String>,
    pub cancelled: bool,
}

#[derive(Deserialize)]
pub struct PreviewOptions {
    pub path: Option<String>,
    pub source_version: Option<String>,
    pub candidate: SearchResult,
    #[serde(default)]
    pub existing: Tags,
    #[serde(default)]
    pub has_cover: bool,
    /// Identity context only; it must not count as an existing embedded TITLE.
    #[serde(default)]
    pub local_title: Option<String>,
    #[serde(flatten)]
    pub options: ApplicationOptions,
}
pub async fn preview(
    root: &Path,
    options: PreviewOptions,
    cancelled: &AtomicBool,
) -> Result<Value> {
    options.options.validate()?;
    let target = match (options.path.as_deref(), options.source_version.as_deref()) {
        (Some(path), Some(version)) if !version.trim().is_empty() => Some((path, version)),
        (Some(_), _) => {
            return Err(Error::new(
                "stale_preview",
                "复核缺少文件版本。请先用 tags read --versioned-preview 读取 source_version。",
            ));
        }
        (None, Some(_)) => {
            return Err(Error::new(
                "argument",
                "指定 source_version 时必须提供文件路径。",
            ));
        }
        (None, None) => None,
    };
    let concurrency = options.options.network_concurrency;
    let mut output = music_tag_providers::with_network_concurrency(
        concurrency,
        prepare(
            root,
            &options.existing,
            options.has_cover,
            options.candidate.clone(),
            &options.options,
            options.local_title.as_deref(),
            cancelled,
        ),
    )
    .await?;
    if let Some((path, version)) = target {
        // Recheck the file after all network requests have finished.
        if crate::files::preview_version(Path::new(path))? != version {
            return Err(Error::new(
                "stale_preview",
                "准备复核期间文件已变化，请重新生成匹配",
            ));
        }
        if let Some(pictures) = output.pictures.as_mut() {
            for picture in pictures {
                *picture = crate::covers::prepare_for_write(root, picture)?;
            }
        }
        let review_id = review_id(
            root,
            path,
            version,
            &options.candidate,
            &options.options,
            &mut output,
        )?;
        let mut value = serde_json::to_value(output)?;
        value["review_id"] = serde_json::json!(review_id);
        return Ok(value);
    }
    Ok(serde_json::to_value(output)?)
}

#[derive(Deserialize)]
pub struct Reviewed {
    review_id: String,
    #[serde(flatten)]
    prepared: Prepared,
}
fn review_id(
    root: &Path,
    path: &str,
    version: &str,
    candidate: &SearchResult,
    options: &ApplicationOptions,
    prepared: &mut Prepared,
) -> Result<String> {
    use sha2::{Digest, Sha256};
    let settings = crate::settings::read(root)?;
    let relevant = [
        "source_field_priority",
        "providers",
        "lyrics_encoding",
        "lyric_translation_connector",
        "cover_max_dimension",
        "max_cover_bytes",
        "cover_write_format",
        "cover_write_quality",
        "id3v2_version",
    ]
    .map(|key| &settings[key]);
    let audio = crate::files::normalized(Path::new(path))?;
    let mut destinations = BTreeMap::new();
    let mut remember = |extension: &str| -> Result<()> {
        let target = audio.with_extension(extension);
        destinations.insert(
            crate::store::normalized_key(&target),
            crate::exports::output_version(&target)?,
        );
        Ok(())
    };
    // A manual lyric edit can add an output even if no online lyric was found.
    if options
        .field_options
        .get("LYRICS")
        .is_some_and(|o| o.enabled && o.write_mode.file())
    {
        remember("lrc")?;
    }
    for export in &prepared.exports {
        if let Some(picture) = &export.picture {
            remember(crate::exports::image_extension(&picture.data)?)?;
        }
    }
    prepared.output_versions = destinations;
    let mut hash = Sha256::new();
    music_tag_taglib::with_compact_pictures(true, || {
        serde_json::to_writer(
            &mut hash,
            &(
                path,
                version,
                candidate,
                options,
                relevant,
                &prepared.output_versions,
                &*prepared,
            ),
        )
    })?;
    Ok(format!("{:x}", hash.finalize()))
}
impl Reviewed {
    pub(crate) fn checked(
        mut self,
        root: &Path,
        path: &str,
        version: &str,
        candidate: &SearchResult,
        options: &ApplicationOptions,
        lyrics: Option<&str>,
    ) -> Result<Prepared> {
        if self.review_id != review_id(root, path, version, candidate, options, &mut self.prepared)?
        {
            return Err(Error::new(
                "stale_preview",
                "复核后的候选、内容或保存设置已变化，请重新复核",
            ));
        }
        if let Some(text) = lyrics {
            apply_reviewed_text(self.prepared, options, text)
        } else {
            Ok(self.prepared)
        }
    }
}

pub async fn prepare(
    root: &Path,
    existing: &Tags,
    has_cover: bool,
    candidate: SearchResult,
    options: &ApplicationOptions,
    local_title: Option<&str>,
    cancelled: &AtomicBool,
) -> Result<Prepared> {
    options.validate()?;
    if cancelled.load(Ordering::Relaxed) {
        return Ok(Prepared {
            cancelled: true,
            ..Default::default()
        });
    }
    let settings = crate::settings::read(root)?;
    let mut providers: Vec<String> = settings["providers"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect();
    if !providers.contains(&candidate.provider) {
        providers.push(candidate.provider.clone());
    }
    let mut priority: Priority = settings
        .get("source_field_priority")
        .cloned()
        .map(serde_json::from_value)
        .transpose()?
        .unwrap_or_default();
    if !options.combine_sources {
        providers = vec![candidate.provider.clone()];
        priority = FIELDS
            .into_iter()
            .map(|key| (key.into(), providers.clone()))
            .collect();
    }
    // Compose only fields that will actually be used. File exports are independent
    // of embedded presence, so an existing LYRICS tag does not suppress a .lrc.
    let mut requested = existing.clone();
    let instrumental = options.skip_instrumental_lyrics
        && (is_instrumental(&candidate.title)
            || existing
                .get("TITLE")
                .is_some_and(|titles| titles.iter().any(|title| is_instrumental(title)))
            || local_title.is_some_and(is_instrumental));
    let needed = |key: &str| {
        options.field_options.get(key).is_some_and(|option| {
            option.enabled
                && !(key == "LYRICS" && instrumental)
                && (option.write_mode.file()
                    || (option.write_mode.tag()
                        && (option.overwrite
                            || if key == "COVER" {
                                !has_cover
                            } else {
                                !has_value(existing, key)
                            })))
        })
    };
    for key in FIELDS {
        if needed(key) {
            requested.remove(key);
        } else {
            requested.insert(key.into(), vec!["__musictag_preserve__".into()]);
            priority.insert(key.into(), Vec::new());
        }
    }
    if !FIELDS.into_iter().any(needed) {
        return Ok(Prepared {
            warnings: if instrumental {
                vec!["已跳过伴奏/纯音乐的歌词；其他已选字段按各自策略处理。".into()]
            } else {
                Vec::new()
            },
            ..Default::default()
        });
    }
    let merged = source_composition::compose(
        root,
        MergeOptions {
            existing: requested,
            has_cover: !needed("COVER"),
            mode: "fill_empty".into(),
            selected: vec![candidate],
            providers,
            priority: Some(priority),
            include_lyrics: needed("LYRICS"),
            include_cover: needed("COVER"),
            expand_selected: options.combine_sources,
            lyric_translation_mode: Some(options.lyric_translation_mode.clone()),
            lyric_cleanup: Some(options.lyric_cleanup.clone()),
            ..Default::default()
        },
        cancelled,
    )
    .await?;
    if merged.cancelled || cancelled.load(Ordering::Relaxed) {
        return Ok(Prepared {
            cancelled: true,
            ..Default::default()
        });
    }
    Ok(select_output(
        merged,
        existing,
        has_cover,
        options,
        instrumental,
    ))
}

/// A reviewed lyric is already the final form. Fetch/merge the other selected
/// fields normally, but never download lyrics or apply translation mode again.
pub async fn prepare_reviewed(
    root: &Path,
    original: &music_tag_taglib::AudioFile,
    candidate: SearchResult,
    options: &ApplicationOptions,
    local_title: Option<&str>,
    reviewed_lyrics: Option<&str>,
    cancelled: &AtomicBool,
) -> Result<Prepared> {
    let existing = &original.tags;
    let has_cover = !original.pictures.is_empty();
    let Some(text) = reviewed_lyrics else {
        return prepare(
            root,
            existing,
            has_cover,
            candidate,
            options,
            local_title,
            cancelled,
        )
        .await;
    };
    if text.len() > 2_097_152 || text.contains('\0') {
        return Err(Error::new(
            "reviewed_lyrics",
            "复核歌词不得超过2 MiB或包含NUL",
        ));
    }
    let mut without_lyrics = options.clone();
    without_lyrics.skip_instrumental_lyrics = false;
    if let Some(lyrics) = without_lyrics.field_options.get_mut("LYRICS") {
        lyrics.enabled = false;
    }
    let output = prepare(
        root,
        existing,
        has_cover,
        candidate,
        &without_lyrics,
        local_title,
        cancelled,
    )
    .await?;
    if output.cancelled || cancelled.load(Ordering::Relaxed) {
        return Ok(Prepared {
            cancelled: true,
            ..Default::default()
        });
    }
    apply_reviewed_text(output, options, text)
}

fn apply_reviewed_text(
    mut output: Prepared,
    options: &ApplicationOptions,
    text: &str,
) -> Result<Prepared> {
    if text.len() > 2_097_152 || text.contains('\0') {
        return Err(Error::new(
            "reviewed_lyrics",
            "复核歌词不得超过2 MiB或包含NUL",
        ));
    }
    // A reviewer can replace or clear the text after the preview was frozen.
    // Keep the online provenance only for the unchanged downloaded text.
    let unchanged = output
        .updates
        .get("LYRICS")
        .is_some_and(|values| matches!(values.as_slice(), [original] if original == text))
        || output
            .exports
            .iter()
            .any(|item| item.field == "LYRICS" && item.text.as_deref() == Some(text));
    if !unchanged || text.trim().is_empty() {
        output.field_sources.remove("LYRICS");
    }
    output.exports.retain(|e| e.field != "LYRICS");
    output.updates.remove("LYRICS");
    if let Some(option) = options
        .field_options
        .get("LYRICS")
        .filter(|option| option.enabled)
    {
        if option.write_mode.tag() {
            output.updates.insert(
                "LYRICS".into(),
                if text.is_empty() {
                    Vec::new()
                } else {
                    vec![text.to_owned()]
                },
            );
        }
        if option.write_mode.file() && !text.trim().is_empty() {
            output.exports.push(OnlineExport {
                field: "LYRICS".into(),
                text: Some(text.to_owned()),
                picture: None,
                overwrite: true,
            });
        }
    } else {
        output.field_sources.remove("LYRICS");
        output
            .warnings
            .push("LYRICS字段未启用，人工复核歌词未写入。".into());
    }
    Ok(output)
}

fn select_output(
    merged: source_composition::MergeOutput,
    existing: &Tags,
    has_cover: bool,
    options: &ApplicationOptions,
    instrumental: bool,
) -> Prepared {
    let mut result = Prepared {
        field_sources: merged.field_sources,
        warnings: merged.warnings,
        ..Default::default()
    };
    if instrumental {
        result
            .warnings
            .push("已跳过伴奏/纯音乐的歌词；其他已选字段按各自策略处理。".into());
    }
    for (key, values) in merged.updates {
        let Some(option) = options
            .field_options
            .get(&key)
            .filter(|option| option.enabled)
        else {
            continue;
        };
        if option.write_mode.tag() && (option.overwrite || !has_value(existing, &key)) {
            result.updates.insert(key.clone(), values.clone());
        }
        if key == "LYRICS" && option.write_mode.file() {
            result.exports.push(OnlineExport {
                field: key,
                text: Some(values.join("\n")),
                picture: None,
                overwrite: option.overwrite,
            });
        }
    }
    if let Some(pictures) = merged.pictures
        && let Some(option) = options
            .field_options
            .get("COVER")
            .filter(|option| option.enabled)
    {
        if option.write_mode.file()
            && let Some(picture) = pictures.first()
        {
            result.exports.push(OnlineExport {
                field: "COVER".into(),
                text: None,
                picture: Some(picture.clone()),
                overwrite: option.overwrite,
            });
        }
        if option.write_mode.tag() && (option.overwrite || !has_cover) {
            result.pictures = Some(pictures);
        }
    }
    // Preserve file-only origins, but never credit a disabled field or a
    // protected value that was retained from the user's file.
    result.field_sources.retain(|field, _| {
        result.updates.contains_key(field)
            || (field == "COVER" && result.pictures.as_ref().is_some_and(|p| !p.is_empty()))
            || result.exports.iter().any(|export| export.field == *field)
    });
    result
}
fn has_value(existing: &Tags, key: &str) -> bool {
    existing
        .get(key)
        .is_some_and(|values| values.iter().any(|value| !value.trim().is_empty()))
}
pub(crate) fn is_instrumental(title: &str) -> bool {
    let title = title.to_lowercase();
    ["instrumental", "off vocal", "伴奏", "纯音乐"]
        .iter()
        .any(|marker| title.contains(marker))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn online_search_limits_inherit_and_validate() {
        let prepared = search_limits(&serde_json::json!({
            "online_search_limit": 25,
            "online_provider_search_limits": {"itunes":5, "netease":8},
        }))
        .unwrap();
        assert_eq!(prepared.default, 25);
        assert_eq!(prepared.providers["itunes"], 5);
        assert!(!prepared.providers.contains_key("musicbrainz"));
        assert!(search_limits(&serde_json::json!({"online_search_limit": 0})).is_err());
        assert!(
            search_limits(&serde_json::json!({
                "online_provider_search_limits":{"bogus":12},
            }))
            .is_err()
        );
        assert!(
            search_limits(&serde_json::json!({
                "online_provider_search_limits":{"itunes":51},
            }))
            .is_err()
        );
    }

    #[test]
    fn cover_candidates_use_requested_field_and_keep_unique_images() {
        let candidate = SearchResult {
            id: "1".into(),
            provider: "itunes".into(),
            title: "Morning".into(),
            album: "Dawn".into(),
            artists: vec!["A singer".into()],
            cover_url: Some("https://example.invalid/cover.jpg".into()),
            ..Default::default()
        };
        let mut by_album = vec![
            candidate.clone(),
            SearchResult {
                id: "2".into(),
                ..candidate.clone()
            },
            SearchResult {
                id: "3".into(),
                title: "Dawn".into(),
                album: "Evening".into(),
                ..candidate.clone()
            },
            SearchResult {
                id: "4".into(),
                cover_url: None,
                ..candidate
            },
        ];
        filter_cover_results(&mut by_album, "dawn", "album");
        assert_eq!(by_album.len(), 1);
        assert_eq!(by_album[0].id, "1");
    }

    #[test]
    #[ignore = "Requires the built native TagLib bridge"]
    fn public_track_reference_roundtrips_without_changing_comment() {
        use serde_json::json;

        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../.build/track-reference-tests")
            .join(crate::unique_id());
        std::fs::create_dir_all(&root).unwrap();
        let _app = crate::Application::new(Some(root.clone())).unwrap();
        let audio = root.join("reference.wav");
        let mut wav = b"RIFF".to_vec();
        wav.extend(36u32.to_le_bytes());
        wav.extend(b"WAVEfmt ");
        wav.extend(16u32.to_le_bytes());
        wav.extend(1u16.to_le_bytes());
        wav.extend(1u16.to_le_bytes());
        wav.extend(8000u32.to_le_bytes());
        wav.extend(16000u32.to_le_bytes());
        wav.extend(2u16.to_le_bytes());
        wav.extend(16u16.to_le_bytes());
        wav.extend(b"data");
        wav.extend(0u32.to_le_bytes());
        std::fs::write(&audio, wav).unwrap();
        music_tag_taglib::write(
            &audio,
            &BTreeMap::from([("COMMENT".into(), Some(vec!["ordinary comment".into()]))]),
            None,
            false,
            3,
        )
        .unwrap();
        let cancelled = AtomicBool::new(false);
        let saved = write_track_reference(
            &root,
            &json!({"path":audio,"provider":"netease","id":"12345"}),
            &cancelled,
        )
        .unwrap();
        assert_eq!(saved["succeeded"][0]["tag_saved"], true, "{saved}");
        let actual = track_reference(&root, &json!({"path":audio})).unwrap();
        assert_eq!(
            actual["reference"],
            json!({"provider":"netease","id":"12345"})
        );
        let cleared = write_track_reference(
            &root,
            &json!({"path":audio,"provider":null,"id":null}),
            &cancelled,
        )
        .unwrap();
        assert_eq!(cleared["succeeded"][0]["tag_saved"], true, "{cleared}");
        assert!(track_reference(&root, &json!({"path":audio})).unwrap()["reference"].is_null());
        assert_eq!(
            crate::files::read(&audio).unwrap().tags["COMMENT"],
            ["ordinary comment"]
        );
    }

    #[test]
    fn single_text_preview_keeps_the_page_only_in_the_applied_field_origin() {
        let candidate = SearchResult {
            provider: "itunes".into(),
            id: "42".into(),
            title: "Online title".into(),
            artists: vec!["Online artist".into()],
            url: Some("https://music.apple.com/us/album/example/41?i=42".into()),
            ..Default::default()
        };
        let options = PreviewOptions {
            path: None,
            source_version: None,
            candidate: candidate.clone(),
            existing: Tags::from([("TITLE".into(), vec!["Keep this title".into()])]),
            has_cover: false,
            local_title: None,
            options: ApplicationOptions {
                field_options: FieldOptions::from([
                    ("TITLE".into(), FieldOption::default()),
                    ("ARTIST".into(), FieldOption::default()),
                ]),
                ..Default::default()
            },
        };
        let root = std::env::temp_dir().join(crate::unique_id());
        let result = tokio::runtime::Runtime::new()
            .unwrap()
            .block_on(preview(&root, options, &AtomicBool::new(false)))
            .unwrap();
        assert_eq!(
            result["updates"],
            serde_json::json!({"ARTIST":["Online artist"]})
        );
        assert_eq!(
            result["field_sources"],
            serde_json::json!({"ARTIST":{
                "provider":"itunes","id":"42","title":"Online title","url":candidate.url
            }})
        );
    }

    #[test]
    fn file_only_origin_survives_review_until_the_text_is_replaced() {
        let options = ApplicationOptions {
            field_options: FieldOptions::from([(
                "LYRICS".into(),
                FieldOption {
                    write_mode: WriteMode::File,
                    ..Default::default()
                },
            )]),
            ..Default::default()
        };
        let origin = source_composition::FieldSource::from(&SearchResult {
            provider: "netease".into(),
            id: "42".into(),
            title: "Fixture".into(),
            url: Some("https://music.163.com/song?id=42".into()),
            ..Default::default()
        });
        let merged = source_composition::MergeOutput {
            updates: Tags::from([
                ("LYRICS".into(), vec!["Fixture text".into()]),
                ("TITLE".into(), vec!["Disabled".into()]),
            ]),
            field_sources: BTreeMap::from([
                ("TITLE".into(), origin.clone()),
                ("LYRICS".into(), origin.clone()),
            ]),
            ..Default::default()
        };
        let prepared = select_output(merged, &Tags::new(), false, &options, false);
        assert!(prepared.updates.is_empty());
        assert_eq!(prepared.field_sources.len(), 1);
        assert_eq!(prepared.field_sources["LYRICS"].url, origin.url);
        let unchanged = apply_reviewed_text(prepared, &options, "Fixture text").unwrap();
        assert_eq!(unchanged.field_sources["LYRICS"].url, origin.url);
        let edited = apply_reviewed_text(unchanged, &options, "Edited text").unwrap();
        assert!(edited.field_sources.is_empty());
        assert_eq!(edited.exports[0].text.as_deref(), Some("Edited text"));
    }

    #[test]
    fn cover_file_and_both_project_independently_of_embedded_presence() {
        let origin = source_composition::FieldSource::from(&SearchResult {
            provider: "itunes".into(),
            id: "42".into(),
            title: "Fixture".into(),
            url: Some("https://music.apple.com/us/album/example/41?i=42".into()),
            cover_url: Some("https://is1.mzstatic.com/image/cover.jpg".into()),
            ..Default::default()
        });
        let picture = Picture {
            mime_type: "image/png".into(),
            picture_type: 3,
            description: String::new(),
            data: vec![1, 2, 3],
        };
        for (mode, overwrite, embed) in [
            (WriteMode::File, false, false),
            (WriteMode::Both, false, false),
            (WriteMode::Both, true, true),
            (WriteMode::Tag, true, true),
            (WriteMode::Tag, false, false),
        ] {
            let options = ApplicationOptions {
                field_options: BTreeMap::from([(
                    "COVER".into(),
                    FieldOption {
                        enabled: true,
                        write_mode: mode,
                        overwrite,
                    },
                )]),
                ..Default::default()
            };
            let result = select_output(
                source_composition::MergeOutput {
                    pictures: Some(vec![picture.clone()]),
                    field_sources: BTreeMap::from([("COVER".into(), origin.clone())]),
                    ..Default::default()
                },
                &Tags::new(),
                true,
                &options,
                false,
            );
            assert_eq!(result.pictures.is_some(), embed);
            assert_eq!(result.exports.len(), usize::from(mode.file()));
            assert_eq!(
                result.field_sources.contains_key("COVER"),
                embed || mode.file()
            );
            if embed || mode.file() {
                assert_eq!(
                    result.field_sources["COVER"].url.as_deref(),
                    Some("https://music.apple.com/us/album/example/41?i=42")
                );
            }
            if mode.file() {
                assert_eq!(
                    result.exports[0].picture.as_ref().unwrap().data,
                    picture.data
                );
            }
        }
    }
    #[test]
    fn cancellation_returns_no_edits_and_never_exports_files() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../.build/online-cancel-tests")
            .join(crate::unique_id());
        std::fs::create_dir_all(&root).unwrap();
        let audio = root.join("untouched.wav");
        std::fs::write(&audio, b"original bytes").unwrap();
        let cancelled = AtomicBool::new(true);
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let result = runtime
            .block_on(prepare(
                &root,
                &Tags::new(),
                false,
                SearchResult::default(),
                &ApplicationOptions::default(),
                None,
                &cancelled,
            ))
            .unwrap();
        assert!(result.cancelled);
        assert!(result.updates.is_empty());
        assert!(result.pictures.is_none());
        assert!(result.exports.is_empty());
        let options = crate::files::SaveOptions {
            paths: vec![audio.to_string_lossy().into_owned()],
            updates: BTreeMap::from([("TITLE".into(), Some(vec!["Never written".into()]))]),
            pictures: None,
            intent: Default::default(),
            clear: false,
            id3v2_version: None,
            keep_modified_time: None,
        };
        let exports = vec![OnlineExport {
            field: "LYRICS".into(),
            text: Some("Never exported".into()),
            picture: None,
            overwrite: true,
        }];
        let saved = crate::files::save_with_field_policy(
            &root,
            options,
            &cancelled,
            &[],
            false,
            Some(&exports),
        )
        .unwrap();
        assert_eq!(saved["cancelled"], true);
        assert_eq!(saved["succeeded"], serde_json::json!([]));
        assert_eq!(std::fs::read(&audio).unwrap(), b"original bytes");
        assert!(!audio.with_extension("lrc").exists());
    }
}
