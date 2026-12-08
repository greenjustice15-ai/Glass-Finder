//! Windows desktop helpers shared by Glass Finder's executables.
//!
//! [`explain_if_started_from_explorer`]: a console program (`gf.exe`, the
//! service) started by a double-click in Explorer gets a console window of its
//! own that closes as soon as the program ends, so its output flashes by
//! unread. Such a start is detected and answered with a message box instead.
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

#[cfg(windows)]
#[allow(unsafe_code, reason = "Win32 FFI")]
mod win {
    use windows_sys::Win32::System::Console::{GetConsoleProcessList, GetConsoleWindow};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        MB_OK, MB_SETFOREGROUND, MB_USERICON, MSGBOXPARAMSW, MessageBoxIndirectW, SW_HIDE,
        ShowWindow,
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
}
