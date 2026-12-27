//! Preview-first local batch editing. All writes pass through files::save.
use crate::{
    error::{Error, Result},
    files,
};
use regex::Regex;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashSet},
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

#[derive(Deserialize)]
pub struct FilenameTagsOptions {
    pub paths: Vec<String>,
    pub pattern: String,
    #[serde(default)]
    pub regex: bool,
    #[serde(default)]
    pub groups: BTreeMap<String, String>,
}

#[derive(Deserialize)]
pub struct TransformOptions {
    pub paths: Vec<String>,
    pub fields: Vec<String>,
    pub operation: String,
    pub find: Option<String>,
    pub replacement: Option<String>,
    #[serde(default)]
    pub regex: bool,
}

#[derive(Deserialize)]
pub struct FilenameTransformOptions {
    #[serde(default = "yes")]
    pub sidecars: bool,
    pub paths: Vec<String>,
    pub operation: String,
}

#[derive(Deserialize)]
pub struct RedecodeOptions {
    pub paths: Vec<String>,
    pub fields: Vec<String>,
    pub from_encoding: String,
    pub to_encoding: String,
}

#[derive(Deserialize)]
pub struct ApplyItem {
    pub path: String,
    pub source_version: String,
    pub updates: BTreeMap<String, Option<Vec<String>>>,
}

#[derive(Deserialize)]
pub struct ApplyOptions {
    pub items: Vec<ApplyItem>,
    pub keep_modified_time: Option<bool>,
    pub id3v2_version: Option<u32>,
}

fn yes() -> bool {
    true
}

#[derive(Deserialize)]
pub struct OrganizePreviewOptions {
    pub paths: Vec<String>,
    pub destination: String,
    pub pattern: String,
    #[serde(default = "yes")]
    pub include_sidecars: bool,
}

#[derive(Deserialize)]
pub struct OrganizeApplyOptions {
    pub items: Vec<files::RenameItem>,
    #[serde(default = "yes")]
    pub include_sidecars: bool,
}

pub(crate) fn valid_key(key: &str) -> Result<()> {
    if key.is_empty()
        || key.len() > 256
        || key != key.to_uppercase()
        || key.chars().any(char::is_control)
        || key.trim() != key
    {
        return Err(Error::new(
            "field",
            format!("字段必须是大写 TagLib 属性名：{key}"),
        ));
    }
    Ok(())
}

fn template_field(name: &str) -> Result<Option<String>> {
    Ok(Some(
        match name.to_ascii_lowercase().as_str() {
            "ignore" | "skip" => return Ok(None),
            "title" => "TITLE",
            "artist" => "ARTIST",
            "album" => "ALBUM",
            "albumartist" => "ALBUMARTIST",
            "track" | "tracknumber" => "TRACKNUMBER",
            "disc" | "discnumber" => "DISCNUMBER",
            "year" | "date" => "DATE",
            "genre" => "GENRE",
            "comment" => "COMMENT",
            "composer" => "COMPOSER",
            "conductor" => "CONDUCTOR",
            "lyricist" => "LYRICIST",
            "copyright" => "COPYRIGHT",
            "lyrics" => "LYRICS",
            "bpm" => "BPM",
            "isrc" => "ISRC",
            "publisher" | "label" => "LABEL",
            "grouping" => "GROUPING",
            _ => return Err(Error::new("pattern", format!("未知字段占位符 {{{name}}}"))),
        }
        .to_owned(),
    ))
}

struct Extractor {
    expression: Regex,
    groups: Vec<(usize, String)>,
}

