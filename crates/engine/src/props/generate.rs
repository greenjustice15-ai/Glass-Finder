//! Generates `catalog.rs` from voidtools' ES headers (`Everything3.h` and
//! `property_name_to_id_macro.h`, ES 1.1.1.40, MIT licensed).
//!
//! Run `cargo run -p gf-engine --example gen_props -- <ES src folder>`; the
//! headers are local reference data and are not part of the repository, so
//! the generated file is. A test regenerates it when the headers are present
//! and fails if the committed file differs.

use std::collections::BTreeMap;
use std::fmt::Write as _;

/// One property id as the header defines it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeaderProperty {
    /// The id.
    pub id: u16,
    /// The constant's name after `EVERYTHING3_PROPERTY_ID_` (`DATE_MODIFIED`).
    pub ident: String,
    /// The value type after `EVERYTHING3_PROPERTY_VALUE_TYPE_` (`UINT64`).
    pub value_type: String,
}

/// Reads the property ids of `Everything3.h`.
///
/// # Errors
///
/// A message when the ids are not 0 to n-1 without gaps (a property
/// without a value type leaves one).
pub fn read_ids(header: &str) -> Result<Vec<HeaderProperty>, String> {
    const ID: &str = "EVERYTHING3_PROPERTY_ID_";
    const TYPE: &str = "EVERYTHING3_PROPERTY_VALUE_TYPE_";
    let mut out = Vec::new();
    for line in header.lines() {
        let Some(rest) = line.trim_start().strip_prefix("#define") else {
            continue;
        };
        let mut words = rest.split_whitespace();
        let Some(name) = words.next() else { continue };
        // `_EVERYTHING3_PROPERTY_ID_UNUSED197` keeps its number reserved.
        let Some(ident) = name.trim_start_matches('_').strip_prefix(ID) else {
            continue;
        };
        let Some(Ok(id)) = words.next().map(str::parse::<u16>) else {
            continue;
        };
        // A define without a value type (`BUILTIN_COUNT`) is not a property;
        // a property left out this way shows up as a gap below.
        let comment = line.split("//").nth(1).unwrap_or("");
        let Some(value_type) = comment.trim().strip_prefix(TYPE) else {
            continue;
        };
        let value_type = value_type.trim_end_matches(',').trim().to_owned();
        out.push(HeaderProperty {
            id,
            ident: ident.to_owned(),
            value_type,
        });
    }
    out.sort_by_key(|p| p.id);
    for (i, p) in out.iter().enumerate() {
        if usize::from(p.id) != i {
            return Err(format!("property ids have a gap or a duplicate at {i}"));
        }
    }
    Ok(out)
}

/// Reads the `(name, ident)` pairs of `property_name_to_id_macro.h`.
pub fn read_names(macros: &str) -> Vec<(String, String)> {
    const MACRO: &str = "PROPERTY_NAME_TO_ID_MACRO(\"";
    let mut out = Vec::new();
    for line in macros.lines() {
        let Some(rest) = line.trim_start().strip_prefix(MACRO) else {
            continue;
        };
        let Some((name, rest)) = rest.split_once('"') else {
            continue;
        };
        let ident = rest
            .trim_start_matches(',')
            .trim()
            .trim_start_matches("EVERYTHING3_PROPERTY_ID_")
            .split(')')
            .next()
            .unwrap_or("")
            .trim();
        out.push((name.to_owned(), ident.to_owned()));
    }
    out
}

/// The search key of a name: ASCII lower case without `-` (as the lexer
/// reads function names).
pub fn key(name: &str) -> String {
    name.chars()
        .filter(|&c| c != '-')
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// The `ValueType` variant for a header type name.
fn value_type_variant(t: &str) -> Result<&'static str, String> {
    Ok(match t {
        "NULL" => "Null",
        "BYTE" => "Byte",
        "WORD" => "Word",
        "DWORD" => "Dword",
        "DWORD_FIXED_Q1K" => "DwordFixedQ1k",
        "UINT64" => "Uint64",
        "UINT128" => "Uint128",
        "OWORD" => "Oword",
        "DIMENSIONS" => "Dimensions",
        "PSTRING" => "Pstring",
        "PSTRING_MULTISTRING" => "PstringMultistring",
        "PSTRING_STRING_REFERENCE" => "PstringStringReference",
        "SIZE_T" => "SizeT",
        "INT32_FIXED_Q1K" => "Int32FixedQ1k",
        "INT32_FIXED_Q1M" => "Int32FixedQ1m",
        "PSTRING_FOLDER_REFERENCE" => "PstringFolderReference",
        "PSTRING_FILE_OR_FOLDER_REFERENCE" => "PstringFileOrFolderReference",
        "BLOB8" => "Blob8",
        "DWORD_GET_TEXT" => "DwordGetText",
        "WORD_GET_TEXT" => "WordGetText",
        "BLOB16" => "Blob16",
        "BYTE_GET_TEXT" => "ByteGetText",
        "PROPVARIANT" => "Propvariant",
        other => return Err(format!("unknown value type {other}")),
    })
}

