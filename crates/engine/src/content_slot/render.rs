//! When a Content slot renders, and which results it takes.
//!
//! The slot is told what the pane should show ([`ContentSlot::follow`]) or what happened to it
//! (`mark_changed`, `file_saved`, ...), with the current time, and answers with at most one
//! [`Request`]. The session carries that out on a lane or thread and hands the result back
//! with the request's token. Nothing here reads a file or starts a thread, and nothing
//! outside this module can touch the state.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use fm_content::Content;
use fm_content::log::{LogFilter, LogLimits};
use fm_content::snapshot::SnapshotVfs;
use fm_editor::Buffer;
use fm_layout::SortSpec;
use fm_vfs::{Entry, EntryKind, FmError};

use super::{ContentSlot, DiskKey, FileSettings, ShownSource, SnapshotId};
use crate::content_cmds::Body;

/// Selection changes settle this long before a preview is rendered.
pub const DEBOUNCE: Duration = Duration::from_millis(120);
/// Unsaved text above this size is not live-previewed: every render holds a copy of it.
pub const LIVE_MAX_BYTES: usize = 64 << 20;
const LIVE_DEBOUNCE: Duration = Duration::from_millis(250);

/// The pause after the last keystroke before a live preview renders again: longer for
/// bigger texts.
pub(crate) fn live_debounce(bytes: usize) -> Duration {
    LIVE_DEBOUNCE + Duration::from_millis(((bytes >> 20) as u64).saturating_mul(100))
}

/// Tokens name renders. They are never reused, also not by a new slot for the same pane.
fn next_token() -> u64 {
    static LAST: AtomicU64 = AtomicU64::new(0);
    LAST.fetch_add(1, Ordering::Relaxed) + 1
}

/// Sets its flag on drop, so a replaced or removed slot stops its scan thread.
#[derive(Debug, Default)]
struct ScanCancel(Arc<AtomicBool>);

impl Drop for ScanCancel {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// The time and the settings a render depends on.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Context {
    pub(crate) now: Instant,
    pub(crate) recursive: bool,
    pub(crate) show_hidden: bool,
    /// Bytes per file a combined log view starts with.
    pub(crate) log_tail: u64,
    /// Most bytes of unsaved text a live preview renders.
    pub(crate) live_max: usize,
}

/// What a pane should show now.
pub(crate) enum Wanted<'a> {
    Disk {
        /// None: an empty pane. The first one names a combined view.
        entries: Vec<Entry>,
        /// The order of the pane they were selected in.
        sort: Option<SortSpec>,
    },
    Editor {
        id: SnapshotId,
        bytes: usize,
        /// Cloned (cheap at any size) only when it is about to be rendered; the render
        /// thread writes the text out.
        buffer: &'a Buffer,
    },
}

/// A render for the session to carry out. Its result counts only with its `token`.
pub(crate) struct Request {
    pub(crate) token: u64,
    /// Never empty.
    pub(crate) entries: Vec<Entry>,
    /// The text to render instead of the file on disk.
    pub(crate) snapshot: Option<Arc<SnapshotVfs>>,
    pub(crate) recursive: bool,
    pub(crate) show_hidden: bool,
    /// Bytes per file of a combined log view.
    pub(crate) window: u64,
    /// The pane showed another file before.
    pub(crate) other_file: bool,
    /// Set once nobody waits for the result.
    pub(crate) cancelled: Arc<AtomicBool>,
}

impl std::fmt::Debug for Request {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Request")
            .field("token", &self.token)
            .field("entries", &self.entries)
            .field("snapshot", &self.snapshot.is_some())
            .finish_non_exhaustive()
    }
}

/// The answer to [`ContentSlot::follow`].
#[derive(Debug, Default)]
#[must_use]
pub(crate) struct Step {
    /// Something on screen changed.
    pub(crate) changed: bool,
    pub(crate) request: Option<Request>,
}

