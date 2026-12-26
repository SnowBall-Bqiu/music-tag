use crate::{
    error::{Error, Result},
    store, unique_id,
};
use music_tag_taglib::{AudioFile, Picture};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::UNIX_EPOCH,
};

mod batch_undo;
#[cfg(target_os = "linux")]
pub(crate) mod linux_attributes;
mod plan;
pub(crate) use batch_undo::{batch_targets, check_batch, undo_batch};
use plan::rename_moves;
pub(crate) use plan::{RenameItem, manual_rename_preview, mark_collisions, move_preview};
#[cfg(test)]
use store::batch_operations;
pub(crate) use store::begin_batch_operation;

pub const EXTENSIONS: &[&str] = &[
    "aac", "aiff", "aif", "aifc", "ape", "dff", "dsf", "flac", "mpc", "mp3", "mp4", "m4a", "ogg",
    "opus", "wav", "wma", "wv", "tta", "tak",
];
// Export and move operations share this list, so every cover format we publish
// remains associated with its audio after a rename or directory organization.
const COVER_EXPORT_FORMATS: &[(&str, &str)] = &[
    ("image/jpeg", "jpg"),
    ("image/png", "png"),
    ("image/gif", "gif"),
    ("image/webp", "webp"),
    ("image/bmp", "bmp"),
];

pub(crate) fn sidecar_extensions() -> impl Iterator<Item = &'static str> {
    ["lrc", "txt", "jpeg"]
        .into_iter()
        .chain(COVER_EXPORT_FORMATS.iter().map(|(_, extension)| *extension))
}

pub fn normalized(path: &Path) -> Result<PathBuf> {
    let canonical = fs::canonicalize(path)?;
    // The CLI, history and move ledgers all use UTF-8 paths. Lossy conversion
    // of an arbitrary Unix filename could identify a different track.
    #[cfg(unix)]
    if canonical.to_str().is_none() {
        return Err(Error::new("path", "文件路径包含无法表示为 UTF-8 的字符"));
    }
    Ok(canonical)
}
pub fn display(path: &Path) -> String {
    let text = path.to_string_lossy();
    if !cfg!(windows) {
        return text.into_owned();
    }
    if let Some(unc) = text.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{unc}")
    } else {
        text.strip_prefix(r"\\?\").unwrap_or(&text).to_owned()
    }
}
pub fn modified_stamp(meta: &fs::Metadata) -> i64 {
    meta.modified()
        .ok()
        .and_then(|v| v.duration_since(UNIX_EPOCH).ok())
        .map(|v| v.as_nanos().min(i64::MAX as u128) as i64)
        .unwrap_or(0)
}
fn same_file_state(path: &Path, meta: &fs::Metadata) -> Result<()> {
    let now = fs::metadata(path)?;
    let changed = now.len() != meta.len() || modified_stamp(&now) != modified_stamp(meta);
    #[cfg(unix)]
    let changed = {
        use std::os::unix::fs::MetadataExt;
        changed
            || (now.dev(), now.ino(), now.ctime(), now.ctime_nsec())
                != (meta.dev(), meta.ino(), meta.ctime(), meta.ctime_nsec())
    };
    if changed {
        return Err(Error::new(
            "file_changed",
            "文件已被其它程序修改，请重新读取后再操作",
        ));
    }
    Ok(())
}

pub fn replace(source: &Path, destination: &Path) -> Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn ReplaceFileW(
                replaced: *const u16,
                replacement: *const u16,
                backup: *const u16,
                flags: u32,
                exclude: *mut std::ffi::c_void,
                reserved: *mut std::ffi::c_void,
            ) -> i32;
        }
        if destination.exists() {
            let dest: Vec<u16> = destination
                .as_os_str()
                .encode_wide()
                .chain(Some(0))
                .collect();
            let src: Vec<u16> = source.as_os_str().encode_wide().chain(Some(0)).collect();
            // A failed ReplaceFile can already have moved the original. Always
            // supply a recovery name, including when user history is disabled.
            let recovery = sibling_temp(destination);
            let rollback: Vec<u16> = recovery.as_os_str().encode_wide().chain(Some(0)).collect();
            // ReplaceFile keeps the destination ACL and performs the same-volume replacement.
            if unsafe {
                ReplaceFileW(
                    dest.as_ptr(),
                    src.as_ptr(),
                    rollback.as_ptr(),
                    0,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                )
            } == 0
            {
                let error = std::io::Error::last_os_error();
                if recovery.exists() {
                    if !destination.exists() {
                        if let Err(rollback_error) = move_without_replace(&recovery, destination) {
                            return Err(Error::new(
                                "replace_partial",
                                format!(
                                    "替换未完成且无法自动还原：{error}；还原错误：{rollback_error}。原文件保留在 {}，请保留该文件并按实际位置重新导入。",
                                    display(&recovery)
                                ),
                            ));
                        }
                    } else {
                        return Err(Error::new(
                            "replace_partial",
                            format!(
                                "替换返回错误且原路径状态需确认：{error}。原文件保留在 {}，请保留该文件并重新读取 {} 后核对。",
                                display(&recovery),
                                display(destination)
                            ),
                        ));
                    }
                } else if !destination.exists() {
                    return Err(Error::new(
                        "replace_partial",
                        format!(
                            "替换返回错误且原路径已不可用：{error}。请保留程序 backups 目录并按实际位置重新导入 {}。",
                            display(destination)
                        ),
                    ));
                }
                return Err(error.into());
            }
            if let Err(error) = fs::remove_file(&recovery) {
                tracing::warn!(path = %recovery.display(), "替换成功，临时恢复副本清理失败: {error}");
            }
            return Ok(());
        }
        move_without_replace(source, destination)
    }
    #[cfg(not(windows))]
    {
        fs::rename(source, destination)?;
        Ok(())
    }
}

pub struct Temporary(pub PathBuf);
impl Temporary {
    fn copy(source: &Path, target: PathBuf) -> Result<Self> {
        // Never arm cleanup for an existing name when exclusive creation fails.
        copy_without_replace(source, &target)?;
        let temp = Self(target);
        #[cfg(unix)]
        fs::set_permissions(&temp.0, fs::metadata(source)?.permissions())?;
        Ok(temp)
    }

    fn retain(mut self) {
        self.0 = PathBuf::new();
    }
}
impl Drop for Temporary {
    fn drop(&mut self) {
        if !self.0.as_os_str().is_empty() {
            let _ = fs::remove_file(&self.0);
        }
    }
}
pub fn sibling_temp(path: &Path) -> PathBuf {
    let ext = path.extension().unwrap_or_default().to_string_lossy();
    // A valid Linux filename can already use every available byte. TagLib
    // needs the extension to select its backend, but not the original stem.
    #[cfg(unix)]
    let stem = "tmp";
    #[cfg(not(unix))]
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    path.with_file_name(format!(".{stem}.musictag-{}.{}", unique_id(), ext))
}

pub fn read(path: &Path) -> Result<AudioFile> {
    let path = normalized(path)?;
    let mut audio = music_tag_taglib::read(&path).map_err(|e| Error::new("taglib", e))?;
    audio.path = display(&path);
    for picture in &mut audio.pictures {
        if let Ok(mime) = crate::covers::actual_mime(&picture.data) {
            picture.mime_type = mime.into();
        }
    }
    Ok(audio)
}

fn summary_with_presence(path: &Path) -> Result<music_tag_taglib::AudioSummary> {
    let path = normalized(path)?;
    let mut summary = music_tag_taglib::read_summary(&path).map_err(|e| Error::new("taglib", e))?;
    summary.audio.path = display(&path);
    Ok(summary)
}

pub(crate) fn validate_mutable_audio(path: &Path) -> Result<()> {
    plan::validate_source(path, true)?;
    // Plan IDs detect stale data, but callers can also submit handcrafted JSON.
    // Validate the current audio container before any directory or shell change.
    read_summary(path)?;
    Ok(())
}

pub fn read_summary(path: &Path) -> Result<AudioFile> {
    Ok(summary_with_presence(path)?.audio)
}

// Keep another process from writing or renaming the source while its snapshot
// and recovery copy are being prepared. Release immediately before replacement.
pub(crate) fn read_guard(path: &Path) -> Result<fs::File> {
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(1); // FILE_SHARE_READ
    }
    options.open(path).map_err(|error| {
        Error::new(
            "file_busy",
            format!("文件无法锁定，可能正被其它程序使用：{error}"),
        )
    })
}

pub fn scan(paths: &[String], recursive: bool, cancelled: &AtomicBool) -> Result<Value> {
    scan_with_options(paths, recursive, false, cancelled)
}

pub fn scan_with_options(
    paths: &[String],
    recursive: bool,
    ignore_video: bool,
    cancelled: &AtomicBool,
) -> Result<Value> {
    let progress = crate::progress::Scope::new("scan", None);
    let mut pending: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
    let mut visited = HashSet::new();
    let mut files = Vec::new();
    let mut errors = Vec::new();
    let mut filtered_video = 0usize;
    while let Some(path) = pending.pop() {
        if cancelled.load(Ordering::Relaxed) {
            break;
        }
        let absolute = match normalized(&path) {
            Ok(v) => v,
            Err(e) => {
                errors.push(json!({"path":display(&path),"message":e.message}));
                continue;
            }
        };
        let key = store::normalized_key(&absolute);
        if !visited.insert(key) {
            continue;
        }
        if absolute.is_dir() {
            match fs::read_dir(&absolute) {
                Ok(entries) => {
                    for entry in entries {
                        match entry {
                            Ok(entry) => match entry.file_type() {
                                Ok(kind) if kind.is_file() || (kind.is_dir() && recursive) => {
                                    pending.push(entry.path())
                                }
                                Ok(_) => {}
                                Err(e) => errors.push(
                                    json!({"path":display(&entry.path()),"message":e.to_string()}),
                                ),
                            },
                            Err(e) => errors
                                .push(json!({"path":display(&absolute),"message":e.to_string()})),
                        }
                    }
                }
                Err(e) => errors.push(json!({"path":display(&absolute),"message":e.to_string()})),
            }
            continue;
        }
        let extension = absolute
            .extension()
            .and_then(|v| v.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        if !EXTENSIONS.contains(&extension.as_str()) {
            continue;
        }
        let _item = progress.item(display(&absolute));
        let snapshot = (|| -> Result<_> {
            let file = fs::File::open(&absolute)?;
            let metadata = file.metadata()?;
            let summary = summary_with_presence(&absolute)?;
            same_file_state(&absolute, &metadata)?;
            let revision = edit_revision(&file, &metadata)?;
            Ok((summary, metadata, revision))
        })();
        match snapshot {
            Ok((summary, metadata, revision)) => {
                if ignore_video && summary.is_video == Some(true) {
                    filtered_video += 1;
                    continue;
                }
                let audio = summary.audio;
                let modified_unix_seconds = metadata
                    .modified()
                    .ok()
                    .and_then(|modified| modified.duration_since(UNIX_EPOCH).ok())
                    .map(|duration| duration.as_secs());
                files.push(json!({"path":audio.path,"name":absolute.file_name().unwrap_or_default().to_string_lossy(),
                "format":audio.format,"duration_ms":audio.duration_ms,"bitrate":audio.bitrate,
                "sample_rate":audio.sample_rate,"channels":audio.channels,"bits_per_sample":audio.bits_per_sample,
                "file_size_bytes":metadata.len(),"edit_revision":revision,"modified_unix_seconds":modified_unix_seconds,
                "tags":audio.tags,"tag_formats":audio.tag_formats,"has_picture":summary.has_picture,
                "is_video":summary.is_video,"picture_count":null}));
            }
            Err(error) => errors.push(json!({"path":display(&absolute),"message":error.message})),
        }
    }
    files.sort_by(|a, b| a["path"].as_str().cmp(&b["path"].as_str()));
    Ok(
        json!({"files":files,"errors":errors,"filtered_video":filtered_video,"cancelled":cancelled.load(Ordering::Relaxed)}),
    )
}

#[derive(Clone, Deserialize)]
pub struct SaveOptions {
    #[serde(flatten)]
    pub intent: SaveIntent,
    pub paths: Vec<String>,
    #[serde(default)]
    pub updates: BTreeMap<String, Option<Vec<String>>>,
    pub pictures: Option<Vec<Picture>>,
    #[serde(default)]
    pub clear: bool,
    pub id3v2_version: Option<u32>,
    pub keep_modified_time: Option<bool>,
}

#[derive(Deserialize, Default, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PictureMode {
    Append,
    ReplaceFront,
    #[default]
    ReplaceAll,
}
#[derive(Default, Deserialize, Clone)]
#[serde(default)]
pub(crate) struct SaveIntent {
    pub picture_mode: PictureMode,
    pub mp3_layers: Option<music_tag_taglib::LayerPolicy>,
    #[serde(skip)]
    pub prepared: bool,
    #[serde(skip)]
    pub output_versions: crate::exports::OutputVersions,
    #[serde(skip)]
    pub automatic_targets: Option<std::collections::HashMap<String, PathBuf>>,
    pub source_versions: BTreeMap<String, String>,
    pub edit_revisions: BTreeMap<String, String>,
    pub resume: BTreeMap<String, Resume>,
    pub skip_hardlinks: bool,
    pub protect_instrumental: bool,
}

#[derive(Default, Deserialize, Clone)]
#[serde(default)]
pub(crate) struct Resume {
    pub fields: HashSet<String>,
    pub exports: HashSet<String>,
    pub source_version: Option<String>,
    pub automatic_path: Option<String>,
}
pub(crate) fn instrumental(path: &Path, audio: &AudioFile) -> bool {
    path.file_stem()
        .and_then(|s| s.to_str())
        .is_some_and(crate::online_application::is_instrumental)
        || audio.tags.get("TITLE").is_some_and(|v| {
            v.iter()
                .any(|t| crate::online_application::is_instrumental(t))
        })
}

fn front_index(audio: &AudioFile) -> Option<usize> {
    audio
        .pictures
        .iter()
        .position(|p| p.picture_type == 3)
        .or_else(|| {
            (!audio.pictures.is_empty()
                && matches!(audio.format.to_ascii_uppercase().as_str(), "MP4" | "M4A"))
            .then_some(0)
        })
}
pub(crate) fn picture_plan(
    paths: &[String],
    mode: PictureMode,
    cancelled: &AtomicBool,
) -> Result<Value> {
    let mut removed = 0;
    let mut versions = BTreeMap::new();
    for raw in paths {
        if cancelled.load(Ordering::Relaxed) {
            return Err(Error::new("cancelled", "任务已取消"));
        }
        let path = Path::new(raw);
        let version = preview_version(path)?;
        let audio = read(path)?;
        if preview_version(path)? != version {
            return Err(Error::new("stale_preview", "核对封面时文件发生变化"));
        }
        versions.insert(raw, version);
        removed += match mode {
            PictureMode::Append => 0,
            PictureMode::ReplaceFront => usize::from(front_index(&audio).is_some()),
            PictureMode::ReplaceAll => audio.pictures.len(),
        };
    }
    Ok(json!({"removed":removed,"versions":versions}))
}

pub fn save(root: &Path, options: SaveOptions, cancelled: &AtomicBool) -> Result<Value> {
    save_with_policy(root, options, cancelled, false)
}

/// Re-evaluate fill-only edits against the snapshot held by read_guard, rather
/// than the older snapshot used to obtain an online composition preview.
pub fn save_with_policy(
    root: &Path,
    options: SaveOptions,
    cancelled: &AtomicBool,
    fill_empty: bool,
) -> Result<Value> {
    let fields = if fill_empty {
        options.updates.keys().cloned().collect()
    } else {
        Vec::new()
    };
    save_with_field_policy(root, options, cancelled, &fields, fill_empty, None)
}

/// Final per-field fill check is performed against the locked, fresh file.
/// Some(exports), including an empty slice, makes explicit online destinations
/// authoritative over the legacy global automatic-sidecar preference.
pub fn save_with_field_policy(
    root: &Path,
    options: SaveOptions,
    cancelled: &AtomicBool,
    fill_empty_fields: &[String],
    fill_empty_cover: bool,
    online_exports: Option<&[crate::online_application::OnlineExport]>,
) -> Result<Value> {
    let operation_id = begin_batch_operation(root, "save")?;
    save_with_field_policy_in_operation(
        root,
        options,
        cancelled,
        fill_empty_fields,
        fill_empty_cover,
        online_exports,
        &operation_id,
    )
}

