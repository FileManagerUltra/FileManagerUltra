//! Content panes (capabilities `preview-pane`, `pane-types`): which file a preview shows,
//! the off-thread rendering, log follow/filter jobs and the `content.*` commands.
//!
//! The UI reads [`ContentSlot`]s and dispatches commands; every read of file content runs
//! on a job lane and reports back through the hub's inbox, drained by `Session::poll`.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant, SystemTime};

use fm_content::log::{
    self, FollowUpdate, Level, LogDoc, LogFilter, LogLimits, apply_filter, parse_bound,
};
use fm_content::{Content, Limits};
use fm_layout::{Axis, ContentSource, PaneId, PaneKind};
use fm_vfs::{Entry, EntryKind, FmError, Vfs, VfsUri};

use crate::backends::lane_for;
use crate::file_cmds::object;
use crate::registry::{CommandSpec, Params};
use crate::session::Session;

/// Selection changes settle this long before a preview is rendered.
pub const DEBOUNCE: Duration = Duration::from_millis(120);
/// Follow re-checks the file this often.
/// A render that takes longer is abandoned with an error card.
pub const RENDER_BUDGET: Duration = Duration::from_secs(15);

/// Sets its flag on drop, so a replaced or removed slot stops its scan thread.
#[derive(Debug, Default)]
pub(crate) struct ScanCancel(Arc<std::sync::atomic::AtomicBool>);

impl Drop for ScanCancel {
    fn drop(&mut self) {
        self.0.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Zoom {
    Fit,
    Actual,
    Scale(f32),
}

/// A parsed log plus the user's view of it.
#[derive(Debug)]
pub struct LogView {
    pub doc: Arc<RwLock<LogDoc>>,
    pub filter: LogFilter,
    /// Indices passing the filter; `None` shows every record.
    pub filtered: Option<Arc<Vec<u32>>>,
    pub filter_error: Option<String>,
    pub follow: bool,
    pub columns: bool,
    pub expand_all: bool,
    pub expanded: HashSet<u64>,
    /// Bumped whenever the document changed (append, earlier chunk, reload).
    pub rev: u64,
    /// Multi-file source ranges in the concatenated document.
    pub sources: Vec<crate::content_multi::SourceRange>,
    pub chronological: bool,
    pub window_bytes: u64,
    busy: bool,
    next_follow: Instant,
    filter_rev: u64,
}

impl LogView {
    pub fn record_source(&self, index: usize) -> Option<&crate::content_multi::SourceRange> {
        let source = self.sources.get(
            self.sources
                .partition_point(|source| source.records.end <= index),
        )?;
        source.records.contains(&index).then_some(source)
    }

    pub fn record_key(&self, index: usize, record: &log::LogRecord) -> u64 {
        use std::hash::{Hash, Hasher};
        let Some(source) = self.record_source(index) else {
            return record.key();
        };
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        source.entry.uri.hash(&mut hash);
        record.key().hash(&mut hash);
        hash.finish()
    }

    pub(crate) fn new(doc: LogDoc) -> Self {
        Self {
            doc: Arc::new(RwLock::new(doc)),
            filter: LogFilter::default(),
            filtered: None,
            filter_error: None,
            follow: false,
            columns: true,
            expand_all: false,
            expanded: HashSet::new(),
            rev: 0,
            sources: Vec::new(),
            chronological: false,
            window_bytes: LogLimits::default().initial_tail,
            busy: false,
            next_follow: Instant::now(),
            filter_rev: 0,
        }
    }

    pub fn is_busy(&self) -> bool {
        self.busy
    }

    pub(crate) fn reschedule_follow(&mut self) {
        self.next_follow = Instant::now();
    }
}

#[derive(Debug)]
pub enum Body {
    Empty,
    Loading,
    Static(Arc<Content>),
    Log(Box<LogView>),
    Grid(Vec<(Entry, Arc<Content>)>),
    /// Delimited text as a live table (rows read in the background).
    Table(Box<crate::content_table::TableView>),
}

type Key = (VfsUri, Option<SystemTime>, Option<u64>, bool, bool);

fn key_of(e: &Entry, recursive: bool, show_hidden: bool) -> Key {
    (e.uri.clone(), e.modified, e.size, recursive, show_hidden)
}

/// Where a text preview is scrolled to, so Edit mode can open at the same place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PreviewTop {
    /// The first visible line, 0-based, when the preview shows the file's own lines
    /// (text, source views, raw structured data).
    Line(usize),
    /// How far down the view is, 0.0–1.0, when lines do not match the file (rendered
    /// Markdown, pretty-printed data).
    Fraction(f32),
}

#[derive(Debug)]
pub struct ContentSlot {
    /// What the body is about.
    pub subject: Option<Entry>,
    pub subjects: Vec<Entry>,
    pub body: Body,
    pub pretty: bool,
    /// Show a Markdown file's text instead of its rendered document.
    pub source: bool,
    /// Wrapping set by hand for this pane; `None` follows `Prefs::content_wrap`.
    pub wrap: Option<bool>,
    pub zoom: Zoom,
    /// Magnification for this pane's content, separate from image fit mode and UI zoom.
    pub scale: f32,
    /// Quarter turns clockwise the user gave the shown picture, with the file it is for.
    pub(crate) turn: Option<(VfsUri, u8)>,
    /// Mermaid blocks (code-block indices) the user switched to their source, with the file
    /// they are for.
    pub(crate) diagram_source: Option<(VfsUri, Vec<usize>)>,
    pub find: crate::content_find_cmds::Find,
    /// Directory thumbnail grid instead of the summary card.
    pub thumbs: bool,
    /// Index into [`fm_content::thumbs::EDGES`].
    pub thumb_size: usize,
    /// Order of the thumbnail grid.
    pub thumb_sort: fm_content::arrange::ThumbSort,
    /// Recursive grids: headings per subfolder instead of one flat list.
    pub thumb_group: bool,
    /// Entries the grid last asked for: `(first, count)`.
    pub thumb_window: Option<(usize, usize)>,
    /// Playback of a video shown by this pane.
    pub video: Option<crate::video_cmds::VideoState>,
    pub audio: Option<crate::content_audio_cmds::AudioState>,
    /// View state of a shown PDF (pages, fit, colours, Fill & Sign).
    pub pdf: Option<crate::pdf_view::PdfView>,
    /// The Files pane being previewed (for the header).
    pub target: Option<PaneId>,
    /// Something changed inside the previewed folder; re-render it in place.
    pub stale: bool,
    /// Multi-file content changed; keep the loaded view until the user reloads.
    pub updates_available: bool,
    /// Where the preview of which file is scrolled to; the UI writes it every frame.
    pub view_top: Option<(VfsUri, PreviewTop)>,
    /// A line (0-based) out of a number of lines the preview of the file should scroll to
    /// once; set when Edit mode closes so the preview opens where the editor was.
    pub reveal: Option<(VfsUri, usize, usize)>,
    pub(crate) token: u64,
    /// The render (token) a sharper decode of its downscaled picture was asked for; one
    /// request per picture.
    full_image: Option<u64>,
    key: Option<Vec<Key>>,
    /// Stops a running recursive folder scan when the slot moves on or is dropped.
    scan: Option<ScanCancel>,
    pending: Option<(Vec<Entry>, Instant)>,
    multi_window: u64,
    saved_log: Option<(LogFilter, bool, bool, bool)>,
    source_sort: Option<fm_layout::SortSpec>,
    /// Live preview of an editor's unsaved text (capability `text-editor`).
    pub(crate) live: Option<crate::editor_live::LiveState>,
}

impl ContentSlot {
    /// The pane shows a finished recursive folder summary (what `content.rescan` renews).
    pub fn shows_finished_folder_scan(&self) -> bool {
        matches!(&self.body, Body::Static(c)
            if matches!(c.as_ref(), Content::Dir(d) if d.recursive && !d.scanning))
    }

    /// The one file this pane shows: the only selected item, else the subject. `None`
    /// for several files at once.
    pub fn single_subject(&self) -> Option<&Entry> {
        match self.subjects.as_slice() {
            [one] => Some(one),
            [] => self.subject.as_ref(),
            _ => None,
        }
    }

    /// Whether long lines wrap: this pane's own choice, else on for text with a line longer
    /// than 4 000 characters (shown whole only when wrapped), else the preference `default`.
    pub fn wraps(&self, default: bool) -> bool {
        self.wrap
            .unwrap_or_else(|| default || self.has_long_lines())
    }

    /// The shown text is the first part of a large file whose rest is still being read.
    pub fn loading_rest(&self) -> bool {
        match &self.body {
            Body::Static(content) => match content.as_ref() {
                Content::Text(doc) => doc.loading,
                Content::Structured(doc) => doc.raw.loading,
                _ => false,
            },
            _ => false,
        }
    }

    /// The shown text has a line split over several rows.
    fn has_long_lines(&self) -> bool {
        let Body::Static(content) = &self.body else {
            return false;
        };
        match content.as_ref() {
            Content::Text(doc) => doc.has_long_lines(),
            // Pretty re-indents a one-line file into short lines: those decide, not the file's.
            Content::Structured(doc) => match (&doc.pretty, self.pretty) {
                (Ok(pretty), true) => pretty.has_long_lines(),
                _ => doc.raw.has_long_lines(),
            },
            _ => false,
        }
    }

    pub(crate) fn playback_ready(&self) -> bool {
        self.pending.is_none()
    }

