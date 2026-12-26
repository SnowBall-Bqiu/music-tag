use crate::{
    error::{Error, Result},
    files::{Temporary, replace, sibling_temp},
};
use encoding_rs::{Encoding, UTF_16BE, UTF_16LE};
use opencc_fmmseg::{DictionaryMaxlength, OpenCC, OpenccConfig};
use regex::{Regex, RegexBuilder};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    io::Read,
    path::{Path, PathBuf},
    sync::OnceLock,
};

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TranslationScript {
    #[default]
    Keep,
    Simplified,
    Traditional,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct DownloadCleanup {
    pub normalize_timestamps: bool,
    pub remove_timestamps: bool,
    pub remove_blank_lines: bool,
    pub remove_headers: bool,
    pub translation_script: TranslationScript,
}

pub fn prepare_downloaded(
    original: &str,
    translation: &str,
    mode: &str,
    connector: &str,
    cleanup: &DownloadCleanup,
) -> Result<String> {
    let translation = if mode == "original" || translation.is_empty() {
        std::borrow::Cow::Borrowed(translation)
    } else {
        convert_translation(translation, cleanup.translation_script)?
    };
    let mut text = merge_with_connector(original, &translation, mode, connector)?;
    for (enabled, action) in [
        (cleanup.remove_headers, "remove_headers"),
        (cleanup.normalize_timestamps, "normalize_timestamps"),
        (cleanup.remove_timestamps, "remove_timestamps"),
        (cleanup.remove_blank_lines, "remove_blank_lines"),
    ] {
        if enabled {
            text = transform(&text, action, &Value::Null)?;
        }
    }
    Ok(text)
}

fn convert_translation(text: &str, script: TranslationScript) -> Result<std::borrow::Cow<'_, str>> {
    let config = match script {
        TranslationScript::Keep => return Ok(std::borrow::Cow::Borrowed(text)),
        TranslationScript::Simplified => OpenccConfig::T2s,
        TranslationScript::Traditional => OpenccConfig::S2t,
    };
    static OPENCC: OnceLock<std::result::Result<OpenCC, String>> = OnceLock::new();
    let converter = OPENCC
        .get_or_init(|| {
            DictionaryMaxlength::new()
                .map(OpenCC::from_dictionary)
                .map_err(|error| error.to_string())
        })
        .as_ref()
        .map_err(|error| Error::new("conversion", error))?;
    Ok(std::borrow::Cow::Owned(
        converter.convert_with_config(text, config, false),
    ))
}