pub(crate) fn save_with_field_policy_in_operation(
    root: &Path,
    options: SaveOptions,
    cancelled: &AtomicBool,
    fill_empty_fields: &[String],
    fill_empty_cover: bool,
    online_exports: Option<&[crate::online_application::OnlineExport]>,
    operation_id: &str,
) -> Result<Value> {
    save_with_context(
        root,
        options,
        cancelled,
        SaveContext {
            fill_empty_fields,
            fill_empty_cover,
            online_exports,
            operation_id,
            expected_version: None,
        },
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn save_with_field_policy_in_versioned_operation(
    root: &Path,
    options: SaveOptions,
    cancelled: &AtomicBool,
    fill_empty_fields: &[String],
    fill_empty_cover: bool,
    online_exports: Option<&[crate::online_application::OnlineExport]>,
    operation_id: &str,
    expected_version: &str,
) -> Result<Value> {
    if options.paths.len() != 1 {
        return Err(Error::new("save", "指定预览版本时必须只包含一首歌曲"));
    }
    save_with_context(
        root,
        options,
        cancelled,
        SaveContext {
            fill_empty_fields,
            fill_empty_cover,
            online_exports,
            operation_id,
            expected_version: Some(expected_version),
        },
    )
}

struct SaveContext<'a> {
    fill_empty_fields: &'a [String],
    fill_empty_cover: bool,
    online_exports: Option<&'a [crate::online_application::OnlineExport]>,
    operation_id: &'a str,
    expected_version: Option<&'a str>,
}

fn save_with_context(
    root: &Path,
    options: SaveOptions,
    cancelled: &AtomicBool,
    context: SaveContext<'_>,
) -> Result<Value> {
    let SaveContext {
        fill_empty_fields,
        fill_empty_cover,
        online_exports,
        operation_id,
        expected_version,
    } = context;
    if (!fill_empty_fields.is_empty() || fill_empty_cover) && options.clear {
        return Err(Error::new("write_policy", "填空模式不能同时清空已有标签"));
    }
    if let Some(exports) = online_exports {
        if exports.len() > 2 {
            return Err(Error::new(
                "online_export",
                "每首歌曲最多导出一份歌词和封面",
            ));
        }
        let mut seen = HashSet::new();
        for export in exports {
            export.validate()?;
            if !seen.insert(&export.field) {
                return Err(Error::new("online_export", "同一字段不能重复导出"));
            }
        }
    }
    let progress = crate::progress::Scope::new("save", Some(options.paths.len()));
    let settings = crate::settings::read(root)?;
    let version = options
        .id3v2_version
        .unwrap_or(settings["id3v2_version"].as_u64().unwrap_or(3) as u32);
    let keep_time = options
        .keep_modified_time
        .unwrap_or(settings["keep_modified_time"].as_bool().unwrap_or(false));
    let layers = options
        .intent
        .mp3_layers
        .unwrap_or(serde_json::from_value(settings["mp3_layers"].clone())?);
    let backup_enabled = settings["backup_enabled"].as_bool().unwrap_or(true);
    let count = settings["history_limit"].as_u64().unwrap_or(20) as usize;
    let mut succeeded = Vec::new();
    let mut failed = Vec::new();
    let mut uncertain = Vec::new();
    let mut interrupted = Vec::new();
    let mut skipped = Vec::new();
    let mut seen = HashSet::new();
    for raw in &options.paths {
        if cancelled.load(Ordering::Relaxed) {
            break;
        }
        let _item = progress.item(raw);
        let path = Path::new(raw);
        let mut export_results = Vec::new();
        let resume = options.intent.resume.get(raw);
        let automatic_retry = resume.and_then(|r| r.automatic_path.as_deref());
        let new_pictures = options
            .pictures
            .as_ref()
            .filter(|_| !resume.is_some_and(|r| r.fields.contains("COVER")));
        let filtered;
        let online_exports = if let (Some(done), Some(rows)) = (resume, online_exports) {
            filtered = rows
                .iter()
                .filter(|e| !done.exports.contains(&e.field))
                .cloned()
                .collect::<Vec<_>>();
            Some(filtered.as_slice())
        } else {
            online_exports
        };
        let mut tag_saved = false;
        let mut history_pending = false;
        let mut duplicate = false;
        let outcome = (|| -> Result<Vec<String>> {
            let path = normalized(path)?;
            ensure_no_pending_move(root, &path)?;
            if !seen.insert(store::normalized_key(&path)) {
                duplicate = true;
                return Ok(Vec::new());
            }
            if options.updates.is_empty()
                && options.pictures.is_none()
                && !options.clear
                && online_exports.is_none_or(|exports| exports.is_empty())
                && automatic_retry.is_none()
                && layers != music_tag_taglib::LayerPolicy::RemoveLegacy
            {
                return Ok(Vec::new());
            }
            let guard = read_guard(&path)?;
            let meta = guard.metadata()?;
            if let Some(expected) = options.intent.edit_revisions.get(raw)
                && edit_revision(&guard, &meta)? != *expected
            {
                return Err(Error::new(
                    "file_changed",
                    "编辑期间文件已改变，保留草稿，请核对后重新读取",
                ));
            }
            if let Some(expected) = expected_version
                .or_else(|| options.intent.source_versions.get(raw).map(String::as_str))
                && version_for_file(&guard, &meta)? != expected
            {
                return Err(Error::new("file_changed", "文件自预览后已改变，请重新预览"));
            }
            if let Some(done) = resume {
                if let Some(expected) = &done.source_version {
                    if version_for_file(&guard, &meta)? != *expected {
                        return Err(Error::new(
                            "file_changed",
                            "上次保存后文件已改变，请先检查当前内容",
                        ));
                    }
                } else if automatic_retry.is_some() {
                    return Err(Error::new("argument", "重试自动歌词需要已保存的文件版本"));
                }
            }
            let original = read(&path)?;
            if let Some(expected) = automatic_retry {
                let output = crate::lyrics::sidecar_path(&path, &original.tags, &settings)?;
                if online_exports.is_some()
                    || settings["save_sidecar_lyrics"] != true
                    || display(&output) != expected
                    || options.clear
                {
                    return Err(Error::new(
                        "stale_preview",
                        "歌词导出目标或设置已经改变，请重新预览",
                    ));
                }
            }
            let skip_lyrics = options.intent.protect_instrumental
                && (options.updates.contains_key("LYRICS")
                    || online_exports.is_some_and(|rows| rows.iter().any(|e| e.field == "LYRICS")))
                && instrumental(&path, &original);
            let export_subset = if skip_lyrics {
                online_exports.map(|entries| {
                    entries
                        .iter()
                        .filter(|e| e.field != "LYRICS")
                        .cloned()
                        .collect::<Vec<_>>()
                })
            } else {
                None
            };
            let online_exports = export_subset.as_deref().or(online_exports);
            let secondary = original.format.eq_ignore_ascii_case("mp3")
                && original
                    .tag_formats
                    .iter()
                    .any(|v| matches!(v.as_str(), "APEv2" | "ID3v1"));
            let mut updates: BTreeMap<_, _> = options
                .updates
                .iter()
                .filter(|(key, _)| !resume.is_some_and(|r| r.fields.contains(key.as_str())))
                .filter(|(key, _)| !skip_lyrics || key.as_str() != "LYRICS")
                .filter(|(key, _)| {
                    !fill_empty_fields.contains(key)
                        || !original.tags.get(*key).is_some_and(|values| {
                            values.iter().any(|value| !value.trim().is_empty())
                        })
                })
                .filter(|(key, value)| {
                    options.clear
                        || (secondary && layers != music_tag_taglib::LayerPolicy::Primary)
                        || match value {
                            Some(values) => original.tags.get(*key) != Some(values),
                            None => original.tags.contains_key(*key),
                        }
                })
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect();
            let mut merged;
            let requested = match (new_pictures, options.intent.picture_mode) {
                (Some(incoming), PictureMode::Append | PictureMode::ReplaceFront) => {
                    if incoming.is_empty() {
                        None
                    } else {
                        merged = original.pictures.clone();
                        if options.intent.picture_mode == PictureMode::ReplaceFront {
                            if let Some(index) = front_index(&original) {
                                merged.remove(index);
                            }
                            merged.splice(..0, incoming.iter().cloned());
                        } else {
                            merged.extend(incoming.iter().cloned());
                        }
                        Some(&merged)
                    }
                }
                (other, _) => other,
            };
            let pictures = requested
                .filter(|_| !fill_empty_cover || original.pictures.is_empty())
                .filter(|pictures| {
                    options.clear
                        || pictures.len() != original.pictures.len()
                        || pictures
                            .iter()
                            .zip(&original.pictures)
                            .any(|(left, right)| {
                                left.data != right.data
                                    || left.mime_type != right.mime_type
                                    || left.description != right.description
                                    || left.picture_type != right.picture_type
                            })
                });
            if updates.is_empty()
                && pictures.is_none()
                && !options.clear
                && !(secondary && layers == music_tag_taglib::LayerPolicy::RemoveLegacy)
            {
                let mut warnings = if skip_lyrics {
                    vec!["已按本曲标题或文件名跳过伴奏歌词及其旁挂。".into()]
                } else if options.updates.is_empty() && options.pictures.is_none() {
                    Vec::new()
                } else {
                    vec!["字段内容未变化或按填空策略保留，未执行标签写入。".into()]
                };
                if cancelled.load(Ordering::Relaxed) {
                    return Err(Error::new("cancelled", "任务已取消"));
                }
                if let Some(exports) = online_exports {
                    export_online(
                        root,
                        &path,
                        exports,
                        &options.intent.output_versions,
                        &settings,
                        &mut export_results,
                        &mut warnings,
                    )?;
                }
                if automatic_retry.is_some() {
                    export_automatic(
                        root,
                        &path,
                        &original,
                        &settings,
                        &mut export_results,
                        &mut warnings,
                    );
                }
                return Ok(warnings);
            }
            if meta.permissions().readonly() {
                return Err(Error::new("readonly", "文件是只读的，请先解除只读属性"));
            }
            let mut preparation_warnings = Vec::new();
            if secondary && !options.clear {
                preparation_warnings.push(
                    match layers {
                        music_tag_taglib::LayerPolicy::Sync => {
                            "仅同步旧标签中已有的所选字段。ID3v1 无法表达的值保留原文。"
                        }
                        music_tag_taglib::LayerPolicy::Primary => {
                            "仅编辑 ID3v2，APEv2 和 ID3v1 中可能保留不同的值。"
                        }
                        music_tag_taglib::LayerPolicy::RemoveLegacy => {
                            "本次同时移除了 ID3v1 和 APEv2 旧层。"
                        }
                    }
                    .into(),
                );
            }
            if original.format.eq_ignore_ascii_case("tak")
                && original.tag_formats.iter().any(|v| v == "ID3v1")
                && !options.clear
            {
                preparation_warnings
                    .push("此 TAK 同时含 ID3v1，普通修改保留尾标签，全部清空会一并移除。".into());
            }
            normalize_numeric_tags(&original.format, &mut updates, &mut preparation_warnings)?;
            #[cfg(unix)]
            let links = std::os::unix::fs::MetadataExt::nlink(&meta);
            #[cfg(windows)]
            let links = windows_file_information(&guard)?.links;
            #[cfg(any(unix, windows))]
            if links > 1 {
                if options.intent.skip_hardlinks {
                    return Err(Error::new(
                        "hardlink_skipped",
                        "按选项跳过具有多个硬链接的文件",
                    ));
                }
                preparation_warnings.push(format!(
                    "此文件有 {links} 个硬链接。替换式写入只更新当前路径，其它链接保留原内容。"
                ));
            }
            if skip_lyrics {
                preparation_warnings.push("已按本曲标题或文件名跳过伴奏歌词及其旁挂。".into());
            }
            let prepared_pictures = if let Some(pictures) = pictures {
                // Cover editors submit the entire collection when adding,
                // removing or reordering one image. Preserve original bytes
                // even if those old images exceed today's size preference.
                Some(
                    pictures
                        .iter()
                        .map(|picture| {
                            if options.intent.prepared
                                || original
                                    .pictures
                                    .iter()
                                    .any(|existing| existing.data == picture.data)
                            {
                                let mut copy = picture.clone();
                                if let Ok(mime) = crate::covers::actual_mime(&copy.data) {
                                    copy.mime_type = mime.into();
                                }
                                Ok(copy)
                            } else {
                                crate::covers::prepare_for_write(root, picture)
                            }
                        })
                        .collect::<Result<Vec<_>>>()?,
                )
            } else {
                None
            };
            let prepared_pictures = normalize_picture_metadata(
                &original.format,
                prepared_pictures,
                &mut preparation_warnings,
            );
            // Verification needs these fields only. Avoid cloning the complete
            // batch's path list for every file in a large selection.
            let file_options = SaveOptions {
                paths: Vec::new(),
                updates,
                pictures: prepared_pictures,
                intent: SaveIntent {
                    mp3_layers: Some(layers),
                    ..Default::default()
                },
                clear: options.clear,
                id3v2_version: options.id3v2_version,
                keep_modified_time: options.keep_modified_time,
            };
            let temp = Temporary::copy(&path, sibling_temp(&path))?;
            music_tag_taglib::write_with_layers(
                &temp.0,
                &file_options.updates,
                file_options.pictures.as_deref(),
                file_options.clear,
                version,
                layers,
            )
            .map_err(|e| Error::new("taglib", e))?;
            let check = read(&temp.0)?;
            verify_write(&original, &check, &file_options)?;
            let automatic = online_exports.is_none()
                && settings["save_sidecar_lyrics"] == true
                && !file_options.clear
                && (file_options.updates.contains_key("LYRICS") || automatic_retry.is_some())
                && check
                    .tags
                    .get("LYRICS")
                    .is_some_and(|lines| lines.iter().any(|s| !s.trim().is_empty()));
            if automatic && let Some(planned) = &options.intent.automatic_targets {
                let actual = crate::lyrics::sidecar_path(&path, &check.tags, &settings)?;
                if planned.get(raw) != Some(&actual) {
                    return Err(Error::new(
                        "stale_preview",
                        "实际歌词输出与预定路径不一致，请重新预览",
                    ));
                }
            }
            fs::OpenOptions::new()
                .write(true)
                .open(&temp.0)?
                .sync_all()?;
            if stream_hashes(&temp.0)? != stream_hashes(&path)? {
                return Err(Error::new(
                    "verification",
                    "保存副本的附加数据发生变化，原文件未被替换",
                ));
            }
            let saved_hash = store::file_hash(&temp.0)?;
            same_file_state(&path, &meta)?;
            if cancelled.load(Ordering::Relaxed) {
                return Err(Error::new("cancelled", "任务已取消，当前文件未被替换"));
            }
            let backup = if backup_enabled {
                let folder = root.join("backups");
                fs::create_dir_all(&folder)?;
                let target = folder.join(format!(
                    "{}.{}",
                    unique_id(),
                    path.extension().unwrap_or_default().to_string_lossy()
                ));
                let backup = Temporary::copy(&path, target)?;
                fs::OpenOptions::new()
                    .write(true)
                    .open(&backup.0)?
                    .sync_all()?;
                Some(backup)
            } else {
                None
            };
            // History is pending until the new fingerprint has been persisted.
            // A failed/crashed write can never make an older snapshot undoable.
            let id = store::record(
                root,
                &original,
                &check,
                backup.as_ref().map(|value| value.0.as_path()),
                operation_id,
                &saved_hash,
            )?;
            if let Err(error) = same_file_state(&path, &meta) {
                let _ = store::remove(root, id);
                return Err(error);
            }
            if cancelled.load(Ordering::Relaxed) {
                let _ = store::remove(root, id);
                return Err(Error::new("cancelled", "任务已取消，当前文件未被替换"));
            }
            drop(guard);
            if let Err(mut e) = replace(&temp.0, &path) {
                if e.code == "replace_partial" {
                    // Preserve both the pending history marker and recovery
                    // copy so a later undo cannot cross an uncertain write.
                    if let Some(backup) = backup {
                        backup.retain();
                    }
                    if temp.0.exists() {
                        e.message
                            .push_str(&format!(" 写入副本保留在 {}。", display(&temp.0)));
                        temp.retain();
                    }
                } else {
                    let _ = store::remove(root, id);
                }
                return Err(e);
            }
            if let Some(backup) = backup {
                // Retain the recovery copy only after replacement succeeds.
                backup.retain();
            }
            tag_saved = true;
            let mut warnings = preparation_warnings;
            // The audio is saved. Subsequent errors are warnings on a successful
            // item so the editor refreshes and never invites an accidental retry.
            if keep_time
                && let Err(error) = filetime::set_file_mtime(
                    &path,
                    filetime::FileTime::from_last_modification_time(&meta),
                )
            {
                warnings.push(format!("标签已保存，但恢复修改时间失败：{error}"));
            }
            if let Err(error) = store::set_fingerprint(root, id, &path, &saved_hash) {
                history_pending = true;
                warnings.push(format!(
                    "标签已保存，但撤销记录未完成，请保留备份目录：{error}"
                ));
            }
            if automatic {
                export_automatic(
                    root,
                    &path,
                    &check,
                    &settings,
                    &mut export_results,
                    &mut warnings,
                );
            }
            if let Some(exports) = online_exports {
                // Audio has committed. Sidecar failures are explicit partial
                // results, never ordinary failures that invite re-writing audio.
                if let Err(error) = export_online(
                    root,
                    &path,
                    exports,
                    &options.intent.output_versions,
                    &settings,
                    &mut export_results,
                    &mut warnings,
                ) {
                    warnings.push(format!(
                        "标签已保存，但在线旁挂导出未完成：{}",
                        error.message
                    ));
                }
            }
            if let Err(e) = store::prune(root, &original.path, count) {
                tracing::warn!("历史清理失败: {e}");
                warnings.push(format!("标签已保存，但旧历史清理失败：{e}"));
            }
            Ok(warnings)
        })();
        let retry = if !history_pending
            && export_results.iter().any(|e| e["status"] == "failed")
            && !export_results.iter().any(|e| e["status"] == "uncertain")
        {
            let path = Path::new(raw);
            let retry_version = preview_version(path).ok();
            let retry_automatic = export_results
                .iter()
                .find(|e| e["automatic"] == true && e["status"] == "failed")
                .and_then(|e| e["path"].as_str());
            let remaining = online_exports.map(|rows| {
                rows.iter()
                    .filter(|e| {
                        export_results
                            .iter()
                            .any(|i| i["field"] == e.field && i["status"] == "failed")
                    })
                    .collect::<Vec<_>>()
            });
            retry_version.as_ref().map(|version|json!({"path":raw,"source_version":version,"automatic_path":retry_automatic,"online_exports":remaining}))
        } else {
            None
        };
        match outcome {
            Ok(warnings) => {
                if export_results.iter().any(|v| v["status"] == "uncertain") {
                    uncertain.push(json!({"path":raw,"code":"replace_partial","message":"旁挂文件的替换状态需确认，请检查目标与恢复副本","warnings":warnings,"tag_saved":tag_saved,"exports":export_results}));
                    continue;
                }
                if history_pending {
                    uncertain.push(json!({"path":raw,"code":"recovery_pending","message":"标签已写入，备份记录待确认","warnings":warnings,"tag_saved":true,"exports":export_results}));
                    continue;
                }
                let partial = export_results.iter().any(|item: &Value| {
                    item["status"] == "failed" || item["status"] == "uncertain"
                });
                if duplicate {
                    skipped.push(json!({"path":raw,"status":"duplicate","code":"duplicate","message":"本批次已处理相同路径"}));
                    continue;
                }
                let status = if partial {
                    "partial"
                } else if tag_saved || export_results.iter().any(|v| v["status"] == "written") {
                    "written"
                } else {
                    "unchanged"
                };
                let revision = fs::File::open(raw)
                    .ok()
                    .and_then(|file| edit_revision(&file, &file.metadata().ok()?).ok());
                succeeded.push(json!({"path":raw,"edit_revision":revision,"status":status,"warnings":warnings,"tag_saved":tag_saved,"exports":export_results,"partial":partial,"retry":retry}));
            }
            Err(error) => {
                if error.code == "cancelled" {
                    interrupted
                        .push(json!({"path":raw,"code":"cancelled","phase":"before_commit"}));
                    break;
                }
                let value = json!({"path":raw,"code":error.code,"message":error.message,"exports":export_results,"retry":retry});
                if error.code == "hardlink_skipped" {
                    skipped.push(value);
                } else if error.code == "replace_partial" {
                    uncertain.push(value);
                } else {
                    failed.push(value);
                }
            }
        }
    }
    Ok(
        json!({"operation_id":operation_id,"succeeded":succeeded,"skipped":skipped,"failed":failed,"uncertain":uncertain,"interrupted":interrupted,"cancelled":cancelled.load(Ordering::Relaxed)}),
    )
}

fn export_automatic(
    root: &Path,
    path: &Path,
    audio: &AudioFile,
    settings: &Value,
    results: &mut Vec<Value>,
    warnings: &mut Vec<String>,
) {
    let Some(lines) = audio
        .tags
        .get("LYRICS")
        .filter(|v| v.iter().any(|s| !s.trim().is_empty()))
    else {
        return;
    };
    let mut target = String::new();
    let published = (|| -> Result<()> {
        let output = crate::lyrics::sidecar_path(path, &audio.tags, settings)?;
        target = display(&output);
        let bytes = crate::lyrics::encode_for_export(
            &lines.join("\n"),
            settings["lyrics_encoding"].as_str().unwrap_or("utf-8"),
        )?;
        if let Some(parent) = output.parent() {
            fs::create_dir_all(parent)?;
        }
        crate::exports::publish(root, &output, &bytes, false, false, None)
    })();
    results.push(match published{
        Ok(())=>json!({"field":"LYRICS","path":target,"status":"written","automatic":true}),
        Err(error)=>{
            warnings.push(format!("外部歌词未写入：{}",error.message));
            json!({"field":"LYRICS","path":target,"status":if error.code=="replace_partial"{"uncertain"}else{"failed"},"automatic":true,"code":error.code,"message":error.message})
        }
    });
}

/// Write each same-name sidecar by publishing a flushed sibling. A false
/// overwrite flag uses a no-replace move, including races after exists().
fn export_online(
    root: &Path,
    audio: &Path,
    exports: &[crate::online_application::OnlineExport],
    versions: &crate::exports::OutputVersions,
    settings: &Value,
    results: &mut Vec<Value>,
    warnings: &mut Vec<String>,
) -> Result<()> {
    let mut written = 0;
    let mut failures = 0;
    for export in exports {
        let mut target_path = audio.with_extension("lrc");
        let result = (|| -> Result<(PathBuf, bool)> {
            let (target, bytes) = if export.field == "LYRICS" {
                let bytes = crate::lyrics::encode_for_export(
                    export.text.as_deref().unwrap_or(""),
                    settings["lyrics_encoding"].as_str().unwrap_or("utf-8"),
                )?;
                (audio.with_extension("lrc"), bytes)
            } else {
                let picture =
                    crate::covers::picture(export.picture.as_ref().unwrap().data.clone())?;
                let extension = COVER_EXPORT_FORMATS
                    .iter()
                    .find_map(|(mime, extension)| {
                        (picture.mime_type == *mime).then_some(*extension)
                    })
                    .ok_or_else(|| Error::new("online_export", "封面图片格式不支持导出"))?;
                (audio.with_extension(extension), picture.data)
            };
            target_path.clone_from(&target);
            ensure_no_pending_move(root, &target)?;
            if !export.overwrite
                && let Ok(meta) = fs::symlink_metadata(&target)
            {
                if !meta.is_file() {
                    return Err(Error::new(
                        "destination_exists",
                        "旁挂导出目标是目录或链接，已停止输出",
                    ));
                }
                return Ok((target, false));
            }
            if export.field == "LYRICS"
                && export.text.as_deref().is_none_or(|v| v.trim().is_empty())
            {
                return Err(Error::new("empty_lyrics", "空歌词不能覆盖已有文件"));
            }
            crate::exports::publish_checked(
                root,
                &target,
                &bytes,
                export.field == "COVER",
                export.overwrite,
                None,
                versions
                    .get(&store::normalized_key(&target))
                    .map(String::as_str),
            )?;
            Ok((target, true))
        })();
        match result {
            Ok((target, true)) => {
                written += 1;
                results
                    .push(json!({"field":export.field,"path":display(&target),"status":"written"}));
            }
            Ok((target, false)) => {
                warnings.push(format!(
                    "{} 外置文件已存在，按不覆盖设置保留：{}",
                    export.field,
                    display(&target)
                ));
                results
                    .push(json!({"field":export.field,"path":display(&target),"status":"skipped"}));
            }
            Err(error) => {
                failures += 1;
                warnings.push(format!(
                    "{} 外置文件导出失败：{}",
                    export.field, error.message
                ));
                results.push(json!({"field":export.field,"path":display(&target_path),"code":error.code,"status":if error.code == "replace_partial" {"uncertain"} else {"failed"},"message":error.message}));
            }
        }
    }
    if failures > 0 && written == 0 {
        return Err(Error::new(
            if results.iter().any(|item| item["status"] == "uncertain") {
                "replace_partial"
            } else {
                "online_export"
            },
            warnings.join("；"),
        ));
    }
    Ok(())
}

pub(super) fn normalize_numeric_tags(
    format: &str,
    updates: &mut BTreeMap<String, Option<Vec<String>>>,
    warnings: &mut Vec<String>,
) -> Result<()> {
    if !matches!(format.to_ascii_lowercase().as_str(), "mp4" | "m4a") {
        return Ok(());
    }
    for key in ["TRACKNUMBER", "DISCNUMBER"] {
        let Some(Some(values)) = updates.get_mut(key) else {
            continue;
        };
        if values.is_empty() {
            continue;
        }
        let invalid = || {
            Error::new(
                "format",
                format!("MP4/M4A 的 {key} 仅接受一个数字或数字/总数，范围为 0–65535"),
            )
        };
        if values.len() != 1 {
            return Err(invalid());
        }
        let mut numbers = values[0]
            .split('/')
            .map(|s| s.trim().parse::<u16>().map_err(|_| invalid()));
        let first = numbers.next().ok_or_else(invalid)??;
        let total = numbers.next().transpose()?.unwrap_or(0);
        if numbers.next().is_some() {
            return Err(invalid());
        }
        let normalized = if total == 0 {
            first.to_string()
        } else {
            format!("{first}/{total}")
        };
        if normalized != values[0] {
            warnings.push(format!(
                "MP4/M4A 使用数字保存 {key}，已将 {} 规范为 {normalized}。",
                values[0]
            ));
            values[0] = normalized;
        }
    }
    Ok(())
}

fn normalize_picture_metadata(
    format: &str,
    pictures: Option<Vec<Picture>>,
    warnings: &mut Vec<String>,
) -> Option<Vec<Picture>> {
    pictures.map(|mut pictures| {
        if matches!(format.to_ascii_uppercase().as_str(), "MP4" | "M4A") {
            if pictures
                .iter()
                .any(|picture| picture.picture_type != 0 || !picture.description.is_empty())
            {
                warnings.push(
                    "MP4/M4A格式不支持保存封面类型和描述；已明确忽略这些信息，仅保存封面图片内容。"
                        .into(),
                );
            }
            for picture in &mut pictures {
                picture.picture_type = 0;
                picture.description.clear();
            }
        }
        pictures
    })
}

fn verify_mpeg_layers(
    original: &AudioFile,
    after: &AudioFile,
    options: &SaveOptions,
) -> Result<()> {
    use music_tag_taglib::LayerPolicy;
    let policy = options.intent.mp3_layers.unwrap_or(LayerPolicy::Sync);
    for family in ["APEv2", "ID3v1"] {
        let prior = original.tag_layers.get(family);
        let saved = after.tag_layers.get(family);
        if options.clear || policy == LayerPolicy::RemoveLegacy {
            if after.tag_formats.iter().any(|name| name == family) {
                return Err(Error::new(
                    "verification",
                    format!("未能移除 {family} 标签，原文件未被替换"),
                ));
            }
            continue;
        }
        let none = BTreeMap::new();
        let old = prior.unwrap_or(&none);
        let new = saved.unwrap_or(&none);
        for key in old.keys().chain(new.keys()) {
            let before = old.get(key).filter(|v| !v.is_empty());
            let actual = new.get(key).filter(|v| !v.is_empty());
            let update = options
                .updates
                .get(key)
                .filter(|_| policy == LayerPolicy::Sync && before.is_some());
            let target =
                update.map_or(before, |item| item.as_ref().filter(|list| !list.is_empty()));
            // ID3v1 cannot store every ID3v2 value. The explicitly documented
            // fallback is the original field, never truncation or another value.
            let retained =
                family == "ID3v1" && update.is_some() && target.is_some() && actual == before;
            let canonical_genre = family == "ID3v1"
                && key == "GENRE"
                && target.zip(actual).is_some_and(|(want, got)| {
                    want.len() == 1 && got.len() == 1 && want[0].eq_ignore_ascii_case(&got[0])
                });
            if actual != target && !retained && !canonical_genre {
                return Err(Error::new(
                    "verification",
                    format!("{family} 中的字段 {key} 与预期不符，原文件未被替换"),
                ));
            }
        }
    }
    Ok(())
}

fn verify_write(original: &AudioFile, after: &AudioFile, options: &SaveOptions) -> Result<()> {
    // Zero means unknown for some formats, including raw AAC and long files.
    // Millisecond estimates can differ slightly after a container is rewritten.
    let known_change = |before: u32, after: u32| before != 0 && after != 0 && before != after;
    if (original.duration_ms != 0
        && after.duration_ms != 0
        && original.duration_ms.abs_diff(after.duration_ms) > 1000)
        || known_change(original.channels, after.channels)
        || known_change(original.sample_rate, after.sample_rate)
        || known_change(original.bits_per_sample, after.bits_per_sample)
    {
        return Err(Error::new(
            "verification",
            "写入后的音频属性变化，已中止替换原文件",
        ));
    }
    // TagLib's preferred map can switch to APE or ID3v1 after the last
    // ID3v2 field is removed. Validate all families independently in that case.
    let empty = BTreeMap::new();
    let (old_tags, saved_tags) = if !original.tag_layers.is_empty() || !after.tag_layers.is_empty()
    {
        verify_mpeg_layers(original, after, options)?;
        let old = original.tag_layers.get("ID3v2").unwrap_or(&original.tags);
        let saved = if after.tag_layers.is_empty() {
            &after.tags
        } else {
            after.tag_layers.get("ID3v2").unwrap_or(&empty)
        };
        (old, saved)
    } else {
        (&original.tags, &after.tags)
    };
    for (key, value) in old_tags {
        if !options.clear
            && !options.updates.contains_key(key)
            && saved_tags.get(key).filter(|values| !values.is_empty())
                != Some(value).filter(|values| !values.is_empty())
        {
            return Err(Error::new(
                "verification",
                format!("未编辑的字段 {key} 发生变化，原文件未被替换"),
            ));
        }
    }
    if !options.clear {
        for (key, values) in saved_tags {
            if !values.is_empty()
                && !options.updates.contains_key(key)
                && old_tags.get(key) != Some(values)
            {
                return Err(Error::new(
                    "verification",
                    format!("未编辑的字段 {key} 出现额外值，原文件未被替换"),
                ));
            }
        }
    }
    if options.clear
        && after
            .tags
            .iter()
            .any(|(key, values)| !values.is_empty() && !options.updates.contains_key(key))
    {
        return Err(Error::new(
            "verification",
            "格式中仍有未清除的标签，原文件未被替换",
        ));
    }
    for (key, value) in &options.updates {
        let actual = saved_tags.get(key).filter(|v| !v.is_empty());
        let expected = value.as_ref().filter(|v| !v.is_empty());
        if actual != expected {
            return Err(Error::new(
                "verification",
                format!("格式无法准确保存字段 {key}，原文件未被替换"),
            ));
        }
    }
    if let Some(expected) = &options.pictures {
        if expected.len() != after.pictures.len()
            || expected.iter().zip(&after.pictures).any(|(a, b)| {
                a.data != b.data
                    || a.mime_type != b.mime_type
                    || a.picture_type != b.picture_type
                    || a.description != b.description
            })
        {
            return Err(Error::new(
                "verification",
                "封面重新读取校验失败，原文件未被替换",
            ));
        }
    } else {
        let expected = if options.clear {
            &[][..]
        } else {
            original.pictures.as_slice()
        };
        if expected.len() != after.pictures.len()
            || expected.iter().zip(&after.pictures).any(|(before, after)| {
                before.data != after.data
                    || before.mime_type != after.mime_type
                    || before.description != after.description
                    || before.picture_type != after.picture_type
            })
        {
            return Err(Error::new(
                "verification",
                if options.clear {
                    "格式中仍有未清除的封面，原文件未被替换"
                } else {
                    "未编辑的封面发生变化，原文件未被替换"
                },
            ));
        }
    }
    Ok(())
}

pub(crate) fn verify_record(
    root: &Path,
    path: &Path,
    record: &store::UndoRecord,
) -> Result<(PathBuf, fs::File, fs::File)> {
    let backup = store::safe_backup(root, &record.backup)?;
    let guard = read_guard(path)?;
    let meta = guard.metadata()?;
    if meta.permissions().readonly() {
        return Err(Error::new("readonly", "文件是只读的"));
    }
    let identity = file_identity(&guard)?;
    if record.size != Some(meta.len())
        || record.modified != Some(modified_stamp(&meta))
        || record.identity.as_ref().is_some_and(|v| v != &identity)
        || store::file_hash(path)? != record.fingerprint
        || record.streams.as_ref().is_some_and(|v| {
            stream_hashes(path)
                .and_then(|s| Ok(serde_json::to_string(&s)?))
                .as_ref()
                .ok()
                != Some(v)
        })
    {
        return Err(Error::new(
            "file_changed",
            "保存后原文件、文件身份或附加数据已改变，无法安全撤销",
        ));
    }
    let backup_guard = read_guard(&backup)?;
    if store::file_hash(&backup)? != record.backup_fingerprint
        || stream_hashes(&backup)? != stream_hashes(path)?
    {
        return Err(Error::new(
            "backup_changed",
            "备份文件或附加数据已改变，已中止撤销",
        ));
    }
    Ok((backup, guard, backup_guard))
}

/// Only an authenticated-by-comparison return to the exact pre-save bytes
/// can transfer earlier rename snapshots to the new file identity. Stop at
/// the first unrelated rename or external replacement, even if names match.
pub(crate) fn rebase_rename_chain(
    tx: &rusqlite::Transaction<'_>,
    path: &Path,
    mut before: i64,
    prior: &str,
    mtime: i64,
    hash: &str,
    guard: &fs::File,
) -> Result<()> {
    use rusqlite::OptionalExtension;
    let mut cursor = display(path);
    let streams = stream_hashes(path)?;
    let identity = file_identity(guard)?;
    let meta = guard.metadata()?;
    loop {
        let entry: Option<(i64, String)> = tx
            .query_row(
                "SELECT id,rename_snapshot FROM batch_items WHERE path=?1 AND id<?2 AND restored=0
             AND rename_snapshot IS NOT NULL ORDER BY id DESC LIMIT 1",
                rusqlite::params![cursor, before],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((id, body)) = entry else { break };
        let mut copies: Vec<MoveCopy> = serde_json::from_str(&body)?;
        let Some(audio) = copies.first_mut() else {
            break;
        };
        if audio.identity.as_deref() != Some(prior)
            || audio.sha256 != hash
            || audio.size != meta.len()
            || audio.mtime != mtime
            || audio.streams != streams
            || display(&audio.target) != cursor
        {
            break;
        }
        audio.identity = Some(identity.clone());
        audio.mtime = modified_stamp(&meta);
        cursor = display(&audio.source);
        before = id;
        tx.execute(
            "UPDATE batch_items SET rename_snapshot=?1 WHERE id=?2",
            rusqlite::params![serde_json::to_string(&copies)?, id],
        )?;
    }
    Ok(())
}

pub fn undo(root: &Path, path: &Path) -> Result<Value> {
    undo_expected(root, path, None)
}

fn undo_expected(root: &Path, path: &Path, history_id: Option<i64>) -> Result<Value> {
    let path = normalized(path)?;
    ensure_no_pending_move(root, &path)?;
    let record = store::undo_record(root, &display(&path), history_id)?;
    let (backup, guard, backup_guard) = verify_record(root, &path, &record)?;
    let meta = guard.metadata()?;
    let temp = Temporary::copy(&backup, sibling_temp(&path))?;
    let mut restored = read(&temp.0)?;
    if store::file_hash(&temp.0)? != record.backup_fingerprint
        || stream_hashes(&temp.0)? != stream_hashes(&backup)?
    {
        return Err(Error::new(
            "backup_changed",
            "备份副本校验失败，原文件未被替换",
        ));
    }
    if let Some(stamp) = record.source_mtime {
        filetime::set_file_mtime(
            &temp.0,
            filetime::FileTime::from_unix_time(
                stamp.div_euclid(1_000_000_000),
                stamp.rem_euclid(1_000_000_000) as u32,
            ),
        )?;
    }
    fs::OpenOptions::new()
        .write(true)
        .open(&temp.0)?
        .sync_all()?;
    same_file_state(&path, &meta)?;
    store::begin_undo(root, record.id)?;
    drop(guard);
    if let Err(error) = replace(&temp.0, &path) {
        if error.code == "replace_partial" {
            let retained = if temp.0.exists() {
                let message = format!(" 写入副本保留在 {}。", display(&temp.0));
                temp.retain();
                message
            } else {
                String::new()
            };
            return Err(Error::new(
                "replace_partial",
                format!(
                    "{error}；撤销恢复副本仍保留在 {}，撤销记录保持未完成状态。{retained}",
                    display(&backup)
                ),
            ));
        }
        if let Err(history_error) = store::abort_undo(root, record.id) {
            return Err(Error::new(
                "undo",
                format!("原文件未还原：{error}；撤销记录恢复失败：{history_error}"),
            ));
        }
        return Err(error);
    }
    let mut warnings = Vec::new();
    let mut history_restored = true;
    if let Err(error) = store::finish_undo(root, record.id, &path, &record.backup_fingerprint) {
        history_restored = false;
        warnings.push(format!(
            "文件已还原，但撤销历史更新失败；备份已保留：{error}"
        ));
    } else {
        drop(backup_guard);
        if let Err(error) = fs::remove_file(&backup) {
            warnings.push(format!("文件已还原，但旧备份清理失败：{error}"));
        }
    }
    restored.path = display(&path);
    let mut result = crate::audio_receipt(restored)?;
    result["warnings"] = json!(warnings);
    if history_id.is_some() {
        result["history_restored"] = json!(history_restored);
    }
    Ok(result)
}

pub(crate) fn invalid_filename_char(c: char) -> bool {
    c.is_control() || c == '/' || (cfg!(windows) && r#"<>:"\|?*"#.contains(c))
}

pub(crate) fn reserved_filename(filename: &str) -> bool {
    if !cfg!(windows) {
        return false;
    }
    let stem = filename
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_uppercase();
    [
        "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
        "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
    ]
    .contains(&stem.as_str())
}

pub(crate) fn rename_preview_with_options(
    paths: &[String],
    pattern: &str,
    include_sidecars: bool,
    number_conflicts: bool,
    artist_connector: &str,
    cancelled: &AtomicBool,
) -> Result<Value> {
    let progress = crate::progress::Scope::new("rename_preview", Some(paths.len()));
    if pattern.trim().is_empty() {
        return Err(Error::new("pattern", "命名模板不能为空"));
    }
    let token = regex::Regex::new(r"\{([a-zA-Z_]+)(?::([^{}]*))?\}").unwrap();
    let malformed = token.replace_all(pattern, "").contains(['{', '}']);
    let mut result = Vec::new();
    let mut targets = HashSet::new();
    for raw in paths {
        if cancelled.load(Ordering::Relaxed) {
            return Err(Error::new("cancelled", "任务已取消"));
        }
        let _item = progress.item(raw);
        let item = (|| -> Result<Value> {
            let path = normalized(Path::new(raw))?;
            if malformed {
                return Err(Error::new("pattern", "命名模板含有未闭合或未知占位符"));
            }
            let version = preview_version(&path)?;
            let audio = read_summary(&path)?;
            let ext = path.extension().unwrap_or_default().to_string_lossy();
            let filename = path.file_stem().unwrap_or_default().to_string_lossy();
            let mut invalid_token = None;
            let mut name = token
                .replace_all(pattern, |caps: &regex::Captures| {
                    let name = caps[1].to_ascii_lowercase();
                    if let Some(format) = caps.get(2) {
                        if name == "track" && format.as_str() == "02" {
                            return audio
                                .tags
                                .get("TRACKNUMBER")
                                .and_then(|values| values.first())
                                .and_then(|value| value.split('/').next())
                                .and_then(|value| value.trim().parse::<u32>().ok())
                                .map(|track| format!("{track:02}"))
                                .unwrap_or_default();
                        }
                        invalid_token = Some(format!("不支持的占位符格式 {}", &caps[0]));
                        return String::new();
                    }
                    let key = match name.as_str() {
                        "title" => "TITLE",
                        "first_artist" | "firstartist" => {
                            return audio
                                .tags
                                .get("ARTIST")
                                .and_then(|v| v.first())
                                .cloned()
                                .unwrap_or_default();
                        }
                        "artist" => "ARTIST",
                        "album" => "ALBUM",
                        "albumartist" => "ALBUMARTIST",
                        "comment" => "COMMENT",
                        "composer" => "COMPOSER",
                        "lyricist" => "LYRICIST",
                        "genre" => "GENRE",
                        "track" => "TRACKNUMBER",
                        "disc" => "DISCNUMBER",
                        "year" => "DATE",
                        "filename" => return filename.to_string(),
                        "ext" => return ext.to_string(),
                        _ => {
                            invalid_token = Some(format!("未知占位符 {}", &caps[0]));
                            return String::new();
                        }
                    };
                    audio
                        .tags
                        .get(key)
                        .map(|v| {
                            v.join(if matches!(key, "ARTIST" | "ALBUMARTIST") {
                                artist_connector
                            } else {
                                "; "
                            })
                        })
                        .unwrap_or_default()
                })
                .to_string();
            if let Some(message) = invalid_token {
                return Err(Error::new("pattern", message));
            }
            name = name
                .chars()
                .map(|c| if invalid_filename_char(c) { '_' } else { c })
                .collect();
            name = name.trim().trim_end_matches([' ', '.']).to_string();
            if name.is_empty() {
                return Err(Error::new("pattern", "模板生成的文件名为空"));
            }
            if !pattern.to_lowercase().contains("{ext}") && !ext.is_empty() {
                name.push('.');
                name.push_str(&ext);
            }
            if cfg!(target_os = "linux") && name.len() > 255 {
                return Err(Error::new("pattern", "模板生成的文件名超过 255 字节"));
            }
            if reserved_filename(&name) {
                name.insert(0, '_');
            }
            let mut to = path.with_file_name(name);
            let mut moves = rename_moves(&path, &to, include_sidecars)?;
            let mut conflict = rename_conflict(&moves, &targets);
            if conflict.is_some() && number_conflicts {
                let initial = to.clone();
                let stem = initial.file_stem().unwrap_or_default().to_string_lossy();
                let extension = initial.extension().unwrap_or_default().to_string_lossy();
                for number in 2..=10_000 {
                    if cancelled.load(Ordering::Relaxed) {
                        return Err(Error::new("cancelled", "任务已取消"));
                    }
                    let mut numbered = format!("{stem} ({number})");
                    if !extension.is_empty() {
                        numbered.push('.');
                        numbered.push_str(&extension);
                    }
                    if cfg!(target_os = "linux") && numbered.len() > 255 {
                        break;
                    }
                    to = initial.with_file_name(numbered);
                    moves = rename_moves(&path, &to, include_sidecars)?;
                    conflict = rename_conflict(&moves, &targets);
                    if conflict.is_none() {
                        break;
                    }
                }
            }
            let mut value = move_preview(&path, &to, include_sidecars, None, &version)?;
            if let Some(message) = conflict {
                value["error"] = json!(message);
            } else {
                targets.extend(moves.iter().map(|(_, to)| store::normalized_key(to)));
            }
            Ok(value)
        })();
        result.push(match item {
            Ok(v) => v,
            Err(e) if e.code == "cancelled" => return Err(e),
            Err(e) => json!({"from":raw,"to":"","error":e.message}),
        });
    }
    mark_collisions(&mut result);
    Ok(json!(result))
}

fn rename_conflict(moves: &[(PathBuf, PathBuf)], targets: &HashSet<String>) -> Option<String> {
    let mut siblings = HashSet::new();
    for (from, to) in moves {
        let key = store::normalized_key(to);
        if targets.contains(&key) || !siblings.insert(key.clone()) {
            return Some(format!("多个文件将生成同一目标文件名：{}", display(to)));
        }
        if store::normalized_key(from) != key && to.symlink_metadata().is_ok() {
            return Some(format!("目标文件已存在：{}", display(to)));
        }
    }
    None
}

#[cfg(test)]
pub fn rename_apply(root: &Path, items: &[RenameItem], cancelled: &AtomicBool) -> Result<Value> {
    rename_apply_with_options(root, items, true, cancelled)
}

pub(crate) fn rename_apply_with_options(
    root: &Path,
    items: &[RenameItem],
    include_sidecars: bool,
    cancelled: &AtomicBool,
) -> Result<Value> {
    move_apply(root, items, cancelled, false, include_sidecars)
}

pub(crate) fn organize_apply(
    root: &Path,
    items: &[RenameItem],
    include_sidecars: bool,
    cancelled: &AtomicBool,
) -> Result<Value> {
    move_apply(root, items, cancelled, true, include_sidecars)
}

fn move_apply(
    root: &Path,
    items: &[RenameItem],
    cancelled: &AtomicBool,
    organize: bool,
    include_sidecars: bool,
) -> Result<Value> {
    RenameItem::check_selected(items, include_sidecars, organize)?;
    let operation_id = if organize {
        None
    } else {
        Some(begin_batch_operation(root, "rename")?)
    };
    let progress = crate::progress::Scope::new(
        if organize {
            "organize_apply"
        } else {
            "rename_apply"
        },
        Some(items.len()),
    );
    let mut succeeded = Vec::new();
    let mut failed = Vec::new();
    let mut uncertain = Vec::new();
    let mut interrupted = Vec::new();
    for item in items {
        if cancelled.load(Ordering::Relaxed) {
            break;
        }
        let _item = progress.item(&item.from);
        let result = (|| -> Result<Vec<String>> {
            let from = normalized(Path::new(&item.from))?;
            ensure_no_pending_move(root, &from)?;
            validate_mutable_audio(&from)?;
            let requested = PathBuf::from(&item.to);
            if !requested.is_absolute() {
                return Err(Error::new("rename", "重命名目标必须是绝对路径"));
            }
            let requested_parent = requested
                .parent()
                .ok_or_else(|| Error::new("rename", "目标目录缺失"))?;
            if organize {
                item.ensure_parent(requested_parent)?;
            }
            let parent = normalized(requested_parent)?;
            if !organize && Some(parent.as_path()) != from.parent() {
                return Err(Error::new("rename", "重命名仅允许在原文件所在目录进行"));
            }
            let name = requested
                .file_name()
                .ok_or_else(|| Error::new("rename", "目标文件名缺失"))?;
            let filename = name.to_string_lossy();
            if filename.chars().any(invalid_filename_char)
                || (cfg!(windows) && filename.ends_with([' ', '.']))
                || reserved_filename(&filename)
            {
                return Err(Error::new("rename", "目标文件名包含不允许的字符或保留名称"));
            }
            let to = parent.join(name);
            ensure_no_pending_move(root, &to)?;
            if from
                .extension()
                .unwrap_or_default()
                .to_string_lossy()
                .to_lowercase()
                != to
                    .extension()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_lowercase()
            {
                return Err(Error::new("rename", "重命名必须保留音频文件的扩展名"));
            }
            if display(&from) == display(&to) {
                return Ok(Vec::new());
            }
            // Move associated sidecar files only when all targets are available.
            let moves = rename_moves(&from, &to, include_sidecars)?;
            if let Some(message) = rename_conflict(&moves, &HashSet::new()) {
                return Err(Error::new("exists", message));
            }
            for (side, target) in moves.iter().skip(1) {
                ensure_no_pending_move(root, side)?;
                ensure_no_pending_move(root, target)?;
            }
            let outcome = if let Some(id) = &operation_id {
                rename_transaction_with_history(root, &moves, RenameHistory::Record(id, item))
            } else {
                rename_transaction_with_history(root, &moves, RenameHistory::Organize(item))
            };
            match outcome {
                Err(error) if organize && error.code == "cross_volume" => {
                    copy_move_transaction(root, &moves, item, cancelled)
                }
                result => result,
            }
        })();
        match result {
            Ok(warnings) => {
                succeeded.push(json!({"path":item.to,"from":item.from,"warnings":warnings,
                    "status":if item.from==item.to {"unchanged"}else{"written"},
                    "undo_supported":!organize,"sidecars":item.sidecar_receipts()}))
            }
            Err(e) => {
                if e.code == "cancelled" {
                    interrupted
                        .push(json!({"path":item.from,"code":"cancelled","phase":"before_move"}));
                    break;
                }
                let value = json!({"path":item.from,"code":e.code,"message":e.message});
                if e.code == "rename_partial" || e.code == "replace_partial" {
                    uncertain.push(value);
                } else {
                    failed.push(value);
                }
            }
        }
    }
    let mut result = json!({"succeeded":succeeded,"failed":failed,"uncertain":uncertain,"interrupted":interrupted,"cancelled":cancelled.load(Ordering::Relaxed)});
    if let Some(id) = operation_id {
        result["operation_id"] = json!(id);
    }
    Ok(result)
}

pub(crate) fn move_without_replace(source: &Path, target: &Path) -> Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn MoveFileExW(source: *const u16, target: *const u16, flags: u32) -> i32;
        }
        let source: Vec<u16> = source.as_os_str().encode_wide().chain(Some(0)).collect();
        let target: Vec<u16> = target.as_os_str().encode_wide().chain(Some(0)).collect();
        if unsafe { MoveFileExW(source.as_ptr(), target.as_ptr(), 8) } == 0 {
            let error = std::io::Error::last_os_error();
            if error.raw_os_error() == Some(17) {
                return Err(Error::new(
                    "cross_volume",
                    "源文件和目标目录不在同一磁盘卷，需复制校验后移动",
                ));
            }
            return Err(error.into());
        }
        Ok(())
    }
    #[cfg(target_os = "linux")]
    {
        use std::ffi::CString;
        use std::os::unix::ffi::OsStrExt;
        let name = |path: &Path| {
            CString::new(path.as_os_str().as_bytes())
                .map_err(|_| Error::new("path", "文件名包含空字符"))
        };
        let source = name(source)?;
        let target = name(target)?;
        // Publish in one operation. A competing creator must never lose its file.
        // SAFETY: both paths are NUL-terminated strings alive through the call.
        if unsafe {
            libc::renameat2(
                libc::AT_FDCWD,
                source.as_ptr(),
                libc::AT_FDCWD,
                target.as_ptr(),
                libc::RENAME_NOREPLACE,
            )
        } != 0
        {
            let error = std::io::Error::last_os_error();
            if error.raw_os_error() == Some(libc::EXDEV) {
                return Err(Error::new("cross_volume", "源和目标位于不同文件系统"));
            }
            return Err(error.into());
        }
        Ok(())
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        if let Err(error) = std::fs::hard_link(source, target) {
            if error.raw_os_error() == Some(18) {
                return Err(Error::new("cross_volume", "源和目标位于不同文件系统"));
            }
            return Err(error.into());
        }
        if let Err(error) = std::fs::remove_file(source) {
            let _ = std::fs::remove_file(target);
            return Err(error.into());
        }
        Ok(())
    }
}

