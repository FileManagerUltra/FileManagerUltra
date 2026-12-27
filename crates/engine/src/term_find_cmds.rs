//! Find in a terminal pane: `term.find.*`. The searching is [`crate::find`]; this brings the
//! terminal's text (a copy, made in slices), searches again as output arrives, and scrolls
//! the terminal to the current match.

use std::ops::ControlFlow;
use std::sync::Arc;
use std::time::{Duration, Instant};

use fm_layout::{PaneId, PaneKind};
use fm_term::{Numbering, TermText, TextCopy};
use fm_vfs::FmError;

use crate::find::{Collector, Find, Pattern, Source};
use crate::{CommandSpec, Params, Session};

/// Time spent copying the terminal's text per frame.
const COPY_SLICE: Duration = Duration::from_millis(4);
/// New output is searched at most this often, and less often when a search takes long.
const REFRESH: Duration = Duration::from_millis(300);
const REFRESH_SHARE: u32 = 5;

/// Where a match is: rows by absolute number, bytes in the row's text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    pub start: (u64, usize),
    /// The last row it reaches and the end in that row.
    pub end: (u64, usize),
}

/// Which match becomes the current one.
#[derive(Clone, Copy, Debug)]
enum Anchor {
    /// The last one that starts at or before this place.
    Place((u64, usize)),
    /// This one, counted from the oldest.
    Index(usize),
}

/// The terminal's text at one moment, as Find searches it.
#[derive(Clone, Debug)]
pub struct TermSource {
    text: Arc<TermText>,
    anchor: Anchor,
}

impl Source for TermSource {
    type Place = Hit;
    /// The numbering the matches use.
    type Extra = Option<Numbering>;

    fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.text, &other.text)
    }

    fn continues(&self, _older: &Self) -> bool {
        true
    }

    fn search(
        &self,
        pattern: &Pattern,
        out: &mut Collector<Hit, Self::Extra>,
    ) -> Result<(), String> {
        let (first, end) = self.text.rows();
        *out.extra() = Some(self.text.numbering());
        out.over_rows(usize::try_from(end - first).unwrap_or(usize::MAX));
        out.mark();
        self.text.lines(|line| {
            for m in pattern.matches(line.text) {
                if out.stopped() {
                    return ControlFlow::Break(());
                }
                let start = line.place(m.start());
                let last = line.place(m.end().saturating_sub(1));
                let hit = Hit {
                    start,
                    end: (last.0, last.1 + 1),
                };
                let row = usize::try_from(start.0 - first).unwrap_or(usize::MAX);
                out.push(row, hit, line.text, m.range());
                if match self.anchor {
                    Anchor::Place(place) => start <= place,
                    Anchor::Index(index) => out.total() <= index + 1,
                } {
                    out.mark();
                }
            }
            if out.stopped() {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        });
        Ok(())
    }
}

/// Find in one terminal.
#[derive(Debug, Default)]
pub struct TermFind {
    find: Find<TermSource>,
    copy: TextCopy,
    source: Option<TermSource>,
    /// The terminal's revision `source` shows; `None` asks for a new copy now.
    revision: Option<u64>,
    taken: Option<Instant>,
    /// How long the last search took.
    took: Duration,
    copying: bool,
    /// When newer output is to be searched.
    refresh_in: Option<Duration>,
    /// The reveal request that was answered last.
    revealed: u64,
}

impl TermFind {
    pub fn find(&self) -> &Find<TermSource> {
        &self.find
    }

    /// The text is being copied: draw the next frame at once.
    pub fn is_copying(&self) -> bool {
        self.copying
    }

    /// When to draw a frame so that newer output is searched.
    pub fn refresh_in(&self) -> Option<Duration> {
        self.refresh_in
    }

    /// Older rows than were searched exist (a size cap).
    pub fn is_partial(&self) -> bool {
        self.source.as_ref().is_some_and(|s| s.text.is_partial())
    }

    /// The rows searched: the first, and the row past the last.
    pub fn rows(&self) -> (u64, u64) {
        self.source.as_ref().map_or((0, 0), |s| s.text.rows())
    }

    fn numbering(&self) -> Option<Numbering> {
        self.find.matches.as_ref().and_then(|m| m.extra)
    }

    fn wait(&self) -> Duration {
        REFRESH.max(self.took * REFRESH_SHARE)
    }

    fn stop(&mut self) {
        self.find.prepare(None);
        *self = Self {
            find: std::mem::take(&mut self.find),
            ..Self::default()
        };
        self.revealed = self.find.reveal;
    }
}

impl Session {
    /// A terminal pane's Find while it is open.
    pub fn terminal_find(&self, pane: PaneId) -> Option<&TermFind> {
        self.term_finds.get(&pane).filter(|f| f.find.open)
    }

    /// The matches with rows as they are numbered now, and the current one's index. Empty
    /// after a resize until the text is searched again.
    pub fn terminal_find_hits(&self, pane: PaneId) -> (&[Hit], usize) {
        let now = self.terminal(pane).map(|t| t.numbering());
        match self.terminal_find(pane) {
            Some(f) if now.is_some() && f.numbering() == now => (f.find.hits(), f.find.current),
            _ => (&[], 0),
        }
    }
}

