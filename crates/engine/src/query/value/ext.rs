//! `ext:` and `extension:` values (FN-042, FN-043).

/// The extensions an `ext:` term accepts, as written (leading `.`, `*` and
/// `*.` stripped). The empty string stands for "no extension".
///
/// A file's extension is the text after the last `.` of its name (`.gitignore`
/// has the extension `gitignore`); folders have none and never match, not
/// even `ext:` alone (D-041, checked with the oracle). A value with a `.`
/// compares with as many of the name's last dotted parts (`ext:tar.gz`).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ExtTest {
    /// Extensions, not folded.
    pub extensions: Vec<String>,
    /// `*` and `?` are wildcards.
    pub wildcards: bool,
    /// Match case.
    pub match_case: bool,
    /// Match diacritics.
    pub match_diacritics: bool,
}

impl ExtTest {
    /// An `ext:` value: a `;` list (`ext:` alone = no extension).
    pub(crate) fn list(
        text: &str,
        wildcards: bool,
        match_case: bool,
        match_diacritics: bool,
    ) -> Self {
        let mut extensions: Vec<String> = text
            .split(';')
            .map(normalize)
            .filter(|e| !e.is_empty())
            .collect();
        if extensions.is_empty() {
            extensions.push(String::new());
        }
        Self {
            extensions,
            wildcards,
            match_case,
            match_diacritics,
        }
    }

    /// An `extension:` value: one extension, `;` included.
    pub(crate) fn single(
        text: &str,
        wildcards: bool,
        match_case: bool,
        match_diacritics: bool,
    ) -> Self {
        Self {
            extensions: vec![normalize(text)],
            wildcards,
            match_case,
            match_diacritics,
        }
    }
}

fn normalize(e: &str) -> String {
    let e = e.trim();
    if e == "*" {
        return e.to_owned();
    }
    let e = e
        .strip_prefix("*.")
        .or_else(|| e.strip_prefix('.'))
        .or_else(|| e.strip_prefix('*'))
        .unwrap_or(e);
    e.to_owned()
}

/// The extension of a file name: after the last `.`, empty without one.
pub fn extension_of(name: &[u8]) -> &[u8] {
    memchr::memrchr(b'.', name).map_or(&[], |i| &name[i + 1..])
}

/// The part of a name after its `dots + 1`-th last `.` (`dots` = 0: the
/// extension); `None` when the name has fewer dots.
pub fn dotted_suffix(name: &[u8], dots: usize) -> Option<&[u8]> {
    if dots == 0 {
        return Some(extension_of(name));
    }
    let mut end = name.len();
    for _ in 0..=dots {
        end = memchr::memrchr(b'.', &name[..end])?;
    }
    Some(&name[end + 1..])
}
