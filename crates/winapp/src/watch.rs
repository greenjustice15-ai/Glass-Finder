//! Change monitoring for folders the app crawls (M3.7b, IDX-021, IDX-031):
//! `ReadDirectoryChangesW` on a folder and its subfolders, on a thread of
//! its own. The callback gets the changed paths (relative to the folder) or
//! [`Change::Overflow`] when the buffer was too small (then the folder needs
//! a rescan). Stopping: set the flag; the thread notices within half a
//! second.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// One notification.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    /// Something below the folder changed (relative path).
    Path(PathBuf),
    /// Changes were lost: rescan the folder.
    Overflow,
}

/// Parses a `FILE_NOTIFY_INFORMATION` chain (portable, for tests).
pub fn parse_notifications(buf: &[u8]) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut at = 0usize;
    while let Some(head) = buf.get(at..at + 12) {
        let next = u32::from_le_bytes([head[0], head[1], head[2], head[3]]) as usize;
        let len = u32::from_le_bytes([head[8], head[9], head[10], head[11]]) as usize;
        let Some(name) = buf.get(at + 12..at + 12 + len) else {
            break;
        };
        let units: Vec<u16> = name
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&c| u16::from_le_bytes(c))
            .collect();
        out.push(PathBuf::from(String::from_utf16_lossy(&units)));
        if next == 0 {
            break;
        }
        at += next;
    }
    out
}

/// Watches `folder` (and its subfolders with `subtree`) until `stop` is set,
/// handing each batch of changes to `on_change`. `buffer` is the buffer size
/// in bytes (Everything's default is 64 KB; at most 64 KB for network
/// folders). Returns at once with an error when the folder cannot be opened.
///
/// # Errors
///
/// A text for the log.
pub fn watch(
    folder: &Path,
    subtree: bool,
    buffer: usize,
    stop: Arc<AtomicBool>,
    on_change: impl FnMut(Vec<Change>) + Send + 'static,
) -> Result<std::thread::JoinHandle<()>, String> {
    #[cfg(windows)]
    {
        win::watch(folder, subtree, buffer, stop, on_change)
    }
    #[cfg(not(windows))]
    {
        let _ = (folder, subtree, buffer, stop, on_change);
        Err("change monitoring needs Windows".into())
    }
}

/// Whether the flag asks to stop (for callers that poll).
pub fn stopped(stop: &AtomicBool) -> bool {
    stop.load(Ordering::Relaxed)
}