pub fn sidecar_path(
    audio_path: &Path,
    tags: &BTreeMap<String, Vec<String>>,
    settings: &Value,
) -> Result<PathBuf> {
    let parent = audio_path
        .parent()
        .ok_or_else(|| Error::new("lyrics", "音频目录无法识别"))?;
    let directory = settings["lyrics_directory"].as_str().unwrap_or("").trim();
    let folder = if directory.is_empty() {
        parent.to_path_buf()
    } else {
        let path = Path::new(directory);
        if path.is_absolute() {
            path.to_path_buf()
        } else {
            parent.join(path)
        }
    };
    let template = settings["lyrics_filename_pattern"]
        .as_str()
        .filter(|v| !v.trim().is_empty())
        .unwrap_or("{filename}");
    let token = Regex::new(r"\{([a-zA-Z]+)\}").unwrap();
    let mut unknown = None;
    let mut name = token
        .replace_all(template, |caps: &regex::Captures| {
            let key = match caps[1].to_ascii_lowercase().as_str() {
                "filename" => {
                    return audio_path
                        .file_stem()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .to_string();
                }
                "title" => "TITLE",
                "artist" => "ARTIST",
                "album" => "ALBUM",
                "track" => "TRACKNUMBER",
                "disc" => "DISCNUMBER",
                "year" => "DATE",
                key => {
                    unknown = Some(key.to_owned());
                    return String::new();
                }
            };
            tags.get(key).map(|v| v.join("; ")).unwrap_or_default()
        })
        .to_string();
    if let Some(token) = unknown {
        return Err(Error::new(
            "lyrics",
            format!("未知歌词文件名占位符：{{{token}}}"),
        ));
    }
    name = name
        .chars()
        .map(|c| {
            if c.is_control() || r#"<>:"/\|?*"#.contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    name = name.trim().trim_end_matches([' ', '.']).to_owned();
    if name.is_empty() {
        return Err(Error::new("lyrics", "歌词文件名模板生成空文件名"));
    }
    if !name.to_lowercase().ends_with(".lrc") {
        name.push_str(".lrc");
    }
    let stem = name.split('.').next().unwrap_or("").to_ascii_uppercase();
    if matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.as_bytes()[3].is_ascii_digit())
    {
        name.insert(0, '_');
    }
    Ok(folder.join(name))
}

pub fn merge_with_connector(
    original: &str,
    translation: &str,
    mode: &str,
    connector: &str,
) -> Result<String> {
    match mode {
        "original" => return Ok(original.to_owned()),
        "translation" => {
            return Ok(if translation.trim().is_empty() {
                original
            } else {
                translation
            }
            .to_owned());
        }
        "interleave" | "same_line" | "translation_first" | "delayed_translation" => {}
        _ => return Err(Error::new("lyrics", "未知的歌词翻译合并方式")),
    }
    if translation.trim().is_empty() {
        return Ok(original.to_owned());
    }
    if original.trim().is_empty() {
        return Ok(translation.to_owned());
    }
    if mode == "translation_first" {
        return merge_with_connector(translation, original, "interleave", connector);
    }
    let timestamp = Regex::new(r"\[(\d{1,4}):(\d{2})(?:[.:](\d{1,3}))?\]").unwrap();
    let mut translated = HashMap::<i64, Vec<String>>::new();
    let mut translated_plain = Vec::new();
    for line in translation.lines() {
        let content = timestamp.replace_all(line, "").trim().to_owned();
        if content.is_empty() {
            continue;
        }
        let times = timestamp
            .captures_iter(line)
            .map(|c| parse_stamp(&c))
            .collect::<Vec<_>>();
        if times.is_empty() {
            if !line.trim_start().starts_with('[') {
                translated_plain.push(content);
            }
        } else {
            for time in times {
                let values = translated.entry(time).or_default();
                if !values.contains(&content) {
                    values.push(content.clone());
                }
            }
        }
    }
    if translated.is_empty() {
        return Ok(format!(
            "{}\n\n{}",
            original.trim_end(),
            translated_plain.join("\n")
        ));
    }
    let mut output = Vec::new();
    let mut previous_translation = None::<String>;
    let mut previous_time = 0;
    let mut used_translation = HashSet::new();
    for line in original.lines() {
        let times = timestamp
            .captures_iter(line)
            .map(|c| parse_stamp(&c))
            .collect::<Vec<_>>();
        if times.is_empty() {
            output.push(line.to_owned());
            continue;
        }
        let content = timestamp.replace_all(line, "").trim().to_owned();
        for time in times {
            let converted = translated
                .get(&time)
                .map(|v| v.join(" / "))
                .unwrap_or_default();
            if !converted.is_empty() {
                used_translation.insert(time);
            }
            let header = stamp(time);
            if mode == "delayed_translation" {
                if let Some(previous) = previous_translation.take() {
                    output.push(format!("{}{previous}", stamp((time - 10).max(0))));
                }
                output.push(format!("{header}{content}"));
                if !converted.is_empty() && converted != content {
                    previous_translation = Some(converted);
                }
                previous_time = time;
            } else if mode == "same_line" && !converted.is_empty() && converted != content {
                if matches!(connector, "（）" | "「」" | "『』" | "〖〗" | "【】") {
                    let mut pair = connector.chars();
                    let left = pair.next().unwrap();
                    let right = pair.next().unwrap();
                    output.push(format!("{header}{content}{left}{converted}{right}"));
                } else {
                    output.push(format!("{header}{content}{connector}{converted}"));
                }
            } else {
                output.push(format!("{header}{content}"));
                if !converted.is_empty() && converted != content {
                    output.push(format!("{header}{converted}"));
                }
            }
        }
    }
    if let Some(previous) = previous_translation {
        output.push(format!(
            "{}{previous}",
            stamp(previous_time.saturating_add(10000))
        ));
    }
    let unmatched = translated
        .into_iter()
        .filter(|(time, _)| !used_translation.contains(time))
        .collect::<BTreeMap<_, _>>();
    if !unmatched.is_empty() {
        for (time, lines) in unmatched {
            for line in lines {
                output.push(format!("{}{line}", stamp(time)));
            }
        }
        output = transform(&output.join("\n"), "normalize_timestamps", &Value::Null)?
            .lines()
            .map(str::to_owned)
            .collect();
    }
    output.extend(translated_plain);
    Ok(output.join("\n"))
}

pub fn import(path: &Path) -> Result<String> {
    let bytes = read_lrc_bytes(path)?;
    if let Some((encoding, offset)) = Encoding::for_bom(&bytes) {
        let (text, errors) = encoding.decode_without_bom_handling(&bytes[offset..]);
        if errors {
            return Err(Error::new("encoding", "歌词文件包含无效编码"));
        }
        return Ok(text.into_owned());
    }
    if let Some(encoding) = lrc_utf16_encoding(&bytes) {
        return crate::text_encoding::decode(&bytes, encoding);
    }
    if let Ok(text) = std::str::from_utf8(&bytes) {
        return Ok(text.to_owned());
    }
    // Keep the established GB18030 fallback. Other BOM-less legacy
    // encodings can overlap its byte ranges and require an explicit choice.
    let (text, _, errors) = encoding_rs::GB18030.decode(&bytes);
    if errors {
        return Err(Error::new("encoding", "歌词编码无法识别，请指定编码"));
    }
    Ok(text.into_owned())
}

pub fn import_with_encoding(path: &Path, label: &str) -> Result<String> {
    let bytes = read_lrc_bytes(path)?;
    if let Some((encoding, offset)) = Encoding::for_bom(&bytes) {
        let generic_utf16 = matches!(
            label.trim().to_ascii_lowercase().as_str(),
            "utf-16" | "utf16" | "unicode"
        );
        let encoding_matches = Encoding::for_label(label.as_bytes()) == Some(encoding)
            || generic_utf16 && (encoding == UTF_16LE || encoding == UTF_16BE);
        if !encoding_matches {
            return Err(Error::new("encoding", "所选编码与歌词文件的 BOM 不一致"));
        }
        return crate::text_encoding::decode(&bytes[offset..], encoding.name());
    }
    crate::text_encoding::decode(&bytes, label)
}

fn read_lrc_bytes(path: &Path) -> Result<Vec<u8>> {
    let file = fs::File::open(path)?;
    if file.metadata()?.len() > 16 * 1024 * 1024 {
        return Err(Error::new("lyrics", "歌词文件超过16 MiB"));
    }
    let mut bytes = Vec::new();
    file.take(16 * 1024 * 1024 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > 16 * 1024 * 1024 {
        return Err(Error::new("lyrics", "歌词文件超过16 MiB"));
    }
    Ok(bytes)
}

fn lrc_utf16_encoding(bytes: &[u8]) -> Option<&'static str> {
    let bytes = bytes.strip_prefix(&[b' ', 0]).unwrap_or(bytes);
    let mut le = 0;
    let mut be = 0;
    for pair in bytes.chunks_exact(2).take(128) {
        le += usize::from(pair[0].is_ascii_graphic() && pair[1] == 0);
        be += usize::from(pair[0] == 0 && pair[1].is_ascii_graphic());
    }
    if le >= 4 && be == 0 && bytes.starts_with(&[b'[', 0]) {
        Some("UTF-16LE")
    } else if be >= 4 && le == 0 && bytes.starts_with(&[0, b'[']) {
        Some("UTF-16BE")
    } else {
        None
    }
}

pub fn export(path: &Path, text: &str, encoding: &str) -> Result<()> {
    let bytes = encode_for_export(text, encoding)?;
    let temp = Temporary(sibling_temp(path));
    fs::write(&temp.0, bytes)?;
    replace(&temp.0, path)
}

pub fn encode_for_export(text: &str, encoding: &str) -> Result<Vec<u8>> {
    let encoding = Encoding::for_label(encoding.as_bytes())
        .ok_or_else(|| Error::new("encoding", "未知歌词编码"))?;
    let bytes = if encoding == UTF_16LE {
        let mut data = vec![0xff, 0xfe];
        for c in text.encode_utf16() {
            data.extend(c.to_le_bytes());
        }
        data
    } else if encoding == UTF_16BE {
        let mut data = vec![0xfe, 0xff];
        for c in text.encode_utf16() {
            data.extend(c.to_be_bytes());
        }
        data
    } else {
        let (data, _, errors) = encoding.encode(text);
        if errors {
            return Err(Error::new("encoding", "所选编码不能表示部分歌词字符"));
        }
        data.into_owned()
    };
    Ok(bytes)
}

pub fn transform(text: &str, operation: &str, args: &Value) -> Result<String> {
    let timestamp = Regex::new(r"\[(\d{1,4}):(\d{2})(?:[.:](\d{1,3}))?\]").unwrap();
    match operation {
        "shift" => {
            let offset = args["offset_ms"].as_i64().unwrap_or(0);
            Ok(timestamp
                .replace_all(text, |caps: &regex::Captures| {
                    let millis = parse_stamp(caps).saturating_add(offset).max(0);
                    stamp(millis)
                })
                .into_owned())
        }
        "remove_timestamps" => Ok(timestamp.replace_all(text, "").into_owned()),
        "normalize_timestamps" => {
            // Expand multiple timestamps, sort stably, retain header and untimed lines.
            let mut timed = Vec::new();
            let mut untimed = Vec::new();
            for line in text.lines() {
                let stamps: Vec<i64> = timestamp
                    .captures_iter(line)
                    .map(|c| parse_stamp(&c))
                    .collect();
                if stamps.is_empty() {
                    untimed.push(line.to_owned());
                    continue;
                }
                let body = timestamp.replace_all(line, "").to_string();
                for time in stamps {
                    timed.push((time, body.clone()));
                }
            }
            timed.sort_by_key(|(time, _)| *time);
            untimed.extend(
                timed
                    .into_iter()
                    .map(|(time, body)| format!("{}{body}", stamp(time))),
            );
            Ok(untimed.join("\n"))
        }
        "remove_blank_lines" => Ok(text
            .lines()
            .filter(|line| !timestamp.replace_all(line, "").trim().is_empty())
            .collect::<Vec<_>>()
            .join("\n")),
        "remove_headers" => {
            let header =
                Regex::new(r"(?i)^\s*\[(ar|al|ti|au|by|offset|re|ve|length|id):[^\]]*\]\s*$")
                    .unwrap();
            Ok(text
                .lines()
                .filter(|line| !header.is_match(line))
                .collect::<Vec<_>>()
                .join("\n"))
        }
        "replace" => replace_text(text, args),
        _ => Err(Error::new(
            "operation",
            format!("未知歌词操作：{operation}"),
        )),
    }
}

fn search_pattern(args: &Value) -> Result<(Regex, bool)> {
    let find = args["find"]
        .as_str()
        .filter(|value| !value.is_empty())
        .ok_or_else(|| Error::new("argument", "查找内容不能为空"))?;
    let regex = args["regex"].as_bool().unwrap_or(false);
    let pattern = if regex {
        find.to_owned()
    } else {
        regex::escape(find)
    };
    let matcher = RegexBuilder::new(&pattern)
        .case_insensitive(!args["case_sensitive"].as_bool().unwrap_or(true))
        .build()
        .map_err(|error| Error::new("regex", error.to_string()))?;
    Ok((matcher, regex))
}

pub fn find(text: &str, args: &Value) -> Result<Value> {
    let (matcher, _) = search_pattern(args)?;
    let mut start = 0;
    let mut position_utf16 = 0;
    let mut matches = Vec::new();
    // Bound output even for a zero-width regex on a large lyric. Ranges use
    // UTF-16 code units so they map directly to the Windows text editor.
    for (index, found) in matcher.find_iter(text).take(10_001).enumerate() {
        if index == 10_000 {
            return Ok(serde_json::json!({"matches":matches,"truncated":true}));
        }
        position_utf16 += text[start..found.start()].encode_utf16().count();
        let length_utf16 = found.as_str().encode_utf16().count();
        matches.push(serde_json::json!({
            "index":index, "start_utf16":position_utf16, "length_utf16":length_utf16, "text":found.as_str()
        }));
        start = found.end();
        position_utf16 += length_utf16;
    }
    Ok(serde_json::json!({"matches":matches,"truncated":false}))
}

fn replace_text(text: &str, args: &Value) -> Result<String> {
    let (matcher, regex) = search_pattern(args)?;
    let replacement = args["replacement"].as_str().unwrap_or("");
    let Some(index) = args.get("match_index").filter(|value| !value.is_null()) else {
        return Ok(if regex {
            matcher.replace_all(text, replacement)
        } else {
            matcher.replace_all(text, regex::NoExpand(replacement))
        }
        .into_owned());
    };
    let index = index
        .as_u64()
        .and_then(|value| usize::try_from(value).ok())
        .ok_or_else(|| Error::new("argument", "匹配序号必须是非负整数"))?;
    let captures = matcher
        .captures_iter(text)
        .nth(index)
        .ok_or_else(|| Error::new("match_not_found", "指定的匹配已不存在，请重新查找"))?;
    let range = captures
        .get(0)
        .expect("regex capture includes the complete match");
    let mut output = String::with_capacity(text.len());
    output.push_str(&text[..range.start()]);
    if regex {
        captures.expand(replacement, &mut output);
    } else {
        output.push_str(replacement);
    }
    output.push_str(&text[range.end()..]);
    Ok(output)
}

fn parse_stamp(caps: &regex::Captures) -> i64 {
    let minutes = caps[1].parse::<i64>().unwrap_or(0);
    let seconds = caps[2].parse::<i64>().unwrap_or(0);
    let fraction = caps.get(3).map(|v| v.as_str()).unwrap_or("0");
    let value = fraction.parse::<i64>().unwrap_or(0)
        * match fraction.len() {
            1 => 100,
            2 => 10,
            _ => 1,
        };
    minutes * 60000 + seconds * 1000 + value
}
fn stamp(millis: i64) -> String {
    format!(
        "[{:02}:{:02}.{:03}]",
        millis / 60000,
        (millis / 1000) % 60,
        millis % 1000
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn shift_preserves_text_and_clamps_negative() {
        assert_eq!(
            transform(
                "[ar:人]\n[00:00.20][00:01.234]歌词",
                "shift",
                &json!({"offset_ms":-300})
            )
            .unwrap(),
            "[ar:人]\n[00:00.000][00:00.934]歌词"
        );
    }
    #[test]
    fn normalize_expands_and_sorts_without_losing_headers() {
        assert_eq!(
            transform(
                "[ar:A]\n[00:02.1][00:01.020]B\n[00:00]A",
                "normalize_timestamps",
                &json!({})
            )
            .unwrap(),
            "[ar:A]\n[00:00.000]A\n[00:01.020]B\n[00:02.100]B"
        );
    }
    #[test]
    fn header_removal_keeps_sung_brackets() {
        assert_eq!(
            transform(
                "[ti:歌]\n[00:01]唱[hello]\n[by:我]",
                "remove_headers",
                &json!({})
            )
            .unwrap(),
            "[00:01]唱[hello]"
        );
    }

    #[test]
    fn occurrence_replace_uses_utf16_positions_and_preserves_literal_dollars() {
        let text = "🎶歌 Song song";
        let matches = find(text, &json!({"find":"song","case_sensitive":false})).unwrap();
        assert_eq!(matches["matches"][0]["start_utf16"], 4);
        assert_eq!(matches["matches"][1]["start_utf16"], 9);
        assert_eq!(
            transform(
                text,
                "replace",
                &json!({
                    "find":"song","replacement":"$1","case_sensitive":false,"match_index":1
                })
            )
            .unwrap(),
            "🎶歌 Song $1"
        );
    }

    #[test]
    fn downloaded_lyrics_converts_translation_and_cleans_after_alignment() {
        let text = prepare_downloaded(
            "[ar:Artist]\n[00:01.10]后台\n",
            "[00:01.10]汉字",
            "same_line",
            " / ",
            &DownloadCleanup {
                remove_timestamps: true,
                remove_headers: true,
                remove_blank_lines: true,
                translation_script: TranslationScript::Traditional,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(text, "后台 / 漢字");
    }

    #[test]
    fn recognizes_timestamp_lines_in_bomless_utf16() {
        let text = "[00:12.50]带时间轴的歌词";
        let le = text
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>();
        let be = text
            .encode_utf16()
            .flat_map(u16::to_be_bytes)
            .collect::<Vec<_>>();
        assert_eq!(lrc_utf16_encoding(&le), Some("UTF-16LE"));
        assert_eq!(lrc_utf16_encoding(&be), Some("UTF-16BE"));
        assert_eq!(lrc_utf16_encoding(text.as_bytes()), None);
    }
}
