//! The service control manager: running as a service, installing,
//! uninstalling, and asking which process runs the service.

use super::{is_win32, wide};
use std::ffi::c_void;
use std::io;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicPtr, Ordering};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{
    ERROR_CALL_NOT_IMPLEMENTED, ERROR_SERVICE_ALREADY_RUNNING, ERROR_SERVICE_DOES_NOT_EXIST,
    ERROR_SERVICE_NOT_ACTIVE, NO_ERROR,
};
use windows_sys::Win32::Storage::FileSystem::DELETE;
use windows_sys::Win32::System::Services::{
    ChangeServiceConfig2W, ChangeServiceConfigW, CloseServiceHandle, ControlService,
    CreateServiceW, DeleteService, OpenSCManagerW, OpenServiceW, QueryServiceStatusEx,
    RegisterServiceCtrlHandlerExW, SC_HANDLE, SC_MANAGER_ALL_ACCESS, SC_MANAGER_CONNECT,
    SC_STATUS_PROCESS_INFO, SERVICE_ACCEPT_SHUTDOWN, SERVICE_ACCEPT_STOP, SERVICE_ALL_ACCESS,
    SERVICE_AUTO_START, SERVICE_CONFIG_DESCRIPTION, SERVICE_CONTROL_INTERROGATE,
    SERVICE_CONTROL_SHUTDOWN, SERVICE_CONTROL_STOP, SERVICE_DESCRIPTIONW, SERVICE_ERROR_NORMAL,
    SERVICE_NO_CHANGE, SERVICE_QUERY_STATUS, SERVICE_RUNNING, SERVICE_START_PENDING,
    SERVICE_STATUS, SERVICE_STATUS_PROCESS, SERVICE_STOP, SERVICE_STOP_PENDING, SERVICE_STOPPED,
    SERVICE_TABLE_ENTRYW, SERVICE_WIN32_OWN_PROCESS, SetServiceStatus, StartServiceCtrlDispatcherW,
    StartServiceW,
};

/// The service's name in the service control manager.
pub const SERVICE_NAME: &str = "GlassFinderService";
const DISPLAY_NAME: &str = "Glass Finder Service";
const DESCRIPTION: &str = "Reads the NTFS master file table and USN journal for Glass Finder, \
so its index of file names stays current. Never reads file contents.";

/// A service control manager handle, closed on drop.
struct Sc(SC_HANDLE);

impl Drop for Sc {
    fn drop(&mut self) {
        // SAFETY: a handle opened by this module, closed once.
        unsafe { CloseServiceHandle(self.0) };
    }
}

fn open_manager(access: u32) -> io::Result<Sc> {
    // SAFETY: null machine and database mean the local active database.
    let h = unsafe { OpenSCManagerW(null(), null(), access) };
    if h.is_null() {
        return Err(io::Error::last_os_error());
    }
    Ok(Sc(h))
}

fn open_service(manager: &Sc, access: u32) -> io::Result<Sc> {
    let name = wide(SERVICE_NAME);
    // SAFETY: an open manager handle and a NUL-terminated name.
    let h = unsafe { OpenServiceW(manager.0, name.as_ptr(), access) };
    if h.is_null() {
        return Err(io::Error::last_os_error());
    }
    Ok(Sc(h))
}

