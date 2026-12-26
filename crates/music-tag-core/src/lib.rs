//! Rust application services and the stable, UTF-8 JSON C ABI used by WinUI 3.
mod batch_media;
mod batch_tools;
mod covers;
pub mod error;
mod files;
mod lyrics;
mod lyrics_timeline;
mod matching;
mod migration;
mod online_application;
mod progress;
mod recycle;
mod settings;
mod source_composition;
mod store;
mod text_encoding;
#[cfg(any(windows, target_os = "linux"))]
mod writer;
#[cfg(target_os = "linux")]
pub use writer::try_exclusive_lock;

use error::{Error, Result};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    ffi::{CStr, CString, c_char},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{SystemTime, UNIX_EPOCH},
};

pub fn unique_id() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    format!(
        "{}-{}-{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis(),
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}

pub struct Application {
    root: PathBuf,
    runtime: tokio::runtime::Runtime,
    mutations: Mutex<()>,
    tasks: Mutex<HashMap<String, Task>>,
}

struct Task {
    cancelled: Arc<AtomicBool>,
    progress: progress::Progress,
}

struct TaskRegistration<'a> {
    tasks: &'a Mutex<HashMap<String, Task>>,
    id: String,
}
impl Drop for TaskRegistration<'_> {
    fn drop(&mut self) {
        if let Ok(mut tasks) = self.tasks.lock() {
            tasks.remove(&self.id);
        }
    }
}

#[derive(Deserialize)]
struct Request {
    command: String,
    #[serde(default)]
    args: Value,
    request_id: Option<String>,
}

impl Application {
    pub fn new(root: Option<PathBuf>) -> Result<Self> {
        let root = match root {
            Some(root) => root,
            None => std::env::current_exe()?
                .parent()
                .ok_or_else(|| Error::new("data_directory", "无法定位程序目录"))?
                .to_owned(),
        };
        std::fs::create_dir_all(&root)?;
        let root = std::fs::canonicalize(root)?;
        for directory in ["backups", "cache", "logs"] {
            std::fs::create_dir_all(root.join(directory)).map_err(|e| {
                Error::new(
                    "data_directory",
                    format!("程序目录不可写：{e}。请将 MusicTag 放在具有写权限的目录。"),
                )
            })?;
        }
        store::connect(&root)?;
        init_logging(&root);
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(4)
            .enable_all()
            .build()?;
        Ok(Self {
            root,
            runtime,
            mutations: Mutex::new(()),
            tasks: Mutex::new(HashMap::new()),
        })
    }

