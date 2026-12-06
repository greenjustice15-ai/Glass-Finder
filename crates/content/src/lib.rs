//! Content indexing for `content:` searches (`docs/ARCHITECTURE.md`, section 7).
//!
//! Text extractors (plain text, code, Markdown, CSV, JSON, XML, HTML, Office and
//! OpenDocument files, PDF, e-mail, subtitles, Windows IFilters as a fallback,
//! optional OCR) feed a per-instance tantivy index. A background worker builds it
//! at idle priority and pauses on battery and while the user is active. Without
//! the content index, `content:` falls back to reading files, as Everything does.

#[cfg(test)]
mod tests {
    /// The crate builds and its test harness runs.
    #[test]
    fn smoke() {
        assert_eq!(env!("CARGO_PKG_NAME"), "gf-content");
    }
}