    pub(crate) fn new() -> Self {
        Self {
            subject: None,
            subjects: Vec::new(),
            view_top: None,
            reveal: None,
            body: Body::Empty,
            pretty: false,
            source: false,
            wrap: None,
            zoom: Zoom::Fit,
            scale: 1.0,
            turn: None,
            diagram_source: None,
            find: Default::default(),
            thumbs: false,
            thumb_size: 0,
            thumb_sort: Default::default(),
            thumb_group: true,
            thumb_window: None,
            video: None,
            audio: None,
            pdf: None,
            target: None,
            stale: false,
            updates_available: false,
            token: 0,
            full_image: None,
            key: None,
            scan: None,
            pending: None,
            multi_window: LogLimits::default().initial_tail,
            saved_log: None,
            source_sort: None,
            live: None,
        }
    }

    /// Quarter turns clockwise (0-3) to show the current picture with; another file starts
    /// upright again.
    /// Mermaid blocks of the current document shown as source instead of a diagram; another
    /// file starts with every diagram drawn.
    pub fn diagram_sources(&self) -> &[usize] {
        match (&self.diagram_source, &self.subject) {
            (Some((uri, blocks)), Some(subject)) if *uri == subject.uri => blocks,
            _ => &[],
        }
    }

    pub fn image_turns(&self) -> u8 {
        match (&self.turn, &self.subject) {
            (Some((uri, turns)), Some(subject)) if *uri == subject.uri => *turns,
            _ => 0,
        }
    }

    pub fn log(&self) -> Option<&LogView> {
        match &self.body {
            Body::Log(l) => Some(l),
            _ => None,
        }
    }

    pub(crate) fn log_mut(&mut self) -> Option<&mut LogView> {
        match &mut self.body {
            Body::Log(l) => Some(l),
            _ => None,
        }
    }

    pub fn table(&self) -> Option<&crate::content_table::TableView> {
        match &self.body {
            Body::Table(t) => Some(t),
            _ => None,
        }
    }

    pub(crate) fn table_mut(&mut self) -> Option<&mut crate::content_table::TableView> {
        match &mut self.body {
            Body::Table(t) => Some(t),
            _ => None,
        }
    }

    /// Show a file the app just wrote (a saved PDF) in place of the cursor's file; the
    /// render key stays the cursor's, so the next cursor move replaces it as usual.
    pub(crate) fn show_saved(&mut self, entry: Entry, body: Body) {
        self.pending = None;
        self.token = 0;
        self.subjects = vec![entry.clone()];
        self.subject = Some(entry);
        self.body = body;
    }

    fn busy(&self) -> bool {
        self.pending.is_some()
            || self.live.as_ref().is_some_and(|l| l.due.is_some())
            || matches!(self.body, Body::Loading)
            || self.loading_rest()
            || self.log().is_some_and(|l| l.busy || l.follow)
            || self.table().is_some_and(|t| t.is_busy())
    }
}

#[derive(Debug)]
pub(crate) enum Msg {
    BatchRendered {
        pane: PaneId,
        token: u64,
        body: Body,
    },
    Rendered {
        pane: PaneId,
        token: u64,
        /// Boxed: a preview is much larger than the other messages.
        content: Box<Content>,
    },
    LogDone {
        pane: PaneId,
        token: u64,
        changed: bool,
    },
    Filtered {
        pane: PaneId,
        token: u64,
        rev: u64,
        result: Result<Vec<u32>, String>,
    },
}

#[derive(Debug, Default)]
pub struct ContentHub {
    pub slots: HashMap<PaneId, ContentSlot>,
    pub(crate) inbox: Arc<Mutex<Vec<Msg>>>,
    next_token: u64,
    /// Most bytes of a text file a preview holds, if not the default 1 GiB (tests shrink it
    /// to exercise parts of a large file).
    pub text_part_bytes: Option<usize>,
    /// Slow recursive folder scans kept for reuse; the scan threads add to it.
    pub scans: Arc<Mutex<crate::dir_scan_cache::ScanCache>>,
}

impl ContentHub {
    pub fn slot(&self, pane: PaneId) -> Option<&ContentSlot> {
        self.slots.get(&pane)
    }

    pub fn is_busy(&self) -> bool {
        self.slots.values().any(ContentSlot::busy)
    }

    /// Limits of a single-file preview.
    pub(crate) fn limits(&self) -> Limits {
        let mut limits = Limits::default();
        if let Some(bytes) = self.text_part_bytes {
            limits.text_view_bytes = bytes;
        }
        limits
    }

    pub(crate) fn token(&mut self) -> u64 {
        self.next_token += 1;
        self.next_token
    }

    pub(crate) fn push(inbox: &Arc<Mutex<Vec<Msg>>>, msg: Msg) {
        if let Ok(mut g) = inbox.lock() {
            g.push(msg);
        }
    }
}

/// Run `work` on its own thread; give up after `budget` so a hostile file cannot hold
/// the lane (the abandoned thread ends when its work does).
pub fn run_budgeted<T: Send + 'static>(
    budget: Duration,
    work: impl FnOnce() -> T + Send + 'static,
) -> Option<T> {
    let (tx, rx) = crossbeam_channel::bounded(1);
    std::thread::Builder::new()
        .name("fm-content".into())
        .spawn(move || {
            let _ = tx.send(work());
        })
        .ok()?;
    rx.recv_timeout(budget).ok()
}

impl Session {
    fn content_entries(&mut self, pane: PaneId) -> Vec<Entry> {
        let Some(state) = self.layout.state(pane) else {
            return Vec::new();
        };
        if state.listing.selected_count() > 0
            && let Some((entries, ix)) = self.pane_view(pane)
            && let Some(state) = self.layout.state(pane)
        {
            return ix
                .order
                .iter()
                .filter_map(|i| entries.get(*i as usize))
                .filter(|e| state.listing.is_selected(&e.name))
                .take(crate::content_multi::MAX_SOURCES + 1)
                .cloned()
                .collect();
        }
        self.cursor_entry(pane).into_iter().collect()
    }

    /// The entry under the cursor of Files pane `pane` (`None` on `..` or when empty).
    /// On `.` this is the pane's own folder, so a following Content pane shows the folder.
    pub(crate) fn cursor_entry(&mut self, pane: PaneId) -> Option<Entry> {
        let (on_current, on_parent, row, location) = {
            let state = self.layout.state(pane)?;
            (
                state.listing.on_current,
                state.listing.on_parent,
                state.listing.focused_row,
                state.location.clone(),
            )
        };
        if on_parent {
            return None;
        }
        if on_current {
            let mut entry = Entry::new(location, EntryKind::Dir);
            entry.name = ".".to_string();
            return Some(entry);
        }
        let (entries, ix) = self.pane_view(pane)?;
        let i = *ix.order.get(row)?;
        // A name no path can carry is never previewed (its uri does not name the file).
        entries
            .get(i as usize)
            .filter(|e| e.meta.unusable.is_none())
            .cloned()
    }

    /// Follow selections, drop slots of vanished panes, and start due jobs. Called from
    /// `poll`; returns whether anything observable changed.
    pub(crate) fn refresh_contents(&mut self) -> bool {
        self.layout.touch_files_focus();
        let contents: Vec<PaneId> = self
            .layout
            .states
            .iter()
            .filter(|(_, s)| s.kind == PaneKind::Content)
            .map(|(id, _)| *id)
            .collect();
        let mut changed = false;
        let before = self.contents.slots.len();
        let parked = crate::workspace::background_panes(&self.workspaces);
        self.contents
            .slots
            .retain(|id, _| contents.contains(id) || parked.contains(id));
        changed |= before != self.contents.slots.len();
        let now = Instant::now();
        for pane in contents {
            if let Some(src) = self.layout.content_editor_source(pane) {
                changed |= self.live_preview_tick(pane, src, now);
                continue;
            }
            // Back from a live preview (focus left the editor): render from disk again.
            if let Some(slot) = self.contents.slots.get_mut(&pane)
                && slot.live.take().is_some()
            {
                slot.key = None;
                changed = true;
            }
            if let Some(git) = self.layout.content_git_source(pane) {
                let desired: Vec<Entry> = self
                    .git_selected_entry(git)
                    .map(|(entry, _)| entry)
                    .into_iter()
                    .collect();
                let slot = self
                    .contents
                    .slots
                    .entry(pane)
                    .or_insert_with(ContentSlot::new);
                slot.target = Some(git);
                changed |= self.advance_slot(pane, desired, now);
                continue;
            }
            let target = self.layout.content_target(pane);
            if target.is_some_and(|target| !self.pane_view_ready(target))
                && self
                    .contents
                    .slots
                    .get(&pane)
                    .is_some_and(|slot| slot.subjects.len() > 1 && slot.target == target)
            {
                continue;
            }
            let desired = target.map(|t| self.content_entries(t)).unwrap_or_default();
            let slot = self
                .contents
                .slots
                .entry(pane)
                .or_insert_with(ContentSlot::new);
            slot.target = target;
            changed |= self.advance_slot(pane, desired, now);
        }
        changed |= self.drain_contents();
        changed |= self.thumbs.take_changed();
        changed |= self.video_tick();
        changed |= self.audio_content_tick();
        self.reconcile_audio_owner();
        changed
    }

    /// `dir` changed on disk: folder previews showing it (or a folder above it, when
    /// recursive) re-render in place without flashing a spinner.
    pub(crate) fn dir_changed(&mut self, dir: &VfsUri) {
        self.editor_dir_changed(dir);
        if let Ok(mut scans) = self.contents.scans.lock() {
            scans.changed(dir);
        }
        for slot in self.contents.slots.values_mut() {
            let Some(subject) = slot.subject.as_ref().filter(|e| e.is_dir_like()) else {
                continue;
            };
            let mut at = Some(dir.clone());
            while let Some(d) = at {
                if d == subject.uri {
                    slot.stale = true;
                    break;
                }
                at = d.parent();
            }
        }
    }

