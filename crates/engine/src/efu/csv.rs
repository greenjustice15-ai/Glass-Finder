//! Minimal CSV record reader for EFU files.
//!
//! Fields are separated by `,`; records end with CRLF, LF or a lone CR. A field
//! starting with `"` is quoted: `""` inside it is one `"`, and separators and
//! line breaks inside it are data. Text after a closing quote, up to the next
//! separator, is kept as data (lenient, like most CSV readers).

pub(crate) struct CsvReader<'a> {
    data: &'a [u8],
    pos: usize,
    /// Lines consumed so far (1-based line of the next record is `line + 1`).
    line: usize,
}

impl<'a> CsvReader<'a> {
    /// Starts reading; a UTF-8 byte order mark is skipped.
    pub(crate) fn new(data: &'a [u8]) -> Self {
        let pos = if data.starts_with(b"\xEF\xBB\xBF") {
            3
        } else {
            0
        };
        Self { data, pos, line: 0 }
    }

    /// Reads the next record: the field bytes concatenated into `buf`, and each
    /// field's end offset in `ends`. Returns the record's first line number
    /// (1-based), or `None` at the end of the input.
    pub(crate) fn next_record(
        &mut self,
        buf: &mut Vec<u8>,
        ends: &mut Vec<usize>,
    ) -> Option<usize> {
        let data = self.data;
        if self.pos >= data.len() {
            return None;
        }
        let first_line = self.line + 1;
        buf.clear();
        ends.clear();
        loop {
            if data.get(self.pos) == Some(&b'"') {
                self.pos += 1;
                loop {
                    match data[self.pos..].iter().position(|&b| b == b'"') {
                        None => {
                            self.count_lines(self.pos, data.len());
                            buf.extend_from_slice(&data[self.pos..]);
                            self.pos = data.len();
                            break;
                        }
                        Some(q) => {
                            let q = self.pos + q;
                            self.count_lines(self.pos, q);
                            buf.extend_from_slice(&data[self.pos..q]);
                            self.pos = q + 1;
                            if data.get(self.pos) == Some(&b'"') {
                                buf.push(b'"');
                                self.pos += 1;
                            } else {
                                break;
                            }
                        }
                    }
                }
            }
            let start = self.pos;
            while self.pos < data.len() && !matches!(data[self.pos], b',' | b'\n' | b'\r') {
                self.pos += 1;
            }
            buf.extend_from_slice(&data[start..self.pos]);
            ends.push(buf.len());
            match data.get(self.pos) {
                None => {
                    self.line += 1;
                    return Some(first_line);
                }
                Some(b',') => self.pos += 1,
                Some(b'\r') => {
                    self.pos += 1;
                    if data.get(self.pos) == Some(&b'\n') {
                        self.pos += 1;
                    }
                    self.line += 1;
                    return Some(first_line);
                }
                Some(_) => {
                    self.pos += 1;
                    self.line += 1;
                    return Some(first_line);
                }
            }
        }
    }

    fn count_lines(&mut self, from: usize, to: usize) {
        self.line += self.data[from..to].iter().filter(|&&b| b == b'\n').count();
    }
}

/// Field `i` of a record read by [`CsvReader::next_record`].
pub(crate) fn field<'b>(buf: &'b [u8], ends: &[usize], i: usize) -> Option<&'b [u8]> {
    let end = *ends.get(i)?;
    let start = if i == 0 { 0 } else { ends[i - 1] };
    Some(&buf[start..end])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn records(data: &[u8]) -> Vec<(usize, Vec<String>)> {
        let mut r = CsvReader::new(data);
        let (mut buf, mut ends) = (Vec::new(), Vec::new());
        let mut out = Vec::new();
        while let Some(line) = r.next_record(&mut buf, &mut ends) {
            let fields = (0..ends.len())
                .map(|i| String::from_utf8(field(&buf, &ends, i).unwrap().to_vec()).unwrap())
                .collect();
            out.push((line, fields));
        }
        out
    }

    #[test]
    fn quoting_and_line_endings() {
        let got =
            records(b"\xEF\xBB\xBFa,b\r\n\"x,y\",\"say \"\"hi\"\"\"\n\"multi\r\nline\",2\rlast");
        assert_eq!(
            got,
            vec![
                (1, vec!["a".into(), "b".into()]),
                (2, vec!["x,y".into(), "say \"hi\"".into()]),
                (3, vec!["multi\r\nline".into(), "2".into()]),
                (5, vec!["last".into()]),
            ]
        );
    }

    #[test]
    fn empty_fields_and_trailing_text() {
        assert_eq!(
            records(b",,\n\"a\"b,\"unterminated"),
            vec![
                (1, vec![String::new(), String::new(), String::new()]),
                (2, vec!["ab".into(), "unterminated".into()]),
            ]
        );
        assert!(records(b"").is_empty());
        assert_eq!(records(b"\n"), vec![(1, vec![String::new()])]);
    }
}
