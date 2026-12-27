//! Find in a terminal pane: the shared Find bar above the grid, the matches in the grid and
//! the overview strip beside it. Searching and scrolling are `fm_engine::term_find_cmds`.

use egui::{Id, Key, Modifiers, Rect, Ui, vec2};
use fm_engine::Session;
use fm_engine::term_find_cmds::Hit;
use fm_layout::PaneId;
use fm_term::Snapshot;
use serde_json::json;

use crate::overview_strip::{self, GAP, Marks, View, WIDTH};
use crate::theme::Tokens;
use crate::{find_bar, terminal_scroll};

const TIP: &str =
    "Where the matches are in the terminal\u{2019}s history. Click or drag to go there";

fn query_id(pane: PaneId) -> Id {
    Id::NULL.with(("terminal-find-query", pane))
}

fn strip_id(pane: PaneId) -> Id {
    Id::NULL.with(("terminal-find-strip", pane))
}

/// The Find bar, when it is open. The grid gets the room that is left, less the strip's
/// width; that stays the same while Find is open, so typing a query never resizes the shell.
///
/// Escape closes it whenever this pane is `focused`, also when the shell has the keyboard; the
/// step keys are the bar's only while its field has it.
pub(crate) fn bar(ui: &mut Ui, s: &mut Session, pane: PaneId, tokens: &Tokens, focused: bool) {
    fm_engine::term_find_cmds::prepare(s, pane);
    let Some(state) = s.terminal_find(pane) else {
        return;
    };
    let find = state.find();
    let mut options = find.options.clone();
    let (total, more) = (find.total(), state.is_partial());
    let word = find.current_word().to_owned();
    let status = if let Some(error) = &find.error {
        egui::RichText::new(error).color(tokens.error)
    } else if options.query.is_empty() {
        tokens.muted("")
    } else if find.matches.is_none() {
        tokens.muted("Searching\u{2026}")
    } else if total == 0 {
        find_bar::none(tokens)
    } else {
        find_bar::count(tokens, Some(find.current_index()), total, more)
    };
    if state.is_copying() {
        ui.ctx().request_repaint();
    } else if find.busy {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(30));
    } else if let Some(wait) = state.refresh_in() {
        ui.ctx().request_repaint_after(wait);
    }
    let id = query_id(pane);
    let focus_id = id.with("focus");
    let had_keyboard = id.with("had-keyboard");
    let asked = find.focus;
    let focus = ui.data(|d| d.get_temp::<u64>(focus_id)) != Some(asked);
    ui.data_mut(|d| d.insert_temp(focus_id, asked));

    let mut actions: Vec<(&str, serde_json::Value)> = Vec::new();
    // egui takes the keyboard from a field on Escape before this runs; the key still belongs
    // to the bar then, not to the shell.
    let typing = ui.data(|d| d.get_temp::<bool>(had_keyboard)) == Some(true);
    if !crate::dialog_style::dialog_open(ui.ctx()) && !ui.any_popup_open() {
        for (modifiers, key, command) in [
            (Modifiers::NONE, Key::Escape, "term.find.close"),
            (Modifiers::SHIFT, Key::F3, "term.find.previous"),
            (Modifiers::NONE, Key::F3, "term.find.next"),
        ] {
            let ours = typing || (key == Key::Escape && focused);
            if ours
                && ui.input_mut(|i| i.consume_key(modifiers, key))
                && (key == Key::Escape || total > 0)
            {
                actions.push((command, json!({ "pane": pane })));
            }
        }
    }
    let on_button = find_bar::owns_keyboard(ui.ctx());
    let before = options.clone();
    let out = ui
        .scope(|ui| {
            find_bar::show(
                ui,
                tokens,
                find_bar::Spec {
                    id,
                    name: "Find in terminal",
                    max_chars: fm_engine::find::MAX_QUERY,
                    status,
                    word: &word,
                    can_step: total > 0,
                    focus,
                    replace: None,
                    escape_closes: false,
                },
                find_bar::Options {
                    query: &mut options.query,
                    case: &mut options.case_sensitive,
                    word: Some(&mut options.whole_word),
                    regex: Some(&mut options.regex),
                },
                |_| {},
            )
        })
        .inner;
    if on_button {
        // The key that leaves the last button, or presses Close, is not for the shell that
        // gets the keyboard by it.
        ui.input_mut(|i| {
            i.events.retain(|e| {
                !matches!(
                    e,
                    egui::Event::Key { pressed: true, .. } | egui::Event::Text(_)
                )
            });
        });
    }
    if options != before {
        actions.push((
            "term.find.set",
            json!({
                "pane": pane, "query": options.query,
                "case_sensitive": options.case_sensitive,
                "whole_word": options.whole_word, "regex": options.regex,
            }),
        ));
    }
    for (hit, command) in [
        (out.previous && total > 0, "term.find.previous"),
        (out.next && total > 0, "term.find.next"),
        (out.close, "term.find.close"),
    ] {
        if hit {
            actions.push((command, json!({ "pane": pane })));
        }
    }
    for (command, params) in actions {
        s.dispatch_or_notice(command, &params);
    }
    let open = s.terminal_find(pane).is_some();
    if !open {
        // The shell gets the keyboard back.
        ui.memory_mut(|m| m.surrender_focus(id));
        ui.ctx().request_repaint();
    }
    let has_keyboard =
        open && (ui.memory(|m| m.has_focus(id)) || find_bar::owns_keyboard(ui.ctx()));
    ui.data_mut(|d| d.insert_temp(had_keyboard, has_keyboard));
}

/// The room the strip takes beside the grid.
pub(crate) fn strip_room(s: &Session, pane: PaneId) -> f32 {
    if s.terminal_find(pane).is_some() {
        WIDTH + GAP
    } else {
        0.0
    }
}

