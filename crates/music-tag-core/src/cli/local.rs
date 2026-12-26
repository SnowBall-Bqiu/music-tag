use super::{Error, INTERRUPTED, Options, Result, usage};
use music_tag_core::{Application, unique_id};
use serde_json::{Value, json};
use std::fs::{self, File, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::Duration;

// A headless workflow outlives any single CLI process. Markers only hold
// control state. No file contents, arguments or credentials are persisted.
struct Workflow {
    dir: PathBuf,
    id: String,
}

impl Workflow {
    fn open(options: &Options) -> Result<Self> {
        let id = options
            .task
            .as_deref()
            .ok_or_else(|| usage("Missing task ID"))?;
        if !id.starts_with("h-")
            || id.len() > 100
            || !id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
        {
            return Err(usage("Invalid task ID"));
        }
        let dir = directory(&options.root).join(id);
        if !fs::symlink_metadata(&dir)
            .is_ok_and(|meta| meta.is_dir() && !meta.file_type().is_symlink())
        {
            return Err(Error::new(
                "task_unknown",
                "Unknown task or incorrect --data-dir",
            ));
        }
        Ok(Self { dir, id: id.into() })
    }

    fn state(&self) -> &'static str {
        if self.dir.join("stopped").exists() {
            "stopped"
        } else if self.dir.join("closed").exists() {
            "closed"
        } else {
            "active"
        }
    }

    fn lock(&self) -> Result<File> {
        let mut options = OpenOptions::new();
        options.write(true).create(true).truncate(false);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options.share_mode(0);
        }
        let file = options
            .open(self.dir.join("running"))
            .map_err(|e| Error::new("busy", e.to_string()))?;
        #[cfg(target_os = "linux")]
        music_tag_core::try_exclusive_lock(&file)?;
        Ok(file)
    }
    fn acquire(&self) -> Result<File> {
        let file = self.lock()?;
        match self.state() {
            "stopped" => Err(Error::new("task_stopped", "Task was stopped")),
            "closed" => Err(Error::new("task_closed", "Task already ended")),
            _ => Ok(file),
        }
    }

    fn stop(&self) -> Result<()> {
        if self.state() == "active" {
            File::create(self.dir.join("stopped"))?;
        }
        Ok(())
    }

    fn status(&self) -> Value {
        json!({"ok":true,"data":{"task_id":self.id,"state":self.state()}})
    }
}

fn directory(root: &Path) -> PathBuf {
    root.join("cache").join("cli-tasks")
}

// Only remove our exact, terminal marker files. Renaming the directory
// first prevents an old task ID from becoming active while cleaning it.
fn expire_terminal(parent: &Path, retention: Duration) {
    let Ok(entries) = fs::read_dir(parent) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(id) = entry.file_name().into_string() else {
            continue;
        };
        let Some(suffix) = id.strip_prefix("h-") else {
            continue;
        };
        if suffix.is_empty()
            || suffix.len() > 98
            || !suffix.bytes().all(|b| b.is_ascii_digit() || b == b'-')
            || !entry.file_type().is_ok_and(|ty| ty.is_dir())
        {
            continue;
        }
        let task = Workflow {
            dir: entry.path(),
            id,
        };
        let state = task.state();
        if !matches!(state, "stopped" | "closed") {
            continue;
        }
        let Ok(meta) = fs::symlink_metadata(task.dir.join(state)) else {
            continue;
        };
        if !meta.is_file()
            || !meta
                .modified()
                .is_ok_and(|time| time.elapsed().is_ok_and(|age| age >= retention))
        {
            continue;
        }
        let Ok(guard) = task.lock() else { continue };
        let Ok(markers) = fs::read_dir(&task.dir) else {
            continue;
        };
        if !markers.into_iter().all(|entry| {
            entry.is_ok_and(|e| {
                e.file_type().is_ok_and(|ty| ty.is_file())
                    && matches!(
                        e.file_name().to_str(),
                        Some("running" | "stopped" | "closed")
                    )
            })
        }) {
            continue;
        }
        let retired = parent.join(format!(".retired-{}", unique_id()));
        // Windows forbids a directory rename with an exclusive handle open.
        // The terminal marker will reject any late acquire during the gap.
        drop(guard);
        if fs::rename(&task.dir, &retired).is_err() {
            continue;
        }
        for name in ["running", "stopped", "closed"] {
            let _ = fs::remove_file(retired.join(name));
        }
        let _ = fs::remove_dir(retired);
    }
}

