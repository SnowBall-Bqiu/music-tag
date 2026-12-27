//! Per-track lyrics and artwork operations. One preview row describes one
//! audio file and the sidecar paths that belong to it.
use crate::{
    covers,
    error::{Error, Result},
    files, lyrics, progress, store,
};
use music_tag_taglib::{AudioFile, Picture};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Operation {
    LyricsTransform,
    LyricsImport,
    LyricsExport,
    CoverExport,
    CoverResize,
}

#[derive(Deserialize, Serialize)]
struct Options {
    operation: Operation,
    #[serde(default)]
    operations: Vec<String>,
    directory: Option<String>,
    encoding: Option<String>,
    format: Option<String>,
    max_dimension: Option<u32>,
    quality: Option<u8>,
    max_bytes: Option<usize>,
    picture_index: Option<usize>,
}

impl Options {
    fn read(args: &Value) -> Result<Self> {
        let mut options: Self = serde_json::from_value(args.clone())?;
        if let Some(directory) = &options.directory {
            let path = files::normalized(Path::new(directory))?;
            if !path.is_dir() {
                return Err(Error::new("directory", "指定路径不是目录"));
            }
            options.directory = Some(files::display(&path));
        }
        if matches!(options.operation, Operation::LyricsTransform)
            && (options.operations.is_empty()
                || options.operations.iter().any(|name| {
                    !matches!(
                        name.as_str(),
                        "normalize_timestamps"
                            | "remove_timestamps"
                            | "remove_blank_lines"
                            | "remove_headers"
                    )
                }))
        {
            return Err(Error::new("operation", "请选择有效的批量歌词清理操作"));
        }
        if matches!(options.operation, Operation::CoverResize) {
            covers::ResizeRequest::parse(args)?;
        }
        Ok(options)
    }

    fn key(&self, settings: &Value) -> Result<String> {
        let policy = matches!(self.operation, Operation::CoverResize).then(|| {
            json!({
                "format":settings["cover_write_format"],"quality":settings["cover_write_quality"],
                "dimension":settings["cover_max_dimension"],"bytes":settings["max_cover_bytes"]
            })
        });
        Ok(serde_json::to_string(&(self, policy))?)
    }
    fn writes_tags(&self) -> bool {
        matches!(
            self.operation,
            Operation::LyricsTransform | Operation::LyricsImport | Operation::CoverResize
        )
    }

    fn folder<'a>(&'a self, audio: &'a Path) -> Result<&'a Path> {
        self.directory
            .as_deref()
            .map(Path::new)
            .or_else(|| audio.parent())
            .ok_or_else(|| Error::new("directory", "无法确定文件目录"))
    }
}

#[derive(Deserialize, Serialize, PartialEq, Eq)]
struct PreviewItem {
    path: String,
    source_version: String,
    options_key: String,
    sidecar: Option<String>,
    sidecar_version: Option<String>,
    outputs: Vec<String>,
    details: Value,
}

struct Output {
    field: &'static str,
    path: PathBuf,
    data: Vec<u8>,
}

enum Work {
    Lyrics(Vec<String>),
    Pictures(Vec<Picture>),
    Export(Vec<Output>),
}

