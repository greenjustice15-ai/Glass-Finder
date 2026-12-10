//! Everything 1.5's IPC pipe protocol ("IPC3"), as far as the oracle needs
//! it: a search that returns every result's full path in Everything's
//! order, and the database-loaded check.
//!
//! Written from voidtools' ES 1.1.1.40 source (`ipc3.c`, `ipc3.h`, `es.c`;
//! MIT License, Copyright (c) 2025 voidtools / David Carpenter). The
//! encoding is platform-independent and tested here with byte buffers; the
//! pipe itself is in [`super::client`] (Windows only).
//!
//! # Wire format
//!
//! Every message, both ways, is a header of two little-endian `u32`s (the
//! command or response code, the payload size) followed by the payload. A
//! reply may come as several messages: code 100 means more follow, 200 is
//! the last one; any other code is an error. The payloads of one reply form
//! one byte stream.
//!
//! Lengths and counts are VLQs: one byte below 0xFF; else 0xFF and a `u16`
//! (plus 0xFF) below 0xFFFF; else 0xFFFF and a `u32` (plus 0xFF + 0xFFFF);
//! else a `u64`. `size_t` values are 8 bytes when the request sets
//! [`SEARCH_FLAG_64BIT`].

use std::io::{self, Read, Write};

/// `IPC3_COMMAND_SEARCH`.
pub const COMMAND_SEARCH: u32 = 7;
/// `IPC3_COMMAND_IS_DB_LOADED`.
pub const COMMAND_IS_DB_LOADED: u32 = 8;
/// `IPC3_COMMAND_GET_MAJOR_VERSION` and the three after it.
pub const COMMAND_GET_MAJOR_VERSION: u32 = 1;

/// `IPC3_RESPONSE_OK_MORE_DATA`.
pub const RESPONSE_OK_MORE_DATA: u32 = 100;
/// `IPC3_RESPONSE_OK`.
pub const RESPONSE_OK: u32 = 200;

/// Search flags (`IPC3_SEARCH_FLAG_*`).
pub const SEARCH_FLAG_MATCH_CASE: u32 = 0x1;
/// Match whole words.
pub const SEARCH_FLAG_MATCH_WHOLE_WORD: u32 = 0x2;
/// Match the path.
pub const SEARCH_FLAG_MATCH_PATH: u32 = 0x4;
/// The text is a regex.
pub const SEARCH_FLAG_REGEX: u32 = 0x8;
/// Match diacritics.
pub const SEARCH_FLAG_MATCH_DIACRITICS: u32 = 0x10;
/// Match prefix (1.5).
pub const SEARCH_FLAG_MATCH_PREFIX: u32 = 0x20;
/// Match suffix (1.5).
pub const SEARCH_FLAG_MATCH_SUFFIX: u32 = 0x40;
/// Ignore punctuation (1.5).
pub const SEARCH_FLAG_IGNORE_PUNCTUATION: u32 = 0x80;
/// Ignore white space (1.5).
pub const SEARCH_FLAG_IGNORE_WHITESPACE: u32 = 0x100;
/// Files and folders sorted together.
pub const SEARCH_FLAG_SORT_MIX: u32 = 0x2000;
/// `size_t` is 64 bits.
pub const SEARCH_FLAG_64BIT: u32 = 0x4000;
/// Search again even when nothing changed.
pub const SEARCH_FLAG_FORCE: u32 = 0x8000;

/// `EVERYTHING3_PROPERTY_ID_NAME`.
pub const PROPERTY_NAME: u32 = 0;
/// `EVERYTHING3_PROPERTY_ID_FULL_PATH`.
pub const PROPERTY_FULL_PATH: u32 = 240;

/// `IPC3_SEARCH_SORT_FLAG_DESCENDING`.
pub const SORT_FLAG_DESCENDING: u32 = 0x1;

/// `IPC3_RESULT_LIST_ITEM_FLAG_FOLDER`.
pub const ITEM_FLAG_FOLDER: u8 = 0x1;

