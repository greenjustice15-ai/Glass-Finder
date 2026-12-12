//! Exporting results (ACT-018): the shown columns of some rows as CSV, TSV,
//! JSON or HTML, the paths as TXT, M3U or M3U8, or the entries as EFU.
//!
//! Values are written raw, not as the window shows them (D-054): sizes in
//! bytes, numbers as numbers, dates as ISO 8601 UTC (`2026-12-11T22:45:00Z`),
//! durations in seconds with up to seven decimals. Unknown values are empty
//! cells (`null` in JSON). Text files are UTF-8 with CRLF line endings; CSV,
//! TSV and M3U8 start with a byte order mark so Excel and players read the
//! encoding, the others do not.

use crate::index::store::{EntryId, Store};
use crate::props::{PropertyKind, Value};
use crate::query::value::civil_from_days;
use std::io::{self, Write};

/// An export file format.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportFormat {
    /// Everything's file list (the entries, not the columns).
    Efu,
    /// Comma-separated values with a header row.
    Csv,
    /// Tab-separated values with a header row.
    Tsv,
    /// One full path per line.
    Txt,
    /// An array of objects keyed by column title.
    Json,
    /// A table.
    Html,
    /// A playlist (`#EXTM3U`, then the paths).
    M3u,
    /// A UTF-8 playlist.
    M3u8,
}

impl ExportFormat {
    /// Every format, in the order of the Save As list.
    pub const ALL: [Self; 8] = [
        Self::Efu,
        Self::Csv,
        Self::Txt,
        Self::Tsv,
        Self::Json,
        Self::Html,
        Self::M3u,
        Self::M3u8,
    ];

    /// The format of a file extension (case ignored).
    pub fn from_extension(ext: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|f| f.extension().eq_ignore_ascii_case(ext))
    }

    /// The file extension, without the dot.
    pub fn extension(self) -> &'static str {
        match self {
            Self::Efu => "efu",
            Self::Csv => "csv",
            Self::Tsv => "tsv",
            Self::Txt => "txt",
            Self::Json => "json",
            Self::Html => "html",
            Self::M3u => "m3u",
            Self::M3u8 => "m3u8",
        }
    }

    /// The name of the Save As list.
    pub fn description(self) -> &'static str {
        match self {
            Self::Efu => "Everything File List",
            Self::Csv => "CSV (Comma delimited)",
            Self::Tsv => "TSV (Tab delimited)",
            Self::Txt => "Text (paths)",
            Self::Json => "JSON",
            Self::Html => "HTML",
            Self::M3u => "M3U Playlist",
            Self::M3u8 => "M3U8 Playlist (UTF-8)",
        }
    }

    /// Whether the format writes the columns (else only the paths or the
    /// entries).
    pub fn has_columns(self) -> bool {
        matches!(self, Self::Csv | Self::Tsv | Self::Json | Self::Html)
    }
}

/// A column to export: its title and the kind of its values.
#[derive(Clone, Debug)]
pub struct ExportColumn {
    /// The header text.
    pub title: String,
    /// How its numbers are written.
    pub kind: PropertyKind,
}

