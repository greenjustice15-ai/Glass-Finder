//! Win32 parts of the service and its client: the pipe, process identity,
//! the registry allowlist, the service control manager and volume access.
//! Every `unsafe` block of the crate is in here.

pub mod pipe;
pub mod process;
pub mod registry;
pub mod scm;
pub mod volume;

use std::ffi::OsStr;
use std::io;
use std::iter::once;
use std::os::windows::ffi::OsStrExt;

/// A NUL-terminated UTF-16 copy of `s`.
pub fn wide(s: impl AsRef<OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain(once(0)).collect()
}

/// An `io::Error` for a returned `WIN32_ERROR` code.
pub fn win32_error(code: u32) -> io::Error {
    io::Error::from_raw_os_error(code as i32)
}

/// True when `e` is the Win32 error `code`.
pub fn is_win32(e: &io::Error, code: u32) -> bool {
    e.raw_os_error() == Some(code as i32)
}
