//! The Windows shell for the desktop app's file actions (M3.5): copy, move
//! and delete through the shell's own progress, conflict and confirmation
//! dialogs (`SHFileOperationW`), files on the clipboard as Explorer puts
//! them there, the Properties window, the Explorer context menu, dragging
//! files out of the window, and the folder and Save As pickers.
//!
//! The functions that show a window (`context_menu`, `drag_files`,
//! `pick_folder`, `save_file`) must run on the window's UI thread, which
//! has OLE initialised; the others may run anywhere.

use crate::dropfiles;
use std::ffi::c_void;
use std::mem::ManuallyDrop;
use windows::Win32::Foundation::{
    DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS, HANDLE, HGLOBAL, HWND,
    LPARAM, LRESULT, POINT, S_OK, WPARAM,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree, IDataObject,
};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, RegisterClipboardFormatW,
    SetClipboardData,
};
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows::Win32::System::Ole::{
    DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_MOVE, DoDragDrop, IDropSource,
    IDropSource_Impl,
};
use windows::Win32::System::SystemServices::{MK_LBUTTON, MODIFIERKEYS_FLAGS};
use windows::Win32::UI::Shell::Common::{COMDLG_FILTERSPEC, ITEMIDLIST};
use windows::Win32::UI::Shell::{
    CMF_EXTENDEDVERBS, CMF_NORMAL, CMIC_MASK_PTINVOKE, CMINVOKECOMMANDINFOEX, DefSubclassProc,
    FOS_FORCEFILESYSTEM, FOS_OVERWRITEPROMPT, FOS_PICKFOLDERS, FileOpenDialog, FileSaveDialog,
    GCS_VERBW, IContextMenu, IContextMenu3, IFileOpenDialog, IFileSaveDialog, ILFree,
    RemoveWindowSubclass, SHCreateDataObject, SHFILEOPSTRUCTW, SHFileOperationW,
    SHGetDesktopFolder, SHMultiFileProperties, SHOP_FILEPATH, SHObjectProperties,
    SHParseDisplayName, SIGDN_FILESYSPATH, SetWindowSubclass,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreatePopupMenu, DeleteMenu, DestroyMenu, GetCursorPos, GetMenuItemCount, GetMenuItemID,
    InsertMenuW, MF_BYPOSITION, MF_SEPARATOR, MF_STRING, SW_SHOWNORMAL, TPM_RETURNCMD,
    TPM_RIGHTBUTTON, TrackPopupMenuEx, WM_DRAWITEM, WM_INITMENUPOPUP, WM_MEASUREITEM, WM_MENUCHAR,
};
use windows::core::{BOOL, HRESULT, Interface, PCSTR, PCWSTR, PWSTR, implement};

/// Command ids of Glass Finder's own context menu items, above the
/// shell's (1 to 0x7FFF).
const OWN_FIRST: usize = 0x8000;
/// `CF_HDROP`.
const CF_HDROP: u32 = 15;
/// `CMIC_MASK_UNICODE` (the same bit as `SEE_MASK_UNICODE`).
const CMIC_MASK_UNICODE: u32 = 0x4000;
const FO_MOVE: u32 = 1;
const FO_COPY: u32 = 2;
const FO_DELETE: u32 = 3;
const FOF_MULTIDESTFILES: u16 = 0x1;
const FOF_RENAMEONCOLLISION: u16 = 0x8;
const FOF_ALLOWUNDO: u16 = 0x40;
/// `FOF_SILENT | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_NOCONFIRMMKDIR`.
const FOF_NO_UI: u16 = 0x614;
const FOF_WANTNUKEWARNING: u16 = 0x4000;

