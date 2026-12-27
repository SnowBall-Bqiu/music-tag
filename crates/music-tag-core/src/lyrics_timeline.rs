//! LRC line review uses playback time, never source text-row numbers.
use crate::error::{Error, Result};
use regex::Regex;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, HashSet};

const MAX_BYTES: usize = 2_097_152;
const MAX_LINES: usize = 100_000;

#[derive(Clone, Debug, Serialize)]
pub struct Line {
    pub index: usize,
    pub time_ms: Option<i64>,
    pub end_ms: Option<i64>,
    pub text: String,
}
#[derive(Debug, Serialize)]
pub struct Timeline {
    pub lines: Vec<Line>,
    pub synchronized: bool,
    pub warnings: Vec<String>,
}
#[derive(Debug, Serialize)]
pub struct Replacement {
    pub text: String,
    /// Number of selected target occurrences replaced, not inserted source rows.
    pub replaced_count: usize,
    pub warnings: Vec<String>,
}
struct Entry {
    line: Line,
    stamp: Option<String>,
    leading: String,
}
struct Physical {
    raw: String,
    ending: String,
    entries: Vec<usize>,
}
struct Document {
    entries: Vec<Entry>,
    physical: Vec<Physical>,
    offset: i64,
    newline: String,
}

pub fn timeline(text: &str) -> Result<Timeline> {
    let document = parse(text)?;
    let mut lines: Vec<_> = document
        .entries
        .into_iter()
        .map(|entry| entry.line)
        .collect();
    let synchronized = lines.iter().any(|line| line.time_ms.is_some());
    lines.sort_by_key(|line| (line.time_ms.unwrap_or(i64::MAX), line.index));
    Ok(Timeline {
        lines,
        synchronized,
        warnings: Vec::new(),
    })
}