/// A log view's settings, kept while its file is rendered again.
#[derive(Clone, Debug)]
pub(crate) struct LogSettings {
    pub(crate) filter: LogFilter,
    pub(crate) chronological: bool,
    pub(crate) expand_all: bool,
    pub(crate) columns: bool,
}

#[derive(Debug, PartialEq)]
enum Identity {
    Disk(Vec<DiskKey>),
    Editor(SnapshotId),
}

/// A render waiting for its moment.
#[derive(Debug)]
struct Pending {
    source: Identity,
    due: Instant,
}

#[derive(Debug)]
pub(super) struct RenderState {
    /// The source of what is on screen; `None` while nothing is.
    shown: Option<ShownSource>,
    /// The source of the render under way.
    asked: Option<ShownSource>,
    /// Render again although the source looks the same.
    forgotten: bool,
    /// The content changed: render again in place.
    stale: bool,
    pending: Option<Pending>,
    /// The render whose results count; 0 for none.
    token: u64,
    /// Multi-file content changed; the loaded view stays until the user reloads.
    updates_available: bool,
    /// The pane moved on: players stay off until the new content is there.
    moving: bool,
    /// Stops a running scan when the slot moves on or is dropped.
    scan: Option<ScanCancel>,
    sort: Option<SortSpec>,
    window: u64,
    log: Option<LogSettings>,
    /// The render a sharper decode of its downscaled picture was asked for.
    full_image: Option<u64>,
}

impl Default for RenderState {
    fn default() -> Self {
        Self {
            shown: None,
            asked: None,
            forgotten: false,
            stale: false,
            pending: None,
            token: 0,
            updates_available: false,
            moving: false,
            scan: None,
            sort: None,
            window: LogLimits::default().initial_tail,
            log: None,
            full_image: None,
        }
    }
}

impl RenderState {
    /// The source asked for last, whether it is on screen yet or not.
    fn latest(&self) -> Option<&ShownSource> {
        self.asked.as_ref().or(self.shown.as_ref())
    }

    fn cancel_pending(&mut self) {
        if self.pending.take().is_some() {
            self.moving = false;
        }
    }
}

fn same_files(a: &[Entry], b: &[Entry]) -> bool {
    a.len() == b.len() && a.iter().all(|x| b.iter().any(|y| x.uri == y.uri))
}

impl ContentSlot {
    /// Tells the slot what the pane should show now; asked on every poll.
    pub(crate) fn follow(&mut self, wanted: Wanted<'_>, cx: &Context) -> Step {
        if self
            .pdf
            .as_ref()
            .is_some_and(crate::pdf_view::PdfView::holds)
        {
            // Unsaved PDF changes keep the pane on its document (design D12).
            self.hold();
            return Step::default();
        }
        match wanted {
            Wanted::Disk { entries, .. } if entries.is_empty() => self.follow_nothing(),
            Wanted::Disk { entries, sort } => self.follow_disk(entries, sort, cx),
            Wanted::Editor { id, bytes, buffer } => self.follow_editor_text(id, bytes, buffer, cx),
        }
    }

    fn follow_nothing(&mut self) -> Step {
        if self.render.latest().is_none() && self.render.pending.is_none() {
            return Step::default();
        }
        // Settings restored from a workspace go on waiting for the first file.
        if self.subject.is_some() {
            self.file = FileSettings::default();
        }
        self.render = RenderState {
            window: self.render.window,
            ..RenderState::default()
        };
        self.subject = None;
        self.subjects.clear();
        self.body = Body::Empty;
        Step {
            changed: true,
            request: None,
        }
    }

