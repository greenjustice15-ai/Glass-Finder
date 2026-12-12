//! The Tauri shell (Windows only): the main window, the commands and events
//! the React UI uses, the tray icon, the global hotkey and single-instance
//! forwarding (ARCHITECTURE section 8).
//!
//! Commands: `search`, `get_rows`, `get_status`, `open_result`, `full_path`,
//! `rebuild_index`, `ui_ready`, `hide_window`, `app_info`, `benchmark_done`.
//! Events: `results_changed` (the last search ran again on a new index),
//! `index_status` (indexing progress), `focus_search` (the window was shown by
//! the hotkey, the tray or a second start).

use crate::actions;
use crate::cli::{Benchmark, Launch};
use crate::core::{Core, IndexStatus, Notice, RowsReply, SearchReply, SearchRequest};
use crate::userapi;
use crate::userdata::UserData;
use gf_engine::index::snapshot;
use serde::Serialize;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder, WindowEvent};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

/// The global hotkey that shows and hides the window (PARITY D-010).
pub const HOTKEY: &str = "ctrl+alt+space";
const MAIN: &str = "main";

struct AppState {
    core: Arc<Core>,
    start_hidden: bool,
    benchmark: Option<Benchmark>,
    shown_once: AtomicBool,
    hotkey_registered: AtomicBool,
    /// The Show window hotkey, if set (the other one toggles).
    show_hotkey: std::sync::Mutex<Option<tauri_plugin_global_shortcut::Shortcut>>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct AppInfo {
    version: &'static str,
    hotkey: String,
    hotkey_registered: bool,
    /// The window runs the built-in benchmark (`--benchmark=<file>`).
    benchmark: bool,
}

#[tauri::command]
async fn search(state: State<'_, AppState>, request: SearchRequest) -> Result<SearchReply, String> {
    let core = state.core.clone();
    tauri::async_runtime::spawn_blocking(move || core.search(&request))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn get_rows(
    state: State<'_, AppState>,
    view_id: u64,
    start: u64,
    count: u64,
    columns: Option<Vec<String>>,
) -> Result<RowsReply, String> {
    Ok(state
        .core
        .rows_with(view_id, start, count, &columns.unwrap_or_default()))
}

#[tauri::command]
async fn selection_summary(
    state: State<'_, AppState>,
    view_id: u64,
    ranges: Vec<(u64, u64)>,
    include_folders: bool,
) -> Result<Option<crate::core::SelectionSummary>, String> {
    Ok(state
        .core
        .selection_summary(view_id, &ranges, include_folders))
}

#[tauri::command]
async fn find_row(
    state: State<'_, AppState>,
    view_id: u64,
    prefix: String,
    from: u64,
) -> Result<Option<u64>, String> {
    Ok(state.core.find_row(view_id, &prefix, from))
}

#[tauri::command]
async fn get_columns() -> Result<Vec<crate::columns::ColumnInfo>, String> {
    Ok(crate::columns::all_columns())
}

#[tauri::command]
async fn get_status(state: State<'_, AppState>) -> Result<IndexStatus, String> {
    Ok(state.core.status())
}

#[tauri::command]
async fn full_path(state: State<'_, AppState>, view_id: u64, row: u64) -> Result<String, String> {
    state
        .core
        .full_path(view_id, row)
        .ok_or_else(|| "the results changed; try again".into())
}

#[tauri::command]
async fn open_result(
    state: State<'_, AppState>,
    view_id: u64,
    row: u64,
    reveal: bool,
) -> Result<(), String> {
    let path = if reveal {
        state.core.full_path(view_id, row)
    } else {
        // Opening counts in the run history (HIST-006).
        state.core.record_run(view_id, row)
    }
    .ok_or_else(|| "the results changed; try again".to_string())?;
    if reveal {
        gf_winapp::reveal_in_explorer(&path);
    } else {
        gf_winapp::shell_open(&path);
    }
    Ok(())
}

// File actions (M3.5): the Windows shell behind `actions::Shell`, run off
// the async runtime with COM, and the pickers and menus on the UI thread.

/// The Windows shell, with dialogs owned by the main window.
struct WinShell(isize);

impl actions::Shell for WinShell {
    fn run(
        &self,
        op: actions::Op,
        sources: &[String],
        to: &[String],
        paired: bool,
    ) -> Result<bool, String> {
        use gf_winapp::shell::FileOp;
        let op = match op {
            actions::Op::Copy => FileOp::Copy,
            actions::Op::Move => FileOp::Move,
            actions::Op::Recycle => FileOp::Recycle,
            actions::Op::Delete => FileOp::Delete,
        };
        gf_winapp::shell::file_operation(self.0, op, sources, to, paired, false)
    }
}

/// The main window's handle, as a number (0 when there is none).
fn main_hwnd(app: &AppHandle) -> isize {
    app.get_webview_window(MAIN)
        .and_then(|w| w.hwnd().ok())
        .map_or(0, |h| h.0 as isize)
}

/// Runs `f` with the main window's handle on the UI thread and waits.
fn on_main<T: Send + 'static>(
    app: &AppHandle,
    f: impl FnOnce(isize) -> T + Send + 'static,
) -> Result<T, String> {
    let hwnd = main_hwnd(app);
    let (tx, rx) = std::sync::mpsc::channel();
    app.run_on_main_thread(move || {
        let _ = tx.send(f(hwnd));
    })
    .map_err(|e| e.to_string())?;
    rx.recv().map_err(|e| e.to_string())
}

/// Runs `f` on a blocking thread with COM, as the shell asks.
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(move || gf_winapp::shell::with_com(f))
        .await
        .map_err(|e| e.to_string())
}

/// At most this many items per action.
const MAX_ITEMS: usize = 100_000;

