//! The Tauri shell (Windows only): the main window, the commands and events
//! the React UI uses, the tray icon, the global hotkey and single-instance
//! forwarding (ARCHITECTURE section 8).
//!
//! Commands: `search`, `get_rows`, `get_status`, `open_result`, `full_path`,
//! `rebuild_index`, `ui_ready`, `hide_window`, `app_info`, `benchmark_done`.
//! Events: `results_changed` (the last search ran again on a new index),
//! `index_status` (indexing progress), `focus_search` (the window was shown by
//! the hotkey, the tray or a second start).

use crate::cli::{Benchmark, Launch};
use crate::core::{Core, IndexStatus, Notice, RowsReply, SearchReply, SearchRequest};
use crate::userapi;
use crate::userdata::UserData;
use gf_engine::index::snapshot;
use gf_engine::source::crawler::CrawlRoot;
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
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct AppInfo {
    version: &'static str,
    hotkey: &'static str,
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
        hotkey: "Ctrl+Alt+Space",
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

fn start_indexing(app: &AppHandle, first: bool) {
    let state = app.state::<AppState>();
    let roots: Vec<CrawlRoot> = gf_winapp::fixed_drives()
        .into_iter()
        .map(CrawlRoot::drive)
        .collect();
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

fn build_tray(app: &tauri::App) -> tauri::Result<()> {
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
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                toggle_main(tray.app_handle());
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
                .with_handler(|app, _shortcut, event| {
                    if event.state == ShortcutState::Pressed {
                        toggle_main(app);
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
            let w = window.clone();
            window.on_window_event(move |event| {
                // Closing hides to the tray; Exit in the tray menu quits.
                if let WindowEvent::CloseRequested { api, .. } = event {
                    api.prevent_close();
                    let _ = w.hide();
                }
            });

            build_tray(app)?;

            // Another program may own the hotkey; the app still runs.
            let registered = app.global_shortcut().register(HOTKEY).is_ok();
            app.state::<AppState>()
                .hotkey_registered
                .store(registered, Ordering::Relaxed);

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