/// Writes `entries` of `store` in `format`. `columns` and `values` give the
/// table of CSV, TSV, JSON and HTML: `values(entry)` returns one value per
/// column. TXT, M3U and M3U8 write the full paths, EFU the entries.
///
/// # Errors
///
/// The writer's errors.
pub fn export<W: Write>(
    store: &Store,
    entries: impl Iterator<Item = EntryId>,
    format: ExportFormat,
    columns: &[ExportColumn],
    mut values: impl FnMut(EntryId) -> Vec<Value>,
    out: W,
) -> io::Result<()> {
    let mut w = io::BufWriter::with_capacity(1 << 20, out);
    match format {
        ExportFormat::Efu => return super::write::write_efu_entries(store, entries, w),
        ExportFormat::Csv | ExportFormat::Tsv | ExportFormat::M3u8 => {
            w.write_all("\u{feff}".as_bytes())?;
        }
        _ => {}
    }
    let mut path = Vec::with_capacity(512);
    let mut text = |id: EntryId| {
        path.clear();
        store.full_path_into(id, &mut path);
        String::from_utf8_lossy(&path).into_owned()
    };
    match format {
        ExportFormat::Txt => {
            for id in entries {
                write!(w, "{}\r\n", text(id))?;
            }
        }
        ExportFormat::M3u | ExportFormat::M3u8 => {
            w.write_all(b"#EXTM3U\r\n")?;
            for id in entries {
                write!(w, "{}\r\n", text(id))?;
            }
        }
        ExportFormat::Csv | ExportFormat::Tsv => {
            let sep = if format == ExportFormat::Csv {
                ","
            } else {
                "\t"
            };
            let header: Vec<String> = columns.iter().map(|c| delimited(&c.title, sep)).collect();
            write!(w, "{}\r\n", header.join(sep))?;
            for id in entries {
                let cells: Vec<String> = values(id)
                    .iter()
                    .zip(columns)
                    .map(|(v, c)| match v {
                        Value::Text(t) => delimited(t, sep),
                        _ => plain(v, c.kind),
                    })
                    .collect();
                write!(w, "{}\r\n", cells.join(sep))?;
            }
        }
        ExportFormat::Json => {
            w.write_all(b"[")?;
            for (i, id) in entries.enumerate() {
                w.write_all(if i == 0 { b"\r\n  {" } else { b",\r\n  {" })?;
                for (j, (v, c)) in values(id).iter().zip(columns).enumerate() {
                    if j > 0 {
                        w.write_all(b", ")?;
                    }
                    write!(w, "{}: {}", json_string(&c.title), json_value(v, c.kind))?;
                }
                w.write_all(b"}")?;
            }
            w.write_all(b"\r\n]\r\n")?;
        }
        ExportFormat::Html => {
            w.write_all(
                b"<!DOCTYPE html>\r\n<html>\r\n<head>\r\n<meta charset=\"utf-8\">\r\n<title>Glass Finder results</title>\r\n</head>\r\n<body>\r\n<table>\r\n<tr>",
            )?;
            for c in columns {
                write!(w, "<th>{}</th>", html(&c.title))?;
            }
            w.write_all(b"</tr>\r\n")?;
            for id in entries {
                w.write_all(b"<tr>")?;
                for (v, c) in values(id).iter().zip(columns) {
                    let s = match v {
                        Value::Text(t) => t.clone(),
                        _ => plain(v, c.kind),
                    };
                    write!(w, "<td>{}</td>", html(&s))?;
                }
                w.write_all(b"</tr>\r\n")?;
            }
            w.write_all(b"</table>\r\n</body>\r\n</html>\r\n")?;
        }
        ExportFormat::Efu => unreachable!("written above"),
    }
    w.flush()
}

/// A number or date as text, raw; empty when unknown.
fn plain(v: &Value, kind: PropertyKind) -> String {
    match v {
        Value::Unknown => String::new(),
        Value::Text(t) => t.clone(),
        Value::Number(n) => match kind {
            PropertyKind::Date => iso8601(*n),
            PropertyKind::Duration => seconds(*n),
            PropertyKind::Fixed(scale) if scale > 1 => {
                let scale = u64::from(scale);
                let digits = scale.ilog10() as usize;
                format!("{}.{:0digits$}", n / scale, n % scale)
            }
            _ => n.to_string(),
        },
    }
}

