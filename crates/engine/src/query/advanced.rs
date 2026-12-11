//! The Advanced Search dialog's search text (PARITY 3.7, ADV-001 to ADV-009).
//!
//! The dialog has fields; [`AdvancedSearch::text`] turns them into ordinary
//! search text for the search box (ADV-009), using only syntax the engine
//! reads: words become terms, the options become modifiers on a group, a
//! folder becomes `parent:` or a quoted path term, sizes `size:` and dates a
//! date function. Empty fields add nothing.

/// How a size field compares (ADV-006).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SizeCondition {
    /// No size condition.
    #[default]
    Any,
    /// Equal to the first value.
    Is,
    /// Less than the first value.
    LessThan,
    /// More than the first value.
    MoreThan,
    /// From the first to the second value.
    Between,
}

/// Which date a date field compares (ADV-007).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DateField {
    /// Date modified (`dm:`).
    #[default]
    Modified,
    /// Date created (`dc:`).
    Created,
    /// Date accessed (`da:`).
    Accessed,
    /// Date run (`date-run:`).
    Run,
}

/// The dialog's fields.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AdvancedSearch {
    /// All of these words (ADV-001).
    pub all_words: String,
    /// Any of these words.
    pub any_words: String,
    /// None of these words.
    pub none_words: String,
    /// This exact phrase.
    pub phrase: String,
    /// Match case (ADV-002).
    pub match_case: bool,
    /// Match whole words.
    pub whole_words: bool,
    /// Match diacritics.
    pub diacritics: bool,
    /// The word fields are regular expressions.
    pub regex: bool,
    /// Only below this folder (ADV-003).
    pub folder: String,
    /// Include subfolders of `folder`.
    pub subfolders: bool,
    /// A filter's search text, or a macro (`audio:`) (ADV-004).
    pub file_type: String,
    /// Custom extensions, `;` or space separated (`jpg;png`).
    pub extensions: String,
    /// Text the file content must contain (ADV-005).
    pub content: String,
    /// Content: match case.
    pub content_case: bool,
    /// Content: whole words.
    pub content_whole_words: bool,
    /// Size condition (ADV-006).
    pub size: SizeCondition,
    /// First size value with its unit (`10mb`, `500`).
    pub size_value: String,
    /// Second size value for [`SizeCondition::Between`].
    pub size_value2: String,
    /// Which date (ADV-007).
    pub date_field: DateField,
    /// A date value as `dm:` reads it: a keyword (`today`, `thisweek`,
    /// `last2weeks`), a date, or a range `a..b`. Empty: no date condition.
    pub date: String,
    /// Attributes that must be set, as `attrib:` letters (`RH`) (ADV-008).
    pub attributes: String,
    /// Attributes that must not be set.
    pub not_attributes: String,
}