pub fn preview(root: &Path, args: &Value, cancelled: &AtomicBool) -> Result<Value> {
    let options = Options::read(args)?;
    let settings = crate::settings::read(root)?;
    let options_key = options.key(&settings)?;
    let paths: Vec<String> = serde_json::from_value(args["paths"].clone())?;
    let progress = progress::Scope::new("media_batch_preview", Some(paths.len()));
    let mut items = Vec::new();
    let mut failed = Vec::new();
    let mut seen = HashSet::new();
    for raw in paths {
        if cancelled.load(Ordering::Relaxed) {
            break;
        }
        let _item = progress.item(&raw);
        match prepare(root, Path::new(&raw), &options, &options_key, &settings) {
            Ok((item, _)) if seen.insert(store::path_key(&item.path)) => items.push(item),
            Ok(_) => failed.push(failure(&raw, Error::new("duplicate", "同一音频出现多次"))),
            Err(error) => failed.push(failure(&raw, error)),
        }
    }
    let mut output_counts = HashMap::new();
    for path in items.iter().flat_map(|item| &item.outputs) {
        *output_counts.entry(store::path_key(path)).or_insert(0) += 1;
    }
    items.retain(|item| {
        if let Some(path) = item
            .outputs
            .iter()
            .find(|path| output_counts[&store::path_key(path)] > 1)
        {
            failed.push(failure(
                &item.path,
                Error::new(
                    "duplicate_output",
                    format!("多项操作将生成同名文件：{path}"),
                ),
            ));
            false
        } else {
            true
        }
    });
    Ok(json!({"items":items,"failed":failed,"cancelled":cancelled.load(Ordering::Relaxed)}))
}

pub fn apply(root: &Path, args: &Value, cancelled: &AtomicBool) -> Result<Value> {
    let options = Options::read(args)?;
    let settings = crate::settings::read(root)?;
    let options_key = options.key(&settings)?;
    let approved: Vec<PreviewItem> = serde_json::from_value(args["items"].clone())?;
    let mut seen = HashSet::new();
    let mut outputs = HashSet::new();
    for item in &approved {
        if !seen.insert(store::path_key(&item.path))
            || item
                .outputs
                .iter()
                .any(|path| !outputs.insert(store::path_key(path)))
        {
            return Err(Error::new("duplicate", "预览中的音频或输出路径重复"));
        }
    }
    let operation_id = if options.writes_tags() && !approved.is_empty() {
        Some(files::begin_batch_operation(root, "save")?)
    } else {
        None
    };
    let progress = progress::Scope::new("media_batch_apply", Some(approved.len()));
    let mut succeeded = Vec::new();
    let mut failed = Vec::new();
    let mut uncertain = Vec::new();
    let mut interrupted = Vec::new();
    for item in approved {
        if cancelled.load(Ordering::Relaxed) {
            break;
        }
        let _progress = progress.item(&item.path);
        match apply_item(
            root,
            &item,
            &options,
            &options_key,
            &settings,
            operation_id.as_deref(),
            cancelled,
        ) {
            Ok(result) => {
                for (key, bucket) in [
                    ("succeeded", &mut succeeded),
                    ("failed", &mut failed),
                    ("uncertain", &mut uncertain),
                    ("interrupted", &mut interrupted),
                ] {
                    bucket.extend(result[key].as_array().into_iter().flatten().cloned());
                }
            }
            Err(error) if error.code == "cancelled" => {
                interrupted.push(json!({"path":item.path,"code":"cancelled","phase":"preparing"}));
                break;
            }
            Err(error) => failed.push(failure(&item.path, error)),
        }
    }
    Ok(json!({
        "operation_id":operation_id,
        "succeeded":succeeded,
        "failed":failed,
        "uncertain":uncertain,
        "interrupted":interrupted,
        "cancelled":cancelled.load(Ordering::Relaxed)
    }))
}

