//! A copy of a terminal's text for Find, searched away from the UI thread.
//!
//! History rows never change once they have scrolled off the screen, so [`TextCopy`] copies
//! each of them once, a slice per call, and shares them with every [`TermText`] it hands out.
//! Only the screen itself is copied again each time.

use std::collections::VecDeque;
use std::ops::ControlFlow;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::emulator::Emulator;

/// Rows copied between two looks at the clock.
const CHUNK_ROWS: u64 = 256;
/// Most text kept; past it the oldest rows are left out.
const MAX_TEXT: usize = 64 * 1024 * 1024;
/// Longest logical line handed out in one piece.
const MAX_LINE: usize = 1024 * 1024;

/// Which numbering of the rows a text uses: a resize or a reset renumbers them, and the
/// alternate screen has its own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Numbering {
    epoch: u64,
    alternate: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Row {
    /// Where the row's text ends in its chunk.
    end: usize,
    /// The text continues on the next row.
    wrapped: bool,
    /// The last cell is unused: a wide character did not fit and went to the next row.
    gap: bool,
    starts_wide: bool,
}

/// Consecutive rows.
#[derive(Clone, Debug, Default)]
struct Chunk {
    first: u64,
    text: String,
    rows: Vec<Row>,
}

impl Chunk {
    fn end(&self) -> u64 {
        self.first
            .saturating_add(u64::try_from(self.rows.len()).unwrap_or(u64::MAX))
    }

    /// Rows `[from, to)` of `term`.
    fn copy(term: &Emulator, from: u64, to: u64) -> Self {
        let mut chunk = Self {
            first: from,
            ..Self::default()
        };
        for abs in from..to {
            chunk.push(term, abs);
        }
        chunk
    }

    fn push(&mut self, term: &Emulator, abs: u64) {
        let row = term.copy_row(abs, &mut self.text);
        self.rows.push(Row {
            end: self.text.len(),
            ..row
        });
    }

    fn row(&self, index: usize) -> Option<(&str, Row)> {
        let row = *self.rows.get(index)?;
        let start = match index.checked_sub(1) {
            Some(before) => self.rows.get(before)?.end,
            None => 0,
        };
        Some((self.text.get(start..row.end)?, row))
    }
}

impl Emulator {
    /// Appends a row's characters to `out`: one blank per empty cell, a wide character once,
    /// blanks at the end left out unless the row wraps. [`crate::Snapshot::cell`] texts read
    /// the same way give the same bytes.
    fn copy_row(&self, abs: u64, out: &mut String) -> Row {
        let screen = self.screen();
        let (_, cols) = self.size();
        let total = screen.rows_scrolled_total();
        let base = total.saturating_sub(u64::try_from(screen.scrollback_len()).unwrap_or(0));
        let live = abs
            .checked_sub(total)
            .and_then(|row| u16::try_from(row).ok());
        let index = usize::try_from(abs.saturating_sub(base)).unwrap_or(usize::MAX);
        let cell = |col| match live {
            Some(row) => screen.live_cell(row, col),
            None => screen.scrollback_cell(index, col),
        };
        let wrapped = match live {
            Some(row) => screen.live_row_wrapped(row),
            None => screen.scrollback_row_wrapped(index),
        };
        let start = out.len();
        let mut inked = start;
        for col in 0..cols {
            match cell(col) {
                Some(c) if c.is_wide_continuation() => {}
                Some(c) if !c.contents().is_empty() => {
                    out.push_str(c.contents());
                    if c.contents() != " " {
                        inked = out.len();
                    }
                }
                _ => out.push(' '),
            }
        }
        if !wrapped {
            out.truncate(inked);
        }
        let last = cell(cols.saturating_sub(1));
        Row {
            end: 0,
            wrapped,
            gap: last.is_none_or(|c| c.contents().is_empty() && !c.is_wide_continuation()),
            starts_wide: cell(0).is_some_and(vt100::Cell::is_wide),
        }
    }

    /// The numbering of the rows now.
    pub fn numbering(&self) -> Numbering {
        Numbering {
            epoch: self.epoch(),
            alternate: self.screen().alternate_screen(),
        }
    }
}

/// The text of a terminal at one moment. Cheap to clone.
#[derive(Clone, Debug, Default)]
pub struct TermText {
    chunks: Vec<Arc<Chunk>>,
    /// The first row to read; rows before it in the first chunk are gone.
    first: u64,
    numbering: Numbering,
    partial: bool,
}

