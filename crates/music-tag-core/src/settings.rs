use crate::error::{Error, Result};
use serde_json::{Value, json};
use std::{fs, path::Path};

pub fn defaults() -> Value {
    json!({
        "recursive": true, "id3v2_version": 3, "keep_modified_time": false,
        "backup_enabled": true, "history_limit": 20,
        "providers": ["netease", "qq", "musicbrainz", "itunes"],
        "online_search_limit": 15, "online_provider_search_limits": {},
        "source_field_priority": {}, "composition_mode":"fill_empty",
        "online_application_options": crate::online_application::ApplicationOptions::default(),
        "auto_match_options": crate::online_application::ApplicationOptions::default(),
        "file_filter_ignore_video":false,
        "lastfm_api_key":"",
        "itunes_country":"US","search_use_filename":false,"search_use_artist":true,"search_use_album":true,
        "language": "zh-CN", "theme": "system",
        "always_show_tray_icon":false,"minimize_to_tray":false,
        "max_cover_bytes": 20971520, "cover_max_dimension": 1600,
        "cover_write_format": "auto", "cover_write_quality": 90,
        "artist_connector": "; ", "check_updates_on_startup": false, "ignored_update_version": "",
        "lyrics_encoding": "utf-8", "save_sidecar_lyrics": false,
        "lyrics_directory":"", "lyrics_filename_pattern":"{filename}",
        "lyric_translation_mode":"original","lyric_translation_connector":" / "
    })
}

pub(crate) fn retired_source_key(key: &str) -> bool {
    let key = key.rsplit('/').next().unwrap_or(key);
    key.eq_ignore_ascii_case("workspaces") || key.eq_ignore_ascii_case("excluded_paths")
}

// Legacy library paths are deliberately ignored, including raw import data.
// Reading settings does not rewrite the user's existing configuration file.
fn strip_retired_sources(settings: &mut Value) {
    let Some(object) = settings.as_object_mut() else {
        return;
    };
    object.retain(|key, _| !retired_source_key(key));
    if let Some(raw) = object
        .get_mut("legacy_settings")
        .and_then(Value::as_object_mut)
    {
        raw.retain(|key, _| !retired_source_key(key));
    }
    if let Some(imports) = object
        .get_mut("legacy_migrations")
        .and_then(Value::as_object_mut)
    {
        for markers in imports.values_mut().filter_map(Value::as_object_mut) {
            markers.remove("workspaces_imported");
        }
    }
}

pub fn read(root: &Path) -> Result<Value> {
    let path = root.join("MusicTag.settings.json");
    let mut settings = defaults();
    if path.exists() {
        let saved: Value = serde_json::from_slice(&fs::read(path)?)?;
        let obj = saved
            .as_object()
            .ok_or_else(|| Error::new("settings", "设置文件必须是 JSON 对象"))?;
        settings.as_object_mut().unwrap().extend(obj.clone());
    }
    strip_retired_sources(&mut settings);
    Ok(settings)
}

pub fn save(root: &Path, updates: &Value) -> Result<Value> {
    let obj = updates
        .as_object()
        .ok_or_else(|| Error::new("settings", "settings 必须是对象"))?;
    let mut settings = read(root)?;
    settings.as_object_mut().unwrap().extend(obj.clone());
    strip_retired_sources(&mut settings);
    crate::source_composition::validate_preferences(&settings)?;
    crate::online_application::validate_settings(&settings)?;
    crate::online_application::validate_search_limits(&settings)?;
    let version = settings["id3v2_version"].as_u64().unwrap_or(0);
    if version != 3 && version != 4 {
        return Err(Error::new("settings", "ID3v2 版本必须为 3 或 4"));
    }
    if !(1..=1000).contains(&settings["history_limit"].as_u64().unwrap_or(0)) {
        return Err(Error::new("settings", "历史条数必须为 1–1000"));
    }
    if !(32..=8192).contains(&settings["cover_max_dimension"].as_u64().unwrap_or(0)) {
        return Err(Error::new("settings", "封面最大边长必须为32–8192像素"));
    }
    if !matches!(
        settings["max_cover_bytes"].as_u64(),
        Some(0 | 1024..=104857600)
    ) {
        return Err(Error::new(
            "settings",
            "封面大小上限必须为 0（不限）或 1 KiB–100 MiB",
        ));
    }
    if !matches!(
        settings["cover_write_format"].as_str(),
        Some("auto" | "jpeg" | "png")
    ) || !matches!(settings["cover_write_quality"].as_u64(), Some(1..=100))
    {
        return Err(Error::new("settings", "封面格式或质量无效"));
    }
    if settings["artist_connector"]
        .as_str()
        .is_none_or(|value| value.chars().count() > 20 || value.chars().any(char::is_control))
    {
        return Err(Error::new(
            "settings",
            "艺术家连接符最多 20 字符，不能包含控制字符",
        ));
    }
    if let Some(encoding) = settings["lyrics_encoding"].as_str() {
        if encoding_rs::Encoding::for_label(encoding.as_bytes()).is_none() {
            return Err(Error::new(
                "settings",
                format!("不支持的歌词编码：{encoding}"),
            ));
        }
    }
    if settings["lyrics_filename_pattern"]
        .as_str()
        .is_none_or(|v| v.trim().is_empty() || v.contains(['\\', '/']))
    {
        return Err(Error::new(
            "settings",
            "歌词文件名模板不能为空或包含目录分隔符",
        ));
    }
    if !matches!(
        settings["lyric_translation_mode"].as_str(),
        Some(
            "original"
                | "translation"
                | "interleave"
                | "same_line"
                | "translation_first"
                | "delayed_translation"
        )
    ) {
        return Err(Error::new("settings", "未知的歌词翻译合并方式"));
    }
    if !settings["itunes_country"]
        .as_str()
        .is_some_and(|v| v.len() == 2 && v.bytes().all(|b| b.is_ascii_alphabetic()))
    {
        return Err(Error::new(
            "settings",
            "iTunes 国家必须是两位国家代码，例如 US、CN、JP",
        ));
    }
    let target = root.join("MusicTag.settings.json");
    let temp = root.join(format!(".settings-{}.tmp", crate::unique_id()));
    fs::write(&temp, serde_json::to_vec_pretty(&settings)?)?;
    crate::files::replace(&temp, &target)?;
    Ok(settings)
}