fn extractor(options: &FilenameTagsOptions) -> Result<Extractor> {
    if options.pattern.trim().is_empty() {
        return Err(Error::new("pattern", "提取规则不能为空"));
    }
    let (pattern, mapped) = if options.regex {
        (options.pattern.clone(), None)
    } else {
        let token = Regex::new(r"\{([A-Za-z]+)\}").unwrap();
        let mut pattern = String::from("(?s)^");
        let mut mapped = Vec::new();
        let mut end = 0;
        let mut count = 0;
        for captures in token.captures_iter(&options.pattern) {
            let whole = captures.get(0).unwrap();
            pattern.push_str(&regex::escape(&options.pattern[end..whole.start()]));
            count += 1;
            if let Some(key) = template_field(&captures[1])? {
                pattern.push_str("(.+?)");
                mapped.push((count, key));
            } else {
                pattern.push_str("(.*?)");
            }
            end = whole.end();
        }
        pattern.push_str(&regex::escape(&options.pattern[end..]));
        pattern.push('$');
        if mapped.is_empty() {
            return Err(Error::new("pattern", "规则至少需要一个字段占位符"));
        }
        (pattern, Some(mapped))
    };
    let expression = regex::RegexBuilder::new(&pattern)
        .size_limit(4 * 1024 * 1024)
        .build()
        .map_err(|e| Error::new("pattern", format!("提取正则表达式无效：{e}")))?;
    let groups = if let Some(mapped) = mapped {
        mapped
    } else {
        let names: BTreeMap<&str, usize> = expression
            .capture_names()
            .enumerate()
            .filter_map(|(index, name)| name.map(|name| (name, index)))
            .collect();
        if options.groups.is_empty() {
            let mut mapped = Vec::new();
            for (name, index) in names {
                if let Some(key) = template_field(name)? {
                    mapped.push((index, key));
                }
            }
            mapped
        } else {
            let mut mapped = Vec::new();
            for (group, key) in &options.groups {
                valid_key(key)?;
                let index = group
                    .parse::<usize>()
                    .ok()
                    .or_else(|| names.get(group.as_str()).copied())
                    .filter(|index| *index > 0 && *index < expression.captures_len())
                    .ok_or_else(|| {
                        Error::new("pattern", format!("正则表达式没有捕获组 {group}"))
                    })?;
                mapped.push((index, key.clone()));
            }
            mapped
        }
    };
    if groups.is_empty() {
        return Err(Error::new(
            "pattern",
            "请提供捕获组到字段的映射，或使用 title、artist 等命名捕获组",
        ));
    }
    Ok(Extractor { expression, groups })
}

pub fn filename_tags_preview(
    options: FilenameTagsOptions,
    cancelled: &AtomicBool,
) -> Result<Value> {
    let progress = crate::progress::Scope::new("filename_tags_preview", Some(options.paths.len()));
    let extractor = extractor(&options)?;
    let mut rows = Vec::new();
    for raw in options.paths {
        if cancelled.load(Ordering::Relaxed) {
            break;
        }
        let _item = progress.item(&raw);
        let result = (|| -> Result<Value> {
            let path = files::normalized(Path::new(&raw))?;
            let version = files::preview_version(&path)?;
            if !path.is_file() {
                return Err(Error::new("path", "路径不是文件"));
            }
            let name = path
                .file_stem()
                .and_then(|s| s.to_str())
                .ok_or_else(|| Error::new("path", "文件名无法读取"))?;
            let captures = extractor
                .expression
                .captures(name)
                .ok_or_else(|| Error::new("pattern", "文件名与提取规则不匹配"))?;
            let mut updates: BTreeMap<String, Vec<String>> = BTreeMap::new();
            for (group, key) in &extractor.groups {
                let Some(value) = captures.get(*group) else {
                    continue;
                };
                let value = value.as_str().trim();
                if value.is_empty() {
                    continue;
                }
                updates
                    .entry(key.clone())
                    .or_default()
                    .push(value.to_owned());
            }
            if updates.is_empty() {
                return Err(Error::new("pattern", "未提取到非空字段，未生成写入操作"));
            }
            checked_row(
                &path,
                version,
                json!({"path":files::display(&path),"updates":updates}),
            )
        })();
        rows.push(match result {
            Ok(value) => value,
            Err(e) => json!({"path":raw,"updates":{},"error":e.message}),
        });
    }
    Ok(Value::Array(rows))
}

enum Transformation {
    Replace {
        find: String,
        replacement: String,
        expression: Option<Regex>,
    },
    Upper,
    Lower,
    Title,
    Trim,
    Simplified,
    Traditional,
}

