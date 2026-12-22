//! Terminal output for screen readers (capability `accessibility`, change
//! `terminal-screen-reader`): finds the lines that completed since the last look, turns them
//! into one bounded, sanitised announcement and hands it to the UI, which publishes it
//! through a live region. Also the `term.read_output` command.
//!
//! Output is untrusted: nothing here lets it name or steer anything but the announcement
//! text itself, and every size is capped.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use fm_layout::{PaneId, PaneKind};
use fm_term::{Emulator, RowRead, Status, TermSession, join_rows};
use fm_vfs::FmError;

use crate::registry::{CommandSpec, Params};
use crate::session::Session;

/// Output must be quiet this long before it is announced...
pub const QUIET: Duration = Duration::from_millis(150);
/// ...or this long must pass since the first unannounced output.
pub const MAX_WAIT: Duration = Duration::from_millis(500);
/// Two announcements per second per terminal.
pub const MIN_GAP: Duration = Duration::from_millis(500);
/// A terminal repaint after a resize (ConPTY) is not new output for this long.
pub const REARM: Duration = Duration::from_millis(300);
/// Characters in one announcement, "and N more lines" included.
pub const MAX_ANNOUNCE_CHARS: usize = 1000;
/// Bytes of announcement text waiting for the UI.
pub const MAX_PENDING_BYTES: usize = 64 * 1024;
/// Announced rows remembered to skip identical repaints.
const RECENT: usize = 64;
const MORE_ROOM: usize = 24;
/// Submitted command lines remembered between two looks.
const MAX_SUBMITTED: usize = 16;

/// What the announcer needs from a terminal; implemented for the real session and for a
/// bare emulator so the rules can be tested without a pty.
pub trait Rows {
    fn cursor_abs_row(&self) -> Option<u64>;
    fn read_rows(&self, from: u64, to: u64, max_chars: usize) -> RowRead;
    fn take_submitted(&mut self) -> Vec<(u64, u64)>;
}

impl Rows for TermSession {
    fn cursor_abs_row(&self) -> Option<u64> {
        TermSession::cursor_abs_row(self)
    }
    fn read_rows(&self, from: u64, to: u64, max_chars: usize) -> RowRead {
        TermSession::read_rows(self, from, to, max_chars)
    }
    fn take_submitted(&mut self) -> Vec<(u64, u64)> {
        TermSession::take_submitted(self)
    }
}

impl Rows for Emulator {
    fn cursor_abs_row(&self) -> Option<u64> {
        Emulator::cursor_abs_row(self)
    }
    fn read_rows(&self, from: u64, to: u64, max_chars: usize) -> RowRead {
        Emulator::read_rows(self, from, to, max_chars)
    }
    fn take_submitted(&mut self) -> Vec<(u64, u64)> {
        Vec::new()
    }
}

/// Per-terminal announcement state.
#[derive(Debug, Default)]
pub struct Announcer {
    /// Absolute rows below this were announced (or skipped on purpose).
    through: Option<u64>,
    /// Output arrived since the last look (set when the terminal was pumped).
    activity: bool,
    first_pending: Option<Instant>,
    last_activity: Option<Instant>,
    last_announce: Option<Instant>,
    rearm_until: Option<Instant>,
    /// Text waiting for the UI to publish.
    pending: String,
    /// The last completed output, for `term.read_output`.
    last_output: String,
    recent: VecDeque<(u64, String)>,
    submitted: Vec<(u64, u64)>,
    /// The row where a typed line goes on, when it wrapped at the end of the last look.
    typed_next: Option<u64>,
    exit_queued: bool,
}

