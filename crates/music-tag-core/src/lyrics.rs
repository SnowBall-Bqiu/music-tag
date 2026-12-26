use crate::error::{Error, Result};
use encoding_rs::{Encoding, UTF_16BE, UTF_16LE};
use opencc_fmmseg::{DictionaryMaxlength, OpenCC, OpenccConfig};
use regex::{Regex, RegexBuilder};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeMap,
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

pub(crate) fn convert_translation(
    text: &str,
    script: TranslationScript,
) -> Result<std::borrow::Cow<'_, str>> {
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

pub(crate) fn validate_template(pattern: &str) -> Result<()> {
    static TOKENS: OnceLock<Regex> = OnceLock::new();
    let rest=TOKENS.get_or_init(||Regex::new(r"(?i)\{(filename|title|artist|first_artist|firstartist|albumartist|album|track|disc|year)\}").unwrap()).replace_all(pattern,"");
    if pattern.trim().is_empty() || rest.contains(['{', '}', '\\', '/']) {
        return Err(Error::new(
            "settings",
            "歌词文件名模板含未知占位符、目录分隔符或未配对的括号",
        ));
    }
    Ok(())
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
    validate_template(template)?;
    let token = Regex::new(r"\{([a-zA-Z_]+)\}").unwrap();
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
                "first_artist" | "firstartist" => {
                    return tags
                        .get("ARTIST")
                        .and_then(|v| v.first())
                        .cloned()
                        .unwrap_or_default();
                }
                "albumartist" => "ALBUMARTIST",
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
            let connector = if matches!(key, "ARTIST" | "ALBUMARTIST") {
                settings["artist_connector"].as_str().unwrap_or("; ")
            } else {
                "; "
            };
            tags.get(key).map(|v| v.join(connector)).unwrap_or_default()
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
    crate::lyrics_timeline::merge(original, translation, mode, connector)
}

#[derive(Serialize)]
pub(crate) struct Import {
    pub text: String,
    pub encoding: String,
    pub confidence: &'static str,
    pub requires_confirmation: bool,
    pub candidates: Vec<&'static str>,
    pub suspicious_lines: Vec<usize>,
    pub warnings: Vec<&'static str>,
}

pub(crate) fn import(path: &Path, label: Option<&str>) -> Result<Import> {
    let bytes = read_lrc_bytes(path)?;
    let selected = label
        .map(str::trim)
        .filter(|s| !s.eq_ignore_ascii_case("auto"));
    let mut candidates = Vec::new();
    let (text, encoding, confidence) = if let Some((encoding, offset)) = Encoding::for_bom(&bytes) {
        if let Some(label) = selected {
            let generic = matches!(
                label.to_ascii_lowercase().as_str(),
                "utf-16" | "utf16" | "unicode"
            );
            if !(Encoding::for_label(label.as_bytes()) == Some(encoding)
                || generic && (encoding == UTF_16LE || encoding == UTF_16BE))
            {
                return Err(Error::new("encoding", "所选编码与歌词文件的 BOM 不一致"));
            }
        }
        (
            crate::text_encoding::decode(&bytes[offset..], encoding.name())?,
            encoding.name().to_owned(),
            "bom",
        )
    } else if let Some(label) = selected {
        (
            crate::text_encoding::decode(&bytes, label)?,
            label.to_owned(),
            "explicit",
        )
    } else if let Some(label) = lrc_utf16_encoding(&bytes) {
        (
            crate::text_encoding::decode(&bytes, label)?,
            label.to_owned(),
            "structure",
        )
    } else if let Ok(text) = std::str::from_utf8(&bytes) {
        (text.to_owned(), "UTF-8".into(), "utf8")
    } else {
        // Many legacy CJK sequences are valid in more than one encoding.
        // Give a preview but do not let ambiguous guesses become tag writes.
        let mut decoded = None;
        for name in ["GB18030", "Big5", "Shift_JIS", "EUC-KR", "windows-1252"] {
            if let Ok(text) = crate::text_encoding::decode(&bytes, name) {
                if decoded.is_none() {
                    decoded = Some((text, name.to_owned(), "unconfirmed"))
                }
                candidates.push(name);
            }
        }
        decoded.ok_or_else(|| Error::new("encoding", "歌词编码无法识别，请指定编码"))?
    };
    if text.contains('\0') {
        return Err(Error::new(
            "encoding",
            "歌词含有 NUL 字符，请检查是否应选择 UTF-16 或其他编码",
        ));
    }
    let uncertain = confidence == "unconfirmed";
    let suspicious_lines: Vec<_> = text
        .lines()
        .enumerate()
        .filter_map(|(i, line)| {
            (line.chars().any(|ch| {
                ch == '\u{fffd}' || ch.is_control() && ch != '\t' || uncertain && !ch.is_ascii()
            }))
            .then_some(i + 1)
        })
        .take(50)
        .collect();
    let requires_confirmation = uncertain || (selected.is_none() && !suspicious_lines.is_empty());
    let warnings = if requires_confirmation {
        vec!["自动检测结果需要人工核对，请指定正确编码后再导入。"]
    } else {
        Vec::new()
    };
    Ok(Import {
        text,
        encoding,
        confidence,
        requires_confirmation,
        candidates,
        suspicious_lines,
        warnings,
    })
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
    if !bytes.len().is_multiple_of(2) {
        return None;
    }
    let prefix_len = bytes
        .chunks_exact(2)
        .take_while(|pair| {
            pair[0] == 0 && pair[1].is_ascii_whitespace()
                || pair[1] == 0 && pair[0].is_ascii_whitespace()
        })
        .count()
        * 2;
    let bytes = &bytes[prefix_len..];
    let mut le = 0;
    let mut be = 0;
    for pair in bytes.chunks_exact(2).take(128) {
        le += usize::from(pair[0].is_ascii_graphic() && pair[1] == 0);
        be += usize::from(pair[0] == 0 && pair[1].is_ascii_graphic());
    }
    if le >= 4 && (be == 0 || le > be * 3) && bytes.starts_with(&[b'[', 0]) {
        Some("UTF-16LE")
    } else if be >= 4 && (le == 0 || be > le * 3) && bytes.starts_with(&[0, b'[']) {
        Some("UTF-16BE")
    } else {
        None
    }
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
    match operation {
        "shift"
        | "normalize_timestamps"
        | "remove_timestamps"
        | "remove_blank_lines"
        | "remove_headers" => crate::lyrics_timeline::rewrite(
            text,
            operation,
            args["offset_ms"].as_i64().unwrap_or(0),
        ),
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
    let start_index = match args.get("start_index") {
        Some(v) => v
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .ok_or_else(|| Error::new("argument", "起始匹配序号必须是非负整数"))?,
        None => 0,
    };
    let mut total = 0usize;
    for (index, found) in matcher.find_iter(text).enumerate() {
        total = index + 1;
        if index < start_index || matches.len() >= 10_000 {
            continue;
        }
        position_utf16 += text[start..found.start()].encode_utf16().count();
        let length_utf16 = found.as_str().encode_utf16().count();
        matches.push(serde_json::json!({
            "index":index, "start_utf16":position_utf16, "length_utf16":length_utf16, "text":found.as_str()
        }));
        start = found.end();
        position_utf16 += length_utf16;
    }
    let end = start_index.saturating_add(matches.len());
    Ok(
        serde_json::json!({"matches":matches,"start_index":start_index,"total":total,"truncated":end<total,"next_index":(end<total).then_some(end)}),
    )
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