    pub fn execute_json(&self, input: &str) -> String {
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.execute(input)));
        let response = match result {
            Ok(Ok(data)) => json!({"ok":true,"data":data}),
            Ok(Err(error)) => {
                tracing::warn!(code=%error.code,message=%error.message,"Command failed");
                json!({"ok":false,"error":error})
            }
            Err(_) => json!({"ok":false,"error":{"code":"panic","message":"核心任务发生意外错误"}}),
        };
        response.to_string()
    }

    fn execute(&self, input: &str) -> Result<Value> {
        let request: Request = serde_json::from_str(input)?;
        if request.command == "cancel" {
            let id = string(&request.args, "id")?;
            let tasks = self
                .tasks
                .lock()
                .map_err(|_| Error::new("lock", "任务状态不可用"))?;
            let found = tasks.get(id).is_some_and(|task| {
                task.cancelled.store(true, Ordering::Relaxed);
                true
            });
            return Ok(json!({"cancelled":found}));
        }
        if request.command == "task_progress" {
            let id = string(&request.args, "id")?;
            let tasks = self
                .tasks
                .lock()
                .map_err(|_| Error::new("lock", "任务状态不可用"))?;
            return Ok(match tasks.get(id) {
                Some(task) => {
                    json!({"active":true,"progress":task.progress.snapshot(),"cancel_requested":task.cancelled.load(Ordering::Relaxed)})
                }
                None => json!({"active":false}),
            });
        }
        let id = request.request_id.clone().unwrap_or_else(unique_id);
        let cancelled = Arc::new(AtomicBool::new(false));
        let progress = progress::Progress::new(&request.command);
        {
            let mut tasks = self
                .tasks
                .lock()
                .map_err(|_| Error::new("lock", "任务状态不可用"))?;
            if tasks.contains_key(&id) {
                return Err(Error::new("request_id", "任务标识重复"));
            }
            tasks.insert(
                id.clone(),
                Task {
                    cancelled: cancelled.clone(),
                    progress: progress.clone(),
                },
            );
        }
        let _registration = TaskRegistration {
            tasks: &self.tasks,
            id,
        };
        let _progress_context = progress.enter();
        self.dispatch(&request.command, &request.args, &cancelled)
    }

    fn dispatch(&self, command: &str, args: &Value, cancelled: &AtomicBool) -> Result<Value> {
        let mutation = matches!(
            command,
            "save"
                | "undo"
                | "undo_batch"
                | "media_batch_apply"
                | "write_track_reference"
                | "rename_apply"
                | "settings_save"
                | "migration_import"
                | "batch_apply"
                | "tags_apply"
                | "organize_apply"
                | "recycle"
                | "cover_export"
                | "lyrics_export"
        );
        let _guard = if mutation {
            Some(
                self.mutations
                    .lock()
                    .map_err(|_| Error::new("lock", "写入状态不可用"))?,
            )
        } else {
            None
        };
        // A desktop workflow holds this lease between CLI requests as well.
        // Calls through its in-process DLL share that ownership. A standalone
        // CLI or a second CLI process must acquire its own writer lease.
        #[cfg(windows)]
        let _lease = if mutation
            && !APP.get().is_some_and(|result| {
                result
                    .as_ref()
                    .is_ok_and(|desktop| std::ptr::eq(self, desktop))
            }) {
            Some(writer::lease(&self.root, "desktop-task.lock")?)
        } else {
            None
        };
        #[cfg(any(windows, target_os = "linux"))]
        let _writer = (mutation && command != "undo_batch")
            .then(|| writer::acquire(&self.root, args))
            .transpose()?;
        if cancelled.load(Ordering::Relaxed) {
            return Err(Error::new("cancelled", "任务已取消"));
        }
        if matches!(command, "tags_apply" | "rename_apply" | "organize_apply") {
            for row in args["items"].as_array().into_iter().flatten() {
                if let Some(version) = row.get("source_version") {
                    let key = if command == "tags_apply" {
                        "path"
                    } else {
                        "from"
                    };
                    let path = string(row, key)?;
                    let current = files::preview_version(Path::new(path)).ok();
                    if current.is_none() || current.as_deref() != version.as_str() {
                        return Err(Error::new(
                            "stale_preview",
                            format!("文件已变化，请重新生成预览：{path}"),
                        ));
                    }
                }
            }
        }
        let mut data = match command {
            "info" => Ok(
                json!({"name":"MusicTag","version":env!("CARGO_PKG_VERSION"),"abi_version":1,"data_directory":files::display(&self.root),"engine":"TagLib 2.3.2","supported_extensions":files::EXTENSIONS,"unsupported_extensions":[],"providers":music_tag_providers::available_providers(),"pending_moves":files::pending_moves(&self.root)?}),
            ),
            "pending_moves" => files::pending_moves(&self.root),
            "scan" => {
                let paths = strings(args, "paths")?;
                let recursive = args["recursive"].as_bool().unwrap_or(true);
                let ignore_video = match args["ignore_video"]
                    .as_bool()
                    .or_else(|| args["hide_video"].as_bool())
                {
                    Some(value) => value,
                    None => settings::read(&self.root)?["file_filter_ignore_video"]
                        .as_bool()
                        .unwrap_or(false),
                };
                let result = if ignore_video {
                    files::scan_with_options(&paths, recursive, true, cancelled)
                } else {
                    files::scan(&paths, recursive, cancelled)
                }?;
                scan_filter_and_totals(result, args)
            }
            "read" => audio_receipt(files::read(Path::new(string(args, "path")?))?),
            "save" => {
                let fields = args
                    .get("fill_empty_fields")
                    .map(|value| serde_json::from_value::<Vec<String>>(value.clone()))
                    .transpose()?
                    .unwrap_or_default();
                let exports = args
                    .get("online_exports")
                    .map(|value| {
                        serde_json::from_value::<Vec<online_application::OnlineExport>>(
                            value.clone(),
                        )
                    })
                    .transpose()?;
                files::save_with_field_policy(
                    &self.root,
                    serde_json::from_value(args.clone())?,
                    cancelled,
                    &fields,
                    args["fill_empty_cover"].as_bool().unwrap_or(false),
                    exports.as_deref(),
                )
            }
            "history" => {
                let path = files::normalized(Path::new(string(args, "path")?))?;
                store::history(&self.root, &files::display(&path))
            }
            "undo" => files::undo(&self.root, Path::new(string(args, "path")?)),
            "batch_operations" => files::batch_operations(&self.root),
            "undo_batch" => files::undo_batch(&self.root, string(args, "id")?, cancelled),
            "media_batch_preview" => batch_media::preview(&self.root, args, cancelled),
            "media_batch_apply" => batch_media::apply(&self.root, args, cancelled),
            "rename_preview" => files::rename_preview_with_options(
                &strings(args, "paths")?,
                string(args, "pattern")?,
                args["sidecars"].as_bool().unwrap_or(true),
                args["number_conflicts"].as_bool().unwrap_or(false),
                settings::read(&self.root)?["artist_connector"]
                    .as_str()
                    .unwrap_or("; "),
                cancelled,
            ),
            "rename_apply" => files::rename_apply_with_options(
                &self.root,
                &serde_json::from_value::<Vec<files::RenameItem>>(args["items"].clone())?,
                args["sidecars"].as_bool().unwrap_or(true),
                cancelled,
            ),
            "filename_tags_preview" => {
                batch_tools::filename_tags_preview(serde_json::from_value(args.clone())?, cancelled)
            }
            "tags_transform_preview" => batch_tools::tags_transform_preview(
                serde_json::from_value(args.clone())?,
                cancelled,
            ),
            "tags_apply" => batch_tools::tags_apply(
                &self.root,
                serde_json::from_value(args.clone())?,
                cancelled,
            ),
            "organize_preview" => {
                batch_tools::organize_preview(serde_json::from_value(args.clone())?, cancelled)
            }
            "organize_apply" => batch_tools::organize_apply(
                &self.root,
                serde_json::from_value(args.clone())?,
                cancelled,
            ),
            "filename_transform_preview" => batch_tools::filename_transform_preview(
                serde_json::from_value(args.clone())?,
                cancelled,
            ),
            "tags_redecode_preview" => {
                if args["original_bytes"] == true {
                    text_encoding::original_tag_preview(
                        &strings(args, "paths")?,
                        &strings(args, "fields")?,
                        string(args, "to_encoding")?,
                        cancelled,
                    )
                } else {
                    batch_tools::tags_redecode_preview(
                        serde_json::from_value(args.clone())?,
                        cancelled,
                    )
                }
            }
            "text_encodings" => Ok(text_encoding::available_encodings()),
            "text_redecode" => Ok(
                json!({"text":text_encoding::redecode(string(args,"text")?,string(args,"from_encoding")?,string(args,"to_encoding")?)?}),
            ),
            "settings_get" => settings::read(&self.root),
            "settings_save" => settings::save(&self.root, &args["settings"]),
            "recycle" => {
                let paths = strings(args, "paths")?;
                for path in &paths {
                    files::ensure_no_pending_move(
                        &self.root,
                        &files::normalized(Path::new(path))?,
                    )?;
                }
                recycle::recycle(&paths, cancelled)
            }
            "check_update" => self
                .runtime
                .block_on(cancellable(
                    cancelled,
                    music_tag_providers::updates::check_update(env!("CARGO_PKG_VERSION")),
                ))?
                .map_err(|message| Error::new("update", message)),
            "search" | "cover_search" => {
                let providers = selected_providers(&self.root, args)?;
                let settings = settings::read(&self.root)?;
                let query = string(args, "query")?;
                let result = self.runtime.block_on(cancellable(cancelled, async {
                    if command == "cover_search" {
                        online_application::cover_search(
                            query,
                            args["kind"].as_str().unwrap_or("song"),
                            &providers,
                            &settings,
                        )
                        .await
                    } else {
                        online_application::search(query, &providers, &settings).await
                    }
                }))??;
                Ok(serde_json::to_value(result)?)
            }
            "track_reference" => online_application::track_reference(&self.root, args),
            "write_track_reference" => {
                if args["clear"] == true {
                    if !args["provider"].is_null() || !args["id"].is_null() {
                        return Err(Error::new("argument", "清空关联时请勿同时填写来源和标识"));
                    }
                    let mut request = args.clone();
                    request["provider"] = Value::Null;
                    request["id"] = Value::Null;
                    online_application::write_track_reference(&self.root, &request, cancelled)
                } else {
                    online_application::write_track_reference(&self.root, args, cancelled)
                }
            }
            "resolve_track_reference" => {
                self.runtime
                    .block_on(online_application::resolve_track_reference(
                        &self.root, args, cancelled,
                    ))
            }
            "fetch_details" => {
                let settings = settings::read(&self.root)?;
                let result = self
                    .runtime
                    .block_on(cancellable(
                        cancelled,
                        music_tag_providers::fetch_details_with_credentials(
                            string(args, "provider")?,
                            string(args, "id")?,
                            args["include_lyrics"].as_bool().unwrap_or(true),
                            settings["lastfm_api_key"].as_str(),
                            settings["itunes_country"].as_str(),
                        ),
                    ))?
                    .map_err(|e| Error::new("provider", e))?;
                Ok(serde_json::to_value(result)?)
            }
            "source_merge_preview" => self.runtime.block_on(source_composition::preview(
                &self.root,
                serde_json::from_value(args.clone())?,
                cancelled,
            )),
            "online_preview" => self.runtime.block_on(online_application::preview(
                &self.root,
                serde_json::from_value(args.clone())?,
                cancelled,
            )),
            "batch_match" => {
                let paths = strings(args, "paths")?;
                let providers = selected_providers(&self.root, args)?;
                let concurrency =
                    online_application::request_options(&self.root, args)?.network_concurrency;
                self.runtime.block_on(matching::preview(
                    &self.root,
                    &paths,
                    &providers,
                    concurrency,
                    cancelled,
                ))
            }
            "batch_apply" => self.runtime.block_on(matching::apply(
                &self.root,
                serde_json::from_value(args["matches"].clone())?,
                online_application::request_options(&self.root, args)?,
                cancelled,
            )),
            "cover_import" => Ok(serde_json::to_value(covers::import(Path::new(string(
                args, "path",
            )?))?)?),
            "cover_download" => {
                let bytes = self
                    .runtime
                    .block_on(cancellable(
                        cancelled,
                        music_tag_providers::download_cover(string(args, "url")?),
                    ))?
                    .map_err(|e| Error::new("download", e))?;
                Ok(serde_json::to_value(covers::picture(bytes)?)?)
            }
            "cover_export" => {
                let picture: music_tag_taglib::Picture =
                    serde_json::from_value(args["picture"].clone())?;
                let path = Path::new(string(args, "path")?);
                files::ensure_no_pending_move(&self.root, path)?;
                covers::picture(picture.data.clone())?;
                let temp = files::Temporary(files::sibling_temp(path));
                std::fs::write(&temp.0, picture.data)?;
                files::replace(&temp.0, path)?;
                Ok(json!({"path":files::display(path)}))
            }
            "cover_resize" => {
                let picture = serde_json::from_value(args["picture"].clone())?;
                let max_bytes = match args.get("max_bytes").filter(|value| !value.is_null()) {
                    Some(value) => value
                        .as_u64()
                        .filter(|count| *count <= 104857600)
                        .ok_or_else(|| Error::new("argument", "封面大小上限应为 0–100 MiB"))?
                        as usize,
                    None => 0,
                };
                Ok(serde_json::to_value(covers::resize_with_limit(
                    &picture,
                    args["max_dimension"].as_u64().unwrap_or(1600) as u32,
                    args["format"].as_str().unwrap_or("jpeg"),
                    args["quality"].as_u64().unwrap_or(90) as u8,
                    max_bytes,
                )?)?)
            }
            "lyrics_transform" => Ok(
                json!({"text":lyrics::transform(string(args,"text")?,string(args,"operation")?,args)?}),
            ),
            "lyrics_find" => lyrics::find(string(args, "text")?, args),
            "lyrics_timeline" => Ok(serde_json::to_value(lyrics_timeline::timeline(string(
                args, "text",
            )?)?)?),
            "lyrics_replace_lines" => Ok(serde_json::to_value(lyrics_timeline::replace_lines(
                string(args, "target")?,
                string(args, "source")?,
                &serde_json::from_value::<Vec<usize>>(args["selected_indices"].clone())?,
            )?)?),
            "lyrics_merge" => {
                let settings = settings::read(&self.root)?;
                Ok(
                    json!({"text":lyrics::merge_with_connector(string(args,"original")?,args["translation"].as_str().unwrap_or(""),args["mode"].as_str().unwrap_or("interleave"),args["connector"].as_str().or_else(||settings["lyric_translation_connector"].as_str()).unwrap_or(" / "))?}),
                )
            }
            "lyrics_import" => {
                let path = Path::new(string(args, "path")?);
                let text = match args["encoding"].as_str() {
                    Some(label) if label != "auto" => lyrics::import_with_encoding(path, label)?,
                    _ => lyrics::import(path)?,
                };
                Ok(json!({"text":text}))
            }
            "lyrics_export" => {
                let path = Path::new(string(args, "path")?);
                files::ensure_no_pending_move(&self.root, path)?;
                lyrics::export(
                    path,
                    string(args, "text")?,
                    args["encoding"].as_str().unwrap_or("utf-8"),
                )?;
                Ok(json!({"path":files::display(path)}))
            }
            "migration_import" => {
                migration::import(&self.root, Path::new(string(args, "directory")?))
            }
            _ => Err(Error::new(
                "unknown_command",
                format!("未知命令：{command}"),
            )),
        }?;
        if args["versioned_preview"] == true {
            for row in data.as_array_mut().into_iter().flatten() {
                if let Some(path) = row
                    .get("from")
                    .or_else(|| row.get("path"))
                    .and_then(Value::as_str)
                    && row["error"].is_null()
                    && row["source_version"].is_null()
                {
                    let version = files::preview_version(Path::new(path))?;
                    row["source_version"] = json!(version);
                }
            }
        }
        Ok(data)
    }
}

