use super::*;
use libloading::Library;
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::path::PathBuf;
use std::ptr::NonNull;
use std::sync::{Arc, Mutex};

#[cfg(windows)]
const BRIDGE_NAME: &str = "music_tag_native.dll";
#[cfg(target_os = "linux")]
const BRIDGE_NAME: &str = "libmusic_tag_native.so";

// Match mt_path_char in music_tag_native.h.
#[cfg(windows)]
type PathChar = u16;
#[cfg(target_os = "linux")]
type PathChar = c_char;

#[cfg(windows)]
fn native_path(path: &Path) -> Result<Vec<PathChar>, String> {
    use std::os::windows::ffi::OsStrExt;
    let mut wide: Vec<_> = path.as_os_str().encode_wide().collect();
    if wide.contains(&0) {
        return Err("Audio file path contains a NUL character".into());
    }
    wide.push(0);
    Ok(wide)
}

#[cfg(target_os = "linux")]
fn native_path(path: &Path) -> Result<CString, String> {
    let text = path.to_str().ok_or("Audio file path is not valid UTF-8")?;
    CString::new(text).map_err(|_| "Audio file path contains a NUL character".into())
}

type Handle = *mut c_void;

#[repr(C)]
#[derive(Default)]
struct AudioInfo {
    duration_ms: u64,
    bitrate_kbps: u32,
    sample_rate: u32,
    channels: u32,
    bits_per_sample: u32,
}

struct Api {
    abi_version: unsafe extern "C" fn() -> u32,
    last_error: unsafe extern "C" fn() -> *const c_char,
    open: unsafe extern "C" fn(*const PathChar) -> Handle,
    open_summary: Option<unsafe extern "C" fn(*const PathChar) -> Handle>,
    has_pictures: Option<unsafe extern "C" fn(Handle) -> c_int>,
    has_video: Option<unsafe extern "C" fn(Handle) -> c_int>,
    close: unsafe extern "C" fn(Handle),
    audio_info: unsafe extern "C" fn(Handle, *mut AudioInfo) -> c_int,
    format: unsafe extern "C" fn(Handle) -> *const c_char,
    tag_format_count: Option<unsafe extern "C" fn(Handle) -> usize>,
    tag_format: Option<unsafe extern "C" fn(Handle, usize) -> *const c_char>,
    select_layer: Option<unsafe extern "C" fn(Handle, u32) -> c_int>,
    property_count: unsafe extern "C" fn(Handle) -> usize,
    property_key: unsafe extern "C" fn(Handle, usize) -> *const c_char,
    property_value_count: unsafe extern "C" fn(Handle, usize) -> usize,
    property_value: unsafe extern "C" fn(Handle, usize, usize) -> *const c_char,
    picture_count: unsafe extern "C" fn(Handle) -> usize,
    picture_mime: unsafe extern "C" fn(Handle, usize) -> *const c_char,
    picture_description: unsafe extern "C" fn(Handle, usize) -> *const c_char,
    picture_type: unsafe extern "C" fn(Handle, usize) -> u32,
    picture_data: unsafe extern "C" fn(Handle, usize, *mut usize) -> *const u8,
    clear: unsafe extern "C" fn(Handle) -> c_int,
    set_property: unsafe extern "C" fn(Handle, *const c_char, *const *const c_char, usize) -> c_int,
    clear_pictures: unsafe extern "C" fn(Handle) -> c_int,
    add_picture:
        unsafe extern "C" fn(Handle, *const c_char, u32, *const c_char, *const u8, usize) -> c_int,
    save: unsafe extern "C" fn(Handle, u32) -> c_int,
    layers: Option<unsafe extern "C" fn(Handle, u32) -> c_int>,
    // Keep the library loaded until all handles and borrowed function pointers die.
    _library: Library,
}

#[cfg(test)]
#[test]
#[ignore = "requires the compiled native bridge"]
fn reuses_validated_library_across_threads() {
    let first = Api::load().unwrap();
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| {
                for _ in 0..64 {
                    assert!(Arc::ptr_eq(&first, &Api::load().unwrap()));
                }
            });
        }
    });
    let weak = Arc::downgrade(&first);
    drop(first);
    assert!(weak.upgrade().is_some());
}

