//! Sidecar outputs are never audio replacements. Check both the requested
//! format and an existing target, then publish a complete sibling in one step.
use crate::{
    error::{Error, Result},
    files, lyrics, store,
};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap},
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

pub(crate) fn image_extension(bytes: &[u8]) -> Result<&'static str> {
    use image::ImageFormat::*;
    match image::guess_format(bytes) {
        Ok(Jpeg) => Ok("jpg"),
        Ok(Png) => Ok("png"),
        Ok(WebP) => Ok("webp"),
        Ok(Bmp) => Ok("bmp"),
        Ok(Gif) => Ok("gif"),
        _ => Err(Error::new("picture", "无法识别封面实际格式")),
    }
}
fn check_type(path: &Path, bytes: &[u8], cover: bool) -> Result<()> {
    #[cfg(windows)]
    if path.components().any(|part| matches!(part, std::path::Component::Normal(word)
        if word.to_string_lossy().contains(':') || files::reserved_filename(&word.to_string_lossy()))) {
        return Err(Error::new("argument", "输出路径不能指向设备或备用数据流"));
    }
    let ext = path
        .extension()
        .and_then(|v| v.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if cover {
        let actual = image_extension(bytes)?;
        if ext != actual && !(actual == "jpg" && ext == "jpeg") {
            return Err(Error::new(
                "argument",
                format!("封面内容与文件扩展名不符，请使用 .{actual}"),
            ));
        }
    } else if !matches!(ext.as_str(), "lrc" | "txt") {
        return Err(Error::new("argument", "歌词只能导出到 .lrc 或 .txt 文件"));
    }
    Ok(())
}
pub(crate) type OutputVersions = BTreeMap<String, String>;

pub(crate) fn output_version(path: &Path) -> Result<String> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() && !meta.permissions().readonly() => {
            files::preview_version(path)
        }
        Ok(_) => Ok("protected".to_owned()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok("absent".to_owned()),
        Err(e) => Err(e.into()),
    }
}

pub(crate) fn publish(
    root: &Path,
    path: &Path,
    data: &[u8],
    cover: bool,
    overwrite: bool,
    cancelled: Option<&AtomicBool>,
) -> Result<()> {
    publish_checked(root, path, data, cover, overwrite, cancelled, None)
}

