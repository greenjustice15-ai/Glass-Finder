//! Who is on the other end of the pipe: a process's image path and the
//! SHA-256 of a file.

use std::ffi::OsString;
use std::io;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::ptr::null;
use windows_sys::Win32::Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash};
use windows_sys::Win32::System::Threading::{
    OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};

/// The full path of a running process's executable.
///
/// # Errors
///
/// When the process cannot be opened or queried.
pub fn image_path(pid: u32) -> io::Result<PathBuf> {
    // SAFETY: plain call with an access mask and a process id; the result is
    // checked before use.
    let raw = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if raw.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `raw` is a process handle this function opened and owns.
    let process = unsafe { OwnedHandle::from_raw_handle(raw) };
    let mut buf = vec![0u16; 32_768];
    let mut len = buf.len() as u32;
    // SAFETY: `buf` holds `len` UTF-16 units; `len` is updated to the
    // length written; the handle is open.
    let ok = unsafe {
        QueryFullProcessImageNameW(process.as_raw_handle(), 0, buf.as_mut_ptr(), &mut len)
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    buf.truncate(len as usize);
    Ok(PathBuf::from(OsString::from_wide(&buf)))
}

/// SHA-256 of `data`.
///
/// # Errors
///
/// When Windows' hash provider fails or the data is 4 GiB or more.
pub fn sha256(data: &[u8]) -> io::Result<[u8; 32]> {
    let len = u32::try_from(data.len()).map_err(|_| io::Error::other("data too large to hash"))?;
    let mut out = [0u8; 32];
    // SAFETY: the SHA-256 pseudo-handle needs no setup (Windows 10 and
    // later); no secret; `data` holds `len` bytes and `out` 32.
    let status = unsafe {
        BCryptHash(
            BCRYPT_SHA256_ALG_HANDLE,
            null(),
            0,
            data.as_ptr(),
            len,
            out.as_mut_ptr(),
            32,
        )
    };
    if status < 0 {
        return Err(io::Error::other(format!(
            "BCryptHash failed: 0x{:08X}",
            status as u32
        )));
    }
    Ok(out)
}

/// SHA-256 of a file's contents.
///
/// # Errors
///
/// When the file cannot be read or hashed.
pub fn file_sha256(path: &Path) -> io::Result<[u8; 32]> {
    sha256(&std::fs::read(path)?)
}