fn selected(
    state: &AppState,
    view_id: u64,
    ranges: &[(u64, u64)],
) -> Result<Vec<(String, bool)>, String> {
    let paths = state
        .core
        .paths(view_id, ranges, MAX_ITEMS)
        .ok_or_else(|| "the results changed; try again".to_string())?;
    if paths.is_empty() {
        return Err("nothing is selected".into());
    }
    Ok(paths)
}

fn only_paths(items: Vec<(String, bool)>) -> Vec<String> {
    items.into_iter().map(|(p, _)| p).collect()
}

/// Records an action for undo and returns its outcome.
fn recorded(
    state: &AppState,
    result: Result<(actions::Outcome, Option<crate::fileops::Action>), String>,
) -> Result<actions::Outcome, String> {
    let (outcome, action) = result?;
    if let Some(a) = action {
        state.core.undo().push(a);
    }
    Ok(outcome)
}

#[tauri::command]
async fn selected_paths(
    state: State<'_, AppState>,
    view_id: u64,
    ranges: Vec<(u64, u64)>,
) -> Result<Vec<String>, String> {
    selected(&state, view_id, &ranges).map(only_paths)
}

/// Ctrl+C and Ctrl+X: the files on the clipboard (ACT-005).
#[tauri::command]
async fn copy_files(
    state: State<'_, AppState>,
    view_id: u64,
    ranges: Vec<(u64, u64)>,
    cut: bool,
) -> Result<usize, String> {
    let paths = only_paths(selected(&state, view_id, &ranges)?);
    let n = paths.len();
    blocking(move || gf_winapp::shell::set_clipboard_files(&paths, cut)).await??;
    Ok(n)
}

/// Ctrl+V: the clipboard's files into the selected folder, or the folder
/// of the selected file (ACT-005).
#[tauri::command]
async fn paste_files(
    app: AppHandle,
    state: State<'_, AppState>,
    view_id: u64,
    row: u64,
) -> Result<actions::Outcome, String> {
    let (path, folder) = selected(&state, view_id, &[(row, row)])?.remove(0);
    let target = actions::paste_folder(&path, folder);
    let hwnd = main_hwnd(&app);
    let result = blocking(move || {
        let (files, cut) =
            gf_winapp::shell::clipboard_files().ok_or("the clipboard holds no files")?;
        let op = if cut {
            actions::Op::Move
        } else {
            actions::Op::Copy
        };
        let r = actions::transfer(&WinShell(hwnd), op, &files, &target);
        if cut && r.is_ok() {
            // A cut is pasted once, as in Explorer.
            gf_winapp::shell::clear_clipboard();
        }
        r
    })
    .await?;
    recorded(&state, result)
}

/// Delete and Shift+Delete (ACT-007).
#[tauri::command]
async fn delete_files(
    app: AppHandle,
    state: State<'_, AppState>,
    view_id: u64,
    ranges: Vec<(u64, u64)>,
    permanent: bool,
) -> Result<actions::Outcome, String> {
    let paths = only_paths(selected(&state, view_id, &ranges)?);
    let hwnd = main_hwnd(&app);
    let result = blocking(move || actions::delete(&WinShell(hwnd), &paths, permanent)).await?;
    recorded(&state, result)
}

/// F2: renames the selected items to `names`, one per item (ACT-008).
#[tauri::command]
async fn rename_items(
    state: State<'_, AppState>,
    view_id: u64,
    ranges: Vec<(u64, u64)>,
    names: Vec<String>,
) -> Result<actions::Outcome, String> {
    let paths = only_paths(selected(&state, view_id, &ranges)?);
    if paths.len() != names.len() {
        return Err("the selection changed; try again".into());
    }
    recorded(&state, actions::rename(&paths, &names))
}

/// The multi-file rename's preview (ACT-009, ACT-010).
#[tauri::command]
async fn rename_preview(
    state: State<'_, AppState>,
    view_id: u64,
    ranges: Vec<(u64, u64)>,
    rule: crate::fileops::RenameRule,
) -> Result<Vec<crate::fileops::PlannedRename>, String> {
    let paths = only_paths(selected(&state, view_id, &ranges)?);
    actions::preview(&paths, &rule)
}

/// Runs the multi-file rename.
#[tauri::command]
async fn rename_many(
    state: State<'_, AppState>,
    view_id: u64,
    ranges: Vec<(u64, u64)>,
    rule: crate::fileops::RenameRule,
) -> Result<actions::Outcome, String> {
    let paths = only_paths(selected(&state, view_id, &ranges)?);
    let plan = actions::preview(&paths, &rule)?;
    let names: Vec<String> = plan.into_iter().map(|p| p.to).collect();
    recorded(&state, actions::rename(&paths, &names))
}

/// Copy To and Move To (ACT-010): into `folder`, or a folder picked now.
#[tauri::command]
async fn transfer_files(
    app: AppHandle,
    state: State<'_, AppState>,
    view_id: u64,
    ranges: Vec<(u64, u64)>,
    op: String,
    folder: Option<String>,
) -> Result<Option<actions::Outcome>, String> {
    let paths = only_paths(selected(&state, view_id, &ranges)?);
    let op = if op == "move" {
        actions::Op::Move
    } else {
        actions::Op::Copy
    };
    let folder = match folder {
        Some(f) => f,
        None => {
            let title = if op == actions::Op::Move {
                "Move To"
            } else {
                "Copy To"
            };
            match on_main(&app, move |hwnd| gf_winapp::shell::pick_folder(hwnd, title))? {
                Some(f) => f,
                None => return Ok(None),
            }
        }
    };
    let hwnd = main_hwnd(&app);
    let result = blocking(move || actions::transfer(&WinShell(hwnd), op, &paths, &folder)).await?;
    recorded(&state, result).map(Some)
}

