//! The `CF_HDROP` clipboard format (`DROPFILES`): files on the clipboard as
//! Explorer puts them there. Built and read here as bytes, so it is the same
//! on every platform and tested everywhere; [`crate::shell`] moves the bytes
//! to and from the clipboard.

/// Size of the `DROPFILES` header: `pFiles` (u32), `pt` (two i32), `fNC`
/// (u32) and `fWide` (u32).
const HEADER: usize = 20;

/// `DROPFILES` with the paths as a double-NUL-terminated UTF-16 list.
pub fn encode(paths: &[String]) -> Vec<u8> {
    let mut out =
        Vec::with_capacity(HEADER + paths.iter().map(|p| p.len() * 2 + 2).sum::<usize>() + 2);
    out.extend_from_slice(&(HEADER as u32).to_le_bytes());
    out.extend_from_slice(&0i32.to_le_bytes());
    out.extend_from_slice(&0i32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&1u32.to_le_bytes());
    for p in paths {
        for u in p.encode_utf16() {
            out.extend_from_slice(&u.to_le_bytes());
        }
        out.extend_from_slice(&[0, 0]);
    }
    out.extend_from_slice(&[0, 0]);
    out
}

/// The paths of a `DROPFILES` block (wide or ANSI, read as Latin-1); empty
/// when the block is malformed.
pub fn decode(data: &[u8]) -> Vec<String> {
    if data.len() < HEADER {
        return Vec::new();
    }
    let word = |i: usize| u32::from_le_bytes([data[i], data[i + 1], data[i + 2], data[i + 3]]);
    let start = word(0) as usize;
    let wide = word(16) != 0;
    if start > data.len() {
        return Vec::new();
    }
    let body = &data[start..];
    let mut out = Vec::new();
    if wide {
        let units: Vec<u16> = body
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&c| u16::from_le_bytes(c))
            .collect();
        for part in units.split(|&u| u == 0) {
            if part.is_empty() {
                break;
            }
            out.push(String::from_utf16_lossy(part));
        }
    } else {
        for part in body.split(|&b| b == 0) {
            if part.is_empty() {
                break;
            }
            out.push(part.iter().map(|&b| char::from(b)).collect());
        }
    }
    out
}

/// The `Preferred DropEffect` value of a copy (`DROPEFFECT_COPY |
/// DROPEFFECT_LINK`, as Explorer writes it) or a cut (`DROPEFFECT_MOVE`).
pub fn drop_effect(cut: bool) -> u32 {
    if cut { 2 } else { 5 }
}

/// Whether a `Preferred DropEffect` value asks to move.
pub fn is_cut(effect: u32) -> bool {
    effect & 2 != 0 && effect & 1 == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_round_trip() {
        let paths = vec!["C:\\a.txt".to_string(), "D:\\Ordner\\Bücher".to_string()];
        let data = encode(&paths);
        assert_eq!(&data[..4], &[20, 0, 0, 0]);
        assert_eq!(decode(&data), paths);
        let mut ansi = data[..20].to_vec();
        ansi[16] = 0;
        ansi.extend_from_slice(b"C:\\x\0C:\\y\0\0");
        assert_eq!(decode(&ansi), ["C:\\x", "C:\\y"]);
        assert!(decode(&[1, 2, 3]).is_empty());
        assert!(is_cut(drop_effect(true)));
        assert!(!is_cut(drop_effect(false)));
    }
}