/// Value types that arrive as a VLQ length and UTF-8 bytes
/// (`IPC3_PROPERTY_VALUE_TYPE_PSTRING*`).
const TEXT_VALUE_TYPES: [u8; 5] = [8, 9, 10, 14, 15];
/// `IPC3_SEARCH_PROPERTY_REQUEST_FLAG_FORMAT | _HIGHLIGHT`: text whatever
/// the type.
const REQUEST_FLAGS_TEXT: u32 = 0x3;

/// Writes a VLQ length.
pub fn put_vlq(out: &mut Vec<u8>, value: u64) {
    if value < 0xFF {
        out.push(value as u8);
        return;
    }
    out.push(0xFF);
    let value = value - 0xFF;
    if value < 0xFFFF {
        out.extend_from_slice(&(value as u16).to_le_bytes());
        return;
    }
    out.extend_from_slice(&[0xFF, 0xFF]);
    let value = value - 0xFFFF;
    if value < 0xFFFF_FFFF {
        out.extend_from_slice(&(value as u32).to_le_bytes());
        return;
    }
    out.extend_from_slice(&[0xFF; 4]);
    out.extend_from_slice(&(value - 0xFFFF_FFFF).to_le_bytes());
}

/// Writes one message: header and payload.
///
/// # Errors
///
/// Write errors, and a payload over 4 GiB.
pub fn write_message(out: &mut impl Write, code: u32, payload: &[u8]) -> io::Result<()> {
    let size = u32::try_from(payload.len())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "payload over 4 GiB"))?;
    let mut header = [0u8; 8];
    header[..4].copy_from_slice(&code.to_le_bytes());
    header[4..].copy_from_slice(&size.to_le_bytes());
    out.write_all(&header)?;
    out.write_all(payload)?;
    out.flush()
}

/// A search request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Search {
    /// The search text.
    pub text: String,
    /// `SEARCH_FLAG_*` (64-bit is always added).
    pub flags: u32,
    /// Sort property and whether it is descending.
    pub sort: (u32, bool),
}

impl Search {
    /// The request payload: every result, sorted, with its full path.
    pub fn payload(&self) -> Vec<u8> {
        let mut p = Vec::with_capacity(self.text.len() + 64);
        p.extend_from_slice(&(self.flags | SEARCH_FLAG_64BIT).to_le_bytes());
        put_vlq(&mut p, self.text.len() as u64);
        p.extend_from_slice(self.text.as_bytes());
        // Viewport: from the first result, all of them.
        p.extend_from_slice(&0u64.to_le_bytes());
        p.extend_from_slice(&u64::MAX.to_le_bytes());
        put_vlq(&mut p, 1);
        p.extend_from_slice(&self.sort.0.to_le_bytes());
        let sort_flags = if self.sort.1 { SORT_FLAG_DESCENDING } else { 0 };
        p.extend_from_slice(&sort_flags.to_le_bytes());
        put_vlq(&mut p, 1);
        p.extend_from_slice(&PROPERTY_FULL_PATH.to_le_bytes());
        p.extend_from_slice(&0u32.to_le_bytes());
        p
    }
}

/// One result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    /// A folder (else a file).
    pub folder: bool,
    /// The full path (`C:\a\b.txt`; a root is `C:`).
    pub full_path: String,
}

/// A search reply.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Results {
    /// Folders among the results.
    pub folders: u64,
    /// Files among the results.
    pub files: u64,
    /// The results in Everything's order.
    pub items: Vec<Item>,
}

/// Reads the payload stream of one reply from a sequence of messages.
pub struct ReplyReader<R> {
    inner: R,
    /// Bytes left in the current message.
    left: u32,
    last: bool,
}

impl<R: Read> ReplyReader<R> {
    /// Starts reading a reply.
    pub fn new(inner: R) -> Self {
        Self {
            inner,
            left: 0,
            last: false,
        }
    }

    /// Reads the bytes of the reply that were not consumed, so the pipe is
    /// ready for the next request.
    ///
    /// # Errors
    ///
    /// Read and protocol errors.
    pub fn finish(mut self) -> io::Result<()> {
        let mut buf = [0u8; 4096];
        while self.read(&mut buf)? > 0 {}
        Ok(())
    }
}