/// Runs `f` with COM initialised as a single-threaded apartment on this
/// thread, as the shell functions ask.
pub fn with_com<T>(f: impl FnOnce() -> T) -> T {
    use windows::Win32::System::Com::{
        COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
    };
    // SAFETY: initialises COM for this thread only; balanced below.
    let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
    let out = f();
    if hr.is_ok() {
        // SAFETY: balances the successful CoInitializeEx above, same thread.
        unsafe { CoUninitialize() };
    }
    out
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// Paths as the double-NUL-terminated list `SHFileOperationW` takes.
fn list(paths: &[String]) -> Vec<u16> {
    let mut out: Vec<u16> = paths
        .iter()
        .flat_map(|p| p.encode_utf16().chain(Some(0)))
        .collect();
    out.push(0);
    out
}

/// A shell file operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileOp {
    /// Copy into a folder (or onto the paired targets).
    Copy,
    /// Move into a folder (or onto the paired targets).
    Move,
    /// To the Recycle Bin.
    Recycle,
    /// Delete permanently.
    Delete,
}

/// Runs a shell file operation on `sources`. `to` is a folder, or with
/// `paired` one target path per source. The shell shows its progress,
/// conflict and confirmation dialogs owned by `hwnd`, unless `silent`.
/// Returns `false` when the user cancelled some of it.
///
/// # Errors
///
/// The shell's error code when it failed.
pub fn file_operation(
    hwnd: isize,
    op: FileOp,
    sources: &[String],
    to: &[String],
    paired: bool,
    silent: bool,
) -> Result<bool, String> {
    if sources.is_empty() {
        return Ok(true);
    }
    let from = list(sources);
    let target = list(to);
    let mut flags = match op {
        FileOp::Copy | FileOp::Move => FOF_ALLOWUNDO,
        FileOp::Recycle => FOF_ALLOWUNDO | FOF_WANTNUKEWARNING,
        FileOp::Delete => 0,
    };
    if paired {
        flags |= FOF_MULTIDESTFILES;
    }
    // Pasting into the folder an item is in makes "name - Copy".
    if op == FileOp::Copy
        && !paired
        && to.len() == 1
        && sources
            .iter()
            .any(|s| parent(s).eq_ignore_ascii_case(to[0].trim_end_matches('\\')))
    {
        flags |= FOF_RENAMEONCOLLISION;
    }
    if silent {
        flags |= FOF_NO_UI;
    }
    let mut op_struct = SHFILEOPSTRUCTW {
        hwnd: HWND(hwnd as *mut c_void),
        wFunc: match op {
            FileOp::Copy => FO_COPY,
            FileOp::Move => FO_MOVE,
            FileOp::Recycle | FileOp::Delete => FO_DELETE,
        },
        pFrom: PCWSTR(from.as_ptr()),
        pTo: if to.is_empty() {
            PCWSTR::null()
        } else {
            PCWSTR(target.as_ptr())
        },
        fFlags: flags,
        fAnyOperationsAborted: BOOL(0),
        hNameMappings: std::ptr::null_mut(),
        lpszProgressTitle: PCWSTR::null(),
    };
    // SAFETY: the struct is fully initialised; `from` and `target` are
    // double-NUL-terminated lists that outlive the call.
    let code = unsafe { SHFileOperationW(&mut op_struct) };
    if code != 0 {
        // 0x4C7 (ERROR_CANCELLED) and the shell's own "aborted" code.
        if code == 0x4C7 || code == 0x75 {
            return Ok(false);
        }
        return Err(format!(
            "the shell could not finish the operation (code 0x{code:X})"
        ));
    }
    Ok(!op_struct.fAnyOperationsAborted.as_bool())
}

fn parent(path: &str) -> &str {
    path.rfind('\\').map_or("", |i| &path[..i])
}

/// Puts files on the clipboard as Explorer does: `CF_HDROP` and
/// `Preferred DropEffect` (cut or copy).
///
/// # Errors
///
/// When the clipboard cannot be opened or written.
pub fn set_clipboard_files(paths: &[String], cut: bool) -> Result<(), String> {
    let drop = dropfiles::encode(paths);
    let effect = dropfiles::drop_effect(cut).to_le_bytes();
    let format = preferred_drop_effect();
    let _clipboard = Clipboard::open()?;
    // SAFETY: the clipboard is open by this thread.
    unsafe { EmptyClipboard() }.map_err(|e| e.to_string())?;
    put(CF_HDROP, &drop)?;
    put(format, &effect)?;
    Ok(())
}