/// Alt+Enter (ACT-011).
#[tauri::command]
async fn show_properties(
    app: AppHandle,
    state: State<'_, AppState>,
    view_id: u64,
    ranges: Vec<(u64, u64)>,
) -> Result<(), String> {
    let paths = only_paths(selected(&state, view_id, &ranges)?);
    on_main(&app, move |hwnd| {
        gf_winapp::shell::show_properties(hwnd, &paths)
    })?
}

/// The Explorer context menu (ACT-012) at the cursor, or at `x`, `y`
/// (window client pixels, from the keyboard). Returns `rename` when the
/// user chose Rename, which the list does itself.
#[tauri::command]
async fn shell_menu(
    app: AppHandle,
    state: State<'_, AppState>,
    view_id: u64,
    ranges: Vec<(u64, u64)>,
    at: Option<(f64, f64)>,
    extended: bool,
    own: Vec<String>,
) -> Result<String, String> {
    let remove: Vec<String> = state
        .core
        .user()
        .settings
        .get("context_menu_remove_verbs")
        .split(';')
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
        .collect();
    let paths = only_paths(selected(&state, view_id, &ranges)?);
    let point = match (at, app.get_webview_window(MAIN)) {
        (Some((x, y)), Some(w)) => {
            let scale = w.scale_factor().unwrap_or(1.0);
            let origin = w.inner_position().map_err(|e| e.to_string())?;
            Some((origin.x + (x * scale) as i32, origin.y + (y * scale) as i32))
        }
        _ => None,
    };
    let choice = on_main(&app, move |hwnd| {
        gf_winapp::shell::context_menu(hwnd, &paths, point, extended, &own, &remove)
    })??;
    Ok(match choice {
        gf_winapp::shell::MenuChoice::Own(verb) => verb,
        _ => String::new(),
    })
}

/// Drags the selected items out of the window (ACT-014).
#[tauri::command]
async fn drag_out(
    app: AppHandle,
    state: State<'_, AppState>,
    view_id: u64,
    ranges: Vec<(u64, u64)>,
) -> Result<bool, String> {
    let paths = only_paths(selected(&state, view_id, &ranges)?);
    let (dropped, _moved) = on_main(&app, move |hwnd| gf_winapp::shell::drag_files(hwnd, &paths))??;
    Ok(dropped)
}

/// Ctrl+Z (ACT-015): undoes the last file action.
#[tauri::command]
async fn undo_last(app: AppHandle, state: State<'_, AppState>) -> Result<actions::Outcome, String> {
    let action = state.core.undo().pop().ok_or("there is nothing to undo")?;
    let hwnd = main_hwnd(&app);
    let a = action.clone();
    let result = blocking(move || actions::undo(&WinShell(hwnd), &a)).await?;
    if result.is_err() && !action.undoable() {
        // Kept, so Undo History still lists it.
        state.core.undo().push(action);
    }
    result
}

/// Edit > Undo History: what Undo would undo, newest first.
#[tauri::command]
async fn undo_list(state: State<'_, AppState>) -> Result<Vec<String>, String> {
    Ok(state
        .core
        .undo()
        .list()
        .iter()
        .map(crate::fileops::Action::label)
        .collect())
}

/// Ctrl+S (ACT-018): the rows (or the selected rows) in a file chosen in
/// the Save As dialog. Returns the path written, or `None` when cancelled.
#[tauri::command]
async fn export_results(
    app: AppHandle,
    state: State<'_, AppState>,
    view_id: u64,
    ranges: Vec<(u64, u64)>,
    columns: Vec<String>,
) -> Result<Option<String>, String> {
    use gf_engine::efu::ExportFormat;
    let chosen = on_main(&app, |hwnd| {
        let types: Vec<(&str, &str)> = ExportFormat::ALL
            .iter()
            .map(|f| (f.description(), f.extension()))
            .collect();
        gf_winapp::shell::save_file(hwnd, "Export", "Results", &types)
    })?;
    let Some((path, index)) = chosen else {
        return Ok(None);
    };
    let format = std::path::Path::new(&path)
        .extension()
        .and_then(|e| ExportFormat::from_extension(&e.to_string_lossy()))
        .unwrap_or(ExportFormat::ALL[index.min(ExportFormat::ALL.len() - 1)]);
    let file = std::fs::File::create(&path).map_err(|e| format!("{path}: {e}"))?;
    state
        .core
        .export(view_id, &ranges, &columns, format, file)
        .ok_or("the results changed; try again")?
        .map_err(|e| format!("{path}: {e}"))?;
    Ok(Some(path))
}

/// Opens the selected rows (Enter), or their folders (Ctrl+Enter), with the
/// commands of the settings when set (ACT-001 to ACT-004).
#[tauri::command]
async fn open_rows(
    state: State<'_, AppState>,
    view_id: u64,
    ranges: Vec<(u64, u64)>,
    reveal: bool,
) -> Result<usize, String> {
    let items = selected(&state, view_id, &ranges)?;
    let n = items.len();
    let commands = {
        let user = state.core.user();
        let s = &user.settings;
        (
            s.get("open_file_command2"),
            s.get("open_folder_command2"),
            s.get("open_path_command2"),
        )
    };
    for (i, (path, folder)) in items.into_iter().enumerate() {
        let template = if reveal {
            &commands.2
        } else if folder {
            &commands.1
        } else {
            &commands.0
        };
        if !reveal {
            // Opening counts in the run history (HIST-006).
            let mut row = None;
            let mut seen = 0u64;
            for &(a, b) in &ranges {
                let len = b - a + 1;
                if (i as u64) < seen + len {
                    row = Some(a + i as u64 - seen);
                    break;
                }
                seen += len;
            }
            if let Some(r) = row {
                let _ = state.core.record_run(view_id, r);
            }
        }
        match actions::command_line(template, &path) {
            Some((program, args)) => {
                use std::os::windows::process::CommandExt;
                std::process::Command::new(&program)
                    .raw_arg(&args)
                    .spawn()
                    .map_err(|e| format!("{program}: {e}"))?;
            }
            None if reveal => gf_winapp::reveal_in_explorer(&path),
            None => gf_winapp::shell_open(&path),
        }
    }
    Ok(n)
}

