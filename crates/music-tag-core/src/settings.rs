mod credentials;
use crate::error::{Error, Result};
use serde_json::{Value, json};
use std::{fs, path::Path};

pub fn defaults() -> Value {
    let mut base = json!({
        "recursive": true, "id3v2_version": 3, "mp3_layers":"sync", "keep_modified_time": false,
        "backup_enabled": true, "history_limit": 20,
        "network_choice": "ask", "providers": ["netease", "qq", "musicbrainz", "itunes"],
        "online_search_limit": 15, "online_provider_search_limits": {},
        "source_field_priority": {}, "composition_mode":"fill_empty",
        "online_application_options": crate::online_application::ApplicationOptions::default(),
        "auto_match_options": crate::online_application::ApplicationOptions::default(),
        "file_filter_ignore_video":false,
        "lastfm_key_configured":false
    });
    let desktop = json!({
        "restrict_extensions":"","minimum_duration_seconds":0,
        "file_filter_field":"any","file_filter_text":"","file_sort_key":"name","file_sort_descending":false,
        "visible_columns":["title","artist","album","duration"],"column_widths":{},
        "rename_pattern":"{artist} - {title}","rename_sidecars":true,"rename_number_conflicts":false,
        "picture_add_mode":"append","filename_workspace":"template",
        "filename_tags_pattern":"{artist} - {title}","filename_tags_regex":false,
        "filename_tags_groups":"1=TRACKNUMBER\n2=ARTIST\n3=TITLE",
        "itunes_country":"US","search_use_filename":false,"search_use_artist":true,"search_use_album":true,
        "language": "zh-CN", "theme": "system",
        "always_show_tray_icon":false,"minimize_to_tray":false,
        "max_cover_bytes": 20971520, "cover_max_dimension": 1600,
        "cover_write_format": "auto", "cover_write_quality": 90,
        "artist_connector": "; ", "check_updates_on_startup": false, "ignored_update_version": "",
        "lyrics_encoding": "utf-8", "save_sidecar_lyrics": false,
        "lyrics_directory":"", "lyrics_filename_pattern":"{filename}",
        "lyric_translation_mode":"original","lyric_translation_connector":" / "
    });
    base.as_object_mut()
        .unwrap()
        .extend(desktop.as_object().unwrap().clone());
    base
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

const ONLINE: [&str; 2] = ["online_application_options", "auto_match_options"];
const EXPLICIT: &str = "_explicit_settings";

fn explicit_paths(input: &Value) -> std::collections::BTreeSet<String> {
    fn walk(prefix: &str, value: &Value, paths: &mut std::collections::BTreeSet<String>) {
        if let Some(map) = value.as_object().filter(|m| !m.is_empty()) {
            for (k, v) in map {
                walk(&format!("{prefix}.{k}"), v, paths);
            }
        } else {
            paths.insert(prefix.into());
        }
    }
    let mut paths = std::collections::BTreeSet::new();
    for (key, value) in input.as_object().into_iter().flatten() {
        if key.starts_with('_')
            || key.starts_with("legacy_")
            || key.starts_with("lastfm_")
            || retired_source_key(key)
        {
            continue;
        }
        if ONLINE.contains(&key.as_str()) {
            walk(key, value, &mut paths)
        } else {
            paths.insert(key.clone());
        }
    }
    paths
}
fn explicit(saved: &Value) -> std::collections::BTreeSet<String> {
    if let Some(list) = saved[EXPLICIT].as_array() {
        return list
            .iter()
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect();
    }
    // Before provenance was recorded, preserve even explicit defaults in
    // hand-written documents. A synthesized full online block in an old
    // desktop file should still inherit the migrated global lyric format.
    let mut paths = explicit_paths(saved);
    for key in ONLINE {
        if saved[key] == defaults()[key]
            && saved["legacy_migrations"].is_object()
            && saved["lyric_translation_mode"] != "original"
        {
            paths.remove(&format!("{key}.lyric_translation_mode"));
        }
    }
    paths
}
pub(crate) fn choices(root: &Path) -> Result<Value> {
    let saved = raw(root)?;
    let mut selected = json!({});
    for name in explicit(&saved) {
        let mut original = &saved;
        let mut target = &mut selected;
        for field in name.split('.').take(8) {
            original = &original[field];
            if !target.is_object() {
                *target = json!({});
            }
            target = &mut target[field];
        }
        *target = original.clone();
    }
    Ok(selected)
}
pub(crate) fn refresh_inherited(settings: &mut Value, selected: &Value) {
    inherit(settings, &explicit_paths(selected));
}

fn inherit(settings: &mut Value, paths: &std::collections::BTreeSet<String>) {
    for key in ONLINE {
        if !paths.contains(&format!("{key}.lyric_translation_mode")) && settings[key].is_object() {
            settings[key]["lyric_translation_mode"] = settings["lyric_translation_mode"].clone();
        }
    }
}
fn valid_column(key: &str) -> bool {
    crate::library::columns().iter().any(|c| c.key == key)
}
fn validate(key: &str, v: &Value, base: &Value) -> Result<()> {
    let invalid = || Error::new("settings", format!("{key} 的类型、范围或选项无效"));
    let same = match &base[key] {
        Value::Bool(_) => v.is_boolean(),
        Value::Number(_) => v.is_u64(),
        Value::Object(_) => v.is_object(),
        Value::Array(_) => v.is_array(),
        Value::String(_) => v
            .as_str()
            .is_some_and(|s| s.len() <= 65536 && !s.contains('\0')),
        _ => true,
    };
    if !same {
        return Err(invalid());
    }
    let n = v.as_u64().unwrap_or(0);
    let s = v.as_str().unwrap_or_default();
    let ok = match key {
        "filename_custom_pattern" | "filename_tags_template" | "filename_tags_expression" => {
            v.is_string() && s.len() <= 65536 && !s.contains('\0')
        }
        "filename_workspace" => matches!(s, "rename" | "template" | "regex"),
        "picture_add_mode" => matches!(s, "append" | "replace_all"),
        "mp3_layers" => matches!(s, "sync" | "primary"),
        "id3v2_version" => matches!(n, 3 | 4),
        "history_limit" => (1..=1000).contains(&n),
        "cover_max_dimension" => (32..=8192).contains(&n),
        "max_cover_bytes" => matches!(n, 0 | 1024..=104857600),
        "cover_write_format" => matches!(s, "auto" | "jpeg" | "png"),
        "cover_write_quality" => (1..=100).contains(&n),
        "artist_connector" => s.chars().count() <= 20 && !s.chars().any(char::is_control),
        "lyrics_encoding" => encoding_rs::Encoding::for_label(s.as_bytes()).is_some(),
        "lyrics_filename_pattern" => crate::lyrics::validate_template(s).is_ok(),
        "lyric_translation_mode" => matches!(
            s,
            "original"
                | "translation"
                | "interleave"
                | "same_line"
                | "translation_first"
                | "delayed_translation"
        ),
        "itunes_country" => s.len() == 2 && s.bytes().all(|c| c.is_ascii_alphabetic()),
        "network_choice" => matches!(s, "ask" | "local" | "online"),
        "theme" => matches!(s, "system" | "light" | "dark"),
        "language" => matches!(s, "zh-CN" | "zh-TW" | "en-US"),
        "minimum_duration_seconds" => n <= 86400,
        "restrict_extensions" => s.split([';', ',', ' ']).all(|s| {
            s.trim()
                .trim_start_matches('.')
                .chars()
                .all(|c| c.is_ascii_alphanumeric())
        }),
        "file_filter_field" => crate::library::filter_field(s),
        "file_sort_key" => valid_column(s),
        "visible_columns" | "providers" => {
            let mut seen = std::collections::HashSet::new();
            let known = music_tag_providers::available_providers();
            v.as_array().is_some_and(|rows| {
                (key == "providers" || !rows.is_empty())
                    && rows.iter().all(|row| {
                        row.as_str().is_some_and(|id| {
                            seen.insert(id)
                                && if key == "providers" {
                                    known.iter().any(|p| p.id == id)
                                } else {
                                    valid_column(id)
                                }
                        })
                    })
            })
        }
        "column_widths" => {
            for (name, width) in v.as_object().unwrap() {
                if !valid_column(name) || !matches!(width.as_u64(), Some(45..=1000)) {
                    return Err(Error::new(
                        "settings",
                        format!("column_widths.{name} 必须是有效列名及 45–1000 的整数宽度"),
                    ));
                }
            }
            true
        }
        "window_placement" => {
            v["Maximized"].is_boolean()
                && ["X", "Y", "Width", "Height"]
                    .iter()
                    .all(|k| v[*k].as_i64().is_some_and(|n| i32::try_from(n).is_ok()))
                && v["Width"].as_i64().unwrap_or(0) >= 300
                && v["Height"].as_i64().unwrap_or(0) >= 240
        }
        "lastfm_api_key" => v
            .as_str()
            .is_some_and(|s| s.len() <= 4096 && !s.chars().any(char::is_control)),
        "source_field_priority" | "composition_mode" => {
            return crate::source_composition::validate_preferences(&json!({(key):v}));
        }
        "online_application_options" | "auto_match_options" => {
            return crate::online_application::validate_settings(&json!({(key):v}));
        }
        "online_provider_search_limits" | "online_search_limit" => {
            return crate::online_application::validate_search_limits(&json!({(key):v}));
        }
        _ => true,
    };
    if ok { Ok(()) } else { Err(invalid()) }
}

fn raw(root: &Path) -> Result<Value> {
    match fs::read(root.join("MusicTag.settings.json")) {
        Ok(bytes) => {
            let v: Value = serde_json::from_slice(&bytes)
                .map_err(|_| Error::new("settings", "设置文件不是有效的 JSON"))?;
            if !v.is_object() {
                return Err(Error::new("settings", "设置文件必须是 JSON 对象"));
            }
            Ok(v)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(json!({})),
        Err(e) => Err(e.into()),
    }
}

fn effective(saved: &Value) -> Value {
    let base = defaults();
    let mut result = base.clone();
    let mut warnings = Vec::new();
    for (key, value) in saved.as_object().into_iter().flatten() {
        if key == "_settings_warnings" {
            continue;
        }
        if let Err(err) = validate(key, value, &base) {
            warnings.push(format!("{key} · {}", err.message));
            // Only a missing preference is a first run. A damaged preference
            // must not silently re-enable noninteractive network requests.
            if key == "network_choice" {
                result[key] = json!("local");
            }
            if key == "column_widths"
                && let Some(map) = value.as_object()
            {
                for (name, width) in map {
                    if valid_column(name) && matches!(width.as_u64(), Some(45..=1000)) {
                        result[key][name] = width.clone();
                    }
                }
            }
            if ONLINE.contains(&key.as_str())
                && let Some(map) = value.as_object()
            {
                for (name, field) in map {
                    let mut next = result[key].clone();
                    next[name] = field.clone();
                    if validate(key, &next, &base).is_ok() {
                        result[key] = next;
                    }
                }
            }
            continue;
        }
        result[key] = value.clone();
    }
    if !warnings.is_empty() {
        result["_settings_warnings"] = json!(warnings)
    }
    if result["lastfm_api_key"]
        .as_str()
        .is_some_and(|s| !s.is_empty())
    {
        result["lastfm_key_configured"] = json!(true);
    }
    strip_retired_sources(&mut result);
    let paths = explicit(saved);
    inherit(&mut result, &paths);
    result[EXPLICIT] = json!(paths);
    result
}
pub fn read(root: &Path) -> Result<Value> {
    match raw(root) {
        Ok(saved) => Ok(effective(&saved)),
        Err(err) if err.code == "settings" => {
            let mut result = defaults();
            result["network_choice"] = json!("local");
            result["_settings_warnings"] = json!([err.message]);
            Ok(result)
        }
        Err(err) => Err(err),
    }
}
/// Settings clients need to know whether this installation can still access
/// a referenced credential after a data-directory move. Never expose its value.
pub fn for_client(root: &Path) -> Result<Value> {
    let mut value = read(root)?;
    if let Some(id) = value["lastfm_revision"].as_str().filter(|s| !s.is_empty())
        && credentials::read(root, id).is_err()
    {
        value["lastfm_key_configured"] = json!(false);
        let warnings = value
            .as_object_mut()
            .unwrap()
            .entry("_settings_warnings")
            .or_insert_with(|| json!([]));
        warnings
            .as_array_mut()
            .unwrap()
            .push(json!("当前用户没有此数据目录的 Last.fm 密钥，请重新设置。"));
    }
    Ok(public(value))
}

pub(crate) fn local_only_error() -> Error {
    Error::new(
        "local_only",
        "当前仅使用本地功能，请在“关于与隐私”中开启在线功能。",
    )
}

pub(crate) fn require_online(root: &Path) -> Result<()> {
    if crate::network_choice(root)? == "local" {
        return Err(local_only_error());
    }
    Ok(())
}

pub fn network(root: &Path) -> Result<Value> {
    let settings = for_composition(root)?;
    if settings["network_choice"] == "local" {
        return Err(local_only_error());
    }
    Ok(settings)
}

pub(crate) fn for_composition(root: &Path) -> Result<Value> {
    let mut settings = read(root)?;
    // The composition engine also handles already supplied local candidates.
    // In this mode it never needs a credential, even one from a legacy file.
    if settings["network_choice"] == "local" {
        return Ok(public(settings));
    }
    if let Some(id) = settings["lastfm_revision"]
        .as_str()
        .filter(|s| !s.is_empty())
    {
        match credentials::read(root, id) {
            Ok(secret) => settings["lastfm_api_key"] = json!(secret),
            Err(_) => tracing::warn!("Last.fm credential unavailable for this user"),
        }
    }
    Ok(settings)
}
pub(crate) fn secret_key(key: &str) -> bool {
    let flat = key.replace(['_', '-'], "").to_ascii_lowercase();
    flat.ends_with("apikey") || flat.ends_with("apisecret")
}
pub(crate) fn public(mut result: Value) -> Value {
    fn redact(v: &mut Value) {
        match v {
            Value::Object(o) => {
                o.retain(|k, _| !secret_key(k));
                for v in o.values_mut() {
                    redact(v)
                }
            }
            Value::Array(a) => a.iter_mut().for_each(redact),
            _ => {}
        }
    }
    redact(&mut result);
    result
}

pub fn save(root: &Path, updates: &Value, expected: Option<&Value>) -> Result<Value> {
    write(root, updates, expected, false)
}
pub(crate) fn save_imported(root: &Path, updates: &Value) -> Result<Value> {
    write(root, updates, None, true)
}
fn conflicts(key: &str, actual: &Value, expected: &Value, patch: &Value) -> bool {
    if actual == expected || actual == patch {
        return false;
    }
    if !ONLINE.contains(&key) {
        return true;
    }
    let Some(fields) = patch.as_object() else {
        return true;
    };
    fields.iter().any(|(name, next)| {
        if actual[name] == expected[name] || actual[name] == *next {
            return false;
        }
        // A field_options object is a complete selection, even when it
        // deliberately omits a field. Cleanup, however, is a partial patch.
        if name == "lyric_cleanup"
            && let Some(cleanup) = next.as_object()
        {
            return cleanup.iter().any(|(item, flag)| {
                actual[name][item] != expected[name][item] && actual[name][item] != *flag
            });
        }
        true
    })
}
fn merge_field_options(previous: &Value, next: &Value) -> Value {
    let mut updated = next.clone();
    for (name, row) in updated.as_object_mut().into_iter().flatten() {
        if let Some(object) = row.as_object_mut() {
            for (setting, value) in previous[name].as_object().into_iter().flatten() {
                if !matches!(setting.as_str(), "enabled" | "overwrite" | "write_mode") {
                    object
                        .entry(setting.clone())
                        .or_insert_with(|| value.clone());
                }
            }
        }
    }
    updated
}
fn write(root: &Path, updates: &Value, expected: Option<&Value>, import: bool) -> Result<Value> {
    use std::io::Write;
    let patch = updates
        .as_object()
        .ok_or_else(|| Error::new("settings", "settings 必须是对象"))?;
    if expected.is_some_and(|v| !v.is_object()) {
        return Err(Error::new("argument", "expected 必须是上次读取的设置对象"));
    }
    let saved = raw(root)?;
    let mut chosen = explicit(&saved);
    let mut settings = effective(&saved);
    let base = defaults();
    if !import {
        chosen.extend(explicit_paths(updates));
    }
    for (key, v) in patch {
        if secret_key(key) && key != "lastfm_api_key" {
            return Err(Error::new(
                "settings",
                "请通过 lastfm_api_key 设置受支持的凭据",
            ));
        }
        if (import && key == "network_choice")
            || key == EXPLICIT
            || matches!(
                key.as_str(),
                "_settings_warnings" | "lastfm_key_configured" | "lastfm_revision"
            )
            || retired_source_key(key)
        {
            continue;
        }
        if let Some(expected) = expected {
            let compare = if key == "lastfm_api_key" {
                "lastfm_revision"
            } else {
                key
            };
            if (compare != key && settings[compare] != expected[compare])
                || (compare == key && conflicts(key, &settings[key], &expected[key], v))
            {
                return Err(Error::new(
                    "conflict",
                    format!("设置 {key} 已被其他进程修改，请重新载入后确认"),
                ));
            }
        }
        if ONLINE.contains(&key.as_str()) && !import && v.is_object() {
            for (field, new) in v.as_object().unwrap() {
                if field == "lyric_translation_mode" && (new.is_null() || new == "inherit") {
                    chosen.remove(&format!("{key}.lyric_translation_mode"));
                    settings[key][field] = settings["lyric_translation_mode"].clone();
                } else if field == "lyric_cleanup"
                    && new.is_object()
                    && settings[key][field].is_object()
                {
                    settings[key][field]
                        .as_object_mut()
                        .unwrap()
                        .extend(new.as_object().unwrap().clone());
                } else if field == "field_options" {
                    settings[key][field] = merge_field_options(&settings[key][field], new);
                } else {
                    settings[key][field] = new.clone();
                }
            }
        } else {
            settings[key] = v.clone();
        }
        validate(key, &settings[key], &base)
            .map_err(|err| Error::new(err.code, format!("{key} · {}", err.message)))?;
    }
    strip_retired_sources(&mut settings);
    inherit(&mut settings, &chosen);
    settings[EXPLICIT] = json!(chosen);
    if patch.is_empty() && settings.get("lastfm_api_key").is_none() {
        return Ok(public(effective(&saved)));
    }
    let target = root.join("MusicTag.settings.json");
    let old_revision = saved["lastfm_revision"].as_str().unwrap_or_default();
    let proposed = settings.as_object_mut().unwrap().remove("lastfm_api_key");
    let staged = if let Some(secret) = proposed.as_ref().and_then(Value::as_str) {
        let revision = credentials::stage(root, secret)?;
        settings["lastfm_revision"] = json!(revision);
        settings["lastfm_key_configured"] = json!(!revision.is_empty());
        Some(revision)
    } else {
        None
    };
    let outcome = (|| -> Result<()> {
        if settings
            .as_object_mut()
            .unwrap()
            .remove("_settings_warnings")
            .is_some()
        {
            // Preserve unknown and invalid choices, without copying a legacy key.
            let backup = root.join(format!(
                "MusicTag.settings.invalid-{}.json",
                crate::unique_id()
            ));
            let mut out = fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(backup)?;
            out.write_all(&serde_json::to_vec_pretty(&public(saved.clone()))?)?;
            out.sync_all()?;
        }
        let temp = root.join(format!(".settings-{}.tmp", crate::unique_id()));
        let mut out = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)?;
        let staging = crate::files::Temporary(temp);
        out.write_all(&serde_json::to_vec_pretty(&settings)?)?;
        out.sync_all()?;
        drop(out);
        crate::files::replace(&staging.0, &target)
    })();
    if let Some(revision) = staged {
        if outcome.is_ok() {
            credentials::retire(root, old_revision)
        } else {
            credentials::retire(root, &revision)
        }
    }
    outcome?;
    Ok(public(settings))
}