#[derive(Serialize, Deserialize)]
struct MoveCopy {
    source: PathBuf,
    target: PathBuf,
    staged: PathBuf,
    recovery: PathBuf,
    sha256: String,
    #[serde(default)]
    streams: BTreeMap<String, String>,
    size: u64,
    mtime: i64,
    // Same-volume renames use stable file identity instead of reading/hash-checking
    // the whole audio. Rollback only moves a name; it never overwrites a file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    identity: Option<String>,
    #[serde(default)]
    published: bool,
    #[serde(default)]
    hidden: bool,
}

#[derive(Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum MoveKind {
    #[default]
    Copy,
    Rename,
}

#[derive(Serialize, Deserialize)]
struct MoveJournal {
    version: u32,
    #[serde(default)]
    kind: MoveKind,
    phase: String,
    history_source_key: String,
    history_target_key: String,
    files: Vec<MoveCopy>,
}

fn persist_move_journal(path: &Path, journal: &MoveJournal) -> Result<()> {
    let temporary_path = sibling_temp(path);
    let bytes = serde_json::to_vec_pretty(journal)?;
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary_path)?;
    let temporary = Temporary(temporary_path);
    use std::io::Write;
    file.write_all(&bytes)?;
    file.sync_all()?;
    drop(file);
    replace(&temporary.0, path)
}