/// The UI scale (OPTS-002): the page's zoom, 0.75 to 2.
#[tauri::command]
async fn set_zoom(app: AppHandle, zoom: f64) -> Result<(), String> {
    let window = app.get_webview_window(MAIN).ok_or("no window")?;
    window
        .set_zoom(zoom.clamp(0.75, 2.0))
        .map_err(|e| e.to_string())
}

/// The Options dialog's pages and settings (M3.6).
#[tauri::command]
async fn get_options(state: State<'_, AppState>) -> Result<crate::options::OptionsDto, String> {
    Ok(crate::options::describe(&state.core.user().settings))
}

/// Applies the Options dialog's changes after checking every value; nothing
/// is set when one is not valid.
#[tauri::command]
async fn set_options(
    app: AppHandle,
    state: State<'_, AppState>,
    values: Vec<(String, String)>,
) -> Result<(), String> {
    if let Some(p) = values.iter().find_map(|(k, v)| crate::options::check(k, v)) {
        return Err(p);
    }
    // A changed index setting means indexing again (EXC-004, M3.7).
    let reindex = values
        .iter()
        .any(|(k, _)| crate::indexing::KEYS.contains(&k.as_str()));
    userapi::set_settings(&state.core, values);
    state.core.apply_index_settings();
    if reindex {
        start_indexing(&app, false);
    }
    Ok(())
}

/// The drives for the volume pages of the Options (M3.7).
#[tauri::command]
async fn index_drives(
    state: State<'_, AppState>,
) -> Result<Vec<crate::indexing::DriveRow>, String> {
    let drives = tauri::async_runtime::spawn_blocking(system_drives)
        .await
        .map_err(|e| e.to_string())?;
    Ok(crate::indexing::drive_rows(
        &state.core.user().settings,
        &drives,
    ))
}

/// The settings that include or leave out one drive, for the dialog to save
/// with its other changes.
#[tauri::command]
async fn drive_choice(
    state: State<'_, AppState>,
    letter: char,
    on: bool,
    monitor: Option<bool>,
) -> Result<Vec<(String, String)>, String> {
    let drives = tauri::async_runtime::spawn_blocking(system_drives)
        .await
        .map_err(|e| e.to_string())?;
    let d = drives
        .iter()
        .find(|d| d.letter == letter)
        .ok_or("no such drive")?;
    let mut s = state.core.user().settings.clone();
    if monitor == Some(true) {
        crate::indexing::set_monitored(&mut s, d, on);
    } else {
        crate::indexing::set_included(&mut s, d, on);
    }
    Ok(crate::indexing::KEYS
        .iter()
        .filter(|k| k.contains("_volume_"))
        .map(|k| ((*k).to_owned(), s.get(k)))
        .collect())
}

/// Rescan Now (IDX-023): the source named (a folder index or file list),
/// or all with `None`; indexes again when no live index has it.
#[tauri::command]
async fn rescan(
    app: AppHandle,
    state: State<'_, AppState>,
    name: Option<String>,
) -> Result<(), String> {
    if state.core.rescan(name.as_deref()) == 0 {
        start_indexing(&app, false);
    }
    Ok(())
}

/// A folder from the folder picker (Options > Folders, M3.7).
#[tauri::command]
async fn pick_folder(app: AppHandle) -> Result<Option<String>, String> {
    on_main(&app, |hwnd| {
        gf_winapp::shell::pick_folder(hwnd, "Add Folder")
    })
}

/// File > Open File List (EFU-008): the list at `path`, or one chosen in
/// Open, is searched in place of the index. Returns its path; `None` when
/// the dialog was cancelled.
#[tauri::command]
async fn open_file_list(
    app: AppHandle,
    state: State<'_, AppState>,
    path: Option<String>,
) -> Result<Option<String>, String> {
    let path = match path {
        Some(p) => p,
        None => match on_main(&app, |hwnd| {
            gf_winapp::shell::open_file(hwnd, "Open File List", &[("File lists", "efu")])
        })? {
            Some(p) => p,
            None => return Ok(None),
        },
    };
    let core = state.core.clone();
    let p = path.clone();
    tauri::async_runtime::spawn_blocking(move || core.open_file_list(std::path::Path::new(&p)))
        .await
        .map_err(|e| e.to_string())??;
    Ok(Some(path))
}

/// Index > Pause Updates (IDX-049): saved as `monitor_pause`.
#[tauri::command]
fn set_paused(state: State<'_, AppState>, on: bool) {
    userapi::set_settings(
        &state.core,
        vec![("monitor_pause".into(), if on { "1" } else { "0" }.into())],
    );
    state.core.set_paused(on);
}

/// Index > Update Indexes: the changes so far, once, while paused.
#[tauri::command]
fn update_indexes(state: State<'_, AppState>) {
    state.core.update_now();
}

/// What the Index Journal shows.
#[derive(serde::Serialize)]
struct JournalReply {
    rows: Vec<crate::journal::Entry>,
    total: usize,
    actions: Vec<String>,
}