fn transformation(options: &TransformOptions) -> Result<Transformation> {
    Ok(match options.operation.as_str() {
        "replace" => {
            let find = options
                .find
                .as_deref()
                .filter(|s| !s.is_empty())
                .ok_or_else(|| Error::new("find", "查找内容不能为空"))?;
            let expression = if options.regex {
                Some(
                    regex::RegexBuilder::new(find)
                        .size_limit(4 * 1024 * 1024)
                        .build()
                        .map_err(|e| Error::new("pattern", format!("查找正则表达式无效：{e}")))?,
                )
            } else {
                None
            };
            Transformation::Replace {
                find: find.to_owned(),
                replacement: options.replacement.clone().unwrap_or_default(),
                expression,
            }
        }
        "upper" => Transformation::Upper,
        "lower" => Transformation::Lower,
        "title" => Transformation::Title,
        "trim" => Transformation::Trim,
        "simplified" => Transformation::Simplified,
        "traditional" => Transformation::Traditional,
        operation => {
            return Err(Error::new(
                "operation",
                format!("未知批量操作：{operation}"),
            ));
        }
    })
}

fn title_case(value: &str) -> String {
    let mut first = true;
    let mut result = String::with_capacity(value.len());
    for character in value.chars() {
        if character.is_alphanumeric() {
            if first {
                result.extend(character.to_uppercase());
            } else {
                result.extend(character.to_lowercase());
            }
            first = false;
        } else {
            result.push(character);
            if character != '\'' && character != '’' {
                first = true;
            }
        }
    }
    result
}

fn transform(value: &str, operation: &Transformation) -> Result<String> {
    Ok(match operation {
        Transformation::Replace {
            find,
            replacement,
            expression,
        } => {
            if let Some(expression) = expression {
                expression
                    .replace_all(value, replacement.as_str())
                    .into_owned()
            } else {
                value.replace(find, replacement)
            }
        }
        Transformation::Upper => value.to_uppercase(),
        Transformation::Lower => value.to_lowercase(),
        Transformation::Title => title_case(value),
        Transformation::Trim => value.trim().to_owned(),
        Transformation::Simplified => chinese_script(value, false)?,
        Transformation::Traditional => chinese_script(value, true)?,
    })
}

// Use the same built-in dictionary for filename, tag and translation previews.
fn chinese_script(value: &str, traditional: bool) -> Result<String> {
    use crate::lyrics::{TranslationScript, convert_translation};
    let script = if traditional {
        TranslationScript::Traditional
    } else {
        TranslationScript::Simplified
    };
    Ok(convert_translation(value, script)?.into_owned())
}

pub fn tags_transform_preview(options: TransformOptions, cancelled: &AtomicBool) -> Result<Value> {
    let progress = crate::progress::Scope::new("tags_transform_preview", Some(options.paths.len()));
    if options.fields.is_empty() {
        return Err(Error::new("field", "请至少选择一个字段"));
    }
    for field in &options.fields {
        valid_key(field)?;
    }
    let operation = transformation(&options)?;
    let mut rows = Vec::new();
    for raw in &options.paths {
        if cancelled.load(Ordering::Relaxed) {
            break;
        }
        let _item = progress.item(raw);
        let result = (|| -> Result<Value> {
            let version = files::preview_version(Path::new(raw))?;
            let audio = files::read_summary(Path::new(raw))?;
            let mut updates = BTreeMap::new();
            let mut before = BTreeMap::new();
            for key in &options.fields {
                if let Some(values) = audio.tags.get(key) {
                    let mapped = values
                        .iter()
                        .map(|v| transform(v, &operation))
                        .collect::<Result<Vec<_>>>()?
                        .into_iter()
                        .filter(|v| !v.is_empty())
                        .collect::<Vec<_>>();
                    if &mapped != values {
                        updates.insert(key.clone(), mapped);
                        before.insert(key.clone(), values.clone());
                    }
                }
            }
            checked_row(
                Path::new(&audio.path),
                version,
                json!({"path":audio.path,"updates":updates,"before":before}),
            )
        })();
        rows.push(match result {
            Ok(value) => value,
            Err(e) => json!({"path":raw,"updates":{},"error":e.message}),
        });
    }
    Ok(Value::Array(rows))
}

fn checked_row(path: &Path, version: String, mut row: Value) -> Result<Value> {
    if files::preview_version(path)? != version {
        return Err(Error::new("stale_preview", "预览期间文件已改变"));
    }
    row["source_version"] = json!(version);
    Ok(row)
}