fn audio_receipt(audio: music_tag_taglib::AudioFile) -> Result<Value> {
    let metadata = std::fs::metadata(&audio.path).ok();
    let modified = metadata
        .as_ref()
        .and_then(|metadata| metadata.modified().ok())
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|elapsed| elapsed.as_secs());
    let picture_count = audio.pictures.len();
    let mut value = serde_json::to_value(audio)?;
    value["file_size_bytes"] = json!(metadata.map(|metadata| metadata.len()));
    value["modified_unix_seconds"] = json!(modified);
    value["has_picture"] = json!(picture_count > 0);
    value["picture_count"] = json!(picture_count);
    Ok(value)
}

fn scan_filter_and_totals(mut result: Value, args: &Value) -> Result<Value> {
    let fields = [
        ("title", "TITLE"),
        ("artist", "ARTIST"),
        ("album", "ALBUM"),
        ("albumartist", "ALBUMARTIST"),
        ("year", "DATE"),
        ("track", "TRACKNUMBER"),
        ("disc", "DISCNUMBER"),
        ("genre", "GENRE"),
        ("composer", "COMPOSER"),
        ("lyricist", "LYRICIST"),
        ("comment", "COMMENT"),
        ("lyrics", "LYRICS"),
    ];
    let criterion = args["file_field"].as_str().unwrap_or("any");
    if !matches!(criterion, "any" | "path" | "name")
        && !fields.iter().any(|(key, _)| *key == criterion)
    {
        return Err(Error::new(
            "argument",
            format!("未知文件筛选字段：{criterion}"),
        ));
    }
    let Some(rows) = result["files"].as_array_mut() else {
        return Ok(result);
    };
    let scanned = rows.len();
    if let Some(query) = args["query"]
        .as_str()
        .map(str::trim)
        .filter(|query| !query.is_empty())
    {
        let query = query.to_lowercase();
        rows.retain(|row| {
            let matches = |value: &Value| {
                value
                    .as_str()
                    .is_some_and(|text| text.to_lowercase().contains(&query))
            };
            let metadata_matches = fields.iter().any(|(key, tag)| {
                (criterion == "any" || criterion == *key)
                    && (row["tags"][tag]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .any(matches)
                        || *key == "title" && row["tags"][tag].is_null() && matches(&row["name"]))
            });
            (matches!(criterion, "any" | "name") && matches(&row["name"]))
                || (matches!(criterion, "any" | "path") && matches(&row["path"]))
                || metadata_matches
        });
    }
    let sum = |key: &str| {
        rows.iter()
            .filter_map(|row| row[key].as_u64())
            .fold(0u64, u64::saturating_add)
    };
    result["totals"] = json!({"count":rows.len(), "scanned":scanned, "duration_ms":sum("duration_ms"), "file_size_bytes":sum("file_size_bytes")});
    Ok(result)
}

