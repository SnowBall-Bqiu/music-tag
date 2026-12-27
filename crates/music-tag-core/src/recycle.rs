//! Recycle only explicitly requested regular files. There is no permanent-delete
//! API, shell command, wildcard expansion, recursive operation, or fallback here.
//!
//! Safety contract (Windows 8+, required by FOFX_RECYCLEONDELETE):
//! - SetOperationFlags requests recycling rather than permanent deletion.
//! - PreDeleteItem refuses an operation without TSF_DELETE_RECYCLE_IF_POSSIBLE.
//! - PostDeleteItem must supply the resulting Recycle Bin shell item to succeed.
//! - A missing original without that confirmation is uncertain and stops the batch.
//!
//! Microsoft documentation:
//! https://learn.microsoft.com/windows/win32/api/shobjidl_core/nf-shobjidl_core-ifileoperation-setoperationflags
//! https://learn.microsoft.com/windows/win32/api/shobjidl_core/nf-shobjidl_core-ifileoperationprogresssink-predeleteitem
//! https://learn.microsoft.com/windows/win32/api/shobjidl_core/nf-shobjidl_core-ifileoperationprogresssink-postdeleteitem

use crate::error::{Error, Result};
use serde_json::Value;
#[cfg(windows)]
use serde_json::json;
use std::sync::atomic::AtomicBool;
#[cfg(windows)]
use std::sync::atomic::Ordering;

/// The caller authorizes the selection via the desktop confirmation or an
/// explicit recycle command. History backups and sidecars are preserved.
pub fn recycle(paths: &[String], args: &Value, cancelled: &AtomicBool) -> Result<Value> {
    if paths.is_empty() || paths.len() > 1000 {
        return Err(Error::new("recycle", "请明确选择 1–1000 个文件送入回收站"));
    }
    #[cfg(windows)]
    {
        let mut versions = std::collections::BTreeMap::new();
        let mut revisions = std::collections::BTreeMap::new();
        for (key, map) in [
            ("source_versions", &mut versions),
            ("edit_revisions", &mut revisions),
        ] {
            if let Some(value) = args.get(key) {
                *map = serde_json::from_value::<std::collections::BTreeMap<String, String>>(
                    value.clone(),
                )?;
                if paths
                    .iter()
                    .any(|path| map.get(path).is_none_or(String::is_empty))
                {
                    return Err(Error::new("argument", "每个提交路径都需要对应的预览版本"));
                }
            }
        }
        let progress = crate::progress::Progress::current();
        // IFileOperation is STA-only. The application's worker may be an MTA or
        // have no COM apartment, so use a fresh, joined thread for the full job.
        std::thread::scope(|scope| {
            scope.spawn(|| {
                let _context = progress.as_ref().map(|progress| progress.enter());
                windows::run(paths, &versions, &revisions, cancelled)
            }).join().unwrap_or_else(|_| {
                Ok(json!({"succeeded":[],"failed":[],"uncertain":paths.iter().map(|path|
                    json!({"path":path,"message":"回收线程异常终止，无法确认文件状态；请先检查原路径和回收站。"})).collect::<Vec<_>>(),
                    "cancelled":cancelled.load(Ordering::Relaxed)}))
            })
        })
    }
    #[cfg(not(windows))]
    {
        let _ = (args, cancelled);
        Err(Error::new("platform", "仅支持通过 Windows 回收站移除文件"))
    }
}

#[cfg(windows)]
mod windows {
    use super::*;
    use crate::files::{WindowsFileInformation as FileInfo, windows_file_information};
    use std::{
        collections::HashSet,
        ffi::c_void,
        fs::{self, File, OpenOptions},
        os::windows::{
            ffi::OsStrExt,
            fs::{MetadataExt, OpenOptionsExt},
        },
        path::{Component, Path, PathBuf},
        ptr,
        sync::atomic::{AtomicI32, AtomicU32, fence},
    };

    type Hr = i32;
    const E_ABORT: Hr = 0x80004004u32 as i32;
    const E_POINTER: Hr = 0x80004003u32 as i32;
    const E_NOINTERFACE: Hr = 0x80004002u32 as i32;
    const E_FAIL: Hr = 0x80004005u32 as i32;
    const RECYCLE_FLAG: u32 = 0x80;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;