    /// The editor saved `uri`: Content panes showing it render it again in place.
    pub(crate) fn invalidate_content_of(&mut self, uri: &VfsUri) {
        for slot in self.contents.slots.values_mut() {
            if slot.subjects.iter().any(|e| e.uri == *uri) {
                slot.stale = true;
                slot.key = None;
            }
        }
    }

    pub(crate) fn advance_slot(&mut self, pane: PaneId, desired: Vec<Entry>, now: Instant) -> bool {
        if self.editor_holds(pane, &desired) {
            // Unsaved edits keep the pane on its file (capability `text-editor`).
            if let Some(slot) = self.contents.slots.get_mut(&pane) {
                slot.pending = None;
            }
            return false;
        }
        let mut changed = false;
        let recursive = self.prefs.recursive_content;
        let show_hidden = self.show_hidden;
        let Some(slot) = self.contents.slots.get_mut(&pane) else {
            return false;
        };
        if slot
            .pdf
            .as_ref()
            .is_some_and(crate::pdf_view::PdfView::holds)
        {
            // Unsaved PDF changes keep the pane on its document (design D12).
            slot.pending = None;
            return false;
        }
        match desired.as_slice() {
            [] => {
                if slot.key.is_some() || slot.pending.is_some() {
                    slot.key = None;
                    slot.scan = None;
                    slot.pending = None;
                    slot.subject = None;
                    slot.subjects.clear();
                    slot.body = Body::Empty;
                    slot.pretty = false;
                    slot.source = false;
                    slot.thumb_window = None;
                    slot.token = 0;
                    slot.saved_log = None;
                    slot.updates_available = false;
                    changed = true;
                }
            }
            entries => {
                let keys: Vec<_> = entries
                    .iter()
                    .map(|e| key_of(e, recursive, show_hidden))
                    .collect();
                let same_subject = slot
                    .subjects
                    .iter()
                    .map(|e| &e.uri)
                    .eq(entries.iter().map(|e| &e.uri));
                let same_log = entries.len() == 1 && slot.log().is_some() && same_subject;
                let source_sort = slot
                    .target
                    .and_then(|target| self.layout.state(target))
                    .map(|state| state.listing.sort.clone());
                let same_selection = slot.subjects.len() == entries.len()
                    && slot
                        .subjects
                        .iter()
                        .all(|source| entries.iter().any(|entry| entry.uri == source.uri));
                let keep_multi = entries.len() > 1
                    && same_selection
                    && source_sort == slot.source_sort
                    && (matches!(slot.body, Body::Log(_) | Body::Grid(_))
                        || (matches!(slot.body, Body::Loading) && slot.token != 0));
                if slot.stale && same_subject {
                    if slot.pending.is_none() {
                        slot.pending = Some((desired, now));
                    }
                } else if keep_multi {
                    if slot.key.as_ref() != Some(&keys) && !slot.updates_available {
                        slot.updates_available = true;
                        changed = true;
                    }
                    slot.pending = None;
                } else if (slot.key.as_ref() == Some(&keys)
                    && (slot.token != 0 || !matches!(slot.body, Body::Loading)))
                    || same_log
                {
                    slot.pending = None;
                } else if slot.pending.as_ref().map(|(p, _)| {
                    p.iter()
                        .map(|e| key_of(e, recursive, show_hidden))
                        .collect::<Vec<_>>()
                }) != Some(keys)
                {
                    slot.pending = Some((desired, now + DEBOUNCE));
                    // The cursor moved on: stop the old folder scan right away.
                    slot.scan = None;
                    slot.audio = None;
                    slot.video = None;
                    if matches!(slot.body, Body::Loading) {
                        slot.token = 0;
                    }
                }
            }
        }
        let due = self
            .contents
            .slots
            .get(&pane)
            .and_then(|s| s.pending.as_ref())
            .is_some_and(|(_, at)| *at <= now);
        if due {
            changed |= self.start_render(pane);
        }
        changed |= self.tick_log(pane, now);
        changed
    }

    fn start_render(&mut self, pane: PaneId) -> bool {
        let token = self.contents.token();
        let recursive = self.prefs.recursive_content;
        let show_hidden = self.show_hidden;
        let log_limits = self.prefs.log_limits();
        let filters = self.prefs.content_filters.clone();
        let Some(slot) = self.contents.slots.get_mut(&pane) else {
            return false;
        };
        let Some((entries, _)) = slot.pending.take() else {
            return false;
        };
        let Some(entry) = entries.first().cloned() else {
            return false;
        };
        crate::diag::count(crate::diag::Counter::ContentRenders);
        let refresh = slot.stale
            && slot.subjects.len() == entries.len()
            && slot
                .subjects
                .iter()
                .all(|source| entries.iter().any(|entry| entry.uri == source.uri));
        if let Some(view) = slot.log() {
            slot.saved_log = Some((
                view.filter.clone(),
                view.chronological,
                view.expand_all,
                view.columns,
            ));
        }
        slot.stale = false;
        slot.updates_available = false;
        slot.source_sort = slot
            .target
            .and_then(|target| self.layout.state(target))
            .map(|state| state.listing.sort.clone());
        if slot.subject.as_ref().is_none_or(|s| s.uri != entry.uri) {
            slot.pretty = false;
            slot.source = false;
            slot.thumb_window = None;
            self.thumbs.cancel(pane);
        }
        slot.token = token;
        slot.scan = None;
        if slot
            .subjects
            .iter()
            .map(|e| &e.uri)
            .ne(entries.iter().map(|e| &e.uri))
        {
            slot.multi_window = log_limits
                .initial_tail
                .min(crate::content_multi::MAX_WINDOW);
        }
        slot.key = Some(
            entries
                .iter()
                .map(|e| key_of(e, recursive, show_hidden))
                .collect(),
        );
        slot.subjects = entries.clone();
        slot.subject = Some(entry.clone());
        if !refresh {
            slot.body = Body::Loading;
        }
        if entries.iter().any(|source| {
            source.uri.scheme() != entry.uri.scheme()
                || source.uri.authority() != entry.uri.authority()
        }) {
            slot.body = Body::Static(Arc::new(Content::Error(
                "Select files from a single filesystem or server for a combined preview.".into(),
            )));
            return true;
        }
        let vfs = match self.backends.require(&entry.uri) {
            Ok(v) => v,
            Err(e) => {
                slot.body = Body::Static(Arc::new(Content::Error(e.to_string())));
                return true;
            }
        };
        let inbox = self.contents.inbox.clone();
        let mut limits = Limits::default();
        if let Some(bytes) = self.contents.text_part_bytes {
            limits.text_view_bytes = bytes;
        }
        let budget = self.prefs.content_budget();
        if entries.len() > 1 {
            let window = slot.multi_window;
            if entries.len() > crate::content_multi::MAX_SOURCES {
                slot.body = Body::Static(Arc::new(Content::Error(format!(
                    "Select at most {} files for a combined preview.",
                    crate::content_multi::MAX_SOURCES
                ))));
                return true;
            }
            let cancel = ScanCancel::default();
            let flag = cancel.0.clone();
            slot.scan = Some(cancel);
            self.jobs.submit(lane_for(entry.uri.scheme()), move |_ctx| {
                let body = crate::content_multi::render(
                    vfs,
                    entries,
                    window,
                    flag.clone(),
                    filters,
                    budget,
                );
                if !flag.load(std::sync::atomic::Ordering::Relaxed) {
                    ContentHub::push(&inbox, Msg::BatchRendered { pane, token, body });
                }
                Ok(())
            });
            return true;
        }
        if recursive && entry.is_dir_like() && entry.uri.scheme() == fm_vfs::Scheme::File {
            let kept = self
                .contents
                .scans
                .lock()
                .ok()
                .filter(|_| !slot.thumbs)
                .and_then(|mut scans| scans.get(&entry, show_hidden));
            if let Some(content) = kept {
                slot.body = Body::Static(content);
                return true;
            }
            let scans = self.contents.scans.clone();
            // A full scan has no time budget, so it gets its own thread instead of holding a job lane.
            let cancel = ScanCancel::default();
            let flag = cancel.0.clone();
            slot.scan = Some(cancel);
            let spawned = std::thread::Builder::new()
                .name("fm-dirscan".into())
                .spawn(move || {
                    let (progress_inbox, progress_flag) = (inbox.clone(), flag.clone());
                    let progress = move |doc: fm_content::DirDoc| {
                        if !progress_flag.load(std::sync::atomic::Ordering::Relaxed) {
                            ContentHub::push(
                                &progress_inbox,
                                Msg::Rendered {
                                    pane,
                                    token,
                                    content: Box::new(Content::Dir(doc)),
                                },
                            );
                        }
                    };
                    let started = Instant::now();
                    let run = std::panic::AssertUnwindSafe(|| {
                        fm_content::dir::summarize_cancellable(
                            &*vfs,
                            &entry,
                            &Limits::unbounded_scan(),
                            true,
                            show_hidden,
                            Some(&flag),
                            Some(&progress),
                        )
                    });
                    let content = match std::panic::catch_unwind(run) {
                        Ok(Ok(mut doc)) => {
                            let took = started.elapsed();
                            if took >= crate::dir_scan_cache::SLOW_SCAN
                                && !flag.load(std::sync::atomic::Ordering::Relaxed)
                                && let Ok(mut scans) = scans.lock()
                            {
                                let now = SystemTime::now();
                                scans.put(&entry, show_hidden, &mut doc, now, took);
                            }
                            Content::Dir(doc)
                        }
                        Ok(Err(e)) => Content::Error(e.to_string()),
                        Err(_) => Content::Error("the folder scan failed".into()),
                    };
                    if !flag.load(std::sync::atomic::Ordering::Relaxed) {
                        ContentHub::push(
                            &inbox,
                            Msg::Rendered {
                                pane,
                                token,
                                content: Box::new(content),
                            },
                        );
                    }
                });
            if spawned.is_err() {
                slot.scan = None;
                slot.body = Body::Static(Arc::new(Content::Error(
                    "could not start the folder scan".into(),
                )));
            }
            return true;
        }
        self.jobs.submit(lane_for(entry.uri.scheme()), move |_ctx| {
            let job = RenderJob {
                vfs,
                entry,
                limits,
                recursive,
                show_hidden,
                logs: log_limits,
                filters,
            };
            render_progressive(job, budget, move |content| {
                ContentHub::push(
                    &inbox,
                    Msg::Rendered {
                        pane,
                        token,
                        content: Box::new(content),
                    },
                );
            });
            Ok(())
        });
        true
    }