pub fn replace_lines(
    target: &str,
    source: &str,
    selected_indices: &[usize],
) -> Result<Replacement> {
    if selected_indices.is_empty() || selected_indices.len() > MAX_LINES {
        return Err(Error::new(
            "lyrics_selection",
            "请选择要替换的歌词句，且不得超过100000句",
        ));
    }
    let target_document = parse(target)?;
    let source_document = parse(source)?;
    if !source_document
        .entries
        .iter()
        .any(|entry| entry.line.time_ms.is_some())
    {
        return Err(Error::new(
            "lyrics_alignment",
            "替换源没有有效时间戳，不能按文字行号替换",
        ));
    }
    let mut groups = BTreeMap::<i64, Vec<usize>>::new();
    let mut seen = HashSet::new();
    for &index in selected_indices {
        if !seen.insert(index) {
            continue;
        }
        let entry = target_document.entries.get(index).ok_or_else(|| {
            Error::new(
                "lyrics_selection",
                format!("所选歌词项{index}已失效，请刷新时间轴后重选"),
            )
        })?;
        let time = entry.line.time_ms.ok_or_else(|| {
            Error::new(
                "lyrics_alignment",
                "所选歌词包含无时间戳的句子，不能按时间段替换",
            )
        })?;
        groups.entry(time).or_default().push(index);
    }
    let mut removed = HashSet::new();
    let mut insertions = BTreeMap::<usize, Vec<String>>::new();
    let mut warnings = Vec::new();
    let untimed_source = source_document
        .entries
        .iter()
        .filter(|entry| entry.line.time_ms.is_none())
        .count();
    if untimed_source > 0 {
        warnings.push(format!(
            "替换源有{untimed_source}句无时间戳歌词，未按行号猜测对应关系，这些句子未采用。"
        ));
    }
    let mut target_time_counts = BTreeMap::<i64, usize>::new();
    for entry in &target_document.entries {
        if let Some(time) = entry.line.time_ms {
            *target_time_counts.entry(time).or_default() += 1;
        }
    }
    let mut ordered_source: Vec<_> = source_document
        .entries
        .iter()
        .filter(|entry| entry.line.time_ms.is_some())
        .collect();
    ordered_source.sort_by_key(|entry| (entry.line.time_ms.unwrap(), entry.line.index));
    for (start, indices) in groups {
        let end = target_document.entries[indices[0]].line.end_ms;
        let first = ordered_source.partition_point(|entry| entry.line.time_ms.unwrap() < start);
        let last = end
            .map(|end| ordered_source.partition_point(|entry| entry.line.time_ms.unwrap() < end))
            .unwrap_or(ordered_source.len());
        let replacements = &ordered_source[first..last];
        if replacements.is_empty() {
            warnings.push(format!("目标{start}ms时间段没有对应源歌词，该段保持不变。"));
            continue;
        }
        if end.is_none() {
            warnings.push(format!(
                "目标{start}ms为最后时间段，采用该时间及之后的源歌词；请核对结尾。"
            ));
        }
        if target_time_counts.get(&start).copied().unwrap_or(0) > indices.len() {
            warnings.push(format!(
                "目标{start}ms还有未选中的同时间歌词，已保留；请核对是否与替换源重复。"
            ));
        }
        let mut rendered = Vec::new();
        for entry in replacements {
            let raw_time = entry
                .line
                .time_ms
                .unwrap()
                .checked_add(target_document.offset)
                .filter(|time| (0..600_000_000).contains(time))
                .ok_or_else(|| {
                    Error::new(
                        "lyrics_offset",
                        "源歌词时间无法在目标offset下表示，未执行替换",
                    )
                })?;
            rendered.push(format!("{}{}", stamp(raw_time), entry.line.text));
        }
        let position = *indices.iter().min().unwrap();
        insertions.insert(position, rendered);
        removed.extend(indices);
    }
    if removed.is_empty() {
        return Err(Error::new(
            "lyrics_alignment",
            "所选时间段均无对应源歌词，目标歌词保持不变",
        ));
    }
    let mut text = String::new();
    for physical in &target_document.physical {
        if !physical.entries.iter().any(|index| removed.contains(index)) {
            text.push_str(&physical.raw);
            text.push_str(&physical.ending);
            continue;
        }
        let mut rendered = Vec::new();
        for &index in &physical.entries {
            if let Some(inserted) = insertions.get(&index) {
                rendered.extend(inserted.iter().cloned());
            }
            if !removed.contains(&index) {
                let entry = &target_document.entries[index];
                rendered.push(format!(
                    "{}{}{}",
                    entry.leading,
                    entry.stamp.as_deref().unwrap_or(""),
                    entry.line.text
                ));
            }
        }
        if rendered.is_empty() {
            continue;
        }
        let newline = if physical.ending.is_empty() {
            &target_document.newline
        } else {
            &physical.ending
        };
        text.push_str(&rendered.join(newline));
        text.push_str(&physical.ending);
    }
    if text.len() > MAX_BYTES {
        return Err(Error::new(
            "lyrics_size",
            "替换后的歌词超过2 MiB，未执行替换",
        ));
    }
    Ok(Replacement {
        text,
        replaced_count: removed.len(),
        warnings,
    })
}