    fn follow_disk(&mut self, entries: Vec<Entry>, sort: Option<SortSpec>, cx: &Context) -> Step {
        let keys: Vec<DiskKey> = entries
            .iter()
            .map(|e| DiskKey::new(e, cx.recursive, cx.show_hidden))
            .collect();
        let same_order = self
            .subjects
            .iter()
            .map(|e| &e.uri)
            .eq(entries.iter().map(|e| &e.uri));
        let current =
            !self.render.forgotten && self.render.latest().is_some_and(|s| s.is_disk(&keys));
        // A log takes up new lines by following the file, not by rendering it again.
        let same_log = entries.len() == 1
            && self.log().is_some()
            && same_order
            && !self.render.latest().is_some_and(ShownSource::is_snapshot);
        let keep_multi = entries.len() > 1
            && same_files(&self.subjects, &entries)
            && sort == self.render.sort
            && match self.body {
                Body::Log(_) | Body::Grid(_) => true,
                Body::Loading => !self.render.forgotten && self.render.token != 0,
                _ => false,
            };
        let mut changed = false;
        let source = Identity::Disk(keys);
        let waiting = self
            .render
            .pending
            .as_ref()
            .is_some_and(|p| p.source == source);
        if self.render.stale && same_order {
            if !waiting {
                let due = cx.now;
                self.render.pending = Some(Pending { source, due });
            }
        } else if keep_multi {
            if !current && !self.render.updates_available {
                self.render.updates_available = true;
                changed = true;
            }
            self.render.cancel_pending();
        } else if current || same_log {
            self.render.cancel_pending();
        } else if !waiting {
            let due = cx.now + DEBOUNCE;
            self.render.pending = Some(Pending { source, due });
            self.move_on();
        }
        if !self.due(cx.now) {
            return Step {
                changed,
                request: None,
            };
        }
        Step {
            changed: true,
            request: Some(self.render_now(entries, sort, cx)),
        }
    }

    fn follow_editor_text(
        &mut self,
        id: SnapshotId,
        bytes: usize,
        buffer: &Buffer,
        cx: &Context,
    ) -> Step {
        let latest = self.render.latest().and_then(ShownSource::snapshot_id);
        let current = !self.render.forgotten && latest == Some(&id);
        if current && !self.render.stale {
            self.render.cancel_pending();
            return Step::default();
        }
        let too_large = bytes > cx.live_max;
        // The first render of a file comes at once; later ones wait for a pause in typing.
        let at_once = current || too_large || latest.is_none_or(|s| s.uri != id.uri);
        let source = Identity::Editor(id.clone());
        if self
            .render
            .pending
            .as_ref()
            .is_none_or(|p| p.source != source)
        {
            let wait = if at_once {
                Duration::ZERO
            } else {
                live_debounce(bytes)
            };
            let due = cx.now + wait;
            self.render.pending = Some(Pending { source, due });
        }
        if !self.due(cx.now) {
            return Step::default();
        }
        let uri = id.uri.clone();
        if too_large {
            let entry = Entry::new(uri, EntryKind::File);
            let token = self
                .begin(ShownSource::Snapshot { id, text: None }, vec![entry], cx)
                .token;
            self.finish(
                token,
                Body::Static(Arc::new(Content::Error(format!(
                    "Live preview is off for unsaved text over {} MiB. Save to see the file.",
                    cx.live_max >> 20
                )))),
            );
            return Step {
                changed: true,
                request: None,
            };
        }
        let snapshot = {
            let buffer = buffer.clone();
            let write = move || buffer.to_text();
            Arc::new(SnapshotVfs::new(uri, bytes, write))
        };
        let entry = snapshot.entry();
        let source = ShownSource::Snapshot {
            id,
            text: Some(snapshot),
        };
        Step {
            changed: true,
            request: Some(self.begin(source, vec![entry], cx)),
        }
    }

    fn due(&self, now: Instant) -> bool {
        self.render.pending.as_ref().is_some_and(|p| p.due <= now)
    }

    /// Render `entries` from disk now (a reload, or a folder the user scans again).
    pub(crate) fn render_now(
        &mut self,
        entries: Vec<Entry>,
        sort: Option<SortSpec>,
        cx: &Context,
    ) -> Request {
        let keys = entries
            .iter()
            .map(|e| DiskKey::new(e, cx.recursive, cx.show_hidden))
            .collect();
        self.render.sort = sort;
        self.begin(ShownSource::Disk(keys), entries, cx)
    }

