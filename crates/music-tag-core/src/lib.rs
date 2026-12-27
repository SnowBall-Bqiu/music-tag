//! Rust application services and the stable, UTF-8 JSON C ABI used by WinUI 3.
mod accounting;
pub use accounting::summarize;
mod batch_media;
mod batch_tools;
mod covers;
pub mod error;
mod exports;
mod files;
mod library;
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

/// CLI discovery is side-effect free, even for a read-only installation.
pub fn capabilities() -> Value {
    let columns: Vec<Value> =
        serde_json::from_str(include_str!("columns.json")).expect("invalid column manifest");
    json!({"product":"Riffden", "version":env!("CARGO_PKG_VERSION"),"abi_version":1,
           "supported_extensions":files::EXTENSIONS, "columns":columns,
           "online_fields":online_application::FIELDS,
           "filter_fields": (["any","path"].into_iter().chain(library::columns().iter()
                .filter(|c| library::filter_field(&c.key)).map(|c|c.key.as_str())).collect::<Vec<_>>())})
}

/// Read the first-run decision before initializing storage, logging or credentials.
pub fn network_choice(root: &Path) -> Result<String> {
    Ok(settings::read(root)?["network_choice"]
        .as_str()
        .unwrap_or("local")
        .to_owned())
}

/// Record an initial interactive decision without overwriting a newer choice.
/// Subsequent changes go through the regular settings_save operation.
pub fn save_network_choice(root: &Path, choice: &str) -> Result<()> {
    if !matches!(choice, "local" | "online") {
        return Err(Error::new("settings", "请选择仅使用本地功能或开启在线功能"));
    }
    std::fs::create_dir_all(root.join("cache"))?;
    let root = std::fs::canonicalize(root)?;
    #[cfg(windows)]
    let _lease = writer::lease(&root, "desktop-task.lock")?;
    #[cfg(any(windows, target_os = "linux"))]
    let _writer = writer::mutation_lease(&root)?;
    if network_choice(&root)? != "ask" {
        return Err(Error::new("conflict", "网络偏好已经设置，请重新读取设置"));
    }
    settings::save(
        &root,
        &json!({"network_choice":choice}),
        Some(&json!({"network_choice":"ask"})),
    )?;
    Ok(())
}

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
    #[serde(default)]
    compact_pictures: bool,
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
        music_tag_taglib::with_compact_pictures(request.compact_pictures, || {
            self.dispatch(&request.command, &request.args, &cancelled)
        })
    }

    fn dispatch(&self, command: &str, args: &Value, cancelled: &AtomicBool) -> Result<Value> {
        // Enforce the stored decision for every caller, including the raw JSON
        // ABI. Preview and apply can also be entirely local, so their network
        // boundaries are checked where composition actually needs a request.
        if matches!(
            command,
            "search"
                | "cover_search"
                | "cover_download"
                | "fetch_details"
                | "resolve_track_reference"
                | "check_update"
                | "batch_match"
        ) {
            settings::require_online(&self.root)?;
        }
        let mutation = matches!(
            command,
            "save"
                | "retry_exports"
                | "confirm_write"
                | "batch_cleanup"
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
        let mut writer = (mutation && command != "undo_batch")
            .then(|| writer::acquire_planned(&self.root, args, command))
            .transpose()?;
        if cancelled.load(Ordering::Relaxed) {
            return Err(Error::new("cancelled", "任务已取消"));
        }
        if matches!(command, "tags_apply" | "rename_apply" | "organize_apply") {
            for row in args["items"].as_array().into_iter().flatten() {
                if !row["error"].is_null()
                    || row["source_version"].as_str().is_none_or(str::is_empty)
                {
                    return Err(Error::new(
                        "stale_preview",
                        "请提交无错误的完整预览行，缺少有效文件版本",
                    ));
                }
            }
        }
        let mut data = match command {
            "info" => Ok(
                json!({"name":"MusicTag","product":"Riffden","version":env!("CARGO_PKG_VERSION"),"abi_version":1,"data_directory":files::display(&self.root),"engine":"TagLib 2.3.2","supported_extensions":files::EXTENSIONS,"unsupported_extensions":[],"providers":music_tag_providers::available_providers(),"pending_moves":files::pending_moves(&self.root)?,"pending_writes":store::pending_writes(&self.root,false)?}),
            ),
            "pending_moves" => {
                let mut pending = files::pending_moves(&self.root)?;
                pending
                    .as_array_mut()
                    .unwrap()
                    .extend(store::pending_writes(&self.root, true)?);
                Ok(pending)
            }
            "confirm_write" => store::confirm_write(&self.root, args),
            "scan" => {
                let paths = strings(args, "paths")?;
                let settings = settings::read(&self.root)?;
                let use_preferences = args["use_preferences"].as_bool().unwrap_or(true);
                let recursive = args["recursive"]
                    .as_bool()
                    .unwrap_or_else(|| !use_preferences || settings["recursive"] != false);
                let ignore_video = args["ignore_video"]
                    .as_bool()
                    .or_else(|| args["hide_video"].as_bool())
                    .unwrap_or(use_preferences && settings["file_filter_ignore_video"] == true);
                let result = if ignore_video {
                    files::scan_with_options(&paths, recursive, true, cancelled)
                } else {
                    files::scan(&paths, recursive, cancelled)
                }?;
                library::filter_and_totals(result, args, &settings, use_preferences)
            }
            "read" => {
                let path = Path::new(string(args, "path")?);
                let version = (args["versioned_preview"] == true)
                    .then(|| files::preview_version(path))
                    .transpose()?;
                let file = std::fs::File::open(path)?;
                let meta = file.metadata()?;
                let revision = files::edit_revision(&file, &meta)?;
                let mut receipt = audio_receipt(files::read(path)?)?;
                let after = std::fs::File::open(path)?;
                if files::edit_revision(&after, &after.metadata()?)? != revision {
                    return Err(Error::new("file_changed", "读取期间文件已改变"));
                }
                receipt["edit_revision"] = json!(revision);
                if let Some(version) = version {
                    if version != files::preview_version(path)? {
                        return Err(Error::new("stale_preview", "读取期间文件已变化"));
                    }
                    receipt["source_version"] = json!(version);
                }
                Ok(receipt)
            }
            "picture_plan" => files::picture_plan(
                &strings(args, "paths")?,
                serde_json::from_value(args["picture_mode"].clone())?,
                cancelled,
            ),
            "editor_values" => {
                let fields: std::collections::BTreeMap<String, String> =
                    serde_json::from_value(args["fields"].clone())?;
                let pairs = fields
                    .into_iter()
                    .map(|(key, text)| {
                        let values = editor_values(&key, &text);
                        (key, values)
                    })
                    .collect::<std::collections::BTreeMap<_, _>>();
                Ok(json!(pairs))
            }
            "retry_exports" => exports::retry(&self.root, args, cancelled),
            "save" | "save_preview" => {
                let mut options: files::SaveOptions = serde_json::from_value(args.clone())?;
                if options.paths.is_empty() {
                    return Err(Error::new("argument", "请选择要写入的音频文件"));
                }
                if options.clear
                    && args.as_object().is_some_and(|object| {
                        object.keys().any(|field| {
                            !matches!(
                                field.as_str(),
                                "paths"
                                    | "clear"
                                    | "updates"
                                    | "id3v2_version"
                                    | "keep_modified_time"
                                    | "mp3_layers"
                                    | "skip_hardlinks"
                                    | "source_versions"
                                    | "edit_revisions"
                                    | "preview_id"
                                    | "draft"
                                    | "selected"
                            )
                        })
                    })
                {
                    return Err(Error::new(
                        "argument",
                        "清空全部标签时存在未知或不兼容的选项",
                    ));
                }
                if args.get("source_versions").is_some()
                    && options.paths.iter().any(|path| {
                        options
                            .intent
                            .source_versions
                            .get(path)
                            .is_none_or(String::is_empty)
                    })
                {
                    return Err(Error::new("argument", "每个提交路径都需要对应的预览版本"));
                }
                options.intent.automatic_targets =
                    writer.as_mut().map(|w| std::mem::take(&mut w.automatic));
                let fields = args
                    .get("fill_empty_fields")
                    .map(|value| serde_json::from_value::<Vec<String>>(value.clone()))
                    .transpose()?
                    .unwrap_or_default()
                    .into_iter()
                    .map(|k| k.to_uppercase())
                    .collect::<Vec<_>>();
                let mut updates = std::collections::BTreeMap::new();
                for (key, value) in options.updates {
                    let upper = key.to_uppercase();
                    batch_tools::valid_key(&upper)?;
                    if updates.insert(upper, value).is_some() {
                        return Err(Error::new("argument", "标签键为空或大小写重复"));
                    }
                }
                if fields.iter().any(|k| !updates.contains_key(k)) {
                    return Err(Error::new("argument", "仅补空字段必须对应本次提交的标签键"));
                }
                if options.clear && (!updates.is_empty() || options.pictures.is_some()) {
                    return Err(Error::new(
                        "argument",
                        "清除全部不能与指定字段或封面修改同时提交",
                    ));
                }
                options.updates = updates;
                let exports = args
                    .get("online_exports")
                    .map(|value| {
                        serde_json::from_value::<Vec<online_application::OnlineExport>>(
                            value.clone(),
                        )
                    })
                    .transpose()?;
                if command == "save_preview" || args.get("preview_id").is_some() {
                    if let Some(rows) = &exports {
                        for export in rows {
                            export.validate()?;
                        }
                    }
                    let plan = exports::preview(&self.root, args, &options, cancelled)?;
                    if command == "save_preview" {
                        return Ok(plan);
                    }
                    if cancelled.load(Ordering::Relaxed) {
                        return Err(Error::new("cancelled", "任务已取消"));
                    }
                    if !args["preview_id"].is_string() || args["preview_id"] != plan["preview_id"] {
                        return Err(Error::new(
                            "stale_preview",
                            "保存内容、文件或旁挂目标已改变，请重新确认",
                        ));
                    }
                    for row in plan["items"].as_array().into_iter().flatten() {
                        for output in row["exports"].as_array().into_iter().flatten() {
                            if let Some(target) = output["path"].as_str() {
                                let state = match output["action"].as_str() {
                                    Some("create") => "absent",
                                    Some("overwrite") => {
                                        output["output_version"].as_str().unwrap_or("protected")
                                    }
                                    _ => "protected",
                                };
                                options.intent.output_versions.insert(
                                    store::normalized_key(Path::new(target)),
                                    state.to_owned(),
                                );
                            }
                        }
                        if let Some(raw) = row["path"].as_str() {
                            options
                                .intent
                                .source_versions
                                .entry(raw.to_owned())
                                .or_insert_with(|| {
                                    row["source_version"]
                                        .as_str()
                                        .unwrap_or("unavailable")
                                        .to_owned()
                                });
                        }
                    }
                }
                files::save_with_field_policy(
                    &self.root,
                    options,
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
            "batch_check" => files::check_batch(&self.root, string(args, "id")?, cancelled),
            "batch_targets" => files::batch_targets(&self.root, string(args, "id")?),
            "batch_operations" => store::batch_page(&self.root, args),
            "batch_cleanup" => store::cleanup_batches(&self.root, args),
            "undo_batch" => files::undo_batch(&self.root, string(args, "id")?, cancelled),
            "media_batch_preview" => batch_media::preview(&self.root, args, cancelled),
            "media_batch_apply" => batch_media::apply(&self.root, args, cancelled),
            "rename_preview" if args["target_name"].is_string() => files::manual_rename_preview(
                Path::new(string(args, "path")?),
                string(args, "target_name")?,
                args["sidecars"].as_bool().unwrap_or(true),
            ),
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
                std::mem::take(&mut writer.as_mut().expect("tag writer").automatic),
                serde_json::from_value(args.clone())?,
                cancelled,
            ),
            "organize_preview" => batch_tools::organize_preview(
                serde_json::from_value(args.clone())?,
                settings::read(&self.root)?["artist_connector"]
                    .as_str()
                    .unwrap_or("; "),
                cancelled,
            ),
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
            "settings_get" => settings::for_client(&self.root),
            "settings_save" => settings::save(&self.root, &args["settings"], args.get("expected")),
            "recycle" => {
                let paths = strings(args, "paths")?;
                for path in &paths {
                    files::ensure_no_pending_move(
                        &self.root,
                        &files::normalized(Path::new(path))?,
                    )?;
                }
                recycle::recycle(&paths, args, cancelled)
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
                let settings = settings::network(&self.root)?;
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
                        online_application::search(query, &providers, &settings)
                            .await
                            .map(|v| json!(v))
                    }
                }))??;
                Ok(result)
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
                let settings = settings::network(&self.root)?;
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
                online_application::preview_options(&self.root, args)?,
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
                let picture = self.runtime.block_on(cancellable(
                    cancelled,
                    covers::download(string(args, "url")?),
                ))??;
                Ok(serde_json::to_value(picture)?)
            }
            "cover_export" => {
                let picture: music_tag_taglib::Picture =
                    serde_json::from_value(args["picture"].clone())?;
                let path = Path::new(string(args, "path")?);
                let validated = covers::picture(picture.data)?;
                exports::publish(
                    &self.root,
                    path,
                    &validated.data,
                    true,
                    args["overwrite"] == true,
                    Some(cancelled),
                )?;
                Ok(json!({"path":files::display(path)}))
            }
            "cover_resize" => {
                let picture = serde_json::from_value(args["picture"].clone())?;
                let resize = covers::ResizeRequest::parse(args)?;
                Ok(serde_json::to_value(covers::resize_with_limit(
                    &picture,
                    resize.max_dimension.unwrap_or(1600),
                    resize.format.as_deref().unwrap_or("jpeg"),
                    resize.quality.unwrap_or(90),
                    resize.max_bytes.unwrap_or(0),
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
                Ok(json!(lyrics::import(path, args["encoding"].as_str())?))
            }
            "lyrics_export" => {
                let path = Path::new(string(args, "path")?);
                let text = string(args, "text")?;
                if text.trim().is_empty() && path.exists() {
                    return Err(Error::new("argument", "不能用空歌词覆盖已有文件"));
                }
                let bytes =
                    lyrics::encode_for_export(text, args["encoding"].as_str().unwrap_or("utf-8"))?;
                exports::publish(
                    &self.root,
                    path,
                    &bytes,
                    false,
                    args["overwrite"] == true,
                    Some(cancelled),
                )?;
                Ok(json!({"path":files::display(path)}))
            }
            "migration_import" | "migration_preview" => migration::run(
                &self.root,
                Path::new(string(args, "directory")?),
                command == "migration_preview",
                args["preview_id"].as_str(),
            ),
            _ => Err(Error::new(
                "unknown_command",
                format!("未知命令：{command}"),
            )),
        }?;
        if command != "undo_batch"
            && let Some(id) = data["operation_id"].as_str()
        {
            match store::operation_status(&self.root, id) {
                Ok((false, _)) => data["operation_id"] = Value::Null,
                Ok((true, available)) => data["undo_available"] = json!(available),
                Err(e) => tracing::warn!("批次状态读取失败: {e}"),
            }
        }
        summarize(&mut data, args);
        Ok(data)
    }
}

