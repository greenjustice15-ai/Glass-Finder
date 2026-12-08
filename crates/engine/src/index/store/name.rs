//! Entry names: validated WTF-8 bytes.
//!
//! Names are stored exactly as given, with no Unicode normalisation (NTFS does
//! none). They are UTF-8 except that an unpaired UTF-16 surrogate, which NTFS
//! allows in a name, is kept as its 3-byte generalised UTF-8 form (WTF-8,
//! <https://simonsapin.github.io/wtf-8/>). Conversion back to UTF-16 is lossless.
//!
//! A name is 1 to [`MAX_NAME_UNITS`] UTF-16 code units long, the NTFS limit,
//! which is at most [`MAX_NAME_BYTES`] bytes of WTF-8. Longer or empty input is
//! rejected with a [`NameError`]; nothing here panics on bad input.

use std::borrow::Cow;
use std::fmt;

/// Longest name NTFS allows, in UTF-16 code units.
pub const MAX_NAME_UNITS: usize = 255;

/// Longest name in WTF-8 bytes: 255 units of 3 bytes each (a surrogate pair is
/// 2 units and 4 bytes, so it never needs more).
pub const MAX_NAME_BYTES: usize = 3 * MAX_NAME_UNITS;

/// Why a name was rejected.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NameError {
    /// The name is empty.
    Empty,
    /// The name has more than [`MAX_NAME_UNITS`] UTF-16 code units.
    TooLong {
        /// Length of the rejected name in UTF-16 code units.
        utf16_units: usize,
    },
    /// The bytes are not well-formed WTF-8.
    InvalidWtf8 {
        /// Byte offset of the first malformed sequence.
        at: usize,
    },
}

impl fmt::Display for NameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => write!(f, "empty name"),
            Self::TooLong { utf16_units } => write!(
                f,
                "name is {utf16_units} UTF-16 units long (the limit is {MAX_NAME_UNITS})"
            ),
            Self::InvalidWtf8 { at } => write!(f, "malformed WTF-8 at byte {at}"),
        }
    }
}

impl std::error::Error for NameError {}

/// A borrowed, validated name.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Name<'a> {
    bytes: &'a [u8],
}

impl<'a> Name<'a> {
    /// Validates a UTF-8 name (length only: `&str` is always well-formed).
    pub fn new(name: &'a str) -> Result<Self, NameError> {
        let units = if name.is_ascii() {
            name.len()
        } else {
            name.encode_utf16().count()
        };
        check_units(units)?;
        Ok(Self {
            bytes: name.as_bytes(),
        })
    }

    /// Validates WTF-8 bytes.
    pub fn from_wtf8(bytes: &'a [u8]) -> Result<Self, NameError> {
        let units = wtf8_utf16_len(bytes)?;
        check_units(units)?;
        Ok(Self { bytes })
    }

    /// Wraps bytes already known to be a valid name (read back from a pool).
    pub(crate) fn from_trusted(bytes: &'a [u8]) -> Self {
        debug_assert!(Self::from_wtf8(bytes).is_ok());
        Self { bytes }
    }

    /// The WTF-8 bytes.
    pub fn as_bytes(&self) -> &'a [u8] {
        self.bytes
    }

    /// Length in WTF-8 bytes.
    pub fn len(&self) -> usize {
        self.bytes.len()
    }

    /// Always false: names are never empty. Present for API symmetry with `len`.
    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    /// The name as `&str`, or `None` if it holds an unpaired surrogate.
    pub fn as_str(&self) -> Option<&'a str> {
        std::str::from_utf8(self.bytes).ok()
    }

    /// The name as a string, with each unpaired surrogate replaced by U+FFFD.
    pub fn to_string_lossy(&self) -> Cow<'a, str> {
        match std::str::from_utf8(self.bytes) {
            Ok(s) => Cow::Borrowed(s),
            Err(_) => Cow::Owned(
                code_points(self.bytes)
                    .map(|cp| char::from_u32(cp).unwrap_or(char::REPLACEMENT_CHARACTER))
                    .collect(),
            ),
        }
    }

    /// Length in UTF-16 code units.
    pub fn utf16_len(&self) -> usize {
        code_points(self.bytes)
            .map(|cp| if cp >= 0x1_0000 { 2 } else { 1 })
            .sum()
    }

    /// The name as UTF-16, exactly as NTFS would store it.
    pub fn to_utf16(&self) -> Vec<u16> {
        let mut out = Vec::with_capacity(self.bytes.len());
        for cp in code_points(self.bytes) {
            if cp >= 0x1_0000 {
                let v = cp - 0x1_0000;
                out.push(0xD800 | (v >> 10) as u16);
                out.push(0xDC00 | (v & 0x3FF) as u16);
            } else {
                out.push(cp as u16);
            }
        }
        out
    }

    /// Copies the name into an owned [`NameBuf`].
    pub fn to_owned_buf(&self) -> NameBuf {
        NameBuf {
            bytes: self.bytes.to_vec(),
        }
    }
}

