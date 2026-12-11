//! Text for assistive technology: stable row numbers, reading finished rows, sanitising.
//!
//! A row's *absolute* number is the count of rows that ever scrolled off the top of the
//! normal screen plus its row on the screen, so it stays valid while output scrolls and
//! the history evicts old rows. Everything here is read-only and bounded: terminal output
//! is untrusted.

use crate::emulator::Emulator;

/// Most rows one [`Emulator::read_rows`] call looks at; the rest count as unread.
pub const MAX_SCAN_ROWS: u64 = 20_000;
/// Most rows a logical line is followed back through soft wraps.
const MAX_WRAP_WALK: u64 = 256;

/// One row of text with its soft-wrap flag.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowText {
    /// Absolute row number.
    pub abs: u64,
    /// The row's characters; trailing blanks trimmed unless the row soft-wraps.
    pub text: String,
    /// The text continues on the next row (a soft wrap, not a line end).
    pub wrapped: bool,
}

/// Rows read from an absolute range.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RowRead {
    pub rows: Vec<RowText>,
    /// Rows at the start of the range that the history had already dropped.
    pub evicted: u64,
    /// Rows at the end of the range left unread because the text cap or the scan cap was hit.
    pub unread: u64,
}

/// Whether `c` must never reach assistive technology: controls (C0, DEL, C1), bidirectional
/// overrides, embeddings, isolates and marks, and line/paragraph separators.
fn is_hostile(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{200E}' | '\u{200F}' | '\u{061C}' | '\u{2028}' | '\u{2029}'
                | '\u{202A}'..='\u{202E}'
                | '\u{2066}'..='\u{2069}'
        )
}

/// Drop the characters [`is_hostile`] names. Escape sequences are already consumed by the
/// parser; this is the last line of defence for what reaches the accessibility tree.
pub fn sanitize(text: &str) -> String {
    text.chars().filter(|c| !is_hostile(*c)).collect()
}

/// Join rows into logical lines: soft-wrapped rows continue the same line, a hard end
/// starts a new one. Lines are sanitised; blank lines are dropped.
pub fn join_rows(rows: &[RowText]) -> Vec<String> {
    let mut lines = Vec::new();
    let mut current = String::new();
    for row in rows {
        current.push_str(&row.text);
        if !row.wrapped {
            let line = sanitize(current.trim_end());
            if !line.trim().is_empty() {
                lines.push(line);
            }
            current.clear();
        }
    }
    let line = sanitize(current.trim_end());
    if !line.trim().is_empty() {
        lines.push(line);
    }
    lines
}

impl Emulator {
    /// Rows that scrolled off the top of the normal screen since the start.
    pub fn rows_scrolled_total(&self) -> u64 {
        self.screen().rows_scrolled_total()
    }

    /// The cursor's absolute row; `None` on the alternate screen.
    pub fn cursor_abs_row(&self) -> Option<u64> {
        let screen = self.screen();
        if screen.alternate_screen() {
            return None;
        }
        Some(
            screen
                .rows_scrolled_total()
                .saturating_add(u64::from(screen.cursor_position().0)),
        )
    }

    /// One row's text by absolute number; `None` when evicted or beyond the screen.
    pub fn row_text(&self, abs: u64) -> Option<RowText> {
        let screen = self.screen();
        let (rows, cols) = self.size();
        let total = screen.rows_scrolled_total();
        let base = total.saturating_sub(u64::try_from(screen.scrollback_len()).ok()?);
        let history = abs >= base && abs < total;
        let live_row = if history {
            None
        } else if abs >= total && abs - total < u64::from(rows) {
            Some(u16::try_from(abs - total).ok()?)
        } else {
            return None;
        };
        let index = usize::try_from(abs.saturating_sub(base)).ok()?;
        let mut text = String::new();
        for col in 0..cols {
            let cell = match live_row {
                Some(row) => screen.live_cell(row, col),
                None => screen.scrollback_cell(index, col),
            };
            let Some(cell) = cell else {
                text.push(' ');
                continue;
            };
            if cell.is_wide_continuation() {
                continue;
            }
            if cell.contents().is_empty() {
                text.push(' ');
            } else {
                text.push_str(cell.contents());
            }
        }
        let wrapped = match live_row {
            Some(row) => screen.live_row_wrapped(row),
            None => screen.scrollback_row_wrapped(index),
        };
        if !wrapped {
            text.truncate(text.trim_end().len());
        }
        Some(RowText { abs, text, wrapped })
    }