impl<R: Read> Read for ReplyReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        while self.left == 0 {
            if self.last || buf.is_empty() {
                return Ok(0);
            }
            let mut header = [0u8; 8];
            self.inner.read_exact(&mut header)?;
            let code = u32::from_le_bytes([header[0], header[1], header[2], header[3]]);
            let size = u32::from_le_bytes([header[4], header[5], header[6], header[7]]);
            match code {
                RESPONSE_OK_MORE_DATA => {}
                RESPONSE_OK => self.last = true,
                other => {
                    return Err(io::Error::other(format!("Everything answered {other}")));
                }
            }
            self.left = size;
        }
        let n = buf.len().min(self.left as usize);
        let got = self.inner.read(&mut buf[..n])?;
        if got == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        self.left -= got as u32;
        Ok(got)
    }
}

fn bytes<const N: usize>(r: &mut impl Read) -> io::Result<[u8; N]> {
    let mut b = [0u8; N];
    r.read_exact(&mut b)?;
    Ok(b)
}

fn u8_(r: &mut impl Read) -> io::Result<u8> {
    Ok(bytes::<1>(r)?[0])
}

fn u32_(r: &mut impl Read) -> io::Result<u32> {
    Ok(u32::from_le_bytes(bytes(r)?))
}

fn u64_(r: &mut impl Read) -> io::Result<u64> {
    Ok(u64::from_le_bytes(bytes(r)?))
}

/// Reads a VLQ length.
///
/// # Errors
///
/// Read errors and the reserved all-ones value.
pub fn get_vlq(r: &mut impl Read) -> io::Result<u64> {
    let b = u8_(r)?;
    if b < 0xFF {
        return Ok(u64::from(b));
    }
    let w = u16::from_le_bytes(bytes(r)?);
    if w < 0xFFFF {
        return Ok(0xFF + u64::from(w));
    }
    let d = u32_(r)?;
    if d < 0xFFFF_FFFF {
        return Ok(0xFF + 0xFFFF + u64::from(d));
    }
    let q = u64_(r)?;
    if q == u64::MAX {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "VLQ overflow"));
    }
    Ok(0xFF + 0xFFFF + 0xFFFF_FFFF + q)
}