/// Index > Index Journal (IDX-048): rows with `action` (all when empty)
/// whose path holds `text`, newest first.
#[tauri::command]
fn journal_rows(state: State<'_, AppState>, action: String, text: String) -> JournalReply {
    let j = state.core.journal();
    JournalReply {
        rows: j.query(&action, &text, 10_000),
        total: j.len(),
        actions: crate::journal::action_names(),
    }
}

/// The Index Journal's Export: the rows shown, as CSV.
#[tauri::command]
async fn journal_export(
    app: AppHandle,
    state: State<'_, AppState>,
    action: String,
    text: String,
) -> Result<Option<String>, String> {
    let Some((path, _)) = on_main(&app, |hwnd| {
        gf_winapp::shell::save_file(
            hwnd,
            "Export Index Journal",
            "Index Journal",
            &[("CSV", "csv")],
        )
    })?
    else {
        return Ok(None);
    };
    let csv = {
        let j = state.core.journal();
        j.to_csv(&j.query(&action, &text, usize::MAX))
    };
    std::fs::write(&path, csv).map_err(|e| format!("{path}: {e}"))?;
    Ok(Some(path))
}

/// The Index Journal's Open Path: Explorer at the item, selected.
#[tauri::command]
fn reveal_path(path: String) {
    gf_winapp::reveal_in_explorer(&path);
}

/// The Index Journal's Clear.
#[tauri::command]
fn journal_clear(state: State<'_, AppState>) {
    state.core.journal().clear();
}

/// File > Exit (Ctrl+Q): quits, saving the index on the way out.
#[tauri::command]
fn exit_app(app: AppHandle) {
    app.exit(0);
}

/// File > Close File List: searches run on the index again.
#[tauri::command]
fn close_file_list(state: State<'_, AppState>) -> bool {
    state.core.close_file_list()
}

/// The File List Editor's list.
#[tauri::command]
fn editor_state(state: State<'_, AppState>) -> crate::filelist::EditorState {
    state.core.editor().state()
}

/// What an editor action did.
#[derive(serde::Serialize)]
struct EditorReply {
    state: crate::filelist::EditorState,
    message: String,
}

/// A File List Editor action (EFU-010): `new`, `open`, `import`,
/// `add_file`, `add_folder`, `remove` (the `rows`), `dedupe`, `update`,
/// `save`, `save_as`, `export`. Dialogs ask for the files they need.
#[tauri::command]
async fn editor_action(
    app: AppHandle,
    state: State<'_, AppState>,
    action: String,
    rows: Vec<usize>,
) -> Result<EditorReply, String> {
    use gf_engine::efu::ExportFormat;
    let lists = [("File lists", "efu")];
    let open = |title: &'static str| {
        on_main(&app, move |hwnd| {
            gf_winapp::shell::open_file(hwnd, title, &lists)
        })
    };
    let save_as = |title: &'static str, all: bool| {
        on_main(&app, move |hwnd| {
            let types: Vec<(&str, &str)> = if all {
                [
                    ExportFormat::Efu,
                    ExportFormat::Csv,
                    ExportFormat::Tsv,
                    ExportFormat::Txt,
                    ExportFormat::M3u,
                    ExportFormat::M3u8,
                ]
                .iter()
                .map(|f| (f.description(), f.extension()))
                .collect()
            } else {
                lists.to_vec()
            };
            gf_winapp::shell::save_file(hwnd, title, "File List", &types)
        })
    };
    let message = match action.as_str() {
        "new" => {
            *state.core.editor() = crate::filelist::Editor::default();
            String::new()
        }
        "open" => match open("Open File List")? {
            Some(p) => {
                let e = crate::filelist::Editor::open(std::path::Path::new(&p))?;
                let n = e.rows.len();
                *state.core.editor() = e;
                format!("{n} entries")
            }
            None => String::new(),
        },
        "import" => match open("Import File List")? {
            Some(p) => format!(
                "{} entries added",
                state.core.editor().import(std::path::Path::new(&p))?
            ),
            None => String::new(),
        },
        "add_file" => match on_main(&app, |hwnd| {
            gf_winapp::shell::open_file(hwnd, "Add File", &[("All files", "*")])
        })? {
            Some(p) => format!(
                "{} added",
                state.core.editor().add_paths(&[p.into()], false)
            ),
            None => String::new(),
        },
        "add_folder" => match on_main(&app, |hwnd| {
            gf_winapp::shell::pick_folder(hwnd, "Add Folder")
        })? {
            Some(p) => {
                let core = state.core.clone();
                let n = tauri::async_runtime::spawn_blocking(move || {
                    core.editor().add_paths(&[p.into()], true)
                })
                .await
                .map_err(|e| e.to_string())?;
                format!("{n} added")
            }
            None => String::new(),
        },
        "remove" => format!("{} removed", state.core.editor().remove(&rows)),
        "dedupe" => format!(
            "{} duplicates removed",
            state.core.editor().remove_duplicates()
        ),
        "update" => {
            let core = state.core.clone();
            let (r, d) = tauri::async_runtime::spawn_blocking(move || core.editor().update())
                .await
                .map_err(|e| e.to_string())?;
            format!("{r} refreshed, {d} no longer there")
        }
        "save" | "save_as" => {
            let known = state
                .core
                .editor()
                .path
                .clone()
                .filter(|_| action == "save");
            let target = match known {
                Some(p) => Some(p),
                None => save_as("Save File List", false)?.map(|(p, _)| p.into()),
            };
            match target {
                Some(p) => {
                    state.core.editor().save(&p)?;
                    format!("saved to {}", p.display())
                }
                None => String::new(),
            }
        }
        "export" => match save_as("Export File List", true)? {
            Some((p, i)) => {
                let formats = [
                    ExportFormat::Efu,
                    ExportFormat::Csv,
                    ExportFormat::Tsv,
                    ExportFormat::Txt,
                    ExportFormat::M3u,
                    ExportFormat::M3u8,
                ];
                let path = std::path::PathBuf::from(&p);
                let format = path
                    .extension()
                    .and_then(|e| ExportFormat::from_extension(&e.to_string_lossy()))
                    .unwrap_or(formats[i.min(formats.len() - 1)]);
                state.core.editor().export(&path, format)?;
                format!("exported to {p}")
            }
            None => String::new(),
        },
        other => return Err(format!("unknown editor action {other}")),
    };
    Ok(EditorReply {
        state: state.core.editor().state(),
        message,
    })
}

