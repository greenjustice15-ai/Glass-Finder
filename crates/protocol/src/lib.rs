//! Wire types shared by `GlassFinder.exe`, `GlassFinderService.exe` and `gf.exe`
//! (`docs/ARCHITECTURE.md`, sections 4 and 5).
//!
//! Defines the framing used on Glass Finder's named pipes (`u32` length, `u8`
//! kind, payload), the postcard-encoded control messages, and the fixed columnar
//! layout of file-metadata record batches, which lets millions of records cross
//! the service pipe without per-record serialisation. Keeping these types in one
//! crate stops the processes' formats from drifting apart.
//!
//! Platform-independent: no Windows APIs.

#[cfg(test)]
mod tests {
    /// The crate builds and its test harness runs.
    #[test]
    fn smoke() {
        assert_eq!(env!("CARGO_PKG_NAME"), "gf-protocol");
    }
}