impl AdvancedSearch {
    /// The search text (ADV-009).
    pub fn text(&self) -> String {
        let mut terms: Vec<String> = Vec::new();
        let mut text_mods = String::new();
        for (on, m) in [
            (self.match_case, "case:"),
            (self.whole_words, "ww:"),
            (self.diacritics, "diacritics:"),
            (self.regex, "regex:"),
        ] {
            if on {
                text_mods.push_str(m);
            }
        }
        let word = |w: &str| quote(w);
        let mut words: Vec<String> = Vec::new();
        words.extend(split_words(&self.all_words).iter().map(|w| word(w)));
        let any: Vec<String> = split_words(&self.any_words)
            .iter()
            .map(|w| word(w))
            .collect();
        match any.len() {
            0 => {}
            1 => words.push(any[0].clone()),
            _ => words.push(format!("<{}>", any.join("|"))),
        }
        words.extend(
            split_words(&self.none_words)
                .iter()
                .map(|w| format!("!{}", word(w))),
        );
        if !self.phrase.trim().is_empty() {
            words.push(format!("\"{}\"", self.phrase.trim().replace('"', "&quot:")));
        }
        if !words.is_empty() {
            if text_mods.is_empty() {
                terms.extend(words);
            } else if words.len() == 1 {
                terms.push(format!("{text_mods}{}", words[0]));
            } else {
                terms.push(format!("{text_mods}<{}>", words.join(" ")));
            }
        }
        let folder = self.folder.trim().trim_end_matches('\\');
        if !folder.is_empty() {
            terms.push(if self.subfolders {
                format!("\"{folder}\\\"")
            } else {
                format!("parent:\"{folder}\"")
            });
        }
        if !self.file_type.trim().is_empty() {
            let t = self.file_type.trim();
            terms.push(if t.contains(' ') && !t.starts_with('<') {
                format!("<{t}>")
            } else {
                t.to_owned()
            });
        }
        let exts: Vec<&str> = self
            .extensions
            .split(|c: char| c == ';' || c == ',' || c.is_whitespace())
            .map(|e| e.trim().trim_start_matches("*.").trim_start_matches('.'))
            .filter(|e| !e.is_empty())
            .collect();
        if !exts.is_empty() {
            terms.push(format!("ext:{}", exts.join(";")));
        }
        if !self.content.trim().is_empty() {
            let mut m = String::new();
            if self.content_case {
                m.push_str("case:");
            }
            if self.content_whole_words {
                m.push_str("ww:");
            }
            terms.push(format!(
                "{m}content:\"{}\"",
                self.content.trim().replace('"', "&quot:")
            ));
        }
        let v1 = self.size_value.trim().replace(' ', "");
        let v2 = self.size_value2.trim().replace(' ', "");
        match self.size {
            SizeCondition::Any => {}
            _ if v1.is_empty() => {}
            SizeCondition::Is => terms.push(format!("size:{v1}")),
            SizeCondition::LessThan => terms.push(format!("size:<{v1}")),
            SizeCondition::MoreThan => terms.push(format!("size:>{v1}")),
            SizeCondition::Between if v2.is_empty() => terms.push(format!("size:>={v1}")),
            SizeCondition::Between => terms.push(format!("size:{v1}..{v2}")),
        }
        let date = self.date.trim().replace(' ', "");
        if !date.is_empty() {
            let f = match self.date_field {
                DateField::Modified => "dm",
                DateField::Created => "dc",
                DateField::Accessed => "da",
                DateField::Run => "date-run",
            };
            terms.push(format!("{f}:{date}"));
        }
        let attrs = |s: &str| -> String {
            s.chars()
                .filter(char::is_ascii_alphabetic)
                .map(|c| c.to_ascii_uppercase())
                .collect()
        };
        let set = attrs(&self.attributes);
        if !set.is_empty() {
            terms.push(format!("attrib:{set}"));
        }
        for c in attrs(&self.not_attributes).chars() {
            terms.push(format!("!attrib:{c}"));
        }
        terms.join(" ")
    }
}