/// The recovery ledger survives a crash between the file system and SQLite
/// commits. Reading it never modifies any recorded path.
pub fn pending_moves(root: &Path) -> Result<Value> {
    let directory = root.join("move-recovery");
    if !directory.exists() {
        return Ok(json!([]));
    }
    let mut result = Vec::new();
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        if entry.path().extension().is_none_or(|ext| ext != "json") {
            continue;
        }
        let read = (|| -> Result<MoveJournal> {
            use std::io::Read;
            let mut bytes = Vec::new();
            fs::File::open(entry.path())?
                .take(1024 * 1024 + 1)
                .read_to_end(&mut bytes)?;
            if bytes.len() > 1024 * 1024 {
                return Err(Error::new("recovery", "恢复记录过大"));
            }
            Ok(serde_json::from_slice(&bytes)?)
        })();
        match read {
            Ok(journal)=>result.push(json!({"journal":display(&entry.path()),"kind":journal.kind,"phase":journal.phase,"files":journal.files})),
            Err(error)=>result.push(json!({"journal":display(&entry.path()),"error":error.message})),
        }
    }
    Ok(json!(result))
}

/// Unresolved file moves must be reconciled before any recorded copy
/// is edited or moved again. This also protects a path recreated after a crash.
pub fn ensure_no_pending_move(root: &Path, path: &Path) -> Result<()> {
    // A protected source name may no longer exist. Resolve its existing parent
    // (including symlink/junction and relative aliases) before comparing names.
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()?.join(path)
    };
    let mut ancestor = absolute.as_path();
    let mut missing = Vec::new();
    let resolved = loop {
        match fs::canonicalize(ancestor) {
            Ok(mut existing) => {
                for name in missing.iter().rev() {
                    existing.push(name);
                }
                break existing;
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                let name = ancestor
                    .file_name()
                    .ok_or_else(|| Error::new("path", "无法安全确认导出目标路径"))?;
                missing.push(name.to_owned());
                ancestor = ancestor
                    .parent()
                    .ok_or_else(|| Error::new("path", "导出目标缺少有效父目录"))?;
            }
            Err(error) => return Err(error.into()),
        }
    };
    let key = store::path_key(&display(&resolved));
    store::ensure_settled(&store::connect(root)?, &key)?;
    for record in pending_moves(root)?.as_array().into_iter().flatten() {
        if let Some(error) = record["error"].as_str() {
            return Err(Error::new(
                "replace_partial",
                format!(
                    "文件移动恢复记录无法读取，不能确认哪些文件仍需保护，已暂停文件变更。请保留全部副本并修复记录 {}：{error}",
                    record["journal"].as_str().unwrap_or_default()
                ),
            ));
        }
        let committed = matches!(
            record["phase"].as_str(),
            Some("history_committed" | "cleanup_pending")
        );
        let protected: &[&str] = if committed {
            &["staged", "recovery"]
        } else {
            &["source", "target", "staged", "recovery"]
        };
        let touches = record["files"].as_array().is_some_and(|files| {
            files.iter().any(|file| {
                protected.iter().any(|field| {
                    file[*field]
                        .as_str()
                        .is_some_and(|value| !value.is_empty() && store::path_key(value) == key)
                })
            })
        });
        if touches {
            return Err(Error::new(
                "replace_partial",
                format!(
                    "该路径涉及尚未确认完成的文件移动。请先核对源文件、目标文件和恢复记录 {}，保留全部文件后再操作。",
                    record["journal"].as_str().unwrap_or_default()
                ),
            ));
        }
    }
    Ok(())
}