/// A FILETIME as ISO 8601 UTC.
pub fn iso8601(filetime: u64) -> String {
    const UNIX: i64 = 11_644_473_600;
    let secs = (filetime / 10_000_000) as i64 - UNIX;
    let (days, rest) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    let (y, m, d) = civil_from_days(days);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

/// 100 ns ticks as seconds, without trailing zeros.
fn seconds(ticks: u64) -> String {
    let s = format!("{}.{:07}", ticks / 10_000_000, ticks % 10_000_000);
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// A CSV or TSV cell: quoted when it holds the separator, a quote or a line
/// break.
fn delimited(text: &str, sep: &str) -> String {
    if text.contains(sep) || text.contains(['"', '\r', '\n']) {
        format!("\"{}\"", text.replace('"', "\"\""))
    } else {
        text.to_string()
    }
}

fn json_string(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn json_value(v: &Value, kind: PropertyKind) -> String {
    match v {
        Value::Unknown => "null".into(),
        Value::Text(t) => json_string(t),
        Value::Number(n) => match kind {
            PropertyKind::Date => json_string(&iso8601(*n)),
            PropertyKind::Duration | PropertyKind::Fixed(_) => plain(v, kind),
            _ => n.to_string(),
        },
    }
}

fn html(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::store::{Kind, Meta, Name};

    fn columns() -> Vec<ExportColumn> {
        vec![
            ExportColumn {
                title: "Name".into(),
                kind: PropertyKind::Text,
            },
            ExportColumn {
                title: "Size".into(),
                kind: PropertyKind::Size,
            },
            ExportColumn {
                title: "Date Modified".into(),
                kind: PropertyKind::Date,
            },
            ExportColumn {
                title: "Length".into(),
                kind: PropertyKind::Duration,
            },
        ]
    }

    fn values(id: EntryId) -> Vec<Value> {
        vec![
            Value::Text("a,\"b\".txt".into()),
            Value::Number(1234),
            // 2026-12-11 22:45:00 UTC.
            Value::Number((1_797_029_100 + 11_644_473_600) * 10_000_000),
            if id.index() > 0 {
                Value::Number(35_000_000)
            } else {
                Value::Unknown
            },
        ]
    }

    fn run(format: ExportFormat) -> String {
        let mut store = Store::default();
        let n = |t| Name::new(t).unwrap();
        let c = store.insert_root(n("C:"), &Meta::UNKNOWN).unwrap();
        let f = store
            .insert(c, n("a,\"b\".txt"), Kind::File, &Meta::UNKNOWN)
            .unwrap();
        let ids = [f];
        let mut out = Vec::new();
        export(
            &store,
            ids.into_iter(),
            format,
            &columns(),
            values,
            &mut out,
        )
        .unwrap();
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn tables_write_raw_values() {
        assert_eq!(
            run(ExportFormat::Csv),
            "\u{feff}Name,Size,Date Modified,Length\r\n\"a,\"\"b\"\".txt\",1234,2026-12-11T22:45:00Z,3.5\r\n"
        );
        assert_eq!(
            run(ExportFormat::Tsv),
            "\u{feff}Name\tSize\tDate Modified\tLength\r\n\"a,\"\"b\"\".txt\"\t1234\t2026-12-11T22:45:00Z\t3.5\r\n"
        );
        assert_eq!(
            run(ExportFormat::Json),
            "[\r\n  {\"Name\": \"a,\\\"b\\\".txt\", \"Size\": 1234, \"Date Modified\": \"2026-12-11T22:45:00Z\", \"Length\": 3.5}\r\n]\r\n"
        );
        assert!(run(ExportFormat::Html).contains("<td>a,&quot;b&quot;.txt</td><td>1234</td>"));
    }

    #[test]
    fn lists_write_paths_and_entries() {
        assert_eq!(run(ExportFormat::Txt), "C:\\a,\"b\".txt\r\n");
        assert_eq!(run(ExportFormat::M3u), "#EXTM3U\r\nC:\\a,\"b\".txt\r\n");
        assert!(run(ExportFormat::M3u8).starts_with("\u{feff}#EXTM3U\r\n"));
        let efu = run(ExportFormat::Efu);
        assert!(efu.starts_with("Filename"), "{efu}");
        assert!(efu.contains("\"C:\\a,\"\"b\"\".txt\""), "{efu}");
        assert_eq!(
            ExportFormat::from_extension("M3U8"),
            Some(ExportFormat::M3u8)
        );
        assert!(!ExportFormat::Txt.has_columns());
    }

    #[test]
    fn values_as_text() {
        assert_eq!(seconds(10_000_000), "1");
        assert_eq!(seconds(1), "0.0000001");
        assert_eq!(
            plain(&Value::Number(1500), PropertyKind::Fixed(1000)),
            "1.500"
        );
        assert_eq!(plain(&Value::Unknown, PropertyKind::Size), "");
        assert_eq!(iso8601(116_444_736_000_000_000), "1970-01-01T00:00:00Z");
    }
}