impl fmt::Debug for Name<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.to_string_lossy(), f)
    }
}

impl fmt::Display for Name<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_string_lossy())
    }
}

/// An owned, validated name. Use it for UTF-16 input, which needs converting.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NameBuf {
    bytes: Vec<u8>,
}

impl NameBuf {
    /// Validates and copies a UTF-8 name.
    pub fn new(name: &str) -> Result<Self, NameError> {
        Name::new(name).map(|n| n.to_owned_buf())
    }

    /// Validates and copies WTF-8 bytes.
    pub fn from_wtf8(bytes: &[u8]) -> Result<Self, NameError> {
        Name::from_wtf8(bytes).map(|n| n.to_owned_buf())
    }

    /// Converts a UTF-16 name (as NTFS stores it) once. Unpaired surrogates are
    /// kept as WTF-8, so [`Name::to_utf16`] gives the input back unchanged.
    pub fn from_utf16(units: &[u16]) -> Result<Self, NameError> {
        check_units(units.len())?;
        let mut bytes = Vec::with_capacity(units.len() * 3);
        let mut i = 0;
        while i < units.len() {
            let u = units[i];
            let cp = if (0xD800..0xDC00).contains(&u)
                && i + 1 < units.len()
                && (0xDC00..0xE000).contains(&units[i + 1])
            {
                i += 1;
                0x1_0000 + ((u32::from(u) - 0xD800) << 10) + (u32::from(units[i]) - 0xDC00)
            } else {
                u32::from(u)
            };
            push_code_point(&mut bytes, cp);
            i += 1;
        }
        Ok(Self { bytes })
    }

    /// Borrows the name.
    pub fn as_name(&self) -> Name<'_> {
        Name::from_trusted(&self.bytes)
    }

    /// The WTF-8 bytes.
    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }
}

impl fmt::Debug for NameBuf {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.as_name(), f)
    }
}

fn check_units(units: usize) -> Result<(), NameError> {
    if units == 0 {
        Err(NameError::Empty)
    } else if units > MAX_NAME_UNITS {
        Err(NameError::TooLong { utf16_units: units })
    } else {
        Ok(())
    }
}

/// Encodes a code point (surrogates included) as generalised UTF-8.
fn push_code_point(out: &mut Vec<u8>, cp: u32) {
    if cp < 0x80 {
        out.push(cp as u8);
    } else if cp < 0x800 {
        out.push(0xC0 | (cp >> 6) as u8);
        out.push(0x80 | (cp & 0x3F) as u8);
    } else if cp < 0x1_0000 {
        out.push(0xE0 | (cp >> 12) as u8);
        out.push(0x80 | ((cp >> 6) & 0x3F) as u8);
        out.push(0x80 | (cp & 0x3F) as u8);
    } else {
        out.push(0xF0 | (cp >> 18) as u8);
        out.push(0x80 | ((cp >> 12) & 0x3F) as u8);
        out.push(0x80 | ((cp >> 6) & 0x3F) as u8);
        out.push(0x80 | (cp & 0x3F) as u8);
    }
}

/// Decodes one generalised-UTF-8 code point at `i`: `(code point, length)`.
/// Surrogate code points are accepted; overlong forms and values above
/// U+10FFFF are not.
fn decode_at(bytes: &[u8], i: usize) -> Option<(u32, usize)> {
    let b0 = bytes[i];
    if b0 < 0x80 {
        return Some((u32::from(b0), 1));
    }
    let (len, min, init) = match b0 {
        0xC2..=0xDF => (2, 0x80, b0 & 0x1F),
        0xE0..=0xEF => (3, 0x800, b0 & 0x0F),
        0xF0..=0xF4 => (4, 0x1_0000, b0 & 0x07),
        _ => return None,
    };
    let tail = bytes.get(i + 1..i + len)?;
    let mut cp = u32::from(init);
    for &b in tail {
        if b & 0xC0 != 0x80 {
            return None;
        }
        cp = (cp << 6) | u32::from(b & 0x3F);
    }
    if cp < min || cp > 0x10_FFFF {
        return None;
    }
    Some((cp, len))
}