/// A file list from the Open dialog (Options > File Lists, M3.7).
#[tauri::command]
async fn pick_file_list(app: AppHandle) -> Result<Option<String>, String> {
    on_main(&app, |hwnd| {
        gf_winapp::shell::open_file(hwnd, "Add File List", &[("File lists", "efu")])
    })
}

/// Tools > Export Settings: the settings to a file chosen in Save As.
#[tauri::command]
async fn export_settings(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Option<String>, String> {
    let Some((path, _)) = on_main(&app, |hwnd| {
        gf_winapp::shell::save_file(
            hwnd,
            "Export Settings",
            "GlassFinder.ini",
            &[("Settings", "ini")],
        )
    })?
    else {
        return Ok(None);
    };
    let text = crate::options::exported(&state.core.user().settings);
    crate::settings::write_atomic(std::path::Path::new(&path), text.as_bytes())
        .map_err(|e| format!("{path}: {e}"))?;
    Ok(Some(path))
}

/// Tools > Import Settings: the known settings of a file chosen in Open.
/// Returns how many changed and the values that were not valid.
#[tauri::command]
async fn import_settings(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Option<(usize, Vec<String>)>, String> {
    let Some(path) = on_main(&app, |hwnd| {
        gf_winapp::shell::open_file(hwnd, "Import Settings", &[("Settings", "ini")])
    })?
    else {
        return Ok(None);
    };
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{path}: {e}"))?;
    let mut user = state.core.user();
    let result = crate::options::import(&mut user.settings, &text);
    user.save_settings();
    Ok(Some(result))
}

#[tauri::command]
async fn get_lists(state: State<'_, AppState>) -> Result<userapi::ListsDto, String> {
    Ok(userapi::lists(&state.core))
}

#[tauri::command]
async fn set_filters(
    state: State<'_, AppState>,
    filters: Vec<userapi::FilterDto>,
) -> Result<(), String> {
    userapi::set_filters(&state.core, filters);
    Ok(())
}

#[tauri::command]
async fn set_bookmarks(
    state: State<'_, AppState>,
    bookmarks: Vec<userapi::BookmarkDto>,
) -> Result<(), String> {
    userapi::set_bookmarks(&state.core, bookmarks);
    Ok(())
}

#[tauri::command]
async fn set_macros(
    state: State<'_, AppState>,
    macros: Vec<userapi::MacroDto>,
) -> Result<(), String> {
    userapi::set_macros(&state.core, macros);
    Ok(())
}

#[tauri::command]
async fn search_suggestions(
    state: State<'_, AppState>,
    typed: String,
) -> Result<Vec<String>, String> {
    Ok(userapi::suggestions(&state.core, &typed))
}

#[tauri::command]
async fn record_search(state: State<'_, AppState>, text: String) -> Result<(), String> {
    state.core.record_search(&text);
    Ok(())
}

#[tauri::command]
async fn get_search_history(
    state: State<'_, AppState>,
    order: String,
) -> Result<Vec<userapi::SearchHistoryDto>, String> {
    Ok(userapi::search_history(&state.core, &order))
}

#[tauri::command]
async fn clear_search_history(state: State<'_, AppState>) -> Result<(), String> {
    state.core.user().clear_search_history();
    Ok(())
}

#[tauri::command]
async fn get_run_history(
    state: State<'_, AppState>,
) -> Result<Vec<userapi::RunHistoryDto>, String> {
    Ok(userapi::run_history(&state.core))
}

#[tauri::command]
async fn clear_run_history(state: State<'_, AppState>) -> Result<(), String> {
    state.core.user().clear_run_history();
    Ok(())
}

#[tauri::command]
async fn set_run_count(
    state: State<'_, AppState>,
    view_id: u64,
    row: u64,
    count: u64,
) -> Result<(), String> {
    state
        .core
        .set_run_count(view_id, row, count)
        .map(|_| ())
        .ok_or_else(|| "the results changed; try again".into())
}

#[tauri::command]
async fn top_run_row(state: State<'_, AppState>, view_id: u64) -> Result<Option<u64>, String> {
    Ok(state.core.top_run_row(view_id))
}

#[tauri::command]
async fn get_settings(state: State<'_, AppState>) -> Result<Vec<(String, String)>, String> {
    Ok(userapi::settings(&state.core))
}

#[tauri::command]
async fn set_settings(
    state: State<'_, AppState>,
    values: Vec<(String, String)>,
) -> Result<(), String> {
    userapi::set_settings(&state.core, values);
    Ok(())
}

#[tauri::command]
async fn advanced_search_text(
    state: State<'_, AppState>,
    fields: userapi::AdvancedDto,
) -> Result<String, String> {
    Ok(userapi::advanced_text(&state.core, fields))
}

#[tauri::command]
async fn rebuild_index(app: AppHandle) -> Result<(), String> {
    start_indexing(&app, false);
    Ok(())
}

#[tauri::command]
async fn ui_ready(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    if !state.start_hidden && !state.shown_once.swap(true, Ordering::Relaxed) {
        if state.benchmark.is_some() {
            show_without_focus(&app);
        } else {
            show_main(&app);
        }
    }
    Ok(())
}

#[tauri::command]
async fn hide_window(app: AppHandle) -> Result<(), String> {
    if let Some(w) = app.get_webview_window(MAIN) {
        w.hide().map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
async fn app_info(state: State<'_, AppState>) -> Result<AppInfo, String> {
    Ok(AppInfo {
        version: env!("CARGO_PKG_VERSION"),
        hotkey: state.core.user().settings.get("toggle_window_key"),
        hotkey_registered: state.hotkey_registered.load(Ordering::Relaxed),
        benchmark: state.benchmark.is_some(),
    })
}

/// Writes the benchmark report: the UI's measurements plus the index
/// status and this process's memory, then exits after the linger time.
#[tauri::command]
async fn benchmark_done(
    app: AppHandle,
    state: State<'_, AppState>,
    report: serde_json::Value,
) -> Result<(), String> {
    let Some(bench) = state.benchmark.clone() else {
        return Err("not a benchmark run".into());
    };
    let full = serde_json::json!({
        "version": env!("CARGO_PKG_VERSION"),
        "ui": report,
        "status": state.core.status(),
    });
    let text = serde_json::to_string_pretty(&full).map_err(|e| e.to_string())?;
    std::fs::write(&bench.out, text).map_err(|e| e.to_string())?;
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(bench.linger_secs));
        app.exit(0);
    });
    Ok(())
}

/// Shows the window on top without taking the keyboard focus (benchmark).
fn show_without_focus(app: &AppHandle) {
    if let Some(w) = app.get_webview_window(MAIN) {
        let _ = w.show();
    }
}

/// Shows, restores and focuses the main window, and asks the UI to focus the
/// search box.
fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window(MAIN) {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
        let _ = app.emit("focus_search", ());
    }
}

