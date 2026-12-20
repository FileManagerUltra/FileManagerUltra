//! The terminal pane for assistive technology: the terminal node, one text run per visible
//! row (so a screen reader can read and review by character, word and line), the caret and
//! selection, and the live region that speaks new output.
//!
//! Everything here is built only while a screen reader is connected (egui builds the tree
//! on demand). Cell text is untrusted program output: it is sanitised before it enters a
//! node, and only the run values and the live region ever carry it; the node's role and name
//! are the app's own.

use egui::accesskit::{self, Live, Role, TextDirection, TextPosition, TextSelection};
use egui::{Id, Rect, Ui, UiBuilder};
use fm_engine::Session;
use fm_layout::PaneId;
use fm_term::{Snapshot, sanitize};

/// AccessKit's `word_starts` holds `u8` indices, so a run holds at most this many characters.
const MAX_RUN_CHARS: usize = 255;

/// Where the grid sits on screen: the same numbers the painter uses.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Geometry {
    pub rect: Rect,
    pub left: f32,
    pub top: f32,
    pub cw: f32,
    pub ch: f32,
}

/// One character of a row as the tree sees it: a cell's text (a wide character is one).
#[derive(Clone, Debug, PartialEq, Eq)]
struct Ch {
    text: String,
    col: u16,
    cells: u16,
    newline: bool,
}

/// The pieces of one row: at most [`MAX_RUN_CHARS`] characters each.
#[derive(Clone, Debug, Default, PartialEq)]
struct RunData {
    value: String,
    lengths: Vec<u8>,
    /// Cells from the run's first character.
    positions: Vec<u16>,
    widths: Vec<u16>,
    word_starts: Vec<u8>,
    first_col: u16,
    end_col: u16,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct RowRuns {
    chars: Vec<Ch>,
    runs: Vec<RunData>,
}

impl RowRuns {
    /// Index of the character at or after column `col`: the caret before the cell.
    fn index_at(&self, col: u16) -> usize {
        self.chars
            .iter()
            .filter(|c| !c.newline && c.col < col)
            .count()
    }