/// Call every frame for a shown terminal: keeps its search up to date with the output and
/// scrolls to the current match when asked.
pub fn prepare(s: &mut Session, pane: PaneId) {
    let (Some(state), Some(term)) = (
        s.term_finds.get_mut(&pane).filter(|f| f.find.open),
        s.terminals.get_mut(&pane),
    ) else {
        return;
    };
    let find = &state.find;
    let due = state.taken.is_none_or(|t| t.elapsed() >= state.wait());
    // After a resize the places found are wrong: search again at once.
    let renumbered = state
        .source
        .as_ref()
        .is_some_and(|s| s.text.numbering() != term.numbering());
    let fresh = match state.revision {
        Some(seen) => seen == term.revision() || (!renumbered && (find.busy || !due)),
        None => false,
    };
    state.copying = false;
    // An invalid pattern stays invalid, whatever the program prints.
    if !fresh && !find.options.query.is_empty() && find.error.is_none() {
        match term.copy_text(&mut state.copy, COPY_SLICE) {
            Some(text) => {
                let (offset, _) = term.scroll_extent();
                let rows = u64::from(term.snapshot().rows);
                let shown = term.rows_scrolled_total() + rows;
                let bottom = shown.saturating_sub(offset as u64 + 1);
                let anchor = match find.current_hit() {
                    Some(hit) if state.numbering() == Some(text.numbering()) => {
                        Anchor::Place(hit.start)
                    }
                    Some(_) => Anchor::Index(find.current_index()),
                    None => Anchor::Place((bottom, usize::MAX)),
                };
                state.source = Some(TermSource {
                    text: Arc::new(text),
                    anchor,
                });
                state.revision = Some(term.revision());
                state.taken = Some(Instant::now());
            }
            None => state.copying = true,
        }
    }
    let was_busy = state.find.busy;
    state.find.prepare(state.source.clone());
    if was_busy && !state.find.busy {
        state.took = state.taken.map_or(Duration::ZERO, |t| t.elapsed());
    }
    state.find.busy |= state.copying;
    let behind = state.revision.is_some_and(|seen| seen != term.revision());
    state.refresh_in = (behind && !state.find.busy).then(|| {
        state
            .wait()
            .saturating_sub(state.taken.map_or(Duration::ZERO, |t| t.elapsed()))
    });

    if state.revealed == state.find.reveal || state.numbering() != Some(term.numbering()) {
        return;
    }
    let Some(row) = state.find.current_hit().map(|h| h.start.0) else {
        return;
    };
    state.revealed = state.find.reveal;
    let (offset, history) = term.scroll_extent();
    let rows = u64::from(term.snapshot().rows);
    let total = term.rows_scrolled_total();
    let top = total.saturating_sub(offset as u64);
    // Scrolled by part of a line, the last row is cut off.
    let shown = top..top + rows - u64::from(offset > 0);
    if !shown.contains(&row) {
        let wanted = (total + rows / 2).saturating_sub(row).min(history as u64);
        let lines = i64::try_from(wanted).unwrap_or(0) - offset as i64;
        term.scroll(i32::try_from(lines).unwrap_or(0));
    }
}

fn focused(s: &Session) -> bool {
    s.focused_kind() == Some(PaneKind::Terminal)
}

fn focused_find(s: &Session) -> Option<&TermFind> {
    focused(s)
        .then(|| s.terminal_find(s.layout.focused()))
        .flatten()
}

fn change(s: &mut Session, params: &Params, mode: &str) -> Result<(), FmError> {
    let object = crate::find::checked(params, mode == "set")?;
    let pane = object
        .and_then(|o| o.get("pane"))
        .and_then(Params::as_u64)
        .unwrap_or_else(|| s.layout.focused());
    if s.pane_kind(pane) != Some(PaneKind::Terminal) {
        return Err(FmError::Unsupported("pane is not a terminal"));
    }
    if !s.terminals.contains_key(&pane) {
        return Err(FmError::Unsupported("terminal is not running"));
    }
    let state = s.term_finds.entry(pane).or_default();
    match mode {
        "open" => state.find.show(),
        "close" => {
            state.find.close()?;
            state.stop();
        }
        "set" => state.find.set(object)?,
        _ => {
            state.find.step(mode != "next")?;
            // A search of newer output still aims for the match that was current.
            if state.find.busy {
                state.revision = None;
            }
        }
    }
    Ok(())
}

pub fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec {
            id: "term.find.open",
            label: "Find in Terminal",
            menu: &["Terminal", "Find"],
            shortcut: Some("Ctrl+F"),
            params: "{pane?: number}",
            enabled: focused,
            run: |s, p| change(s, p, "open"),
        },
        CommandSpec {
            id: "term.find.close",
            label: "Close Terminal Find",
            menu: &["Terminal", "Close Find"],
            shortcut: Some("Escape"),
            params: "{pane?: number}",
            enabled: |s| focused_find(s).is_some(),
            run: |s, p| change(s, p, "close"),
        },
        CommandSpec {
            id: "term.find.set",
            label: "Set Terminal Find Options",
            menu: &["Terminal", "Find Options"],
            shortcut: None,
            params: "{pane?: number, query: string <=1024 characters, case_sensitive?: bool, whole_word?: bool, regex?: bool}",
            enabled: focused,
            run: |s, p| change(s, p, "set"),
        },
        CommandSpec {
            id: "term.find.next",
            label: "Next Terminal Match",
            menu: &["Terminal", "Next Match"],
            shortcut: Some("F3"),
            params: "{pane?: number}",
            enabled: |s| focused_find(s).is_some_and(|f| f.find.can_step()),
            run: |s, p| change(s, p, "next"),
        },
        CommandSpec {
            id: "term.find.previous",
            label: "Previous Terminal Match",
            menu: &["Terminal", "Previous Match"],
            shortcut: Some("Shift+F3"),
            params: "{pane?: number}",
            enabled: |s| focused_find(s).is_some_and(|f| f.find.can_step()),
            run: |s, p| change(s, p, "previous"),
        },
    ]
}

#[cfg(test)]
#[path = "term_find_tests.rs"]
mod tests;