/// Hides the window when it is in front, shows it otherwise.
fn toggle_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window(MAIN) {
        let in_front = w.is_visible().unwrap_or(false)
            && !w.is_minimized().unwrap_or(false)
            && w.is_focused().unwrap_or(false);
        if in_front {
            let _ = w.hide();
        } else {
            show_main(app);
        }
    }
}

/// The drives the system has, for the indexing plan.
fn system_drives() -> Vec<crate::indexing::Drive> {
    use crate::indexing::{Drive, DriveKind};
    gf_winapp::drives()
        .into_iter()
        .map(|d| Drive {
            letter: d.letter,
            kind: match d.kind {
                gf_winapp::DriveKind::Fixed => DriveKind::Fixed,
                gf_winapp::DriveKind::Removable => DriveKind::Removable,
                gf_winapp::DriveKind::Remote => DriveKind::Remote,
                gf_winapp::DriveKind::Other => DriveKind::Other,
            },
            file_system: d.file_system,
        })
        .collect()
}

fn start_indexing(app: &AppHandle, first: bool) {
    let state = app.state::<AppState>();
    // What to index, from the settings (M3.7).
    let (roots, extras, problems) =
        crate::indexing::plan(&state.core.user().settings, &system_drives());
    for p in problems {
        eprintln!("Glass Finder: {p}");
    }
    state.core.set_extras(extras);
    let handle = app.clone();
    state
        .core
        .start_indexing(roots, first, move |notice| match notice {
            Notice::ResultsChanged(reply) => {
                let _ = handle.emit("results_changed", reply);
            }
            Notice::Status(status) => {
                let _ = handle.emit("index_status", status);
            }
        });
}

/// `%LOCALAPPDATA%\GlassFinder\WebView2`: the WebView's own data folder, next
/// to the saved index (ARCHITECTURE 10).
fn webview_data_dir() -> Option<PathBuf> {
    Some(data_dir()?.join("WebView2"))
}

/// `%APPDATA%\GlassFinder`: settings, filters, bookmarks and histories
/// (ARCHITECTURE 10).
fn roaming_dir() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("APPDATA")?).join("GlassFinder"))
}

/// `%LOCALAPPDATA%\GlassFinder`: the app's data folder.
fn data_dir() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("GlassFinder"))
}

/// `%LOCALAPPDATA%\GlassFinder\Default\Index.gfdb`: the saved index of the
/// default instance (ARCHITECTURE 3.5; named instances get their own folder).
fn snapshot_path() -> Option<PathBuf> {
    Some(data_dir()?.join("Default").join(snapshot::FILE_NAME))
}

/// A hotkey from the settings (`Ctrl+Alt+Space`); `None` when empty or not
/// readable.
fn hotkey(text: &str) -> Option<tauri_plugin_global_shortcut::Shortcut> {
    let t = text.trim();
    if t.is_empty() {
        return None;
    }
    t.to_ascii_lowercase()
        .replace("win+", "super+")
        .parse()
        .ok()
}