fn prepare(
    root: &Path,
    path: &Path,
    options: &Options,
    options_key: &str,
    settings: &Value,
) -> Result<(PreviewItem, Work)> {
    let path = files::normalized(path)?;
    files::ensure_no_pending_move(root, &path)?;
    let _guard = files::read_guard(&path)?;
    let source_version = files::preview_version(&path)?;
    let audio = if matches!(
        options.operation,
        Operation::CoverExport | Operation::CoverResize
    ) {
        files::read(&path)?
    } else {
        files::read_summary(&path)?
    };
    let mut item = PreviewItem {
        path: audio.path.clone(),
        source_version,
        options_key: options_key.to_owned(),
        sidecar: None,
        sidecar_version: None,
        outputs: Vec::new(),
        details: Value::Null,
    };
    let work = match options.operation {
        Operation::LyricsTransform => {
            let original = embedded_lyrics(&audio)?;
            let mut next = original.to_owned();
            for operation in &options.operations {
                for text in &mut next {
                    *text = lyrics::transform(text, operation, &Value::Null)?;
                }
            }
            if next.iter().all(|line| line.trim().is_empty()) {
                return Err(Error::new(
                    "empty_lyrics",
                    "清理后歌词为空，已跳过。若需删除请明确清除歌词字段",
                ));
            }
            item.details = json!({
                "original_length":original.iter().map(String::len).sum::<usize>(),
                "new_length":next.iter().map(String::len).sum::<usize>(),
                "changed":original != next,"deletes":false,
                "lyrics_preview":next[0].chars().take(240).collect::<String>()
            });
            Work::Lyrics(next)
        }
        Operation::LyricsImport => {
            let source = matching_lrc(&path, options.folder(&path)?)?;
            let _guard = files::read_guard(&source)?;
            let source_version = files::preview_version(&source)?;
            let decoded = lyrics::import(&source, options.encoding.as_deref())?;
            let text = decoded.text;
            if text.trim().is_empty() {
                return Err(Error::new(
                    "empty_lyrics",
                    "配套歌词为空，已跳过并保留原有歌词",
                ));
            }
            ensure_fresh(&source, &source_version)?;
            item.sidecar = Some(files::display(&source));
            item.sidecar_version = Some(source_version);
            item.details = json!({"encoding":decoded.encoding,"confidence":decoded.confidence,"requires_confirmation":decoded.requires_confirmation,"candidates":decoded.candidates,"suspicious_lines":decoded.suspicious_lines,"warnings":decoded.warnings,"deletes":false,"original_length":audio.tags.get("LYRICS").map(|v|v.iter().map(String::len).sum::<usize>()).unwrap_or(0),"new_length":text.len(),"lyrics_preview":text.chars().take(240).collect::<String>()});
            Work::Lyrics(vec![text])
        }
        Operation::LyricsExport => {
            let text = embedded_lyrics(&audio)?.join("\n");
            let encoding = options
                .encoding
                .as_deref()
                .unwrap_or_else(|| settings["lyrics_encoding"].as_str().unwrap_or("utf-8"));
            item.details = json!({"encoding":encoding});
            let destination = output_path(&path, options.folder(&path)?, "", "lrc")?;
            Work::Export(vec![Output {
                field: "LYRICS",
                path: destination,
                data: lyrics::encode_for_export(&text, encoding)?,
            }])
        }
        Operation::CoverExport => {
            let selected = selected_pictures(&audio, options.picture_index)?;
            let mut files = Vec::with_capacity(selected.len());
            for (index, picture) in selected {
                let extension = crate::exports::image_extension(&picture.data)?;
                let suffix = if audio.pictures.len() == 1 {
                    String::new()
                } else {
                    format!(".cover{}", index + 1)
                };
                files.push(Output {
                    field: "COVER",
                    path: output_path(&path, options.folder(&path)?, &suffix, extension)?,
                    data: picture.data.clone(),
                });
            }
            Work::Export(files)
        }
        Operation::CoverResize => {
            let selected = selected_pictures(&audio, options.picture_index)?;
            let mut replacements = Vec::with_capacity(selected.len());
            let mut details = Vec::new();
            let max_dimension = options
                .max_dimension
                .unwrap_or(16384)
                .min(settings["cover_max_dimension"].as_u64().unwrap_or(1600) as u32);
            let format = options
                .format
                .as_deref()
                .filter(|v| *v != "auto")
                .or_else(|| settings["cover_write_format"].as_str())
                .unwrap_or("auto");
            let quality = options
                .quality
                .unwrap_or_else(|| settings["cover_write_quality"].as_u64().unwrap_or(90) as u8);
            let max_bytes = [
                options.max_bytes.unwrap_or(0),
                settings["max_cover_bytes"].as_u64().unwrap_or(0) as usize,
            ]
            .into_iter()
            .filter(|n| *n > 0)
            .min()
            .unwrap_or(0);
            for (index, picture) in selected {
                let resized =
                    covers::resize_with_limit(picture, max_dimension, format, quality, max_bytes)?;
                details.push(covers::details(&resized, index)?);
                replacements.push((index, resized));
            }
            item.details = json!({"changed_pictures":replacements.len(),"pictures":details,"max_dimension":max_dimension,"format":format,"quality":quality,"max_bytes":max_bytes});
            let mut pictures = audio.pictures;
            for (index, replacement) in replacements {
                pictures[index] = replacement;
            }
            Work::Pictures(pictures)
        }
    };
    if let Work::Export(outputs) = &work {
        for output in outputs {
            files::ensure_no_pending_move(root, &output.path)?;
            ensure_available(&output.path)?;
            item.outputs.push(files::display(&output.path));
        }
    }
    ensure_fresh(&path, &item.source_version)?;
    Ok((item, work))
}