fn selected_providers(root: &Path, args: &Value) -> Result<Vec<String>> {
    let providers = if args.get("providers").is_some() {
        strings(args, "providers")?
    } else {
        strings(&settings::read(root)?, "providers")?
    };
    if providers.is_empty() {
        return Err(Error::new("provider", "请至少选择一个在线资料来源"));
    }
    Ok(providers)
}

/// Dropping a request future cancels in-flight HTTP work. File writes are kept
/// outside this helper so cancellation never interrupts a replacement halfway.
pub(crate) async fn cancellable<T>(
    cancelled: &AtomicBool,
    future: impl std::future::Future<Output = T>,
) -> Result<T> {
    tokio::pin!(future);
    loop {
        if cancelled.load(Ordering::Relaxed) {
            return Err(Error::new("cancelled", "任务已取消"));
        }
        tokio::select! {
            result=&mut future=>return Ok(result),
            _=tokio::time::sleep(std::time::Duration::from_millis(100))=>{}
        }
    }
}

fn init_logging(root: &Path) {
    static LOGGING: OnceLock<()> = OnceLock::new();
    LOGGING.get_or_init(|| {
        let filename = root.join("logs").join(format!(
            "MusicTag-{}.log",
            chrono::Utc::now().format("%Y-%m-%d")
        ));
        if let Ok(file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(filename)
        {
            let writer = Arc::new(file);
            let _ = tracing_subscriber::fmt()
                .with_ansi(false)
                .with_target(false)
                .with_env_filter(
                    tracing_subscriber::EnvFilter::try_from_default_env()
                        .unwrap_or_else(|_| "music_tag_core=info,music_tag_providers=info".into()),
                )
                .with_writer(move || writer.try_clone().expect("log file handle"))
                .try_init();
        }
    });
}

fn string<'a>(value: &'a Value, key: &str) -> Result<&'a str> {
    value[key]
        .as_str()
        .ok_or_else(|| Error::new("argument", format!("缺少字符串参数 {key}")))
}
fn strings(value: &Value, key: &str) -> Result<Vec<String>> {
    Ok(serde_json::from_value(value[key].clone())?)
}