    /// Every render starts here. The same files keep their old view until the new one comes.
    fn begin(&mut self, source: ShownSource, entries: Vec<Entry>, cx: &Context) -> Request {
        if let Some(view) = self.log() {
            self.render.log = Some(LogSettings {
                filter: view.filter.clone(),
                chronological: view.chronological,
                expand_all: view.expand_all,
                columns: view.columns,
            });
        }
        let first = entries.first();
        let other_file = self.subject.as_ref().map(|e| &e.uri) != first.map(|e| &e.uri);
        if let Some(entry) = first {
            self.file.keep_for(&entry.uri);
        }
        if !same_files(&self.subjects, &entries) || matches!(self.body, Body::Empty) {
            self.body = Body::Loading;
        }
        if matches!(self.body, Body::Loading) {
            self.render.shown = None;
        }
        if self
            .subjects
            .iter()
            .map(|e| &e.uri)
            .ne(entries.iter().map(|e| &e.uri))
        {
            self.render.window = cx.log_tail.min(crate::content_multi::MAX_WINDOW);
        }
        self.subject = first.cloned();
        self.subjects = entries.clone();
        let snapshot = match &source {
            ShownSource::Snapshot { text, .. } => text.clone(),
            ShownSource::Disk(_) => None,
        };
        let scan = ScanCancel::default();
        let cancelled = scan.0.clone();
        let render = &mut self.render;
        render.asked = Some(source);
        render.token = next_token();
        render.scan = Some(scan);
        render.pending = None;
        render.stale = false;
        render.forgotten = false;
        render.updates_available = false;
        Request {
            token: render.token,
            entries,
            // What a folder shows has no meaning for a text.
            recursive: cx.recursive && snapshot.is_none(),
            show_hidden: cx.show_hidden && snapshot.is_none(),
            snapshot,
            window: render.window,
            other_file,
            cancelled,
        }
    }

    /// The pane is about to show something else: players and scans stop right away.
    fn move_on(&mut self) {
        self.audio = None;
        self.video = None;
        self.render.moving = true;
        self.render.scan = None;
        let half_scanned = matches!(&self.body, Body::Static(c)
            if matches!(&**c, Content::Dir(d) if d.scanning));
        let under_way = self.render.asked.take().is_some();
        if under_way || half_scanned || matches!(self.body, Body::Loading) {
            // Given up: back on it before the pause is over, it starts again.
            self.render.token = 0;
            self.render.forgotten = true;
        }
    }

    /// Stops the running folder scan and keeps its totals so far, marked as stopped; `false`
    /// when no scan is on screen. Who shares the scan still gets the rest.
    pub(crate) fn stop_scan(&mut self) -> bool {
        let Body::Static(content) = &self.body else {
            return false;
        };
        let Content::Dir(doc) = &**content else {
            return false;
        };
        if !doc.scanning {
            return false;
        }
        let stopped = Content::Dir(fm_content::DirDoc {
            scanning: false,
            stopped: true,
            ..doc.clone()
        });
        self.body = Body::Static(Arc::new(stopped));
        self.render.scan = None;
        self.render.token = 0;
        true
    }

    /// The pane stays on what it shows (unsaved edits or PDF changes).
    pub(crate) fn hold(&mut self) {
        self.render.cancel_pending();
    }

    /// What the pane shows changed (a folder's content, a preference, an archive's password):
    /// render it again in place.
    pub(crate) fn mark_changed(&mut self) {
        self.render.stale = true;
    }

    /// The editor saved the shown file. A live preview already has the text.
    pub(crate) fn file_saved(&mut self) {
        if !self.render.latest().is_some_and(ShownSource::is_snapshot) {
            self.render.stale = true;
            self.render.forgotten = true;
        }
    }

