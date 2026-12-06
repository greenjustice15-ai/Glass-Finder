//! Network servers hosted by `GlassFinder.exe` (`docs/ARCHITECTURE.md`,
//! sections 6 and 7). All are off by default and bind to `127.0.0.1` unless
//! configured otherwise:
//!
//! - the Everything-compatible HTTP server;
//! - the read-only ETP/FTP server with Everything's `EVERYTHING` extension;
//! - the remote REST and WebSocket API under `/api/v1`, with API keys,
//!   per-folder allow-lists and rate limiting;
//! - the optional natural-language adapter, which turns a sentence into a query
//!   through a user-configured model and always shows the query for confirmation.
//!
//! Request paths are resolved against the index, never joined to the file
//! system, so they cannot escape the allowed roots.

#[cfg(test)]
mod tests {
    /// The crate builds and its test harness runs.
    #[test]
    fn smoke() {
        assert_eq!(env!("CARGO_PKG_NAME"), "gf-servers");
    }
}
