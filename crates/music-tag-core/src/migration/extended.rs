//! Legacy layout keys are indexed by the original WinForms column array,
//! not the current order of visible columns.
use super::*;
const COLUMNS: [(&str, &str); 22] = [
    ("filename", "name"),
    ("filedir", "directory"),
    ("tagtypes", "tag_formats"),
    ("title", "title"),
    ("artist", "artist"),
    ("album", "album"),
    ("albumartist", "albumartist"),
    ("year", "year"),
    ("trackstr", "track"),
    ("discstr", "disc"),
    ("genre", "genre"),
    ("composer", "composer"),
    ("lyricist", "lyricist"),
    ("comment", "comment"),
    ("haspicture", "has_picture"),
    ("lyrics", "lyrics"),
    ("bitpersample", "bits_per_sample"),
    ("channels", "channels"),
    ("samplerate", "sample_rate"),
    ("bitrate", "bitrate"),
    ("durationinms", "duration"),
    ("updatetime", "modified"),
];
const GROUPS: [&str; 8] = [
    "TITLE",
    "ARTIST",
    "ALBUM",
    "DISCNUMBER",
    "TRACKNUMBER",
    "DATE",
    "COMMENT",
    "ALBUMARTIST",
];
fn convert_pattern(raw: &str, rename: bool) -> Option<String> {
    let mut result = raw.to_owned();
    let tokens = [
        "title",
        "artist",
        "album",
        "disc",
        if rename { "track:02" } else { "track" },
        "year",
        "comment",
        "albumartist",
    ];
    if raw.trim().is_empty() || raw.contains(['\0', '/', '\\']) {
        return None;
    }
    for (i, token) in tokens.iter().enumerate() {
        result = result.replace(&format!("@{}", i + 1), &format!("{{{token}}}"));
    }
    result.contains('{').then_some(result)
}
fn field(k: &str) -> Option<&'static str> {
    Some(match k {
        "title" => "TITLE",
        "artist" => "ARTIST",
        "album" => "ALBUM",
        "year" => "DATE",
        "trackstr" => "TRACKNUMBER",
        "discstr" => "DISCNUMBER",
        "genre" => "GENRE",
        "comment" => "COMMENT",
        "lyrics" => "LYRICS",
        "cover" | "picture" => "COVER",
        _ => return None,
    })
}
fn nested<'a>(v: &'a Value, path: &str) -> &'a Value {
    path.split('.').fold(v, |v, k| &v[k])
}

