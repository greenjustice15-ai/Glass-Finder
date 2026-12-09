//! Index sources (`docs/ARCHITECTURE.md`, section 3.1): where the entries of
//! the store come from.
//!
//! - [`crawler`]: a parallel folder crawler over `std::fs`, which on Windows
//!   lists folders with `FindFirstFileExW` and takes each entry's size, dates
//!   and attributes from the listing itself (no extra call per file).
//! - [`ntfs`]: reads an NTFS volume's MFT directly (MFT FILE record and USN
//!   record parsers, and `DirectNtfs` on Windows, which needs administrator
//!   rights). It builds the same store shape as the crawler.
//!
//! The NTFS source through the service (M1.6) and EFU file lists as a source
//! come later.

pub mod crawler;
pub mod ntfs;