fn copy_without_replace(source: &Path, target: &Path) -> Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn CopyFileW(source: *const u16, target: *const u16, fail_if_exists: i32) -> i32;
        }
        let source: Vec<u16> = source.as_os_str().encode_wide().chain(Some(0)).collect();
        let target: Vec<u16> = target.as_os_str().encode_wide().chain(Some(0)).collect();
        // CopyFile preserves Windows file attributes and alternate streams.
        if unsafe { CopyFileW(source.as_ptr(), target.as_ptr(), 1) } == 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let mut source = fs::File::open(source)?;
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(target)?;
        let temp = Temporary(target.to_owned());
        std::io::copy(&mut source, &mut file)?;
        #[cfg(target_os = "linux")]
        linux_attributes::transfer(&source, &file)?;
        temp.retain();
        Ok(())
    }
}

// Clearing the read-only DOS attribute is needed only for a private verified copy.
// On Unix this flag would also grant write access to group and other accounts.
#[cfg(windows)]
#[expect(
    clippy::permissions_set_readonly_false,
    reason = "Windows DOS attribute only"
)]
fn allow_private_copy_update(path: &Path, mut permissions: fs::Permissions) -> std::io::Result<()> {
    permissions.set_readonly(false);
    fs::set_permissions(path, permissions)
}

fn sync_copy(path: &Path, source: &fs::Metadata) -> Result<()> {
    let original = source.permissions();
    #[cfg(windows)]
    if original.readonly() {
        allow_private_copy_update(path, original.clone())?;
    }
    let sync = (|| -> Result<()> {
        filetime::set_file_mtime(
            path,
            filetime::FileTime::from_last_modification_time(source),
        )?;
        fs::OpenOptions::new().write(true).open(path)?.sync_all()?;
        Ok(())
    })();
    let permissions = fs::set_permissions(path, original);
    sync?;
    permissions?;
    Ok(())
}

#[cfg(windows)]
pub(crate) fn stream_hashes(path: &Path) -> Result<BTreeMap<String, String>> {
    use std::os::windows::ffi::OsStrExt;
    type Handle = *mut std::ffi::c_void;
    #[repr(C)]
    struct StreamData {
        size: i64,
        name: [u16; 296],
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn FindFirstStreamW(
            path: *const u16,
            level: i32,
            data: *mut StreamData,
            flags: u32,
        ) -> Handle;
        fn FindNextStreamW(handle: Handle, data: *mut StreamData) -> i32;
        fn FindClose(handle: Handle) -> i32;
    }
    struct Search(Handle);
    impl Drop for Search {
        fn drop(&mut self) {
            unsafe {
                FindClose(self.0);
            }
        }
    }
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut data = StreamData {
        size: 0,
        name: [0; 296],
    };
    let raw = unsafe { FindFirstStreamW(wide.as_ptr(), 0, &mut data, 0) };
    if raw as isize == -1 {
        let error = std::io::Error::last_os_error();
        // Volumes without stream support cannot contain any named streams.
        if matches!(error.raw_os_error(), Some(38 | 50 | 87)) {
            return Ok(BTreeMap::new());
        }
        return Err(error.into());
    }
    let search = Search(raw);
    let mut result = BTreeMap::new();
    loop {
        let length = data
            .name
            .iter()
            .position(|v| *v == 0)
            .unwrap_or(data.name.len());
        let name = String::from_utf16(&data.name[..length])
            .map_err(|_| Error::new("copy", "NTFS流名称无法安全转换"))?;
        if name != "::$DATA" {
            let mut stream = path.as_os_str().to_owned();
            stream.push(&name);
            result.insert(name, store::file_hash(Path::new(&stream))?);
        }
        if unsafe { FindNextStreamW(search.0, &mut data) } == 0 {
            let error = std::io::Error::last_os_error();
            if error.raw_os_error() == Some(38) {
                break;
            }
            return Err(error.into());
        }
    }
    Ok(result)
}

#[cfg(target_os = "linux")]
pub(crate) fn stream_hashes(path: &Path) -> Result<BTreeMap<String, String>> {
    linux_attributes::hashes(path)
}

#[cfg(not(any(windows, target_os = "linux")))]
pub(crate) fn stream_hashes(_: &Path) -> Result<BTreeMap<String, String>> {
    Ok(BTreeMap::new())
}

fn verified_copy_file(path: &Path, copy: &MoveCopy) -> Result<fs::File> {
    let guard = read_guard(path)?;
    let meta = guard.metadata()?;
    if meta.len() != copy.size
        || store::file_hash(path)? != copy.sha256
        || stream_hashes(path)? != copy.streams
    {
        return Err(Error::new(
            "file_changed",
            format!("文件校验不一致，已停止移动：{}", display(path)),
        ));
    }
    Ok(guard)
}

fn remove_verified_copy(path: &Path, copy: &MoveCopy) -> Result<()> {
    // Never delete a target/recovery file which another application replaced
    // or edited while a rollback was being prepared.
    #[cfg(windows)]
    let guard = {
        use std::os::windows::fs::OpenOptionsExt;
        // DELETE access and denying sharing for writes/deletes allow verifying
        // and marking this exact handle for deletion without a pathname race.
        let file = fs::OpenOptions::new()
            .read(true)
            .access_mode(0x8000_0000 | 0x0001_0000)
            .share_mode(1)
            .open(path)?;
        if file.metadata()?.len() != copy.size
            || store::file_hash(path)? != copy.sha256
            || stream_hashes(path)? != copy.streams
        {
            return Err(Error::new(
                "file_changed",
                format!("待清理副本已被修改，予以保留：{}", display(path)),
            ));
        }
        file
    };
    #[cfg(not(windows))]
    let guard = verified_copy_file(path, copy)?;
    #[cfg(windows)]
    let permissions = guard.metadata()?.permissions();
    #[cfg(windows)]
    if permissions.readonly() {
        allow_private_copy_update(path, permissions.clone())?;
    }
    #[cfg(windows)]
    let removal = {
        use std::os::windows::io::AsRawHandle;
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn SetFileInformationByHandle(
                file: *mut std::ffi::c_void,
                class: i32,
                information: *const std::ffi::c_void,
                length: u32,
            ) -> i32;
        }
        let delete: u8 = 1;
        if unsafe {
            SetFileInformationByHandle(
                guard.as_raw_handle(),
                4,
                (&delete as *const u8).cast(),
                std::mem::size_of::<u8>() as u32,
            )
        } == 0
        {
            Err(std::io::Error::last_os_error())
        } else {
            Ok(())
        }
    };
    #[cfg(not(windows))]
    let removal = fs::remove_file(path);
    if let Err(error) = removal {
        #[cfg(windows)]
        let _ = fs::set_permissions(path, permissions);
        return Err(error.into());
    }
    drop(guard);
    Ok(())
}

fn rollback_copy_move(error: Error, path: &Path, journal: &mut MoveJournal) -> Error {
    let mut failures = Vec::new();
    // Restore source names before removing a single verified destination copy.
    // If a source cannot be restored, every copy is retained for recovery.
    for copy in journal.files.iter_mut().rev().filter(|copy| copy.hidden) {
        if let Err(problem) = move_without_replace(&copy.recovery, &copy.source) {
            failures.push(format!(
                "{} → {}：{problem}",
                display(&copy.recovery),
                display(&copy.source)
            ));
        } else {
            copy.hidden = false;
        }
    }
    // A restored path may have been edited before we re-open it. Lock and
    // verify every source, including those never hidden, before discarding any
    // destination copy. Otherwise rollback could erase the only good snapshot.
    let mut restored_guards = Vec::new();
    if failures.is_empty() {
        for copy in &journal.files {
            match verified_copy_file(&copy.source, copy) {
                Ok(guard) => restored_guards.push(guard),
                Err(problem) => failures.push(format!(
                    "源副本未能确认完整，目标副本予以保留：{}：{problem}",
                    display(&copy.source)
                )),
            }
        }
    }
    if failures.is_empty() {
        for copy in journal.files.iter_mut().rev().filter(|copy| copy.published) {
            if let Err(problem) = remove_verified_copy(&copy.target, copy) {
                failures.push(format!("{}：{problem}", display(&copy.target)));
            } else {
                copy.published = false;
            }
        }
    }
    if failures.is_empty()
        && let Err(problem) = fs::remove_file(path)
    {
        failures.push(format!("恢复记录清理失败：{problem}"));
    }
    if failures.is_empty() {
        if error.code == "cancelled" {
            error
        } else {
            Error::new(
                "rename",
                format!("目录整理未完成，已还原源文件并移除目标副本：{error}"),
            )
        }
    } else {
        journal.phase = "rollback_required".into();
        let _ = persist_move_journal(path, journal);
        Error::new(
            "rename_partial",
            format!(
                "目录整理部分完成：{error}。未能还原的路径：{}。恢复记录保留在 {}；请保留源目录和目标目录中的副本，核对后再操作。",
                failures.join("；"),
                display(path)
            ),
        )
    }
}