pub(super) fn execute(opt: &Options, command: &str, args: &Value) -> Result<Value> {
    if command == "task_begin" {
        let id = format!("h-{}", unique_id());
        let parent = directory(&opt.root);
        fs::create_dir_all(&parent)?;
        expire_terminal(&parent, Duration::from_secs(7 * 24 * 60 * 60));
        fs::create_dir(parent.join(&id))?;
        return Ok(json!({"ok":true,"data":{"task_id":id,"state":"active"}}));
    }
    let workflow = opt.task.as_ref().map(|_| Workflow::open(opt)).transpose()?;
    let _guard = if let Some(task) = &workflow {
        match command {
            "task_cancel" => {
                task.stop()?;
                return Ok(task.status());
            }
            "task_status" => return Ok(task.status()),
            "task_end" => {
                if task.state() == "active" {
                    let _lock = task.acquire()?;
                    File::create(task.dir.join("closed"))?;
                }
                return Ok(task.status());
            }
            _ => Some(task.acquire()?),
        }
    } else {
        None
    };
    let app = Application::new(Some(opt.root.clone()))?;
    let input = json!({"command":command,"args":args,"request_id":opt.request,"compact_pictures":opt.compact_pictures}).to_string();
    if INTERRUPTED.load(Ordering::Relaxed) {
        if let Some(task) = &workflow {
            task.stop()?;
        }
        return Err(Error::new("cancelled", "Task cancelled"));
    }
    if workflow
        .as_ref()
        .is_some_and(|task| task.state() != "active")
    {
        return Err(Error::new("cancelled", "Task cancelled"));
    }
    std::thread::scope(|scope| {
        let (send, recv) = std::sync::mpsc::sync_channel(1);
        let worker = &app;
        scope.spawn(move || {
            let _ = send.send(worker.execute_json(&input));
        });
        let mut previous = Value::Null;
        loop {
            match recv.recv_timeout(Duration::from_millis(100)) {
                Ok(output) => {
                    let mut response: Value = serde_json::from_str(&output)?;
                    if INTERRUPTED.load(Ordering::Relaxed)
                        && let Some(task) = &workflow
                    {
                        task.stop()?;
                    }
                    if INTERRUPTED.load(Ordering::Relaxed)
                        || workflow
                            .as_ref()
                            .is_some_and(|task| task.state() == "stopped")
                    {
                        response["ok"] = Value::Bool(false);
                        if response["error"].is_null() {
                            response["error"] =
                                json!({"code":"cancelled","message":"Task stopped"});
                        }
                    }
                    return Ok(response);
                }
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                    return Err(Error::new(
                        "outcome_unknown",
                        "Core stopped without a result",
                    ));
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            }
            let interrupted = INTERRUPTED.load(Ordering::Relaxed);
            if interrupted && let Some(task) = &workflow {
                let _ = task.stop();
            }
            let stopping = interrupted
                || workflow
                    .as_ref()
                    .is_some_and(|task| task.state() == "stopped");
            if stopping || opt.progress {
                let control = if stopping { "cancel" } else { "task_progress" };
                let text = app.execute_json(
                    &json!({"command":control,"args":{"id":opt.request}}).to_string(),
                );
                if !stopping {
                    let snapshot: Value = serde_json::from_str(&text)?;
                    let progress = &snapshot["data"]["progress"];
                    if !progress.is_null() && progress != &previous {
                        eprintln!("{progress}");
                        previous = progress.clone();
                    }
                }
            }
        }
    })
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn running_task_blocks_another_command_but_can_be_stopped() {
        let dir = std::env::temp_dir().join(format!("riffden-task-{}", unique_id()));
        fs::create_dir(&dir).unwrap();
        let task = Workflow {
            dir,
            id: "h-test".to_owned(),
        };
        let guard = task.acquire().unwrap();
        assert_eq!(task.acquire().unwrap_err().code, "busy");
        task.stop().unwrap();
        drop(guard);
        assert_eq!(task.acquire().unwrap_err().code, "task_stopped");
        fs::remove_dir_all(task.dir).unwrap();
    }
}