pub fn tags_apply(
    root: &Path,
    mut automatic: std::collections::HashMap<String, std::path::PathBuf>,
    options: ApplyOptions,
    cancelled: &AtomicBool,
) -> Result<Value> {
    let progress = crate::progress::Scope::new("tags_apply", Some(options.items.len()));
    let operation_id = files::begin_batch_operation(root, "save")?;
    let mut succeeded = Vec::new();
    let mut failed = Vec::new();
    let mut uncertain = Vec::new();
    let mut interrupted = Vec::new();
    let mut seen = HashSet::new();
    for item in options.items {
        if cancelled.load(Ordering::Relaxed) {
            break;
        }
        let _item = progress.item(&item.path);
        let result = (|| -> Result<Value> {
            let key = crate::store::path_key(&item.path);
            if !seen.insert(key) {
                return Err(Error::new(
                    "duplicate",
                    "同一文件在本批次出现多次，请重新预览",
                ));
            }
            for field in item.updates.keys() {
                valid_key(field)?;
            }
            files::save_with_field_policy_in_versioned_operation(
                root,
                files::SaveOptions {
                    paths: vec![item.path.clone()],
                    updates: item.updates,
                    pictures: None,
                    intent: files::SaveIntent {
                        automatic_targets: Some(
                            automatic.remove_entry(&item.path).into_iter().collect(),
                        ),
                        ..Default::default()
                    },
                    clear: false,
                    id3v2_version: options.id3v2_version,
                    keep_modified_time: options.keep_modified_time,
                },
                cancelled,
                &[],
                false,
                None,
                &operation_id,
                &item.source_version,
            )
        })();
        match result {
            Ok(batch) => {
                for (field, target) in [
                    ("succeeded", &mut succeeded),
                    ("failed", &mut failed),
                    ("uncertain", &mut uncertain),
                    ("interrupted", &mut interrupted),
                ] {
                    if let Some(items) = batch[field].as_array() {
                        target.extend(items.iter().cloned());
                    }
                }
            }
            Err(error) => {
                failed.push(json!({"path":item.path,"code":error.code,"message":error.message}))
            }
        }
    }
    Ok(
        json!({"operation_id":operation_id,"succeeded":succeeded,"failed":failed,"uncertain":uncertain,"interrupted":interrupted,"cancelled":cancelled.load(Ordering::Relaxed)}),
    )
}