    /// Index just past the character covering column `col`: the end of a selection.
    fn index_after(&self, col: u16) -> usize {
        self.chars
            .iter()
            .filter(|c| !c.newline && c.col <= col)
            .count()
    }
}

fn is_word(ch: &Ch) -> bool {
    ch.text
        .chars()
        .next()
        .is_some_and(|c| c.is_alphanumeric() || c == '_')
}

/// A row's characters: blanks trimmed at a hard line end (but kept up to the cursor), and a
/// `\n` after a hard line end. Soft-wrapped rows continue the line and have neither.
fn row_chars(snap: &Snapshot, row: u16, cursor_col: Option<u16>) -> Vec<Ch> {
    let mut chars = Vec::new();
    for col in 0..snap.cols {
        let Some(cell) = snap.cell(row, col) else {
            break;
        };
        if cell.wide_continuation {
            continue;
        }
        let clean = sanitize(&cell.text);
        chars.push(Ch {
            text: if clean.is_empty() {
                " ".to_string()
            } else {
                clean
            },
            col,
            cells: if cell.wide { 2 } else { 1 },
            newline: false,
        });
    }
    if snap.row_wraps(row) {
        return chars;
    }
    while chars
        .last()
        .is_some_and(|c| c.text.trim().is_empty() && cursor_col.is_none_or(|k| c.col >= k))
    {
        chars.pop();
    }
    let end = chars.last().map_or(0, |c| c.col + c.cells);
    chars.push(Ch {
        text: "\n".to_string(),
        col: end,
        cells: 0,
        newline: true,
    });
    chars
}

/// The text runs of every visible row. `prev_word` carries word membership across soft wraps
/// so a word split by the wrap is one word.
fn build_rows(snap: &Snapshot) -> Vec<RowRuns> {
    let cursor = snap.cursor;
    let mut prev_word = true;
    let mut rows = Vec::with_capacity(usize::from(snap.rows));
    for row in 0..snap.rows {
        let cursor_col = cursor.filter(|(r, _)| *r == row).map(|(_, c)| c);
        let chars = row_chars(snap, row, cursor_col);
        let continues = row > 0 && snap.row_wraps(row - 1);
        let mut in_word = if continues { prev_word } else { true };
        let mut runs = Vec::new();
        for piece in chars.chunks(MAX_RUN_CHARS) {
            let first_col = piece.first().map_or(0, |c| c.col);
            let mut run = RunData {
                first_col,
                end_col: piece.last().map_or(first_col, |c| c.col + c.cells),
                ..RunData::default()
            };
            for (i, ch) in piece.iter().enumerate() {
                let word = is_word(ch);
                if word && !in_word {
                    run.word_starts.push(u8::try_from(i).unwrap_or(u8::MAX));
                }
                in_word = word || (ch.newline && in_word);
                run.value.push_str(&ch.text);
                run.lengths
                    .push(u8::try_from(ch.text.len()).unwrap_or(u8::MAX));
                run.positions.push(ch.col - first_col);
                run.widths.push(ch.cells);
            }
            runs.push(run);
        }
        prev_word = chars.last().is_some_and(|c| !c.newline && is_word(c));
        rows.push(RowRuns { chars, runs });
    }
    rows
}

/// Node ids of a row's runs, in order.
type RunIds = Vec<Vec<Id>>;

/// The tree position of character `index` of `row`: a position on a chunk boundary belongs
/// to the end of the earlier chunk.
fn position(ids: &RunIds, rows: &[RowRuns], row: u16, index: usize) -> Option<TextPosition> {
    let total = rows.get(usize::from(row))?.chars.len();
    if total == 0 {
        return None;
    }
    let index = index.min(total);
    let chunk = if index > 0 && index % MAX_RUN_CHARS == 0 {
        index / MAX_RUN_CHARS - 1
    } else {
        index / MAX_RUN_CHARS
    };
    let node = ids.get(usize::from(row))?.get(chunk)?;
    Some(TextPosition {
        node: node.accesskit_id(),
        character_index: index - chunk * MAX_RUN_CHARS,
    })
}

/// The selected cells that lie in the view, as `(row, index)` for its two ends, the end past
/// the last selected character. A selection reaching beyond the view is clamped to it.
fn selection_ends(
    snap: &Snapshot,
    rows: &[RowRuns],
    sel: ((usize, u16), (usize, u16)),
) -> Option<((u16, usize), (u16, usize))> {
    let (a, b) = if sel.0 <= sel.1 {
        (sel.0, sel.1)
    } else {
        (sel.1, sel.0)
    };
    let base = snap.scrollback_len.saturating_sub(snap.scrollback_offset);
    let last = usize::from(snap.rows).checked_sub(1)?;
    let (base, last_row) = (i64::try_from(base).ok()?, i64::try_from(last).ok()?);
    let start = i64::try_from(a.0).ok()? - base;
    let end = i64::try_from(b.0).ok()? - base;
    if end < 0 || start > last_row {
        return None;
    }
    let (start_row, start_col) = if start < 0 {
        (0, 0)
    } else {
        (u16::try_from(start).ok()?, a.1)
    };
    let (end_row, end_col) = if end > last_row {
        (u16::try_from(last).ok()?, snap.cols.saturating_sub(1))
    } else {
        (u16::try_from(end).ok()?, b.1)
    };
    let from = rows.get(usize::from(start_row))?.index_at(start_col);
    let to = rows.get(usize::from(end_row))?.index_after(end_col);
    Some(((start_row, from), (end_row, to)))
}

fn rect_of(g: &Geometry, row: u16, first_col: u16, end_col: u16) -> accesskit::Rect {
    let x0 = g.left + f32::from(first_col) * g.cw;
    let x1 = (g.left + f32::from(end_col) * g.cw).max(x0 + g.cw);
    let y0 = g.top + f32::from(row) * g.ch;
    accesskit::Rect {
        x0: x0.into(),
        y0: y0.into(),
        x1: x1.into(),
        y1: (y0 + g.ch).into(),
    }
}

/// A child of the terminal's node (egui gives a node the parent of the `Ui` it is made in).
fn child(
    ui: &mut Ui,
    parent: Id,
    salt: impl std::hash::Hash + std::fmt::Debug,
    at: egui::Pos2,
) -> Id {
    ui.new_child(
        UiBuilder::new()
            .id_salt(salt)
            .max_rect(Rect::from_min_size(at, egui::Vec2::ZERO))
            .accessibility_parent(parent),
    )
    .unique_id()
}

/// Expose the terminal in `pane`: its node, text, caret, selection and live region. `id` is
/// the terminal's interact id. Always drains the pane's pending announcement, so one that
/// nobody can hear is dropped instead of piling up.
pub(crate) fn expose(
    ui: &mut Ui,
    s: &mut Session,
    pane: PaneId,
    id: Id,
    g: &Geometry,
    snap: &Snapshot,
    focused: bool,
) {
    let ctx = ui.ctx().clone();
    let fresh = s.take_announcement(pane);
    if ctx.accesskit_node_builder(id, |_| ()).is_none() {
        return;
    }
    let rect = g.rect;
    let label = match s.pane_dir(pane) {
        Some(dir) => format!("Terminal, {dir}"),
        None => "Terminal".to_string(),
    };
    let rows = build_rows(snap);
    let mut ids: RunIds = Vec::with_capacity(rows.len());
    for (row, row_runs) in (0u16..).zip(&rows) {
        let mut row_ids = Vec::with_capacity(row_runs.runs.len());
        for (chunk, run) in row_runs.runs.iter().enumerate() {
            let run_id = child(ui, id, (row, chunk), rect.min);
            row_ids.push(run_id);
            ctx.accesskit_node_builder(run_id, |node| {
                node.set_role(Role::TextRun);
                node.set_text_direction(TextDirection::LeftToRight);
                node.set_bounds(rect_of(g, row, run.first_col, run.end_col));
                node.set_value(run.value.clone());
                node.set_character_lengths(run.lengths.clone());
                node.set_character_positions(
                    run.positions
                        .iter()
                        .map(|&p| f32::from(p) * g.cw)
                        .collect::<Vec<_>>(),
                );
                node.set_character_widths(
                    run.widths
                        .iter()
                        .map(|&w| f32::from(w) * g.cw)
                        .collect::<Vec<_>>(),
                );
                node.set_word_starts(run.word_starts.clone());
            });
        }
        ids.push(row_ids);
    }
    // Neighbouring chunks of a row are one line to the screen reader.
    for row_ids in &ids {
        for (chunk, run_id) in row_ids.iter().enumerate() {
            let prev = chunk.checked_sub(1).and_then(|i| row_ids.get(i));
            let next = row_ids.get(chunk + 1);
            ctx.accesskit_node_builder(*run_id, |node| {
                if let Some(prev) = prev {
                    node.set_previous_on_line(prev.accesskit_id());
                }
                if let Some(next) = next {
                    node.set_next_on_line(next.accesskit_id());
                }
            });
        }
    }
    let selection = s
        .terminal_selection
        .filter(|sel| sel.pane == pane)
        .and_then(|sel| selection_ends(snap, &rows, (sel.anchor, sel.head)));
    let caret = snap.cursor.and_then(|(row, col)| {
        let index = rows.get(usize::from(row))?.index_at(col);
        position(&ids, &rows, row, index)
    });
    let text_selection = match selection {
        Some(((r0, i0), (r1, i1))) => position(&ids, &rows, r0, i0)
            .zip(position(&ids, &rows, r1, i1))
            .map(|(anchor, focus)| TextSelection { anchor, focus }),
        None => caret.map(|at| TextSelection {
            anchor: at,
            focus: at,
        }),
    };
    ctx.accesskit_node_builder(id, |node| {
        node.set_role(Role::Terminal);
        node.set_label(label);
        node.set_bounds(accesskit::Rect {
            x0: rect.min.x.into(),
            y0: rect.min.y.into(),
            x1: rect.max.x.into(),
            y1: rect.max.y.into(),
        });
        if let Some(selection) = text_selection {
            node.set_text_selection(selection);
        }
    });
    live_regions(ui, id, rect, focused.then_some(fresh).flatten());
    if s.announcement_due_soon() {
        ctx.request_repaint_after(std::time::Duration::from_millis(160));
    }
}

/// The live regions: two status children taking turns. A new announcement goes into the one
/// not used last time and the other is emptied, so every announcement is a change from empty
/// (the same text can be announced twice in a row) and the text stays until the next one.
/// It must stay: Narrator and NVDA read the region's name after the change event arrives,
/// so a text shown for a single frame is gone before they look (Orca gets it in the event).
fn live_regions(ui: &mut Ui, id: Id, rect: Rect, text: Option<String>) {
    let key = id.with("live-texts");
    let (mut texts, mut last) = ui
        .ctx()
        .data(|d| d.get_temp::<([String; 2], usize)>(key))
        .unwrap_or_default();
    if let Some(text) = text {
        let next = 1 - last.min(1);
        if let Some(old) = texts.get_mut(last.min(1)) {
            old.clear();
        }
        if let Some(slot) = texts.get_mut(next) {
            *slot = text;
        }
        last = next;
        ui.ctx().request_repaint();
    }
    for (n, text) in texts.iter().enumerate() {
        let live = child(ui, id, ("live", n), rect.min);
        ui.ctx().accesskit_node_builder(live, |node| {
            node.set_role(Role::Status);
            node.set_live(Live::Polite);
            node.set_label(text.as_str());
            node.set_bounds(accesskit::Rect {
                x0: rect.min.x.into(),
                y0: rect.min.y.into(),
                x1: (rect.min.x + 1.0).into(),
                y1: (rect.min.y + 1.0).into(),
            });
        });
    }
    ui.ctx().data_mut(|d| d.insert_temp(key, (texts, last)));
}

#[cfg(test)]
mod tests {
    use super::*;
    use fm_term::Emulator;