/// Words of a field: white space separates them, quotes keep a phrase
/// together.
fn split_words(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    for c in s.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                if !quoted && !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            c if c.is_whitespace() && !quoted => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// A word as a term: quoted when it has white space or an operator
/// character, so the word stays one literal term.
fn quote(w: &str) -> String {
    if w.chars()
        .any(|c| c.is_whitespace() || matches!(c, '|' | '<' | '>' | '!'))
    {
        format!("\"{}\"", w.replace('"', "&quot:"))
    } else {
        w.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::store::{Kind, Meta, Name, Store};
    use crate::query::{CancelToken, Query, SearchOptions};

    #[test]
    fn empty_dialog_is_empty_text() {
        assert_eq!(AdvancedSearch::default().text(), "");
    }

    #[test]
    fn word_fields() {
        let a = AdvancedSearch {
            all_words: "annual report".into(),
            any_words: "2023 2024".into(),
            none_words: "draft \"old copy\"".into(),
            phrase: "final version".into(),
            ..AdvancedSearch::default()
        };
        assert_eq!(
            a.text(),
            "annual report <2023|2024> !draft !\"old copy\" \"final version\""
        );
        let b = AdvancedSearch {
            all_words: "a|b".into(),
            match_case: true,
            whole_words: true,
            ..AdvancedSearch::default()
        };
        assert_eq!(b.text(), "case:ww:\"a|b\"");
        let c = AdvancedSearch {
            all_words: "x y".into(),
            regex: true,
            ..AdvancedSearch::default()
        };
        assert_eq!(c.text(), "regex:<x y>");
    }

    #[test]
    fn folder_type_size_date_attributes() {
        let a = AdvancedSearch {
            folder: "C:\\Users\\Me\\".into(),
            subfolders: true,
            file_type: "audio:".into(),
            extensions: "*.jpg; .png gif".into(),
            content: "hello".into(),
            content_case: true,
            size: SizeCondition::Between,
            size_value: "1 mb".into(),
            size_value2: "10mb".into(),
            date_field: DateField::Created,
            date: "last2weeks".into(),
            attributes: "rh".into(),
            not_attributes: "s".into(),
            ..AdvancedSearch::default()
        };
        assert_eq!(
            a.text(),
            "\"C:\\Users\\Me\\\" audio: ext:jpg;png;gif case:content:\"hello\" size:1mb..10mb dc:last2weeks attrib:RH !attrib:S"
        );
        let b = AdvancedSearch {
            folder: "C:\\Data".into(),
            size: SizeCondition::MoreThan,
            size_value: "5kb".into(),
            ..AdvancedSearch::default()
        };
        assert_eq!(b.text(), "parent:\"C:\\Data\" size:>5kb");
        let c = AdvancedSearch {
            size: SizeCondition::LessThan,
            ..AdvancedSearch::default()
        };
        assert_eq!(c.text(), "");
    }

    #[test]
    fn the_text_searches_as_intended() {
        let mut s = Store::default();
        let meta = |size| Meta {
            size,
            ..Meta::UNKNOWN
        };
        let c = s
            .insert_root(Name::new("C:").unwrap(), &Meta::UNKNOWN)
            .unwrap();
        let data = s
            .insert(c, Name::new("Data").unwrap(), Kind::Folder, &Meta::UNKNOWN)
            .unwrap();
        let sub = s
            .insert(
                data,
                Name::new("sub").unwrap(),
                Kind::Folder,
                &Meta::UNKNOWN,
            )
            .unwrap();
        s.insert(
            data,
            Name::new("annual report 2024.pdf").unwrap(),
            Kind::File,
            &meta(2_000_000),
        )
        .unwrap();
        s.insert(
            data,
            Name::new("annual report draft.pdf").unwrap(),
            Kind::File,
            &meta(2_000_000),
        )
        .unwrap();
        s.insert(
            sub,
            Name::new("annual report 2023.pdf").unwrap(),
            Kind::File,
            &meta(2_000_000),
        )
        .unwrap();
        s.insert(
            c,
            Name::new("annual report 2024.txt").unwrap(),
            Kind::File,
            &meta(10),
        )
        .unwrap();
        let run = |a: &AdvancedSearch| -> Vec<String> {
            let q = Query::parse(&a.text(), &SearchOptions::default());
            let mut v: Vec<String> = q
                .search(&s, &CancelToken::never())
                .unwrap()
                .iter()
                .map(|id| s.full_path(id))
                .collect();
            v.sort();
            v
        };
        let mut a = AdvancedSearch {
            all_words: "annual report".into(),
            any_words: "2023 2024".into(),
            none_words: "draft".into(),
            folder: "C:\\Data".into(),
            ..AdvancedSearch::default()
        };
        assert_eq!(run(&a), ["C:\\Data\\annual report 2024.pdf"]);
        a.subfolders = true;
        assert_eq!(
            run(&a),
            [
                "C:\\Data\\annual report 2024.pdf",
                "C:\\Data\\sub\\annual report 2023.pdf"
            ]
        );
        let b = AdvancedSearch {
            phrase: "report 2024".into(),
            size: SizeCondition::MoreThan,
            size_value: "1mb".into(),
            extensions: "pdf".into(),
            ..AdvancedSearch::default()
        };
        assert_eq!(run(&b), ["C:\\Data\\annual report 2024.pdf"]);
    }
}