/// One logical line: soft-wrapped rows joined.
pub struct Line<'a> {
    pub text: &'a str,
    /// `(start in text, row)` of every row, in order.
    rows: &'a [(usize, u64)],
}

impl Line<'_> {
    /// The row that byte `at` is in, and where in that row.
    pub fn place(&self, at: usize) -> (u64, usize) {
        let after = self.rows.partition_point(|(start, _)| *start <= at);
        match after.checked_sub(1).and_then(|i| self.rows.get(i)) {
            Some((start, row)) => (*row, at - start),
            None => (0, at),
        }
    }
}

impl TermText {
    pub fn numbering(&self) -> Numbering {
        self.numbering
    }

    /// The history holds older rows than were copied (a size cap).
    pub fn is_partial(&self) -> bool {
        self.partial
    }

    /// The first row and the row past the last.
    pub fn rows(&self) -> (u64, u64) {
        let end = self.chunks.last().map_or(self.first, |c| c.end());
        (self.first, end)
    }

    /// Every logical line, oldest first, until `each` breaks.
    pub fn lines(&self, mut each: impl FnMut(Line<'_>) -> ControlFlow<()>) {
        let mut text = String::new();
        let mut rows: Vec<(usize, u64)> = Vec::new();
        let mut gap = false;
        for chunk in &self.chunks {
            let skip = usize::try_from(self.first.saturating_sub(chunk.first)).unwrap_or(0);
            let mut abs = chunk.first.max(self.first);
            for index in skip..chunk.rows.len() {
                let Some((part, row)) = chunk.row(index) else {
                    continue;
                };
                if gap && row.starts_wide && text.ends_with(' ') {
                    text.pop();
                }
                rows.push((text.len(), abs));
                text.push_str(part);
                abs += 1;
                gap = row.wrapped && row.gap;
                if row.wrapped && text.len() < MAX_LINE {
                    continue;
                }
                let line = Line {
                    text: &text,
                    rows: &rows,
                };
                if each(line).is_break() {
                    return;
                }
                text.clear();
                rows.clear();
                gap = false;
            }
        }
        if !rows.is_empty() {
            let _ = each(Line {
                text: &text,
                rows: &rows,
            });
        }
    }
}

/// Keeps the history rows copied so far between searches.
#[derive(Debug, Default)]
pub struct TextCopy {
    /// Consecutive history rows, oldest first.
    history: VecDeque<Arc<Chunk>>,
    numbering: Numbering,
}

impl TextCopy {
    fn bytes(&self) -> usize {
        self.history.iter().map(|c| c.text.len()).sum()
    }

    /// Goes on copying for about `budget`; the text once all of it is here. New rows come
    /// first, then older ones.
    pub fn advance(&mut self, term: &Emulator, budget: Duration) -> Option<TermText> {
        self.advance_capped(term, budget, MAX_TEXT)
    }

