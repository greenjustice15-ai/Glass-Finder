//! Analyses that run over the index (`docs/ARCHITECTURE.md`, section 7):
//!
//! - duplicates: size groups straight from the index, then xxh3 of the first and
//!   last 64 KB, then a full BLAKE3 hash; keep rules, the Recycle Bin by default,
//!   and an undo log;
//! - disk usage: folder sizes aggregated from the index, and the treemap and
//!   sunburst layouts that the UI draws;
//! - tags: a SQLite store keyed by volume serial and file id, so tags survive
//!   renames and moves, with optional mirroring to an NTFS alternate data stream.

#[cfg(test)]
mod tests {
    /// The crate builds and its test harness runs.
    #[test]
    fn smoke() {
        assert_eq!(env!("CARGO_PKG_NAME"), "gf-analyzers");
    }
}
