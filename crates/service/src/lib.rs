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
/// fails. Started by a double-click in Explorer, it explains itself in a
/// message box instead of a console window that closes at once.
pub fn run() -> ExitCode {
    if gf_winapp::explain_if_started_from_explorer(DOUBLE_CLICK_MESSAGE) {
        return ExitCode::SUCCESS;
    }
    eprintln!(
        "GlassFinderService {}: not implemented yet (milestone M1.6)",
        env!("CARGO_PKG_VERSION")
    );
    ExitCode::FAILURE
}

/// Shown when `GlassFinderService.exe` is double-clicked.
const DOUBLE_CLICK_MESSAGE: &str = "GlassFinderService.exe is Glass Finder's background \
service. It has no window: Glass Finder installs and starts it, and it reads the file \
system so searches stay up to date.\n\n\
Glass Finder is in early development: the service and the search window are not ready \
yet.";
