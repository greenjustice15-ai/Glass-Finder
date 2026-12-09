//! The allowlist of client executables: SHA-256 hashes in
//! `HKLM\SOFTWARE\Glass Finder\Service`, value `AllowedClients`
//! (`REG_MULTI_SZ`, one hex hash per string). Only administrators can write
//! below `HKLM\SOFTWARE`.

use super::{wide, win32_error};
use std::io;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::ERROR_FILE_NOT_FOUND;
use windows_sys::Win32::System::Registry::{
    HKEY_LOCAL_MACHINE, REG_MULTI_SZ, RRF_RT_REG_MULTI_SZ, RegDeleteTreeW, RegGetValueW,
    RegSetKeyValueW,
};

const KEY: &str = r"SOFTWARE\Glass Finder\Service";
const VALUE: &str = "AllowedClients";

/// The hashes of the executables allowed to use the service.
///
/// # Errors
///
/// When the value exists but cannot be read.
pub fn allowed_clients() -> io::Result<Vec<[u8; 32]>> {
    let key = wide(KEY);
    let value = wide(VALUE);
    let mut size = 0u32;
    // SAFETY: the strings are NUL-terminated; a null data pointer asks only
    // for the size in bytes.
    let e = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_MULTI_SZ,
            null_mut(),
            null_mut(),
            &mut size,
        )
    };
    if e == ERROR_FILE_NOT_FOUND {
        return Ok(Vec::new());
    }
    if e != 0 {
        return Err(win32_error(e));
    }
    let mut buf = vec![0u16; size as usize / 2 + 2];
    let mut size = (buf.len() * 2) as u32;
    // SAFETY: `buf` is writable for `size` bytes; the strings are
    // NUL-terminated.
    let e = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_MULTI_SZ,
            null_mut(),
            buf.as_mut_ptr().cast(),
            &mut size,
        )
    };
    if e != 0 {
        return Err(win32_error(e));
    }
    buf.truncate(size as usize / 2);
    Ok(buf
        .split(|&c| c == 0)
        .filter_map(|s| parse_hex(&String::from_utf16_lossy(s)))
        .collect())
}

/// Replaces the allowlist (administrators only).
///
/// # Errors
///
/// When the key cannot be written (for example without administrator
/// rights).
pub fn set_allowed_clients(hashes: &[[u8; 32]]) -> io::Result<()> {
    let mut data: Vec<u16> = Vec::new();
    for h in hashes {
        data.extend(hex(h).encode_utf16());
        data.push(0);
    }
    data.push(0);
    let key = wide(KEY);
    let value = wide(VALUE);
    // SAFETY: the strings are NUL-terminated; `data` holds the given number
    // of bytes of a double-NUL-terminated multi-string.
    let e = unsafe {
        RegSetKeyValueW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            value.as_ptr(),
            REG_MULTI_SZ,
            data.as_ptr().cast(),
            (data.len() * 2) as u32,
        )
    };
    if e != 0 {
        return Err(win32_error(e));
    }
    Ok(())
}

/// Removes the service's registry key.
///
/// # Errors
///
/// When the key exists and cannot be deleted.
pub fn delete_key() -> io::Result<()> {
    let key = wide(KEY);
    // SAFETY: `key` is NUL-terminated.
    let e = unsafe { RegDeleteTreeW(HKEY_LOCAL_MACHINE, key.as_ptr()) };
    if e != 0 && e != ERROR_FILE_NOT_FOUND {
        return Err(win32_error(e));
    }
    // RegDeleteTreeW leaves the (now empty) key itself; removing it is
    // cosmetic, so a failure is ignored.
    // SAFETY: as above.
    let _ = unsafe {
        windows_sys::Win32::System::Registry::RegDeleteKeyW(HKEY_LOCAL_MACHINE, key.as_ptr())
    };
    Ok(())
}

/// Lower-case hex.
pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn parse_hex(s: &str) -> Option<[u8; 32]> {
    let s = s.trim();
    if s.len() != 64 || !s.is_ascii() {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, o) in out.iter_mut().enumerate() {
        *o = u8::from_str_radix(&s[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(out)
}
