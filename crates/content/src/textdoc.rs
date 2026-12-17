//! A text preview as raw text plus a row index, the way vim holds a file: the text is kept
//! once, rows are found by offset, and spans are made only for the rows that are drawn.
//!
//! No line is cut. A line longer than [`MAX_LINE_CHARS`] is shown as several rows of at most
//! that many characters; every row after the first is a *continuation* (no line number of
//! its own). Colour is stored compactly for the first coloured lines; later rows are plain.

use std::sync::Arc;

use crate::highlight::{Class, MAX_LINE_CHARS, Span};

/// Colour runs of one row: `(byte offset in the row, class)`, in order, starting at 0.
type Runs = Vec<(u16, Class)>;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextDoc {
    /// The text held, line endings as stored (an `Arc<String>`: made from the read text
    /// without copying it).
    text: Arc<String>,
    /// Byte offset where each row starts.
    rows: Arc<[u32]>,
    /// Sorted indices of rows that continue the row before (a long line split up).
    continued: Arc<[u32]>,
    /// Colour runs of the first rows; rows past the end (or with no runs) are plain.
    colours: Arc<[Runs]>,
    /// Monospace cells of each row (a tab four, a wide character two), so a wrapped view
    /// knows every row's height without scanning the text.
    cells: Arc<[u16]>,
    pub lang: String,
    /// Only the start of the file so far; the rest is still being read.
    pub loading: bool,
    /// Where the held text starts in the file: byte offset and (0-based) line number. Not 0
    /// for a part of a file larger than the preview holds.
    pub start_byte: u64,
    pub first_line: u64,
    /// The file is longer than what was read or kept.
    pub truncated: bool,
    pub total_bytes: u64,
}

/// Rows of `line` (without its line ending): byte ranges of at most [`MAX_LINE_CHARS`] chars.
fn split(line: &str, mut push: impl FnMut(usize, bool)) {
    if line.len() <= MAX_LINE_CHARS {
        push(0, false);
        return;
    }
    let mut first = true;
    for (n, (ix, _)) in line.char_indices().enumerate() {
        if n % MAX_LINE_CHARS == 0 {
            push(ix, !first);
            first = false;
        }
    }
    if first {
        push(0, false);
    }
}

/// Runs for `line` from its highlighted spans, or `None` when they do not add up to it.
fn runs(line: &str, spans: &[Span]) -> Option<Runs> {
    if spans.iter().all(|s| s.class == Class::Plain) {
        return Some(Vec::new());
    }
    let mut out = Vec::with_capacity(spans.len());
    let mut at = 0usize;
    for span in spans {
        if line.get(at..at + span.text.len()) != Some(span.text.as_str()) {
            return None;
        }
        out.push((u16::try_from(at).ok()?, span.class));
        at += span.text.len();
    }
    (at == line.len()).then_some(out)
}

/// Monospace cells of `row`: a tab is four, a wide (CJK) character two.
fn cells(row: &str) -> usize {
    if row.is_ascii() {
        row.len() + 3 * row.bytes().filter(|b| *b == b'\t').count()
    } else {
        row.chars()
            .map(|c| match c {
                '\t' => 4,
                c if c >= '\u{1100}' => 2,
                _ => 1,
            })
            .sum()
    }
}

impl TextDoc {
    /// Rows for `text`, coloured as `spans` (one entry per line, from the first line on;
    /// lines without an entry, or whose spans do not match the line, are plain). Rows stop
    /// after `max_rows` (the doc is then `truncated`).
    pub fn build(
        text: String,
        spans: &[Vec<Span>],
        lang: &str,
        max_rows: usize,
        truncated: bool,
        total_bytes: u64,
    ) -> Self {
        let mut rows: Vec<u32> = Vec::new();
        let mut continued: Vec<u32> = Vec::new();
        let mut colours: Vec<Runs> = Vec::new();
        // Byte offset of the first row not kept, once the cap is hit.
        let mut cut: Option<usize> = None;
        let mut start = 0usize;
        for (n, raw) in text.split_inclusive('\n').enumerate() {
            let line = raw.trim_end_matches(['\n', '\r']);
            let colour = spans
                .get(n)
                .filter(|_| line.len() <= MAX_LINE_CHARS)
                .and_then(|s| runs(line, s));
            if let Some(colour) = colour {
                colours.resize(rows.len(), Vec::new());
                colours.push(colour);
            }
            split(line, |ix, cont| {
                if cut.is_some() {
                    return;
                }
                if rows.len() >= max_rows {
                    cut = Some(start + ix);
                    return;
                }
                if cont {
                    continued.push(u32::try_from(rows.len()).unwrap_or(u32::MAX));
                }
                rows.push(u32::try_from(start + ix).unwrap_or(u32::MAX));
            });
            if cut.is_some() {
                break;
            }
            start += raw.len();
        }
        let mut text = text;
        if let Some(end) = cut {
            text.truncate(end.min(text.len()));
        }
        let mut doc = Self {
            text: Arc::new(text),
            rows: rows.into(),
            continued: continued.into(),
            colours: colours.into(),
            cells: Arc::from([]),
            lang: lang.to_string(),
            loading: false,
            start_byte: 0,
            first_line: 0,
            truncated: truncated || cut.is_some(),
            total_bytes,
        };
        doc.cells = (0..doc.len())
            .map(|i| u16::try_from(cells(doc.row(i).unwrap_or(""))).unwrap_or(u16::MAX))
            .collect();
        doc
    }