fn copy_move_transaction(
    root: &Path,
    moves: &[(PathBuf, PathBuf)],
    reviewed: &RenameItem,
    cancelled: &AtomicBool,
) -> Result<Vec<String>> {
    let mut copies = Vec::new();
    let mut source_guards = Vec::new();
    let mut temporary = Vec::new();
    for (source, target) in moves {
        if cancelled.load(Ordering::Relaxed) {
            return Err(Error::new("cancelled", "目录整理已取消，源文件未移动"));
        }
        if fs::symlink_metadata(source)?.file_type().is_symlink() {
            return Err(Error::new(
                "rename",
                "跨卷整理不移动符号链接，请直接选择实际音频和旁挂文件",
            ));
        }
        let guard = read_guard(source)?;
        let meta = guard.metadata()?;
        if !meta.is_file() {
            return Err(Error::new("rename", "跨卷整理只接受普通文件"));
        }
        let staged_path = sibling_temp(target);
        // Take ownership only after CopyFile's exclusive creation succeeds.
        // A collision or failed copy must never make Drop unlink someone
        // else's file. A partial copy, if retained by Windows, is named here.
        copy_without_replace(source, &staged_path).map_err(|error| {
            Error::new(
                "copy",
                format!(
                    "复制未完成，源文件未移动：{error}。若存在临时副本可核对 {}。",
                    display(&staged_path)
                ),
            )
        })?;
        let staged = Temporary(staged_path);
        sync_copy(&staged.0, &meta)?;
        let copy = MoveCopy {
            source: source.clone(),
            target: target.clone(),
            staged: staged.0.clone(),
            recovery: sibling_temp(source),
            sha256: store::file_hash(source)?,
            streams: stream_hashes(source)?,
            size: meta.len(),
            mtime: modified_stamp(&meta),
            identity: None,
            published: false,
            hidden: false,
        };
        drop(verified_copy_file(&copy.staged, &copy)?);
        temporary.push(staged);
        source_guards.push(Some(guard));
        copies.push(copy);
    }
    reviewed.verify_sources(moves)?;
    let folder = root.join("move-recovery");
    fs::create_dir_all(&folder)?;
    let journal_path = folder.join(format!("{}.json", unique_id()));
    let mut journal = MoveJournal {
        version: 1,
        kind: MoveKind::Copy,
        phase: "prepared".into(),
        history_source_key: store::path_key(&display(&moves[0].0)),
        history_target_key: store::path_key(&display(&moves[0].1)),
        files: copies,
    };
    persist_move_journal(&journal_path, &journal)?;
    let mut target_guards = Vec::new();
    let mut recovery_guards = Vec::new();
    let operation = (|| -> Result<()> {
        if cancelled.load(Ordering::Relaxed) {
            return Err(Error::new("cancelled", "目录整理已取消，源文件未移动"));
        }
        journal.phase = "publishing".into();
        persist_move_journal(&journal_path, &journal)?;
        // From here to commit/rollback cancellation is deferred to the next
        // audio file, keeping an audio file and its sidecars one transaction.
        for index in 0..journal.files.len() {
            let copy = &journal.files[index];
            move_without_replace(&copy.staged, &copy.target)?;
            journal.files[index].published = true;
            target_guards.push(verified_copy_file(
                &journal.files[index].target,
                &journal.files[index],
            )?);
            persist_move_journal(&journal_path, &journal)?;
        }
        journal.phase = "hiding_sources".into();
        persist_move_journal(&journal_path, &journal)?;
        for (index, source_guard) in source_guards.iter_mut().enumerate() {
            let copy = &journal.files[index];
            // A same-volume rename preserves the original as the rollback copy.
            let guard = source_guard
                .take()
                .ok_or_else(|| Error::new("rename", "移动文件锁已失效"))?;
            let meta = guard.metadata()?;
            same_file_state(&copy.source, &meta)?;
            drop(guard);
            move_without_replace(&copy.source, &copy.recovery)?;
            journal.files[index].hidden = true;
            recovery_guards.push(verified_copy_file(
                &journal.files[index].recovery,
                &journal.files[index],
            )?);
            persist_move_journal(&journal_path, &journal)?;
        }
        Ok(())
    })();
    if let Err(error) = operation {
        drop(target_guards);
        drop(recovery_guards);
        drop(source_guards);
        return Err(rollback_copy_move(error, &journal_path, &mut journal));
    }
    // Keep all copies locked during the SQLite update. Backups remain where
    // they were; changing history paths must not alter the undo snapshots.
    let mut commit_started = false;
    let mut target_modified = 0;
    let commit = (|| -> Result<()> {
        target_modified = modified_stamp(&target_guards[0].metadata()?);
        let mut connection = store::connect(root)?;
        let transaction = connection.transaction()?;
        transaction.execute(
            "UPDATE history SET path=?1,path_key=?2,
             fingerprint_mtime=CASE WHEN fingerprint_size=?4 AND fingerprint_sha256=?5
                AND fingerprint_mtime=?6 THEN ?7 ELSE fingerprint_mtime END
             WHERE path_key=?3",
            rusqlite::params![
                display(&moves[0].1),
                journal.history_target_key,
                journal.history_source_key,
                journal.files[0].size,
                journal.files[0].sha256,
                journal.files[0].mtime,
                target_modified,
            ],
        )?;
        commit_started = true;
        transaction.commit()?;
        Ok(())
    })();
    if let Err(error) = commit {
        if !commit_started {
            drop(target_guards);
            drop(recovery_guards);
            drop(source_guards);
            return Err(rollback_copy_move(error, &journal_path, &mut journal));
        }
        journal.phase = "history_commit_uncertain".into();
        let _ = persist_move_journal(&journal_path, &journal);
        return Err(Error::new(
            "rename_partial",
            format!(
                "目标副本已校验，但历史事务未能确认：{error}。原件保留在恢复记录 {} 所列recovery路径；目标文件也已保留，请核对后再操作。",
                display(&journal_path)
            ),
        ));
    }
    journal.phase = "history_committed".into();
    let mut warnings = Vec::new();
    // Do not delete the originals until the committed state is durable in the
    // recovery ledger as well. A failed ledger update leaves all copies intact.
    if let Err(error) = persist_move_journal(&journal_path, &journal) {
        warnings.push(format!(
            "跨卷移动已完成；恢复记录更新失败，源恢复副本已保留：{error}。记录：{}",
            display(&journal_path)
        ));
        return Ok(warnings);
    }
    drop(recovery_guards);
    for copy in &journal.files {
        if let Err(error) = remove_verified_copy(&copy.recovery, copy) {
            warnings.push(format!(
                "文件已移动，但源恢复副本清理失败：{}：{error}",
                display(&copy.recovery)
            ));
        }
    }
    if warnings.is_empty()
        && let Err(error) = fs::remove_file(&journal_path)
    {
        warnings.push(format!(
            "文件已移动，但恢复记录清理失败：{}：{error}",
            display(&journal_path)
        ));
    }
    if !warnings.is_empty() {
        journal.phase = "cleanup_pending".into();
        let _ = persist_move_journal(&journal_path, &journal);
    }
    if target_modified != journal.files[0].mtime {
        warnings.push("目标磁盘的修改时间精度与源磁盘不同，已按目标文件更新撤销指纹。".into());
    }
    Ok(warnings)
}

#[cfg(windows)]
#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct WindowsFileTime {
    low: u32,
    high: u32,
}

// One ABI declaration is shared with the recycle safety checks. Keep the exact
// BY_HANDLE_FILE_INFORMATION layout instead of defining competing FFI types.
#[cfg(windows)]
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct WindowsFileInformation {
    pub(crate) attributes: u32,
    pub(crate) created: WindowsFileTime,
    pub(crate) accessed: WindowsFileTime,
    pub(crate) modified: WindowsFileTime,
    pub(crate) volume: u32,
    pub(crate) size_high: u32,
    pub(crate) size_low: u32,
    pub(crate) links: u32,
    pub(crate) index_high: u32,
    pub(crate) index_low: u32,
}

#[cfg(windows)]
pub(crate) fn windows_file_information(file: &fs::File) -> Result<WindowsFileInformation> {
    use std::os::windows::io::AsRawHandle;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetFileInformationByHandle(
            file: *mut std::ffi::c_void,
            information: *mut WindowsFileInformation,
        ) -> i32;
    }
    let mut information = WindowsFileInformation::default();
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut information) } == 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(information)
}

// Lightweight identity for long-lived list selections. The approved preview still
// uses a complete content digest so it also detects changes with restored times.
pub(crate) fn edit_revision(file: &fs::File, meta: &fs::Metadata) -> Result<String> {
    Ok(format!(
        "{}-{}-{}",
        file_identity(file)?,
        meta.len(),
        modified_stamp(meta)
    ))
}

pub(crate) fn preview_version(path: &Path) -> Result<String> {
    let file = read_guard(path)?;
    let metadata = file.metadata()?;
    let version = version_for_file(&file, &metadata)?;
    same_file_state(path, &metadata)?;
    Ok(version)
}

fn version_for_file(file: &fs::File, metadata: &fs::Metadata) -> Result<String> {
    use sha2::{Digest, Sha256};
    use std::io::{Seek, SeekFrom};
    if !metadata.is_file() {
        return Err(Error::new("argument", "请选择普通文件"));
    }
    let mut reader = file;
    let pos = reader.stream_position()?;
    reader.rewind()?;
    let mut hash = Sha256::new();
    let copied = std::io::copy(&mut reader, &mut hash);
    reader.seek(SeekFrom::Start(pos))?;
    if copied? != metadata.len() {
        return Err(Error::new("file_changed", "文件在读取时已改变"));
    }
    Ok(format!(
        "{}-{}-{}-{:x}",
        file_identity(file)?,
        metadata.len(),
        modified_stamp(metadata),
        hash.finalize()
    ))
}

pub(crate) fn file_identity(file: &fs::File) -> Result<String> {
    #[cfg(windows)]
    {
        let information = windows_file_information(file)?;
        Ok(format!(
            "{:08x}-{:08x}{:08x}",
            information.volume, information.index_high, information.index_low
        ))
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let metadata = file.metadata()?;
        Ok(format!("{}-{}", metadata.dev(), metadata.ino()))
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = file;
        Err(Error::new("rename", "当前平台无法安全识别待移动文件"))
    }
}

fn prepare_rename_journal(
    moves: &[(PathBuf, PathBuf)],
) -> Result<(MoveJournal, Vec<Option<fs::File>>)> {
    let mut files = Vec::new();
    let mut guards = Vec::new();
    for (source, target) in moves {
        let guard = read_guard(source)?;
        let metadata = guard.metadata()?;
        if !metadata.is_file() {
            return Err(Error::new("rename", "只能移动普通文件及其关联文件"));
        }
        files.push(MoveCopy {
            source: source.clone(),
            target: target.clone(),
            staged: PathBuf::new(),
            recovery: PathBuf::new(),
            sha256: String::new(),
            streams: BTreeMap::new(),
            size: metadata.len(),
            mtime: modified_stamp(&metadata),
            identity: Some(file_identity(&guard)?),
            published: false,
            hidden: false,
        });
        guards.push(Some(guard));
    }
    Ok((
        MoveJournal {
            version: 1,
            kind: MoveKind::Rename,
            phase: "prepared".into(),
            history_source_key: store::path_key(&display(&moves[0].0)),
            history_target_key: store::path_key(&display(&moves[0].1)),
            files,
        },
        guards,
    ))
}

fn verified_rename_file(path: &Path, snapshot: &MoveCopy) -> Result<fs::File> {
    let guard = read_guard(path)?;
    let metadata = guard.metadata()?;
    if snapshot.identity.as_deref() != Some(file_identity(&guard)?.as_str())
        || metadata.len() != snapshot.size
        || modified_stamp(&metadata) != snapshot.mtime
    {
        return Err(Error::new(
            "file_changed",
            format!(
                "待移动文件已被替换或修改，已停止自动处理：{}",
                display(path)
            ),
        ));
    }
    Ok(guard)
}

/// Every same-volume audio/sidecar move has a durable plan before its first
/// rename. The ledger deliberately protects both names even if a crash happens
/// between MoveFileEx and persisting its completed flag. No startup auto-delete
/// or speculative rollback is performed.
#[cfg(test)]
fn rename_transaction(root: &Path, moves: &[(PathBuf, PathBuf)]) -> Result<Vec<String>> {
    rename_transaction_with_history(root, moves, RenameHistory::None)
}

enum RenameHistory<'a> {
    #[cfg(test)]
    None,
    Record(&'a str, &'a RenameItem),
    Organize(&'a RenameItem),
    Undo {
        item_id: i64,
        snapshots: &'a [MoveCopy],
    },
}

fn verify_rename_undo(moves: &[MoveCopy], snapshots: &[MoveCopy]) -> Result<()> {
    if moves.len() != snapshots.len() {
        return Err(Error::new("invalid_operation", "改名恢复清单不完整"));
    }
    for (copy, original) in moves.iter().zip(snapshots) {
        let metadata = fs::symlink_metadata(&copy.source)?;
        if metadata.permissions().readonly() {
            return Err(Error::new(
                "readonly",
                format!("文件是只读的：{}", display(&copy.source)),
            ));
        }
        if !metadata.file_type().is_file()
            || copy.source != original.target
            || copy.target != original.source
            || copy.identity != original.identity
            || copy.size != original.size
            || copy.mtime != original.mtime
            || store::file_hash(&copy.source)? != original.sha256
            || stream_hashes(&copy.source)? != original.streams
        {
            return Err(Error::new(
                "file_changed",
                format!("文件在改名后已被替换或修改：{}", display(&copy.source)),
            ));
        }
        if store::normalized_key(&copy.source) != store::normalized_key(&copy.target) {
            match copy.target.symlink_metadata() {
                Ok(_) => {
                    return Err(Error::new(
                        "exists",
                        format!("原路径已被占用：{}", display(&copy.target)),
                    ));
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.into()),
            }
        }
    }
    Ok(())
}

fn rename_transaction_with_history(
    root: &Path,
    moves: &[(PathBuf, PathBuf)],
    history: RenameHistory<'_>,
) -> Result<Vec<String>> {
    let (mut journal, mut source_guards) = prepare_rename_journal(moves)?;
    let snapshot = match &history {
        #[cfg(test)]
        RenameHistory::None => None,
        RenameHistory::Organize(item) => {
            item.verify_sources(moves)?;
            None
        }
        RenameHistory::Record(_, item) => {
            item.verify_sources(moves)?;
            for copy in &mut journal.files {
                let metadata = fs::symlink_metadata(&copy.source)?;
                if !metadata.file_type().is_file() {
                    return Err(Error::new("rename", "批量改名只支持可安全恢复的普通文件"));
                }
                if metadata.permissions().readonly() {
                    return Err(Error::new(
                        "readonly",
                        format!("文件是只读的：{}", display(&copy.source)),
                    ));
                }
                copy.sha256 = store::file_hash(&copy.source)?;
                copy.streams = stream_hashes(&copy.source)?;
            }
            Some(serde_json::to_string(&journal.files)?)
        }
        RenameHistory::Undo { snapshots, .. } => {
            verify_rename_undo(&journal.files, snapshots)?;
            None
        }
    };
    let directory = root.join("move-recovery");
    fs::create_dir_all(&directory)?;
    let journal_path = directory.join(format!("{}.json", unique_id()));
    persist_move_journal(&journal_path, &journal)?;
    let mut target_guards = Vec::new();
    let mut commit_started = false;
    let operation = (|| -> Result<()> {
        let mut connection = store::connect(root)?;
        let transaction = connection.transaction()?;
        transaction.execute(
            "UPDATE history SET path=?1,path_key=?2 WHERE path_key=?3",
            rusqlite::params![
                display(&moves[0].1),
                journal.history_target_key,
                journal.history_source_key
            ],
        )?;
        match history {
            #[cfg(test)]
            RenameHistory::None => {}
            RenameHistory::Organize(_) => {}
            RenameHistory::Record(operation_id, _) => store::record_batch_rename(
                &transaction,
                operation_id,
                &display(&moves[0].1),
                snapshot.as_deref().expect("recorded rename snapshot"),
            )?,
            RenameHistory::Undo { item_id, .. } => {
                store::finish_batch_rename(&transaction, item_id)?;
            }
        }
        journal.phase = "renaming".into();
        persist_move_journal(&journal_path, &journal)?;
        for (index, source_guard) in source_guards.iter_mut().enumerate() {
            let copy = &journal.files[index];
            // Deny concurrent writers until this exact source is renamed.
            let guard = source_guard
                .take()
                .ok_or_else(|| Error::new("rename", "移动文件锁已失效"))?;
            same_file_state(&copy.source, &guard.metadata()?)?;
            drop(guard);
            move_without_replace(&copy.source, &copy.target)?;
            journal.files[index].published = true;
            target_guards.push(verified_rename_file(
                &journal.files[index].target,
                &journal.files[index],
            )?);
            persist_move_journal(&journal_path, &journal)?;
        }
        journal.phase = "history_committing".into();
        persist_move_journal(&journal_path, &journal)?;
        commit_started = true;
        transaction.commit()?;
        Ok(())
    })();
    if let Err(error) = operation {
        drop(target_guards);
        drop(source_guards);
        if commit_started {
            journal.phase = "history_commit_uncertain".into();
            let _ = persist_move_journal(&journal_path, &journal);
            return Err(Error::new(
                "rename_partial",
                format!(
                    "文件已移动，但历史事务未能确认：{error}。已保留文件与恢复记录 {}，请核对实际位置后再操作。",
                    display(&journal_path)
                ),
            ));
        }
        return Err(rollback_rename(error, &journal_path, &mut journal));
    }
    journal.phase = "history_committed".into();
    let mut warnings = Vec::new();
    if let Err(error) = persist_move_journal(&journal_path, &journal) {
        warnings.push(format!(
            "文件与历史已移动，但恢复记录更新失败，请保留并核对 {}：{error}",
            display(&journal_path)
        ));
    } else if let Err(error) = fs::remove_file(&journal_path) {
        warnings.push(format!(
            "文件与历史已移动，但恢复记录清理失败 {}：{error}",
            display(&journal_path)
        ));
    }
    Ok(warnings)
}

fn rollback_rename(error: Error, journal_path: &Path, journal: &mut MoveJournal) -> Error {
    let mut failures = Vec::new();
    for copy in journal.files.iter_mut().rev().filter(|copy| copy.published) {
        let restored = (|| -> Result<()> {
            let guard = verified_rename_file(&copy.target, copy)?;
            drop(guard);
            // This is a no-replace rename. A recreated source path or externally
            // replaced target is retained, never overwritten or deleted.
            move_without_replace(&copy.target, &copy.source)
        })();
        match restored {
            Ok(()) => copy.published = false,
            Err(problem) => failures.push(format!(
                "{} → {}：{problem}",
                display(&copy.target),
                display(&copy.source)
            )),
        }
    }
    if failures.is_empty()
        && let Err(problem) = fs::remove_file(journal_path)
    {
        failures.push(format!("恢复记录清理失败：{problem}"));
    }
    if failures.is_empty() {
        // Preserve cross_volume only when nothing moved and no ledger remains,
        // allowing the caller to start the verified cross-volume transaction.
        if error.code == "cross_volume" {
            error
        } else {
            Error::new("rename", format!("重命名未完成，已还原移动的文件：{error}"))
        }
    } else {
        journal.phase = "rollback_required".into();
        let _ = persist_move_journal(journal_path, journal);
        Error::new(
            "rename_partial",
            format!(
                "重命名部分完成：{error}；以下路径未能还原：{}。恢复记录 {} 已保留，请保留全部文件并核对后再操作。",
                failures.join("；"),
                display(journal_path)
            ),
        )
    }
}

