use super::{Error, Options, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::Path;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Instance {
    pub(super) instance: String,
    pid: u32,
    session: u32,
    protocol: u32,
}

#[cfg(not(windows))]
pub(super) fn instances(_: &Path) -> Result<Vec<Instance>> {
    Ok(Vec::new())
}
#[cfg(not(windows))]
pub(super) fn execute(_: &Options, _: &Instance, _: &str, _: &Value) -> Result<Value> {
    Err(Error::new(
        "desktop_unavailable",
        "Riffden desktop requires Windows",
    ))
}

#[cfg(windows)]
pub(super) use win::{execute, instances};

#[cfg(windows)]
mod win {
    use super::*;
    use crate::cli::INTERRUPTED;
    use serde_json::json;
    use std::fs::{self, File, OpenOptions};
    use std::io::{Read, Write};
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use std::sync::atomic::Ordering;
    use std::{
        sync::{Arc, atomic::AtomicU8, mpsc},
        time::{Duration, Instant},
    };
    use windows_sys::Win32::Foundation::{CloseHandle, ERROR_PIPE_BUSY, STILL_ACTIVE};
    use windows_sys::Win32::System::Pipes::GetNamedPipeServerProcessId;
    use windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId;
    use windows_sys::Win32::System::Threading::{
        GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    const LIMIT: usize = 256 * 1024 * 1024;

    fn live(instance: &Instance) -> bool {
        let mut local_session = 0;
        let mut target_session = 0;
        let mut exit_code = 0;
        // Only consider processes in our Windows login session. A desktop
        // crash may leave its registration behind in the portable directory.
        unsafe {
            if ProcessIdToSessionId(std::process::id(), &mut local_session) == 0
                || local_session != instance.session
                || ProcessIdToSessionId(instance.pid, &mut target_session) == 0
                || target_session != local_session
            {
                return false;
            }
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, instance.pid);
            if handle.is_null() {
                return false;
            }
            let active =
                GetExitCodeProcess(handle, &mut exit_code) != 0 && exit_code == STILL_ACTIVE as u32;
            CloseHandle(handle);
            active
        }
    }

    pub(in crate::cli) fn instances(root: &Path) -> Result<Vec<Instance>> {
        let entries = match fs::read_dir(root.join("cache/desktop")) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e.into()),
        };
        let mut active = vec![];
        for entry in entries {
            let entry = entry?;
            let path = entry.path();
            if path.extension().is_none_or(|ext| ext != "json") {
                continue;
            }
            let Ok(bytes) = fs::read(path) else {
                continue;
            };
            let Ok(instance) = serde_json::from_slice::<Instance>(&bytes) else {
                continue;
            };
            if instance.instance.len() == 32
                && instance.instance.bytes().all(|b| b.is_ascii_hexdigit())
                && live(&instance)
            {
                active.push(instance);
            }
        }
        Ok(active)
    }

    fn connect(instance: &Instance) -> Result<File> {
        if instance.protocol != 1 {
            return Err(Error::new("protocol", "Unsupported desktop protocol"));
        }
        let path = format!(r"\\.\pipe\Riffden.v1.{}", instance.instance);
        let mut open = OpenOptions::new();
        // SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION
        open.read(true)
            .write(true)
            .security_qos_flags(0x0010_0000 | 0x0001_0000);
        for _ in 0..50 {
            match open.open(&path) {
                Ok(pipe) => {
                    let mut pid = 0;
                    // Validate against the OS before sending any settings or file paths.
                    if unsafe { GetNamedPipeServerProcessId(pipe.as_raw_handle(), &mut pid) } == 0
                        || pid != instance.pid
                    {
                        return Err(Error::new("protocol", "Unexpected pipe owner"));
                    }
                    return Ok(pipe);
                }
                Err(e)
                    if e.raw_os_error() == Some(ERROR_PIPE_BUSY as i32)
                        || e.kind() == std::io::ErrorKind::NotFound =>
                {
                    std::thread::sleep(Duration::from_millis(20));
                }
                Err(e) => return Err(Error::new("desktop_unavailable", e.to_string())),
            }
        }
        Err(Error::new(
            "desktop_unavailable",
            "Riffden desktop did not accept the connection",
        ))
    }

    enum Event {
        Progress(Value),
        Response(Result<Value>),
        CancelAck(bool),
    }
    fn exchange(
        instance: &Instance,
        message: Value,
        gate: &AtomicU8,
        events: &mpsc::Sender<Event>,
    ) -> Result<Value> {
        let mut pipe = connect(instance)?;
        let request = serde_json::to_vec(&message)?;
        if request.len() > LIMIT {
            return Err(Error::new("usage", "Desktop request exceeds 256 MiB"));
        }
        // Once submitted, a transport error cannot distinguish a completed
        // write from a lost response. Never retry it as a headless command.
        let unknown = |e: std::io::Error| Error::new("outcome_unknown", e.to_string());
        // Prevent a connect/timeout race from submitting a request later.
        gate.compare_exchange(0, 1, Ordering::AcqRel, Ordering::Acquire)
            .map_err(|_| Error::new("cancelled", "Request expired before submission"))?;
        pipe.write_all(&(request.len() as u32).to_le_bytes())
            .map_err(unknown)?;
        pipe.write_all(&request).map_err(unknown)?;
        loop {
            let mut prefix = [0u8; 4];
            pipe.read_exact(&mut prefix).map_err(unknown)?;
            let size = u32::from_le_bytes(prefix) as usize;
            if size == 0 || size > LIMIT {
                return Err(Error::new(
                    "outcome_unknown",
                    "Invalid desktop response length",
                ));
            }
            let mut bytes = vec![0; size];
            pipe.read_exact(&mut bytes).map_err(unknown)?;
            let frame: Value = serde_json::from_slice(&bytes)
                .map_err(|e| Error::new("outcome_unknown", e.to_string()))?;
            if let Some(progress) = frame.get("progress") {
                if events.send(Event::Progress(progress.clone())).is_err() {
                    return Err(Error::new("outcome_unknown", "Caller disconnected"));
                }
            } else {
                return Ok(frame);
            }
        }
    }

    pub(in crate::cli) fn execute(
        opt: &Options,
        instance: &Instance,
        command: &str,
        args: &Value,
    ) -> Result<Value> {
        let request = json!({"protocol":1,"command":command,"args":args,"request_id":opt.request,"task_id":opt.task,"progress":true});
        // Do not join blocking pipe operations on the CLI return path. The
        // process owns both handles and exits after printing a single receipt.
        let (send, recv) = mpsc::channel();
        let gate = Arc::new(AtomicU8::new(0));
        let (target, submit, tx) = (instance.clone(), gate.clone(), send.clone());
        std::thread::spawn(move || {
            let result = exchange(&target, request, &submit, &tx);
            let _ = tx.send(Event::Response(result));
        });
        let idle = Duration::from_millis(if command == "task_cancel" {
            opt.cancel_wait_ms
        } else {
            opt.desktop_idle_ms
        });
        let mut deadline = Instant::now() + idle;
        let mut last = None;
        let mut stopping = false;
        let mut acknowledged = false;
        loop {
            let wait = deadline
                .saturating_duration_since(Instant::now())
                .min(Duration::from_millis(100));
            match recv.recv_timeout(wait) {
                Ok(Event::Response(result)) => return result,
                Ok(Event::Progress(v)) => {
                    if last.as_ref() != Some(&v) {
                        if !stopping {
                            deadline = Instant::now() + idle;
                        }
                        if opt.progress {
                            eprintln!("{v}");
                        }
                        last = Some(v);
                    }
                }
                Ok(Event::CancelAck(ok)) => acknowledged = ok,
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Err(Error::new("outcome_unknown", "Connection interrupted"));
                }
                Err(mpsc::RecvTimeoutError::Timeout) => (),
            }
            let expired = Instant::now() >= deadline;
            if !stopping && (INTERRUPTED.load(Ordering::Relaxed) || expired) {
                if gate
                    .compare_exchange(0, 2, Ordering::AcqRel, Ordering::Acquire)
                    .is_ok()
                {
                    return Err(Error::new(
                        if expired {
                            "desktop_unavailable"
                        } else {
                            "cancelled"
                        },
                        "Request stopped before submission",
                    ));
                }
                if command == "task_cancel" || command.starts_with("task_") {
                    return Err(Error::new(
                        "outcome_unknown",
                        "No desktop control receipt. Check task status before continuing.",
                    ));
                }
                stopping = true;
                deadline = Instant::now() + Duration::from_millis(opt.cancel_wait_ms);
                let cancel = json!({"protocol":1,"command":"task_cancel","task_id":opt.task,
                    "request_id":music_tag_core::unique_id(),"args":{"request_id":opt.request}});
                let (target, tx) = (instance.clone(), send.clone());
                std::thread::spawn(move || {
                    let result = exchange(&target, cancel, &AtomicU8::new(0), &tx);
                    let _ = tx.send(Event::CancelAck(result.is_ok_and(|v| v["ok"] == true)));
                });
            } else if stopping && expired {
                let status = if acknowledged {
                    "Cancellation acknowledged but final result is missing."
                } else {
                    "No cancellation or final receipt."
                };
                return Err(Error::new(
                    "outcome_unknown",
                    format!(
                        "{status} Inspect the files and task before retrying. Nothing was replayed."
                    ),
                ));
            }
        }
    }
}