pub(super) fn map(
    values: &BTreeMap<String, String>,
    current: &mut Value,
    saved: &Value,
    warnings: &mut Vec<String>,
    rows: &mut Vec<Value>,
) -> usize {
    let mut count = 0;
    for (old, raw) in values {
        let mut proposals = Vec::<(String, Value)>::new();
        let mut put = |k: &str, v: Value| proposals.push((k.to_owned(), v));
        let v = serde_json::from_str::<Value>(raw).unwrap_or_default();
        let mut reason = "";
        match old.as_str() {
            "FileFilterByDuration" => {
                if let Ok(n @ 0..=86400) = raw.trim().parse::<u32>() {
                    put("minimum_duration_seconds", json!(n))
                }
            }
            "RestrictFileExts" => {
                let allowed = raw
                    .split([';', ',', ' '])
                    .map(|s| {
                        s.trim()
                            .trim_start_matches("*.")
                            .trim_start_matches('.')
                            .to_lowercase()
                    })
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>();
                if allowed
                    .iter()
                    .all(|s| s.chars().all(|c| c.is_ascii_alphanumeric()))
                {
                    put("restrict_extensions", json!(allowed.join("; ")));
                }
            }
            "ListviewColumnHeader" => {
                if let Some(columns) = v.as_array() {
                    let mut visible = Vec::new();
                    let mut widths = Map::new();
                    for (i, column) in columns.iter().enumerate() {
                        let Some((_, id)) = COLUMNS.iter().find(|(k, _)| column["Name"] == *k)
                        else {
                            continue;
                        };
                        if let Some(width) = column["width"].as_i64().filter(|w| *w > 0) {
                            widths.insert((*id).into(), json!(width.clamp(45, 1000)));
                        }
                        if column["isShow"] != false && !visible.iter().any(|(_, name)| name == id)
                        {
                            visible
                                .push((column["displayIndex"].as_i64().unwrap_or(i as i64), *id));
                        }
                    }
                    visible.sort_by_key(|(index, _)| *index);
                    if !widths.is_empty() {
                        put("column_widths", Value::Object(widths));
                    }
                    if !visible.is_empty() {
                        put(
                            "visible_columns",
                            json!(
                                visible
                                    .into_iter()
                                    .map(|(_, name)| name)
                                    .collect::<Vec<_>>()
                            ),
                        );
                    }
                }
            }
            "SortSetting" => {
                if let Some((_, key)) = v["Column"]
                    .as_u64()
                    .and_then(|i| usize::try_from(i).ok())
                    .and_then(|i| COLUMNS.get(i))
                    && matches!(v["SortOrder"].as_i64(), Some(1 | 2))
                {
                    put("file_sort_key", json!(key));
                    put("file_sort_descending", json!(v["SortOrder"] == 2));
                }
            }
            "AutoMatchTagsWebSearchThreadCount" => {
                if let Ok(n @ 1..=12) = raw.trim().parse::<u32>() {
                    put("auto_match_options.network_concurrency", json!(n))
                }
            }
            "DontDownloadLyricWithInstrumentInTitle" => {
                if let Some(flag) = boolean(raw) {
                    put("auto_match_options.skip_instrumental_lyrics", json!(flag));
                    put(
                        "online_application_options.skip_instrumental_lyrics",
                        json!(flag),
                    );
                }
            }
            "OverwritePictureboxPicture" => {
                if let Some(flag) = boolean(raw) {
                    put(
                        "picture_add_mode",
                        json!(if flag { "replace_all" } else { "append" }),
                    );
                    if flag {
                        warnings
                            .push("旧版封面框启用了替换。新版保存前会显示将删除的图片数量。".into())
                    }
                }
            }
            "AutoMatchTagsCondition" => {
                if let Some(fields) = v.as_object() {
                    let mut options = Map::new();
                    for (key, tuple) in fields {
                        let Some(field) = field(key) else { continue };
                        let Some(overwrite) = tuple["Item2"].as_bool() else {
                            continue;
                        };
                        let media = matches!(field, "COVER" | "LYRICS");
                        let mode = match tuple["Item1"].as_str() {
                            Some("SaveToTag") => "tag",
                            Some("SaveToFile") if media => "file",
                            Some("SaveToTagAndFile") if media => "both",
                            None | Some("") if !media => "tag",
                            _ => continue,
                        };
                        options.insert(
                            field.into(),
                            json!({"enabled":true,"write_mode":mode,"overwrite":overwrite}),
                        );
                    }
                    if !options.is_empty() {
                        put("auto_match_options.field_options", Value::Object(options));
                    }
                }
            }
            "CombTagsSearchOverwriteOptions" => {
                if let Some(fields) = v.as_object() {
                    for (k, b) in fields {
                        if let (Some(key), Some(flag)) = (field(k), b.as_bool()) {
                            put(
                                &format!(
                                    "online_application_options.field_options.{key}.overwrite"
                                ),
                                json!(flag),
                            );
                        }
                    }
                }
            }
            "FilenameCustomPattern" => {
                if let Some(pattern) = convert_pattern(raw, true) {
                    put("filename_custom_pattern", json!(pattern))
                }
            }
            "FilenameRelCondition" => {
                if let Some(raw) = v["pattern"].as_str()
                    && let Some(change_tags) = v["is_change_tags_mode"].as_bool()
                    && let Some(pattern) = convert_pattern(raw, !change_tags)
                {
                    put(
                        if change_tags {
                            "filename_tags_template"
                        } else {
                            "rename_pattern"
                        },
                        json!(pattern),
                    );
                    put(
                        "filename_workspace",
                        json!(if change_tags { "template" } else { "rename" }),
                    );
                }
                if let Some(flag) = v["is_rename_with_extra"].as_bool() {
                    put("rename_sidecars", json!(flag))
                }
            }
            "FilenameRelRegexCondition" => {
                if let Some(expr) = v["regex"]
                    .as_str()
                    .filter(|s| !s.trim().is_empty() && !s.contains('\0'))
                {
                    let raw = &v["match_group_map"];
                    let groups = raw
                        .as_str()
                        .and_then(|s| serde_json::from_str(s).ok())
                        .unwrap_or_else(|| raw.clone());
                    let mut keys = BTreeMap::new();
                    for (i, target) in groups.as_object().into_iter().flatten() {
                        if let Ok(i) = i.parse::<u32>()
                            && i > 0
                            && let Some(n @ 1..=8) = target.as_u64()
                        {
                            keys.insert(i, GROUPS[n as usize - 1]);
                        }
                    }
                    if !keys.is_empty() {
                        put("filename_tags_expression", json!(expr));
                        put(
                            "filename_tags_groups",
                            json!(
                                keys.into_iter()
                                    .map(|(i, name)| format!("{i}={name}"))
                                    .collect::<Vec<_>>()
                                    .join("\n")
                            ),
                        );
                        if regex::Regex::new(expr).is_err() {
                            warnings.push(
                                "旧正则已保留，部分 .NET 语法需要调整后才能生成预览。".into(),
                            );
                        }
                    }
                }
            }
            "FilenameRelSelectedTab" => match raw.as_str() {
                "tabRegex" => {
                    put("filename_tags_regex", json!(true));
                    put("filename_workspace", json!("regex"));
                }
                "tabPattern" => put("filename_tags_regex", json!(false)),
                _ => (),
            },
            "CommentTagWrite163Key" => {
                reason = "unsupported";
                warnings.push("网易云旧备注标识仅保留配置记录。新版关联使用公开平台和歌曲 ID，不修改普通备注。".into());
            }
            "LastVersionCode" | "DatabaseVersion" => reason = "archived",
            _ => continue,
        }
        if proposals.is_empty() {
            let state = if !reason.is_empty() {
                reason
            } else if raw.trim().is_empty() {
                "archived"
            } else {
                "invalid"
            };
            if state == "invalid" {
                warnings.push(format!("旧设置 {old} 无法按已知格式转换，已保留原文。"))
            }
            rows.push(json!({"source":old,"status":state}));
        }
        for (path, proposed) in proposals {
            let decision = if !nested(saved, &path).is_null()
                || path.starts_with("online_application_options.field_options.")
                    && saved["online_application_options"]["field_options"].is_object()
            {
                "preserved"
            } else {
                let mut slot = &mut *current;
                for part in path.split('.') {
                    if !slot.is_object() {
                        *slot = json!({});
                    }
                    slot = &mut slot[part];
                }
                *slot = proposed.clone();
                count += 1;
                "adopted"
            };
            rows.push(json!({"source":old,"target":path,"status":decision,"value":proposed}));
        }
    }
    count
}
