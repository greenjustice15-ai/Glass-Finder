//! The service's named pipe, both ends.
//!
//! The service creates every instance with a DACL that gives SYSTEM and
//! administrators full access and interactive users read and write, but not
//! `FILE_CREATE_PIPE_INSTANCE`, so no user process can add instances of its
//! own. The first instance is created with `FILE_FLAG_FIRST_PIPE_INSTANCE`:
//! if someone else already holds the name, the service refuses to start.
//! Clients open the pipe with exactly the rights users have and allow the
//! server identification, not impersonation.

use super::is_win32;
use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::null_mut;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{
    ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, INVALID_HANDLE_VALUE, LocalFree,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX, SECURITY_IDENTIFICATION,
};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, GetNamedPipeClientProcessId, GetNamedPipeServerProcessId,
    PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES,
    PIPE_WAIT,
};

/// The rights interactive users get, and clients ask for: read and write
/// data and attributes, read the security descriptor, synchronize.
/// `FILE_APPEND_DATA` (which is `FILE_CREATE_PIPE_INSTANCE` on a pipe) is
/// left out.
pub const CLIENT_ACCESS: u32 = 0x0012_0183;

/// SYSTEM and administrators: all; interactive users: [`CLIENT_ACCESS`].
const SDDL: &str = "D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;0x00120183;;;IU)";

/// Creates pipe instances and waits for clients.
#[derive(Debug)]
pub struct PipeServer {
    name: Vec<u16>,
    descriptor: PSECURITY_DESCRIPTOR,
    first: bool,
}

// SAFETY: the descriptor is only read (by CreateNamedPipeW) after creation
// and freed once, in Drop.
unsafe impl Send for PipeServer {}

impl PipeServer {
    /// A server for `name` (`\\.\pipe\...`).
    ///
    /// # Errors
    ///
    /// When the security descriptor cannot be built.
    pub fn new(name: &str) -> io::Result<Self> {
        let sddl = super::wide(SDDL);
        let mut descriptor: PSECURITY_DESCRIPTOR = null_mut();
        // SAFETY: `sddl` is NUL-terminated; on success `descriptor` receives
        // a LocalAlloc'd descriptor, freed in Drop.
        let ok = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl.as_ptr(),
                SDDL_REVISION_1,
                &mut descriptor,
                null_mut(),
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self {
            name: super::wide(name),
            descriptor,
            first: true,
        })
    }

    /// True until the first instance was created.
    pub fn is_first(&self) -> bool {
        self.first
    }

    /// Creates an instance and waits until a client connects to it.
    ///
    /// # Errors
    ///
    /// When the instance cannot be created (for the first one: also when
    /// another process holds the name) or the connection fails.
    pub fn accept(&mut self) -> io::Result<File> {
        let attributes = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: self.descriptor,
            bInheritHandle: 0,
        };
        let first = if self.first {
            FILE_FLAG_FIRST_PIPE_INSTANCE
        } else {
            0
        };
        // SAFETY: the name is NUL-terminated; `attributes` and its descriptor
        // outlive the call; the result is checked.
        let raw = unsafe {
            CreateNamedPipeW(
                self.name.as_ptr(),
                PIPE_ACCESS_DUPLEX | first,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                PIPE_UNLIMITED_INSTANCES,
                1 << 16,
                1 << 16,
                0,
                &attributes,
            )
        };
        if raw == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        self.first = false;
        // SAFETY: `raw` is a pipe handle this function created and owns.
        let pipe = File::from(unsafe { OwnedHandle::from_raw_handle(raw) });
        // SAFETY: a synchronous pipe handle; no OVERLAPPED.
        let ok = unsafe { ConnectNamedPipe(pipe.as_raw_handle(), null_mut()) };
        if ok == 0 {
            let e = io::Error::last_os_error();
            if !is_win32(&e, ERROR_PIPE_CONNECTED) {
                return Err(e);
            }
        }
        Ok(pipe)
    }
}

impl Drop for PipeServer {
    fn drop(&mut self) {
        // SAFETY: allocated by ConvertStringSecurityDescriptor..., freed once.
        unsafe { LocalFree(self.descriptor) };
    }
}

/// Opens the client end, waiting up to 2 s while every instance is busy.
///
/// # Errors
///
/// `NotFound` when no server listens; other open errors.
pub fn connect(name: &str) -> io::Result<File> {
    let start = Instant::now();
    loop {
        let r = OpenOptions::new()
            .access_mode(CLIENT_ACCESS)
            .security_qos_flags(SECURITY_IDENTIFICATION)
            .open(name);
        match r {
            Err(e) if is_win32(&e, ERROR_PIPE_BUSY) && start.elapsed() < Duration::from_secs(2) => {
                std::thread::sleep(Duration::from_millis(20));
            }
            other => return other,
        }
    }
}

/// The process id of the client connected to a server instance.
///
/// # Errors
///
/// When Windows cannot tell.
pub fn client_pid(pipe: &File) -> io::Result<u32> {
    let mut pid = 0u32;
    // SAFETY: an open pipe handle and a writable u32.
    let ok = unsafe { GetNamedPipeClientProcessId(pipe.as_raw_handle(), &mut pid) };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(pid)
}

/// The process id of the server a client end is connected to.
///
/// # Errors
///
/// When Windows cannot tell.
pub fn server_pid(pipe: &File) -> io::Result<u32> {
    let mut pid = 0u32;
    // SAFETY: an open pipe handle and a writable u32.
    let ok = unsafe { GetNamedPipeServerProcessId(pipe.as_raw_handle(), &mut pid) };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(pid)
}