#[cfg(test)]
mod safety_regression_tests {
    use super::*;

    fn audio_with_picture(picture: Picture) -> AudioFile {
        AudioFile {
            path: String::new(),
            format: "WAV".into(),
            duration_ms: 1000,
            bitrate: 128,
            sample_rate: 8000,
            channels: 1,
            bits_per_sample: 16,
            tag_formats: vec![],
            tag_layers: BTreeMap::new(),
            tags: BTreeMap::new(),
            pictures: vec![picture],
        }
    }

    #[test]
    fn submitted_cover_metadata_is_verified_and_mp4_limitations_are_explicit() {
        let expected = Picture {
            mime_type: "image/png".into(),
            picture_type: 4,
            description: "Back cover".into(),
            data: vec![1, 2, 3],
        };
        let original = audio_with_picture(expected.clone());
        let options = SaveOptions {
            paths: vec![],
            updates: BTreeMap::new(),
            pictures: Some(vec![expected.clone()]),
            intent: Default::default(),
            clear: false,
            id3v2_version: None,
            keep_modified_time: None,
        };
        for changed in ["type", "description", "mime"] {
            let mut after = original.clone();
            match changed {
                "type" => after.pictures[0].picture_type = 0,
                "description" => after.pictures[0].description.clear(),
                _ => after.pictures[0].mime_type = "image/jpeg".into(),
            }
            assert_eq!(
                verify_write(&original, &after, &options).unwrap_err().code,
                "verification"
            );
        }
        let mut warnings = Vec::new();
        let normalized =
            normalize_picture_metadata("M4A", options.pictures, &mut warnings).unwrap();
        assert_eq!(normalized[0].picture_type, 0);
        assert!(normalized[0].description.is_empty());
        assert_eq!(normalized[0].data, expected.data);
        assert!(
            warnings
                .iter()
                .any(|warning| warning.contains("不支持保存封面类型和描述"))
        );
        let mut warnings = Vec::new();
        let unchanged =
            normalize_picture_metadata("FLAC", Some(vec![expected.clone()]), &mut warnings)
                .unwrap();
        assert_eq!(unchanged[0].picture_type, expected.picture_type);
        assert_eq!(unchanged[0].description, expected.description);
        assert!(warnings.is_empty());
    }

    fn record_path(root: &Path, path: &Path) -> i64 {
        let connection = store::connect(root).unwrap();
        connection.execute("INSERT INTO history(path,path_key,created_at,tags) VALUES(?1,?2,'2026-11-01T00:00:00Z','{}')",
            rusqlite::params![display(path), store::path_key(&display(path))]).unwrap();
        connection.last_insert_rowid()
    }

    fn history_path(root: &Path, id: i64) -> String {
        store::connect(root)
            .unwrap()
            .query_row("SELECT path FROM history WHERE id=?1", [id], |row| {
                row.get(0)
            })
            .unwrap()
    }

    fn protect_test_paths(root: &Path, paths: &[PathBuf]) -> MoveJournal {
        let moves: Vec<_> = paths
            .iter()
            .enumerate()
            .map(|(index, path)| (path.clone(), root.join(format!("moved-{index}.fixture"))))
            .collect();
        let (mut journal, guards) = prepare_rename_journal(&moves).unwrap();
        drop(guards);
        journal.phase = "renaming".into();
        fs::create_dir_all(root.join("move-recovery")).unwrap();
        persist_move_journal(&root.join("move-recovery/export-protection.json"), &journal).unwrap();
        journal
    }

    fn png_picture() -> Picture {
        let mut bytes = std::io::Cursor::new(Vec::new());
        image::DynamicImage::new_rgb8(2, 2)
            .write_to(&mut bytes, image::ImageFormat::Png)
            .unwrap();
        Picture {
            mime_type: "image/png".into(),
            picture_type: 3,
            description: String::new(),
            data: bytes.into_inner(),
        }
    }

    #[test]
    fn direct_lyric_and_cover_exports_cannot_recreate_protected_moved_names() {
        let root = root();
        let lyrics = root.join("protected.lrc");
        let cover = root.join("protected.png");
        fs::write(&lyrics, b"original lyrics").unwrap();
        fs::write(&cover, b"original cover").unwrap();
        let journal = protect_test_paths(&root, &[lyrics.clone(), cover.clone()]);
        move_without_replace(&lyrics, &journal.files[0].target).unwrap();
        move_without_replace(&cover, &journal.files[1].target).unwrap();
        fs::create_dir_all(root.join("alias")).unwrap();
        let app = crate::Application::new(Some(root.clone())).unwrap();
        let picture = png_picture();
        for (command, args) in [
            ("lyrics_export", json!({"path":lyrics,"text":"overwrite"})),
            ("cover_export", json!({"path":cover,"picture":picture})),
            (
                "lyrics_export",
                json!({"path":root.join("alias/../protected.lrc"),"text":"alias overwrite"}),
            ),
            (
                "cover_export",
                json!({"path":root.join("alias/../protected.png"),"picture":picture}),
            ),
        ] {
            let response: Value = serde_json::from_str(
                &app.execute_json(&json!({"command":command,"args":args}).to_string()),
            )
            .unwrap();
            assert_eq!(response["error"]["code"], "replace_partial", "{response}");
        }
        assert!(!lyrics.exists());
        assert!(!cover.exists());
        assert_eq!(
            fs::read(&journal.files[0].target).unwrap(),
            b"original lyrics"
        );
        assert_eq!(
            fs::read(&journal.files[1].target).unwrap(),
            b"original cover"
        );
    }

    pub(super) fn test_wav(path: &Path) {
        let mut bytes = b"RIFF".to_vec();
        bytes.extend(36u32.to_le_bytes());
        bytes.extend(b"WAVEfmt ");
        bytes.extend(16u32.to_le_bytes());
        bytes.extend(1u16.to_le_bytes());
        bytes.extend(1u16.to_le_bytes());
        bytes.extend(8000u32.to_le_bytes());
        bytes.extend(16000u32.to_le_bytes());
        bytes.extend(2u16.to_le_bytes());
        bytes.extend(16u16.to_le_bytes());
        bytes.extend(b"data");
        bytes.extend(0u32.to_le_bytes());
        fs::write(path, bytes).unwrap();
    }

    #[test]
    #[ignore = "Requires the built native TagLib bridge"]
    fn batch_rename_undo_restores_safe_files_and_their_original_sidecars() {
        let root = root();
        fs::create_dir_all(root.join("cache")).unwrap();
        let files = ["first", "second"].map(|stem| root.join(stem).with_extension("wav"));
        let targets = ["new_first", "new_second"].map(|stem| root.join(stem).with_extension("wav"));
        let items: Vec<RenameItem> = files
            .iter()
            .zip(&targets)
            .enumerate()
            .map(|(index, (source, target))| {
                test_wav(source);
                let mut bytes = fs::read(source).unwrap();
                bytes[24..28].copy_from_slice(&(8000 + index as u32).to_le_bytes());
                fs::write(source, bytes).unwrap();
                fs::write(source.with_extension("lrc"), [index as u8]).unwrap();
                RenameItem::fixture(source, target)
            })
            .collect();
        let original = files.each_ref().map(|f| fs::read(f).unwrap());
        let cancelled = AtomicBool::new(false);
        let result = rename_apply(&root, &items, &cancelled).unwrap();
        let id = result["operation_id"].as_str().unwrap();
        assert_eq!(result["succeeded"].as_array().unwrap().len(), 2, "{result}");
        assert_eq!(
            batch_operations(&root).unwrap()["operations"][0]["items"],
            2
        );

        fs::write(files[0].with_extension("lrc"), b"external sidecar").unwrap();
        cancelled.store(true, Ordering::Relaxed);
        let stopped = undo_batch(&root, id, &cancelled).unwrap();
        assert_eq!(stopped["remaining"], 2, "{stopped}");
        assert_eq!(stopped["cancelled"], true, "{stopped}");
        cancelled.store(false, Ordering::Relaxed);
        let restored = undo_batch(&root, id, &cancelled).unwrap();
        assert_eq!(
            restored["succeeded"].as_array().unwrap().len(),
            1,
            "{restored}"
        );
        assert_eq!(restored["failed"][0]["code"], "exists", "{restored}");
        assert_eq!(
            fs::read(files[0].with_extension("lrc")).unwrap(),
            b"external sidecar"
        );
        assert_eq!(fs::read(&targets[0]).unwrap(), original[0]);
        assert_eq!(fs::read(&files[1]).unwrap(), original[1]);
        assert_eq!(fs::read(files[1].with_extension("lrc")).unwrap(), [1]);
        let repeated = undo_batch(&root, id, &cancelled).unwrap();
        assert_eq!(
            repeated["skipped"][0]["path"],
            display(&targets[1]),
            "{repeated}"
        );
        assert_eq!(repeated["succeeded"], json!([]), "{repeated}");
    }

    #[test]
    #[ignore = "Requires the built native TagLib bridge"]
    fn batch_tag_undo_does_not_cross_an_unrelated_edit() {
        let root = root();
        let _app = crate::Application::new(Some(root.clone())).unwrap();
        let files = ["first", "second"].map(|stem| root.join(stem).with_extension("wav"));
        for file in &files {
            test_wav(file);
        }
        let cancelled = AtomicBool::new(false);
        let options = SaveOptions {
            paths: files.iter().map(|file| display(file)).collect(),
            updates: BTreeMap::from([("TITLE".into(), Some(vec!["batch".into()]))]),
            pictures: None,
            intent: Default::default(),
            clear: false,
            id3v2_version: None,
            keep_modified_time: None,
        };
        let operation = save(&root, options.clone(), &cancelled).unwrap();
        let later = SaveOptions {
            paths: vec![display(&files[0])],
            updates: BTreeMap::from([("TITLE".into(), Some(vec!["later".into()]))]),
            ..options
        };
        let later_result = save(&root, later, &cancelled).unwrap();
        assert_eq!(
            later_result["succeeded"][0]["tag_saved"], true,
            "{later_result}"
        );
        let id = operation["operation_id"].as_str().unwrap();
        let restored = undo_batch(&root, id, &cancelled).unwrap();
        assert_eq!(
            restored["succeeded"].as_array().unwrap().len(),
            1,
            "{restored}"
        );
        assert_eq!(
            restored["failed"][0]["code"], "history_conflict",
            "{restored}"
        );
        assert_eq!(read(&files[0]).unwrap().tags["TITLE"], ["later"]);
        assert!(!read(&files[1]).unwrap().tags.contains_key("TITLE"));
    }