fn parse(text: &str) -> Result<Document> {
    if text.len() > MAX_BYTES || text.contains('\0') {
        return Err(Error::new("lyrics_size", "歌词不得超过2 MiB或包含NUL"));
    }
    // Rust's integer parser accepts ASCII digits. Keep the grammar aligned
    // rather than matching Unicode digits and panicking during conversion.
    let timestamp = Regex::new(r"\[([0-9]{1,4}):([0-9]{2})(?:[.:]([0-9]{1,3}))?\]").unwrap();
    let offset_tag = Regex::new(r"(?i)\[offset:([^\]]*)\]").unwrap();
    let mut physical = split_lines(text);
    if physical.len() > MAX_LINES {
        return Err(Error::new("lyrics_size", "歌词行数超过100000"));
    }
    let mut offset = None;
    for line in &physical {
        if !is_header(&line.raw) {
            continue;
        }
        for tag in offset_tag.captures_iter(&line.raw) {
            let value = tag[1].trim().parse::<i64>().map_err(|_| {
                Error::new(
                    "lyrics_offset",
                    "LRC offset不是有效整数，未按不确定时间替换",
                )
            })?;
            if offset.is_some_and(|previous| previous != value) {
                return Err(Error::new(
                    "lyrics_offset",
                    "歌词存在冲突的多个offset，请先确认偏移",
                ));
            }
            offset = Some(value);
        }
    }
    let offset = offset.unwrap_or(0);
    let mut entries = Vec::new();
    let mut expanded_bytes = 0usize;
    for physical in &mut physical {
        if is_header(&physical.raw) || physical.raw.trim().is_empty() {
            continue;
        }
        let leading_len = physical.raw.len()
            - physical
                .raw
                .trim_start_matches('\u{feff}')
                .trim_start()
                .len();
        let leading = physical.raw[..leading_len].to_owned();
        let mut cursor = leading_len;
        let mut times = Vec::new();
        while let Some(caps) = timestamp.captures_at(&physical.raw, cursor) {
            let token = caps.get(0).unwrap();
            if token.start() != cursor
                && (times.is_empty()
                    || !physical.raw[cursor..token.start()]
                        .chars()
                        .all(char::is_whitespace))
            {
                break;
            }
            if times.len() == 64 {
                return Err(Error::new("lyrics_size", "单行歌词时间戳超过64个"));
            }
            let parse_number = |value: &str| {
                value
                    .parse::<i64>()
                    .map_err(|_| Error::new("lyrics_time", "歌词时间戳必须使用有效的ASCII数字"))
            };
            let minutes = parse_number(&caps[1])?;
            let seconds = parse_number(&caps[2])?;
            if seconds > 59 {
                return Err(Error::new("lyrics_time", "歌词时间戳秒数必须为00–59"));
            }
            let fraction = caps
                .get(3)
                .map(|value| {
                    parse_number(value.as_str())
                        .map(|fraction| fraction * 10i64.pow(3 - value.as_str().len() as u32))
                })
                .transpose()?
                .unwrap_or(0);
            let time = (minutes * 60_000 + seconds * 1000 + fraction)
                .checked_sub(offset)
                .ok_or_else(|| Error::new("lyrics_offset", "LRC偏移导致时间超出整数范围"))?;
            times.push((time, token.as_str().to_owned()));
            cursor = token.end();
        }
        if times.is_empty() {
            expanded_bytes = expanded_bytes.saturating_add(physical.raw.len());
            let index = entries.len();
            physical.entries.push(index);
            entries.push(Entry {
                line: Line {
                    index,
                    time_ms: None,
                    end_ms: None,
                    text: physical.raw.clone(),
                },
                stamp: None,
                leading: String::new(),
            });
        } else {
            for (time, stamp) in times {
                expanded_bytes = expanded_bytes.saturating_add(physical.raw.len() - cursor);
                if expanded_bytes > MAX_BYTES * 8 {
                    return Err(Error::new("lyrics_size", "多时间戳展开后的歌词文本过大"));
                }
                let index = entries.len();
                physical.entries.push(index);
                entries.push(Entry {
                    line: Line {
                        index,
                        time_ms: Some(time),
                        end_ms: None,
                        text: physical.raw[cursor..].to_owned(),
                    },
                    stamp: Some(stamp),
                    leading: leading.clone(),
                });
            }
        }
        if entries.len() > MAX_LINES {
            return Err(Error::new("lyrics_size", "展开后的歌词句数超过100000"));
        }
    }
    let distinct: BTreeSet<_> = entries
        .iter()
        .filter_map(|entry| entry.line.time_ms)
        .collect();
    for entry in &mut entries {
        if let Some(start) = entry.line.time_ms {
            entry.line.end_ms = distinct
                .range((std::ops::Bound::Excluded(start), std::ops::Bound::Unbounded))
                .next()
                .copied();
        }
    }
    let newline = physical
        .iter()
        .find(|line| !line.ending.is_empty())
        .map(|line| line.ending.clone())
        .unwrap_or_else(|| "\n".into());
    Ok(Document {
        entries,
        physical,
        offset,
        newline,
    })
}
fn display_time(ms: i64) -> Result<String> {
    if !(0..600_000_000).contains(&ms) {
        return Err(Error::new(
            "lyrics_time",
            "时间超出 LRC 可表示范围，请先调整偏移量",
        ));
    }
    Ok(stamp(ms))
}

