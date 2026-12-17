//! Text decoding and the plain-text / source renderer.

use std::io::Read;

use fm_vfs::{Entry, FmError, Vfs};

use crate::{Content, Limits, TextDoc, highlight};

/// Decode bytes as text: UTF-8 (BOM stripped), UTF-16 by BOM, otherwise Windows-1252
/// (legacy 8-bit text: old HTML pages, PHP scripts, spreadsheet exports). A UTF-8 file
/// cut short in the middle of a character stays UTF-8.
/// [`decode`] taking the bytes: valid UTF-8 (the usual case) becomes the text without a copy,
/// so a large file is not held twice.
pub fn decode_owned(mut bytes: Vec<u8>) -> String {
    if bytes.starts_with(&[0xFF, 0xFE]) || bytes.starts_with(&[0xFE, 0xFF]) {
        return decode(&bytes);
    }
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        bytes.drain(..3);
    }
    match String::from_utf8(bytes) {
        Ok(text) => text,
        Err(e) => decode(e.as_bytes()),
    }
}

pub fn decode(bytes: &[u8]) -> String {
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        return utf16(rest, u16::from_le_bytes);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        return utf16(rest, u16::from_be_bytes);
    }
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_owned(),
        Err(e) if e.error_len().is_none() => String::from_utf8_lossy(bytes).into_owned(),
        Err(_) => bytes.iter().map(|&b| cp1252(b)).collect(),
    }
}

/// One Windows-1252 byte. 0x80–0x9F hold typographic characters; the five unassigned
/// ones keep their C1 code point, like browsers do.
fn cp1252(b: u8) -> char {
    const HIGH: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8D}', 'Ž',
        '\u{8F}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9D}',
        'ž', 'Ÿ',
    ];
    match b {
        0x80..=0x9F => HIGH
            .get(usize::from(b - 0x80))
            .copied()
            .unwrap_or('\u{FFFD}'),
        _ => char::from(b),
    }
}

fn utf16(bytes: &[u8], f: fn([u8; 2]) -> u16) -> String {
    let units: Vec<u16> = bytes.as_chunks::<2>().0.iter().map(|c| f(*c)).collect();
    String::from_utf16_lossy(&units)
}

/// Read at most `cap` bytes; reports whether the file had more.
pub fn read_capped(vfs: &dyn Vfs, entry: &Entry, cap: usize) -> Result<(Vec<u8>, bool), FmError> {
    let mut r = vfs.open_read(&entry.uri)?;
    let mut buf = Vec::new();
    r.by_ref().take(cap as u64 + 1).read_to_end(&mut buf)?;
    let more = buf.len() > cap;
    buf.truncate(cap);
    Ok((buf, more))
}

/// The preview of `text`: every line kept whole (long ones split into rows), coloured over
/// the first `limits.text_lines` lines, at most `limits.text_rows` rows.
pub fn make_doc(text: &str, lang: &str, limits: &Limits, truncated: bool, total: u64) -> TextDoc {
    make_doc_owned(text.to_string(), lang, limits, truncated, total)
}

/// Most text the highlighter colours, from the top.
const COLOUR_BYTES: usize = 1 << 20;

/// [`make_doc`] taking the text, so it is not copied.
pub fn make_doc_owned(
    text: String,
    lang: &str,
    limits: &Limits,
    truncated: bool,
    total: u64,
) -> TextDoc {
    // Colour only the head: the highlighter never sees more than it colours, and stops at
    // the last whole line within `COLOUR_BYTES`.
    let head_end = text
        .match_indices('\n')
        .nth(limits.text_lines)
        .map_or(text.len(), |(ix, _)| ix + 1);
    let head_end = if head_end <= COLOUR_BYTES {
        head_end
    } else {
        text.as_bytes()
            .get(..COLOUR_BYTES)
            .and_then(|b| b.iter().rposition(|c| *c == b'\n'))
            .map_or(0, |ix| ix + 1)
    };
    let head = text.get(..head_end).unwrap_or(&text);
    let spans = highlight::highlight(head, lang, limits.text_lines);
    TextDoc::build(text, &spans, lang, limits.text_rows, truncated, total)
}