    /// Start a follow poll when due.
    fn tick_log(&mut self, pane: PaneId, now: Instant) -> bool {
        let Some(slot) = self.contents.slots.get_mut(&pane) else {
            return false;
        };
        if slot.pending.is_some() {
            return false;
        }
        let (Some(entry), token) = (slot.subject.clone(), slot.token) else {
            return false;
        };
        let Some(view) = slot.log_mut() else {
            return false;
        };
        if !view.follow || view.busy || now < view.next_follow {
            return false;
        }
        let Ok(vfs) = self.backends.require(&entry.uri) else {
            return false;
        };
        view.busy = true;
        view.next_follow = now + self.prefs.log_poll();
        let doc = view.doc.clone();
        let inbox = self.contents.inbox.clone();
        let lim = self.prefs.log_limits();
        self.jobs.submit(lane_for(entry.uri.scheme()), move |_ctx| {
            let limits = Limits::default();
            let update = match doc.read() {
                Ok(d) => log::follow_poll(&*vfs, &entry, &d, &limits, &lim),
                Err(_) => Ok(FollowUpdate::Unchanged),
            };
            let changed = match update {
                Ok(FollowUpdate::Appended {
                    records,
                    end_offset,
                }) => doc
                    .write()
                    .map(|mut d| d.append(records, end_offset, &lim))
                    .is_ok(),
                Ok(FollowUpdate::Reloaded(fresh)) => doc.write().map(|mut d| *d = *fresh).is_ok(),
                Ok(FollowUpdate::Unchanged) | Err(_) => false,
            };
            ContentHub::push(
                &inbox,
                Msg::LogDone {
                    pane,
                    token,
                    changed,
                },
            );
            Ok(())
        });
        false
    }

    /// Ask for the chunk before the loaded window.
    fn start_earlier(&mut self, pane: PaneId) -> Result<(), FmError> {
        let slot = self.contents.slots.get_mut(&pane).ok_or_else(no_content)?;
        if slot.subjects.len() > 1 {
            if slot.multi_window >= crate::content_multi::MAX_WINDOW {
                return Err(FmError::InvalidParams("The combined preview window is full; select fewer files to search a larger window per file.".into()));
            }
            slot.multi_window = (slot.multi_window + LogLimits::default().chunk)
                .min(crate::content_multi::MAX_WINDOW);
            slot.pending = Some((slot.subjects.clone(), Instant::now()));
            slot.stale = true;
            return Ok(());
        }
        let (Some(entry), token) = (slot.subject.clone(), slot.token) else {
            return Err(no_log());
        };
        let view = slot.log_mut().ok_or_else(no_log)?;
        if view.busy {
            return Ok(());
        }
        let (format, start, held) = {
            let d = view.doc.read().map_err(|_| no_log())?;
            (d.format, d.start_offset, d.bytes)
        };
        if start == 0 {
            return Ok(());
        }
        let vfs = self.backends.require(&entry.uri)?;
        view.busy = true;
        let doc = view.doc.clone();
        let inbox = self.contents.inbox.clone();
        self.jobs.submit(lane_for(entry.uri.scheme()), move |_ctx| {
            let lim = LogLimits::default();
            let changed = match log::read_earlier(&*vfs, &entry, format, start, held, &lim) {
                Ok(chunk) => doc.write().map(|mut d| d.apply_earlier(chunk)).is_ok(),
                Err(_) => false,
            };
            ContentHub::push(
                &inbox,
                Msg::LogDone {
                    pane,
                    token,
                    changed,
                },
            );
            Ok(())
        });
        Ok(())
    }

    /// Recompute the filtered index off-thread.
    fn start_filter(&mut self, pane: PaneId) {
        let token = self.contents.token();
        let Some(slot) = self.contents.slots.get_mut(&pane) else {
            return;
        };
        let slot_token = slot.token;
        let Some(view) = slot.log_mut() else {
            return;
        };
        view.filter_rev = token;
        if view.filter.is_empty() && !view.chronological {
            view.filtered = None;
            view.filter_error = None;
            return;
        }
        let (doc, filter, rev, chronological) = (
            view.doc.clone(),
            view.filter.clone(),
            token,
            view.chronological,
        );
        let inbox = self.contents.inbox.clone();
        self.jobs.submit(crate::jobs::JobLane::Local, move |_ctx| {
            let result = match doc.read() {
                Ok(d) => apply_filter(&d, &filter).map(|mut indices| {
                    if chronological {
                        indices.sort_by_key(|i| {
                            d.records.get(*i as usize).map(|r| (r.ts.is_none(), r.ts))
                        });
                    }
                    indices
                }),
                Err(_) => Err("log is unavailable".to_string()),
            };
            ContentHub::push(
                &inbox,
                Msg::Filtered {
                    pane,
                    token: slot_token,
                    rev,
                    result,
                },
            );
            Ok(())
        });
    }

    fn drain_contents(&mut self) -> bool {
        let msgs: Vec<Msg> = match self.contents.inbox.lock() {
            Ok(mut g) => std::mem::take(&mut *g),
            Err(_) => return false,
        };
        let mut changed = false;
        let mut refilter = Vec::new();
        let mut rewant = Vec::new();
        for msg in msgs {
            match msg {
                Msg::BatchRendered {
                    pane,
                    token,
                    mut body,
                } => {
                    let Some(slot) = self.contents.slots.get_mut(&pane) else {
                        continue;
                    };
                    if slot.token != token {
                        continue;
                    }
                    let settings = slot
                        .log()
                        .map(|view| {
                            (
                                view.filter.clone(),
                                view.chronological,
                                view.expand_all,
                                view.columns,
                            )
                        })
                        .or_else(|| slot.saved_log.clone());
                    if let (Some((filter, chronological, expand, columns)), Body::Log(new)) =
                        (&settings, &mut body)
                    {
                        new.filter = filter.clone();
                        new.chronological = *chronological;
                        new.expand_all = *expand;
                        new.columns = *columns;
                    }
                    slot.body = body;
                    refilter.push(pane);
                    changed = true;
                }
                Msg::Rendered {
                    pane,
                    token,
                    content,
                } => {
                    // A table opens the whole file in the background: it needs the
                    // file's backend, looked up before the slot is borrowed.
                    let table_vfs = match (&*content, self.contents.slots.get(&pane)) {
                        (Content::Table(_), Some(slot)) => {
                            let live = slot.live.as_ref().and_then(|l| l.snapshot());
                            live.or_else(|| {
                                slot.subject.as_ref().and_then(|e| {
                                    self.backends.require(&e.uri).ok().map(|v| (v, e.clone()))
                                })
                            })
                        }
                        _ => None,
                    };
                    let waker = self.tables.waker();
                    let Some(slot) = self.contents.slots.get_mut(&pane) else {
                        continue;
                    };
                    if slot.token != token {
                        continue;
                    }
                    slot.body = match *content {
                        Content::Table(doc) => match table_vfs {
                            Some((vfs, entry)) => Body::Table(Box::new(
                                crate::content_table::TableView::open(vfs, entry, *doc, waker),
                            )),
                            None => Body::Static(Arc::new(Content::Error(
                                "the file's location is no longer available".into(),
                            ))),
                        },
                        Content::Log(doc) => {
                            let mut view = LogView::new(doc);
                            if let Some((filter, _, expand, columns)) = &slot.saved_log {
                                view.filter = filter.clone();
                                view.expand_all = *expand;
                                view.columns = *columns;
                                refilter.push(pane);
                            }
                            Body::Log(Box::new(view))
                        }
                        other => Body::Static(Arc::new(other)),
                    };
                    // New items (after a paste, say) need thumbnails even if the window is unchanged.
                    if let Some(w) = slot.thumb_window {
                        rewant.push((pane, w));
                    }
                    changed = true;
                }
                Msg::LogDone {
                    pane,
                    token,
                    changed: c,
                } => {
                    let Some(slot) = self.contents.slots.get_mut(&pane) else {
                        continue;
                    };
                    if slot.token != token {
                        continue;
                    }
                    if let Some(v) = slot.log_mut() {
                        v.busy = false;
                        if c {
                            v.rev += 1;
                            changed = true;
                            if !v.filter.is_empty() {
                                refilter.push(pane);
                            }
                        }
                    }
                }
                Msg::Filtered {
                    pane,
                    token,
                    rev,
                    result,
                } => {
                    let Some(slot) = self.contents.slots.get_mut(&pane) else {
                        continue;
                    };
                    if slot.token != token {
                        continue;
                    }
                    if let Some(v) = slot.log_mut()
                        && v.filter_rev == rev
                    {
                        match result {
                            Ok(ix) => {
                                v.filtered = Some(Arc::new(ix));
                                v.filter_error = None;
                            }
                            Err(e) => v.filter_error = Some(e),
                        }
                        changed = true;
                    }
                }
            }
        }
        for pane in refilter {
            self.start_filter(pane);
        }
        for (pane, window) in rewant {
            // A vanished backend just means no thumbnails; the listing itself reports errors.
            let _ = crate::thumb_cmds::request(self, pane, window);
        }
        changed
    }