static APP: OnceLock<Result<Application>> = OnceLock::new();
fn app() -> &'static Result<Application> {
    APP.get_or_init(|| Application::new(None))
}

/// Execute one UTF-8, NUL-terminated JSON request. The returned allocation must
/// be passed exactly once to mt_free. Calls may run concurrently from worker threads.
///
/// # Safety
/// `request` must be null or a valid NUL-terminated UTF-8 string for this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mt_execute(request: *const c_char) -> *mut c_char {
    let result = std::panic::catch_unwind(|| {
        if request.is_null() {
            return json!({"ok":false,"error":{"code":"argument","message":"请求指针为空"}})
                .to_string();
        }
        let input = match unsafe { CStr::from_ptr(request) }.to_str() {
            Ok(v) => v,
            Err(_) => {
                return json!({"ok":false,"error":{"code":"utf8","message":"请求不是有效的 UTF-8"}})
                    .to_string();
            }
        };
        match app() {
            Ok(app) => app.execute_json(input),
            Err(error) => json!({"ok":false,"error":error}).to_string(),
        }
    })
    .unwrap_or_else(|_| {
        "{\"ok\":false,\"error\":{\"code\":\"panic\",\"message\":\"Core initialization failed\"}}"
            .into()
    });
    CString::new(result).expect("JSON escapes NUL").into_raw()
}

/// # Safety
/// `pointer` must be null or an allocation returned by mt_execute and not yet freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mt_free(pointer: *mut c_char) {
    if !pointer.is_null() {
        drop(unsafe { CString::from_raw(pointer) });
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn mt_abi_version() -> u32 {
    1
}