    /// The absolute row where the logical line containing `abs` starts (walks back through
    /// soft wraps, bounded).
    pub fn line_start(&self, abs: u64) -> u64 {
        let mut start = abs;
        for _ in 0..MAX_WRAP_WALK {
            match start.checked_sub(1).and_then(|prev| self.row_text(prev)) {
                Some(prev) if prev.wrapped => start = prev.abs,
                _ => break,
            }
        }
        start
    }

    /// Read absolute rows `[from, to)` until `max_chars` characters were collected; rows the
    /// history dropped and rows left over are reported as counts.
    pub fn read_rows(&self, from: u64, to: u64, max_chars: usize) -> RowRead {
        let mut read = RowRead::default();
        if to <= from {
            return read;
        }
        let screen = self.screen();
        let total = screen.rows_scrolled_total();
        let base = total.saturating_sub(u64::try_from(screen.scrollback_len()).unwrap_or(0));
        let first = from.max(base);
        read.evicted = first.min(to).saturating_sub(from);
        let mut chars = 0usize;
        let mut abs = first;
        let limit = to.min(first.saturating_add(MAX_SCAN_ROWS));
        while abs < limit {
            if chars >= max_chars {
                break;
            }
            if let Some(row) = self.row_text(abs) {
                chars = chars.saturating_add(row.text.chars().count());
                read.rows.push(row);
            }
            abs += 1;
        }
        read.unread = to.saturating_sub(abs.max(first));
        read
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn fed(rows: u16, cols: u16, text: &str) -> Emulator {
        let mut e = Emulator::new(rows, cols);
        e.feed(text.as_bytes());
        e
    }

    fn lines(n: usize) -> String {
        (1..=n).map(|i| format!("line {i}\r\n")).collect()
    }

    #[test]
    fn the_counter_counts_rows_that_scrolled_off_with_and_without_history() {
        // 5 rows, 12 lines + the cursor row: 8 rows scrolled off.
        let e = fed(5, 20, &lines(12));
        assert_eq!(e.rows_scrolled_total(), 8);
        assert_eq!(e.cursor_abs_row(), Some(8 + 4));
        // History far smaller than what scrolled: the counter still counts evicted rows.
        let mut e = Emulator::with_scrollback(5, 20, 5_000);
        e.feed(lines(6_000).as_bytes());
        assert_eq!(e.rows_scrolled_total(), 6_000 - 4);
        let (_, kept) = e.scroll_extent();
        assert_eq!(kept, 5_000);
        let read = e.read_rows(0, 100, 10_000);
        assert_eq!(read.evicted, 100);
        assert!(read.rows.is_empty());
    }

    #[test]
    fn the_alternate_screen_has_no_absolute_cursor_and_does_not_count() {
        let mut e = fed(5, 20, &lines(8));
        let before = e.rows_scrolled_total();
        e.feed(b"\x1b[?1049h");
        e.feed(lines(30).as_bytes());
        assert_eq!(e.cursor_abs_row(), None);
        e.feed(b"\x1b[?1049l");
        assert_eq!(e.rows_scrolled_total(), before);
        assert!(e.cursor_abs_row().is_some());
    }

    #[test]
    fn a_taller_screen_pulls_history_back_and_numbers_stay_put() {
        let mut e = fed(5, 20, &lines(12));
        let abs_of_last = e.cursor_abs_row().map(|r| r - 1);
        let text = abs_of_last.and_then(|r| e.row_text(r)).map(|r| r.text);
        assert_eq!(text.as_deref(), Some("line 12"));
        e.resize(8, 20);
        let again = abs_of_last.and_then(|r| e.row_text(r)).map(|r| r.text);
        assert_eq!(again.as_deref(), Some("line 12"));
    }

    #[test]
    fn clearing_the_history_keeps_the_counter_and_reports_rows_as_evicted() {
        let mut e = fed(5, 20, &lines(12));
        let total = e.rows_scrolled_total();
        e.clear_scrollback();
        assert_eq!(e.rows_scrolled_total(), total);
        let read = e.read_rows(0, total, 1_000);
        assert_eq!(read.evicted, total);
        assert!(read.rows.is_empty());
    }

    #[test]
    fn reflow_keeps_the_evicted_count_and_rows_stay_readable() {
        let mut e = fed(5, 40, &lines(30));
        e.resize(5, 20);
        let total = e.rows_scrolled_total();
        let (_, kept) = e.scroll_extent();
        let read = e.read_rows(total.saturating_sub(kept as u64), total, 100_000);
        assert_eq!(read.evicted, 0);
        assert_eq!(read.rows.len(), kept);
        assert!(read.rows.iter().all(|r| r.text.starts_with("line")));
    }

    #[test]
    fn reading_follows_scrolling_the_view_back_and_matches_text_between() {
        let mut e = fed(5, 30, &lines(12));
        let total = e.rows_scrolled_total();
        e.scroll(3);
        let read = e.read_rows(total.saturating_sub(2), total + 3, 1_000);
        let joined = join_rows(&read.rows).join("\n");
        // Same range through the selection reader (buffer rows = history + screen).
        let (_, history) = e.scroll_extent();
        let a = (history - 2, 0);
        let b = (history + 2, 29);
        let selected = e.text_between(a, b);
        assert_eq!(joined, selected);
        assert_eq!(e.scroll_extent().0, 3, "the view stays scrolled");
    }

    #[test]
    fn soft_wrapped_rows_join_and_wide_characters_count_once() {
        let e = fed(4, 10, "0123456789ABCDE\r\n你好\r\n");
        let total = e.rows_scrolled_total();
        let read = e.read_rows(total, total + 4, 1_000);
        let joined = join_rows(&read.rows);
        assert_eq!(joined, vec!["0123456789ABCDE", "你好"]);
        let wide = read.rows.iter().find(|r| r.text == "你好");
        assert!(wide.is_some_and(|r| r.text.chars().count() == 2));
        assert_eq!(e.line_start(total + 1), total);
    }

    #[test]
    fn the_text_cap_leaves_the_rest_unread() {
        let e = fed(5, 20, &lines(40));
        let total = e.rows_scrolled_total();
        let read = e.read_rows(total.saturating_sub(30), total, 20);
        assert!(read.rows.len() < 30);
        assert_eq!(
            read.rows.len() as u64 + read.unread + read.evicted,
            30,
            "every row is read, unread or evicted"
        );
    }

    #[test]
    fn sanitize_drops_controls_and_bidi_characters() {
        let hostile = "a\u{0}b\u{7}c\u{1b}d\u{85}e\u{202E}f\u{2066}g\u{200F}h\u{2028}i\n j\tk";
        assert_eq!(sanitize(hostile), "abcdefghi jk");
        assert_eq!(sanitize("plain ünïcödé 你好"), "plain ünïcödé 你好");
    }

    proptest! {
        #[test]
        fn arbitrary_output_never_panics_and_reads_stay_clean(bytes in proptest::collection::vec(any::<u8>(), 0..4_000)) {
            let mut e = Emulator::new(6, 30);
            e.feed(&bytes);
            e.resize(4, 17);
            let total = e.rows_scrolled_total();
            let read = e.read_rows(0, total + 10, 500);
            prop_assert!(read.rows.len() as u64 + read.unread + read.evicted <= total + 10);
            for line in join_rows(&read.rows) {
                prop_assert!(!line.chars().any(is_hostile));
            }
        }

        #[test]
        fn sanitized_text_has_no_hostile_character(text in ".{0,300}") {
            prop_assert!(!sanitize(&text).chars().any(is_hostile));
        }
    }
}
