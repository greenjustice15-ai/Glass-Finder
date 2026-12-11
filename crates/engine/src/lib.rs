//! Glass Finder's search engine: the in-memory file index and everything that
//! queries it (`docs/ARCHITECTURE.md`, section 3).
//!
//! Responsibilities:
//!
//! - the columnar entry store, string pool, tombstones and folder tree;
//! - MFT and USN record parsers, and the index sources: NTFS through the
//!   service, direct MFT reads when elevated, the folder crawler, EFU file lists;
//! - watchers that apply changes to the index;
//! - the query pipeline: lexer, parser, planner, parallel evaluator, matchers;
//! - fast sorting, result sets with windowed row fetch, and highlighting;
//! - the property catalog, EFU import and export, search and run history.
//!
//! The engine is a library with no UI or Tauri dependency. It stays
//! platform-independent: only modules behind `cfg(windows)` (the Win32 sources
//! and watchers) may use Windows APIs, so the query modules and their tests also
//! build and run on the Linux CI job.

pub mod efu;
pub mod index;
pub mod lists;
pub mod props;
pub mod query;
pub mod results;
pub mod source;

#[cfg(test)]
mod tests {
    /// The crate builds and its test harness runs.
    #[test]
    fn smoke() {
        assert_eq!(env!("CARGO_PKG_NAME"), "gf-engine");
    }
}