/// Checks WTF-8 well-formedness and returns the UTF-16 length. A lead surrogate
/// directly followed by a trail surrogate is rejected: WTF-8 requires that pair
/// to be encoded as one 4-byte sequence.
fn wtf8_utf16_len(bytes: &[u8]) -> Result<usize, NameError> {
    let mut i = 0;
    let mut units = 0;
    let mut prev_lead = false;
    while i < bytes.len() {
        let (cp, len) = decode_at(bytes, i).ok_or(NameError::InvalidWtf8 { at: i })?;
        let is_lead = (0xD800..0xDC00).contains(&cp);
        if prev_lead && (0xDC00..0xE000).contains(&cp) {
            return Err(NameError::InvalidWtf8 { at: i });
        }
        prev_lead = is_lead;
        units += if cp >= 0x1_0000 { 2 } else { 1 };
        i += len;
    }
    Ok(units)
}

/// Iterates the code points of bytes already validated as WTF-8.
fn code_points(bytes: &[u8]) -> impl Iterator<Item = u32> + '_ {
    let mut i = 0;
    std::iter::from_fn(move || {
        if i >= bytes.len() {
            return None;
        }
        // Validated input never fails to decode; stop rather than panic if it does.
        let (cp, len) = decode_at(bytes, i)?;
        i += len;
        Some(cp)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ascii_and_unicode_names_validate() {
        assert_eq!(Name::new("a.txt").unwrap().as_bytes(), b"a.txt");
        let n = Name::new("Документ 文件 😀").unwrap();
        assert_eq!(n.utf16_len(), "Документ 文件 😀".encode_utf16().count());
        assert_eq!(n.as_str(), Some("Документ 文件 😀"));
    }

    #[test]
    fn empty_and_too_long_are_rejected() {
        assert_eq!(Name::new(""), Err(NameError::Empty));
        let ok = "a".repeat(255);
        assert!(Name::new(&ok).is_ok());
        let long = "a".repeat(256);
        assert_eq!(
            Name::new(&long),
            Err(NameError::TooLong { utf16_units: 256 })
        );
        // 255 BMP units of 3 bytes each: 765 bytes, still allowed.
        let cjk = "文".repeat(255);
        assert_eq!(Name::new(&cjk).unwrap().len(), MAX_NAME_BYTES);
        assert!(Name::new(&"文".repeat(256)).is_err());
        // Emoji are 2 units each: 127 fit (254 units), 128 do not.
        assert!(Name::new(&"😀".repeat(127)).is_ok());
        assert!(Name::new(&"😀".repeat(128)).is_err());
        assert!(NameBuf::from_utf16(&[0x61; 300]).is_err());
        assert_eq!(NameBuf::from_utf16(&[]), Err(NameError::Empty));
    }

    #[test]
    fn utf16_round_trips_with_unpaired_surrogates() {
        let cases: [&[u16]; 5] = [
            &[0x61, 0xD800, 0x62],             // lone lead
            &[0xDC00],                         // lone trail
            &[0xDC00, 0xD800],                 // trail then lead: two lone surrogates
            &[0xD83D, 0xDE00, 0x41],           // proper pair (😀) then A
            &[0xD800, 0xD83D, 0xDE00, 0xDFFF], // lone, pair, lone
        ];
        for units in cases {
            let buf = NameBuf::from_utf16(units).unwrap();
            assert_eq!(buf.as_name().to_utf16(), units, "{units:x?}");
            assert_eq!(buf.as_name().utf16_len(), units.len());
            assert!(Name::from_wtf8(buf.as_bytes()).is_ok());
        }
        let lone = NameBuf::from_utf16(&[0x61, 0xD800]).unwrap();
        assert_eq!(lone.as_bytes(), b"a\xED\xA0\x80");
        assert_eq!(lone.as_name().as_str(), None);
        assert_eq!(lone.as_name().to_string_lossy(), "a\u{FFFD}");
    }

    #[test]
    fn malformed_wtf8_is_rejected() {
        assert_eq!(
            Name::from_wtf8(b"a\xFF"),
            Err(NameError::InvalidWtf8 { at: 1 })
        );
        assert!(Name::from_wtf8(b"\xC0\x80").is_err()); // overlong
        assert!(Name::from_wtf8(b"\xE2\x82").is_err()); // truncated
        assert!(Name::from_wtf8(b"\xF4\x90\x80\x80").is_err()); // > U+10FFFF
        // An encoded surrogate pair must be one 4-byte sequence.
        assert!(Name::from_wtf8(b"\xED\xA0\xBD\xED\xB8\x80").is_err());
        assert!(Name::from_wtf8(b"\xED\xB8\x80\xED\xA0\xBD").is_ok());
    }
}
