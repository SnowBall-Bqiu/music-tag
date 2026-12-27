//! Last.fm credentials are private to a user and an installation. A new
//! revision is staged before the settings file changes, and the previous one
//! is retired only once the new settings have been published.
use crate::error::{Error, Result};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

fn directory() -> Result<PathBuf> {
    // Can also be set to a private directory for an isolated deployment.
    if let Some(dir) = std::env::var_os("RIFFDEN_CREDENTIAL_DIR")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
    {
        return Ok(dir);
    }
    #[cfg(windows)]
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    #[cfg(not(windows))]
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|v| PathBuf::from(v).join(".config")));
    base.filter(|p| p.is_absolute())
        .map(|p| p.join("Riffden/credentials"))
        .ok_or_else(|| Error::new("credential", "无法定位当前用户的凭据目录"))
}

fn file(root: &Path, revision: &str) -> Result<PathBuf> {
    let mut digest = Sha256::new();
    digest.update(root.as_os_str().as_encoded_bytes());
    digest.update([0]);
    digest.update(revision.as_bytes());
    Ok(directory()?.join(format!("lastfm-{:x}.key", digest.finalize())))
}

#[cfg(windows)]
fn protect(data: &[u8], encrypt: bool) -> Result<Vec<u8>> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::Cryptography::{
            CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
        },
    };
    let input = CRYPT_INTEGER_BLOB {
        cbData: data.len() as u32,
        pbData: data.as_ptr().cast_mut(),
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    // SAFETY: input is alive for the duration of the call. DPAPI allocates the
    // returned blob, which is copied before LocalFree. No UI or machine scope.
    unsafe {
        let ok = if encrypt {
            CryptProtectData(
                &input,
                null(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        } else {
            CryptUnprotectData(
                &input,
                null_mut(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        };
        if ok == 0 || output.pbData.is_null() {
            return Err(Error::new(
                "credential",
                "当前 Windows 用户无法访问 Last.fm 凭据",
            ));
        }
        let bytes = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        LocalFree(output.pbData.cast());
        Ok(bytes)
    }
}
#[cfg(not(windows))]
fn protect(data: &[u8], _: bool) -> Result<Vec<u8>> {
    Ok(data.to_vec())
}

fn check_private(dir: &Path) -> Result<()> {
    let meta = fs::symlink_metadata(dir)?;
    if !meta.is_dir() || meta.file_type().is_symlink() {
        return Err(Error::new("credential", "凭据目录无效"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        // SAFETY: geteuid reads process state and takes no pointers.
        if meta.mode() & 0o077 != 0 || meta.uid() != unsafe { libc::geteuid() } {
            return Err(Error::new("credential", "请将用户凭据目录权限设为 0700"));
        }
    }
    Ok(())
}
pub(super) fn stage(root: &Path, key: &str) -> Result<String> {
    if key.is_empty() {
        return Ok(String::new());
    }
    if key.len() > 4096 || key.chars().any(char::is_control) {
        return Err(Error::new("settings", "lastfm_api_key 格式无效"));
    }
    let revision = crate::unique_id();
    let path = file(root, &revision)?;
    let dir = path.parent().unwrap();
    let mut folders = fs::DirBuilder::new();
    let mut options = fs::OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
        folders.mode(0o700);
        options.mode(0o600);
    }
    folders.recursive(true).create(dir)?;
    check_private(dir)?;
    let bytes = protect(key.as_bytes(), true)?;
    let mut out = options.create_new(true).write(true).open(&path)?;
    if let Err(error) = out.write_all(&bytes).and_then(|_| out.sync_all()) {
        drop(out);
        let _ = fs::remove_file(path);
        return Err(error.into());
    }
    Ok(revision)
}
pub(super) fn read(root: &Path, revision: &str) -> Result<String> {
    let path = file(root, revision)?;
    check_private(path.parent().unwrap())?;
    let meta = fs::symlink_metadata(&path)?;
    if !meta.is_file() || meta.len() > 65536 {
        return Err(Error::new("credential", "凭据文件无效"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if meta.permissions().mode() & 0o077 != 0 {
            return Err(Error::new("credential", "请将凭据权限设为 0600"));
        }
    }
    String::from_utf8(protect(&fs::read(path)?, false)?)
        .map_err(|_| Error::new("credential", "无法读取凭据"))
}
pub(super) fn retire(root: &Path, revision: &str) {
    if !revision.is_empty()
        && let Ok(path) = file(root, revision)
        && check_private(path.parent().unwrap()).is_ok()
    {
        let _ = fs::remove_file(path);
    }
}