fn apply_item(
    root: &Path,
    approved: &PreviewItem,
    options: &Options,
    options_key: &str,
    settings: &Value,
    operation_id: Option<&str>,
    cancelled: &AtomicBool,
) -> Result<Value> {
    let path = Path::new(&approved.path);
    ensure_fresh(path, &approved.source_version)?;
    if let (Some(sidecar), Some(version)) = (&approved.sidecar, &approved.sidecar_version) {
        ensure_fresh(Path::new(sidecar), version)?;
    }
    let (fresh, work) = prepare(root, path, options, options_key, settings)?;
    if fresh.details["requires_confirmation"] == true {
        return Err(Error::new(
            "encoding",
            "自动检测结果不确定，请指定编码后重新预览和导入",
        ));
    }
    if fresh != *approved {
        return Err(Error::new("stale_preview", "预览内容已变化，请重新预览"));
    }
    if cancelled.load(Ordering::Relaxed) {
        return Err(Error::new("cancelled", "任务已取消"));
    }
    let mut save = files::SaveOptions {
        paths: vec![fresh.path.clone()],
        updates: BTreeMap::new(),
        pictures: None,
        intent: crate::files::SaveIntent {
            prepared: true,
            ..Default::default()
        },
        clear: false,
        id3v2_version: None,
        keep_modified_time: None,
    };
    match work {
        Work::Export(outputs) => return Ok(export_outputs(root, &fresh.path, outputs, cancelled)),
        Work::Lyrics(values) => {
            let values: Vec<_> = values
                .into_iter()
                .filter(|value| !value.is_empty())
                .collect();
            save.updates.insert(
                "LYRICS".into(),
                Some(values).filter(|values| !values.is_empty()),
            );
        }
        Work::Pictures(pictures) => save.pictures = Some(pictures),
    }
    files::save_with_field_policy_in_versioned_operation(
        root,
        save,
        cancelled,
        &[],
        false,
        Some(&[]),
        operation_id.expect("tag operations have an operation ID"),
        &fresh.source_version,
    )
}

fn matching_lrc(audio: &Path, folder: &Path) -> Result<PathBuf> {
    let expected = audio
        .file_stem()
        .ok_or_else(|| Error::new("lyrics", "无法获取音频文件名"))?;
    let expected = store::normalized_key(Path::new(expected));
    let mut matches = Vec::new();
    for entry in fs::read_dir(folder)? {
        let path = entry?.path();
        if path
            .extension()
            .and_then(|value| value.to_str())
            .is_some_and(|extension| extension.eq_ignore_ascii_case("lrc"))
            && path
                .file_stem()
                .is_some_and(|stem| store::normalized_key(Path::new(stem)) == expected)
            && path.is_file()
        {
            matches.push(path);
        }
    }
    match matches.as_slice() {
        [] => Err(Error::new("lyrics_not_found", "没有找到同名 LRC 文件")),
        [path] => files::normalized(path),
        _ => Err(Error::new(
            "ambiguous_lyrics",
            "找到多份同名 LRC 文件，请核对后重试",
        )),
    }
}

