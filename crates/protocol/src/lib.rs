//! Wire types shared by `GlassFinder.exe`, `GlassFinderService.exe` and `gf.exe`
//! (`docs/ARCHITECTURE.md`, sections 4 and 5).
//!
//! Defines the framing used on Glass Finder's named pipes (`u32` length, `u8`
//! kind, payload), the control messages, and the fixed columnar layout of
//! file-metadata record batches, which lets millions of records cross the
//! service pipe without per-record serialisation. Keeping these types in one
//! crate stops the processes' formats from drifting apart.
//!
//! Platform-independent: no Windows APIs, no dependencies. Every decoder
//! checks lengths and returns [`ProtocolError`] on bad input; none panics.

mod frame;
mod message;
mod records;

pub use frame::{MAX_FRAME, read_frame, write_frame};
pub use message::{Change, Message, VolumeInfo, kind};
pub use records::{Record, RecordName, decode_records, encode_records};

use std::fmt;

/// Version of the service protocol; both ends send it in their hello and
/// refuse a different one.
pub const PROTOCOL_VERSION: u32 = 1;

/// The service's pipe.
pub const SERVICE_PIPE: &str = r"\\.\pipe\GlassFinder Service";

/// Why a frame or message could not be decoded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProtocolError {
    /// A frame is longer than [`MAX_FRAME`] or shorter than its kind byte.
    FrameLength,
    /// The message kind is unknown.
    UnknownKind(u8),
    /// The payload is shorter or longer than its fields say; the text names
    /// what.
    Malformed(&'static str),
}

impl fmt::Display for ProtocolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::FrameLength => f.write_str("frame length out of range"),
            Self::UnknownKind(k) => write!(f, "unknown message kind {k}"),
            Self::Malformed(what) => write!(f, "malformed {what}"),
        }
    }
}

impl std::error::Error for ProtocolError {}

/// Little-endian writer for payloads.
#[derive(Debug, Default)]
pub(crate) struct Writer(pub(crate) Vec<u8>);

impl Writer {
    pub(crate) fn u8(&mut self, v: u8) {
        self.0.push(v);
    }
    pub(crate) fn u16(&mut self, v: u16) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    pub(crate) fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    pub(crate) fn u64(&mut self, v: u64) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    pub(crate) fn i64(&mut self, v: i64) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    /// A byte string with a `u32` length.
    pub(crate) fn bytes(&mut self, b: &[u8]) {
        self.u32(b.len() as u32);
        self.0.extend_from_slice(b);
    }
    pub(crate) fn str(&mut self, s: &str) {
        self.bytes(s.as_bytes());
    }
}

/// Little-endian reader for payloads; every read is checked.
#[derive(Debug)]
pub(crate) struct Reader<'a> {
    buf: &'a [u8],
    pos: usize,
    what: &'static str,
}

impl<'a> Reader<'a> {
    pub(crate) fn new(buf: &'a [u8], what: &'static str) -> Self {
        Self { buf, pos: 0, what }
    }
    pub(crate) fn take(&mut self, n: usize) -> Result<&'a [u8], ProtocolError> {
        let end = self
            .pos
            .checked_add(n)
            .filter(|&e| e <= self.buf.len())
            .ok_or(ProtocolError::Malformed(self.what))?;
        let s = &self.buf[self.pos..end];
        self.pos = end;
        Ok(s)
    }
    fn array<const N: usize>(&mut self) -> Result<[u8; N], ProtocolError> {
        let mut a = [0u8; N];
        a.copy_from_slice(self.take(N)?);
        Ok(a)
    }
    pub(crate) fn u8(&mut self) -> Result<u8, ProtocolError> {
        Ok(self.array::<1>()?[0])
    }
    pub(crate) fn u16(&mut self) -> Result<u16, ProtocolError> {
        Ok(u16::from_le_bytes(self.array()?))
    }
    pub(crate) fn u32(&mut self) -> Result<u32, ProtocolError> {
        Ok(u32::from_le_bytes(self.array()?))
    }
    pub(crate) fn u64(&mut self) -> Result<u64, ProtocolError> {
        Ok(u64::from_le_bytes(self.array()?))
    }
    pub(crate) fn i64(&mut self) -> Result<i64, ProtocolError> {
        Ok(i64::from_le_bytes(self.array()?))
    }
    pub(crate) fn bytes(&mut self) -> Result<&'a [u8], ProtocolError> {
        let n = self.u32()? as usize;
        self.take(n)
    }
    pub(crate) fn str(&mut self) -> Result<String, ProtocolError> {
        String::from_utf8(self.bytes()?.to_vec()).map_err(|_| ProtocolError::Malformed(self.what))
    }
    pub(crate) fn rest(&mut self) -> &'a [u8] {
        let s = &self.buf[self.pos..];
        self.pos = self.buf.len();
        s
    }
    pub(crate) fn remaining(&self) -> usize {
        self.buf.len() - self.pos
    }
    pub(crate) fn end(&self) -> Result<(), ProtocolError> {
        if self.pos == self.buf.len() {
            Ok(())
        } else {
            Err(ProtocolError::Malformed(self.what))
        }
    }
}

#[cfg(test)]
mod tests;