    fn snap(rows: u16, cols: u16, feed: &str) -> Snapshot {
        let mut e = Emulator::new(rows, cols);
        e.feed(feed.as_bytes());
        e.snapshot()
    }

    fn value(row: &RowRuns) -> String {
        row.runs.iter().map(|r| r.value.as_str()).collect()
    }

    #[test]
    fn hard_ends_trim_blanks_and_end_with_a_line_break() {
        let s = snap(3, 20, "ls  \r\nfoo");
        let rows = build_rows(&s);
        assert_eq!(value(&rows[0]), "ls\n");
        assert_eq!(value(&rows[1]), "foo\n");
        assert_eq!(value(&rows[2]), "\n");
    }

    #[test]
    fn blanks_are_kept_up_to_the_cursor() {
        let s = snap(2, 20, "$ ");
        let rows = build_rows(&s);
        assert_eq!(value(&rows[0]), "$ \n");
        assert_eq!(rows[0].index_at(2), 2);
    }

    #[test]
    fn soft_wrapped_rows_continue_the_line() {
        let s = snap(3, 5, "abcdefgh");
        let rows = build_rows(&s);
        assert_eq!(value(&rows[0]), "abcde");
        assert_eq!(value(&rows[1]), "fgh\n");
    }

    #[test]
    fn a_word_split_by_a_wrap_starts_only_once() {
        let s = snap(3, 5, "ab cdefgh ij");
        let rows = build_rows(&s);
        let starts = |r: &RowRuns| {
            r.runs
                .iter()
                .flat_map(|x| x.word_starts.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(starts(&rows[0]), vec![3]);
        assert!(starts(&rows[1]).is_empty(), "{:?}", starts(&rows[1]));
    }

    #[test]
    fn wide_characters_are_one_character_two_cells_wide() {
        let s = snap(2, 10, "a世b");
        let rows = build_rows(&s);
        let run = &rows[0].runs[0];
        assert_eq!(run.value, "a世b\n");
        assert_eq!(run.lengths, vec![1, 3, 1, 1]);
        assert_eq!(run.positions, vec![0, 1, 3, 4]);
        assert_eq!(run.widths, vec![1, 2, 1, 0]);
    }

    #[test]
    fn hostile_cell_text_never_reaches_a_run() {
        let s = snap(2, 30, "a\u{202E}b\u{2066}c\u{200F}d");
        let rows = build_rows(&s);
        for run in rows.iter().flat_map(|r| &r.runs) {
            assert!(
                !run.value.contains(['\u{202E}', '\u{2066}', '\u{200F}']),
                "{:?}",
                run.value
            );
            assert_eq!(
                run.lengths.iter().map(|&l| usize::from(l)).sum::<usize>(),
                run.value.len()
            );
        }
    }

    #[test]
    fn long_rows_split_into_runs_a_word_start_can_index() {
        let s = snap(2, 600, &"x ".repeat(280));
        let rows = build_rows(&s);
        assert!(rows[0].runs.len() >= 3);
        for run in &rows[0].runs {
            assert!(run.lengths.len() <= MAX_RUN_CHARS);
            assert_eq!(run.lengths.len(), run.positions.len());
        }
        let id = |i: usize| Id::NULL.with(i);
        let ids: RunIds = rows
            .iter()
            .enumerate()
            .map(|(r, row)| (0..row.runs.len()).map(|c| id(r * 100 + c)).collect())
            .collect();
        let at = |i| position(&ids, &rows, 0, i).expect("position");
        assert_eq!(at(255).node, id(0).accesskit_id());
        assert_eq!(at(255).character_index, 255);
        assert_eq!(at(256).node, id(1).accesskit_id());
        assert_eq!(at(256).character_index, 1);
    }

    #[test]
    fn a_selection_is_clamped_to_the_view() {
        let s = snap(3, 10, "one\r\ntwo\r\nthree");
        let rows = build_rows(&s);
        // Rows are the buffer's rows (no history here); a selection ending below the view
        // ends at the last row, one starting above it at the first.
        let ends = selection_ends(&s, &rows, ((1, 1), (1, 2))).expect("ends");
        assert_eq!(ends, ((1, 1), (1, 3)));
        let ends = selection_ends(&s, &rows, ((2, 4), (9, 0))).expect("ends");
        assert_eq!(ends.0, (2, 4));
        assert_eq!(ends.1.0, 2);
        assert!(selection_ends(&s, &rows, ((7, 0), (8, 0))).is_none());
    }
}