    /// The file's line number (0-based) of `row`.
    pub fn file_line_of(&self, row: usize) -> u64 {
        self.first_line + self.line_of(row) as u64
    }

    /// The file's lines this document ends at (one past its last line).
    pub fn last_file_line(&self) -> u64 {
        self.first_line + self.line_count() as u64
    }

    /// Bytes of the file held (from `start_byte`).
    pub fn held_bytes(&self) -> u64 {
        self.text.len() as u64
    }

    /// A part of the file, not all of it: it starts later, or was cut before the end (a
    /// source view that stands in for parts of the file, as RTF pictures, is not a part).
    pub fn is_part(&self) -> bool {
        self.start_byte > 0
            || (self.truncated && self.start_byte + self.held_bytes() < self.total_bytes)
    }

    /// Monospace cells of `row`: a tab is four, a wide (CJK) character two.
    pub fn row_cells(&self, row: usize) -> usize {
        self.cells.get(row).map_or(0, |c| usize::from(*c))
    }

    /// A document of the given lines, each one row (tests and small built documents).
    pub fn from_lines(lines: Vec<Vec<Span>>, lang: &str, truncated: bool, total: u64) -> Self {
        let text: Vec<String> = lines
            .iter()
            .map(|l| l.iter().map(|s| s.text.as_str()).collect())
            .collect();
        Self::build(text.join("\n"), &lines, lang, usize::MAX, truncated, total)
    }

    /// Number of rows.
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// The whole text held.
    pub fn text(&self) -> &str {
        &self.text
    }

    fn bounds(&self, row: usize) -> Option<(usize, usize)> {
        let start = usize::try_from(*self.rows.get(row)?).ok()?;
        let next = self
            .rows
            .get(row + 1)
            .and_then(|n| usize::try_from(*n).ok())
            .unwrap_or(self.text.len());
        Some((start, next))
    }

    /// The text of `row`, without a line ending.
    pub fn row(&self, row: usize) -> Option<&str> {
        let (start, next) = self.bounds(row)?;
        let text = self.text.get(start..next)?;
        Some(if self.is_continued(row + 1) {
            text
        } else {
            text.trim_end_matches(['\n', '\r'])
        })
    }

    /// Byte offset of `row` in [`Self::text`].
    pub fn row_start(&self, row: usize) -> Option<usize> {
        self.bounds(row).map(|(start, _)| start)
    }

    /// The spans of `row`, coloured when it has colour.
    pub fn spans(&self, row: usize) -> Vec<Span> {
        let Some(text) = self.row(row) else {
            return Vec::new();
        };
        let runs = self.colours.get(row).filter(|r| !r.is_empty());
        let Some(runs) = runs else {
            return vec![Span {
                text: text.to_string(),
                class: Class::Plain,
            }];
        };
        let mut out = Vec::with_capacity(runs.len());
        for (i, (at, class)) in runs.iter().enumerate() {
            let from = usize::from(*at);
            let to = runs
                .get(i + 1)
                .map_or(text.len(), |(next, _)| usize::from(*next));
            if let Some(piece) = text.get(from..to) {
                out.push(Span {
                    text: piece.to_string(),
                    class: *class,
                });
            }
        }
        out
    }

    /// Whether `row` continues the row before it (part of a long line).
    pub fn is_continued(&self, row: usize) -> bool {
        u32::try_from(row).is_ok_and(|r| self.continued.binary_search(&r).is_ok())
    }