// Only free text typed into a multi-value editor uses delimiter syntax.
// JSON arrays from history, the agent, providers and tag tools pass through.
fn editor_values(key: &str, text: &str) -> Vec<String> {
    if text.is_empty() {
        return vec![];
    }
    if !matches!(
        key,
        "ARTIST" | "ALBUMARTIST" | "GENRE" | "COMPOSER" | "LYRICIST" | "CONDUCTOR" | "PERFORMER"
    ) {
        return vec![text.to_owned()];
    }
    let mut chars = text.chars().peekable();
    let mut values = Vec::new();
    let mut value = String::new();
    while let Some(c) = chars.next() {
        match c {
            '\\' if matches!(chars.peek(), Some('\\' | ';')) => value.push(chars.next().unwrap()),
            ';' => {
                if !value.trim().is_empty() {
                    values.push(value.trim().to_owned());
                }
                value.clear();
            }
            _ => value.push(c),
        }
    }
    if !value.trim().is_empty() {
        values.push(value.trim().to_owned());
    }
    values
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
    value["capabilities"] = exports::capabilities(value["format"].as_str().unwrap_or(""));
    value["file_size_bytes"] = json!(metadata.map(|metadata| metadata.len()));
    value["modified_unix_seconds"] = json!(modified);
    value["has_picture"] = json!(picture_count > 0);
    value["picture_count"] = json!(picture_count);
    Ok(value)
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