/// Cut `lines` to the announcement size: whole lines while they fit, the rest as a count.
fn compose(lines: &[String], skipped: u64) -> String {
    let room = MAX_ANNOUNCE_CHARS - MORE_ROOM;
    let mut text = String::new();
    let mut used = 0usize;
    let mut taken = 0usize;
    for line in lines {
        let len = line.chars().count();
        let sep = usize::from(!text.is_empty());
        if used + sep + len > room {
            if taken == 0 {
                text = line.chars().take(room).collect();
                taken = 1;
            }
            break;
        }
        if sep == 1 {
            text.push('\n');
        }
        text.push_str(line);
        used += sep + len;
        taken += 1;
    }
    let more = u64::try_from(lines.len().saturating_sub(taken))
        .unwrap_or(u64::MAX)
        .saturating_add(skipped);
    match more {
        0 => {}
        1 => text.push_str("\nand 1 more line"),
        n => text.push_str(&format!("\nand {n} more lines")),
    }
    text
}

impl Announcer {
    /// Note that the terminal produced output (called when it was pumped).
    pub fn note_activity(&mut self) {
        self.activity = true;
    }

    /// A resize repaints the screen (ConPTY does so completely): ignore that for a moment.
    pub fn note_resize(&mut self, now: Instant) {
        self.rearm_until = Some(now + REARM);
    }

    /// Record a submitted logical line `(first row, last row)`.
    pub fn note_submitted(&mut self, line: (u64, u64)) {
        if self.submitted.len() >= MAX_SUBMITTED {
            self.submitted.remove(0);
        }
        self.submitted.push(line);
    }

    /// Whether a look is due soon (the UI schedules a repaint to make it).
    pub fn is_waiting(&self) -> bool {
        self.first_pending.is_some()
    }

    /// The text waiting for the UI, taken.
    pub fn take_pending(&mut self) -> Option<String> {
        (!self.pending.is_empty()).then(|| std::mem::take(&mut self.pending))
    }

    fn queue(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        let fits = self.pending.len() + text.len() < MAX_PENDING_BYTES
            && self.pending.chars().count() + text.chars().count() < MAX_ANNOUNCE_CHARS;
        if !fits {
            self.pending.clear();
        }
        if !self.pending.is_empty() {
            self.pending.push('\n');
        }
        self.pending.push_str(text);
    }

    /// Announce the last completed output again, or "No output".
    pub fn replay(&mut self) {
        let text = if self.last_output.is_empty() {
            "No output".to_string()
        } else {
            self.last_output.clone()
        };
        self.pending.clear();
        self.queue(&text);
    }

    /// Queue the shell's exit once.
    pub fn exited(&mut self, code: i32, publish: bool) {
        if self.exit_queued {
            return;
        }
        self.exit_queued = true;
        if publish {
            self.pending.clear();
            self.queue(&format!("Process exited (code {code})"));
        }
    }

    /// One look at a terminal. `publish`: this terminal has keyboard focus and announcing is
    /// on; otherwise completed output is only remembered for `term.read_output`.
    pub fn step(&mut self, term: &mut impl Rows, now: Instant, publish: bool) {
        let activity = std::mem::take(&mut self.activity);
        for line in term.take_submitted() {
            self.note_submitted(line);
        }
        let Some(cursor) = term.cursor_abs_row() else {
            // Full-screen programs redraw constantly; nothing counts until they leave.
            self.through = None;
            self.first_pending = None;
            self.submitted.clear();
            self.typed_next = None;
            return;
        };
        if self.rearm_until.is_some_and(|until| now < until) {
            self.through = Some(cursor);
            self.first_pending = None;
            self.submitted.clear();
            self.typed_next = None;
            return;
        }
        self.rearm_until = None;
        let through = self.through.get_or_insert(cursor);
        if cursor < *through {
            *through = cursor;
        }
        if activity {
            self.last_activity = Some(now);
            self.first_pending.get_or_insert(now);
        }
        let Some(first) = self.first_pending else {
            return;
        };
        let quiet = self
            .last_activity
            .is_none_or(|at| now.saturating_duration_since(at) >= QUIET);
        if !quiet && now.saturating_duration_since(first) < MAX_WAIT {
            return;
        }
        if self
            .last_announce
            .is_some_and(|at| now.saturating_duration_since(at) < MIN_GAP)
        {
            return;
        }
        self.first_pending = None;
        let from = self.through.unwrap_or(cursor);
        self.through = Some(cursor);
        if cursor <= from {
            return;
        }
        let read = term.read_rows(from, cursor, MAX_ANNOUNCE_CHARS * 2);
        let submitted = std::mem::take(&mut self.submitted);
        // A pasted line is echoed only after it was submitted, so the rows it wraps onto are
        // not in `submitted`: they belong to the typed line all the same.
        let mut typed_next = self.typed_next.take();
        let typed: Vec<bool> = read
            .rows
            .iter()
            .map(|row| {
                let typed = typed_next == Some(row.abs)
                    || submitted
                        .iter()
                        .any(|(start, end)| (*start..=*end).contains(&row.abs));
                typed_next = (typed && row.wrapped).then_some(row.abs + 1);
                typed
            })
            .collect();
        self.typed_next = typed_next;
        let rows: Vec<_> = read
            .rows
            .into_iter()
            .zip(typed)
            .filter(|(row, typed)| {
                !typed
                    && !self
                        .recent
                        .iter()
                        .any(|(abs, text)| *abs == row.abs && *text == row.text)
            })
            .map(|(row, _)| row)
            .collect();
        for row in &rows {
            if self.recent.len() >= RECENT {
                self.recent.pop_front();
            }
            self.recent.push_back((row.abs, row.text.clone()));
        }
        let lines = join_rows(&rows);
        if lines.is_empty() {
            return;
        }
        let text = compose(&lines, read.evicted.saturating_add(read.unread));
        self.last_output.clone_from(&text);
        if publish {
            self.queue(&text);
            self.last_announce = Some(now);
        }
    }
}