    /// Whether the document has a line split over several rows.
    pub fn has_long_lines(&self) -> bool {
        !self.continued.is_empty()
    }

    /// The 0-based line `row` belongs to.
    pub fn line_of(&self, row: usize) -> usize {
        let before = self
            .continued
            .partition_point(|c| usize::try_from(*c).is_ok_and(|c| c <= row));
        row.saturating_sub(before)
    }

    /// The first row of 0-based `line` (the last row when past the end).
    pub fn row_of(&self, line: usize) -> usize {
        // Rows before the line's first row = line + continuations among them.
        let mut row = line;
        loop {
            let conts = self
                .continued
                .partition_point(|c| usize::try_from(*c).is_ok_and(|c| c <= row));
            let want = line + conts;
            if want == row {
                break;
            }
            row = want;
        }
        while self.is_continued(row) {
            row += 1;
        }
        row.min(self.len().saturating_sub(1))
    }

    /// Number of lines (rows without continuations).
    pub fn line_count(&self) -> usize {
        self.len().saturating_sub(self.continued.len())
    }

    /// Characters in `row`.
    pub fn row_chars(&self, row: usize) -> usize {
        self.row(row).map_or(0, |t| {
            if t.is_ascii() {
                t.len()
            } else {
                t.chars().count()
            }
        })
    }

    /// The rows' text as copied: rows of one line joined, lines separated by `\n`.
    pub fn plain_text(&self) -> String {
        let mut out = String::with_capacity(self.text.len());
        for row in 0..self.len() {
            if row > 0 && !self.is_continued(row) {
                out.push('\n');
            }
            out.push_str(self.row(row).unwrap_or(""));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(text: &str) -> TextDoc {
        TextDoc::build(text.to_string(), &[], "txt", usize::MAX, false, 0)
    }

    #[test]
    fn short_lines_are_one_row_each() {
        let d = plain("a\r\nbc\n\nd");
        assert_eq!(d.len(), 4);
        assert_eq!(
            (0..4).map(|r| d.row(r).unwrap_or("?")).collect::<Vec<_>>(),
            ["a", "bc", "", "d"]
        );
        assert!(!d.has_long_lines());
        assert_eq!(d.line_of(3), 3);
        assert_eq!(d.row_of(2), 2);
        assert_eq!(d.plain_text(), "a\nbc\n\nd");
    }

    #[test]
    fn a_long_line_is_split_not_cut() {
        let long = "é".repeat(MAX_LINE_CHARS * 2 + 5);
        let text = format!("start\n{long}\nend\n");
        let d = plain(&text);
        assert_eq!(d.len(), 5, "start, three rows of the long line, end");
        assert!(d.is_continued(2) && d.is_continued(3) && !d.is_continued(4));
        assert_eq!(d.row_chars(1), MAX_LINE_CHARS);
        assert_eq!(d.row_chars(3), 5);
        assert_eq!(d.line_of(3), 1);
        assert_eq!(d.line_of(4), 2);
        assert_eq!(d.row_of(2), 4);
        assert_eq!(d.line_count(), 3);
        let joined: String = (1..4).map(|r| d.row(r).unwrap_or("")).collect();
        assert_eq!(joined, long);
        assert_eq!(d.plain_text(), format!("start\n{long}\nend"));
    }

    #[test]
    fn colour_runs_rebuild_the_spans() {
        let spans = vec![vec![
            Span {
                text: "let".into(),
                class: Class::Keyword,
            },
            Span {
                text: " x".into(),
                class: Class::Plain,
            },
        ]];
        let d = TextDoc::build("let x\nmore".into(), &spans, "rs", usize::MAX, false, 0);
        assert_eq!(d.spans(0), spans[0]);
        assert_eq!(d.spans(1).first().map(|s| s.class), Some(Class::Plain));
        // Spans that do not add up to the line are ignored, never misplaced.
        let wrong = vec![vec![Span {
            text: "lex".into(),
            class: Class::Keyword,
        }]];
        let d = TextDoc::build("let x".into(), &wrong, "rs", usize::MAX, false, 0);
        assert_eq!(d.spans(0).first().map(|s| s.class), Some(Class::Plain));
    }

    #[test]
    fn the_row_cap_truncates() {
        let d = TextDoc::build("a\nb\nc\nd".into(), &[], "txt", 2, false, 7);
        assert_eq!(d.len(), 2);
        assert!(d.truncated);
        assert_eq!(d.text(), "a\nb\n");
    }
}
