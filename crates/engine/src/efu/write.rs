//! EFU writing, in the format voidtools' `es.exe -export-efu` writes.

use crate::index::store::{
    ATTRIBUTE_DIRECTORY, EntryId, Name, Store, UNKNOWN_ATTRIBUTES, UNKNOWN_U64,
};
use std::io::{self, Write};

/// Writes the live entries of a store as an EFU file list.
///
/// The format follows voidtools' ES 1.1.1.40 source (`es.c`, EFU export):
///
/// - UTF-8 without a byte order mark, CRLF line endings;
/// - header `Filename,Size,Date Modified,Date Created,Attributes`, with `Size`,
///   `Date Modified` and `Date Created` only when the store indexes them, and
///   `Attributes` always; `Date Accessed` follows when indexed;
/// - the filename is the full path, always double-quoted (`"` doubled), with a
///   trailing `\` on folders (`"C:\"` for a volume root);
/// - sizes in bytes, dates as raw FILETIME numbers, attributes in decimal;
///   unknown values are empty cells. Folder sizes are left empty, as
///   Everything does when folder sizes are not indexed; a reader recomputes
///   them. Without known attributes, folders get 16 and files 0 (es.exe does
///   the same, since the directory bit is always known).
///
/// Entries are written in id order. Reconstructed folders are left out (a
/// reader recreates them from the paths below). Unpaired surrogates, which
/// UTF-8 cannot hold, are written as U+FFFD.
pub fn write_efu<W: Write>(store: &Store, out: W) -> io::Result<()> {
    write_efu_entries(
        store,
        store.iter().filter(|&id| !store.is_reconstructed(id)),
        out,
    )
}

/// Writes `entries` of a store as an EFU file list, in the given order, in
/// the format of [`write_efu`] (an export of results, ACT-018).
///
/// # Errors
///
/// The writer's errors.
pub fn write_efu_entries<W: Write>(
    store: &Store,
    entries: impl Iterator<Item = EntryId>,
    out: W,
) -> io::Result<()> {
    let config = store.config();
    let mut w = io::BufWriter::with_capacity(1 << 20, out);
    let mut header = String::from("Filename");
    if config.size {
        header.push_str(",Size");
    }
    if config.date_modified {
        header.push_str(",Date Modified");
    }
    if config.date_created {
        header.push_str(",Date Created");
    }
    header.push_str(",Attributes");
    if config.date_accessed {
        header.push_str(",Date Accessed");
    }
    header.push_str("\r\n");
    w.write_all(header.as_bytes())?;

    let mut line = Vec::with_capacity(512);
    let mut parent_path = Vec::with_capacity(512);
    let mut cached_parent: Option<EntryId> = None;
    for id in entries {
        let is_folder = store.is_folder(id);
        let meta = store.meta(id);
        line.clear();
        line.push(b'"');
        if let Some(parent) = store.parent(id) {
            if cached_parent != Some(parent) {
                parent_path.clear();
                store.full_path_into(parent, &mut parent_path);
                cached_parent = Some(parent);
            }
            push_quoted(&mut line, &parent_path);
            line.push(b'\\');
        }
        push_quoted(&mut line, store.name(id).as_bytes());
        if is_folder {
            line.push(b'\\');
        }
        line.push(b'"');
        if config.size {
            line.push(b',');
            if !is_folder {
                push_known(&mut line, meta.size);
            }
        }
        if config.date_modified {
            line.push(b',');
            push_known(&mut line, meta.date_modified);
        }
        if config.date_created {
            line.push(b',');
            push_known(&mut line, meta.date_created);
        }
        line.push(b',');
        let attributes = if meta.attributes != UNKNOWN_ATTRIBUTES {
            meta.attributes
        } else if is_folder {
            ATTRIBUTE_DIRECTORY
        } else {
            0
        };
        push_u64(&mut line, u64::from(attributes));
        if config.date_accessed {
            line.push(b',');
            push_known(&mut line, meta.date_accessed);
        }
        line.extend_from_slice(b"\r\n");
        w.write_all(&line)?;
    }
    w.flush()
}

/// Appends WTF-8 text with `"` doubled and unpaired surrogates as U+FFFD.
fn push_quoted(out: &mut Vec<u8>, text: &[u8]) {
    let utf8;
    let text = match std::str::from_utf8(text) {
        Ok(_) => text,
        Err(_) => {
            utf8 = lossy_wtf8(text);
            utf8.as_bytes()
        }
    };
    for &b in text {
        if b == b'"' {
            out.push(b'"');
        }
        out.push(b);
    }
}

fn lossy_wtf8(text: &[u8]) -> String {
    text.split(|&b| b == b'\\')
        .map(|part| {
            Name::from_wtf8(part).map_or_else(
                |_| String::from_utf8_lossy(part).into_owned(),
                |n| n.to_string_lossy().into_owned(),
            )
        })
        .collect::<Vec<_>>()
        .join("\\")
}

fn push_known(out: &mut Vec<u8>, v: u64) {
    if v != UNKNOWN_U64 {
        push_u64(out, v);
    }
}

fn push_u64(out: &mut Vec<u8>, mut v: u64) {
    let mut tmp = [0u8; 20];
    let mut i = tmp.len();
    loop {
        i -= 1;
        tmp[i] = b'0' + (v % 10) as u8;
        v /= 10;
        if v == 0 {
            break;
        }
    }
    out.extend_from_slice(&tmp[i..]);
}
