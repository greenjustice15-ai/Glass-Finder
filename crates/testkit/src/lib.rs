//! Shared test support (`docs/ARCHITECTURE.md`, sections 11 and 12). Used by
//! test suites and benchmarks only; never shipped.
//!
//! - [`synth`]: deterministic synthetic file trees (small ones for unit tests,
//!   1M and 5M entries for benchmarks), as plain records or EFU text;
//! - [`oracle`]: the Everything oracle (M3.2): the oracle tree, the query
//!   corpus, golden files and the IPC client that runs queries against the
//!   local reference copy of Everything to produce them. The pipe client is
//!   Windows-only and lives behind `cfg(windows)`; the rest of the crate is
//!   platform-independent.
//!
//! The crate does not depend on `gf-engine`, so the engine's own tests can use
//! it without a dependency cycle (they live in `crates/engine/tests/`).

pub mod oracle;
pub mod synth;

#[cfg(test)]
mod tests {
    /// The crate builds and its test harness runs.
    #[test]
    fn smoke() {
        assert_eq!(env!("CARGO_PKG_NAME"), "gf-testkit");
    }
}
