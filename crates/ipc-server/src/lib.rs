//! IPC endpoints hosted by `GlassFinder.exe` (`docs/ARCHITECTURE.md`, section 5).
//!
//! - Everything IPC v1/v2: a hidden top-level `EVERYTHING_TASKBAR_NOTIFICATION`
//!   window that answers `EVERYTHING_WM_IPC` commands and `WM_COPYDATA` queries,
//!   with replies laid out byte for byte as in `everything_ipc.h`;
//! - Everything IPC v3: the `\\.\PIPE\Everything IPC Session <id>` named pipe;
//! - Glass Finder's own pipe, which carries the richer API used by `gf.exe`.
//!
//! The Everything endpoints stay off while a real Everything owns them
//! (coexistence, decision D-008 in `docs/PARITY.md`).
//!
//! Windows-only crate that still builds everywhere: Win32 code lives in
//! `cfg(windows)` modules, and platform-independent parts such as the reply
//! layouts are also tested on the Linux CI job.

#[cfg(test)]
mod tests {
    /// The crate builds and its test harness runs.
    #[test]
    fn smoke() {
        assert_eq!(env!("CARGO_PKG_NAME"), "gf-ipc-server");
    }
}