fn status(service: &Sc) -> io::Result<SERVICE_STATUS_PROCESS> {
    let mut st = SERVICE_STATUS_PROCESS::default();
    let mut needed = 0u32;
    // SAFETY: `st` is a writable SERVICE_STATUS_PROCESS of the given size.
    let ok = unsafe {
        QueryServiceStatusEx(
            service.0,
            SC_STATUS_PROCESS_INFO,
            (&raw mut st).cast(),
            size_of::<SERVICE_STATUS_PROCESS>() as u32,
            &mut needed,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(st)
}

/// The process id of the running service, `None` when it is not installed
/// or not running. Any user may ask.
///
/// # Errors
///
/// When the service control manager cannot be asked.
pub fn service_pid() -> io::Result<Option<u32>> {
    let manager = open_manager(SC_MANAGER_CONNECT)?;
    let service = match open_service(&manager, SERVICE_QUERY_STATUS) {
        Ok(s) => s,
        Err(e) if is_win32(&e, ERROR_SERVICE_DOES_NOT_EXIST) => return Ok(None),
        Err(e) => return Err(e),
    };
    let st = status(&service)?;
    Ok((st.dwCurrentState == SERVICE_RUNNING && st.dwProcessId != 0).then_some(st.dwProcessId))
}

// ----- installing ---------------------------------------------------------------------

/// Installs (or updates) the service to run `binary` with `-svc` as
/// LocalSystem, starting automatically, and starts it. Stops a running
/// copy first and calls `replace_binary` while it is stopped.
///
/// # Errors
///
/// `PermissionDenied` without administrator rights; other SCM errors.
pub fn install(
    binary: &std::path::Path,
    replace_binary: impl FnOnce() -> io::Result<()>,
) -> io::Result<()> {
    let manager = open_manager(SC_MANAGER_ALL_ACCESS)?;
    let command = wide(format!("\"{}\" -svc", binary.display()));
    let service = match open_service(&manager, SERVICE_ALL_ACCESS) {
        Ok(s) => {
            stop_and_wait(&s)?;
            replace_binary()?;
            // SAFETY: an open service handle; NO_CHANGE and nulls keep every
            // setting but the command line.
            let ok = unsafe {
                ChangeServiceConfigW(
                    s.0,
                    SERVICE_NO_CHANGE,
                    SERVICE_AUTO_START,
                    SERVICE_NO_CHANGE,
                    command.as_ptr(),
                    null(),
                    null_mut(),
                    null(),
                    null(),
                    null(),
                    null(),
                )
            };
            if ok == 0 {
                return Err(io::Error::last_os_error());
            }
            s
        }
        Err(e) if is_win32(&e, ERROR_SERVICE_DOES_NOT_EXIST) => {
            replace_binary()?;
            let name = wide(SERVICE_NAME);
            let display = wide(DISPLAY_NAME);
            // SAFETY: an open manager handle; NUL-terminated strings; a null
            // account means LocalSystem.
            let h = unsafe {
                CreateServiceW(
                    manager.0,
                    name.as_ptr(),
                    display.as_ptr(),
                    SERVICE_ALL_ACCESS,
                    SERVICE_WIN32_OWN_PROCESS,
                    SERVICE_AUTO_START,
                    SERVICE_ERROR_NORMAL,
                    command.as_ptr(),
                    null(),
                    null_mut(),
                    null(),
                    null(),
                    null(),
                )
            };
            if h.is_null() {
                return Err(io::Error::last_os_error());
            }
            Sc(h)
        }
        Err(e) => return Err(e),
    };
    let mut description = wide(DESCRIPTION);
    let info = SERVICE_DESCRIPTIONW {
        lpDescription: description.as_mut_ptr(),
    };
    // SAFETY: an open service handle and a description that outlives the
    // call. The description is cosmetic: a failure is ignored.
    unsafe {
        ChangeServiceConfig2W(
            service.0,
            SERVICE_CONFIG_DESCRIPTION,
            (&raw const info).cast(),
        )
    };
    start(&service)
}

fn start(service: &Sc) -> io::Result<()> {
    // SAFETY: an open service handle, no arguments.
    let ok = unsafe { StartServiceW(service.0, 0, null()) };
    if ok == 0 {
        let e = io::Error::last_os_error();
        if !is_win32(&e, ERROR_SERVICE_ALREADY_RUNNING) {
            return Err(e);
        }
    }
    Ok(())
}

fn stop_and_wait(service: &Sc) -> io::Result<()> {
    let mut st = SERVICE_STATUS::default();
    // SAFETY: an open service handle and a writable status.
    let ok = unsafe { ControlService(service.0, SERVICE_CONTROL_STOP, &mut st) };
    if ok == 0 {
        let e = io::Error::last_os_error();
        if !is_win32(&e, ERROR_SERVICE_NOT_ACTIVE) {
            return Err(e);
        }
    }
    let start = Instant::now();
    loop {
        let st = status(service)?;
        if st.dwCurrentState == SERVICE_STOPPED {
            // The process may still be ending; give it a moment to release
            // its executable.
            std::thread::sleep(Duration::from_millis(300));
            return Ok(());
        }
        if start.elapsed() > Duration::from_secs(20) {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "the service did not stop within 20 s",
            ));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Stops and deletes the service. `Ok(false)` when it was not installed.
///
/// # Errors
///
/// `PermissionDenied` without administrator rights; other SCM errors.
pub fn uninstall() -> io::Result<bool> {
    let manager = open_manager(SC_MANAGER_ALL_ACCESS)?;
    let service = match open_service(&manager, SERVICE_STOP | SERVICE_QUERY_STATUS | DELETE) {
        Ok(s) => s,
        Err(e) if is_win32(&e, ERROR_SERVICE_DOES_NOT_EXIST) => return Ok(false),
        Err(e) => return Err(e),
    };
    stop_and_wait(&service)?;
    // SAFETY: an open service handle with DELETE access.
    if unsafe { DeleteService(service.0) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(true)
}

// ----- running as a service -----------------------------------------------------------

static STATUS_HANDLE: AtomicPtr<c_void> = AtomicPtr::new(null_mut());

/// Hands the process to the service control manager, which runs
/// [`crate::server::run_as_service`] on a service thread; returns when the
/// service has stopped.
///
/// # Errors
///
/// When the process was not started by the service control manager.
pub fn dispatch() -> io::Result<()> {
    let mut name = wide(SERVICE_NAME);
    let table = [
        SERVICE_TABLE_ENTRYW {
            lpServiceName: name.as_mut_ptr(),
            lpServiceProc: Some(service_main),
        },
        SERVICE_TABLE_ENTRYW::default(),
    ];
    // SAFETY: a table ended by a null entry; `name` outlives the call, which
    // returns only when the service has stopped.
    if unsafe { StartServiceCtrlDispatcherW(table.as_ptr()) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

fn set_status(state: u32, exit_code: u32) {
    let h = STATUS_HANDLE.load(Ordering::SeqCst);
    if h.is_null() {
        return;
    }
    let st = SERVICE_STATUS {
        dwServiceType: SERVICE_WIN32_OWN_PROCESS,
        dwCurrentState: state,
        dwControlsAccepted: if state == SERVICE_RUNNING {
            SERVICE_ACCEPT_STOP | SERVICE_ACCEPT_SHUTDOWN
        } else {
            0
        },
        dwWin32ExitCode: exit_code,
        dwServiceSpecificExitCode: 0,
        dwCheckPoint: 0,
        dwWaitHint: if state == SERVICE_RUNNING || state == SERVICE_STOPPED {
            0
        } else {
            5_000
        },
    };
    // SAFETY: the handle came from RegisterServiceCtrlHandlerExW; `st` is
    // fully initialised.
    unsafe { SetServiceStatus(h, &st) };
}

/// Called by the dispatcher on a new thread.
unsafe extern "system" fn service_main(_argc: u32, _argv: *mut windows_sys::core::PWSTR) {
    let name = wide(SERVICE_NAME);
    // SAFETY: a NUL-terminated name and a handler that lives as long as the
    // process.
    let h = unsafe { RegisterServiceCtrlHandlerExW(name.as_ptr(), Some(handler), null()) };
    if h.is_null() {
        return;
    }
    STATUS_HANDLE.store(h, Ordering::SeqCst);
    set_status(SERVICE_START_PENDING, NO_ERROR);
    set_status(SERVICE_RUNNING, NO_ERROR);
    let code = crate::server::run_as_service();
    set_status(SERVICE_STOPPED, code);
}

/// Control requests from the service control manager.
unsafe extern "system" fn handler(
    control: u32,
    _event: u32,
    _data: *mut c_void,
    _context: *mut c_void,
) -> u32 {
    match control {
        SERVICE_CONTROL_STOP | SERVICE_CONTROL_SHUTDOWN => {
            set_status(SERVICE_STOP_PENDING, NO_ERROR);
            crate::server::request_stop();
            NO_ERROR
        }
        SERVICE_CONTROL_INTERROGATE => NO_ERROR,
        _ => ERROR_CALL_NOT_IMPLEMENTED,
    }
}
