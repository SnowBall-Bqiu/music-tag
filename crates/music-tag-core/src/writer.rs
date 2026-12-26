//! Coordinate portable installations and standalone writers.
use crate::error::{Error, Result};
use serde_json::Value;
#[cfg(windows)]
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::fs::{File, OpenOptions};
#[cfg(windows)]
use std::os::windows::{
    fs::OpenOptionsExt,
    io::{FromRawHandle, OwnedHandle},
};
use std::path::Path;
#[cfg(windows)]
use windows_sys::Win32::{
    Foundation::{ERROR_ALREADY_EXISTS, GetLastError},
    System::Threading::CreateMutexW,
};

#[cfg(windows)]
pub(crate) fn lease(root: &Path, name: &str) -> Result<File> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .share_mode(1) // FILE_SHARE_READ, matching the desktop session lease
        .open(root.join("cache").join(name))
        .map_err(|err| match err.raw_os_error() {
            Some(32) => Error::new("busy", "另一进程正在处理此数据目录中的修改"),
            _ => err.into(),
        })
}

/// Hold a nonblocking flock until the owning file description is closed.
/// Also used for the per-task running marker in the CLI.
#[cfg(target_os = "linux")]
pub fn try_exclusive_lock(file: &File) -> Result<()> {
    use std::os::fd::AsRawFd;
    // SAFETY: the borrowed File keeps this descriptor open for the call.
    if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 {
        return Ok(());
    }
    let error = std::io::Error::last_os_error();
    if error.kind() == std::io::ErrorKind::WouldBlock {
        return Err(Error::new("busy", "另一进程正在使用该任务或目录"));
    }
    Err(error.into())
}

#[cfg(target_os = "linux")]
fn lease(root: &Path, name: &str) -> Result<File> {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join("cache").join(name))?;
    try_exclusive_lock(&file)?;
    Ok(file)
}

#[cfg(windows)]
type Reservation = OwnedHandle;
#[cfg(target_os = "linux")]
type Reservation = File;

#[cfg(test)]
pub(crate) fn acquire(root: &Path, args: &Value) -> Result<(File, Vec<Reservation>)> {
    acquire_planned(root, args, "").map(|w| (w._lease, w._reservations))
}
pub(crate) struct Writer {
    _lease: File,
    _reservations: Vec<Reservation>,
    pub automatic: std::collections::HashMap<String, std::path::PathBuf>,
}

pub(crate) fn acquire_planned(root: &Path, args: &Value, command: &str) -> Result<Writer> {
    let writer = mutation_lease(root)?;
    let plan = crate::exports::targets(root, command, args)?;
    let outputs = plan.iter().map(|row| row.path.clone()).collect::<Vec<_>>();
    let reservations = reserve_all(args, &outputs)?;
    let automatic = plan
        .into_iter()
        .filter(|row| row.automatic)
        .map(|row| (row.source, row.path))
        .collect();
    Ok(Writer {
        _lease: writer,
        _reservations: reservations,
        automatic,
    })
}

pub(crate) fn mutation_lease(root: &Path) -> Result<File> {
    lease(root, "mutation.lock")
}

// Different --data-dir values can still refer to the same album. Reserve
// source and destination directories, including same-name lyric and art files.
// A failed acquisition drops all reservations made by that call.
pub(crate) fn reserve_directories(args: &Value) -> Result<Vec<Reservation>> {
    reserve_all(args, &[])
}
fn reserve_all(args: &Value, outputs: &[std::path::PathBuf]) -> Result<Vec<Reservation>> {
    let mut directories = BTreeSet::new();
    let mut add = |value: &Value| {
        if let Some(parent) = value.as_str().and_then(|path| Path::new(path).parent()) {
            #[cfg(windows)]
            {
                let canonical = std::fs::canonicalize(parent)
                    .or_else(|_| std::path::absolute(parent))
                    .unwrap_or_else(|_| parent.to_owned());
                directories.insert(crate::files::display(&canonical).to_lowercase());
            }
            #[cfg(target_os = "linux")]
            {
                // Organization can create the destination directory later.
                // Lock the closest existing parent without creating files in an album.
                let parent = if parent.as_os_str().is_empty() {
                    Path::new(".")
                } else {
                    parent
                };
                if let Some(directory) = parent.ancestors().find(|path| path.is_dir()) {
                    directories.insert(
                        std::fs::canonicalize(directory).unwrap_or_else(|_| directory.to_owned()),
                    );
                }
            }
        }
    };
    for output in outputs {
        // Never create a missing parent during reservation or validation.
        add(&Value::String(crate::files::display(output)));
    }
    add(&args["path"]);
    for key in ["paths", "items", "matches"] {
        if let Some(rows) = args[key].as_array() {
            for item in rows {
                add(item);
                add(&item["path"]);
                add(&item["from"]);
                add(&item["to"]);
                add(&item["sidecar"]);
                for path in item["outputs"].as_array().into_iter().flatten() {
                    add(path);
                }
            }
        }
    }
    let mut reservations = Vec::with_capacity(directories.len());
    for directory in directories {
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::fs::OpenOptionsExt;
            let file = OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_DIRECTORY)
                .open(directory)?;
            try_exclusive_lock(&file)?;
            reservations.push(file);
        }
        #[cfg(windows)]
        {
            let digest = Sha256::digest(directory.as_bytes());
            let name: Vec<u16> = format!("Local\\Riffden.Writer.{digest:x}\0")
                .encode_utf16()
                .collect();
            // Existence is the reservation. We never take thread-affine mutex
            // ownership, so dropping the handles also works on cancellation.
            let (handle, exists) = unsafe {
                let handle = CreateMutexW(std::ptr::null(), 0, name.as_ptr());
                (handle, GetLastError() == ERROR_ALREADY_EXISTS)
            };
            if handle.is_null() {
                return Err(std::io::Error::last_os_error().into());
            }
            reservations.push(unsafe { OwnedHandle::from_raw_handle(handle) });
            if exists {
                return Err(Error::new("busy", "另一进程正在修改同目录的文件"));
            }
        }
    }
    Ok(reservations)
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use serde_json::json;
    use std::fs;

    #[test]
    fn linux_writer_reserves_state_and_album_until_dropped() {
        let dir = std::env::temp_dir().join(format!("riffden-writer-{}", crate::unique_id()));
        fs::create_dir(&dir).unwrap();
        let root = dir.join("state");
        let other = dir.join("second");
        let album = dir.join("Album");
        let alias = dir.join("Alias");
        fs::create_dir_all(root.join("cache")).unwrap();
        fs::create_dir_all(other.join("cache")).unwrap();
        fs::create_dir(&album).unwrap();
        std::os::unix::fs::symlink(&album, &alias).unwrap();
        let paths = json!({"paths":[album.join("a.mp3"), alias.join("b.mp3")]});
        let lease = acquire(&root, &paths).unwrap();
        assert_eq!(lease.1.len(), 1);
        assert_eq!(acquire(&root, &Value::Null).unwrap_err().code, "busy");
        let target = json!({"items":[{"to":alias.join("new/song.flac")}]});
        assert_eq!(acquire(&other, &target).unwrap_err().code, "busy");
        assert!(!album.join("new").exists());
        drop(lease);
        drop(acquire(&other, &target).unwrap());
        fs::remove_dir_all(dir).unwrap();
    }
}