/// Empties the clipboard (after pasting a cut).
pub fn clear_clipboard() {
    if let Ok(_clipboard) = Clipboard::open() {
        // SAFETY: the clipboard is open by this thread.
        let _ = unsafe { EmptyClipboard() };
    }
}

/// The files on the clipboard and whether they were cut; `None` when it
/// holds no files.
pub fn clipboard_files() -> Option<(Vec<String>, bool)> {
    let _clipboard = Clipboard::open().ok()?;
    let paths = dropfiles::decode(&get(CF_HDROP)?);
    if paths.is_empty() {
        return None;
    }
    let cut = get(preferred_drop_effect())
        .filter(|b| b.len() >= 4)
        .is_some_and(|b| dropfiles::is_cut(u32::from_le_bytes([b[0], b[1], b[2], b[3]])));
    Some((paths, cut))
}

fn preferred_drop_effect() -> u32 {
    let name = wide("Preferred DropEffect");
    // SAFETY: `name` is NUL-terminated and outlives the call.
    unsafe { RegisterClipboardFormatW(PCWSTR(name.as_ptr())) }
}

/// The clipboard, open until dropped.
struct Clipboard;

impl Clipboard {
    fn open() -> Result<Self, String> {
        // Another program may hold it for a moment.
        for _ in 0..10 {
            // SAFETY: no owner window; balanced by `CloseClipboard` in drop.
            if unsafe { OpenClipboard(None) }.is_ok() {
                return Ok(Self);
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        Err("the clipboard is in use by another program".into())
    }
}

impl Drop for Clipboard {
    fn drop(&mut self) {
        // SAFETY: opened by `open` on this thread.
        let _ = unsafe { CloseClipboard() };
    }
}

fn put(format: u32, data: &[u8]) -> Result<(), String> {
    // SAFETY: a movable block of `data.len()` bytes; locked, filled and
    // unlocked before the clipboard takes ownership of it.
    unsafe {
        let mem = GlobalAlloc(GMEM_MOVEABLE, data.len()).map_err(|e| e.to_string())?;
        let p = GlobalLock(mem).cast::<u8>();
        if p.is_null() {
            return Err("out of memory".into());
        }
        std::ptr::copy_nonoverlapping(data.as_ptr(), p, data.len());
        let _ = GlobalUnlock(mem);
        SetClipboardData(format, Some(HANDLE(mem.0))).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn get(format: u32) -> Option<Vec<u8>> {
    // SAFETY: the clipboard is open; the handle stays owned by it and is
    // only read between lock and unlock.
    unsafe {
        let h = GetClipboardData(format).ok()?;
        let mem = HGLOBAL(h.0);
        let size = GlobalSize(mem);
        let p = GlobalLock(mem).cast::<u8>();
        if p.is_null() {
            return None;
        }
        let out = std::slice::from_raw_parts(p, size).to_vec();
        let _ = GlobalUnlock(mem);
        Some(out)
    }
}

/// Absolute item id lists of paths, freed when dropped.
struct Pidls(Vec<*mut ITEMIDLIST>);

impl Pidls {
    fn of(paths: &[String]) -> Result<Self, String> {
        let mut out = Self(Vec::with_capacity(paths.len()));
        for p in paths {
            let w = wide(p);
            let mut pidl = std::ptr::null_mut();
            // SAFETY: `w` is NUL-terminated; the result is a pidl we own.
            unsafe { SHParseDisplayName(PCWSTR(w.as_ptr()), None, &mut pidl, 0, None) }
                .map_err(|e| format!("{p}: {e}"))?;
            out.0.push(pidl);
        }
        Ok(out)
    }

    fn as_const(&self) -> Vec<*const ITEMIDLIST> {
        self.0.iter().map(|&p| p.cast_const()).collect()
    }
}

impl Drop for Pidls {
    fn drop(&mut self) {
        for &p in &self.0 {
            // SAFETY: each pidl came from SHParseDisplayName and is freed once.
            unsafe { ILFree(Some(p.cast_const())) };
        }
    }
}

/// A shell data object of `paths` (`CFSTR_SHELLIDLIST`, `CF_HDROP`).
fn data_object(hwnd: HWND, pidls: &Pidls) -> Result<IDataObject, String> {
    let list = pidls.as_const();
    // SAFETY: absolute pidls under the desktop folder.
    unsafe {
        let desktop = SHGetDesktopFolder().map_err(|e| e.to_string())?;
        desktop
            .GetUIObjectOf::<IDataObject>(hwnd, &list, None)
            .or_else(|_| SHCreateDataObject(None, Some(&list), None))
            .map_err(|e| e.to_string())
    }
}

/// Shows the Properties window of `paths` (one window for several).
///
/// # Errors
///
/// When the shell cannot show it.
pub fn show_properties(hwnd: isize, paths: &[String]) -> Result<(), String> {
    let hwnd = HWND(hwnd as *mut c_void);
    if let [one] = paths {
        let w = wide(one);
        // SAFETY: `w` is NUL-terminated and outlives the call.
        let ok = unsafe {
            SHObjectProperties(
                Some(hwnd),
                SHOP_FILEPATH,
                PCWSTR(w.as_ptr()),
                PCWSTR::null(),
            )
        };
        return if ok.as_bool() {
            Ok(())
        } else {
            Err("the shell could not show the properties".into())
        };
    }
    let pidls = Pidls::of(paths)?;
    let data = data_object(hwnd, &pidls)?;
    // SAFETY: a shell data object of the items.
    unsafe { SHMultiFileProperties(&data, 0) }.map_err(|e| e.to_string())
}

/// What the user chose in the context menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuChoice {
    /// Closed without a choice.
    None,
    /// The shell ran the command.
    Ran(String),
    /// A verb Glass Finder runs itself (`rename`).
    Own(String),
}

/// The IContextMenu3 the subclass hands menu messages to while the menu
/// is open.
static MENU: std::sync::Mutex<usize> = std::sync::Mutex::new(0);

unsafe extern "system" fn menu_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    if matches!(
        msg,
        WM_INITMENUPOPUP | WM_DRAWITEM | WM_MEASUREITEM | WM_MENUCHAR
    ) {
        let raw = *MENU
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if raw != 0 {
            // SAFETY: `raw` is the IContextMenu3 kept alive by
            // `context_menu` while the subclass is installed; borrowed, not
            // released.
            let menu = ManuallyDrop::new(unsafe { IContextMenu3::from_raw(raw as *mut c_void) });
            let mut result = LRESULT(0);
            // SAFETY: forwards the message as the interface documents.
            if unsafe { menu.HandleMenuMsg2(msg, wparam, lparam, Some(&mut result)) }.is_ok() {
                return result;
            }
        }
    }
    // SAFETY: the default handling of a subclassed window.
    unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
}

/// Shows the Explorer context menu of `paths` at screen point `at` (the
/// cursor when `None`), with the extended verbs when `extended` (Shift)
/// and Glass Finder's `own` items on top (chosen: `Own("item:<index>")`).
/// Rename is left to Glass Finder; every other command runs in the shell.
///
/// # Errors
///
/// When a path cannot be read by the shell or the menu cannot be built.
pub fn context_menu(
    hwnd: isize,
    paths: &[String],
    at: Option<(i32, i32)>,
    extended: bool,
    own: &[String],
    remove_verbs: &[String],
) -> Result<MenuChoice, String> {
    let hwnd = HWND(hwnd as *mut c_void);
    let pidls = Pidls::of(paths)?;
    let list = pidls.as_const();
    // SAFETY: COM calls on the UI thread with valid pidls; the menu handle
    // is destroyed and the subclass removed before returning.
    unsafe {
        let desktop = SHGetDesktopFolder().map_err(|e| e.to_string())?;
        let menu: IContextMenu = desktop
            .GetUIObjectOf(hwnd, &list, None)
            .map_err(|e| e.to_string())?;
        let hmenu = CreatePopupMenu().map_err(|e| e.to_string())?;
        let flags = CMF_NORMAL | if extended { CMF_EXTENDEDVERBS } else { 0 };
        let hr = menu.QueryContextMenu(hmenu, 0, 1, 0x7FFF, flags);
        if hr.is_err() {
            let _ = DestroyMenu(hmenu);
            return Err(hr.message());
        }
        // Verbs the settings remove (`context_menu_remove_verbs`).
        if !remove_verbs.is_empty() {
            let count = GetMenuItemCount(Some(hmenu));
            for pos in (0..count.max(0)).rev() {
                let id = GetMenuItemID(hmenu, pos);
                if id == u32::MAX || id == 0 {
                    continue;
                }
                let mut buf = [0u16; 128];
                if menu
                    .GetCommandString(
                        (id - 1) as usize,
                        GCS_VERBW,
                        None,
                        windows::core::PSTR(buf.as_mut_ptr().cast()),
                        buf.len() as u32,
                    )
                    .is_ok()
                {
                    let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
                    let verb = String::from_utf16_lossy(&buf[..n]);
                    if remove_verbs.iter().any(|v| v.eq_ignore_ascii_case(&verb)) {
                        let _ = DeleteMenu(hmenu, pos as u32, MF_BYPOSITION);
                    }
                }
            }
        }
        // Glass Finder's own items first (ACT-013), then a separator.
        for (i, label) in own.iter().enumerate() {
            let w = wide(label);
            let _ = InsertMenuW(
                hmenu,
                i as u32,
                MF_BYPOSITION | MF_STRING,
                OWN_FIRST + i,
                PCWSTR(w.as_ptr()),
            );
        }
        if !own.is_empty() {
            let _ = InsertMenuW(
                hmenu,
                own.len() as u32,
                MF_BYPOSITION | MF_SEPARATOR,
                0,
                PCWSTR::null(),
            );
        }
        let point = match at {
            Some((x, y)) => POINT { x, y },
            None => {
                let mut p = POINT::default();
                let _ = GetCursorPos(&mut p);
                p
            }
        };
        let menu3 = menu.cast::<IContextMenu3>().ok();
        if let Some(m) = &menu3 {
            *MENU
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = m.as_raw() as usize;
            let _ = SetWindowSubclass(hwnd, Some(menu_proc), 0x6746, 0);
        }
        let id = TrackPopupMenuEx(
            hmenu,
            (TPM_RETURNCMD | TPM_RIGHTBUTTON).0,
            point.x,
            point.y,
            hwnd,
            None,
        )
        .0;
        if menu3.is_some() {
            let _ = RemoveWindowSubclass(hwnd, Some(menu_proc), 0x6746);
            *MENU
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = 0;
        }
        let _ = DestroyMenu(hmenu);
        if id <= 0 {
            return Ok(MenuChoice::None);
        }
        if id as usize >= OWN_FIRST {
            return Ok(MenuChoice::Own(format!("item:{}", id as usize - OWN_FIRST)));
        }
        let offset = (id - 1) as usize;
        let mut verb = [0u16; 128];
        let verb = if menu
            .GetCommandString(
                offset,
                GCS_VERBW,
                None,
                windows::core::PSTR(verb.as_mut_ptr().cast()),
                verb.len() as u32,
            )
            .is_ok()
        {
            let n = verb.iter().position(|&c| c == 0).unwrap_or(verb.len());
            String::from_utf16_lossy(&verb[..n])
        } else {
            String::new()
        };
        if verb.eq_ignore_ascii_case("rename") {
            return Ok(MenuChoice::Own("rename".into()));
        }
        let info = CMINVOKECOMMANDINFOEX {
            cbSize: size_of::<CMINVOKECOMMANDINFOEX>() as u32,
            fMask: CMIC_MASK_UNICODE | CMIC_MASK_PTINVOKE,
            hwnd,
            // MAKEINTRESOURCE(offset): the command's offset in the pointer.
            lpVerb: PCSTR(offset as *const u8),
            lpVerbW: PCWSTR(offset as *const u16),
            nShow: SW_SHOWNORMAL.0,
            ptInvoke: point,
            ..Default::default()
        };
        menu.InvokeCommand(std::ptr::from_ref(&info).cast())
            .map_err(|e| e.to_string())?;
        Ok(MenuChoice::Ran(verb))
    }
}

#[implement(IDropSource)]
struct DropSource;

impl IDropSource_Impl for DropSource_Impl {
    fn QueryContinueDrag(&self, escape: BOOL, keys: MODIFIERKEYS_FLAGS) -> HRESULT {
        if escape.as_bool() {
            DRAGDROP_S_CANCEL
        } else if keys.0 & MK_LBUTTON.0 == 0 {
            DRAGDROP_S_DROP
        } else {
            S_OK
        }
    }

    fn GiveFeedback(&self, _effect: DROPEFFECT) -> HRESULT {
        DRAGDROP_S_USEDEFAULTCURSORS
    }
}

/// Drags `paths` out of the window while the left button is down, as
/// Explorer does (copy, move or link, as the target and keys choose).
/// Returns whether something was dropped and whether it was moved.
///
/// # Errors
///
/// When a path cannot be read by the shell.
pub fn drag_files(hwnd: isize, paths: &[String]) -> Result<(bool, bool), String> {
    let hwnd = HWND(hwnd as *mut c_void);
    let pidls = Pidls::of(paths)?;
    let data = data_object(hwnd, &pidls)?;
    let source: IDropSource = DropSource.into();
    let mut effect = DROPEFFECT(0);
    // SAFETY: OLE is initialised on the UI thread; the objects outlive the
    // modal drag loop.
    let hr = unsafe {
        DoDragDrop(
            &data,
            &source,
            DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK,
            &mut effect,
        )
    };
    Ok((
        hr == DRAGDROP_S_DROP,
        hr == DRAGDROP_S_DROP && effect.0 & DROPEFFECT_MOVE.0 != 0,
    ))
}

/// The folder picker; `None` when cancelled.
pub fn pick_folder(hwnd: isize, title: &str) -> Option<String> {
    // SAFETY: COM calls on the UI thread; the returned string is freed.
    unsafe {
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let options = dialog.GetOptions().ok()?;
        dialog
            .SetOptions(options | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM)
            .ok()?;
        let t = wide(title);
        let _ = dialog.SetTitle(PCWSTR(t.as_ptr()));
        dialog.Show(Some(HWND(hwnd as *mut c_void))).ok()?;
        let item = dialog.GetResult().ok()?;
        take_string(item.GetDisplayName(SIGDN_FILESYSPATH).ok()?)
    }
}

/// The Open dialog with `types` (description, extension); `None` when
/// cancelled.
pub fn open_file(hwnd: isize, title: &str, types: &[(&str, &str)]) -> Option<String> {
    let names: Vec<(Vec<u16>, Vec<u16>)> = types
        .iter()
        .map(|(d, e)| (wide(&format!("{d} (*.{e})")), wide(&format!("*.{e}"))))
        .collect();
    let specs: Vec<COMDLG_FILTERSPEC> = names
        .iter()
        .map(|(d, e)| COMDLG_FILTERSPEC {
            pszName: PCWSTR(d.as_ptr()),
            pszSpec: PCWSTR(e.as_ptr()),
        })
        .collect();
    // SAFETY: COM calls on the UI thread; the strings outlive the dialog.
    unsafe {
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let options = dialog.GetOptions().ok()?;
        dialog.SetOptions(options | FOS_FORCEFILESYSTEM).ok()?;
        dialog.SetFileTypes(&specs).ok()?;
        let t = wide(title);
        let _ = dialog.SetTitle(PCWSTR(t.as_ptr()));
        dialog.Show(Some(HWND(hwnd as *mut c_void))).ok()?;
        let item = dialog.GetResult().ok()?;
        take_string(item.GetDisplayName(SIGDN_FILESYSPATH).ok()?)
    }
}

/// The Save As dialog with `types` (description, extension), the first
/// chosen; returns the path and the index of the chosen type, or `None`.
pub fn save_file(
    hwnd: isize,
    title: &str,
    name: &str,
    types: &[(&str, &str)],
) -> Option<(String, usize)> {
    let names: Vec<(Vec<u16>, Vec<u16>)> = types
        .iter()
        .map(|(d, e)| (wide(&format!("{d} (*.{e})")), wide(&format!("*.{e}"))))
        .collect();
    let specs: Vec<COMDLG_FILTERSPEC> = names
        .iter()
        .map(|(d, e)| COMDLG_FILTERSPEC {
            pszName: PCWSTR(d.as_ptr()),
            pszSpec: PCWSTR(e.as_ptr()),
        })
        .collect();
    // SAFETY: COM calls on the UI thread; the strings outlive the dialog.
    unsafe {
        let dialog: IFileSaveDialog =
            CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let options = dialog.GetOptions().ok()?;
        dialog
            .SetOptions(options | FOS_OVERWRITEPROMPT | FOS_FORCEFILESYSTEM)
            .ok()?;
        dialog.SetFileTypes(&specs).ok()?;
        dialog.SetFileTypeIndex(1).ok()?;
        let ext = wide(types.first().map_or("", |t| t.1));
        let _ = dialog.SetDefaultExtension(PCWSTR(ext.as_ptr()));
        let t = wide(title);
        let _ = dialog.SetTitle(PCWSTR(t.as_ptr()));
        let n = wide(name);
        let _ = dialog.SetFileName(PCWSTR(n.as_ptr()));
        dialog.Show(Some(HWND(hwnd as *mut c_void))).ok()?;
        let index = dialog.GetFileTypeIndex().ok()? as usize;
        let item = dialog.GetResult().ok()?;
        let path = take_string(item.GetDisplayName(SIGDN_FILESYSPATH).ok()?)?;
        Some((path, index.saturating_sub(1)))
    }
}

/// A shell-allocated string, freed.
fn take_string(p: PWSTR) -> Option<String> {
    if p.is_null() {
        return None;
    }
    // SAFETY: a NUL-terminated string from the shell, freed once after
    // copying.
    unsafe {
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0.cast_const().cast()));
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Copy, move and permanent delete of files in a temporary folder,
    /// without any window (`silent`). The Recycle Bin is not touched.
    #[test]
    fn copies_moves_and_deletes_files() {
        let dir = std::env::temp_dir().join(format!("gf-shell-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("in")).unwrap();
        std::fs::create_dir_all(dir.join("out")).unwrap();
        let p = |n: &str| dir.join(n).to_string_lossy().into_owned();
        std::fs::write(p("in\\a.txt"), "A").unwrap();
        assert!(
            file_operation(0, FileOp::Copy, &[p("in\\a.txt")], &[p("out")], false, true).unwrap()
        );
        assert_eq!(std::fs::read_to_string(p("out\\a.txt")).unwrap(), "A");
        // A copy into the item's own folder gets a new name.
        assert!(
            file_operation(0, FileOp::Copy, &[p("in\\a.txt")], &[p("in")], false, true).unwrap()
        );
        assert_eq!(std::fs::read_dir(p("in")).unwrap().count(), 2);
        assert!(
            file_operation(
                0,
                FileOp::Move,
                &[p("out\\a.txt")],
                &[p("in\\b.txt")],
                true,
                true
            )
            .unwrap()
        );
        assert!(std::path::Path::new(&p("in\\b.txt")).exists());
        assert!(!std::path::Path::new(&p("out\\a.txt")).exists());
        assert!(file_operation(0, FileOp::Delete, &[p("in\\b.txt")], &[], false, true).unwrap());
        assert!(!std::path::Path::new(&p("in\\b.txt")).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
