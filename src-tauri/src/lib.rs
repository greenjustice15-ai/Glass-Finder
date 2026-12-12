//! `GlassFinder.exe`: the Glass Finder desktop app (ARCHITECTURE sections 2
//! and 8). It owns the index in memory, runs every query, and hosts the
//! window with the React UI (`ui`), the tray icon and the global hotkey.
//!
//! - [`cli`]: the command-line switches (`--startup`, `--benchmark=<file>`).
//! - [`core`]: the engine side (index, search, sorted views, row windows,
//!   indexing). Platform-independent and tested everywhere.
//! - `app` (Windows only): the Tauri shell around it.
//! - `service` (Windows only): `GlassFinderService` as the core's volume
//!   source (MFT reading and live updates, M1.6).
//!
//! The app indexes the local fixed drives: through the service when it is
//! installed (MFT, then live USN updates), otherwise with the folder crawler.
//! The saved index is shown at start while that runs.

pub mod actions;
pub mod cli;
pub mod columns;
pub mod core;
pub mod filelist;
pub mod fileops;
pub mod indexing;
pub mod journal;
pub mod options;
pub mod settings;
pub mod sources;
pub mod userapi;
pub mod userdata;

#[cfg(windows)]
mod app;
#[cfg(windows)]
mod service;

#[cfg(windows)]
pub use app::{HOTKEY, run};
