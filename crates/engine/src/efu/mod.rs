//! EFU file lists ("Everything File List"): read into a store, write from one.
//!
//! PARITY items EFU-001 to EFU-006. Format sources: voidtools' File Lists page
//! (<https://www.voidtools.com/support/everything/file_lists/>) for reading,
//! and the EFU export in voidtools' MIT-licensed ES 1.1.1.40 source for the
//! exact bytes Everything's tools write. Details of each side are on
//! [`read_efu`] and [`write_efu`].

pub(crate) mod csv;
mod date;
mod read;
mod write;

pub use read::{
    EfuError, EfuReadOptions, EfuReport, SkipReason, SkippedRow, read_efu, read_efu_file,
};
pub use write::write_efu;

#[cfg(test)]
mod tests;