    /// The pane follows another pane from now on.
    pub(crate) fn source_changed(&mut self) {
        self.render.cancel_pending();
        // A snapshot never looks like the file on disk, so it needs no forgetting.
        if !self.render.latest().is_some_and(ShownSource::is_snapshot) {
            self.render.forgotten = true;
        }
    }

    /// Read more of each file of a combined log view.
    pub(crate) fn grow_window(&mut self) -> Result<(), FmError> {
        let max = crate::content_multi::MAX_WINDOW;
        if self.render.window >= max {
            return Err(FmError::InvalidParams("The combined preview window is full; select fewer files to search a larger window per file.".into()));
        }
        self.render.window = (self.render.window + LogLimits::default().chunk).min(max);
        self.render.stale = true;
        Ok(())
    }

    /// Another reading of the file on screen replaces the view (a table with other options);
    /// a render under way is given up, but its newer source is used.
    pub(crate) fn read_again(&mut self) -> u64 {
        if let Some(source) = self.render.asked.take() {
            self.render.shown = Some(source);
        }
        self.render.token = next_token();
        self.body = Body::Loading;
        self.render.token
    }

    /// Shows a file the app just wrote (a saved PDF) in place of the cursor's file; the
    /// source stays the cursor's, so the next cursor move replaces it as usual.
    pub(crate) fn show_saved(&mut self, entry: Entry, body: Body) {
        self.hold();
        self.render.token = 0;
        self.subjects = vec![entry.clone()];
        self.subject = Some(entry);
        self.body = body;
    }

    /// The token for work on what is on screen (following a log, a sharper picture).
    pub(crate) fn token(&self) -> u64 {
        self.render.token
    }

    /// Whether a result with `token` still counts.
    pub(crate) fn is_current(&self, token: u64) -> bool {
        token != 0 && self.render.token == token
    }

    /// Takes the content of render `token`: `true` when it is the one waited for, and then
    /// the caller shows it.
    pub(crate) fn accept(&mut self, token: u64) -> bool {
        if !self.is_current(token) {
            return false;
        }
        if let Some(source) = self.render.asked.take() {
            self.render.shown = Some(source);
        }
        if !self.waiting() {
            self.render.moving = false;
        }
        true
    }

    /// Shows `body` as the result of render `token`, unless the slot has moved on.
    pub(crate) fn finish(&mut self, token: u64, body: Body) {
        if self.accept(token) {
            self.body = body;
        }
    }

    /// The source of what is on screen, else of the render under way.
    pub(super) fn source(&self) -> Option<&ShownSource> {
        self.render.shown.as_ref().or(self.render.asked.as_ref())
    }

    pub(crate) fn log_settings(&self) -> Option<&LogSettings> {
        self.render.log.as_ref()
    }

    /// Asks for a sharper picture once per render, and only of a settled view.
    pub(crate) fn ask_full_image(&mut self) -> bool {
        let render = &mut self.render;
        if render.full_image == Some(render.token)
            || render.pending.is_some()
            || render.asked.is_some()
        {
            return false;
        }
        render.full_image = Some(render.token);
        true
    }

    /// Several files are shown and some changed; the view stays until the user reloads.
    pub fn updates_available(&self) -> bool {
        self.render.updates_available
    }

    /// A render is waiting for its moment.
    pub(crate) fn waiting(&self) -> bool {
        self.render.pending.is_some()
    }

    pub(crate) fn playback_ready(&self) -> bool {
        !self.waiting() && !self.render.moving
    }

    /// Something is still to come: the app keeps polling.
    pub(crate) fn busy(&self) -> bool {
        self.waiting()
            || self.render.asked.is_some()
            || matches!(self.body, Body::Loading)
            || self.loading_rest()
            || self.log().is_some_and(|l| l.is_busy() || l.follow)
            || self.table().is_some_and(|t| t.is_busy())
    }
}

#[cfg(test)]
mod tests;
