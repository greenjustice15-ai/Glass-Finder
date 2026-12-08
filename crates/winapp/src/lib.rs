//! Windows desktop helpers shared by Glass Finder's executables.
//!
//! [`explain_if_started_from_explorer`]: a console program (`gf.exe`, the
//! service) started by a double-click in Explorer gets a console window of its
//! own that closes as soon as the program ends, so its output flashes by
//! unread. Such a start is detected and answered with a message box instead.
//!
//! For the desktop app: [`fixed_drives`] (what to index), [`shell_open`] and
//! [`reveal_in_explorer`] (open a result, open its folder), and
//! [`process_memory`] (for the status and measurements).
//!
//! Windows-only behaviour in a crate that builds everywhere: elsewhere the
//! functions do nothing.

/// The title of Glass Finder's message boxes.
pub const TITLE: &str = "Glass Finder";

/// If this process was started from Explorer (it is alone in a console that
/// was created for it), hides that console, shows `message` in a message box
/// with the Glass Finder icon, and returns `true`. Otherwise (started from a
/// terminal, by a test or by a script, or not on Windows) returns `false`
/// without doing anything.
pub fn explain_if_started_from_explorer(message: &str) -> bool {
    #[cfg(windows)]
    {
        if win::alone_in_own_console() {
            win::hide_console();
            win::message_box(TITLE, message);
            return true;
        }
    }
    let _ = message;
    false
}

