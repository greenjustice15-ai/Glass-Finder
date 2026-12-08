//! `GlassFinder.exe`: the Glass Finder desktop app (ARCHITECTURE sections 2
//! and 8). It owns the index in memory, runs every query, and hosts the
//! window with the React UI (`ui`), the tray icon and the global hotkey.
//!
//! - [`cli`]: the command-line switches (`--startup`, `--benchmark=<file>`).
//! - [`core`]: the engine side (index, search, sorted views, row windows,
//!   indexing). Platform-independent and tested everywhere.
//! - `app` (Windows only): the Tauri shell around it.
//!
//! Phase 2 indexes the local fixed drives with the folder crawler at every
//! start; the service, snapshots and live updates join with M1.5 to M1.7.

pub mod cli;
pub mod core;

#[cfg(windows)]
mod app;

#[cfg(windows)]
pub use app::{HOTKEY, run};