    #[repr(C)]
    #[derive(PartialEq, Eq)]
    struct Guid {
        a: u32,
        b: u16,
        c: u16,
        d: [u8; 8],
    }
    const IID_UNKNOWN: Guid = Guid {
        a: 0,
        b: 0,
        c: 0,
        d: [0xc0, 0, 0, 0, 0, 0, 0, 0x46],
    };
    const IID_SINK: Guid = Guid {
        a: 0x04b0f1a7,
        b: 0x9490,
        c: 0x44bc,
        d: [0x96, 0xe1, 0x42, 0x96, 0xa3, 0x12, 0x52, 0xe2],
    };
    const IID_SHELL_ITEM: Guid = Guid {
        a: 0x43826d1e,
        b: 0xe718,
        c: 0x42ee,
        d: [0xbc, 0x55, 0xa1, 0xe2, 0x61, 0xc3, 0x7b, 0xfe],
    };
    const IID_FILE_OPERATION: Guid = Guid {
        a: 0x947aab5f,
        b: 0x0a5c,
        c: 0x4c13,
        d: [0xb4, 0xd6, 0x4b, 0xf7, 0x83, 0x6f, 0xc9, 0xf8],
    };
    const CLSID_FILE_OPERATION: Guid = Guid {
        a: 0x3ad05575,
        b: 0x8857,
        c: 0x4850,
        d: [0x92, 0x77, 0x11, 0xb8, 0x5b, 0xdb, 0x8e, 0x09],
    };