/// The letters of the local fixed drives (`GetDriveTypeW` = `DRIVE_FIXED`),
/// in order: what the Phase 2 crawler indexes. Empty when not on Windows.
pub fn fixed_drives() -> Vec<char> {
    #[cfg(windows)]
    {
        win::fixed_drives()
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

/// Opens a file or folder the way Explorer's double-click does
/// (`ShellExecuteW` with the default verb), on a thread of its own with COM
/// initialised, as the shell asks. Returns at once; errors are shown by the
/// shell itself.
pub fn shell_open(path: &str) {
    #[cfg(windows)]
    {
        let path = path.to_owned();
        std::thread::spawn(move || win::with_com(|| win::shell_execute(&path)));
    }
    #[cfg(not(windows))]
    let _ = path;
}

/// Opens the folder that holds `path` in Explorer with the item selected
/// (`SHOpenFolderAndSelectItems`, which reuses an open Explorer window), on
/// a thread of its own with COM initialised. Returns at once.
pub fn reveal_in_explorer(path: &str) {
    #[cfg(windows)]
    {
        let path = path.to_owned();
        std::thread::spawn(move || win::with_com(|| win::open_folder_and_select(&path)));
    }
    #[cfg(not(windows))]
    let _ = path;
}

/// This process's memory: `(working set, private bytes)`, or `None` when it
/// cannot be read or not on Windows.
pub fn process_memory() -> Option<(u64, u64)> {
    #[cfg(windows)]
    {
        win::process_memory()
    }
    #[cfg(not(windows))]
    {
        None
    }
}

#[cfg(windows)]
#[allow(unsafe_code, reason = "Win32 FFI")]
mod win {
    use windows_sys::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
    use windows_sys::Win32::System::Com::{
        COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
    };
    use windows_sys::Win32::System::Console::{GetConsoleProcessList, GetConsoleWindow};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::ProcessStatus::{
        GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    use windows_sys::Win32::System::WindowsProgramming::DRIVE_FIXED;
    use windows_sys::Win32::UI::Shell::{
        ILCreateFromPathW, ILFree, SHOpenFolderAndSelectItems, ShellExecuteW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        MB_OK, MB_SETFOREGROUND, MB_USERICON, MSGBOXPARAMSW, MessageBoxIndirectW, SW_HIDE,
        SW_SHOWNORMAL, ShowWindow,
    };

    /// Resource id of the icon `gf-build` embeds.
    const ICON_ID: usize = 1;

    /// True when the console holds only this process: Windows created the
    /// console for it, so nobody will read what it prints.
    pub fn alone_in_own_console() -> bool {
        let mut ids = [0u32; 2];
        // SAFETY: `ids` is a writable buffer of `ids.len()` process ids, as
        // the function requires; it returns how many processes are attached.
        let n = unsafe { GetConsoleProcessList(ids.as_mut_ptr(), ids.len() as u32) };
        n == 1
    }

    pub fn hide_console() {
        // SAFETY: no arguments; returns the console window or null.
        let hwnd = unsafe { GetConsoleWindow() };
        if !hwnd.is_null() {
            // SAFETY: `hwnd` is this process's console window, checked non-null.
            unsafe { ShowWindow(hwnd, SW_HIDE) };
        }
    }

    pub fn message_box(title: &str, text: &str) {
        let text = wide(text);
        let title = wide(title);
        let params = MSGBOXPARAMSW {
            cbSize: size_of::<MSGBOXPARAMSW>() as u32,
            hwndOwner: std::ptr::null_mut(),
            // SAFETY: a null name asks for this executable's own module handle.
            hInstance: unsafe { GetModuleHandleW(std::ptr::null()) },
            lpszText: text.as_ptr(),
            lpszCaption: title.as_ptr(),
            dwStyle: MB_OK | MB_USERICON | MB_SETFOREGROUND,
            // MAKEINTRESOURCE(1): an integer resource id in the pointer.
            lpszIcon: ICON_ID as *const u16,
            dwContextHelpId: 0,
            lpfnMsgBoxCallback: None,
            dwLanguageId: 0,
        };
        // SAFETY: `params` is fully initialised with its size; the strings are
        // NUL-terminated and outlive the call, which blocks until closed.
        unsafe { MessageBoxIndirectW(&params) };
    }

    pub fn fixed_drives() -> Vec<char> {
        // SAFETY: no arguments; returns a bit mask of the drive letters.
        let mask = unsafe { GetLogicalDrives() };
        (0..26u8)
            .filter(|i| mask & (1 << i) != 0)
            .map(|i| char::from(b'A' + i))
            .filter(|&letter| {
                let root = wide(&format!("{letter}:\\"));
                // SAFETY: `root` is a NUL-terminated `X:\` that outlives the call.
                unsafe { GetDriveTypeW(root.as_ptr()) == DRIVE_FIXED }
            })
            .collect()
    }

    /// Runs `f` with COM initialised as a single-threaded apartment on this
    /// thread (the shell functions need it).
    pub fn with_com(f: impl FnOnce()) {
        // SAFETY: no reserved pointer; initialises COM for this thread only.
        let hr = unsafe {
            CoInitializeEx(
                std::ptr::null(),
                (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32,
            )
        };
        f();
        if hr >= 0 {
            // SAFETY: balances the successful CoInitializeEx above, same thread.
            unsafe { CoUninitialize() };
        }
    }

    pub fn shell_execute(path: &str) {
        let file = wide(path);
        // SAFETY: `file` is NUL-terminated and outlives the call; the other
        // pointers are null (default verb, no parameters, no directory).
        unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                std::ptr::null(),
                file.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                SW_SHOWNORMAL,
            )
        };
    }

    pub fn open_folder_and_select(path: &str) {
        let file = wide(path);
        // SAFETY: `file` is NUL-terminated and outlives the call; the result
        // is an item id list we own, or null.
        let pidl = unsafe { ILCreateFromPathW(file.as_ptr()) };
        if pidl.is_null() {
            return;
        }
        // SAFETY: `pidl` is a valid absolute item id list; with no child
        // items it names the item to select in its parent folder.
        unsafe { SHOpenFolderAndSelectItems(pidl, 0, std::ptr::null(), 0) };
        // SAFETY: `pidl` came from ILCreateFromPathW and is freed once.
        unsafe { ILFree(pidl) };
    }

    pub fn process_memory() -> Option<(u64, u64)> {
        let mut counters = PROCESS_MEMORY_COUNTERS_EX {
            cb: size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
            PageFaultCount: 0,
            PeakWorkingSetSize: 0,
            WorkingSetSize: 0,
            QuotaPeakPagedPoolUsage: 0,
            QuotaPagedPoolUsage: 0,
            QuotaPeakNonPagedPoolUsage: 0,
            QuotaNonPagedPoolUsage: 0,
            PagefileUsage: 0,
            PeakPagefileUsage: 0,
            PrivateUsage: 0,
        };
        // SAFETY: the pseudo handle of this process and a writable
        // PROCESS_MEMORY_COUNTERS_EX whose size is passed (the EX layout
        // starts with the plain one, as the API documents).
        let ok = unsafe {
            GetProcessMemoryInfo(
                GetCurrentProcess(),
                (&raw mut counters).cast::<PROCESS_MEMORY_COUNTERS>(),
                counters.cb,
            )
        };
        (ok != 0).then_some((counters.WorkingSetSize as u64, counters.PrivateUsage as u64))
    }

    /// UTF-16 with a terminating NUL.
    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_test_run_is_not_an_explorer_start() {
        // The test harness shares its console (or has none), so nothing shows.
        assert!(!explain_if_started_from_explorer("unused"));
    }

    #[cfg(windows)]
    #[test]
    fn the_system_drive_is_fixed() {
        let system = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
        let letter = system.chars().next().unwrap();
        assert!(fixed_drives().contains(&letter), "{:?}", fixed_drives());
    }

    #[test]
    fn memory_is_reported_on_windows() {
        assert_eq!(process_memory().is_some(), cfg!(windows));
    }
}