impl Api {
    fn load() -> Result<Arc<Self>, String> {
        // Keep one validated module resident. Handles themselves remain
        // per-file and are never shared across worker threads.
        static LAST: Mutex<Option<(PathBuf, Arc<Api>)>> = Mutex::new(None);
        let path = bridge_path()?;
        let mut last = LAST
            .lock()
            .map_err(|_| "Cannot access the native library cache")?;
        if let Some((loaded, api)) = last.as_ref().filter(|(loaded, _)| loaded == &path) {
            debug_assert_eq!(loaded, &path);
            return Ok(Arc::clone(api));
        }
        // Only search the DLL's directory and Windows' default safe directories
        // for dependencies. Never search the current working directory.
        #[cfg(windows)]
        let loaded =
            unsafe { libloading::os::windows::Library::load_with_flags(&path, 0x100 | 0x1000) }
                .map(Library::from);
        #[cfg(target_os = "linux")]
        let loaded = unsafe { Library::new(&path) };
        let library = loaded.map_err(|error| {
            format!(
                "Cannot load TagLib bridge {}: {error}. Build native/taglib-bridge and deploy {BRIDGE_NAME} beside the executable, or set MUSIC_TAG_NATIVE_PATH to its absolute path",
                path.display()
            )
        })?;
        unsafe fn symbol<T: Copy>(library: &Library, name: &[u8]) -> Result<T, String> {
            // The ABI version is checked immediately after all names resolve.
            unsafe { library.get::<T>(name) }
                .map(|value| *value)
                .map_err(|error| format!("Invalid TagLib bridge export: {error}"))
        }
        macro_rules! get {
            ($name:literal) => {
                unsafe { symbol(&library, concat!($name, "\0").as_bytes())? }
            };
        }
        let api = Self {
            abi_version: get!("mt_abi_version"),
            last_error: get!("mt_last_error"),
            open: get!("mt_open"),
            // Optional additions preserve compatibility with ABI 1 DLLs built
            // before summary support. They still avoid Rust artwork copies.
            open_summary: unsafe { library.get(b"mt_open_summary\0") }
                .ok()
                .map(|value| *value),
            has_pictures: unsafe { library.get(b"mt_has_pictures\0") }
                .ok()
                .map(|value| *value),
            has_video: unsafe { library.get(b"mt_has_video\0") }
                .ok()
                .map(|value| *value),
            close: get!("mt_close"),
            audio_info: get!("mt_get_audio_info"),
            format: get!("mt_format"),
            tag_format_count: unsafe { library.get(b"mt_tag_format_count\0") }
                .ok()
                .map(|value| *value),
            tag_format: unsafe { library.get(b"mt_tag_format\0") }
                .ok()
                .map(|value| *value),
            select_layer: unsafe { library.get(b"mt_select_property_layer\0") }
                .ok()
                .map(|value| *value),
            property_count: get!("mt_property_count"),
            property_key: get!("mt_property_key"),
            property_value_count: get!("mt_property_value_count"),
            property_value: get!("mt_property_value"),
            picture_count: get!("mt_picture_count"),
            picture_mime: get!("mt_picture_mime"),
            picture_description: get!("mt_picture_description"),
            picture_type: get!("mt_picture_type"),
            picture_data: get!("mt_picture_data"),
            clear: get!("mt_clear"),
            set_property: get!("mt_set_property"),
            clear_pictures: get!("mt_clear_pictures"),
            add_picture: get!("mt_add_picture"),
            save: get!("mt_save"),
            layers: unsafe { library.get(b"mt_set_layer_policy\0") }
                .ok()
                .map(|v| *v),
            _library: library,
        };
        if unsafe { (api.abi_version)() } != 1 {
            return Err(format!("Unsupported {BRIDGE_NAME} ABI version; expected 1"));
        }
        let api = Arc::new(api);
        *last = Some((path, Arc::clone(&api)));
        Ok(api)
    }