fn embedded_lyrics(audio: &AudioFile) -> Result<&[String]> {
    audio
        .tags
        .get("LYRICS")
        .filter(|values| values.iter().any(|text| !text.trim().is_empty()))
        .map(Vec::as_slice)
        .ok_or_else(|| Error::new("lyrics_not_found", "音频没有内嵌歌词"))
}

fn selected_pictures(audio: &AudioFile, index: Option<usize>) -> Result<Vec<(usize, &Picture)>> {
    let selected: Vec<_> = audio
        .pictures
        .iter()
        .enumerate()
        .filter(|(position, _)| index.is_none_or(|index| *position == index))
        .collect();
    if selected.is_empty() {
        return Err(Error::new("cover_not_found", "音频没有指定的封面"));
    }
    Ok(selected)
}

fn output_path(audio: &Path, directory: &Path, suffix: &str, extension: &str) -> Result<PathBuf> {
    let mut name = audio
        .file_stem()
        .ok_or_else(|| Error::new("path", "无法获取音频文件名"))?
        .to_os_string();
    name.push(suffix);
    name.push(".");
    name.push(extension);
    Ok(directory.join(name))
}

fn ensure_fresh(path: &Path, expected: &str) -> Result<()> {
    if files::preview_version(path).as_deref().ok() != Some(expected) {
        return Err(Error::new(
            "stale_preview",
            format!("文件已变化，请重新预览：{}", files::display(path)),
        ));
    }
    Ok(())
}

fn ensure_available(path: &Path) -> Result<()> {
    match fs::symlink_metadata(path) {
        Ok(_) => Err(Error::new(
            "destination_exists",
            format!("输出文件已存在：{}", files::display(path)),
        )),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.into()),
    }
}

fn export_outputs(root: &Path, path: &str, outputs: Vec<Output>, cancelled: &AtomicBool) -> Value {
    let mut exports = Vec::with_capacity(outputs.len());
    let mut committed = 0;
    let mut failures = 0;
    for output in outputs {
        let destination = files::display(&output.path);
        if cancelled.load(Ordering::Relaxed) {
            exports.push(json!({"field":output.field,"path":destination,"status":"cancelled"}));
            continue;
        }
        match publish(root, &output, cancelled) {
            Ok(()) => {
                committed += 1;
                exports.push(json!({"field":output.field,"path":destination,"status":"written"}));
            }
            Err(error) if error.code == "cancelled" => {
                exports.push(json!({"field":output.field,"path":destination,"status":"cancelled"}));
            }
            Err(error) => {
                failures += 1;
                exports.push(json!({"field":output.field,"path":destination,"status":"failed","code":error.code,"message":error.message}));
            }
        }
    }
    if committed == 0 {
        if failures == 0 {
            return json!({"interrupted":[{"path":path,"code":"cancelled","phase":"export","exports":exports}]});
        }
        return json!({"failed":[{"path":path,"code":"media_export","message":"没有输出文件保存成功","exports":exports}]});
    }
    json!({"succeeded":[{"path":path,"warnings":[],"tag_saved":false,"partial":committed != exports.len(),"exports":exports}]})
}

fn publish(root: &Path, output: &Output, cancelled: &AtomicBool) -> Result<()> {
    crate::exports::publish(
        root,
        &output.path,
        &output.data,
        output.field == "COVER",
        false,
        Some(cancelled),
    )
}

fn failure(path: &str, error: Error) -> Value {
    json!({"path":path,"code":error.code,"message":error.message})
}
