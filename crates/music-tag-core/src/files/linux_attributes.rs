//! Linux file copies use descriptor-based access so a path switch cannot
//! redirect metadata reads or writes. Attribute names need not be UTF-8.
use super::*;
use sha2::{Digest, Sha256};
use std::{ffi::CString, io, os::fd::AsRawFd};

fn read_attributes(file: &fs::File) -> Result<Vec<(CString, Vec<u8>)>> {
    let fd = file.as_raw_fd();
    // Linux limits the whole name list and each value to 64 KiB. A larger
    // result is an error, not permission to replace the original without it.
    let mut list = vec![0u8; 65536];
    // SAFETY: descriptor is borrowed and the destination covers list.len().
    let n = unsafe { libc::flistxattr(fd, list.as_mut_ptr().cast(), list.len()) };
    if n < 0 {
        let e = io::Error::last_os_error();
        if e.raw_os_error() == Some(libc::ENOTSUP) {
            return Ok(vec![]);
        }
        return Err(Error::new("xattr", format!("无法列出文件扩展属性：{e}")));
    }
    let mut values = Vec::new();
    for name in list[..n as usize]
        .split(|b| *b == 0)
        .filter(|s| !s.is_empty())
    {
        // SELinux labels belong to the destination policy. Never copy file
        // capabilities, nor silently discard a custom attribute we cannot set.
        if name == b"security.selinux" {
            continue;
        }
        if !name.starts_with(b"user.") && name != b"system.posix_acl_access" {
            return Err(Error::new(
                "xattr",
                format!(
                    "文件含无法安全迁移的扩展属性 {}，原件已保留",
                    String::from_utf8_lossy(name)
                ),
            ));
        }
        let key = CString::new(name).map_err(|e| Error::new("xattr", e.to_string()))?;
        let mut bytes = vec![0u8; 65536];
        // SAFETY: key is terminated and valid, bytes has the advertised length.
        let size =
            unsafe { libc::fgetxattr(fd, key.as_ptr(), bytes.as_mut_ptr().cast(), bytes.len()) };
        if size < 0 {
            return Err(Error::new(
                "xattr",
                format!("读取扩展属性失败：{}", io::Error::last_os_error()),
            ));
        }
        bytes.truncate(size as usize);
        values.push((key, bytes));
    }
    Ok(values)
}

pub(crate) fn transfer(source: &fs::File, target: &fs::File) -> Result<()> {
    for (key, bytes) in read_attributes(source)? {
        // SAFETY: source values remain alive during the call. The descriptor
        // refers to a newly created file, never an existing destination.
        if unsafe {
            libc::fsetxattr(
                target.as_raw_fd(),
                key.as_ptr(),
                bytes.as_ptr().cast(),
                bytes.len(),
                0,
            )
        } < 0
        {
            return Err(Error::new(
                "xattr",
                format!(
                    "目标无法保留扩展属性，未替换原件：{}",
                    io::Error::last_os_error()
                ),
            ));
        }
    }
    Ok(())
}
pub(super) fn hashes(path: &Path) -> Result<BTreeMap<String, String>> {
    let mut hashes = BTreeMap::new();
    for (name, value) in read_attributes(&fs::File::open(path)?)? {
        let key = format!("xattr:{:x}", Sha256::digest(name.as_bytes()));
        hashes.insert(key, format!("{:x}", Sha256::digest(value)));
    }
    Ok(hashes)
}