/// How a cell is highlighted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Mark {
    #[default]
    None,
    Match,
    Current,
}

/// The highlight of every cell of `snap`, row by row; empty without matches in view.
pub(crate) fn marks(s: &Session, pane: PaneId, snap: &Snapshot) -> Vec<Mark> {
    let (hits, current) = s.terminal_find_hits(pane);
    let Some(term) = s.terminal(pane).filter(|_| !hits.is_empty()) else {
        return Vec::new();
    };
    let top = term
        .rows_scrolled_total()
        .saturating_sub(snap.scrollback_offset as u64);
    cells(hits, current, top, snap)
}

fn cells(hits: &[Hit], current: usize, top: u64, snap: &Snapshot) -> Vec<Mark> {
    let cols = usize::from(snap.cols);
    let mut out = Vec::new();
    let from = hits.partition_point(|h| h.end.0 < top);
    let end = top + u64::from(snap.rows);
    for (i, hit) in hits.iter().enumerate().skip(from) {
        if hit.start.0 >= end {
            break;
        }
        out.resize(cols * usize::from(snap.rows), Mark::None);
        let mark = if i == current {
            Mark::Current
        } else {
            Mark::Match
        };
        for abs in hit.start.0.max(top)..=hit.end.0.min(end - 1) {
            let row = u16::try_from(abs - top).unwrap_or(u16::MAX);
            let mut at = 0;
            let mut inside = false;
            for col in 0..snap.cols {
                let Some(cell) = snap.cell(row, col) else {
                    break;
                };
                // The second half of a wide character goes with the first.
                if !cell.wide_continuation {
                    inside = (abs > hit.start.0 || at >= hit.start.1)
                        && (abs < hit.end.0 || at < hit.end.1);
                    at += cell.text.len().max(1);
                }
                if inside
                    && let Some(slot) = out.get_mut(usize::from(row) * cols + usize::from(col))
                {
                    *slot = mark;
                }
            }
        }
    }
    out
}

/// Draw the strip right of `rect` and scroll where it was clicked.
pub(crate) fn strip(
    ui: &mut Ui,
    s: &mut Session,
    pane: PaneId,
    rect: Rect,
    snap: &Snapshot,
    tokens: &Tokens,
) {
    let Some(state) = s.terminal_find(pane) else {
        return;
    };
    let room = Rect::from_min_size(rect.right_top(), vec2(WIDTH + GAP, rect.height()));
    ui.painter().rect_filled(room, 0.0, tokens.panel);
    let (hits, current) = s.terminal_find_hits(pane);
    if hits.is_empty() {
        return;
    }
    let (first, _) = state.rows();
    let history = snap.scrollback_len;
    // Rows from the oldest one kept now; the text searched may start before or after it.
    let base = s
        .terminal(pane)
        .map_or(0, |t| t.rows_scrolled_total())
        .saturating_sub(history as u64);
    let at = |row: u64| row.saturating_sub(base) as f32;
    let find = state.find();
    let ticks = match find.matches.as_deref().filter(|m| m.capped) {
        None => hits.iter().map(|h| at(h.start.0)).collect(),
        Some(all) => {
            let (_, end) = state.rows();
            let parts = all.buckets.len().max(1) as u64;
            let filled = all.buckets.iter().zip(0_u64..).filter(|(n, _)| **n > 0);
            filled
                .map(|(_, part)| at(first + (part * (end - first)).div_ceil(parts)))
                .collect()
        }
    };
    let marks = Marks {
        ticks,
        current: hits.get(current).map(|h| at(h.start.0)),
        ..Marks::default()
    };
    let view = View {
        rect,
        offset: history.saturating_sub(snap.scrollback_offset) as f32,
        height: f32::from(snap.rows),
        content: history as f32 + f32::from(snap.rows),
    };
    let name = format!(
        "Terminal overview, {}",
        overview_strip::matches(find.total())
    );
    let id = strip_id(pane);
    overview_strip::show(
        ui,
        id,
        rect.right() + GAP,
        view,
        &marks,
        (&name, TIP),
        tokens,
    );
    if let Some(top) = overview_strip::take_jump(ui, id) {
        let wanted = history as i64 - top.round() as i64;
        let lines = wanted - snap.scrollback_offset as i64;
        terminal_scroll::reset_frac(ui.ctx(), pane);
        s.terminal_scroll(pane, i32::try_from(lines).unwrap_or(0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fm_term::Emulator;

    #[test]
    fn highlights_cover_wide_characters_and_wrapped_rows() {
        let mut e = Emulator::new(3, 6);
        e.feed("a猫b45678".as_bytes());
        let snap = e.snapshot();
        let hit = |start, end| Hit { start, end };
        // "猫b" (bytes 1..5), and "567" wrapping onto the second row.
        let hits = [hit((0, 1), (0, 5)), hit((0, 6), (1, 2))];
        let row = |marks: &[Mark], r: usize| -> String {
            let cells = marks.get(r * 6..r * 6 + 6).expect("row").iter();
            cells
                .map(|m| match m {
                    Mark::None => '.',
                    Mark::Match => 'm',
                    Mark::Current => 'C',
                })
                .collect()
        };
        let marks = cells(&hits, 0, 0, &snap);
        assert_eq!(
            (row(&marks, 0), row(&marks, 1)),
            (".CCC.m".into(), "mm....".into())
        );
        // The view starts at the second row.
        let mut below = Emulator::new(2, 6);
        below.feed(b"78");
        let marks = cells(&hits, 1, 1, &below.snapshot());
        assert_eq!(row(&marks, 0), "CC....");
        assert!(cells(&hits, 0, 5, &snap).is_empty());
    }
}