    pub fn content_slot(&self, pane: PaneId) -> Option<&ContentSlot> {
        self.contents.slot(pane)
    }

    /// Decode the shown picture again with its longest side up to `edge` pixels, because it
    /// was downscaled for Fit and is now shown larger (100% or zoomed in). The result
    /// replaces the picture in place; the request is made once per picture and only for a
    /// downscaled still image. Returns whether a decode was started.
    pub(crate) fn content_full_image(&mut self, pane: PaneId, edge: u32) -> Result<bool, FmError> {
        let slot = self.contents.slots.get_mut(&pane).ok_or_else(no_content)?;
        let Body::Static(p) = &slot.body else {
            return Ok(false);
        };
        let Content::Image(img) = &**p else {
            return Ok(false);
        };
        let longest = img.width.max(img.height);
        let original = img.original.0.max(img.original.1);
        if img.frames.len() != 1 || img.format == "svg" || longest >= original || edge <= longest {
            return Ok(false);
        }
        if slot.full_image == Some(slot.token) || slot.pending.is_some() {
            return Ok(false);
        }
        let entry = slot.subject.clone().ok_or_else(no_content)?;
        let vfs = self.backends.require(&entry.uri)?;
        slot.full_image = Some(slot.token);
        let token = slot.token;
        let limits = Limits {
            image_edge: edge.min(original),
            ..Limits::default()
        };
        let recursive = self.prefs.recursive_content;
        let show_hidden = self.show_hidden;
        let log_limits = self.prefs.log_limits();
        let filters = self.prefs.content_filters.clone();
        let budget = self.prefs.content_budget();
        let inbox = self.contents.inbox.clone();
        self.jobs.submit(lane_for(entry.uri.scheme()), move |_ctx| {
            let content = render_budgeted(
                vfs,
                entry,
                limits,
                recursive,
                show_hidden,
                log_limits,
                filters,
                budget,
            );
            // Only a sharper picture replaces the shown one; a failure keeps what is shown.
            if matches!(content, Content::Image(_)) {
                ContentHub::push(
                    &inbox,
                    Msg::Rendered {
                        pane,
                        token,
                        content: Box::new(content),
                    },
                );
            }
            Ok(())
        });
        Ok(true)
    }

    /// Read the shown table again with other dialect choices (delimiter, header).
    pub(crate) fn rerender_table(
        &mut self,
        pane: PaneId,
        options: fm_content::table::TableOptions,
    ) -> Result<(), FmError> {
        let slot = self.contents.slots.get_mut(&pane).ok_or_else(no_content)?;
        if slot.table().is_none() {
            return Err(FmError::InvalidParams(
                "the Content pane is not showing a table".into(),
            ));
        }
        let entry = slot.subject.clone().ok_or_else(no_content)?;
        let vfs = self.backends.require(&entry.uri)?;
        let token = slot.token;
        slot.body = Body::Loading;
        let inbox = self.contents.inbox.clone();
        self.jobs.submit(lane_for(entry.uri.scheme()), move |_ctx| {
            let content =
                match fm_content::table::render(&*vfs, &entry, &Limits::default(), options) {
                    Ok(p) => p,
                    Err(e) => Content::Error(e.to_string()),
                };
            ContentHub::push(
                &inbox,
                Msg::Rendered {
                    pane,
                    token,
                    content: Box::new(content),
                },
            );
            Ok(())
        });
        Ok(())
    }

    pub(crate) fn reload_content(&mut self, params: &Params) -> Result<(), FmError> {
        let pane = self.content_pane(params)?;
        let slot = self.contents.slots.get(&pane).ok_or_else(no_content)?;
        if slot.subjects.len() < 2 || !matches!(slot.body, Body::Log(_) | Body::Grid(_)) {
            return Err(FmError::InvalidParams(
                "A loaded multi-file preview is required.".into(),
            ));
        }
        let target = slot.target.ok_or_else(no_content)?;
        let subjects: Vec<_> = slot.subjects.iter().map(|e| e.uri.clone()).collect();
        let entries = self.content_entries(target);
        if subjects.len() != entries.len()
            || subjects
                .iter()
                .any(|uri| !entries.iter().any(|entry| &entry.uri == uri))
        {
            return Err(FmError::InvalidParams(
                "The selected files changed; wait for their preview to load.".into(),
            ));
        }
        let slot = self.contents.slots.get_mut(&pane).ok_or_else(no_content)?;
        slot.pending = Some((entries, Instant::now()));
        slot.stale = true;
        self.start_render(pane);
        Ok(())
    }

    /// Drop the kept scan of the folder pane `params.pane` summarises and scan it again,
    /// keeping the old totals on screen until the first progress arrives.
    pub(crate) fn rescan_content(&mut self, params: &Params) -> Result<(), FmError> {
        let pane = self.content_pane(params)?;
        let slot = self.contents.slots.get(&pane).ok_or_else(no_content)?;
        let subject = match (&slot.subject, slot.subjects.as_slice()) {
            (Some(subject), [] | [_]) if slot.shows_finished_folder_scan() => subject.clone(),
            _ => {
                return Err(FmError::InvalidParams(
                    "A finished folder scan is required.".into(),
                ));
            }
        };
        if let Ok(mut scans) = self.contents.scans.lock() {
            scans.forget(&subject.uri);
        }
        self.render_folder_again(pane, subject);
        Ok(())
    }

    /// Render the folder pane `pane` shows again in place (from a kept scan when it has
    /// what the view needs, else by scanning).
    fn render_folder_again(&mut self, pane: PaneId, subject: Entry) {
        if let Some(slot) = self.contents.slots.get_mut(&pane) {
            slot.pending = Some((vec![subject], Instant::now()));
            slot.stale = true;
            self.start_render(pane);
        }
    }

    /// Thumbnails were turned on over a kept folder summary that holds no entry list:
    /// load the folder again so the grid has its entries.
    pub(crate) fn fill_thumbnail_grid(&mut self, pane: PaneId) {
        let Some(slot) = self.contents.slots.get(&pane) else {
            return;
        };
        let lean = matches!(&slot.body, Body::Static(c) if matches!(c.as_ref(),
            Content::Dir(d) if d.scanned_at.is_some() && d.items.is_empty()
                && d.files + d.dirs + d.other > 0));
        if slot.thumbs
            && lean
            && let Some(subject) = slot.subject.clone()
        {
            self.render_folder_again(pane, subject);
        }
    }

    /// The Content pane a `content.*` command acts on.
    pub(crate) fn content_pane(&self, params: &Params) -> Result<PaneId, FmError> {
        let is_content = |id: PaneId| {
            self.layout
                .state(id)
                .is_some_and(|s| s.kind == PaneKind::Content)
        };
        if let Some(p) = object(params)?
            .and_then(|m| m.get("pane"))
            .and_then(Params::as_u64)
        {
            return is_content(p).then_some(p).ok_or_else(no_content);
        }
        let focused = self.layout.focused();
        if is_content(focused) {
            return Ok(focused);
        }
        self.layout
            .panes()
            .into_iter()
            .find(|p| is_content(*p))
            .ok_or_else(no_content)
    }
}

pub(crate) fn no_content() -> FmError {
    FmError::NotFound("no Content pane".to_string())
}

fn no_log() -> FmError {
    FmError::InvalidParams("the Content pane is not showing a log".to_string())
}

/// What a single-file preview renders.
pub(crate) struct RenderJob {
    pub vfs: Arc<dyn Vfs>,
    pub entry: Entry,
    pub limits: Limits,
    pub recursive: bool,
    pub show_hidden: bool,
    pub logs: LogLimits,
    pub filters: crate::content_types::ContentFilters,
}

impl RenderJob {
    /// Render now, handing a large text file's first part to `first` when given.
    fn run(self, first: Option<&dyn Fn(Content)>) -> Content {
        let rules = match self.filters.compile() {
            Ok(rules) => rules,
            Err(error) => return Content::Error(error.to_string()),
        };
        let entry = &self.entry;
        // A gzipped log is a document: the log viewer reads it compressed. Enter still
        // browses inside it like any single compressed file.
        let kind = rules.kind(&entry.name);
        let document = kind == Some(fm_content::Kind::Log)
            || fm_content::sniff::is_compressed_log(&entry.name);
        if !document && let Some(card) = crate::archive_content::card(&self.vfs, entry) {
            return card;
        }
        let opts = fm_content::RenderOpts {
            recursive: self.recursive,
            show_hidden: self.show_hidden,
        };
        match first {
            Some(first) => fm_content::render_configured_progressive(
                &*self.vfs,
                entry,
                &self.limits,
                opts,
                &self.logs,
                kind,
                first,
            ),
            None => fm_content::render_configured(
                &*self.vfs,
                entry,
                &self.limits,
                opts,
                &self.logs,
                kind,
            ),
        }
    }

