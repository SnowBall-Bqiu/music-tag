use crate::{
    error::{Error, Result},
    settings, store,
};
use chrono::{DateTime, NaiveDateTime, SecondsFormat, Utc};
use quick_xml::{Reader, events::Event};
use rusqlite::{Connection, OpenFlags, OptionalExtension, params, types::ValueRef};
use serde_json::{Map, Value, json};
use std::{
    collections::{BTreeMap, HashSet},
    fs,
    io::Read,
    path::Path,
};

mod decisions;
mod extended;
const WORKSPACE_MARKER: &str = "workspace_preferences_imported";
const MAX_CONFIG_BYTES: usize = 16 * 1024 * 1024;
const MAX_HISTORY_ROWS: usize = 200_000;
const EXPANDED_PREFERENCES_MARKER: &str = "expanded_preferences_imported";

/// Each artifact imports independently. Repeated imports preserve v2 choices.
#[cfg(test)]
pub fn import(root: &Path, source: &Path) -> Result<Value> {
    run(root, source, false, None)
}

pub fn run(root: &Path, source: &Path, preview: bool, approved: Option<&str>) -> Result<Value> {
    let source = fs::canonicalize(source)?;
    if !source.is_dir() {
        return Err(Error::new("migration", "旧版路径必须是目录"));
    }
    let key = path_key(&source.to_string_lossy());
    let mut warnings = Vec::<String>::new();
    let mut decisions = Vec::new();
    let mut changes = Vec::new();
    let mut settings_imported = 0usize;
    let mut history_imported = 0usize;
    let mut configuration = "absent";
    let mut history = "absent";
    let config = source.join("MusicTag.config");
    let database = source.join("MusicTag.db");
    let fingerprint = || -> Result<String> {
        use sha2::{Digest, Sha256};
        let mut hash = Sha256::new();
        hash.update(key.as_bytes());
        for path in [
            config.clone(),
            database.clone(),
            source.join("MusicTag.db-wal"),
            root.join("MusicTag.settings.json"),
        ] {
            if path.is_file() {
                let meta = fs::metadata(&path)?;
                hash.update(meta.len().to_le_bytes());
                hash.update(format!("{:?}", meta.modified()?).as_bytes());
                // Bind the preview to the actual legacy rows as well as XML.
                // Replacing a database with a same-length file can retain its timestamp.
                if path == config || path.extension().is_some_and(|s| s == "json") {
                    std::io::copy(
                        &mut fs::File::open(path)?.take(MAX_CONFIG_BYTES as u64 + 1),
                        &mut hash,
                    )?;
                } else {
                    std::io::copy(&mut fs::File::open(path)?, &mut hash)?;
                }
            } else {
                hash.update([0]);
            }
        }
        Ok(format!("{:x}", hash.finalize()))
    };
    let plan_id = fingerprint()?;
    if approved.is_some_and(|v| v != plan_id) {
        return Err(Error::new(
            "stale_preview",
            "旧目录或新版设置在预览后发生变化，请重新预览",
        ));
    }
    let mut history_rows = None;
    if ![&config, &database].iter().any(|path| path.is_file()) {
        warnings
            .push("该目录未发现 MusicTag.config 或 MusicTag.db，请选择旧版程序所在文件夹。".into());
    }
    if config.is_file() {
        configuration = "failed";
        let outcome = (|| -> Result<()> {
            let original = settings::read(root)?;
            let persisted = settings::choices(root)?;
            let mut current = original.clone();
            let previous = current["legacy_migrations"][&key].clone();
            let values = read_config(&config)?;
            let first = previous["settings_imported"] != true;
            let mut changed = first;
            if first {
                settings_imported = map_settings(
                    &mut current,
                    &values,
                    &source,
                    persisted.get("file_filter_ignore_video").is_some(),
                    Some(&persisted),
                    &mut warnings,
                )?;
                for marker in [
                    "settings_imported",
                    "source_priorities_imported",
                    "file_filter_imported",
                    EXPANDED_PREFERENCES_MARKER,
                ] {
                    set_import_marker(&mut current, &key, marker);
                }
            } else {
                let (count, upgraded) = upgrade_imported_settings(
                    &mut current,
                    &persisted,
                    &key,
                    &values,
                    &mut warnings,
                )?;
                settings_imported = count;
                changed = upgraded;
            }
            if previous[WORKSPACE_MARKER] != true {
                settings_imported += extended::map(
                    &values,
                    &mut current,
                    &persisted,
                    &mut warnings,
                    &mut decisions,
                );
                // Earlier versions exposed priority controls for seven fields.
                if !first
                    && let Some(raw) = values.get("CombTagsInfo_SourceItemList")
                    && let Ok((providers, _)) = provider_preferences(raw)
                    && current["source_field_priority"]["TITLE"].is_array()
                {
                    for name in ["DISCNUMBER", "GENRE", "COMMENT"] {
                        if current["source_field_priority"][name].is_null() {
                            current["source_field_priority"][name] = json!(providers);
                            settings_imported += 1;
                        }
                    }
                }
                set_import_marker(&mut current, &key, WORKSPACE_MARKER);
                changed = true;
            } else {
                // Repeat previews still explain what was kept. Do not reapply old choices.
                let mut shadow = current.clone();
                extended::map(
                    &values,
                    &mut shadow,
                    &current,
                    &mut Vec::new(),
                    &mut decisions,
                );
            }
            if changed {
                let mut archive = current["legacy_settings"]
                    .as_object()
                    .cloned()
                    .unwrap_or_default();
                for (name, value) in &values {
                    if !settings::retired_source_key(name) && !settings::secret_key(name) {
                        if first {
                            archive.insert(name.clone(), json!(value));
                        } else {
                            archive.entry(name.clone()).or_insert_with(|| json!(value));
                        }
                    }
                }
                current["legacy_settings"] = Value::Object(archive);
            }
            settings::refresh_inherited(&mut current, &persisted);
            decisions::describe(
                &values,
                &source,
                &current,
                &persisted,
                &previous,
                &mut decisions,
            )?;
            for (key, value) in current.as_object().into_iter().flatten() {
                if key.starts_with("legacy_")
                    || key.starts_with('_')
                    || key.starts_with("lastfm_")
                    || settings::secret_key(key)
                {
                    continue;
                }
                if original[key] != *value {
                    changes.push(settings::public(
                        json!({"target":key,"before":original[key],"after":value}),
                    ));
                }
            }
            if changed && !preview {
                if fingerprint()? != plan_id {
                    return Err(Error::new(
                        "stale_preview",
                        "导入过程中配置发生变化，请重试",
                    ));
                }
                settings::save_imported(root, &current)?;
            }
            configuration = if !changed || (!first && settings_imported == 0) {
                "unchanged"
            } else if decisions.iter().any(|row| row["status"] == "invalid") {
                "partial"
            } else {
                "imported"
            };
            Ok(())
        })();
        if let Err(error) = outcome {
            if error.code == "stale_preview" {
                return Err(error);
            }
            settings_imported = 0;
            warnings.push(format!(
                "旧配置未导入：{}。其余项目继续处理。",
                error.message
            ));
        }
    }
    if preview && database.is_file() {
        match Connection::open_with_flags(
            &database,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .and_then(|db| {
            db.query_row("SELECT count(*) FROM tagshistory", [], |row| {
                row.get::<_, i64>(0)
            })
        }) {
            Ok(n) => {
                history = "available";
                history_rows = Some(n);
            }
            Err(error) => {
                history = "failed";
                warnings.push(format!("旧历史无法预览：{error}"))
            }
        }
    } else if database.is_file() {
        history = "failed";
        match import_history(root, &database, &source) {
            Ok(outcome) => {
                history_imported = outcome.imported;
                history = outcome.status;
                warnings.extend(outcome.warnings);
            }
            Err(error) => warnings.push(format!(
                "旧标签历史未导入：{error}；已完成的配置不受影响，可修复后重试。"
            )),
        }
    }
    if source.join("temp/Undo").exists() {
        warnings.push("旧版撤销使用内存标签快照及临时歌词/封面片段，无法转换成新版整文件备份；旧历史可查看，新版撤销从首次保存开始。".into());
    }
    let parts = [configuration, history];
    if preview && fingerprint()? != plan_id {
        return Err(Error::new(
            "stale_preview",
            "预览过程中目录发生变化，请重试",
        ));
    }
    let status = if parts.iter().all(|s| *s == "absent") {
        "no_source"
    } else if parts.contains(&"partial")
        || parts.contains(&"failed")
            && parts
                .iter()
                .any(|s| matches!(*s, "imported" | "unchanged" | "available"))
    {
        "partial"
    } else if parts.contains(&"failed") {
        "failed"
    } else if preview {
        "preview"
    } else if parts.contains(&"imported") {
        "imported"
    } else {
        "unchanged"
    };
    Ok(
        json!({"migration_status":status,"configuration":configuration,"history":history,
        "preview":preview,"preview_id":plan_id,"changes":changes,"decisions":decisions,"history_rows":history_rows,
        "settings_imported": settings_imported, "history_imported": history_imported,
        "warnings": warnings}),
    )
}

fn set_import_marker(settings: &mut Value, source: &str, field: &str) {
    if !settings["legacy_migrations"].is_object() {
        settings["legacy_migrations"] = json!({});
    }
    if !settings["legacy_migrations"][source].is_object() {
        settings["legacy_migrations"][source] = json!({});
    }
    settings["legacy_migrations"][source][field] = json!(true);
}

/// Revisit only settings that the earlier import did not understand. The
/// persisted document distinguishes a saved choice from a synthesized default.
fn upgrade_imported_settings(
    current: &mut Value,
    persisted: &Value,
    source: &str,
    values: &BTreeMap<String, String>,
    warnings: &mut Vec<String>,
) -> Result<(usize, bool)> {
    let markers = &current["legacy_migrations"][source];
    let needs_priorities = markers["source_priorities_imported"].as_bool() != Some(true);
    let needs_video_filter = markers["file_filter_imported"].as_bool() != Some(true);
    let needs_preferences = markers[EXPANDED_PREFERENCES_MARKER].as_bool() != Some(true);
    if !(needs_priorities || needs_video_filter || needs_preferences) {
        return Ok((0, false));
    }
    let mut count = 0;
    let mut mapped_sources = Map::new();
    if needs_priorities || needs_preferences {
        map_source_lists(values, &mut mapped_sources, warnings);
    }
    if needs_priorities {
        count += merge_source_priorities(current, &mut mapped_sources, warnings);
        if let Some(providers) = mapped_sources.get("providers") {
            let previous_order = values
                .get("CombTagsInfo_SourceItemList")
                .and_then(|raw| provider_preferences(raw).ok())
                .map(|(order, _)| json!(order));
            if persisted.get("providers").is_none()
                && previous_order.as_ref() == Some(&current["providers"])
            {
                current["providers"] = providers.clone();
                count += 1;
            } else if &current["providers"] != providers {
                warnings.push(
                    "独立来源顺序已升级；新版在线来源已有自定义选择，未重新启用已关闭的来源。"
                        .into(),
                );
            }
        }
        set_import_marker(current, source, "source_priorities_imported");
    }
    if needs_video_filter {
        if persisted.get("file_filter_ignore_video").is_none()
            && let Some(value) = values
                .get("FileFilterIgnoreVideoFile")
                .and_then(|value| boolean(value))
        {
            current["file_filter_ignore_video"] = json!(value);
            count += 1;
        }
        set_import_marker(current, source, "file_filter_imported");
    }
    if needs_preferences {
        let mut mapped = Map::new();
        count += map_added_preferences(values, current, &mut mapped, Some(persisted));
        if let Some(limits) = mapped_sources.remove("online_provider_search_limits") {
            mapped.insert("online_provider_search_limits".into(), limits);
        }
        // A zero byte cap was previously unsupported. Other cover limits
        // were handled by the original import.
        if values
            .get("PictureSizeLimitsKB")
            .and_then(|value| value.trim().parse::<u64>().ok())
            == Some(0)
        {
            mapped.insert("max_cover_bytes".into(), json!(0));
        }
        for (key, value) in mapped {
            if let Some(saved) = persisted.get(&key) {
                if saved != &value {
                    warnings.push(format!("新版 {key} 已保存，补迁时保留当前设置。"));
                }
            } else {
                current[&key] = value;
                count += 1;
            }
        }
        set_import_marker(current, source, EXPANDED_PREFERENCES_MARKER);
    }
    Ok((count, true))
}

fn read_config(path: &Path) -> Result<BTreeMap<String, String>> {
    let file = fs::File::open(path)?;
    if file.metadata()?.len() > MAX_CONFIG_BYTES as u64 {
        return Err(Error::new("xml", "旧配置超过 16 MiB"));
    }
    let mut bytes = Vec::new();
    file.take((MAX_CONFIG_BYTES + 1) as u64)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_CONFIG_BYTES {
        return Err(Error::new("xml", "旧配置超过 16 MiB"));
    }
    let text = if let Some((encoding, offset)) = encoding_rs::Encoding::for_bom(&bytes) {
        let (text, errors) = encoding.decode_without_bom_handling(&bytes[offset..]);
        if errors {
            return Err(Error::new("xml", "旧配置包含无效字符编码"));
        }
        text.into_owned()
    } else {
        String::from_utf8(bytes)
            .map_err(|_| Error::new("xml", "旧配置不是有效的 UTF-8/UTF-16 XML"))?
    };
    let values = read_xml(&text)?;
    if values.is_empty() {
        return Err(Error::new("xml", "未找到旧版 Settings 配置节点"));
    }
    Ok(values)
}

fn map_settings(
    current: &mut Value,
    values: &BTreeMap<String, String>,
    source: &Path,
    explicit_file_filter: bool,
    persisted: Option<&Value>,
    warnings: &mut Vec<String>,
) -> Result<usize> {
    let mut mapped = Map::new();
    if !explicit_file_filter
        && let Some(value) = values
            .get("FileFilterIgnoreVideoFile")
            .and_then(|value| boolean(value))
    {
        mapped.insert("file_filter_ignore_video".into(), json!(value));
    }
    for (old, new) in [
        ("ID3v2Version", "id3v2_version"),
        ("SaveTagsKeepUpdateTime", "keep_modified_time"),
        ("SaveLrcWhileSaveTags", "save_sidecar_lyrics"),
        ("SaveLrcFile", "save_sidecar_lyrics"),
        ("AlwaysShowIconInNofiArea", "always_show_tray_icon"),
        ("MinimizeToNotiArea", "minimize_to_tray"),
        ("SearchCondition_UseOnlyFilename", "search_use_filename"),
        ("SearchCondition_UseArtist", "search_use_artist"),
        ("SearchCondition_UseAlbum", "search_use_album"),
        ("CheckForUpdatesOnStartup", "check_updates_on_startup"),
    ] {
        if let Some(text) = values.get(old) {
            let value = if old == "ID3v2Version" {
                text.trim()
                    .parse::<u32>()
                    .ok()
                    .filter(|version| [3, 4].contains(version))
                    .map(|version| json!(version))
            } else {
                boolean(text).map(|value| json!(value))
            };
            if let Some(value) = value {
                mapped.entry(new.to_owned()).or_insert(value);
            } else {
                warnings.push(format!("旧配置 {old} 的值无效，保留新版默认值。"));
            }
        }
    }
    if let Some(text) = values
        .get("SaveLrcFileDefaultEncoding")
        .or_else(|| values.get("SaveLrcFileEncoding"))
    {
        let alias = match text.trim().to_ascii_lowercase().as_str() {
            "unicode" => "utf-16le",
            "utf-8-bom" => "utf-8",
            _ => text.trim(),
        };
        if let Some(encoding) = encoding_rs::Encoding::for_label(alias.as_bytes()) {
            mapped.insert(
                "lyrics_encoding".into(),
                json!(encoding.name().to_ascii_lowercase()),
            );
        } else {
            warnings.push(format!("旧歌词编码 {text} 无法识别，保留新版编码设置。"));
        }
    }
    if let Some(language) = values
        .get("Language")
        .filter(|value| !value.trim().is_empty())
    {
        let language = match language.trim() {
            "zh-CHS" => "zh-CN",
            "zh-CHT" => "zh-TW",
            "en" => "en-US",
            other => other,
        };
        if matches!(language, "zh-CN" | "zh-TW" | "en-US") {
            mapped.insert("language".into(), json!(language));
        } else {
            warnings.push("旧语言选项无法识别，保留新版语言。".into())
        }
    }
    if let Some(country) = values.get("ItunesSearchParams_Country") {
        let country = country.trim();
        if country.len() == 2 && country.bytes().all(|byte| byte.is_ascii_alphabetic()) {
            mapped.insert("itunes_country".into(), json!(country.to_ascii_uppercase()));
        } else {
            warnings.push("旧 iTunes 地区不是有效的两字母国家代码，保留新版地区设置。".into());
        }
    }
    if let Some(directory) = values.get("SaveLrcDirectory") {
        let directory = directory.trim();
        if directory.contains('\0') {
            warnings.push("旧歌词导出目录包含无效字符，保留新版目录设置。".into());
        } else {
            let directory = if directory.is_empty() {
                String::new()
            } else if Path::new(directory).is_absolute() {
                directory.to_owned()
            } else {
                // v1 resolves relative paths from the program's working directory.
                // v2 resolves them from the audio directory, so fix the old base.
                source.join(directory).to_string_lossy().into_owned()
            };
            mapped.insert("lyrics_directory".into(), json!(directory));
        }
    }
    if let Some(format) = values.get("SaveLrcFilenameFormat") {
        let pattern = match format.trim() {
            "" | "SameAsSongFileName" => Some("{filename}"),
            "Artist_Title" => Some("{artist} - {title}"),
            "Title_Artist" => Some("{title} - {artist}"),
            _ => None,
        };
        if let Some(pattern) = pattern {
            mapped.insert("lyrics_filename_pattern".into(), json!(pattern));
        } else {
            warnings.push(format!(
                "旧歌词文件名规则 {format} 无法识别，已保留原始配置，继续使用新版规则。"
            ));
        }
    }
    if let Some(enabled) = values
        .get("LyricDownload_DownloadTrans_Enable")
        .and_then(|value| boolean(value))
    {
        let format = values
            .get("LyricDownload_DownloadTrans_LyricFormat")
            .and_then(|value| value.trim().parse::<u32>().ok())
            .unwrap_or(0);
        let translation_only = values
            .get("LyricDownload_DownloadTrans_DontDownloadOrigLyric")
            .and_then(|value| boolean(value))
            .unwrap_or(false);
        let mode = if !enabled {
            Some("original")
        } else if format == 3 && translation_only {
            // v1 swaps the two texts before applying "don't download original".
            Some("original")
        } else if translation_only {
            Some("translation")
        } else {
            match format {
                0 => Some("same_line"),
                1 => Some("interleave"),
                2 => Some("delayed_translation"),
                3 => Some("translation_first"),
                _ => None,
            }
        };
        if let Some(mode) = mode {
            mapped.insert("lyric_translation_mode".into(), json!(mode));
        } else {
            warnings.push(format!(
                "旧翻译歌词格式 {format} 无法识别，已保留原始配置及新版选择。"
            ));
        }
    }
    if let Some(connector) = values.get("ConnectorsLyricAndTLyric") {
        // DatabaseMapper.PostContainer treats null/whitespace as a single space.
        let connector = if connector.trim().is_empty() {
            " "
        } else {
            connector.as_str()
        };
        mapped.insert("lyric_translation_connector".into(), json!(connector));
    }
    let added_options = map_added_preferences(values, current, &mut mapped, persisted);
    for (old, new, multiplier, maximum) in [
        (
            "PictureSizeLimitsKB",
            "max_cover_bytes",
            1024u64,
            104_857_600u64,
        ),
        ("PictureResolutionLimits", "cover_max_dimension", 1, 8192),
    ] {
        if let Some(text) = values.get(old) {
            let minimum = if multiplier == 1024 { 1024 } else { 32 };
            match text
                .trim()
                .parse::<u64>()
                .ok()
                .and_then(|value| value.checked_mul(multiplier))
            {
                Some(value) if (minimum..=maximum).contains(&value) => {
                    mapped.insert(new.into(), json!(value));
                }
                Some(0) if multiplier == 1024 => {
                    mapped.insert(new.into(), json!(0));
                }
                Some(0) => warnings.push(format!(
                    "旧配置 {old}=0 表示不限制，已保留原值；新版继续使用封面大小/分辨率上限。"
                )),
                _ => warnings.push(format!("旧配置 {old} 超出新版允许范围，保留新版封面限制。")),
            }
        }
    }
    map_source_lists(values, &mut mapped, warnings);
    let default_values = settings::defaults();
    let mut count = added_options + merge_source_priorities(current, &mut mapped, warnings);
    for (key, value) in mapped {
        if current[&key] == value {
            count += 1;
            continue;
        }
        if persisted.is_some_and(|v| v.get(&key).is_some())
            || !current[&key].is_null() && current[&key] != default_values[&key]
        {
            warnings.push(format!(
                "新版 {key} 已有自定义值，已保留；旧值可在 legacy_settings 中查看。"
            ));
            continue;
        }
        current[&key] = value;
        count += 1;
    }
    Ok(count)
}

fn map_added_preferences(
    values: &BTreeMap<String, String>,
    current: &mut Value,
    mapped: &mut Map<String, Value>,
    persisted: Option<&Value>,
) -> usize {
    let mut count = 0;
    for (old, new, max_length) in [
        ("ConnectorsArtists", "artist_connector", 20),
        ("IgnoreCheckSpecAppVersion", "ignored_update_version", 32),
        ("FilterListViewKeyword", "file_filter_text", 4096),
    ] {
        if let Some(value) = values.get(old).filter(|value| {
            value.chars().count() <= max_length && !value.chars().any(char::is_control)
        }) {
            mapped.insert(new.into(), json!(value));
        }
    }
    if let Some(value) = values
        .get("WebSearchItemsLimit")
        .and_then(|text| text.trim().parse::<usize>().ok())
        .filter(|limit| (1..=music_tag_providers::MAX_SEARCH_LIMIT).contains(limit))
    {
        mapped.insert("online_search_limit".into(), json!(value));
    }
    if let Some(format) = values.get("PictureFormatLimits") {
        match format.trim().to_ascii_lowercase().as_str() {
            "auto" => {
                mapped.insert("cover_write_format".into(), json!("auto"));
            }
            "jpg" | "jpeg" => {
                mapped.insert("cover_write_format".into(), json!("jpeg"));
            }
            _ => {}
        }
    }
    if let Some(field) = values.get("FilterListViewType") {
        let field = match field.trim().to_ascii_lowercase().as_str() {
            "filename" => "name".to_owned(),
            "tracknumber" => "track".to_owned(),
            "discnumber" => "disc".to_owned(),
            "date" => "year".to_owned(),
            field => field.to_owned(),
        };
        if matches!(
            field.as_str(),
            "any"
                | "name"
                | "title"
                | "artist"
                | "album"
                | "albumartist"
                | "year"
                | "track"
                | "disc"
                | "genre"
                | "composer"
                | "lyricist"
                | "comment"
                | "lyrics"
                | "path"
        ) {
            mapped.insert("file_filter_field".into(), json!(field));
        }
    }
    if let Some(raw) = values.get("MainFormPosSizeInfo")
        && let Ok(value) = serde_json::from_str::<Value>(raw)
        && let Some((x, y)) = legacy_pair(&value["Location"], "X", "Y")
        && let Some((width, height)) = legacy_pair(&value["Size"], "Width", "Height")
        && width >= 300
        && height >= 240
    {
        mapped.insert("window_placement".into(), json!({"X":x,"Y":y,"Width":width,"Height":height,"Maximized":value["Maximized"].as_bool().unwrap_or(false)}));
    }
    let mut clean = Map::new();
    for (old, new) in [
        ("LyricDownload_ReformatTimetag", "normalize_timestamps"),
        ("LyricDownload_RemoveTimetag", "remove_timestamps"),
        ("LyricDownload_DeleteLinesOfBlankText", "remove_blank_lines"),
        ("LyricDownload_DeleteHeadTag", "remove_headers"),
    ] {
        if let Some(value) = values.get(old).and_then(|value| boolean(value)) {
            clean.insert(new.into(), json!(value));
        }
    }
    if let Some(script) = values
        .get("LyricDownload_DownloadTrans_ChineseConvMode")
        .and_then(|value| match value.trim() {
            "0" => Some("keep"),
            "1" => Some("simplified"),
            "2" => Some("traditional"),
            _ => None,
        })
    {
        clean.insert("translation_script".into(), json!(script));
    }
    if !clean.is_empty() {
        for key in ["online_application_options", "auto_match_options"] {
            if let Some(options) = current[key].as_object_mut() {
                let cleanup = options.entry("lyric_cleanup").or_insert_with(|| json!({}));
                if let Some(object) = cleanup.as_object_mut() {
                    let mut changed = false;
                    for (field, value) in &clean {
                        let may_import = if let Some(saved) = persisted {
                            saved[key]["lyric_cleanup"].get(field).is_none()
                        } else {
                            object.get(field).is_none_or(|existing| {
                                existing == &json!(false) || existing == "keep"
                            })
                        };
                        if may_import && object.get(field) != Some(value) {
                            object.insert(field.clone(), value.clone());
                            changed = true;
                        }
                    }
                    count += usize::from(changed);
                }
            }
        }
    }
    count
}

fn legacy_pair(value: &Value, first: &str, second: &str) -> Option<(i32, i32)> {
    if let Some(text) = value.as_str() {
        let (a, b) = text.split_once(',')?;
        return Some((a.trim().parse().ok()?, b.trim().parse().ok()?));
    }
    Some((
        i32::try_from(value[first].as_i64()?).ok()?,
        i32::try_from(value[second].as_i64()?).ok()?,
    ))
}

fn map_source_lists(
    values: &BTreeMap<String, String>,
    mapped: &mut Map<String, Value>,
    warnings: &mut Vec<String>,
) {
    let mut priorities = Map::new();
    let mut providers = Vec::<String>::new();
    let mut limits = Map::new();
    // v1 text priorities applied to the whole text record, so the same order
    // initializes each of the eight independently configurable text fields.
    for (key, fields) in [
        (
            "CombTagsInfo_SourceItemList",
            &[
                "TITLE",
                "ARTIST",
                "ALBUM",
                "DATE",
                "TRACKNUMBER",
                "DISCNUMBER",
                "GENRE",
                "COMMENT",
            ][..],
        ),
        ("LyricInfo_SourceItemList", &["LYRICS"][..]),
        ("PictureInfo_SourceItemList", &["COVER"][..]),
    ] {
        let Some(raw) = values.get(key) else {
            continue;
        };
        match provider_preferences(raw) {
            Ok((mut order, unsupported)) => {
                if raw.trim().is_empty() && key == "LyricInfo_SourceItemList" {
                    order.push("kugou".into()); // actual v1 lyric default
                }
                for field in fields {
                    priorities.insert((*field).into(), json!(order));
                }
                for provider in order {
                    if !providers.contains(&provider) {
                        providers.push(provider);
                    }
                }
                if !unsupported.is_empty() {
                    warnings.push(format!(
                        "旧来源 {key} 启用的 {} 尚无可用适配，原配置保留。",
                        unsupported.join("、")
                    ));
                }
                if !raw.trim().is_empty()
                    && let Ok(items) = serde_json::from_str::<Vec<Value>>(raw)
                {
                    for item in items {
                        if item["Enabled"]
                            .as_bool()
                            .or_else(|| item["Enabled"].as_str().and_then(boolean))
                            != Some(true)
                        {
                            continue;
                        }
                        let source = item["Src"]
                            .as_str()
                            .map(str::to_owned)
                            .unwrap_or_else(|| item["Src"].to_string());
                        let Some(provider) = legacy_provider(&source) else {
                            continue;
                        };
                        let Some(limit) = item["WebSearchItemsLimit"]
                            .as_u64()
                            .or_else(|| {
                                item["WebSearchItemsLimit"]
                                    .as_str()
                                    .and_then(|value| value.trim().parse().ok())
                            })
                            .filter(|limit| *limit != 0)
                        else {
                            continue;
                        };
                        if limit <= music_tag_providers::MAX_SEARCH_LIMIT as u64 {
                            if let Some(previous) = limits.get(provider).and_then(Value::as_u64) {
                                if previous != limit {
                                    warnings.push(format!("旧 {provider} 的启用条数有冲突，{key} 为 {limit}。按组合资料、歌词、封面顺序采用首个启用值 {previous}。"))
                                }
                            } else {
                                limits.insert(provider.to_owned(), json!(limit));
                            }
                        } else {
                            warnings.push(format!(
                                "旧 {provider} 来源的条数 {limit} 超出新版范围，原值已保留。"
                            ));
                        }
                    }
                }
            }
            Err(error) => warnings.push(format!(
                "旧来源 {key} 未转换：{error}；其余来源列表继续导入。"
            )),
        }
    }
    if !priorities.is_empty() {
        mapped.insert("source_field_priority".into(), Value::Object(priorities));
        mapped.insert("providers".into(), json!(providers));
    }
    if !limits.is_empty() {
        mapped.insert(
            "online_provider_search_limits".into(),
            Value::Object(limits),
        );
    }
}

fn merge_source_priorities(
    current: &mut Value,
    mapped: &mut Map<String, Value>,
    warnings: &mut Vec<String>,
) -> usize {
    let Some(imported) = mapped.remove("source_field_priority") else {
        return 0;
    };
    let Some(imported) = imported.as_object() else {
        return 0;
    };
    let mut current_priorities = current["source_field_priority"]
        .as_object()
        .cloned()
        .unwrap_or_default();
    let mut count = 0;
    for (field, order) in imported {
        if let Some(existing) = current_priorities.get(field) {
            if existing != order {
                warnings.push(format!(
                    "新版 {field} 已有自定义来源顺序，已保留；旧顺序可在 legacy_settings 查看。"
                ));
            }
        } else {
            current_priorities.insert(field.clone(), order.clone());
            count += 1;
        }
    }
    current["source_field_priority"] = Value::Object(current_priorities);
    count
}

fn boolean(value: &str) -> Option<bool> {
    if value.trim().eq_ignore_ascii_case("true") {
        Some(true)
    } else if value.trim().eq_ignore_ascii_case("false") {
        Some(false)
    } else {
        None
    }
}

fn provider_preferences(raw: &str) -> std::result::Result<(Vec<String>, Vec<String>), String> {
    if raw.trim().is_empty() {
        return Ok((vec!["netease".into(), "qq".into()], vec![]));
    }
    let items: Vec<Value> = serde_json::from_str(raw).map_err(|error| error.to_string())?;
    if items.len() > 64 {
        return Err("来源数量超限".into());
    }
    let mut enabled = Vec::new();
    let mut unsupported = Vec::new();
    for (index, item) in items.into_iter().enumerate() {
        if !item.is_object() {
            return Err("来源记录不是对象".into());
        }
        let is_enabled = item["Enabled"]
            .as_bool()
            .or_else(|| item["Enabled"].as_str().and_then(boolean))
            .ok_or("来源缺少 Enabled")?;
        if !is_enabled {
            continue;
        }
        let raw = item.get("Src").ok_or("来源缺少 Src")?;
        let source = raw
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| raw.to_string());
        let provider = legacy_provider(&source);
        if let Some(provider) = provider {
            enabled.push((item["Seq"].as_i64().unwrap_or(index as i64), provider));
        } else {
            unsupported.push(
                match source.as_str() {
                    "2" => "虾米",
                    "4" => "MiniLyrics",
                    _ => &source,
                }
                .to_owned(),
            );
        }
    }
    enabled.sort_by_key(|(sequence, _)| *sequence);
    let mut seen = HashSet::new();
    Ok((
        enabled
            .into_iter()
            .filter(|&(_, provider)| seen.insert(provider))
            .map(|(_, provider)| provider.to_owned())
            .collect(),
        unsupported,
    ))
}