fn is_header(raw: &str) -> bool {
    static HEADER: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    HEADER
        .get_or_init(|| Regex::new(r"(?i)^\s*(?:\[[a-z][a-z0-9_-]*:[^\]\r\n]*\]\s*)+$").unwrap())
        .is_match(raw.trim_start_matches('\u{feff}'))
}

fn without_offset(raw: &str) -> String {
    static OFFSET: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    OFFSET
        .get_or_init(|| Regex::new(r"(?i)\[offset:[^\]]*\]").unwrap())
        .replace_all(raw, "")
        .into_owned()
}

// Only leading, structurally valid LRC stamps are timing data. Text such as
// a bracketed passage in the middle of a lyric must survive every operation.
pub(crate) fn rewrite(text: &str, operation: &str, shift: i64) -> Result<String> {
    let doc = parse(text)?;
    let mut output = Vec::new();
    let mut timed = Vec::new();
    for row in doc.physical {
        let Some(entry) = row
            .entries
            .first()
            .map(|i| &doc.entries[*i])
            .filter(|e| e.stamp.is_some())
        else {
            if operation == "remove_headers" && is_header(&row.raw)
                || operation == "remove_blank_lines" && row.raw.trim().is_empty()
            {
                continue;
            }
            let raw = if operation == "remove_timestamps" && is_header(&row.raw) {
                let v = without_offset(&row.raw);
                if v.trim().is_empty() {
                    continue;
                }
                v
            } else {
                row.raw
            };
            if operation == "shift" {
                output.push(raw + &row.ending)
            } else {
                output.push(raw)
            }
            continue;
        };
        let body = &entry.line.text;
        match operation {
            "remove_blank_lines" => {
                if !body.trim().is_empty() {
                    output.push(row.raw)
                }
            }
            "remove_timestamps" => output.push(format!("{}{body}", entry.leading)),
            "normalize_timestamps" => {
                for index in row.entries {
                    let time = doc.entries[index].line.time_ms.unwrap() + doc.offset;
                    timed.push((
                        time,
                        format!("{}{}{body}", entry.leading, display_time(time)?),
                    ));
                }
            }
            "remove_headers" if doc.offset == 0 => output.push(row.raw),
            "shift" | "remove_headers" => {
                let mut rewritten = entry.leading.clone();
                for index in row.entries {
                    let time = doc.entries[index].line.time_ms.unwrap();
                    let time = if operation == "shift" {
                        (time + doc.offset).saturating_add(shift).max(0)
                    } else {
                        time
                    };
                    rewritten.push_str(&display_time(time)?);
                }
                rewritten.push_str(body);
                if operation == "shift" {
                    rewritten.push_str(&row.ending)
                }
                output.push(rewritten);
            }
            _ => return Err(Error::new("operation", "未知歌词操作")),
        }
    }
    timed.sort_by_key(|entry| entry.0);
    output.extend(timed.into_iter().map(|entry| entry.1));
    Ok(output.join(if operation == "shift" { "" } else { "\n" }))
}

