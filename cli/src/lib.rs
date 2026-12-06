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
/// fails.
pub fn run() -> ExitCode {
    eprintln!(
        "gf {}: not implemented yet (milestone M3.8)",
        env!("CARGO_PKG_VERSION")
    );
    ExitCode::FAILURE
}