/// How a property's values are read and compared (D-046): from the value
/// type, and for 64-bit values from the name (dates, durations, sizes).
pub fn kind(ident: &str, value_type: &str) -> &'static str {
    match value_type {
        "UINT64" if ident.starts_with("DATE_") || ident.ends_with("_DATE") => "Date",
        "UINT64" if ident == "LENGTH" || ident.ends_with("_TIME") || ident.contains("DURATION") => {
            "Duration"
        }
        "UINT64" if ident.contains("SIZE") || ident == "END_OF_FILE" => "Size",
        "BYTE" | "WORD" | "DWORD" | "UINT64" | "SIZE_T" | "BYTE_GET_TEXT" | "WORD_GET_TEXT"
        | "DWORD_GET_TEXT" => "Number",
        "DWORD_FIXED_Q1K" | "INT32_FIXED_Q1K" => "Fixed(1_000)",
        "INT32_FIXED_Q1M" => "Fixed(1_000_000)",
        "BLOB8" | "BLOB16" | "UINT128" | "OWORD" => "Bytes",
        "DIMENSIONS" => "Dimensions",
        "NULL" => "None",
        _ => "Text",
    }
}

/// The catalog source file.
///
/// # Errors
///
/// A message when the headers do not parse, a name points at an unknown id,
/// or two names with the same key point at different ids.
pub fn generate(everything3_h: &str, macros_h: &str) -> Result<String, String> {
    let ids = read_ids(everything3_h)?;
    let names = read_names(macros_h);
    let by_ident: BTreeMap<&str, u16> = ids.iter().map(|p| (p.ident.as_str(), p.id)).collect();
    // key -> (written name, id); the first spelling of a key is kept.
    let mut keys: BTreeMap<String, (String, u16)> = BTreeMap::new();
    for (name, ident) in &names {
        let id = *by_ident
            .get(ident.as_str())
            .ok_or_else(|| format!("{name}: unknown id {ident}"))?;
        match keys.get(&key(name)) {
            Some((_, other)) if *other != id => {
                return Err(format!("{name}: the key clashes with another id"));
            }
            Some(_) => {}
            None => {
                keys.insert(key(name), (name.clone(), id));
            }
        }
    }
    let mut out = String::new();
    let w = &mut out;
    let _ = writeln!(
        w,
        "// @generated by `cargo run -p gf-engine --example gen_props -- <ES src folder>`\n\
         // from `Everything3.h` and `property_name_to_id_macro.h` of ES 1.1.1.40\n\
         // (https://github.com/voidtools/es), MIT License, Copyright (c) 2025\n\
         // voidtools / David Carpenter. Do not edit: regenerate.\n\
         //\n\
         // {} property ids, {} names in the header, {} distinct search keys.\n",
        ids.len(),
        names.len(),
        keys.len()
    );
    let _ = writeln!(
        w,
        "use super::{{Info, PropertyId, PropertyKind, ValueType}};\n"
    );
    let _ = writeln!(w, "/// Every property id, by number.");
    let _ = writeln!(w, "pub static PROPERTIES: [Info; {}] = [", ids.len());
    for p in &ids {
        // The display name: the header's spelling of the ident, else the
        // longest name of the id.
        let natural = p.ident.to_ascii_lowercase().replace('_', "-");
        let mine: Vec<&str> = names
            .iter()
            .filter(|(_, i)| *i == p.ident)
            .map(|(n, _)| n.as_str())
            .collect();
        let name = if mine.contains(&natural.as_str()) {
            natural
        } else {
            mine.iter()
                .max_by_key(|n| (n.len(), std::cmp::Reverse(**n)))
                .map_or(natural, |n| (*n).to_owned())
        };
        let _ = writeln!(
            w,
            "    Info {{ id: PropertyId({}), ident: {:?}, name: {:?}, value_type: ValueType::{}, kind: PropertyKind::{} }},",
            p.id,
            p.ident,
            name,
            value_type_variant(&p.value_type)?,
            kind(&p.ident, &p.value_type)
        );
    }
    let _ = writeln!(w, "];\n");
    let _ = writeln!(
        w,
        "/// Search keys (lower case, no `-`), sorted, with the written name and the id."
    );
    let _ = writeln!(
        w,
        "pub static NAMES: [(&str, &str, PropertyId); {}] = [",
        keys.len()
    );
    for (k, (name, id)) in &keys {
        let _ = writeln!(w, "    ({k:?}, {name:?}, PropertyId({id})),");
    }
    let _ = writeln!(w, "];\n");
    let _ = writeln!(w, "/// The ids by their header names.");
    let _ = writeln!(
        w,
        "#[allow(dead_code, reason = \"the full list of ids, used as needed\")]"
    );
    let _ = writeln!(w, "pub mod ids {{");
    let _ = writeln!(w, "    use super::PropertyId;");
    for p in &ids {
        let ident = if p.ident.starts_with(|c: char| c.is_ascii_digit()) {
            format!("_{}", p.ident)
        } else {
            p.ident.clone()
        };
        let _ = writeln!(
            w,
            "    pub const {ident}: PropertyId = PropertyId({});",
            p.id
        );
    }
    let _ = writeln!(w, "}}");
    Ok(out)
}
