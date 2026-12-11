//! Attribute values (PARITY 1.9).

/// Attribute letters (ATTR-001) and their `FILE_ATTRIBUTE_*` bits.
const LETTERS: &[(u8, u32)] = &[
    (b'a', 0x20),      // archive
    (b'c', 0x800),     // compressed
    (b'd', 0x10),      // directory
    (b'e', 0x4000),    // encrypted
    (b'h', 0x2),       // hidden
    (b'i', 0x2000),    // not content indexed
    (b'l', 0x400),     // reparse point
    (b'm', 0x40_0000), // recall on data access
    (b'n', 0x80),      // normal
    (b'o', 0x1000),    // offline
    (b'p', 0x8_0000),  // pinned
    (b'r', 0x1),       // read-only
    (b's', 0x4),       // system
    (b't', 0x100),     // temporary
    (b'u', 0x10_0000), // unpinned
    (b'v', 0x8000),    // integrity stream
    (b'x', 0x2_0000),  // no scrub data
];

/// An `attrib:` value: alternatives (`;`), each a set of bits that must all
/// be present (ATTR-002), or with `!` in front must not all be present. A
/// mask of 0 (empty value) means "any attribute" (CMP-007). Unknown
/// attributes never match.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct AttrTest {
    alternatives: Vec<(u32, bool)>,
}

impl AttrTest {
    /// True if attributes `a` match (`None`: unknown).
    pub fn matches(&self, a: Option<u32>) -> bool {
        let Some(a) = a else {
            return false;
        };
        self.alternatives.iter().any(|&(mask, negate)| {
            let hit = if mask == 0 { a != 0 } else { a & mask == mask };
            hit != negate
        })
    }
}

/// Reads an `attrib:` value: letters (`RASH`, any case), or a decimal or
/// `0x` hex value (ATTR-003); `;` separates alternatives. `None` for an
/// unknown letter.
pub(crate) fn parse_attributes(text: &str) -> Option<AttrTest> {
    let mut alternatives = Vec::new();
    for item in text.split(';') {
        let item = item.trim();
        if item.is_empty() && !alternatives.is_empty() {
            continue;
        }
        // Everything ignores a `!` here: `attrib:!A` is `attrib:A` (M3.2c);
        // `!attrib:A` negates.
        let item = item.trim_start_matches('!').trim();
        alternatives.push((mask(item)?, false));
    }
    Some(AttrTest { alternatives })
}

fn mask(item: &str) -> Option<u32> {
    if let Some(hex) = item.strip_prefix("0x").or_else(|| item.strip_prefix("0X")) {
        return u32::from_str_radix(hex, 16).ok();
    }
    if !item.is_empty() && item.bytes().all(|b| b.is_ascii_digit()) {
        return item.parse().ok();
    }
    item.bytes().try_fold(0u32, |m, b| {
        let lower = b.to_ascii_lowercase();
        LETTERS
            .iter()
            .find(|(l, _)| *l == lower)
            .map(|&(_, bit)| m | bit)
    })
}