pub fn render_text(
    vfs: &dyn Vfs,
    entry: &Entry,
    limits: &Limits,
    lang: &str,
) -> Result<Content, FmError> {
    let (bytes, more) = read_capped(vfs, entry, limits.text_view_bytes)?;
    let total = entry.size.unwrap_or(bytes.len() as u64);
    let text = decode_owned(bytes);
    Ok(Content::Text(make_doc_owned(
        text, lang, limits, more, total,
    )))
}

/// The part of a file larger than the preview holds that starts near byte `from`: read from
/// the first line start at or after `from` (the file's start for 0), at most
/// `limits.text_view_bytes`. `anchor` is a known `(line start byte, line number)` inside the
/// part, so its first line number can be worked out without reading what comes before.
pub fn read_part(
    vfs: &dyn Vfs,
    entry: &Entry,
    limits: &Limits,
    lang: &str,
    from: u64,
    anchor: (u64, u64),
) -> Result<TextDoc, FmError> {
    let cap = limits.text_view_bytes;
    let mut r = vfs.open_read_at(&entry.uri, from)?;
    let mut bytes = Vec::new();
    r.by_ref().take(cap as u64 + 1).read_to_end(&mut bytes)?;
    let more = bytes.len() > cap;
    bytes.truncate(cap);
    // Start on a line: drop the end of the line `from` falls in (unless that is all there is).
    let skip = if from == 0 {
        0
    } else {
        bytes
            .iter()
            .position(|b| *b == b'\n')
            .map_or(0, |ix| ix + 1)
    };
    let start = from + skip as u64;
    let first_line = match anchor.0.checked_sub(start) {
        Some(before) => {
            // Lines from the part's start up to the anchor's line.
            let upto = skip
                .saturating_add(usize::try_from(before).unwrap_or(usize::MAX))
                .min(bytes.len());
            let newlines = bytes
                .get(skip..upto)
                .map_or(0, |b| b.iter().filter(|c| **c == b'\n').count());
            anchor.1.saturating_sub(newlines as u64)
        }
        None => anchor.1,
    };
    bytes.drain(..skip);
    let total = entry.size.unwrap_or(start + bytes.len() as u64);
    let text = decode_owned(bytes);
    let mut doc = make_doc_owned(text, lang, limits, more || start > 0, total);
    doc.start_byte = start;
    doc.first_line = first_line;
    Ok(doc)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_twelve_megabyte_line_is_kept_whole_without_colouring_it() {
        let line = "{\"k\":1},".repeat(1_500_000);
        let text = format!("first\n{line}\nlast\n");
        let doc = make_doc_owned(text.clone(), "json", &Limits::default(), false, 0);
        assert_eq!(doc.line_count(), 3);
        assert_eq!(doc.len(), 2 + line.len().div_ceil(4_000));
        assert_eq!(doc.plain_text(), text.trim_end_matches('\n'));
        assert_eq!(decode_owned(text.clone().into_bytes()), text);
        assert_eq!(decode_owned(b"\xEF\xBB\xBFhi".to_vec()), "hi");
        assert_eq!(decode_owned(b"caf\xe9 ok".to_vec()), "café ok");
    }

    #[test]
    fn utf16_with_crlf() {
        let mut b = vec![0xFF, 0xFE];
        for u in "a\r\nb".encode_utf16() {
            b.extend_from_slice(&u.to_le_bytes());
        }
        assert_eq!(decode(&b), "a\r\nb");
        let doc = make_doc(&decode(&b), "txt", &Limits::default(), false, 8);
        assert_eq!(doc.len(), 2);
        assert_eq!(doc.row(0), Some("a"));
    }

    #[test]
    fn legacy_bytes_decode_as_windows_1252() {
        assert_eq!(decode(b"caf\xe9 \xae \x80 \x93q\x94"), "café ® € “q”");
        // A multi-byte UTF-8 character cut at the end is not mistaken for legacy text.
        assert_eq!(
            decode("é".as_bytes().get(..1).unwrap_or_default()),
            "\u{FFFD}"
        );
    }

    #[test]
    fn bom_and_lossy() {
        assert_eq!(decode(b"\xEF\xBB\xBFhi"), "hi");
        assert_eq!(
            decode(&[b'a', 0xFF, b'b']),
            "aÿb",
            "not UTF-8: Windows-1252"
        );
        assert_eq!(decode(&[0xFF, 0xFE, 0x41]), "");
    }
}