/// Reads a search reply (the payload stream; see [`ReplyReader`]).
///
/// # Errors
///
/// Read errors, 32-bit replies, and property values other than text.
pub fn read_results(r: &mut impl Read) -> io::Result<Results> {
    let bad = |m: &str| io::Error::new(io::ErrorKind::InvalidData, m.to_owned());
    let flags = u32_(r)?;
    if flags & SEARCH_FLAG_64BIT == 0 {
        return Err(bad("a 32-bit reply"));
    }
    let folders = u64_(r)?;
    let files = u64_(r)?;
    if flags & 0x800 != 0 {
        // IPC3_SEARCH_FLAG_TOTAL_SIZE
        u64_(r)?;
    }
    let _offset = u64_(r)?;
    let count = u64_(r)?;
    for _ in 0..get_vlq(r)? {
        u32_(r)?;
        u32_(r)?;
    }
    let mut requests = Vec::new();
    for _ in 0..get_vlq(r)? {
        let id = u32_(r)?;
        let flags = u32_(r)?;
        let value_type = u8_(r)?;
        requests.push((id, flags, value_type));
    }
    let mut items = Vec::with_capacity(count.min(1 << 20) as usize);
    for _ in 0..count {
        let item_flags = u8_(r)?;
        let mut full_path = None;
        for &(id, flags, value_type) in &requests {
            if flags & REQUEST_FLAGS_TEXT == 0 && !TEXT_VALUE_TYPES.contains(&value_type) {
                return Err(bad("a property value that is not text"));
            }
            let len = usize::try_from(get_vlq(r)?).map_err(|_| bad("length"))?;
            let mut text = vec![0u8; len];
            r.read_exact(&mut text)?;
            if id == PROPERTY_FULL_PATH {
                full_path = Some(String::from_utf8(text).map_err(|_| bad("UTF-8"))?);
            }
        }
        items.push(Item {
            folder: item_flags & ITEM_FLAG_FOLDER != 0,
            full_path: full_path.ok_or_else(|| bad("no full path"))?,
        });
    }
    Ok(Results {
        folders,
        files,
        items,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vlq_round_trips() {
        for v in [
            0,
            1,
            0xFE,
            0xFF,
            0x100,
            0xFF + 0xFFFE,
            0xFF + 0xFFFF,
            0x1234_5678,
            0xFF + 0xFFFF + 0xFFFF_FFFE,
            0xFF + 0xFFFF + 0xFFFF_FFFF,
            1 << 40,
        ] {
            let mut b = Vec::new();
            put_vlq(&mut b, v);
            assert_eq!(get_vlq(&mut b.as_slice()).expect("vlq"), v, "{v:#x}");
        }
        let mut b = Vec::new();
        put_vlq(&mut b, 0xFE);
        assert_eq!(b, [0xFE]);
        b.clear();
        put_vlq(&mut b, 0xFF);
        assert_eq!(b, [0xFF, 0, 0]);
    }

    #[test]
    fn search_payload_layout() {
        let p = Search {
            text: "abc".into(),
            flags: SEARCH_FLAG_MATCH_CASE,
            sort: (PROPERTY_NAME, false),
        }
        .payload();
        let mut want = Vec::new();
        want.extend_from_slice(&(SEARCH_FLAG_MATCH_CASE | SEARCH_FLAG_64BIT).to_le_bytes());
        want.extend_from_slice(&[3, b'a', b'b', b'c']);
        want.extend_from_slice(&0u64.to_le_bytes());
        want.extend_from_slice(&u64::MAX.to_le_bytes());
        want.extend_from_slice(&[1, 0, 0, 0, 0, 0, 0, 0, 0]);
        want.extend_from_slice(&[1, 240, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(p, want);
    }

    /// A reply as Everything would send it, split over two messages.
    fn reply(items: &[(bool, &str)]) -> Vec<u8> {
        let mut s = Vec::new();
        s.extend_from_slice(&SEARCH_FLAG_64BIT.to_le_bytes());
        let folders = items.iter().filter(|i| i.0).count() as u64;
        s.extend_from_slice(&folders.to_le_bytes());
        s.extend_from_slice(&(items.len() as u64 - folders).to_le_bytes());
        s.extend_from_slice(&0u64.to_le_bytes());
        s.extend_from_slice(&(items.len() as u64).to_le_bytes());
        put_vlq(&mut s, 1);
        s.extend_from_slice(&[0; 8]);
        put_vlq(&mut s, 1);
        s.extend_from_slice(&PROPERTY_FULL_PATH.to_le_bytes());
        s.extend_from_slice(&0u32.to_le_bytes());
        s.push(15);
        for (folder, path) in items {
            s.push(u8::from(*folder));
            put_vlq(&mut s, path.len() as u64);
            s.extend_from_slice(path.as_bytes());
        }
        let (a, b) = s.split_at(s.len() / 2);
        let mut out = Vec::new();
        write_message(&mut out, RESPONSE_OK_MORE_DATA, a).expect("vec");
        write_message(&mut out, RESPONSE_OK, b).expect("vec");
        out
    }

    #[test]
    fn results_read_across_messages() {
        let long = format!("D:\\{}", "x".repeat(300));
        let bytes = reply(&[(true, "C:"), (false, "C:\\a.txt"), (false, &long)]);
        let mut r = ReplyReader::new(bytes.as_slice());
        let res = read_results(&mut r).expect("results");
        r.finish().expect("finish");
        assert_eq!((res.folders, res.files), (1, 2));
        assert_eq!(res.items.len(), 3);
        assert!(res.items[0].folder);
        assert_eq!(res.items[1].full_path, "C:\\a.txt");
        assert_eq!(res.items[2].full_path, long);
    }

    #[test]
    fn errors_are_reported() {
        let mut out = Vec::new();
        write_message(&mut out, 400, &[]).expect("vec");
        let err = read_results(&mut ReplyReader::new(out.as_slice())).expect_err("error");
        assert!(err.to_string().contains("400"));
        let truncated = &reply(&[(false, "C:\\a.txt")])[..20];
        assert!(read_results(&mut ReplyReader::new(truncated)).is_err());
    }
}
