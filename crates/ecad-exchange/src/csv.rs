//! Reading CSV from outside (M9; ported from draft #32 and hardened): comma-, semicolon- or
//! tab-separated, quoted fields with doubled quotes and line breaks, UTF-8, UTF-16 or
//! Windows-1252 text.
//!
//! Every bound is enforced while decoding and parsing, never only after materialising the file:
//! the file size before decoding, then rows, fields per row, characters per field and total
//! cells as each record is built. Decoding that loses or replaces characters is reported, and
//! the original values are kept as they were read.

/// Bounds for one file.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub max_file: usize,
    pub max_rows: usize,
    pub max_fields: usize,
    pub max_field: usize,
    pub max_cells: usize,
}

pub const LIMITS: Limits =
    Limits { max_file: 64 << 20, max_rows: 200_030, max_fields: 1000, max_field: 64 << 10, max_cells: 5_000_000 };

#[derive(Debug, thiserror::Error, PartialEq)]
#[error("line {line}: {message}")]
pub struct CsvError {
    pub line: usize,
    pub message: String,
}

fn err(line: usize, message: impl Into<String>) -> CsvError {
    CsvError { line, message: message.into() }
}

/// The text of a CSV file, with notes on how it was decoded: UTF-16 with a byte-order mark,
/// UTF-8 (with or without one), or else Windows-1252, which Excel uses for CSV on Western
/// European Windows. Refused over `max_file` bytes before anything is decoded.
pub fn decode(bytes: &[u8], limits: &Limits) -> Result<(String, Vec<String>), CsvError> {
    if bytes.len() > limits.max_file {
        return Err(err(0, format!("the file is over {} MB", limits.max_file >> 20)));
    }
    let mut notes = Vec::new();
    let utf16 = |le: bool, notes: &mut Vec<String>| {
        let body = &bytes[2..];
        if body.len() % 2 == 1 {
            notes.push("UTF-16 text with an odd last byte: the byte was dropped".to_owned());
        }
        let units = body
            .chunks_exact(2)
            .map(|c| if le { u16::from_le_bytes([c[0], c[1]]) } else { u16::from_be_bytes([c[0], c[1]]) });
        let mut replaced = 0usize;
        let text: String = char::decode_utf16(units)
            .map(|r| {
                r.unwrap_or_else(|_| {
                    replaced += 1;
                    char::REPLACEMENT_CHARACTER
                })
            })
            .collect();
        if replaced > 0 {
            notes.push(format!("{replaced} invalid UTF-16 characters replaced with U+FFFD"));
        }
        text
    };
    let text = match bytes {
        [0xff, 0xfe, ..] => utf16(true, &mut notes),
        [0xfe, 0xff, ..] => utf16(false, &mut notes),
        _ => match std::str::from_utf8(bytes) {
            Ok(s) => s.strip_prefix('\u{feff}').unwrap_or(s).to_owned(),
            Err(_) => {
                notes.push("not UTF-8: decoded as Windows-1252".to_owned());
                let undefined = bytes.iter().filter(|b| matches!(**b, 0x81 | 0x8d | 0x8f | 0x90 | 0x9d)).count();
                if undefined > 0 {
                    notes.push(format!("{undefined} bytes undefined in Windows-1252 kept as control characters"));
                }
                bytes.iter().map(|b| windows_1252(*b)).collect()
            }
        },
    };
    Ok((text, notes))
}

fn windows_1252(b: u8) -> char {
    const HIGH: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž', '\u{8f}', '\u{90}', '‘',
        '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}', 'ž', 'Ÿ',
    ];
    match b {
        0x80..=0x9f => HIGH[usize::from(b - 0x80)],
        _ => char::from(b),
    }
}