pub(crate) fn publish_checked(
    root: &Path,
    path: &Path,
    data: &[u8],
    cover: bool,
    overwrite: bool,
    cancelled: Option<&AtomicBool>,
    expected: Option<&str>,
) -> Result<()> {
    check_type(path, data, cover)?;
    files::ensure_no_pending_move(root, path)?;
    let previous = match fs::symlink_metadata(path) {
        Ok(meta) => {
            if !overwrite {
                return Err(Error::new(
                    "destination_exists",
                    format!("输出文件已存在：{}", files::display(path)),
                ));
            }
            if !meta.is_file() || meta.permissions().readonly() {
                return Err(Error::new("readonly", "不能覆盖只读文件、目录或链接"));
            }
            let guard = files::read_guard(path)?;
            let version = files::preview_version(path)?;
            if meta.len() > 0 {
                let mut prefix = [0_u8; 64];
                let n = (&guard).read(&mut prefix)?;
                if cover {
                    check_type(path, &prefix[..n], true)?;
                    crate::covers::import(path)?;
                } else {
                    let raw = &prefix[..n];
                    // Decode the entire existing file. A long text prefix is not
                    // proof that overwriting arbitrary binary data is safe.
                    if !lyrics::import(path, None).is_ok_and(|old| {
                        !old.text
                            .chars()
                            .any(|ch| ch.is_control() && !matches!(ch, '\t' | '\r' | '\n'))
                    }) || [
                        b"RIFF".as_slice(),
                        b"fLaC",
                        b"OggS",
                        b"ID3",
                        b"MAC ",
                        b"tBaK",
                    ]
                    .iter()
                    .any(|s| raw.starts_with(s))
                        || image::guess_format(raw).is_ok()
                    {
                        return Err(Error::new("argument", "目标文件不是歌词文本，已保留原件"));
                    }
                    if data.is_empty() {
                        return Err(Error::new("argument", "不能用空歌词覆盖已有文件"));
                    }
                }
            }
            Some((guard, version))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.into()),
    };
    if let Some(version) = expected
        && previous
            .as_ref()
            .map_or("absent", |(_, current)| current.as_str())
            != version
    {
        return Err(Error::new(
            "stale_preview",
            "旁挂文件在确认后发生变化，原件已保留",
        ));
    }
    let temp = files::sibling_temp(path);
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    if previous.is_some() {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut f = options.open(&temp)?;
    let staging = files::Temporary(temp);
    f.write_all(data)?;
    #[cfg(target_os = "linux")]
    if let Some((guard, _)) = &previous {
        files::linux_attributes::transfer(guard, &f)?;
        f.set_permissions(guard.metadata()?.permissions())?;
        if files::stream_hashes(&staging.0)? != files::stream_hashes(path)? {
            return Err(Error::new("xattr", "未能完整保留文件的扩展属性"));
        }
    }
    f.sync_all()?;
    drop(f);
    if cancelled.is_some_and(|v| v.load(Ordering::Relaxed)) {
        return Err(Error::new("cancelled", "任务已取消"));
    }
    if let Some((guard, version)) = previous {
        if files::preview_version(path)? != version {
            return Err(Error::new("file_changed", "目标文件已经改变，请重新确认"));
        }
        drop(guard);
        files::replace(&staging.0, path)
    } else {
        files::move_without_replace(&staging.0, path)
    }
}

#[derive(serde::Deserialize)]
pub(crate) struct Retry {
    pub path: String,
    pub source_version: String,
    pub automatic_path: Option<String>,
    pub online_exports: Option<Vec<crate::online_application::OnlineExport>>,
}
impl Retry {
    pub(crate) fn apply(self, root: &Path, cancelled: &AtomicBool) -> Result<Value> {
        if self.source_version.is_empty()
            || !matches!(
                (&self.automatic_path, &self.online_exports),
                (Some(_), None) | (None, Some(_))
            )
            || self.online_exports.as_ref().is_some_and(Vec::is_empty)
        {
            return Err(Error::new(
                "argument",
                "重试仅接受原回执中的失败输出和文件版本",
            ));
        }
        let path = self.path;
        let resume = files::Resume {
            source_version: Some(self.source_version),
            automatic_path: self.automatic_path,
            ..Default::default()
        };
        let options = files::SaveOptions {
            paths: vec![path.clone()],
            updates: Default::default(),
            pictures: None,
            clear: false,
            id3v2_version: None,
            keep_modified_time: None,
            intent: files::SaveIntent {
                resume: [(path, resume)].into(),
                mp3_layers: Some(music_tag_taglib::LayerPolicy::Primary),
                ..Default::default()
            },
        };
        files::save_with_field_policy(
            root,
            options,
            cancelled,
            &[],
            false,
            self.online_exports.as_deref(),
        )
    }
}
pub(crate) fn retry(root: &Path, args: &Value, cancelled: &AtomicBool) -> Result<Value> {
    let items: Vec<Retry> = serde_json::from_value(args["items"].clone())?;
    if items.is_empty() {
        return Err(Error::new("argument", "未指定要重试的输出"));
    }
    let mut result =
        json!({"succeeded":[],"failed":[],"uncertain":[],"interrupted":[],"skipped":[]});
    let mut paths = std::collections::HashSet::new();
    for item in &items {
        if !paths.insert(store::path_key(&item.path)) {
            return Err(Error::new("duplicate", "不能重复提交同一文件"));
        }
    }
    for item in items {
        if cancelled.load(Ordering::Relaxed) {
            break;
        }
        let path = item.path.clone();
        match item.apply(root, cancelled) {
            Ok(mut row) => {
                for key in ["succeeded", "failed", "uncertain", "interrupted", "skipped"] {
                    if let Some(list) = row[key].as_array_mut() {
                        result[key].as_array_mut().unwrap().append(list)
                    }
                }
            }
            Err(error) => result["failed"]
                .as_array_mut()
                .unwrap()
                .push(json!({"path":path,"code":error.code,"message":error.message})),
        }
    }
    result["cancelled"] = json!(cancelled.load(Ordering::Relaxed));
    Ok(result)
}

pub(crate) struct Output {
    pub source: String,
    pub path: PathBuf,
    field: &'static str,
    overwrite: bool,
    pub automatic: bool,
}

// Resolve derived outputs before acquiring directory reservations. A fresh
// computation is used when writing, even after an interactive preview.
pub(crate) fn targets(root: &Path, command: &str, args: &Value) -> Result<Vec<Output>> {
    if !matches!(
        command,
        "tags_apply" | "save" | "save_preview" | "batch_apply" | "retry_exports"
    ) {
        return Ok(vec![]);
    }
    let settings = crate::settings::read(root)?;
    let policy = if command == "batch_apply" {
        Some(crate::online_application::request_options(root, args)?)
    } else {
        None
    };
    let mut origins = HashMap::<String, String>::new();
    let mut outputs = Vec::new();
    for key in ["paths", "items", "matches"] {
        for item in args[key].as_array().into_iter().flatten() {
            let Some(raw) = item.as_str().or_else(|| item["path"].as_str()) else {
                continue;
            };
            let Ok(path) = files::normalized(Path::new(raw)) else {
                continue;
            };
            let mut add = |out: PathBuf, field, overwrite, automatic| -> Result<()> {
                let dir = out
                    .parent()
                    .ok_or_else(|| Error::new("argument", "输出目录无效"))?;
                // A missing output directory may be reached by more than one
                // relative path or through an alias of an existing parent.
                let mut resolved = PathBuf::new();
                for component in std::path::absolute(dir)?.components() {
                    use std::path::Component;
                    match component {
                        Component::CurDir => continue,
                        Component::ParentDir => {
                            resolved.pop();
                        }
                        _ => {
                            resolved.push(component.as_os_str());
                            if let Ok(canonical) = fs::canonicalize(&resolved) {
                                resolved = canonical;
                            }
                        }
                    }
                }
                resolved.push(out.file_name().unwrap_or_default());
                let id = store::normalized_key(&path);
                if let Some(other) = origins.insert(store::normalized_key(&resolved), id.clone())
                    && other != id
                {
                    return Err(Error::new(
                        "duplicate_output",
                        format!(
                            "多个输入使用同一输出，未写入：{}（{}、{}）",
                            files::display(&out),
                            other,
                            raw
                        ),
                    ));
                }
                outputs.push(Output {
                    source: raw.to_string(),
                    path: out,
                    field,
                    overwrite,
                    automatic,
                });
                Ok(())
            };
            let resume = &args["resume"][raw];
            let row = if item["retry"].is_object() {
                &item["retry"]
            } else if item.is_object() {
                item
            } else {
                args
            };
            let completed = |k: &str, f: &str| {
                resume[k]
                    .as_array()
                    .is_some_and(|v| v.iter().any(|s| s == f))
            };
            let auto_retry = row["automatic_path"]
                .as_str()
                .or_else(|| resume["automatic_path"].as_str());
            let skip_lyrics = args["protect_instrumental"] == true
                && files::read_summary(&path).is_ok_and(|audio| files::instrumental(&path, &audio));
            let automatic = !skip_lyrics
                && settings["save_sidecar_lyrics"] == true
                && !row["online_exports"].is_array()
                && (command != "batch_apply" || auto_retry.is_some());
            let has_lyrics = !completed("fields", "LYRICS")
                && row["updates"].as_object().is_some_and(|v| {
                    v.iter().any(|(k, v)| {
                        k.eq_ignore_ascii_case("LYRICS")
                            && v.as_array().is_some_and(|a| {
                                a.iter()
                                    .any(|s| s.as_str().is_some_and(|s| !s.trim().is_empty()))
                            })
                    })
                });
            if automatic && row["clear"] != true && (has_lyrics || auto_retry.is_some()) {
                let Ok(audio) = files::read_summary(&path) else {
                    continue;
                };
                let mut tags = audio.tags;
                let mut updates = std::collections::BTreeMap::new();
                if let Some(changes) = row["updates"].as_object() {
                    for (k, v) in changes {
                        let k = k.to_uppercase();
                        if completed("fields", &k)
                            || (args["fill_empty_fields"].as_array().is_some_and(|fields| {
                                fields
                                    .iter()
                                    .any(|x| x.as_str().is_some_and(|x| x.eq_ignore_ascii_case(&k)))
                            }) && tags
                                .get(&k)
                                .is_some_and(|a| a.iter().any(|v| !v.trim().is_empty())))
                        {
                            continue;
                        }
                        updates.insert(k, serde_json::from_value(v.clone())?);
                    }
                }
                files::normalize_numeric_tags(&audio.format, &mut updates, &mut Vec::new())?;
                let changed = updates
                    .get("LYRICS")
                    .is_some_and(|v| v.as_ref() != tags.get("LYRICS"));
                let secondary = audio.format.eq_ignore_ascii_case("mp3")
                    && audio
                        .tag_formats
                        .iter()
                        .any(|v| matches!(v.as_str(), "APEv2" | "ID3v1"))
                    && args.get("mp3_layers").unwrap_or(&settings["mp3_layers"]) != "primary";
                if (updates.contains_key("LYRICS") && (changed || secondary))
                    || auto_retry.is_some()
                {
                    for (k, v) in updates {
                        if let Some(a) = v {
                            tags.insert(k, a);
                        } else {
                            tags.remove(&k);
                        }
                    }
                    let target = lyrics::sidecar_path(&path, &tags, &settings)?;
                    if auto_retry.is_some_and(|v| files::display(&target) != v) {
                        return Err(Error::new("stale_preview", "重试目标已改变，请重新预览"));
                    }
                    add(target, "LYRICS", false, true)?;
                }
            }
            if let Some(rows) = row["online_exports"].as_array() {
                for row in rows {
                    let field = if row["field"] == "COVER" {
                        "COVER"
                    } else {
                        "LYRICS"
                    };
                    if completed("exports", field) || (field == "LYRICS" && skip_lyrics) {
                        continue;
                    }
                    let ext = if field == "COVER" {
                        let picture: music_tag_taglib::Picture =
                            serde_json::from_value(row["picture"].clone())?;
                        image_extension(&picture.data)?
                    } else {
                        "lrc"
                    };
                    add(
                        path.with_extension(ext),
                        field,
                        row["overwrite"] == true,
                        false,
                    )?;
                }
            } else if let Some(policy) = &policy {
                for field in ["COVER", "LYRICS"] {
                    if let Some(mode) = policy
                        .field_options
                        .get(field)
                        .filter(|v| v.write_mode.file() && v.enabled)
                    {
                        // The returned cover format may not be known until download.
                        // Reserve the entire stem in the source directory.
                        add(
                            path.with_extension(if field == "COVER" { "jpg" } else { "lrc" }),
                            field,
                            mode.overwrite,
                            false,
                        )?;
                    }
                }
            }
        }
    }
    Ok(outputs)
}
pub(crate) fn capabilities(format: &str) -> Value {
    let name = format.to_ascii_uppercase();
    let mp4 = matches!(name.as_str(), "MP4" | "M4A");
    let ape = matches!(
        name.as_str(),
        "APE" | "MPC" | "WV" | "WAVPACK" | "MUSEPACK" | "TAK"
    );
    json!({"multi_value_fields":["ARTIST","ALBUMARTIST","GENRE","COMPOSER","LYRICIST"],
        "numeric_pairs":if mp4{vec!["TRACKNUMBER","DISCNUMBER"]}else{vec![]},
        "picture_metadata":!mp4,"picture_types":if ape{"one_front_one_back"}else if mp4{"untyped"}else{"typed"},
        "legacy_layers":if name=="MP3"{vec!["ID3v1","APEv2"]}else if name=="TAK"{vec!["ID3v1"]}else{vec![]},
        "verify_after_write":true})
}
pub(crate) fn preview(
    root: &Path,
    args: &Value,
    options: &files::SaveOptions,
    cancelled: &AtomicBool,
) -> Result<Value> {
    use sha2::{Digest, Sha256};
    let settings = crate::settings::read(root)?;
    let outputs = targets(root, "save_preview", args)?;
    let mut items = vec![];
    for raw in &options.paths {
        if cancelled.load(Ordering::Relaxed) {
            break;
        }
        let row = (|| -> Result<Value> {
            let path = Path::new(raw);
            let version = files::preview_version(path)?;
            let audio = files::read_summary(path)?;
            let mut changes = options.updates.clone();
            if let Some(done) = options.intent.resume.get(raw) {
                changes.retain(|k, _| !done.fields.contains(k));
            }
            for key in args["fill_empty_fields"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
            {
                let key = key.to_uppercase();
                if audio
                    .tags
                    .get(&key)
                    .is_some_and(|values| values.iter().any(|v| !v.trim().is_empty()))
                {
                    changes.remove(&key);
                }
            }
            let mut warnings = Vec::new();
            if options.intent.protect_instrumental && files::instrumental(path, &audio) {
                changes.remove("LYRICS");
                warnings.push("已按本曲标题或文件名跳过伴奏歌词及其旁挂。".into());
            }
            files::normalize_numeric_tags(&audio.format, &mut changes, &mut warnings)?;
            let capabilities = capabilities(&audio.format);
            if options.pictures.is_some() && capabilities["picture_metadata"] == false {
                warnings.push("MP4/M4A 仅保存图片内容，无法保留封面类型和描述。".into());
            }
            if options.pictures.is_some() && capabilities["picture_types"] == "one_front_one_back" {
                warnings.push("APEv2 仅支持一张正面和一张背面封面。".into());
            }
            let layers = args.get("mp3_layers").unwrap_or(&settings["mp3_layers"]);
            let mut layer_conflicts = Vec::new();
            if audio.format.eq_ignore_ascii_case("mp3")
                && audio
                    .tag_formats
                    .iter()
                    .any(|v| matches!(v.as_str(), "APEv2" | "ID3v1"))
            {
                let detailed = files::read(path)?;
                for family in ["APEv2", "ID3v1"] {
                    if let Some(values) = detailed.tag_layers.get(family) {
                        for (key, prior) in values {
                            if !options.clear
                                && changes
                                    .get(key)
                                    .is_none_or(|value| value.as_ref() == Some(prior))
                            {
                                continue;
                            }
                            layer_conflicts.push(json!({"family": family, "field": key, "before": prior,
                                "action": if options.clear || layers == "remove_legacy" {"remove_layer"}
                                    else if layers == "primary" {"keep"} else if family == "ID3v1" {"sync_if_representable"}
                                    else {"sync"}}));
                        }
                    }
                }
                warnings.push(
                    if options.clear || layers == "remove_legacy" {
                        "本次将移除 ID3v1 和 APEv2 旧层。"
                    } else if layers == "primary" {
                        "仅编辑 ID3v2，APEv2 和 ID3v1 中可能保留不同的值。"
                    } else {
                        "仅同步旧标签中已有的所选字段。ID3v1 无法表达的值保留原文。"
                    }
                    .into(),
                );
            }
            let mut exports = Vec::new();
            for out in outputs.iter().filter(|o| &o.source == raw) {
                let meta = match fs::symlink_metadata(&out.path) {
                    Ok(m) => Some(m),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                    Err(e) => return Err(e.into()),
                };
                let exists = meta.is_some();
                let blocked = meta
                    .is_some_and(|m| !m.is_file() || (out.overwrite && m.permissions().readonly()));
                let action = if !exists {
                    "create"
                } else if blocked {
                    "conflict"
                } else if out.overwrite {
                    "overwrite"
                } else if out.automatic {
                    "conflict"
                } else {
                    "skip"
                };
                let fingerprint = if action == "overwrite" {
                    Some(files::preview_version(&out.path)?)
                } else {
                    None
                };
                exports.push(json!({"field":out.field,"path":files::display(&out.path),"automatic":out.automatic,"exists":exists,"action":action,"output_version":fingerprint}));
            }
            if files::preview_version(path)? != version {
                return Err(Error::new("stale_preview", "预览时文件已改变"));
            }
            Ok(
                json!({"path":raw,"source_version":version,"format":audio.format,"tag_formats":audio.tag_formats,"layer_conflicts":layer_conflicts,"capabilities":capabilities,"updates":changes,"clear":options.clear,"warnings":warnings,"exports":exports}),
            )
        })();
        items.push(row.unwrap_or_else(|err| json!({"path":raw,"code":err.code,"error":err.message,"warnings":[],"exports":[]})));
    }
    // Hash the displayed plan together with the submitted values and effective
    // write preferences. Do not serialize a second full artwork buffer.
    let mut hash = Sha256::new();
    serde_json::to_writer(&mut hash, &items)?;
    for (field, value) in args.as_object().into_iter().flatten() {
        if !matches!(
            field.as_str(),
            "preview_id" | "source_versions" | "edit_revisions" | "draft" | "selected"
        ) {
            serde_json::to_writer(&mut hash, &(field, value))?;
        }
    }
    for key in [
        "mp3_layers",
        "id3v2_version",
        "keep_modified_time",
        "backup_enabled",
        "history_limit",
        "cover_write_format",
        "cover_write_quality",
        "cover_max_dimension",
        "max_cover_bytes",
        "save_sidecar_lyrics",
        "lyrics_encoding",
        "lyrics_directory",
        "lyrics_filename_pattern",
        "artist_connector",
    ] {
        serde_json::to_writer(&mut hash, &settings[key])?;
    }
    let preview_id = format!("{:x}", hash.finalize());
    Ok(json!({"items":items,"preview_id":preview_id,"cancelled":cancelled.load(Ordering::Relaxed)}))
}