#[derive(Default)]
struct Pair {
    original: Vec<String>,
    translated: Vec<String>,
}
pub(crate) fn merge(
    original: &str,
    translation: &str,
    mode: &str,
    connector: &str,
) -> Result<String> {
    let mut groups = BTreeMap::<i64, Pair>::new();
    let mut headers = Vec::new();
    let mut untranslated = Vec::new();
    let mut translated = Vec::new();
    let mut has_translation_time = false;
    for (input, second) in [(original, false), (translation, true)] {
        let doc = parse(input)?;
        for row in doc.physical {
            if row.entries.is_empty() && !second && is_header(&row.raw) {
                let header = without_offset(&row.raw);
                if !header.trim().is_empty() {
                    headers.push(header);
                }
            }
        }
        for entry in doc.entries {
            let body = entry.line.text.trim().to_owned();
            let Some(time) = entry.line.time_ms else {
                if second {
                    translated.push(body)
                } else {
                    untranslated.push(body)
                }
                continue;
            };
            if second && body.is_empty() {
                continue;
            }
            let pair = groups.entry(time).or_default();
            let lines = if second {
                has_translation_time = true;
                &mut pair.translated
            } else {
                &mut pair.original
            };
            if !lines.contains(&body) {
                lines.push(body)
            }
        }
    }
    if !has_translation_time {
        if translated.is_empty() {
            return Ok(original.to_owned());
        }
        return Ok(format!(
            "{}\n\n{}",
            original.trim_end(),
            translated.join("\n")
        ));
    }
    let offset = groups
        .keys()
        .next()
        .copied()
        .unwrap_or(0)
        .min(0)
        .checked_neg()
        .ok_or_else(|| Error::new("lyrics_offset", "偏移量过大"))?;
    if offset != 0 {
        headers.push(format!("[offset:{offset}]"))
    }
    let token = |time: i64| {
        display_time(
            time.checked_add(offset)
                .ok_or_else(|| Error::new("lyrics_offset", "偏移量过大"))?,
        )
    };
    let mut output = headers;
    output.extend(untranslated);
    let mut entries = groups.into_iter().peekable();
    while let Some((time, mut pair)) = entries.next() {
        let header = token(time)?;
        pair.translated.retain(|s| !pair.original.contains(s));
        if pair.original.is_empty() || pair.translated.is_empty() {
            for line in pair.original.into_iter().chain(pair.translated) {
                output.push(format!("{header}{line}"))
            }
            continue;
        }
        let converted = pair.translated.join(" / ");
        if mode == "same_line" {
            let content = pair.original.join(" / ");
            if matches!(connector, "（）" | "「」" | "『』" | "〖〗" | "【】") {
                let mut pair = connector.chars();
                let left = pair.next().unwrap();
                let right = pair.next().unwrap();
                output.push(format!("{header}{content}{left}{converted}{right}"));
            } else {
                output.push(format!("{header}{content}{connector}{converted}"))
            }
            continue;
        }
        for line in pair.original {
            output.push(format!("{header}{line}"))
        }
        let when = if mode == "delayed_translation" {
            entries.peek().map_or_else(
                || time.saturating_add(10_000),
                |(next, _)| {
                    if next.saturating_sub(time) > 10 {
                        *next - 10
                    } else {
                        time + (next - time) / 2
                    }
                },
            )
        } else {
            time
        };
        output.push(format!("{}{converted}", token(when)?));
    }
    output.extend(translated);
    Ok(output.join("\n"))
}

fn split_lines(text: &str) -> Vec<Physical> {
    let bytes = text.as_bytes();
    let mut start = 0;
    let mut cursor = 0;
    let mut lines = Vec::new();
    while cursor < bytes.len() {
        if matches!(bytes[cursor], b'\r' | b'\n') {
            let end = cursor;
            cursor += 1;
            if bytes[end] == b'\r' && bytes.get(cursor) == Some(&b'\n') {
                cursor += 1;
            }
            lines.push(Physical {
                raw: text[start..end].to_owned(),
                ending: text[end..cursor].to_owned(),
                entries: Vec::new(),
            });
            start = cursor;
        } else {
            cursor += 1;
        }
    }
    if start < text.len() {
        lines.push(Physical {
            raw: text[start..].to_owned(),
            ending: String::new(),
            entries: Vec::new(),
        });
    }
    lines
}
fn stamp(time: i64) -> String {
    format!(
        "[{:02}:{:02}.{:03}]",
        time / 60_000,
        (time / 1000) % 60,
        time % 1000
    )
}
