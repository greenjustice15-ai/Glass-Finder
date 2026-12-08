//! `gf.exe`: Glass Finder's es.exe-compatible command-line client
//! (`docs/ARCHITECTURE.md`, section 2; `docs/PARITY.md`, section 8).
//!
//! It accepts es.exe's switches and returns its exit codes and export formats.
//! It talks to `GlassFinder.exe` over the Glass Finder pipe and falls back to
//! Everything's IPC.
//!
//! This library holds the client; the `gf` binary is a thin entry point.
//! Windows-only crate that still builds everywhere: the IPC transport lives in
//! `cfg(windows)` modules, so switch parsing and output formatting are also
//! tested on the Linux CI job.

use std::process::ExitCode;

/// Runs `gf.exe`.
///
/// Stub until milestone M3.8: says that the client is not implemented yet and
/// fails. Started by a double-click in Explorer, it explains itself in a
/// message box instead of a console window that closes at once.
pub fn run() -> ExitCode {
    if gf_winapp::explain_if_started_from_explorer(DOUBLE_CLICK_MESSAGE) {
        return ExitCode::SUCCESS;
    }
    eprintln!(
        "gf {}: not implemented yet (milestone M3.8)",
        env!("CARGO_PKG_VERSION")
    );
    ExitCode::FAILURE
}

/// Shown when `gf.exe` is double-clicked.
const DOUBLE_CLICK_MESSAGE: &str = "gf.exe is Glass Finder's command-line client. \
It runs in a terminal (PowerShell or Command Prompt) and has no window of its own.\n\n\
Glass Finder is in early development: the search window, the background service and \
searching from the command line are not ready yet. They will be installed by the same \
setup once they are.";