fn filename_component(value: &str) -> Result<String> {
    let value: String = value
        .chars()
        .map(|c| {
            if files::invalid_filename_char(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    let value = value.trim().trim_end_matches([' ', '.']).to_owned();
    if value.is_empty() || value == "." || value == ".." {
        return Err(Error::new(
            "pattern",
            "模板生成了空目录或空文件名，请检查字段内容",
        ));
    }
    if cfg!(target_os = "linux") && value.len() > 255 {
        return Err(Error::new("pattern", "模板生成的单段文件名超过 255 字节"));
    }
    if cfg!(windows) && value.encode_utf16().count() > 255 {
        return Err(Error::new(
            "pattern",
            "模板生成的单段文件名超过 Windows 255 字符限制",
        ));
    }
    Ok(if files::reserved_filename(&value) {
        format!("_{value}")
    } else {
        value
    })
}

pub fn organize_preview(
    options: OrganizePreviewOptions,
    artist_connector: &str,
    cancelled: &AtomicBool,
) -> Result<Value> {
    let progress = crate::progress::Scope::new("organize_preview", Some(options.paths.len()));
    let destination = Path::new(&options.destination);
    if !destination.is_absolute() {
        return Err(Error::new("path", "整理目标必须是绝对目录路径"));
    }
    let destination = files::normalized(destination)?;
    if !destination.is_dir() {
        return Err(Error::new("path", "整理目标不是目录"));
    }
    let pattern = options.pattern.replace('\\', "/");
    let segments: Vec<_> = pattern.split('/').collect();
    if segments
        .iter()
        .any(|s| s.trim().is_empty() || *s == "." || *s == "..")
    {
        return Err(Error::new(
            "pattern",
            "目录模板必须使用相对目录，且不能包含空段、. 或 ..",
        ));
    }
    let token = Regex::new(r"\{([A-Za-z_]+)(?::([0-9]{1,2}))?\}").unwrap();
    if token.replace_all(&pattern, "").contains(['{', '}']) {
        return Err(Error::new("pattern", "整理模板含有未闭合或未知占位符"));
    }
    let mut sources = HashSet::new();
    let mut rows = Vec::new();
    for raw in options.paths {
        if cancelled.load(Ordering::Relaxed) {
            break;
        }
        let _item = progress.item(&raw);
        let result = (|| -> Result<Value> {
            let version = files::preview_version(Path::new(&raw))?;
            let audio = files::read_summary(Path::new(&raw))?;
            if !sources.insert(crate::store::path_key(&audio.path)) {
                return Err(Error::new("duplicate", "同一文件出现多次"));
            }
            let source = Path::new(&audio.path);
            let extension = source.extension().unwrap_or_default().to_string_lossy();
            let mut target = destination.clone();
            for (index, segment) in segments.iter().enumerate() {
                let mut error = None;
                let mut name = token
                    .replace_all(segment, |caps: &regex::Captures| {
                        let field = caps[1].to_ascii_lowercase();
                        let value = if field == "filename" {
                            source
                                .file_stem()
                                .unwrap_or_default()
                                .to_string_lossy()
                                .into_owned()
                        } else if field == "ext" {
                            extension.to_string()
                        } else {
                            let first = matches!(field.as_str(), "first_artist" | "firstartist");
                            match template_field(if first { "artist" } else { &field }) {
                                Ok(Some(key)) => {
                                    let values = audio.tags.get(&key).or_else(|| {
                                        if key == "ALBUMARTIST" {
                                            audio.tags.get("ARTIST")
                                        } else {
                                            None
                                        }
                                    });
                                    let values = values
                                        .into_iter()
                                        .flatten()
                                        .filter(|v| !v.trim().is_empty())
                                        .map(String::as_str)
                                        .collect::<Vec<_>>();
                                    if values.is_empty() {
                                        error = Some(Error::new(
                                            "missing_field",
                                            format!("缺少字段 {key}，无法生成目录或文件名"),
                                        ));
                                        String::new()
                                    } else if first {
                                        values[0].to_owned()
                                    } else {
                                        values.join(
                                            if matches!(key.as_str(), "ARTIST" | "ALBUMARTIST") {
                                                artist_connector
                                            } else {
                                                "; "
                                            },
                                        )
                                    }
                                }
                                Ok(None) => {
                                    error =
                                        Some(Error::new("pattern", "目录模板不支持 ignore/skip"));
                                    String::new()
                                }
                                Err(e) => {
                                    error = Some(e);
                                    String::new()
                                }
                            }
                        };
                        let value = if let Some(width) = caps.get(2) {
                            let width = width.as_str().parse::<usize>().unwrap_or(0);
                            if (1..=20).contains(&width)
                                && ["track", "tracknumber", "disc", "discnumber"]
                                    .contains(&field.as_str())
                            {
                                match value
                                    .split('/')
                                    .next()
                                    .unwrap_or_default()
                                    .trim()
                                    .parse::<u32>()
                                {
                                    Ok(value) => format!("{value:0width$}"),
                                    Err(_) => {
                                        error = Some(Error::new(
                                            "pattern",
                                            "曲序/碟序不是可补零的数字",
                                        ));
                                        value
                                    }
                                }
                            } else {
                                error = Some(Error::new(
                                    "pattern",
                                    "补零宽度仅可用于曲序/碟序，范围 1～20",
                                ));
                                value
                            }
                        } else {
                            value
                        };
                        // filename_component sanitizes the whole substituted segment.
                        value
                    })
                    .into_owned();
                if let Some(error) = error {
                    return Err(error);
                }
                if index + 1 == segments.len()
                    && !extension.is_empty()
                    && !Path::new(&name)
                        .extension()
                        .is_some_and(|v| v.to_string_lossy().eq_ignore_ascii_case(&extension))
                {
                    name.push('.');
                    name.push_str(&extension);
                }
                target.push(filename_component(&name)?);
                // Existing junctions must not redirect a generated subdirectory
                // outside the folder selected by the user.
                if index + 1 != segments.len() && target.exists() {
                    let actual = files::normalized(&target)?;
                    if !actual.starts_with(&destination) {
                        return Err(Error::new("path", "目标子目录链接指向所选目录之外"));
                    }
                    if !actual.is_dir() {
                        return Err(Error::new("path", "模板生成的目录位置已被同名文件占用"));
                    }
                }
            }
            files::move_preview(
                source,
                &target,
                options.include_sidecars,
                Some(&destination),
                &version,
            )
        })();
        rows.push(match result {
            Ok(row) => row,
            Err(e) => json!({"from":raw,"to":"","exists":false,"error":e.message}),
        });
    }
    files::mark_collisions(&mut rows);
    Ok(Value::Array(rows))
}

pub fn organize_apply(
    root: &Path,
    options: OrganizeApplyOptions,
    cancelled: &AtomicBool,
) -> Result<Value> {
    files::organize_apply(root, &options.items, options.include_sidecars, cancelled)
}

pub fn filename_transform_preview(
    options: FilenameTransformOptions,
    cancelled: &AtomicBool,
) -> Result<Value> {
    let progress =
        crate::progress::Scope::new("filename_transform_preview", Some(options.paths.len()));
    let traditional = match options.operation.as_str() {
        "traditional" => true,
        "simplified" => false,
        other => {
            return Err(Error::new(
                "operation",
                format!("不支持的文件名转换：{other}"),
            ));
        }
    };
    let mut rows = Vec::new();
    for raw in options.paths {
        if cancelled.load(Ordering::Relaxed) {
            break;
        }
        let _item = progress.item(&raw);
        let result = (|| -> Result<Value> {
            let source = files::normalized(Path::new(&raw))?;
            let version = files::preview_version(&source)?;
            files::read_summary(&source)?;
            if !source.is_file() {
                return Err(Error::new("path", "路径不是文件"));
            }
            let stem = source
                .file_stem()
                .and_then(|s| s.to_str())
                .ok_or_else(|| Error::new("path", "文件名无法读取"))?;
            let mut name = chinese_script(stem, traditional)?;
            if let Some(extension) = source.extension() {
                name.push('.');
                name.push_str(&extension.to_string_lossy());
            }
            if filename_component(&name)? != name {
                return Err(Error::new(
                    "rename",
                    "转换后的文件名不符合当前平台的文件名规则",
                ));
            }
            let target = source.with_file_name(name);
            files::move_preview(&source, &target, options.sidecars, None, &version)
        })();
        rows.push(match result {
            Ok(row) => row,
            Err(e) => json!({"from":raw,"to":"","exists":false,"error":e.message}),
        });
    }
    files::mark_collisions(&mut rows);
    Ok(Value::Array(rows))
}

pub fn tags_redecode_preview(options: RedecodeOptions, cancelled: &AtomicBool) -> Result<Value> {
    let progress = crate::progress::Scope::new("tags_redecode_preview", Some(options.paths.len()));
    if options.fields.is_empty() {
        return Err(Error::new("field", "请至少选择一个字段"));
    }
    for field in &options.fields {
        valid_key(field)?;
    }
    crate::text_encoding::redecode("", &options.from_encoding, &options.to_encoding)?;
    let mut rows = Vec::new();
    for raw in options.paths {
        if cancelled.load(Ordering::Relaxed) {
            break;
        }
        let _item = progress.item(&raw);
        let result = (|| -> Result<Value> {
            let version = files::preview_version(Path::new(&raw))?;
            let audio = files::read_summary(Path::new(&raw))?;
            let mut updates = BTreeMap::new();
            let mut before = BTreeMap::new();
            for field in &options.fields {
                if let Some(values) = audio.tags.get(field) {
                    let converted = values
                        .iter()
                        .map(|value| {
                            crate::text_encoding::redecode(
                                value,
                                &options.from_encoding,
                                &options.to_encoding,
                            )
                        })
                        .collect::<Result<Vec<_>>>()?;
                    if converted.iter().any(|value| value.contains('\0')) {
                        return Err(Error::new("encoding", "转换结果包含空字符，未生成替换内容"));
                    }
                    if &converted != values {
                        updates.insert(field.clone(), converted);
                        before.insert(field.clone(), values.clone());
                    }
                }
            }
            checked_row(
                Path::new(&audio.path),
                version,
                json!({"path":audio.path,"updates":updates,"before":before}),
            )
        })();
        rows.push(match result {
            Ok(row) => row,
            Err(e) => json!({"path":raw,"updates":{},"error":e.message}),
        });
    }
    Ok(Value::Array(rows))
}