fn legacy_provider(source: &str) -> Option<&'static str> {
    match source.to_ascii_lowercase().as_str() {
        "0" | "music163" | "netease" => Some("netease"),
        "1" | "qq" => Some("qq"),
        "3" | "kugou" => Some("kugou"),
        "5" | "itunes" => Some("itunes"),
        "6" | "lastfm" | "last.fm" => Some("lastfm"),
        "7" | "brainz" | "musicbrainz" => Some("musicbrainz"),
        "8" | "vgmdb" => Some("vgmdb"),
        "9" | "kuwo" => Some("kuwo"),
        _ => None,
    }
}

fn path_key(path: &str) -> String {
    if !cfg!(windows) {
        return path.to_owned();
    }
    path.trim()
        .trim_start_matches(r"\\?\")
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_lowercase()
}

struct HistoryRecord {
    serial: Option<String>,
    path: String,
    created_at: String,
    tags: String,
}
struct HistoryOutcome {
    status: &'static str,
    imported: usize,
    warnings: Vec<String>,
}

fn import_history(root: &Path, database: &Path, source: &Path) -> Result<HistoryOutcome> {
    let old = Connection::open_with_flags(
        database,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    old.busy_timeout(std::time::Duration::from_secs(5))?;
    old.execute_batch("PRAGMA query_only=ON;")?;
    let exists: bool = old.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='tagshistory')",
        [],
        |row| row.get(0),
    )?;
    if !exists {
        return Ok(HistoryOutcome {
            status: "absent",
            imported: 0,
            warnings: vec!["MusicTag.db 中没有旧版 tagshistory 表，未发现可导入的旧历史。".into()],
        });
    }
    let mut columns = old.prepare("PRAGMA table_info(tagshistory)")?;
    let names = columns
        .query_map([], |row| row.get::<_, String>(1))?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let column = |choices: &[&str]| {
        names.iter().position(|name| {
            choices
                .iter()
                .any(|choice| name.eq_ignore_ascii_case(choice))
        })
    };
    let path_index = column(&["filepath", "path", "filename"])
        .ok_or_else(|| Error::new("migration", "旧历史缺少文件路径列"))?;
    let time_index = column(&["createtime", "created_at", "ctime"])
        .ok_or_else(|| Error::new("migration", "旧历史缺少创建时间列；为避免伪造时间，未导入"))?;
    let serial_index = column(&["serial"]);
    let mut statement = old.prepare("SELECT * FROM tagshistory")?;
    let mut rows = statement.query([])?;
    let mut records = Vec::new();
    let mut invalid = 0usize;
    let mut examined = 0usize;
    while let Some(row) = rows.next()? {
        examined += 1;
        if examined > MAX_HISTORY_ROWS {
            return Err(Error::new(
                "migration",
                "旧历史超过 200000 条限制，未写入任何历史",
            ));
        }
        match history_record(row, &names, path_index, time_index, serial_index) {
            Ok(Some(record)) => records.push(record),
            Ok(None) | Err(_) => invalid += 1,
        }
    }
    drop(rows);
    drop(statement);
    drop(columns);
    drop(old);
    // v1's STRFTIME(...,'NOW') values are UTC, not the local timezone.
    records.sort_by(|a, b| {
        a.created_at
            .cmp(&b.created_at)
            .then_with(|| {
                a.serial
                    .as_deref()
                    .and_then(|value| value.parse::<i64>().ok())
                    .cmp(
                        &b.serial
                            .as_deref()
                            .and_then(|value| value.parse::<i64>().ok()),
                    )
            })
            .then_with(|| a.serial.cmp(&b.serial))
    });
    let mut target = store::connect(root)?;
    let transaction = target.transaction()?;
    transaction.execute_batch(
        "CREATE TABLE IF NOT EXISTS legacy_history_imports (
        source TEXT NOT NULL, record_key TEXT NOT NULL, target_id INTEGER NOT NULL,
        PRIMARY KEY(source,record_key));",
    )?;
    let source_key = path_key(&fs::canonicalize(database)?.to_string_lossy());
    let old_source_key = source.to_string_lossy().into_owned();
    let previous_import: Option<String> = transaction
        .query_row(
            "SELECT imported_at FROM migrations WHERE source=?1",
            [&old_source_key],
            |row| row.get(0),
        )
        .optional()?;
    let mut imported = 0usize;
    let mut skipped = 0usize;
    let mut repaired = 0usize;
    for record in records {
        let file_key = store::path_key(&record.path);
        let record_key = match &record.serial {
            Some(serial) if !serial.is_empty() => format!("serial:{serial}"),
            _ => serde_json::to_string(&json!([
                path_key(&record.path),
                record.created_at,
                record.tags
            ]))?,
        };
        if transaction.query_row(
            "SELECT EXISTS(SELECT 1 FROM legacy_history_imports WHERE source=?1 AND record_key=?2)",
            params![source_key, record_key],
            |row| row.get::<_, bool>(0),
        )? {
            skipped += 1;
            continue;
        }
        let identical: Option<i64> = transaction.query_row("SELECT h.id FROM history h WHERE h.path_key=?1 AND h.tags=?2 AND julianday(h.created_at)=julianday(?3)
            AND NOT EXISTS(SELECT 1 FROM legacy_history_imports l WHERE l.source=?4 AND l.target_id=h.id)
            ORDER BY h.id LIMIT 1", params![file_key, record.tags, record.created_at, source_key], |row| row.get(0)).optional()?;
        let id = if let Some(id) = identical {
            skipped += 1;
            id
        } else {
            // Repair only source-marked rows from the initial v2 importer, with
            // no backup/fingerprint and a timestamp near the original import.
            let earlier: Option<i64> = if let Some(import_time) = &previous_import {
                transaction.query_row("SELECT h.id FROM history h WHERE h.path_key=?1 AND h.tags=?2
                    AND h.backup_path IS NULL AND h.fingerprint_size IS NULL AND h.fingerprint_mtime IS NULL
                    AND julianday(h.created_at) BETWEEN julianday(?3)-10.0/1440.0 AND julianday(?3)+1.0/86400.0
                    AND NOT EXISTS(SELECT 1 FROM legacy_history_imports l WHERE l.target_id=h.id)
                    ORDER BY h.id LIMIT 1", params![file_key, record.tags, import_time], |row| row.get(0)).optional()?
            } else {
                None
            };
            if let Some(id) = earlier {
                transaction.execute(
                    "UPDATE history SET created_at=?1,operation_state='imported' WHERE id=?2",
                    params![record.created_at, id],
                )?;
                repaired += 1;
                id
            } else {
                transaction.execute(
                    "INSERT INTO history(path,path_key,created_at,tags,operation_state) VALUES(?1,?2,?3,?4,'imported')",
                    params![record.path, file_key, record.created_at, record.tags],
                )?;
                imported += 1;
                transaction.last_insert_rowid()
            }
        };
        transaction.execute(
            "INSERT INTO legacy_history_imports(source,record_key,target_id) VALUES(?1,?2,?3)",
            params![source_key, record_key, id],
        )?;
    }
    transaction.execute(
        "INSERT OR IGNORE INTO migrations(source,imported_at) VALUES(?1,?2)",
        params![
            format!("legacy-history-v2:{source_key}"),
            Utc::now().to_rfc3339()
        ],
    )?;
    transaction.commit()?;
    let mut warnings = Vec::new();
    if invalid > 0 {
        warnings.push(format!(
            "旧历史有 {invalid} 条路径、时间或标签字段无效，已跳过，其余记录按原 UTC 时间导入。"
        ));
    }
    if skipped > 0 {
        warnings.push(format!(
            "已跳过 {skipped} 条已导入或内容相同的旧历史，避免重复。"
        ));
    }
    if repaired > 0 {
        warnings.push(format!(
            "已修复 {repaired} 条早期导入历史的创建时间，恢复为旧版记录时间。"
        ));
    }
    let status = if invalid > 0 && imported + repaired + skipped == 0 {
        "failed"
    } else if invalid > 0 {
        "partial"
    } else if imported + repaired > 0 {
        "imported"
    } else {
        "unchanged"
    };
    Ok(HistoryOutcome {
        status,
        imported,
        warnings,
    })
}

fn history_record(
    row: &rusqlite::Row<'_>,
    names: &[String],
    path_index: usize,
    time_index: usize,
    serial_index: Option<usize>,
) -> Result<Option<HistoryRecord>> {
    let path = column_text(row, path_index)?;
    let time = column_text(row, time_index)?;
    let Some(created_at) = time.as_deref().and_then(normalize_time) else {
        return Ok(None);
    };
    let Some(path) = path.filter(|path| !path.trim().is_empty() && !path.contains('\0')) else {
        return Ok(None);
    };
    let mut tags = BTreeMap::<String, Vec<String>>::new();
    for (index, name) in names.iter().enumerate() {
        let key = match name.to_ascii_lowercase().as_str() {
            "title" => "TITLE",
            "artist" => "ARTIST",
            "album" => "ALBUM",
            "year" => "DATE",
            "trackstr" | "track" => "TRACKNUMBER",
            "discstr" | "disc" => "DISCNUMBER",
            "genre" => "GENRE",
            "albumartist" => "ALBUMARTIST",
            "composer" => "COMPOSER",
            "comment" => "COMMENT",
            "lyrics" => "LYRICS",
            _ => continue,
        };
        if let Some(text) = column_text(row, index)?.filter(|text| !text.is_empty()) {
            tags.insert(key.into(), vec![text]);
        }
    }
    Ok(Some(HistoryRecord {
        serial: serial_index
            .map(|index| column_text(row, index))
            .transpose()?
            .flatten(),
        path,
        created_at,
        tags: serde_json::to_string(&tags)?,
    }))
}

fn column_text(row: &rusqlite::Row<'_>, index: usize) -> Result<Option<String>> {
    Ok(match row.get_ref(index)? {
        ValueRef::Null => None,
        ValueRef::Text(text) => Some(
            std::str::from_utf8(text)
                .map_err(|_| Error::new("migration", "旧数据库包含无效 UTF-8 文本"))?
                .to_owned(),
        ),
        ValueRef::Integer(value) => Some(value.to_string()),
        ValueRef::Real(value) => Some(value.to_string()),
        ValueRef::Blob(_) => {
            return Err(Error::new(
                "migration",
                "旧历史字段为二进制，未执行推测性转换",
            ));
        }
    })
}

fn normalize_time(text: &str) -> Option<String> {
    let text = text.trim();
    if let Ok(time) = DateTime::parse_from_rfc3339(text) {
        return Some(
            time.with_timezone(&Utc)
                .to_rfc3339_opts(SecondsFormat::Millis, true),
        );
    }
    ["%Y-%m-%d %H:%M:%S%.f", "%Y-%m-%dT%H:%M:%S%.f"]
        .into_iter()
        .find_map(|format| NaiveDateTime::parse_from_str(text, format).ok())
        .map(|time| time.and_utc().to_rfc3339_opts(SecondsFormat::Millis, true))
}

/// Custom v1 XML plus conventional .NET exports; DTDs are never resolved.
fn read_xml(text: &str) -> Result<BTreeMap<String, String>> {
    let mut reader = Reader::from_str(text);
    reader.config_mut().trim_text(false);
    let mut values = BTreeMap::new();
    let mut stack = Vec::<(String, String)>::new();
    let mut conventional_name: Option<String> = None;
    let machine = std::env::var("COMPUTERNAME").unwrap_or_default();
    loop {
        match reader
            .read_event()
            .map_err(|error| Error::new("xml", error.to_string()))?
        {
            Event::Start(tag) => {
                if stack.len() >= 64 {
                    return Err(Error::new("xml", "旧配置 XML 嵌套过深"));
                }
                let name = String::from_utf8_lossy(tag.name().as_ref()).into_owned();
                if name == "setting" {
                    conventional_name = None;
                    for attribute in tag.attributes() {
                        let attribute =
                            attribute.map_err(|error| Error::new("xml", error.to_string()))?;
                        if attribute.key.as_ref() == b"name" {
                            conventional_name = Some(
                                attribute
                                    .decode_and_unescape_value(reader.decoder())
                                    .map_err(|error| Error::new("xml", error.to_string()))?
                                    .into_owned(),
                            );
                        }
                    }
                }
                stack.push((name, String::new()));
            }
            Event::Empty(tag) => {
                if stack.first().is_some_and(|(name, _)| name == "Settings") && stack.len() == 1 {
                    values.insert(
                        String::from_utf8_lossy(tag.name().as_ref()).into_owned(),
                        String::new(),
                    );
                }
            }
            Event::Text(text) => {
                if let Some((_, value)) = stack.last_mut() {
                    value.push_str(
                        &text
                            .decode()
                            .map_err(|error| Error::new("xml", error.to_string()))?,
                    );
                }
            }
            Event::CData(text) => {
                if let Some((_, value)) = stack.last_mut() {
                    value.push_str(
                        &text
                            .decode()
                            .map_err(|error| Error::new("xml", error.to_string()))?,
                    );
                }
            }
            Event::GeneralRef(entity) => {
                let name = entity
                    .decode()
                    .map_err(|error| Error::new("xml", error.to_string()))?;
                let escaped = format!("&{name};");
                let decoded = quick_xml::escape::unescape(&escaped)
                    .map_err(|error| Error::new("xml", error.to_string()))?;
                if let Some((_, value)) = stack.last_mut() {
                    value.push_str(&decoded);
                }
            }
            Event::End(_) => {
                let Some((name, value)) = stack.pop() else {
                    return Err(Error::new("xml", "XML 节点不匹配"));
                };
                if stack.first().is_some_and(|(name, _)| name == "Settings") {
                    if stack.len() == 1 {
                        values.insert(name.clone(), value.clone());
                    } else if stack.len() == 2 {
                        values.insert(format!("{}/{name}", stack[1].0), value.clone());
                        if !machine.is_empty() && stack[1].0.eq_ignore_ascii_case(&machine) {
                            values.entry(name.clone()).or_insert(value.clone());
                        }
                    }
                }
                if name == "value"
                    && let Some(key) = &conventional_name
                {
                    values.insert(key.clone(), value);
                }
                if name == "setting" {
                    conventional_name = None;
                }
                if values.len() > 4096 {
                    return Err(Error::new("xml", "旧配置项目数量超限"));
                }
            }
            Event::DocType(_) => return Err(Error::new("xml", "不支持带 DTD 的旧配置")),
            Event::Eof => {
                if !stack.is_empty() {
                    return Err(Error::new("xml", "旧配置 XML 被截断"));
                }
                break;
            }
            _ => {}
        }
    }
    Ok(values)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn imports_xml_without_losing_unicode_or_entities() {
        let values=read_xml(r#"<configuration><setting name="Language"><value>中文 &amp; English</value></setting></configuration>"#).unwrap();
        assert_eq!(values["Language"], "中文 & English");
    }

    #[test]
    fn earlier_import_backfills_new_preferences_once_and_keeps_saved_choices() {
        let scratch = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../.build/migration-tests")
            .join(crate::unique_id());
        let root = scratch.join("state");
        let source = scratch.join("legacy");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&source).unwrap();
        let key = path_key(&fs::canonicalize(&source).unwrap().to_string_lossy());
        fs::write(
            source.join("MusicTag.config"),
            r#"<configuration><userSettings><MusicTag>
                <setting name="ConnectorsArtists"><value> &amp; </value></setting>
                <setting name="FilterListViewType"><value>FileName</value></setting>
                <setting name="FilterListViewKeyword"><value>现场</value></setting>
                <setting name="FileFilterIgnoreVideoFile"><value>True</value></setting>
                <setting name="PictureFormatLimits"><value>JPG</value></setting>
                <setting name="PictureSizeLimitsKB"><value>0</value></setting>
                <setting name="LyricDownload_ReformatTimetag"><value>True</value></setting>
                <setting name="LyricDownload_RemoveTimetag"><value>True</value></setting>
                <setting name="LyricDownload_DeleteHeadTag"><value>True</value></setting>
                <setting name="LyricDownload_DownloadTrans_ChineseConvMode"><value>2</value></setting>
                <setting name="CombTagsInfo_SourceItemList"><value>[{"Src":0,"Enabled":true,"Seq":1,"WebSearchItemsLimit":7}]</value></setting>
            </MusicTag></userSettings></configuration>"#,
        )
        .unwrap();
        let mut saved = json!({
            "artist_connector":"; ",
            "max_cover_bytes": 4096,
            "providers":["itunes"],
            "online_application_options":{
                "lyric_translation_mode":"same_line",
                "lyric_cleanup":{"remove_timestamps":false,"translation_script":"simplified"}
            }
        });
        for marker in [
            "settings_imported",
            "source_priorities_imported",
            "file_filter_imported",
        ] {
            set_import_marker(&mut saved, &key, marker);
        }
        let state_file = root.join("MusicTag.settings.json");
        fs::write(&state_file, serde_json::to_vec(&saved).unwrap()).unwrap();

        let result = import(&root, &source).unwrap();
        assert_eq!(result["settings_imported"], 6, "{result}");
        let settings = settings::read(&root).unwrap();
        assert_eq!(settings["artist_connector"], "; ");
        assert_eq!(settings["max_cover_bytes"], 4096);
        assert_eq!(settings["cover_write_format"], "jpeg");
        assert_eq!(settings["file_filter_field"], "name");
        assert_eq!(settings["file_filter_text"], "现场");
        assert_eq!(settings["file_filter_ignore_video"], false);
        assert_eq!(settings["providers"], json!(["itunes"]));
        assert_eq!(settings["online_provider_search_limits"]["netease"], 7);
        assert_eq!(
            settings["online_application_options"]["lyric_cleanup"],
            json!({"normalize_timestamps":true,"remove_timestamps":false,"remove_headers":true,"translation_script":"simplified"})
        );
        assert_eq!(
            settings["online_application_options"]["lyric_translation_mode"],
            "same_line"
        );
        assert_eq!(
            settings["auto_match_options"]["lyric_cleanup"]["translation_script"],
            "traditional"
        );
        assert_eq!(
            settings["legacy_migrations"][&key][EXPANDED_PREFERENCES_MARKER],
            true
        );

        let previous = fs::read(&state_file).unwrap();
        let repeat = import(&root, &source).unwrap();
        assert_eq!(repeat["settings_imported"], 0, "{repeat}");
        assert_eq!(fs::read(state_file).unwrap(), previous);
    }
}