    fn check(&self, status: c_int) -> Result<(), String> {
        if status != 0 {
            return Ok(());
        }
        let message = unsafe { copy_string((self.last_error)()) }
            .unwrap_or_else(|_| "Invalid native error string".into());
        Err(if message.is_empty() {
            "Native TagLib operation failed".into()
        } else {
            message
        })
    }

    fn open_file(&self, path: &Path, summary: bool) -> Result<File<'_>, String> {
        let path = native_path(path)?;
        let open = if summary {
            self.open_summary.unwrap_or(self.open)
        } else {
            self.open
        };
        let pointer = unsafe { open(path.as_ptr()) };
        let pointer = match NonNull::new(pointer) {
            Some(pointer) => pointer,
            None => {
                self.check(0)?;
                return Err("Native TagLib returned a null file handle".into());
            }
        };
        Ok(File { api: self, pointer })
    }
}

fn bridge_path() -> Result<PathBuf, String> {
    if let Some(configured) = std::env::var_os("MUSIC_TAG_NATIVE_PATH") {
        let mut path = PathBuf::from(configured);
        if !path.is_absolute() {
            return Err(
                "MUSIC_TAG_NATIVE_PATH must be an absolute library or directory path".into(),
            );
        }
        if path.is_dir() {
            path.push(BRIDGE_NAME);
        }
        return Ok(path);
    }
    let executable = std::env::current_exe()
        .map_err(|error| format!("Cannot locate current executable: {error}"))?;
    let directory = executable
        .parent()
        .ok_or("Current executable has no parent directory")?;
    Ok(directory.join(BRIDGE_NAME))
}

struct File<'a> {
    api: &'a Api,
    pointer: NonNull<c_void>,
}

impl File<'_> {
    fn raw(&self) -> Handle {
        self.pointer.as_ptr()
    }
}

impl Drop for File<'_> {
    fn drop(&mut self) {
        unsafe { (self.api.close)(self.raw()) };
    }
}

unsafe fn copy_string(pointer: *const c_char) -> Result<String, String> {
    if pointer.is_null() {
        return Err("Native TagLib bridge returned a null string".into());
    }
    unsafe { CStr::from_ptr(pointer) }
        .to_str()
        .map(str::to_owned)
        .map_err(|error| format!("Native TagLib bridge returned invalid UTF-8: {error}"))
}

fn cstring(value: &str) -> Result<CString, String> {
    CString::new(value).map_err(|_| "Metadata contains a NUL character".into())
}

pub(super) fn read(path: &Path) -> Result<AudioFile, String> {
    Ok(read_impl(path, false)?.audio)
}

pub(super) fn read_summary(path: &Path) -> Result<AudioSummary, String> {
    read_impl(path, true)
}