#[cfg(windows)]
#[allow(unsafe_code, reason = "ReadDirectoryChangesW and overlapped I/O")]
mod win {
    use super::Change;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_NOTIFY_ENUM_DIR, GetLastError, HANDLE, INVALID_HANDLE_VALUE,
        WAIT_TIMEOUT,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OVERLAPPED, FILE_LIST_DIRECTORY,
        FILE_NOTIFY_CHANGE_ATTRIBUTES, FILE_NOTIFY_CHANGE_CREATION, FILE_NOTIFY_CHANGE_DIR_NAME,
        FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_CHANGE_SIZE,
        FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING, ReadDirectoryChangesW,
    };
    use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResultEx, OVERLAPPED};
    use windows_sys::Win32::System::Threading::CreateEventW;

    struct Handle(HANDLE);
    // SAFETY: a kernel handle may be used and closed from any thread.
    unsafe impl Send for Handle {}
    impl Drop for Handle {
        fn drop(&mut self) {
            // SAFETY: the handle is open and owned here.
            unsafe { CloseHandle(self.0) };
        }
    }

    pub fn watch(
        folder: &Path,
        subtree: bool,
        buffer: usize,
        stop: Arc<AtomicBool>,
        mut on_change: impl FnMut(Vec<Change>) + Send + 'static,
    ) -> Result<std::thread::JoinHandle<()>, String> {
        let wide: Vec<u16> = folder.as_os_str().encode_wide().chain(Some(0)).collect();
        // SAFETY: `wide` is NUL-terminated and outlives the call; the other
        // arguments are constants or null.
        let h = unsafe {
            CreateFileW(
                wide.as_ptr(),
                FILE_LIST_DIRECTORY,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                std::ptr::null(),
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED,
                std::ptr::null_mut(),
            )
        };
        if h == INVALID_HANDLE_VALUE {
            // SAFETY: reads this thread's last error.
            let code = unsafe { GetLastError() };
            return Err(format!(
                "{}: cannot be watched (error {code})",
                folder.display()
            ));
        }
        let dir = Handle(h);
        // SAFETY: a manual-reset event without a name.
        let event = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
        if event.is_null() {
            return Err("no event for watching".into());
        }
        let event = Handle(event);
        let size = buffer.clamp(4096, 64 * 1024) & !3;
        // Changes count from the first request on: `watch` returns once it
        // is issued, so nothing after the call is missed.
        let (armed, is_armed) = std::sync::mpsc::sync_channel::<()>(1);
        let mut armed = Some(armed);
        let thread = std::thread::Builder::new()
            .name("gf-watch".into())
            .spawn(move || {
                // The whole handles move here (not their raw fields), so they
                // are closed when the thread ends.
                let (dir, event) = (dir, event);
                // DWORD-aligned, as ReadDirectoryChangesW asks.
                let mut buf = vec![0u32; size / 4];
                let filter = FILE_NOTIFY_CHANGE_FILE_NAME
                    | FILE_NOTIFY_CHANGE_DIR_NAME
                    | FILE_NOTIFY_CHANGE_ATTRIBUTES
                    | FILE_NOTIFY_CHANGE_SIZE
                    | FILE_NOTIFY_CHANGE_LAST_WRITE
                    | FILE_NOTIFY_CHANGE_CREATION;
                'watch: while !stop.load(Ordering::Relaxed) {
                    // SAFETY: an all-zero OVERLAPPED is valid; the event is set
                    // for the completion.
                    let mut ov: OVERLAPPED = unsafe { std::mem::zeroed() };
                    ov.hEvent = event.0;
                    // SAFETY: `buf` and `ov` stay alive and unmoved until the
                    // request completes or is cancelled and waited for below.
                    let ok = unsafe {
                        ReadDirectoryChangesW(
                            dir.0,
                            buf.as_mut_ptr().cast(),
                            (buf.len() * 4) as u32,
                            i32::from(subtree),
                            filter,
                            std::ptr::null_mut(),
                            &mut ov,
                            None,
                        )
                    };
                    if ok == 0 {
                        return;
                    }
                    if let Some(a) = armed.take() {
                        let _ = a.send(());
                    }
                    let mut got = 0u32;
                    loop {
                        // SAFETY: waits for the request issued above, at most
                        // 500 ms.
                        let done = unsafe { GetOverlappedResultEx(dir.0, &ov, &mut got, 500, 0) };
                        if done != 0 {
                            break;
                        }
                        // SAFETY: reads this thread's last error.
                        let err = unsafe { GetLastError() };
                        if err == WAIT_TIMEOUT && !stop.load(Ordering::Relaxed) {
                            continue;
                        }
                        // Stopping or failed: cancel and wait for the
                        // cancellation, so `buf` and `ov` are no longer used.
                        // SAFETY: cancels the request on this handle, then
                        // waits for it without a timeout.
                        unsafe {
                            CancelIoEx(dir.0, &ov);
                            GetOverlappedResultEx(dir.0, &ov, &mut got, u32::MAX, 0);
                        }
                        if err == ERROR_NOTIFY_ENUM_DIR {
                            on_change(vec![Change::Overflow]);
                            continue 'watch;
                        }
                        return;
                    }
                    if got == 0 {
                        // The buffer overflowed: the changes are lost.
                        on_change(vec![Change::Overflow]);
                        continue;
                    }
                    // SAFETY: `got` bytes of `buf` were written.
                    let bytes = unsafe {
                        std::slice::from_raw_parts(buf.as_ptr().cast::<u8>(), got as usize)
                    };
                    let changes: Vec<Change> = super::parse_notifications(bytes)
                        .into_iter()
                        .map(Change::Path)
                        .collect();
                    if !changes.is_empty() {
                        on_change(changes);
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        match is_armed.recv_timeout(std::time::Duration::from_secs(5)) {
            Ok(()) => Ok(thread),
            Err(_) => Err(format!("{}: cannot be watched", folder.display())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(next: u32, action: u32, name: &str) -> Vec<u8> {
        let units: Vec<u16> = name.encode_utf16().collect();
        let mut v = Vec::new();
        v.extend_from_slice(&next.to_le_bytes());
        v.extend_from_slice(&action.to_le_bytes());
        v.extend_from_slice(&((units.len() * 2) as u32).to_le_bytes());
        for u in units {
            v.extend_from_slice(&u.to_le_bytes());
        }
        while v.len() % 4 != 0 {
            v.push(0);
        }
        v
    }

    #[test]
    fn parses_a_notification_chain() {
        let first = record(0, 1, r"docs\a.txt");
        let mut buf = record(first.len() as u32, 1, r"docs\a.txt");
        buf.extend(record(0, 2, "b.md"));
        assert_eq!(
            parse_notifications(&buf),
            [PathBuf::from(r"docs\a.txt"), PathBuf::from("b.md")]
        );
        assert!(parse_notifications(&[]).is_empty());
    }

    #[cfg(windows)]
    #[test]
    fn reports_changes_in_a_folder() {
        let dir = std::env::temp_dir().join(format!("gf-watch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, rx) = std::sync::mpsc::channel();
        let h = watch(&dir, true, 64 * 1024, stop.clone(), move |c| {
            let _ = tx.send(c);
        })
        .unwrap();
        std::thread::sleep(std::time::Duration::from_millis(100));
        std::fs::write(dir.join("sub").join("new.txt"), b"x").unwrap();
        let got = rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
        assert!(
            got.contains(&Change::Path(PathBuf::from(r"sub\new.txt"))),
            "{got:?}"
        );
        stop.store(true, Ordering::Relaxed);
        h.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