    #[repr(C)]
    struct UnknownVtbl {
        query: unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> Hr,
        add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
        release: unsafe extern "system" fn(*mut c_void) -> u32,
    }
    #[repr(C)]
    struct OperationVtbl {
        unknown: UnknownVtbl,
        advise_unadvise: [usize; 2],
        set_flags: unsafe extern "system" fn(*mut c_void, u32) -> Hr,
        other_state_and_copy_methods: [usize; 12],
        delete_item: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut c_void) -> Hr,
        delete_items_new_item: [usize; 2],
        perform: unsafe extern "system" fn(*mut c_void) -> Hr,
        aborted: unsafe extern "system" fn(*mut c_void, *mut i32) -> Hr,
    }
    #[repr(C)]
    struct ShellVtbl {
        unknown: UnknownVtbl,
        bind_parent: [usize; 2],
        display_name: unsafe extern "system" fn(*mut c_void, u32, *mut *mut u16) -> Hr,
        attributes_compare: [usize; 2],
    }
    struct ComPtr(*mut c_void);
    impl Drop for ComPtr {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    let v = *(self.0 as *const *const UnknownVtbl);
                    ((*v).release)(self.0);
                }
            }
        }
    }
    struct Apartment;
    impl Apartment {
        fn enter() -> Result<Self> {
            let hr = unsafe { CoInitializeEx(ptr::null_mut(), 0x2 | 0x4) };
            if hr < 0 {
                return Err(Error::new(
                    "recycle",
                    format!(
                        "无法初始化回收站 STA 环境（0x{:08X}），未移除文件",
                        hr as u32
                    ),
                ));
            }
            // RtlGetVersion returns the real OS version, unaffected by manifests.
            let mut info = Version {
                size: std::mem::size_of::<Version>() as u32,
                major: 0,
                minor: 0,
                build: 0,
                platform: 0,
                service: [0; 128],
            };
            let status = unsafe { RtlGetVersion(&mut info) };
            if status < 0 || info.major < 6 || (info.major == 6 && info.minor < 2) {
                unsafe {
                    CoUninitialize();
                }
                return Err(Error::new(
                    "recycle",
                    "无法确认 Windows 8 以上回收保证，拒绝移除文件",
                ));
            }
            Ok(Self)
        }
    }
    impl Drop for Apartment {
        fn drop(&mut self) {
            unsafe {
                CoUninitialize();
            }
        }
    }
    #[repr(C)]
    struct Version {
        size: u32,
        major: u32,
        minor: u32,
        build: u32,
        platform: u32,
        service: [u16; 128],
    }
    impl FileInfo {
        fn identity_matches(&self, other: &Self) -> bool {
            self.volume == other.volume
                && self.index_high == other.index_high
                && self.index_low == other.index_low
                && self.size_high == other.size_high
                && self.size_low == other.size_low
                && self.modified == other.modified
                && other.attributes & (FILE_ATTRIBUTE_REPARSE_POINT | 0x1) == 0
        }
    }
    fn information(file: &File) -> Result<FileInfo> {
        windows_file_information(file)
            .map_err(|_| Error::new("recycle", "无法确认文件身份，拒绝移除"))
    }
    fn open_shared(path: &Path) -> std::io::Result<File> {
        OpenOptions::new()
            .read(true)
            .share_mode(1 | 2 | 4)
            .open(path)
    }

    #[link(name = "ole32")]
    unsafe extern "system" {
        fn CoInitializeEx(reserved: *mut c_void, mode: u32) -> Hr;
        fn CoUninitialize();
        fn CoCreateInstance(
            class: *const Guid,
            outer: *mut c_void,
            context: u32,
            iid: *const Guid,
            result: *mut *mut c_void,
        ) -> Hr;
        fn CoTaskMemFree(memory: *mut c_void);
    }
    #[link(name = "shell32")]
    unsafe extern "system" {
        fn SHCreateItemFromParsingName(
            path: *const u16,
            context: *mut c_void,
            iid: *const Guid,
            result: *mut *mut c_void,
        ) -> Hr;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetDriveTypeW(root: *const u16) -> u32;
    }
    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn RtlGetVersion(info: *mut Version) -> i32;
    }

    struct Spec {
        path: PathBuf,
        display: String,
        identity: FileInfo,
        _handle: File,
    }
    fn prepare(raw: &str, version: Option<&String>, revision: Option<&String>) -> Result<Spec> {
        if raw.is_empty() || raw.contains(['\0', '*', '?']) && !raw.starts_with(r"\\?\") {
            return Err(Error::new(
                "recycle",
                "需要明确的普通文件绝对路径，不接受通配符",
            ));
        }
        let raw = raw.strip_prefix(r"\\?\").unwrap_or(raw);
        let bytes = raw.as_bytes();
        if bytes.len() < 3
            || !bytes[0].is_ascii_alphabetic()
            || bytes[1] != b':'
            || !matches!(bytes[2], b'\\' | b'/')
            || raw[2..].contains([':', '*', '?', '\0'])
        {
            return Err(Error::new(
                "recycle",
                "只接受本机固定磁盘的绝对文件路径，不接受网络、设备或数据流路径",
            ));
        }
        let path = Path::new(raw);
        if path
            .components()
            .any(|part| matches!(part, Component::ParentDir | Component::CurDir))
        {
            return Err(Error::new("recycle", "回收路径不能包含 . 或 .."));
        }
        // Never recycle through a symlink, mount point, cloud placeholder or
        // directory junction: canonicalizing alone would silently follow it.
        for ancestor in path.ancestors() {
            if fs::symlink_metadata(ancestor)?.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
            {
                return Err(Error::new(
                    "recycle",
                    "路径包含重解析点/链接，无法保证回收目标，已拒绝",
                ));
            }
        }
        if !fs::symlink_metadata(path)?.is_file() {
            return Err(Error::new(
                "recycle",
                "只允许送普通文件到回收站，不处理目录",
            ));
        }
        let canonical = fs::canonicalize(path)?;
        let display = crate::files::display(&canonical);
        let path = PathBuf::from(&display);
        let drive = display
            .get(..3)
            .filter(|value| value.as_bytes().get(1) == Some(&b':'))
            .ok_or_else(|| Error::new("recycle", "无法确定文件所在固定磁盘"))?;
        let drive = drive.encode_utf16().chain(Some(0)).collect::<Vec<_>>();
        if unsafe { GetDriveTypeW(drive.as_ptr()) } != 3 {
            return Err(Error::new(
                "recycle",
                "非固定磁盘无法保证回收站可用，已拒绝移除",
            ));
        }
        let handle = open_shared(&path)?;
        let identity = information(&handle)?;
        if let Some(expected) = revision
            && crate::files::edit_revision(&handle, &handle.metadata()?)? != *expected
        {
            return Err(Error::new(
                "stale_preview",
                "选中文件已变化，请重新读取后再回收。",
            ));
        }
        if let Some(expected) = version
            && crate::files::preview_version(&path)? != *expected
        {
            return Err(Error::new(
                "stale_preview",
                "选中文件已变化，请重新读取后再回收。",
            ));
        }
        crate::files::validate_mutable_audio(&path)?;
        if identity.attributes & (FILE_ATTRIBUTE_REPARSE_POINT | 0x10) != 0 {
            return Err(Error::new("recycle", "文件不是可安全回收的普通文件"));
        }
        Ok(Spec {
            path,
            display,
            identity,
            _handle: handle,
        })
    }

    pub(super) fn run(
        paths: &[String],
        versions: &std::collections::BTreeMap<String, String>,
        revisions: &std::collections::BTreeMap<String, String>,
        cancelled: &AtomicBool,
    ) -> Result<Value> {
        let _apartment = Apartment::enter()?;
        let mut succeeded = Vec::new();
        let mut failed = Vec::new();
        let mut uncertain = Vec::new();
        let mut seen = HashSet::new();
        let mut skipped = Vec::new();
        let progress = crate::progress::Scope::new("recycle", Some(paths.len()));
        for raw in paths {
            if cancelled.load(Ordering::Relaxed) {
                break;
            }
            let _item = progress.item(raw);
            if !seen.insert(crate::store::path_key(raw)) {
                skipped.push(json!({"path":raw,"status":"duplicate","code":"duplicate","message":"本批次已处理相同路径"}));
                continue;
            }
            let spec = match prepare(raw, versions.get(raw), revisions.get(raw)) {
                Ok(spec) => spec,
                Err(error) => {
                    failed.push(json!({"path":raw,"code":error.code,"message":error.message}));
                    continue;
                }
            };
            match recycle_one(&spec, cancelled) {
                Ok(Outcome::Recycled) => succeeded.push(json!(spec.display)),
                Ok(Outcome::Failed(message)) => {
                    failed.push(json!({"path":spec.display,"message":message}))
                }
                Ok(Outcome::Uncertain(message)) => {
                    uncertain.push(json!({"path":spec.display,"message":message}));
                    break;
                }
                Err(error) => failed.push(json!({"path":spec.display,"message":error.message})),
            }
        }
        Ok(
            json!({"succeeded":succeeded,"skipped":skipped,"failed":failed,"uncertain":uncertain,"cancelled":cancelled.load(Ordering::Relaxed)}),
        )
    }
    enum Outcome {
        Recycled,
        Failed(String),
        Uncertain(String),
    }
    fn recycle_one(spec: &Spec, cancelled: &AtomicBool) -> Result<Outcome> {
        let mut operation = ptr::null_mut();
        let hr = unsafe {
            CoCreateInstance(
                &CLSID_FILE_OPERATION,
                ptr::null_mut(),
                1,
                &IID_FILE_OPERATION,
                &mut operation,
            )
        };
        if hr < 0 || operation.is_null() {
            return Err(hr_error("无法创建回收操作", hr));
        }
        let operation = ComPtr(operation);
        let vtable = unsafe { &**(operation.0 as *const *const OperationVtbl) };
        // No ALLOWUNDO-only fallback. RECYCLEONDELETE is mandatory on Windows8+.
        // No elevation, recursion, connected items, or permanent-delete retry.
        let flags =
            0x00080000 | 0x00100000 | 0x20000000 | 0x0400 | 0x0010 | 0x0004 | 0x1000 | 0x2000;
        let hr = unsafe { (vtable.set_flags)(operation.0, flags) };
        if hr < 0 {
            return Err(hr_error("系统未接受回收保证标志，已拒绝移除", hr));
        }
        let mut item = ptr::null_mut();
        let wide = spec
            .path
            .as_os_str()
            .encode_wide()
            .chain(Some(0))
            .collect::<Vec<_>>();
        let hr = unsafe {
            SHCreateItemFromParsingName(wide.as_ptr(), ptr::null_mut(), &IID_SHELL_ITEM, &mut item)
        };
        if hr < 0 || item.is_null() {
            return Err(hr_error("无法取得明确的文件对象", hr));
        }
        let item = ComPtr(item);
        let sink = SinkOwner(Box::into_raw(Box::new(Sink {
            vtable: &SINK_VTABLE,
            refs: AtomicU32::new(1),
            cancelled,
            expected_path: spec.path.clone(),
            expected_key: spec.display.to_lowercase(),
            identity: spec.identity,
            blocked: AtomicU32::new(0),
            posted: AtomicBool::new(false),
            recycled: AtomicBool::new(false),
            result: AtomicI32::new(E_FAIL),
        })));
        let hr = unsafe { (vtable.delete_item)(operation.0, item.0, sink.0.cast()) };
        if hr < 0 {
            return Err(hr_error("回收操作未能入队，文件未移除", hr));
        }
        if cancelled.load(Ordering::Relaxed) {
            return Ok(Outcome::Failed("已取消，文件未移除".into()));
        }
        let performed = unsafe { (vtable.perform)(operation.0) };
        let mut aborted = 0;
        let abort_hr = unsafe { (vtable.aborted)(operation.0, &mut aborted) };
        // Release the operation before reading callback state; no sink reference
        // escapes the joined STA thread or outlives the borrowed cancel flag.
        drop(operation);
        let state = unsafe { &*sink.0 };
        let original = fs::symlink_metadata(&spec.path);
        if state.posted.load(Ordering::Acquire)
            && state.result.load(Ordering::Acquire) >= 0
            && state.recycled.load(Ordering::Acquire)
            && matches!(&original,Err(error)if error.kind()==std::io::ErrorKind::NotFound)
        {
            return Ok(Outcome::Recycled);
        }
        let unchanged = open_shared(&spec.path)
            .ok()
            .and_then(|file| information(&file).ok())
            .is_some_and(|info| spec.identity.identity_matches(&info));
        if unchanged {
            let message = match state.blocked.load(Ordering::Acquire) {
                1 => "已取消，文件仍在原路径".to_owned(),
                2 => "系统未保证该文件可回收，已阻止移除；不会改为永久删除".to_owned(),
                3 => "Shell 返回的目标与明确请求不一致，已阻止移除".to_owned(),
                4 => "文件身份或内容已变化，已阻止移除".to_owned(),
                _ if state.posted.load(Ordering::Acquire) => {
                    hresult_message(state.result.load(Ordering::Acquire))
                }
                _ if performed < 0 => hresult_message(performed),
                _ if abort_hr < 0 || aborted != 0 => {
                    "回收操作被系统或用户中止，文件仍在原路径".to_owned()
                }
                _ => "系统未确认回收成功，文件仍在原路径".to_owned(),
            };
            Ok(Outcome::Failed(message))
        } else {
            Ok(Outcome::Uncertain("无法同时确认原文件状态与回收站中的新项目，已停止后续文件；请检查原路径和 Windows 回收站后再操作。".into()))
        }
    }
    fn hr_error(action: &str, hr: Hr) -> Error {
        Error::new("recycle", format!("{action}：{}", hresult_message(hr)))
    }
    fn hresult_message(hr: Hr) -> String {
        match hr as u32 {
            0x80270036 => "此位置回收功能不可用，已拒绝永久删除".into(),
            0x80270037 => "文件超过回收站大小限制，已拒绝永久删除".into(),
            0x80270038 => "路径超过回收站支持的长度，已拒绝永久删除".into(),
            0x8027003a => "回收站不可用，已拒绝永久删除".into(),
            0x80270000 | 0x80270001 | 0x80004004 | 0x800704c7 => {
                "回收操作已中止，未改为永久删除".into()
            }
            0x80270002 | 0x80070005 | 0x80270021 => "权限不足，文件未回收".into(),
            0x80270027 | 0x80070020 => "文件正被其它程序使用，未回收".into(),
            _ => format!("回收操作未确认完成（HRESULT 0x{:08X}）", hr as u32),
        }
    }

    #[repr(C)]
    struct Sink {
        vtable: *const SinkVtbl,
        refs: AtomicU32,
        cancelled: *const AtomicBool,
        expected_path: PathBuf,
        expected_key: String,
        identity: FileInfo,
        blocked: AtomicU32,
        posted: AtomicBool,
        recycled: AtomicBool,
        result: AtomicI32,
    }
    struct SinkOwner(*mut Sink);
    impl Drop for SinkOwner {
        fn drop(&mut self) {
            unsafe {
                sink_release(self.0.cast());
            }
        }
    }
    #[repr(C)]
    struct SinkVtbl {
        unknown: UnknownVtbl,
        start: unsafe extern "system" fn(*mut c_void) -> Hr,
        finish: unsafe extern "system" fn(*mut c_void, Hr) -> Hr,
        pre_rename: unsafe extern "system" fn(*mut c_void, u32, *mut c_void, *const u16) -> Hr,
        post_rename: unsafe extern "system" fn(
            *mut c_void,
            u32,
            *mut c_void,
            *const u16,
            Hr,
            *mut c_void,
        ) -> Hr,
        pre_move:
            unsafe extern "system" fn(*mut c_void, u32, *mut c_void, *mut c_void, *const u16) -> Hr,
        post_move: unsafe extern "system" fn(
            *mut c_void,
            u32,
            *mut c_void,
            *mut c_void,
            *const u16,
            Hr,
            *mut c_void,
        ) -> Hr,
        pre_copy:
            unsafe extern "system" fn(*mut c_void, u32, *mut c_void, *mut c_void, *const u16) -> Hr,
        post_copy: unsafe extern "system" fn(
            *mut c_void,
            u32,
            *mut c_void,
            *mut c_void,
            *const u16,
            Hr,
            *mut c_void,
        ) -> Hr,
        pre_delete: unsafe extern "system" fn(*mut c_void, u32, *mut c_void) -> Hr,
        post_delete:
            unsafe extern "system" fn(*mut c_void, u32, *mut c_void, Hr, *mut c_void) -> Hr,
        pre_new: unsafe extern "system" fn(*mut c_void, u32, *mut c_void, *const u16) -> Hr,
        post_new: unsafe extern "system" fn(
            *mut c_void,
            u32,
            *mut c_void,
            *const u16,
            *const u16,
            u32,
            Hr,
            *mut c_void,
        ) -> Hr,
        progress: unsafe extern "system" fn(*mut c_void, u32, u32) -> Hr,
        reset: unsafe extern "system" fn(*mut c_void) -> Hr,
        pause: unsafe extern "system" fn(*mut c_void) -> Hr,
        resume: unsafe extern "system" fn(*mut c_void) -> Hr,
    }
    static SINK_VTABLE: SinkVtbl = SinkVtbl {
        unknown: UnknownVtbl {
            query: sink_query,
            add_ref: sink_add_ref,
            release: sink_release,
        },
        start: sink_start,
        finish: sink_finish,
        pre_rename: reject_name,
        post_rename: reject_post_name,
        pre_move: reject_move,
        post_move: reject_post_move,
        pre_copy: reject_move,
        post_copy: reject_post_move,
        pre_delete,
        post_delete,
        pre_new: reject_name,
        post_new: reject_post_new,
        progress: sink_progress,
        reset: sink_ok,
        pause: sink_ok,
        resume: sink_ok,
    };
    unsafe extern "system" fn sink_query(
        this: *mut c_void,
        iid: *const Guid,
        out: *mut *mut c_void,
    ) -> Hr {
        if iid.is_null() || out.is_null() {
            return E_POINTER;
        }
        unsafe {
            *out = ptr::null_mut();
            if *iid == IID_UNKNOWN || *iid == IID_SINK {
                *out = this;
                sink_add_ref(this);
                0
            } else {
                E_NOINTERFACE
            }
        }
    }
    unsafe extern "system" fn sink_add_ref(this: *mut c_void) -> u32 {
        unsafe { (&*(this as *mut Sink)).refs.fetch_add(1, Ordering::Relaxed) + 1 }
    }
    unsafe extern "system" fn sink_release(this: *mut c_void) -> u32 {
        let refs = unsafe { (&*(this as *mut Sink)).refs.fetch_sub(1, Ordering::Release) };
        if refs == 1 {
            fence(Ordering::Acquire);
            unsafe {
                drop(Box::from_raw(this as *mut Sink));
            }
            0
        } else {
            refs - 1
        }
    }
    unsafe extern "system" fn sink_start(this: *mut c_void) -> Hr {
        unsafe { cancel_result(&*(this as *mut Sink)) }
    }
    unsafe extern "system" fn sink_finish(_: *mut c_void, _: Hr) -> Hr {
        0
    }
    unsafe extern "system" fn sink_progress(this: *mut c_void, _: u32, _: u32) -> Hr {
        unsafe { cancel_result(&*(this as *mut Sink)) }
    }
    unsafe extern "system" fn sink_ok(_: *mut c_void) -> Hr {
        0
    }
    fn cancel_result(sink: &Sink) -> Hr {
        if unsafe { (*sink.cancelled).load(Ordering::Relaxed) } {
            sink.blocked.store(1, Ordering::Release);
            E_ABORT
        } else {
            0
        }
    }
    unsafe extern "system" fn pre_delete(this: *mut c_void, flags: u32, item: *mut c_void) -> Hr {
        let sink = unsafe { &*(this as *mut Sink) };
        if cancel_result(sink) < 0 {
            return E_ABORT;
        }
        if flags & RECYCLE_FLAG == 0 {
            sink.blocked.store(2, Ordering::Release);
            return E_ABORT;
        }
        let path = unsafe { shell_path(item) };
        if path
            .as_deref()
            .map(|path| {
                path.trim_start_matches(r"\\?\")
                    .replace('/', "\\")
                    .to_lowercase()
            })
            .as_deref()
            != Some(&sink.expected_key)
        {
            sink.blocked.store(3, Ordering::Release);
            return E_ABORT;
        }
        if !open_shared(&sink.expected_path)
            .ok()
            .and_then(|file| information(&file).ok())
            .is_some_and(|info| sink.identity.identity_matches(&info))
        {
            sink.blocked.store(4, Ordering::Release);
            return E_ABORT;
        }
        0
    }
    unsafe extern "system" fn post_delete(
        this: *mut c_void,
        _: u32,
        _: *mut c_void,
        result: Hr,
        new: *mut c_void,
    ) -> Hr {
        let sink = unsafe { &*(this as *mut Sink) };
        sink.result.store(result, Ordering::Release);
        sink.recycled
            .store(result >= 0 && !new.is_null(), Ordering::Release);
        sink.posted.store(true, Ordering::Release);
        if result >= 0 && new.is_null() {
            E_ABORT
        } else {
            0
        }
    }
    unsafe fn shell_path(item: *mut c_void) -> Option<String> {
        if item.is_null() {
            return None;
        }
        let v = unsafe { &**(item as *const *const ShellVtbl) };
        let mut wide = ptr::null_mut();
        if unsafe { (v.display_name)(item, 0x80058000, &mut wide) } < 0 || wide.is_null() {
            return None;
        }
        let mut length = 0;
        while length < 32768 && unsafe { *wide.add(length) } != 0 {
            length += 1;
        }
        let text = if length < 32768 {
            String::from_utf16(unsafe { std::slice::from_raw_parts(wide, length) }).ok()
        } else {
            None
        };
        unsafe {
            CoTaskMemFree(wide.cast());
        }
        text
    }
    unsafe extern "system" fn reject_name(
        _: *mut c_void,
        _: u32,
        _: *mut c_void,
        _: *const u16,
    ) -> Hr {
        E_ABORT
    }
    unsafe extern "system" fn reject_post_name(
        _: *mut c_void,
        _: u32,
        _: *mut c_void,
        _: *const u16,
        _: Hr,
        _: *mut c_void,
    ) -> Hr {
        E_ABORT
    }
    unsafe extern "system" fn reject_move(
        _: *mut c_void,
        _: u32,
        _: *mut c_void,
        _: *mut c_void,
        _: *const u16,
    ) -> Hr {
        E_ABORT
    }
    unsafe extern "system" fn reject_post_move(
        _: *mut c_void,
        _: u32,
        _: *mut c_void,
        _: *mut c_void,
        _: *const u16,
        _: Hr,
        _: *mut c_void,
    ) -> Hr {
        E_ABORT
    }
    unsafe extern "system" fn reject_post_new(
        _: *mut c_void,
        _: u32,
        _: *mut c_void,
        _: *const u16,
        _: *const u16,
        _: u32,
        _: Hr,
        _: *mut c_void,
    ) -> Hr {
        E_ABORT
    }
}