fn read_impl(path: &Path, summary: bool) -> Result<AudioSummary, String> {
    let api = Api::load()?;
    let file = api.open_file(path, summary)?;
    let raw = file.raw();
    let mut info = AudioInfo::default();
    api.check(unsafe { (api.audio_info)(raw, &mut info) })?;
    let format = unsafe { copy_string((api.format)(raw)) }?;
    let mut tag_formats = Vec::new();
    if let (Some(count), Some(read)) = (api.tag_format_count, api.tag_format) {
        for index in 0..unsafe { count(raw) } {
            tag_formats.push(unsafe { copy_string(read(raw, index)) }?);
        }
    }
    let read_values = || -> Result<_, String> {
        let mut values_by_key = BTreeMap::new();
        for index in 0..unsafe { (api.property_count)(raw) } {
            let key = unsafe { copy_string((api.property_key)(raw, index)) }?;
            let mut values = Vec::new();
            for value_index in 0..unsafe { (api.property_value_count)(raw, index) } {
                values.push(unsafe { copy_string((api.property_value)(raw, index, value_index)) }?);
            }
            values_by_key.insert(key, values);
        }
        Ok(values_by_key)
    };
    let tags = read_values()?;
    let mut tag_layers = BTreeMap::new();
    if let Some(select) = api.select_layer.filter(|_| {
        !summary
            && format.eq_ignore_ascii_case("mp3")
            && tag_formats
                .iter()
                .any(|v| matches!(v.as_str(), "APEv2" | "ID3v1"))
    }) {
        for (number, family) in [(1, "ID3v2"), (2, "APEv2"), (3, "ID3v1")] {
            if tag_formats.iter().any(|item| item.starts_with(family)) {
                api.check(unsafe { select(raw, number) })?;
                tag_layers.insert(family.to_owned(), read_values()?);
            }
        }
    }
    let mut pictures = Vec::new();
    let has_picture = if let Some(has_pictures) = api.has_pictures {
        unsafe { has_pictures(raw) != 0 }
    } else {
        unsafe { (api.picture_count)(raw) != 0 }
    };
    let count = if summary {
        0
    } else {
        unsafe { (api.picture_count)(raw) }
    };
    for index in 0..count {
        let mut size = 0;
        let pointer = unsafe { (api.picture_data)(raw, index, &mut size) };
        if size > isize::MAX as usize || (size != 0 && pointer.is_null()) {
            return Err("Native TagLib bridge returned invalid cover data".into());
        }
        let data = if size == 0 {
            Vec::new()
        } else {
            unsafe { std::slice::from_raw_parts(pointer, size) }.to_vec()
        };
        pictures.push(Picture {
            mime_type: unsafe { copy_string((api.picture_mime)(raw, index)) }?,
            picture_type: unsafe { (api.picture_type)(raw, index) },
            description: unsafe { copy_string((api.picture_description)(raw, index)) }?,
            data,
        });
    }
    Ok(AudioSummary {
        is_video: api
            .has_video
            .and_then(|has_video| match unsafe { has_video(raw) } {
                0 => Some(false),
                1 => Some(true),
                _ => None,
            }),
        audio: AudioFile {
            path: path.to_string_lossy().into_owned(),
            format,
            duration_ms: info.duration_ms,
            bitrate: info.bitrate_kbps,
            sample_rate: info.sample_rate,
            channels: info.channels,
            bits_per_sample: info.bits_per_sample,
            tag_formats,
            tag_layers,
            tags,
            pictures,
        },
        has_picture,
    })
}

pub(super) fn write(
    path: &Path,
    updates: &BTreeMap<String, Option<Vec<String>>>,
    pictures: Option<&[Picture]>,
    clear: bool,
    id3v2_version: u32,
    layers: LayerPolicy,
) -> Result<(), String> {
    let api = Api::load()?;
    let file = api.open_file(path, false)?;
    let raw = file.raw();
    if let Some(set) = api.layers {
        api.check(unsafe { set(raw, layers as u32) })?;
    } else if path
        .extension()
        .is_some_and(|v| v.eq_ignore_ascii_case("mp3") || v.eq_ignore_ascii_case("tak"))
    {
        return Err("This write requires the updated native tag bridge".into());
    }
    if clear {
        api.check(unsafe { (api.clear)(raw) })?;
    }
    for (key, values) in updates {
        let key = cstring(key)?;
        let values: Vec<CString> = values
            .as_deref()
            .unwrap_or_default()
            .iter()
            .map(|value| cstring(value))
            .collect::<Result<_, _>>()?;
        let pointers: Vec<*const c_char> = values.iter().map(|value| value.as_ptr()).collect();
        api.check(unsafe {
            (api.set_property)(raw, key.as_ptr(), pointers.as_ptr(), pointers.len())
        })?;
    }
    if let Some(pictures) = pictures {
        api.check(unsafe { (api.clear_pictures)(raw) })?;
        for picture in pictures {
            let mime = cstring(&picture.mime_type)?;
            let description = cstring(&picture.description)?;
            api.check(unsafe {
                (api.add_picture)(
                    raw,
                    mime.as_ptr(),
                    picture.picture_type,
                    description.as_ptr(),
                    picture.data.as_ptr(),
                    picture.data.len(),
                )
            })?;
        }
    }
    api.check(unsafe { (api.save)(raw, id3v2_version) })
}