    /// The error shown when the preview took longer than its budget.
    fn too_slow(&self) -> Content {
        Content::Error(if self.entry.uri.scheme() == fm_vfs::Scheme::Mtp {
            // A phone that stops answering is reset at its next use (fm-fs-mtp).
            "the phone did not send the file in time; select the file again to retry".into()
        } else {
            "the preview took too long and was abandoned".into()
        })
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_budgeted(
    vfs: Arc<dyn Vfs>,
    entry: Entry,
    limits: Limits,
    recursive: bool,
    show_hidden: bool,
    logs: LogLimits,
    filters: crate::content_types::ContentFilters,
    budget: Duration,
) -> Content {
    let job = RenderJob {
        vfs,
        entry,
        limits,
        recursive,
        show_hidden,
        logs,
        filters,
    };
    let slow = job.too_slow();
    run_budgeted(budget, move || job.run(None)).unwrap_or(slow)
}

/// Render `job`, delivering through `deliver`: a large text file's first part as soon as it
/// is read, then the whole. Once a first part is shown the whole is delivered whenever it is
/// done; otherwise the job gives up after `budget`, as [`render_budgeted`] does.
pub(crate) fn render_progressive(
    job: RenderJob,
    budget: Duration,
    deliver: impl Fn(Content) + Send + Sync + 'static,
) {
    use std::sync::atomic::{AtomicU8, Ordering};
    const RUNNING: u8 = 0;
    const SHOWN: u8 = 1;
    const ABANDONED: u8 = 2;
    let state = Arc::new(AtomicU8::new(RUNNING));
    let deliver = Arc::new(deliver);
    let slow = job.too_slow();
    let (tx, rx) = crossbeam_channel::bounded(1);
    let (worker_state, worker_deliver) = (state.clone(), deliver.clone());
    let spawned = std::thread::Builder::new()
        .name("fm-content".into())
        .spawn(move || {
            let first = |content: Content| {
                let now = worker_state
                    .compare_exchange(RUNNING, SHOWN, Ordering::AcqRel, Ordering::Acquire)
                    .unwrap_or_else(|s| s);
                if now != ABANDONED {
                    worker_deliver(content);
                }
            };
            let content = job.run(Some(&first));
            if worker_state.load(Ordering::Acquire) == SHOWN {
                worker_deliver(content);
            } else {
                let _ = tx.send(content);
            }
        });
    if spawned.is_err() {
        deliver(Content::Error("could not start the preview".into()));
        return;
    }
    match rx.recv_timeout(budget) {
        Ok(content) => deliver(content),
        Err(_) => {
            if state
                .compare_exchange(RUNNING, ABANDONED, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
            {
                deliver(slow);
            }
        }
    }
}

pub(crate) fn has_content(s: &Session) -> bool {
    s.layout
        .states
        .values()
        .any(|st| st.kind == PaneKind::Content)
}

fn has_structured(s: &Session) -> bool {
    s.contents.slots.values().any(|sl| {
        matches!(&sl.body, Body::Static(p) if structured_doc(p, sl.source).is_some_and(|d| d.pretty.is_ok()))
    })
}

/// The document Pretty applies to: a structured file, or an SVG while its source is shown.
fn structured_doc(p: &Content, source: bool) -> Option<&fm_content::StructDoc> {
    match p {
        Content::Structured(doc) => Some(doc),
        Content::Svg(doc) if source => Some(&doc.source),
        _ => None,
    }
}

/// Markdown and SVG previews can switch between the rendered view and the source.
fn has_source_view(p: &Content) -> bool {
    matches!(p, Content::Markdown(_) | Content::Svg(_))
}

fn has_markdown(s: &Session) -> bool {
    s.contents.slots.values().any(|sl| {
        matches!(&sl.body, Body::Static(p) if has_source_view(p))
            || matches!(sl.body, Body::Table(_))
    })
}

fn has_log(s: &Session) -> bool {
    s.contents.slots.values().any(|sl| sl.log().is_some())
}

fn str_param<'a>(params: &'a Params, key: &str) -> Option<&'a str> {
    object(params)
        .ok()
        .flatten()
        .and_then(|m| m.get(key))
        .and_then(Params::as_str)
}

fn bool_param(params: &Params, key: &str) -> Option<bool> {
    object(params)
        .ok()
        .flatten()
        .and_then(|m| m.get(key))
        .and_then(Params::as_bool)
}

/// `view.content.toggle` — open a new Content pane to the right of the focused pane.
/// It never closes one (the id predates that; shortcut overrides refer to it). Pressed
/// in an editor, the new pane is a live preview of it; elsewhere it follows focus.
pub fn toggle() -> CommandSpec {
    CommandSpec {
        id: "view.content.toggle",
        label: "New Content Pane",
        menu: &["View", "New Content Pane"],
        shortcut: Some("Ctrl+Shift+P"),
        params: "none",
        enabled: |_s| true,
        run: |s, _p: &Params| {
            let origin = s.layout.focused();
            s.layout.maximized = None;
            let new_id = s.layout.split(origin, Axis::Horizontal, 0.55)?;
            if let Some(st) = s.layout.state_mut(new_id) {
                st.kind = PaneKind::Content;
                st.edit = None;
                st.content_source = ContentSource::Follow;
            }
            let live = s.editor(origin).is_some_and(|d| d.blocked.is_none());
            if live && s.live_source_ok(new_id, origin) {
                s.follow_editor(new_id, origin)?;
            }
            s.layout.focus_pane(origin)
        },
    }
}

/// `pane.content.source {pane: number|"focus", target?}`
pub fn source() -> CommandSpec {
    CommandSpec {
        id: "pane.content.source",
        label: "Content Source",
        menu: &["Panes", "Content Source"],
        shortcut: None,
        params: "{source: number|\"focus\", pane?: number}",
        enabled: has_content,
        run: |s, p: &Params| {
            let content = s.content_pane(p)?;
            let value = object(p)?.and_then(|m| m.get("source")).ok_or_else(|| {
                FmError::InvalidParams("source: number or \"focus\" required".into())
            })?;
            let src = match (value.as_u64(), value.as_str()) {
                (_, Some("focus")) => ContentSource::Follow,
                (Some(id), _) => {
                    let kind = s.layout.state(id).map(|st| st.kind);
                    if kind == Some(PaneKind::Content) && s.editors.docs.contains_key(&id) {
                        // A Content pane in Edit mode: show its unsaved text live.
                        if id == content
                            || s.editors.docs.contains_key(&content)
                            || s.layout.state(id).is_some_and(|st| {
                                matches!(st.content_source, ContentSource::Editor(_))
                            })
                        {
                            return Err(FmError::InvalidParams(format!(
                                "pane {id} cannot be followed live from here"
                            )));
                        }
                        ContentSource::Editor(id)
                    } else if kind.is_none_or(|k| !k.is_files() && k != PaneKind::Git) {
                        return Err(FmError::InvalidParams(format!(
                            "pane {id} is not a Files or Git pane or an editor"
                        )));
                    } else {
                        ContentSource::Pane(id)
                    }
                }
                _ => {
                    return Err(FmError::InvalidParams(
                        "source: number or \"focus\" required".into(),
                    ));
                }
            };
            if let Some(st) = s.layout.state_mut(content) {
                st.content_source = src;
            }
            if let Some(slot) = s.contents.slots.get_mut(&content) {
                slot.key = None;
                slot.live = None;
            }
            Ok(())
        },
    }
}

/// `content.zoom {mode: "fit"|"actual"|"in"|"out"}`
pub fn zoom() -> CommandSpec {
    CommandSpec {
        id: "content.zoom",
        label: "Content Zoom",
        menu: &["View", "Content Zoom"],
        shortcut: None,
        params: "{mode: \"fit\"|\"actual\"|\"in\"|\"out\", pane?: number}",
        enabled: has_content,
        run: |s, p: &Params| {
            let pane = s.content_pane(p)?;
            let mode = str_param(p, "mode")
                .ok_or_else(|| FmError::InvalidParams("mode: string required".into()))?;
            let slot = s
                .contents
                .slots
                .entry(pane)
                .or_insert_with(ContentSlot::new);
            let cur = match slot.zoom {
                Zoom::Scale(v) => v,
                _ => 1.0,
            };
            slot.zoom = match mode {
                "fit" => Zoom::Fit,
                "actual" => Zoom::Actual,
                "in" => Zoom::Scale((cur * 1.25).min(16.0)),
                "out" => Zoom::Scale((cur / 1.25).max(0.05)),
                _ => {
                    return Err(FmError::InvalidParams(
                        "mode must be fit, actual, in or out".into(),
                    ));
                }
            };
            if matches!(mode, "fit" | "actual") {
                slot.scale = 1.0;
            }
            Ok(())
        },
    }
}

/// `content.toggle_wrap`
pub fn toggle_wrap() -> CommandSpec {
    CommandSpec {
        id: "content.toggle_wrap",
        label: "Content Word Wrap",
        menu: &["View", "Content Word Wrap"],
        shortcut: None,
        params: "{pane?: number}",
        enabled: has_content,
        run: |s, p: &Params| {
            let pane = s.content_pane(p)?;
            let default = s.prefs.content_wrap;
            let slot = s
                .contents
                .slots
                .entry(pane)
                .or_insert_with(ContentSlot::new);
            slot.wrap = Some(!slot.wraps(default));
            Ok(())
        },
    }
}

/// `content.toggle_pretty` — JSON/YAML/TOML/XML re-indented; refused with the reason when invalid.
pub fn toggle_pretty() -> CommandSpec {
    CommandSpec {
        id: "content.toggle_pretty",
        label: "Content Pretty Print",
        menu: &["View", "Content Pretty Print"],
        shortcut: None,
        params: "{pane?: number}",
        enabled: has_structured,
        run: |s, p: &Params| {
            let pane = s.content_pane(p)?;
            let slot = s
                .contents
                .slots
                .entry(pane)
                .or_insert_with(ContentSlot::new);
            let Body::Static(prev) = &slot.body else {
                return Err(FmError::InvalidParams("nothing to pretty-print".into()));
            };
            let Some(doc) = structured_doc(prev, slot.source) else {
                return Err(FmError::InvalidParams(
                    "only JSON, YAML, TOML, XML and SVG source can be pretty-printed".into(),
                ));
            };
            if let Err(why) = &doc.pretty {
                return Err(FmError::InvalidParams(why.clone()));
            }
            slot.pretty = !slot.pretty;
            Ok(())
        },
    }
}

/// `content.toggle_source` — show a Markdown or SVG file's text instead of the rendered view.
pub fn toggle_source() -> CommandSpec {
    CommandSpec {
        id: "content.toggle_source",
        label: "Show Source Text",
        menu: &["View", "Show Source Text"],
        shortcut: None,
        params: "{pane?: number}",
        enabled: has_markdown,
        run: |s, p: &Params| {
            let pane = s.content_pane(p)?;
            let slot = s
                .contents
                .slots
                .entry(pane)
                .or_insert_with(ContentSlot::new);
            if matches!(slot.body, Body::Table(_)) {
                slot.source = !slot.source;
                return Ok(());
            }
            let Body::Static(prev) = &slot.body else {
                return Err(FmError::InvalidParams(
                    "nothing to show the source of".into(),
                ));
            };
            if !has_source_view(prev) {
                return Err(FmError::InvalidParams(
                    "only Markdown and SVG previews have a source view".into(),
                ));
            }
            slot.source = !slot.source;
            if matches!(&**prev, Content::Svg(_)) && !slot.source {
                // Pretty belongs to the source view; the picture has no such mode.
                slot.pretty = false;
            }
            Ok(())
        },
    }
}

pub(crate) fn log_cmd(
    pane_params: &Params,
    s: &mut Session,
    f: impl FnOnce(&mut LogView) -> Result<bool, FmError>,
) -> Result<(), FmError> {
    let pane = s.content_pane(pane_params)?;
    let slot = s.contents.slots.get_mut(&pane).ok_or_else(no_content)?;
    let view = slot.log_mut().ok_or_else(no_log)?;
    if f(view)? {
        s.start_filter(pane);
    }
    Ok(())
}

/// `content.log.level {level: "debug"|…|"critical"|null}`
pub fn log_level() -> CommandSpec {
    CommandSpec {
        id: "content.log.level",
        label: "Log: Minimum Level",
        menu: &["View", "Log Level"],
        shortcut: None,
        params: "{level: \"debug\"|\"info\"|\"notice\"|\"warning\"|\"error\"|\"critical\"|null, pane?: number}",
        enabled: has_log,
        run: |s, p: &Params| {
            let level = match str_param(p, "level") {
                None | Some("") | Some("all") => None,
                Some(l) => Some(Level::parse(l).ok_or_else(|| {
                    FmError::InvalidParams(
                        "level must be debug, info, notice, warning, error or critical".into(),
                    )
                })?),
            };
            log_cmd(p, s, |v| {
                v.filter.min_level = level;
                Ok(true)
            })
        },
    }
}

const MAX_QUERY: usize = 512;

/// `content.log.search {query, regex?}`
pub fn log_search() -> CommandSpec {
    CommandSpec {
        id: "content.log.search",
        label: "Log: Search",
        menu: &["View", "Log Search"],
        shortcut: None,
        params: "{query: string, regex?: bool, pane?: number}",
        enabled: has_log,
        run: |s, p: &Params| {
            let query = str_param(p, "query")
                .ok_or_else(|| FmError::InvalidParams("query: string required".into()))?;
            if query.len() > MAX_QUERY {
                return Err(FmError::InvalidParams(format!(
                    "query is longer than {MAX_QUERY} bytes"
                )));
            }
            let regex = bool_param(p, "regex").unwrap_or(false);
            let query = query.to_string();
            log_cmd(p, s, |v| {
                v.filter.query = query;
                v.filter.regex = regex;
                Ok(true)
            })
        },
    }
}

/// `content.log.time_range {from?: "YYYY-MM-DD[ HH:MM[:SS]]", to?: …}` (empty clears)
pub fn log_time_range() -> CommandSpec {
    CommandSpec {
        id: "content.log.time_range",
        label: "Log: Time Range",
        menu: &["View", "Log Time Range"],
        shortcut: None,
        params: "{from?: string, to?: string, pane?: number}",
        enabled: has_log,
        run: |s, p: &Params| {
            let bound = |key: &str| -> Result<Option<i64>, FmError> {
                match str_param(p, key) {
                    None | Some("") => Ok(None),
                    Some(t) => parse_bound(t).map(Some).ok_or_else(|| {
                        FmError::InvalidParams(format!("{key}: expected YYYY-MM-DD[ HH:MM[:SS]]"))
                    }),
                }
            };
            let (from, to) = (bound("from")?, bound("to")?);
            if let (Some(f), Some(t)) = (from, to)
                && f > t
            {
                return Err(FmError::InvalidParams("from is after to".into()));
            }
            log_cmd(p, s, |v| {
                v.filter.from = from;
                v.filter.to = to;
                Ok(true)
            })
        },
    }
}

/// `content.log.follow {on?: bool}` — toggles when `on` is absent.
pub fn log_follow() -> CommandSpec {
    CommandSpec {
        id: "content.log.follow",
        label: "Log: Follow",
        menu: &["View", "Log Follow"],
        shortcut: None,
        params: "{on?: bool, pane?: number}",
        enabled: has_log,
        run: |s, p: &Params| {
            let on = bool_param(p, "on");
            log_cmd(p, s, |v| {
                let want = on.unwrap_or(!v.follow);
                if want
                    && (!v.sources.is_empty()
                        || !v.doc.read().map(|d| d.can_follow()).unwrap_or(false))
                {
                    return Err(FmError::InvalidParams("this log cannot be followed".into()));
                }
                v.follow = want;
                v.next_follow = Instant::now();
                Ok(false)
            })
        },
    }
}

/// `content.log.columns {on?: bool}` — table view for access logs.
pub fn log_columns() -> CommandSpec {
    CommandSpec {
        id: "content.log.columns",
        label: "Log: Columns",
        menu: &["View", "Log Columns"],
        shortcut: None,
        params: "{on?: bool, pane?: number}",
        enabled: has_log,
        run: |s, p: &Params| {
            let on = bool_param(p, "on");
            log_cmd(p, s, |v| {
                v.columns = on.unwrap_or(!v.columns);
                Ok(false)
            })
        },
    }
}

/// `content.log.fold {mode: "expand"|"collapse"}` or `{record: key}` to flip one record.
pub fn log_fold() -> CommandSpec {
    CommandSpec {
        id: "content.log.fold",
        label: "Log: Fold Stack Traces",
        menu: &["View", "Log Fold"],
        shortcut: None,
        params: "{mode?: \"expand\"|\"collapse\", record?: number, pane?: number}",
        enabled: has_log,
        run: |s, p: &Params| {
            let record = object(p)?
                .and_then(|m| m.get("record"))
                .and_then(Params::as_u64);
            let mode = str_param(p, "mode");
            if record.is_none() && !matches!(mode, Some("expand" | "collapse")) {
                return Err(FmError::InvalidParams(
                    "mode must be expand or collapse, or give a record".into(),
                ));
            }
            log_cmd(p, s, |v| {
                if let Some(key) = record {
                    if !v.expanded.remove(&key) {
                        v.expanded.insert(key);
                    }
                } else {
                    v.expand_all = mode == Some("expand");
                    v.expanded.clear();
                }
                Ok(false)
            })
        },
    }
}

/// `content.log.mark {clear?: bool}` — set a marker below the last loaded record, or
/// remove every marker with `clear`.
pub fn log_mark() -> CommandSpec {
    CommandSpec {
        id: "content.log.mark",
        label: "Log: Set Marker",
        menu: &["View", "Log Marker"],
        shortcut: Some("Ctrl+Shift+M"),
        params: "{clear?: bool, pane?: number}",
        enabled: has_log,
        run: |s, p: &Params| {
            let clear = bool_param(p, "clear").unwrap_or(false);
            log_cmd(p, s, |v| {
                let mut d = v.doc.write().map_err(|_| no_log())?;
                if clear {
                    d.marks.clear();
                } else {
                    d.mark_here();
                }
                v.rev += 1;
                Ok(false)
            })
        },
    }
}

/// `content.log.earlier` — load the chunk before the window.
pub fn log_earlier() -> CommandSpec {
    CommandSpec {
        id: "content.log.earlier",
        label: "Log: Load Earlier",
        menu: &["View", "Log Load Earlier"],
        shortcut: None,
        params: "{pane?: number}",
        enabled: has_log,
        run: |s, p: &Params| {
            let pane = s.content_pane(p)?;
            s.start_earlier(pane)
        },
    }
}

pub fn specs() -> Vec<CommandSpec> {
    vec![
        toggle(),
        source(),
        zoom(),
        toggle_wrap(),
        toggle_pretty(),
        toggle_source(),
        log_level(),
        log_search(),
        log_time_range(),
        log_follow(),
        log_columns(),
        log_fold(),
        log_mark(),
        log_earlier(),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrap_follows_the_preference_until_a_pane_is_toggled() {
        let mut s = Session::default();
        let pane = s.layout.focused();
        if let Some(st) = s.layout.state_mut(pane) {
            st.kind = PaneKind::Content;
        }
        s.contents.slots.insert(pane, ContentSlot::new());
        s.prefs.content_wrap = true;
        let wraps = |s: &Session| s.contents.slot(pane).map(|v| v.wraps(s.prefs.content_wrap));
        assert_eq!(
            wraps(&s),
            Some(true),
            "the preference applies to a fresh pane"
        );
        let toggle = |s: &mut Session| (toggle_wrap().run)(s, &serde_json::json!({"pane": pane}));
        toggle(&mut s).ok();
        assert_eq!(
            wraps(&s),
            Some(false),
            "toggling flips what the pane showed"
        );
        s.prefs.content_wrap = false;
        assert_eq!(
            wraps(&s),
            Some(false),
            "a toggled pane ignores the preference"
        );
        toggle(&mut s).ok();
        assert_eq!(wraps(&s), Some(true));
    }

    #[test]
    fn a_line_longer_than_a_row_wraps_unless_the_pane_chose_otherwise() {
        let mut slot = ContentSlot::new();
        let doc = |line: usize| {
            Content::Text(fm_content::TextDoc::build(
                "x".repeat(line),
                &[],
                "txt",
                usize::MAX,
                false,
                0,
            ))
        };
        slot.body = Body::Static(Arc::new(doc(4_000)));
        assert!(
            !slot.wraps(false),
            "a line that fits one row keeps the preference"
        );
        slot.body = Body::Static(Arc::new(doc(4_001)));
        assert!(slot.wraps(false), "a longer line is shown whole, wrapped");
        slot.wrap = Some(false);
        assert!(!slot.wraps(false), "the pane's own choice wins");
    }

    #[test]
    fn pretty_lines_decide_auto_wrap_while_pretty_is_shown() {
        let items: Vec<String> = (0..400).map(|i| format!("{{\"id\":{i}}}")).collect();
        let json = format!("[{}]", items.join(","));
        let doc = fm_content::structured::doc(
            json.as_bytes(),
            false,
            json.len() as u64,
            &Limits::default(),
            fm_content::Format::Json,
        );
        assert!(doc.pretty.is_ok(), "{:?}", doc.pretty.as_ref().err());
        let mut slot = ContentSlot::new();
        slot.body = Body::Static(Arc::new(Content::Structured(doc)));
        assert!(slot.wraps(false), "the one long raw line wraps by itself");
        slot.pretty = true;
        assert!(
            !slot.wraps(false),
            "re-indented into short lines, Pretty follows the preference"
        );
        assert!(slot.wraps(true), "and wraps when the preference says so");
    }

    #[test]
    #[allow(clippy::expect_used)]
    fn selection_change_stops_players_before_the_debounce_and_does_not_restart_them() {
        for video in [false, true] {
            let a = Entry::new(VfsUri::parse("/a.mp3").expect("uri"), EntryKind::File);
            let b = Entry::new(VfsUri::parse("/b.mp3").expect("uri"), EntryKind::File);
            let mut s = Session::default();
            let mut slot = ContentSlot::new();
            slot.subject = Some(a.clone());
            slot.subjects = vec![a.clone()];
            slot.key = Some(vec![key_of(&a, false, false)]);
            slot.body = Body::Static(Arc::new(Content::Meta(fm_content::MetaDoc {
                rows: vec![],
                hint: None,
                poster: None,
                video: video.then(|| fm_content::VideoInfo {
                    path: "/a.mp4".into(),
                    range: None,
                    width: 640,
                    height: 360,
                    fps: 25.0,
                    duration: 60.0,
                    audio: None,
                    audio_delay: 0.0,
                    tracks: Default::default(),
                }),
                audio: (!video).then(|| fm_content::audio::AudioDoc {
                    path: "/a.mp3".into(),
                    duration: Some(60.0),
                }),
            })));
            s.contents.slots.insert(1, slot);
            s.audio_content_tick();
            s.video_tick();
            let slot = s.contents.slot(1).expect("slot");
            assert_eq!(slot.audio.is_some(), !video);
            assert_eq!(slot.video.is_some(), video);

            s.advance_slot(1, vec![b], Instant::now());
            assert!(s.contents.slot(1).expect("slot").audio.is_none());
            s.prefs.content_audio_autoplay = true;
            s.audio_content_tick();
            s.video_tick();
            let slot = s.contents.slot(1).expect("slot");
            assert!(slot.pending.is_some());
            assert!(
                slot.audio.is_none(),
                "old audio must not restart while settling"
            );
            assert!(
                slot.video.is_none(),
                "old video must not restart while settling"
            );
        }
    }

    #[test]
    #[allow(clippy::expect_used)]
    fn stale_renders_cannot_replace_cleared_or_reselected_contents() {
        let a = Entry::new(VfsUri::parse("/a.log").expect("uri"), EntryKind::File);
        let b = Entry::new(VfsUri::parse("/b.log").expect("uri"), EntryKind::File);
        let mut s = Session::default();
        let mut slot = ContentSlot::new();
        slot.token = 7;
        slot.subject = Some(a.clone());
        slot.subjects = vec![a.clone()];
        slot.key = Some(vec![key_of(&a, false, false)]);
        slot.body = Body::Loading;
        s.contents.slots.insert(1, slot);
        let now = Instant::now();
        s.advance_slot(1, vec![b], now);
        s.advance_slot(1, vec![a.clone()], now + Duration::from_millis(1));
        let slot = s.contents.slot(1).expect("slot");
        assert_eq!(slot.pending.as_ref().expect("pending").0[0].uri, a.uri);
        ContentHub::push(
            &s.contents.inbox,
            Msg::Rendered {
                pane: 1,
                token: 7,
                content: Box::new(Content::Error("stale".into())),
            },
        );
        s.drain_contents();
        assert!(matches!(
            s.contents.slot(1).expect("slot").body,
            Body::Loading
        ));
        s.advance_slot(1, Vec::new(), now);
        ContentHub::push(
            &s.contents.inbox,
            Msg::BatchRendered {
                pane: 1,
                token: 7,
                body: Body::Grid(Vec::new()),
            },
        );
        s.drain_contents();
        assert!(matches!(
            s.contents.slot(1).expect("slot").body,
            Body::Empty
        ));
    }

    #[test]
    #[allow(clippy::expect_used)]
    fn mixed_servers_do_not_use_the_first_servers_backend() {
        let mut s = Session::default();
        let mut slot = ContentSlot::new();
        slot.pending = Some((
            vec![
                Entry::new(
                    VfsUri::parse("sftp://alice@first/a.log").expect("uri"),
                    EntryKind::File,
                ),
                Entry::new(
                    VfsUri::parse("sftp://alice@second/b.log").expect("uri"),
                    EntryKind::File,
                ),
            ],
            Instant::now(),
        ));
        s.contents.slots.insert(1, slot);
        s.start_render(1);
        assert!(matches!(&s.contents.slot(1).expect("slot").body,
            Body::Static(p) if matches!(&**p, Content::Error(e) if e.contains("single filesystem"))
        ));
    }

    #[test]
    fn budget_gives_up_on_slow_work() {
        let slow = run_budgeted(Duration::from_millis(30), || {
            std::thread::sleep(Duration::from_millis(400));
            1
        });
        assert_eq!(slow, None);
        assert_eq!(run_budgeted(Duration::from_secs(2), || 7), Some(7));
    }

    #[test]
    #[allow(clippy::expect_used)]
    fn live_tail_schedules_configured_interval_and_changes_reschedule() {
        let fs = fm_testkit::MemFs::new();
        fs.put_str("/a.log", b"2024-05-01 10:00:00 INFO a\n")
            .expect("file");
        let uri = VfsUri::parse("/a.log").expect("uri");
        let entry = fs.stat(&uri).expect("stat");
        let doc = log::open_doc(&fs, &entry, &Limits::default()).expect("doc");
        let mut s = Session::new().expect("session");
        s.backends.register(Arc::new(fs));
        let mut slot = ContentSlot::new();
        slot.subject = Some(entry);
        slot.body = Body::Log(Box::new(LogView::new(doc)));
        slot.log_mut().expect("log").follow = true;
        s.contents.slots.insert(1, slot);
        s.dispatch("prefs.content.log", &serde_json::json!({"poll_ms": 2500}))
            .expect("setting");
        let now = Instant::now();
        s.tick_log(1, now);
        let view = s
            .contents
            .slots
            .get_mut(&1)
            .expect("slot")
            .log_mut()
            .expect("log");
        assert_eq!(view.next_follow, now + Duration::from_millis(2500));
        view.busy = false;
        s.tick_log(1, now + Duration::from_millis(2499));
        assert!(
            !s.contents
                .slot(1)
                .expect("slot")
                .log()
                .expect("log")
                .is_busy()
        );
        s.dispatch("prefs.content.log", &serde_json::json!({"poll_ms": 100}))
            .expect("setting");
        s.tick_log(1, Instant::now());
        assert!(
            s.contents
                .slot(1)
                .expect("slot")
                .log()
                .expect("log")
                .is_busy()
        );
    }
}
