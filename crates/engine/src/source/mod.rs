//! Index sources (`docs/ARCHITECTURE.md`, section 3.1): where the entries of
//! the store come from.
//!
//! - [`crawler`]: a parallel folder crawler over `std::fs`, which on Windows
//!   lists folders with `FindFirstFileExW` and takes each entry's size, dates
//!   and attributes from the listing itself (no extra call per file).
//!
//! The NTFS sources (MFT through the service, direct MFT reads when elevated)
//! and EFU file lists as a source join in M1.5.

pub mod crawler;
