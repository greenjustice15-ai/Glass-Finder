//! `GlassFinderService.exe`: the small privileged service that reads NTFS
//! metadata (`docs/ARCHITECTURE.md`, section 4).
//!
//! It runs as LocalSystem, enumerates volumes, reads the MFT sequentially,
//! follows each volume's USN journal and re-reads changed MFT records, and
//! streams compact metadata batches to `GlassFinder.exe` over
//! `\\.\pipe\GlassFinder Service`. Both ends of the pipe authenticate each
//! other's process, and results are filtered by the client's ACLs unless the
//! user turns that off. It holds no index, and it never reads file contents,
//! writes to a volume, runs commands or accepts paths to open.
//!
//! This library holds the service; the `GlassFinderService` binary is a thin
//! entry point. Windows-only crate that still builds everywhere: Win32 code
//! lives in `cfg(windows)` modules, so the platform-independent parts are also
//! tested on the Linux CI job.

use std::process::ExitCode;

/// Runs `GlassFinderService.exe`.
///
/// Stub until milestone M1.6: says that the service is not implemented yet and
/// fails.
pub fn run() -> ExitCode {
    eprintln!(
        "GlassFinderService {}: not implemented yet (milestone M1.6)",
        env!("CARGO_PKG_VERSION")
    );
    ExitCode::FAILURE
}