fn build_tray(app: &tauri::App, single_click: bool) -> tauri::Result<()> {
    let show = MenuItem::with_id(app, "show", "Show Glass Finder", true, None::<&str>)?;
    let rebuild = MenuItem::with_id(app, "rebuild", "Rebuild index", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Exit", true, None::<&str>)?;
    let separator = PredefinedMenuItem::separator(app)?;
    let menu = Menu::with_items(app, &[&show, &rebuild, &separator, &quit])?;
    let mut tray = TrayIconBuilder::with_id("main")
        .tooltip("Glass Finder")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "show" => show_main(app),
            "rebuild" => start_indexing(app, false),
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(move |tray, event| {
            // `single_click_tray` (the default here, D-055): a click toggles
            // the window; off: a double-click shows it.
            let left_up = matches!(
                event,
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                }
            );
            let double = matches!(
                event,
                TrayIconEvent::DoubleClick {
                    button: MouseButton::Left,
                    ..
                }
            );
            if single_click && left_up {
                toggle_main(tray.app_handle());
            } else if !single_click && double {
                show_main(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;
    Ok(())
}

/// Starts the app; returns when it exits.
///
/// # Panics
///
/// When Tauri cannot start (no WebView2 runtime, for example).
pub fn run() {
    let launch = Launch::parse(std::env::args());
    let benchmark = launch.benchmark.is_some();
    tauri::Builder::default()
        // First, so a second start only forwards to the running instance.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            show_main(app);
        }))
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, shortcut, event| {
                    if event.state == ShortcutState::Pressed {
                        let show = app
                            .state::<AppState>()
                            .show_hotkey
                            .lock()
                            .ok()
                            .and_then(|s| *s);
                        if show.as_ref() == Some(shortcut) {
                            show_main(app);
                        } else {
                            toggle_main(app);
                        }
                    }
                })
                .build(),
        )
        .manage(AppState {
            core: Arc::new(
                snapshot_path()
                    .map_or_else(Core::new, Core::with_snapshot)
                    .with_volume_source(Arc::new(crate::service::ServiceSource))
                    .with_user_data(roaming_dir().map_or_else(UserData::default, UserData::load)),
            ),
            start_hidden: launch.start_hidden,
            benchmark: launch.benchmark,
            shown_once: AtomicBool::new(false),
            hotkey_registered: AtomicBool::new(false),
            show_hotkey: std::sync::Mutex::new(None),
        })
        .invoke_handler(tauri::generate_handler![
            search,
            get_rows,
            get_status,
            full_path,
            open_result,
            get_columns,
            find_row,
            selection_summary,
            selected_paths,
            copy_files,
            paste_files,
            delete_files,
            rename_items,
            rename_preview,
            rename_many,
            transfer_files,
            show_properties,
            shell_menu,
            drag_out,
            undo_last,
            undo_list,
            export_results,
            open_rows,
            set_zoom,
            index_drives,
            drive_choice,
            pick_folder,
            pick_file_list,
            rescan,
            open_file_list,
            close_file_list,
            exit_app,
            set_paused,
            update_indexes,
            journal_rows,
            journal_export,
            journal_clear,
            reveal_path,
            editor_state,
            editor_action,
            get_options,
            set_options,
            export_settings,
            import_settings,
            get_lists,
            set_filters,
            set_bookmarks,
            set_macros,
            search_suggestions,
            record_search,
            get_search_history,
            clear_search_history,
            get_run_history,
            clear_run_history,
            set_run_count,
            top_run_row,
            get_settings,
            set_settings,
            advanced_search_text,
            rebuild_index,
            ui_ready,
            hide_window,
            app_info,
            benchmark_done
        ])
        .setup(move |app| {
            let mut builder =
                WebviewWindowBuilder::new(app, MAIN, WebviewUrl::App("index.html".into()))
                    .title("Glass Finder")
                    .inner_size(1100.0, 680.0)
                    .min_inner_size(560.0, 300.0)
                    .center()
                    .visible(false)
                    .focused(!benchmark)
                    .always_on_top(benchmark);
            if let Some(dir) = webview_data_dir() {
                builder = builder.data_directory(dir);
            }
            let window = builder.build()?;
            let (background, tray, single_click, toggle_key, show_key) = {
                let state = app.state::<AppState>();
                let user = state.core.user();
                let s = &user.settings;
                (
                    s.flag("run_in_background"),
                    s.flag("show_tray_icon"),
                    s.flag("single_click_tray"),
                    s.get("toggle_window_key"),
                    s.get("show_window_key"),
                )
            };
            let w = window.clone();
            let handle = app.handle().clone();
            window.on_window_event(move |event| {
                // Closing hides to the tray (`run_in_background`); without it,
                // closing exits. Exit in the tray menu always quits.
                if let WindowEvent::CloseRequested { api, .. } = event {
                    if background {
                        api.prevent_close();
                        let _ = w.hide();
                    } else {
                        handle.exit(0);
                    }
                }
            });

            if tray || !background {
                build_tray(app, single_click)?;
            }

            // Another program may own a hotkey; the app still runs.
            let state = app.state::<AppState>();
            let toggle = hotkey(&toggle_key);
            let registered = toggle.is_some_and(|k| app.global_shortcut().register(k).is_ok());
            state.hotkey_registered.store(registered, Ordering::Relaxed);
            if let Some(k) = hotkey(&show_key)
                && app.global_shortcut().register(k).is_ok()
            {
                *state
                    .show_hotkey
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(k);
            }

            start_indexing(app.handle(), true);

            // Progress for the status bar while a crawl runs.
            let handle = app.handle().clone();
            std::thread::Builder::new()
                .name("gf-status".into())
                .spawn(move || {
                    loop {
                        std::thread::sleep(Duration::from_millis(250));
                        let core = handle.state::<AppState>().core.clone();
                        if core.is_indexing() {
                            let _ = handle.emit("index_status", core.status());
                        }
                    }
                })?;

            // If the UI never reports ready, show the window anyway.
            let handle = app.handle().clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_secs(3));
                let state = handle.state::<AppState>();
                if !state.start_hidden && !state.shown_once.swap(true, Ordering::Relaxed) {
                    if state.benchmark.is_some() {
                        show_without_focus(&handle);
                    } else {
                        show_main(&handle);
                    }
                }
            });
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("start Glass Finder")
        .run(|app, event| {
            // Save a followed index with its journal checkpoints, so the
            // next start replays only what changed since (M1.7).
            if let tauri::RunEvent::Exit = event {
                app.state::<AppState>().core.save_current();
            }
        });
}