    #[test]
    #[ignore = "Requires the built native TagLib bridge"]
    fn rename_preview_numbers_collisions_involving_sidecars() {
        let root = root();
        let files = ["first", "second"].map(|stem| root.join(stem).with_extension("wav"));
        for file in &files {
            test_wav(file);
            fs::write(file.with_extension("lrc"), b"lyrics").unwrap();
        }
        fs::write(root.join("named.lrc"), b"existing").unwrap();
        let cancelled = AtomicBool::new(false);
        let paths: Vec<_> = files.iter().map(|p| display(p)).collect();
        let numbered =
            rename_preview_with_options(&paths, "named", true, true, "; ", &cancelled).unwrap();
        assert_eq!(numbered[0]["to"], display(&root.join("named (2).wav")));
        assert_eq!(numbered[1]["to"], display(&root.join("named (3).wav")));
        let skipped =
            rename_preview_with_options(&paths, "named", false, true, "; ", &cancelled).unwrap();
        assert_eq!(skipped[0]["to"], display(&root.join("named.wav")));
        assert_eq!(skipped[1]["to"], display(&root.join("named (2).wav")));
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "Requires the built native TagLib bridge"]
    fn linux_temp_and_rename_preserve_existing_destinations() {
        let root = root();
        let source = root.join("Music.wav");
        let other = root.join("music.wav");
        test_wav(&source);
        let original = fs::read(&source).unwrap();
        fs::write(&other, b"track 2").unwrap();
        assert!(Temporary::copy(&source, other.clone()).is_err());
        assert!(move_without_replace(&source, &other).is_err());
        assert_eq!(fs::read(&other).unwrap(), b"track 2");
        let first = record_path(&root, &source);
        let second = record_path(&root, &other);
        let target = root.join(r"Live: Artist\Title.wav");
        let result = rename_apply(
            &root,
            &[RenameItem::fixture(&source, &target)],
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(result["failed"], json!([]), "{result}");
        assert_eq!(fs::read(&target).unwrap(), original);
        assert_eq!(history_path(&root, first), display(&target));
        assert_eq!(history_path(&root, second), display(&other));
        assert_ne!(
            store::path_key(&display(&target)),
            store::path_key(&display(&root.join("Live: Artist/Title.wav")))
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "Requires the built native TagLib bridge"]
    fn linux_case_sensitive_scan_save_and_undo_long_names() {
        use std::os::unix::fs::PermissionsExt;
        let root = root();
        let music = root.join("音乐");
        fs::create_dir(&music).unwrap();
        let stem = "曲".repeat(82);
        let paths = ["A", "a"].map(|prefix| music.join(format!("{prefix}{stem}.wav")));
        for path in &paths {
            test_wav(path);
            fs::set_permissions(path, fs::Permissions::from_mode(0o640)).unwrap();
        }
        let cancelled = AtomicBool::new(false);
        let scanned = scan(&[display(&music)], false, &cancelled).unwrap();
        assert_eq!(scanned["files"].as_array().unwrap().len(), 2, "{scanned}");
        let options = SaveOptions {
            paths: paths.iter().map(|path| display(path)).collect(),
            updates: BTreeMap::from([("TITLE".into(), Some(vec!["新标题".into()]))]),
            pictures: None,
            intent: Default::default(),
            clear: false,
            id3v2_version: None,
            keep_modified_time: None,
        };
        let result = save(&root, options, &cancelled).unwrap();
        for index in 0..2 {
            assert_eq!(result["succeeded"][index]["tag_saved"], true, "{result}");
        }
        undo(&root, &paths[0]).unwrap();
        assert!(!read(&paths[0]).unwrap().tags.contains_key("TITLE"));
        assert_eq!(read(&paths[1]).unwrap().tags["TITLE"], ["新标题"]);
        for path in paths {
            assert_eq!(
                fs::metadata(path).unwrap().permissions().mode() & 0o777,
                0o640
            );
        }
    }

    #[test]
    #[ignore = "Requires the built native TagLib bridge"]
    fn online_and_custom_sidecars_preserve_pending_move_files() {
        let root = root();
        let file = root.join("unrelated.wav");
        test_wav(&file);
        let lyrics = file.with_extension("lrc");
        let cover = file.with_extension("png");
        let custom = root.join("custom-output.lrc");
        for target in [&lyrics, &cover, &custom] {
            fs::write(target, b"protected recovery content").unwrap();
        }
        protect_test_paths(&root, &[lyrics.clone(), cover.clone(), custom.clone()]);
        let app = crate::Application::new(Some(root.clone())).unwrap();
        let exports = vec![
            crate::online_application::OnlineExport {
                field: "LYRICS".into(),
                text: Some("replacement".into()),
                picture: None,
                overwrite: true,
            },
            crate::online_application::OnlineExport {
                field: "COVER".into(),
                text: None,
                picture: Some(png_picture()),
                overwrite: true,
            },
        ];
        let mut options = SaveOptions {
            paths: vec![display(&file)],
            updates: BTreeMap::new(),
            pictures: None,
            intent: Default::default(),
            clear: false,
            id3v2_version: None,
            keep_modified_time: None,
        };
        let before = store::file_hash(&file).unwrap();
        let result = save_with_field_policy(
            &root,
            options.clone(),
            &AtomicBool::new(false),
            &[],
            false,
            Some(&exports),
        )
        .unwrap();
        assert_eq!(result["uncertain"].as_array().unwrap().len(), 1, "{result}");
        assert_eq!(store::file_hash(&file).unwrap(), before);
        options
            .updates
            .insert("TITLE".into(), Some(vec!["Audio tags can save".into()]));
        let result = save_with_field_policy(
            &root,
            options.clone(),
            &AtomicBool::new(false),
            &[],
            false,
            Some(&exports),
        )
        .unwrap();
        // A pending move is more serious than a normal export failure.
        // Keep the audio receipt and both sidecar diagnostics, never auto-retry.
        assert_eq!(result["succeeded"], json!([]));
        let pending = &result["uncertain"][0];
        assert_eq!(pending["tag_saved"], true, "{result}");
        assert_eq!(pending["code"], "replace_partial");
        assert_eq!(pending["exports"].as_array().unwrap().len(), 2);
        assert!(
            pending["exports"]
                .as_array()
                .unwrap()
                .iter()
                .all(|e| e["status"] == "uncertain")
        );
        assert!(pending["retry"].is_null());
        assert_eq!(read(&file).unwrap().tags["TITLE"], ["Audio tags can save"]);
        let settings: Value = serde_json::from_str(&app.execute_json(&json!({"command":"settings_save","args":{"settings":{"save_sidecar_lyrics":true,"lyrics_directory":display(&root),"lyrics_filename_pattern":"custom-output"}}}).to_string())).unwrap();
        assert_eq!(settings["ok"], true, "{settings}");
        options.updates =
            BTreeMap::from([("LYRICS".into(), Some(vec!["[00:01]New tag lyrics".into()]))]);
        let result = save(&root, options, &AtomicBool::new(false)).unwrap();
        assert_eq!(result["uncertain"][0]["tag_saved"], true, "{result}");
        assert_eq!(result["uncertain"][0]["exports"][0]["status"], "uncertain");
        assert_eq!(result["uncertain"][0]["exports"][0]["automatic"], true);
        assert!(
            result["uncertain"][0]["warnings"]
                .as_array()
                .unwrap()
                .iter()
                .any(|value| value
                    .as_str()
                    .is_some_and(|value| value.contains("未写入") && value.contains("恢复记录"))),
            "{result}"
        );
        for target in [lyrics, cover, custom] {
            assert_eq!(fs::read(target).unwrap(), b"protected recovery content");
        }
    }

    #[test]
    #[ignore = "Requires the built native TagLib bridge"]
    fn same_volume_rename_moves_all_export_formats_and_commits_history() {
        let root = root();
        let source = root.join("before.wav");
        let target = root.join("after.wav");
        test_wav(&source);
        let original = fs::read(&source).unwrap();
        for extension in sidecar_extensions() {
            fs::write(source.with_extension(extension), extension).unwrap();
        }
        let id = record_path(&root, &source);
        let result = rename_apply(
            &root,
            &[RenameItem::fixture(&source, &target)],
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(result["failed"], json!([]));
        assert_eq!(result["uncertain"], json!([]));
        assert!(!source.exists());
        assert_eq!(fs::read(&target).unwrap(), original);
        for extension in sidecar_extensions() {
            assert!(!source.with_extension(extension).exists());
            assert_eq!(
                fs::read_to_string(target.with_extension(extension)).unwrap(),
                extension
            );
        }
        assert_eq!(history_path(&root, id), display(&target));
        assert_eq!(pending_moves(&root).unwrap(), json!([]));
    }

    #[test]
    fn interrupted_same_volume_rename_is_visible_without_completed_flag() {
        let root = root();
        let source = root.join("before.wav");
        let target = root.join("after.wav");
        fs::write(&source, b"audio").unwrap();
        fs::write(source.with_extension("webp"), b"cover").unwrap();
        let id = record_path(&root, &source);
        let moves = vec![
            (source.clone(), target.clone()),
            (source.with_extension("webp"), target.with_extension("webp")),
        ];
        let (mut journal, mut guards) = prepare_rename_journal(&moves).unwrap();
        journal.phase = "renaming".into();
        let directory = root.join("move-recovery");
        fs::create_dir_all(&directory).unwrap();
        let ledger = directory.join("interrupted.json");
        persist_move_journal(&ledger, &journal).unwrap();
        drop(guards[0].take());
        move_without_replace(&source, &target).unwrap();
        drop(guards);
        // Simulate a process exit before the post-rename flag was persisted.
        drop(journal);
        let pending = pending_moves(&root).unwrap();
        assert_eq!(pending[0]["kind"], "rename");
        assert_eq!(pending[0]["files"][0]["published"], false);
        assert!(pending[0]["files"][0]["identity"].as_str().is_some());
        for (from, to) in &moves {
            assert_eq!(
                ensure_no_pending_move(&root, from).unwrap_err().code,
                "replace_partial"
            );
            assert_eq!(
                ensure_no_pending_move(&root, to).unwrap_err().code,
                "replace_partial"
            );
        }
        assert_eq!(history_path(&root, id), display(&source));
        assert_eq!(fs::read(&target).unwrap(), b"audio");
        assert_eq!(fs::read(source.with_extension("webp")).unwrap(), b"cover");
    }

    #[test]
    fn failed_sidecar_move_rolls_back_audio_and_history_without_deleting_collision() {
        let root = root();
        let source = root.join("before.wav");
        let target = root.join("after.wav");
        let side = source.with_extension("gif");
        let collision = target.with_extension("gif");
        fs::write(&source, b"audio").unwrap();
        fs::write(&side, b"cover").unwrap();
        fs::write(&collision, b"external cover").unwrap();
        let id = record_path(&root, &source);
        let error = rename_transaction(
            &root,
            &[
                (source.clone(), target.clone()),
                (side.clone(), collision.clone()),
            ],
        )
        .unwrap_err();
        assert_eq!(error.code, "rename");
        assert_eq!(fs::read(&source).unwrap(), b"audio");
        assert_eq!(fs::read(&side).unwrap(), b"cover");
        assert_eq!(fs::read(&collision).unwrap(), b"external cover");
        assert!(!target.exists());
        assert_eq!(history_path(&root, id), display(&source));
        assert_eq!(pending_moves(&root).unwrap(), json!([]));
    }

    #[test]
    fn rename_rollback_preserves_recreated_source_and_leaves_protective_ledger() {
        let root = root();
        let source = root.join("before.wav");
        let target = root.join("after.wav");
        fs::write(&source, b"original audio").unwrap();
        let (mut journal, guards) =
            prepare_rename_journal(&[(source.clone(), target.clone())]).unwrap();
        drop(guards);
        let directory = root.join("move-recovery");
        fs::create_dir_all(&directory).unwrap();
        let ledger = directory.join("rollback.json");
        persist_move_journal(&ledger, &journal).unwrap();
        move_without_replace(&source, &target).unwrap();
        journal.files[0].published = true;
        fs::write(&source, b"external new audio").unwrap();
        let error = rollback_rename(
            Error::new("rename", "forced sidecar failure"),
            &ledger,
            &mut journal,
        );
        assert_eq!(error.code, "rename_partial");
        assert_eq!(fs::read(&source).unwrap(), b"external new audio");
        assert_eq!(fs::read(&target).unwrap(), b"original audio");
        assert_eq!(
            pending_moves(&root).unwrap()[0]["phase"],
            "rollback_required"
        );
        assert!(ensure_no_pending_move(&root, &source).is_err());
        assert!(ensure_no_pending_move(&root, &target).is_err());
    }

    #[test]
    fn rename_rollback_does_not_move_an_externally_replaced_target() {
        let root = root();
        let source = root.join("before.wav");
        let target = root.join("after.wav");
        let retained = root.join("externally-retained-original.wav");
        fs::write(&source, b"original audio").unwrap();
        let (mut journal, guards) =
            prepare_rename_journal(&[(source.clone(), target.clone())]).unwrap();
        drop(guards);
        let directory = root.join("move-recovery");
        fs::create_dir_all(&directory).unwrap();
        let ledger = directory.join("replaced-target.json");
        persist_move_journal(&ledger, &journal).unwrap();
        move_without_replace(&source, &target).unwrap();
        journal.files[0].published = true;
        move_without_replace(&target, &retained).unwrap();
        fs::write(&target, b"external audio").unwrap();
        let error = rollback_rename(
            Error::new("rename", "forced failure"),
            &ledger,
            &mut journal,
        );
        assert_eq!(error.code, "rename_partial");
        assert!(!source.exists());
        assert_eq!(fs::read(&retained).unwrap(), b"original audio");
        assert_eq!(fs::read(&target).unwrap(), b"external audio");
        assert_eq!(
            pending_moves(&root).unwrap()[0]["phase"],
            "rollback_required"
        );
    }

    #[test]
    fn legacy_cross_volume_ledgers_without_new_fields_remain_protective() {
        let root = root();
        let source = root.join("source.wav");
        let target = root.join("target.wav");
        fs::write(&source, b"fixture").unwrap();
        let mut legacy =
            serde_json::to_value(journal(copy(&source, &target), "publishing")).unwrap();
        legacy.as_object_mut().unwrap().remove("kind");
        legacy["files"][0]
            .as_object_mut()
            .unwrap()
            .remove("identity");
        fs::create_dir_all(root.join("move-recovery")).unwrap();
        fs::write(
            root.join("move-recovery/legacy.json"),
            serde_json::to_vec(&legacy).unwrap(),
        )
        .unwrap();
        assert_eq!(pending_moves(&root).unwrap()[0]["kind"], "copy");
        assert!(ensure_no_pending_move(&root, &source).is_err());
        assert!(ensure_no_pending_move(&root, &target).is_err());
        assert_eq!(fs::read(&source).unwrap(), b"fixture");
    }

    #[test]
    fn uncertain_rename_history_commit_retains_files_and_ledger() {
        let root = root();
        let source = root.join("before.wav");
        let target = root.join("after.wav");
        fs::write(&source, b"audio").unwrap();
        let id = record_path(&root, &source);
        store::connect(&root).unwrap().execute_batch("CREATE TABLE rename_parent(path TEXT PRIMARY KEY);
            CREATE TABLE rename_probe(path TEXT REFERENCES rename_parent(path) DEFERRABLE INITIALLY DEFERRED);
            CREATE TRIGGER rename_commit_failure AFTER UPDATE OF path ON history BEGIN
                INSERT INTO rename_probe(path) VALUES(NEW.path); END;").unwrap();
        let error = rename_transaction(&root, &[(source.clone(), target.clone())]).unwrap_err();
        assert_eq!(error.code, "rename_partial");
        assert_eq!(fs::read(&target).unwrap(), b"audio");
        assert!(!source.exists());
        assert_eq!(history_path(&root, id), display(&source));
        assert_eq!(
            pending_moves(&root).unwrap()[0]["phase"],
            "history_commit_uncertain"
        );
        assert!(ensure_no_pending_move(&root, &source).is_err());
        assert!(ensure_no_pending_move(&root, &target).is_err());
    }

    fn root() -> PathBuf {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../.build/file-safety-tests")
            .join(unique_id());
        fs::create_dir_all(&path).unwrap();
        normalized(&path).unwrap()
    }

    fn copy(source: &Path, target: &Path) -> MoveCopy {
        let meta = fs::metadata(source).unwrap();
        MoveCopy {
            source: source.into(),
            target: target.into(),
            staged: source.with_extension("staged"),
            recovery: source.with_extension("recovery"),
            sha256: store::file_hash(source).unwrap(),
            streams: stream_hashes(source).unwrap(),
            size: meta.len(),
            mtime: modified_stamp(&meta),
            identity: None,
            published: true,
            hidden: false,
        }
    }

    fn journal(copy: MoveCopy, phase: &str) -> MoveJournal {
        MoveJournal {
            version: 1,
            kind: MoveKind::Copy,
            phase: phase.into(),
            history_source_key: "source".into(),
            history_target_key: "target".into(),
            files: vec![copy],
        }
    }

    #[test]
    fn unreadable_recovery_ledger_blocks_changes_and_completed_ledger_protects_copies() {
        let root = root();
        fs::create_dir_all(root.join("move-recovery")).unwrap();
        let ledger = root.join("move-recovery/fixture.json");
        fs::write(&ledger, b"broken JSON").unwrap();
        assert_eq!(
            ensure_no_pending_move(&root, &root.join("unrelated.wav"))
                .unwrap_err()
                .code,
            "replace_partial"
        );
        let source = root.join("source.wav");
        let target = root.join("target.wav");
        fs::write(&source, b"fixture").unwrap();
        let journal = journal(copy(&source, &target), "cleanup_pending");
        fs::write(&ledger, serde_json::to_vec(&journal).unwrap()).unwrap();
        ensure_no_pending_move(&root, &source).unwrap();
        ensure_no_pending_move(&root, &target).unwrap();
        assert_eq!(
            ensure_no_pending_move(&root, &journal.files[0].recovery)
                .unwrap_err()
                .code,
            "replace_partial"
        );
        assert_eq!(
            ensure_no_pending_move(&root, &journal.files[0].staged)
                .unwrap_err()
                .code,
            "replace_partial"
        );
    }

    #[test]
    fn rollback_preserves_good_target_when_restored_source_was_modified() {
        let root = root();
        let source = root.join("source.wav");
        let target = root.join("target.wav");
        fs::write(&source, b"original audio snapshot").unwrap();
        fs::copy(&source, &target).unwrap();
        let mut journal = journal(copy(&source, &target), "publishing");
        fs::write(&source, b"external edited replacement").unwrap();
        let ledger = root.join("move.json");
        persist_move_journal(&ledger, &journal).unwrap();
        let error = rollback_copy_move(
            Error::new("fixture", "forced precommit failure"),
            &ledger,
            &mut journal,
        );
        assert_eq!(error.code, "rename_partial");
        assert_eq!(fs::read(&target).unwrap(), b"original audio snapshot");
        assert_eq!(fs::read(&source).unwrap(), b"external edited replacement");
        assert!(ledger.exists());
    }

    #[test]
    fn rollback_removes_target_only_after_source_snapshot_is_verified() {
        let root = root();
        let source = root.join("source.wav");
        let target = root.join("target.wav");
        fs::write(&source, b"original audio snapshot").unwrap();
        fs::copy(&source, &target).unwrap();
        let mut journal = journal(copy(&source, &target), "publishing");
        let ledger = root.join("move.json");
        persist_move_journal(&ledger, &journal).unwrap();
        let error = rollback_copy_move(
            Error::new("fixture", "forced precommit failure"),
            &ledger,
            &mut journal,
        );
        assert_eq!(error.code, "rename");
        assert_eq!(fs::read(&source).unwrap(), b"original audio snapshot");
        assert!(!target.exists());
        assert!(!ledger.exists());
    }

    #[test]
    #[ignore = "Requires the built native TagLib bridge"]
    fn fill_empty_rechecks_current_tags_and_cover_inside_save() {
        let root = root();
        let file = root.join("fixture.wav");
        let mut wav = b"RIFF".to_vec();
        wav.extend(36u32.to_le_bytes());
        wav.extend(b"WAVEfmt ");
        wav.extend(16u32.to_le_bytes());
        wav.extend(1u16.to_le_bytes());
        wav.extend(1u16.to_le_bytes());
        wav.extend(8000u32.to_le_bytes());
        wav.extend(16000u32.to_le_bytes());
        wav.extend(2u16.to_le_bytes());
        wav.extend(16u16.to_le_bytes());
        wav.extend(b"data");
        wav.extend(0u32.to_le_bytes());
        fs::write(&file, wav).unwrap();
        let _app = crate::Application::new(Some(root.clone())).unwrap();
        let original_picture = Picture {
            mime_type: "image/png".into(),
            picture_type: 3,
            description: "existing image".into(),
            data: vec![1, 2, 3],
        };
        music_tag_taglib::write(
            &file,
            &BTreeMap::from([("TITLE".into(), Some(vec!["new external title".into()]))]),
            Some(std::slice::from_ref(&original_picture)),
            false,
            4,
        )
        .unwrap();
        let cancelled = AtomicBool::new(false);
        let options = SaveOptions {
            paths: vec![display(&file)],
            updates: BTreeMap::from([
                ("TITLE".into(), Some(vec!["stale online title".into()])),
                ("COMMENT".into(), Some(vec!["new missing comment".into()])),
            ]),
            // Invalid image bytes must never reach cover processing: an image
            // now exists, so fill-only semantics preserve the current one.
            pictures: Some(vec![Picture {
                data: vec![4, 5, 6],
                ..original_picture.clone()
            }]),
            intent: Default::default(),
            clear: false,
            id3v2_version: Some(4),
            keep_modified_time: None,
        };
        let result = save_with_policy(&root, options, &cancelled, true).unwrap();
        assert_eq!(result["failed"], json!([]), "{result}");
        assert_eq!(result["uncertain"], json!([]));
        let saved = read(&file).unwrap();
        assert_eq!(saved.tags["TITLE"], ["new external title"]);
        assert_eq!(saved.tags["COMMENT"], ["new missing comment"]);
        assert_eq!(
            serde_json::to_value(&saved.pictures).unwrap(),
            json!([original_picture])
        );
        let before = store::file_hash(&file).unwrap();
        let no_op = SaveOptions {
            paths: vec![display(&file)],
            updates: BTreeMap::from([("TITLE".into(), Some(vec!["stale again".into()]))]),
            pictures: None,
            intent: Default::default(),
            clear: false,
            id3v2_version: Some(4),
            keep_modified_time: None,
        };
        save_with_policy(&root, no_op, &cancelled, true).unwrap();
        assert_eq!(store::file_hash(&file).unwrap(), before);
        assert_eq!(
            store::history(&root, &display(&file))
                .unwrap()
                .as_array()
                .unwrap()
                .len(),
            1
        );
    }
}