    fn advance_capped(
        &mut self,
        term: &Emulator,
        budget: Duration,
        max_text: usize,
    ) -> Option<TermText> {
        let started = Instant::now();
        let screen = term.screen();
        let total = screen.rows_scrolled_total();
        let base = total.saturating_sub(u64::try_from(screen.scrollback_len()).unwrap_or(0));
        let numbering = term.numbering();
        let end = |h: &VecDeque<Arc<Chunk>>| h.back().map(|c| c.end());
        if numbering != self.numbering || end(&self.history).is_some_and(|e| e > total || e < base)
        {
            self.history.clear();
            self.numbering = numbering;
        }
        while self.history.front().is_some_and(|c| c.end() <= base) {
            self.history.pop_front();
        }
        while let Some(from) = end(&self.history).filter(|e| *e < total) {
            match self.history.back_mut() {
                Some(last) if last.end() - last.first < CHUNK_ROWS => {
                    let last = Arc::make_mut(last);
                    let room = CHUNK_ROWS - (last.end() - last.first);
                    for abs in from..total.min(from.saturating_add(room)) {
                        last.push(term, abs);
                    }
                }
                _ => {
                    let to = total.min(from.saturating_add(CHUNK_ROWS));
                    self.history
                        .push_back(Arc::new(Chunk::copy(term, from, to)));
                }
            }
            // Looked at after the copy, so every call gets further.
            if started.elapsed() > budget {
                return None;
            }
        }
        let mut bytes = self.bytes();
        let mut partial = false;
        loop {
            let to = self.history.front().map_or(total, |c| c.first);
            if to <= base {
                break;
            }
            if bytes >= max_text {
                partial = true;
                break;
            }
            let from = to.saturating_sub(CHUNK_ROWS).max(base);
            let chunk = Chunk::copy(term, from, to);
            bytes += chunk.text.len();
            self.history.push_front(Arc::new(chunk));
            if started.elapsed() > budget {
                return None;
            }
        }
        // Text added at the end pushes the oldest out.
        while bytes > max_text.saturating_mul(2) && self.history.len() > 1 {
            if let Some(gone) = self.history.pop_front() {
                bytes = bytes.saturating_sub(gone.text.len());
                partial = true;
            }
        }
        let (rows, _) = term.size();
        let live = Chunk::copy(term, total, total.saturating_add(u64::from(rows)));
        let first = self.history.front().map_or(total, |c| c.first.max(base));
        Some(TermText {
            chunks: self
                .history
                .iter()
                .cloned()
                .chain([Arc::new(live)])
                .collect(),
            first,
            numbering,
            partial,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LONG: Duration = Duration::from_secs(60);

    fn lines(text: &TermText) -> Vec<(u64, String)> {
        let mut out = Vec::new();
        text.lines(|l| {
            out.push((l.place(0).0, l.text.to_string()));
            ControlFlow::Continue(())
        });
        out
    }

    fn fresh(e: &Emulator) -> Vec<(u64, String)> {
        lines(&TextCopy::default().advance(e, LONG).expect("copied"))
    }

    #[test]
    fn wrapped_rows_join_and_places_point_at_rows() {
        let mut e = Emulator::new(4, 30);
        e.feed("0123456789abcdef\r\nnext\r\n一二三四x猫".as_bytes());
        e.resize(4, 10);
        let text = TextCopy::default().advance(&e, LONG).expect("copied");
        let mut seen = Vec::new();
        text.lines(|l| {
            seen.push((l.text.to_string(), l.place(12)));
            ControlFlow::Continue(())
        });
        assert_eq!(seen[0], ("0123456789abcdef".into(), (1, 2)));
        assert_eq!(seen[1].0, "next");
        // The cell left empty before the wide character is no blank in the line.
        assert_eq!(seen[2].0, "一二三四x猫");
    }

    #[test]
    fn copying_on_gives_the_same_text_as_copying_afresh() {
        let mut e = Emulator::with_scrollback(5, 20, 5_000);
        let mut copy = TextCopy::default();
        let mut n = 0;
        for step in [3, 300, 1, 700, 5_000, 2, 9_000, 40] {
            let mut out = String::new();
            for _ in 0..step {
                n += 1;
                out.push_str(&format!("line {n} is wider than the screen\r\n"));
            }
            e.feed(out.as_bytes());
            let got = lines(&copy.advance(&e, LONG).expect("copied"));
            assert_eq!(got, fresh(&e), "after {n} lines");
        }
        e.resize(5, 33);
        assert_eq!(lines(&copy.advance(&e, LONG).expect("copied")), fresh(&e));
        e.clear_scrollback();
        assert_eq!(lines(&copy.advance(&e, LONG).expect("copied")), fresh(&e));
        e.feed(b"\x1b[?1049hfull screen");
        let full = copy.advance(&e, LONG).expect("copied");
        assert_eq!(lines(&full)[0].1, "full screen");
        e.feed(b"\x1b[?1049l");
        assert_eq!(lines(&copy.advance(&e, LONG).expect("copied")), fresh(&e));
        let before = e.numbering();
        e.feed(b"\x1bcagain");
        assert_ne!(e.numbering(), before);
        assert_eq!(lines(&copy.advance(&e, LONG).expect("copied")), fresh(&e));
    }

    #[test]
    fn a_long_history_is_copied_in_slices_and_capped() {
        let mut e = Emulator::with_scrollback(5, 20, 20_000);
        e.feed("some text\r\n".repeat(10_000).as_bytes());
        let mut copy = TextCopy::default();
        let mut slices = 0;
        let text = loop {
            slices += 1;
            if let Some(text) = copy.advance(&e, Duration::ZERO) {
                break text;
            }
        };
        assert!(slices > 10, "{slices}");
        assert_eq!(lines(&text), fresh(&e));
        assert!(!text.is_partial());
        let mut small = TextCopy::default();
        let part = small.advance_capped(&e, LONG, 9_000).expect("copied");
        assert!(part.is_partial());
        let (first, end) = part.rows();
        assert_eq!(end, e.rows_scrolled_total() + 5);
        assert!(end - first < 2_000, "the newest rows are kept");
    }
}
