//! Shared test support (`docs/ARCHITECTURE.md`, sections 11 and 12). Used by
//! test suites and benchmarks only; never shipped.
//!
//! - deterministic synthetic file trees (1M and 5M entries for benchmarks);
//! - the golden-file harness;
//! - the Everything oracle client, which runs queries against the local
//!   reference copy of Everything over IPC to produce golden results. That client
//!   is Windows-only and lives behind `cfg(windows)`; the rest of the crate is
//!   platform-independent.

#[cfg(test)]
mod tests {
    /// The crate builds and its test harness runs.
    #[test]
    fn smoke() {
        assert_eq!(env!("CARGO_PKG_NAME"), "gf-testkit");
    }
}