impl Session {
    /// Look at every terminal for finished output and exits (once per `poll`).
    pub(crate) fn pump_announcements(&mut self, now: Instant) {
        let focused = self.layout.focused();
        let on = self.prefs.terminal_announce_output;
        for (&pane, term) in &mut self.terminals {
            let announcer = self.announcers.entry(pane).or_default();
            if let Status::Exited(code) = term.status() {
                announcer.exited(code, pane == focused);
                continue;
            }
            announcer.step(term, now, on && pane == focused);
        }
    }

    /// The announcement waiting for the terminal in `pane`, if any; the UI publishes it
    /// for one frame (focused terminal only).
    pub fn take_announcement(&mut self, pane: PaneId) -> Option<String> {
        self.announcers.get_mut(&pane)?.take_pending()
    }

    /// Whether a terminal has output waiting out its quiet period: the UI repaints soon.
    pub fn announcement_due_soon(&self) -> bool {
        self.announcers.values().any(Announcer::is_waiting)
    }
}

fn target(s: &Session, params: &Params) -> Result<PaneId, FmError> {
    match params {
        Params::Null => Ok(s.layout.focused()),
        Params::Object(map) => match map.get("pane") {
            None | Some(Params::Null) => Ok(s.layout.focused()),
            Some(v) => v
                .as_u64()
                .ok_or_else(|| FmError::InvalidParams("pane must be a number".to_string())),
        },
        _ => Err(FmError::InvalidParams("expected an object".to_string())),
    }
}

/// `term.read_output` — announce the last completed output again.
pub fn read_output() -> CommandSpec {
    CommandSpec {
        id: "term.read_output",
        label: "Read Last Output",
        menu: &["Terminal", "Read Last Output"],
        shortcut: None,
        params: "{pane?: number}",
        enabled: |s| s.focused_kind() == Some(PaneKind::Terminal),
        run: |s, p: &Params| {
            let pane = target(s, p)?;
            if s.pane_kind(pane) != Some(PaneKind::Terminal) {
                if matches!(p, Params::Null) {
                    return Ok(()); // implicit pane, not a terminal: greyed out
                }
                return Err(FmError::Unsupported("pane is not a terminal"));
            }
            if !s.terminals.contains_key(&pane) {
                return Err(FmError::Unsupported("terminal is not running"));
            }
            s.announcers.entry(pane).or_default().replay();
            Ok(())
        },
    }
}

pub fn specs() -> Vec<CommandSpec> {
    vec![read_output()]
}