/// Split CSV text into records of fields, with the line each record starts on (1-based),
/// within `limits`. Quoted fields may contain the separator, doubled quotes and line breaks.
/// Blank lines are dropped.
pub fn records(text: &str, sep: char, limits: &Limits) -> Result<Vec<(usize, Vec<String>)>, CsvError> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut out: Vec<(usize, Vec<String>)> = Vec::new();
    let (mut field, mut record): (String, Vec<String>) = (String::new(), Vec::new());
    let (mut quoted, mut line, mut start) = (false, 1usize, 1usize);
    let (mut cells, mut field_chars) = (0usize, 0usize);
    let mut chars = text.chars().peekable();
    let push_field = |field: &mut String, record: &mut Vec<String>, cells: &mut usize, start: usize| {
        if record.len() >= limits.max_fields {
            return Err(err(start, format!("over {} fields in a row", limits.max_fields)));
        }
        *cells += 1;
        if *cells > limits.max_cells {
            return Err(err(start, format!("over {} cells in the file", limits.max_cells)));
        }
        record.push(std::mem::take(field));
        Ok(())
    };
    while let Some(c) = chars.next() {
        if quoted {
            match c {
                '"' if chars.peek() == Some(&'"') => {
                    chars.next();
                    field.push('"');
                }
                '"' => quoted = false,
                '\n' => {
                    line += 1;
                    field.push('\n');
                }
                c => field.push(c),
            }
        } else {
            match c {
                '"' if field.is_empty() => quoted = true,
                c if c == sep => {
                    push_field(&mut field, &mut record, &mut cells, start)?;
                    field_chars = 0;
                    continue;
                }
                '\r' => {}
                '\n' => {
                    push_field(&mut field, &mut record, &mut cells, start)?;
                    field_chars = 0;
                    if record.iter().any(|f| !f.trim().is_empty()) {
                        if out.len() >= limits.max_rows {
                            return Err(err(start, format!("over {} rows", limits.max_rows)));
                        }
                        out.push((start, std::mem::take(&mut record)));
                    } else {
                        cells -= record.len();
                        record.clear();
                    }
                    line += 1;
                    start = line;
                    continue;
                }
                c => field.push(c),
            }
        }
        field_chars += 1;
        if field_chars > limits.max_field {
            return Err(err(start, format!("a field over {} characters", limits.max_field)));
        }
    }
    if quoted {
        return Err(err(start, "a quoted field is not closed"));
    }
    if !field.is_empty() || !record.is_empty() {
        push_field(&mut field, &mut record, &mut cells, start)?;
        if record.iter().any(|f| !f.trim().is_empty()) {
            if out.len() >= limits.max_rows {
                return Err(err(start, format!("over {} rows", limits.max_rows)));
            }
            out.push((start, record));
        }
    }
    Ok(out)
}

/// The separator the first lines use most: tab, `;` or `,` (a title line above the header
/// may have none, so a few lines are counted).
pub fn detect_separator(text: &str) -> char {
    let head: String = text.lines().take(30).collect::<Vec<_>>().join("\n");
    let count = |c: char| head.matches(c).count();
    let (tabs, semis, commas) = (count('\t'), count(';'), count(','));
    if tabs > semis && tabs > commas {
        '\t'
    } else if semis > commas {
        ';'
    } else {
        ','
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoted_fields_separators_and_line_breaks() {
        let rows = records("a,\"b,c\",\"say \"\"hi\"\"\"\r\n\n\"two\nlines\",x\n", ',', &LIMITS).unwrap();
        assert_eq!(rows[0], (1, vec!["a".into(), "b,c".into(), "say \"hi\"".into()]));
        assert_eq!(rows[1], (3, vec!["two\nlines".into(), "x".into()]));
        assert_eq!(records("\"open", ',', &LIMITS).unwrap_err().line, 1);
    }

    #[test]
    fn separators_and_encodings() {
        assert_eq!(detect_separator("Listino 2026\na;b;c\n1;2,5;3\n"), ';');
        assert_eq!(detect_separator("a\tb\tc\n"), '\t');
        assert_eq!(detect_separator("a,b\n"), ',');
        assert_eq!(decode("\u{feff}Profondità".as_bytes(), &LIMITS).unwrap().0, "Profondità");
        let (text, notes) = decode(&[b'P', b'r', b'o', b'f', 0xe0, b' ', 0x80], &LIMITS).unwrap();
        assert_eq!(text, "Prof\u{e0} €");
        assert_eq!(notes, ["not UTF-8: decoded as Windows-1252"]);
        let utf16: Vec<u8> = [0xff, 0xfe].into_iter().chain("Höhe".encode_utf16().flat_map(u16::to_le_bytes)).collect();
        assert_eq!(decode(&utf16, &LIMITS).unwrap(), ("Höhe".to_owned(), vec![]));
        let be: Vec<u8> =
            [0xfe, 0xff].into_iter().chain("Länge;Größe".encode_utf16().flat_map(u16::to_be_bytes)).collect();
        assert_eq!(decode(&be, &LIMITS).unwrap().0, "Länge;Größe");
        let broken = [0xff, 0xfe, 0x00, 0xd8, b'a', 0];
        let (text, notes) = decode(&broken, &LIMITS).unwrap();
        assert!(text.contains('\u{fffd}') && notes[0].contains("replaced"), "{notes:?}");
    }

    #[test]
    fn bounds_are_enforced_while_parsing() {
        let small = Limits { max_file: 100, max_rows: 2, max_fields: 3, max_field: 5, max_cells: 5 };
        assert!(decode(&[b'a'; 101], &small).is_err());
        assert!(records("a\nb\nc\n", ',', &small).unwrap_err().message.contains("rows"));
        assert!(records("a,b,c,d\n", ',', &small).unwrap_err().message.contains("fields"));
        assert!(records("abcdef\n", ',', &small).unwrap_err().message.contains("characters"));
        assert!(records("a,b,c\na,b,c\n\n", ',', &small).unwrap_err().message.contains("cells"));
        // A quoted field can't grow without end either.
        assert!(records("\"abcdefgh", ',', &small).unwrap_err().message.contains("characters"));
        assert_eq!(records("a,b\n\n\n,\nc\n", ',', &small).unwrap().len(), 2, "blank lines don't count");
    }
}
