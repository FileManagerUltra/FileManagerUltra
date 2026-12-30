//! Thumbnails view of a Files pane (capability `content-thumbnails`).
//!
//! Without subfolders the tiles are the pane's own listing: same rows, same selection by
//! name, so every command works as in the other views. With "Include subfolders" the pane
//! gets a [`Gallery`] here: the files of every folder below, found by a background scan and
//! selected by their whole uri, since two folders can hold the same name.
//!
//! What a command acts on goes through [`Session::gallery_targets`], which answers only with
//! files that are on show: not in a folded group, not filtered out, not hidden. While the
//! gallery and the pane disagree (the frame between a navigation and [`settle`]) it answers
//! with nothing.

mod arrange;
pub(crate) mod legacy;
mod scan;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;
use std::time::{Duration, Instant};

use fm_layout::selection::RangeSelection;
use fm_layout::{
    ColumnId, ListingState, ListingView, PaneId, PaneState, SortDir, SortKey, SortSpec,
};
use fm_vfs::{Entry, FmError, Scheme, VfsUri};

pub(crate) use arrange::Value;
pub use arrange::{Folder, Group, Tile};
use arrange::{Order, ValueOf, arrange};
use scan::{Batch, Read, Scan, Start, Tag};

use crate::DirState;
use crate::glob::NameTest;
use crate::session::Session;

/// Files a gallery with subfolders holds at most.
pub const MAX_TILES: usize = 20_000;
/// Folders it searches at most.
const MAX_FOLDERS: usize = 200_000;
/// Batches applied per frame.
const BATCHES_PER_POLL: usize = 8;
/// Results still arriving re-sort the tiles at most this often.
const REARRANGE_EVERY: Duration = Duration::from_millis(250);
/// Changes on disk are gathered this long before folders are read again.
const SETTLE: Duration = Duration::from_millis(300);
/// Date-taken requests kept in the queue of the property readers.
const DATE_REQUESTS: usize = 128;

/// What the grid draws.
#[derive(Debug, Default)]
pub struct GalleryView {
    pub tiles: Vec<Arc<Tile>>,
    /// Headings, when the gallery is grouped by folder.
    pub groups: Vec<Group>,
    /// Files that pass the filter, folded away or not.
    pub files: usize,
    /// Folders those files are in.
    pub folders: usize,
    /// The tiles come from the pane's folder and everything below it.
    pub recursive: bool,
    /// Changes whenever the tiles do.
    pub revision: u64,
    names: Vec<String>,
    uris: Vec<VfsUri>,
    by_uri: HashMap<VfsUri, usize>,
}

impl GalleryView {
    pub fn position(&self, uri: &VfsUri) -> Option<usize> {
        if self.recursive {
            self.by_uri.get(uri).copied()
        } else {
            self.tiles.iter().position(|t| t.entry.uri == *uri)
        }
    }
}

/// How far a gallery with subfolders has got.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum Phase {
    /// The pane's own folder is still being read.
    #[default]
    Waiting,
    Scanning,
    Complete,
    /// The user stopped it: what was found stays.
    Stopped,
    /// It ended at [`MAX_TILES`] files (or too many folders).
    Limited,
    Failed(String),
}

/// Numbers for the status line.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GalleryStatus {
    pub phase: Phase,
    pub unreadable: usize,
    /// Why the first of those could not be read.
    pub error: Option<String>,
    pub skipped: usize,
}

/// Click on a tile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    Only,
    Toggle,
    Extend,
}

/// Keyboard movement over the tiles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    By(isize),
    To(usize),
}

/// Selection commands that work on everything on show.
pub(crate) enum Select<'a> {
    All,
    None,
    Invert,
    Matching {
        test: &'a dyn Fn(&str) -> bool,
        add: bool,
    },
}

/// What decides the order and contents of a view.
#[derive(Clone, Debug, PartialEq)]
struct Key {
    hidden: bool,
    filter: Option<String>,
    sort: SortSpec,
    types: u64,
    group: bool,
}

/// What `Regular` and the others had selected when the subfolders came in.
#[derive(Debug, Default)]
struct Before {
    listing: ListingState,
    adopted: BTreeSet<VfsUri>,
}

/// What a scan was started for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Run {
    /// Everything, from the root.
    Full,
    /// Folders that are new since then, and everything below them.
    Below,
    /// Only folders that changed.
    Folders,
}

/// Files of a pane's folder and everything below it.
struct Gallery {
    root: VfsUri,
    /// The pane shows it now; else it waits for the pane to come back to it.
    active: bool,
    hidden: bool,
    tiles: Vec<Arc<Tile>>,
    /// Folders read so far, by relative path.
    folders: HashMap<String, Arc<Folder>>,
    /// A refresh finds everything again next to the tiles on show.
    fresh: Option<Fresh>,
    scan: Option<Scan>,
    run: Run,
    status: GalleryStatus,
    /// Folders that changed on disk, by relative path, and since when.
    changed: BTreeSet<String>,
    changed_at: Option<Instant>,
    /// Folders that turned up in one that changed.
    unread: BTreeMap<String, Arc<Folder>>,
    /// Search everything again.
    restart: bool,
    selection: BTreeSet<VfsUri>,
    cursor: Option<VfsUri>,
    row: usize,
    collapsed: BTreeSet<String>,
    last_group: Option<String>,
    before: Before,
    /// The names the other views got when the pane left the gallery.
    handed: Option<BTreeSet<String>>,
    view: Option<(Key, Arc<GalleryView>)>,
    /// New results are not in `view` yet.
    due: bool,
    arranged: Instant,
    cost: Duration,
    dates: Dates,
}

/// Reading the values a sort needs that are inside the files.
#[derive(Default)]
struct Dates {
    column: Option<ColumnId>,
    /// Next tile to ask for; `None` once every value is known.
    next: Option<usize>,
    /// The property store's generation the tiles were last sorted with.
    seen: u64,
    tries: u8,
}

#[derive(Default)]
struct Fresh {
    tiles: Vec<Arc<Tile>>,
    folders: HashMap<String, Arc<Folder>>,
}

impl Gallery {
    fn new(root: VfsUri, hidden: bool) -> Self {
        Self {
            root,
            active: true,
            hidden,
            tiles: Vec::new(),
            folders: HashMap::new(),
            fresh: None,
            scan: None,
            run: Run::Full,
            status: GalleryStatus::default(),
            changed: BTreeSet::new(),
            changed_at: None,
            unread: BTreeMap::new(),
            restart: true,
            selection: BTreeSet::new(),
            cursor: None,
            row: 0,
            collapsed: BTreeSet::new(),
            last_group: None,
            before: Before::default(),
            handed: None,
            view: None,
            due: true,
            arranged: Instant::now(),
            cost: Duration::ZERO,
            dates: Dates::default(),
        }
    }

    /// Everything below the root is being searched.
    fn searching(&self) -> bool {
        self.scan.is_some() && self.run == Run::Full
    }

    /// Path of `dir` relative to the root, when it is inside.
    fn relative(&self, dir: &VfsUri) -> Option<String> {
        if *dir == self.root {
            return Some(String::new());
        }
        if !self.root.is_ancestor_of(dir) {
            return None;
        }
        let below = dir.path_str().strip_prefix(self.root.path_str())?;
        Some(below.trim_start_matches('/').to_string())
    }

    /// The results a scan adds to.
    fn found(&mut self) -> (&mut Vec<Arc<Tile>>, &mut HashMap<String, Arc<Folder>>) {
        match (&mut self.fresh, self.run) {
            (Some(fresh), Run::Full) => (&mut fresh.tiles, &mut fresh.folders),
            _ => (&mut self.tiles, &mut self.folders),
        }
    }

    /// Replace what is known of one folder. New folders inside it are read too, unless the
    /// search did not get everywhere anyway.
    fn apply_read(&mut self, read: Read, deep: bool) {
        let complete = self.status.phase == Phase::Complete;
        let (tiles, folders) = self.found();
        let path = read.folder.path.clone();
        let known = folders.insert(path.clone(), read.folder.clone()).is_some();
        if known {
            tiles.retain(|t| t.folder.path != path);
        }
        tiles.extend(read.files);
        if deep {
            return;
        }
        let inside = |p: &str| -> Option<String> {
            let below = if path.is_empty() {
                Some(p).filter(|p| !p.is_empty())
            } else {
                p.strip_prefix(path.as_str())?.strip_prefix('/')
            }?;
            Some(below.split('/').next().unwrap_or(below).to_string())
        };
        let now: BTreeSet<&str> = read
            .subfolders
            .iter()
            .filter_map(|f| f.uri.file_name())
            .collect();
        let gone = |p: &str| inside(p).is_some_and(|child| !now.contains(child.as_str()));
        folders.retain(|p, _| !gone(p));
        tiles.retain(|t| !gone(&t.folder.path));
        if complete {
            for folder in &read.subfolders {
                if !self.folders.contains_key(&folder.path) {
                    self.unread.insert(folder.path.clone(), folder.clone());
                }
            }
        }
    }

    fn apply(&mut self, batch: Batch) {
        let deep = self.run != Run::Folders;
        if deep {
            self.status.unreadable += batch.unreadable;
            self.status.skipped += batch.skipped;
            if self.status.error.is_none() {
                self.status.error = batch.error;
            }
        } else {
            self.dates.next = self.dates.next.map(|_| 0);
        }
        for read in batch.reads {
            self.apply_read(read, deep);
        }
        self.due = true;
        let (tiles, folders) = self.found();
        let limited = tiles.len() >= MAX_TILES || folders.len() >= MAX_FOLDERS;
        tiles.truncate(MAX_TILES);
        if limited && deep {
            self.finish(Phase::Limited);
        } else if batch.done {
            self.finish(Phase::Complete);
        }
    }

    /// The running scan is over.
    fn finish(&mut self, phase: Phase) {
        self.scan = None;
        if self.run == Run::Full || phase == Phase::Limited {
            self.status.phase = phase;
        }
        if let Some(fresh) = self.fresh.take() {
            self.tiles = fresh.tiles;
            self.folders = fresh.folders;
        }
        self.due = true;
        self.ask_dates_again();
    }

    fn ask_dates_again(&mut self) {
        if self.dates.column.is_some() {
            self.dates.next = Some(0);
            self.dates.tries = 0;
        }
    }

    /// Stop searching and keep what was found.
    fn stop(&mut self) {
        let searching = self.searching();
        self.scan = None;
        self.unread.clear();
        if !searching {
            return;
        }
        self.restart = false;
        self.status.phase = Phase::Stopped;
        if let Some(fresh) = self.fresh.take() {
            // The search had not come to these again.
            let old = std::mem::take(&mut self.tiles);
            let unseen = old
                .into_iter()
                .filter(|t| !fresh.folders.contains_key(&t.folder.path));
            self.tiles = fresh.tiles;
            self.tiles.extend(unseen);
            self.tiles.truncate(MAX_TILES);
            for (path, folder) in fresh.folders {
                self.folders.insert(path, folder);
            }
        }
        self.due = true;
    }

    /// The pane shows something else: no work until it is back.
    fn park(&mut self) {
        self.active = false;
        if self.scan.take().is_some() || self.fresh.is_some() {
            self.fresh = None;
            self.restart = true;
        }
    }

    fn rows(&mut self) -> RangeSelection<'_, VfsUri> {
        RangeSelection {
            selection: &mut self.selection,
            focused_row: &mut self.row,
        }
    }

    /// After a change of the selection through [`Self::rows`]: the cursor is on `row`, and
    /// nothing without a usable name is selected.
    fn place_cursor(&mut self, view: &GalleryView) {
        self.cursor = view.uris.get(self.row).cloned();
        self.selection.retain(|u| view.by_uri.contains_key(u));
    }

    /// Fit selection and cursor to a new view.
    fn follow(&mut self, view: &GalleryView) {
        self.selection.retain(|u| view.by_uri.contains_key(u));
        match self.cursor.as_ref().and_then(|c| view.position(c)) {
            Some(row) => self.row = row,
            None => {
                self.cursor = None;
                self.row = self.row.min(view.tiles.len().saturating_sub(1));
            }
        }
    }
}

/// Everything about Thumbnails view the session keeps between frames.
#[derive(Default)]
pub struct GalleryHub {
    panes: HashMap<PaneId, Gallery>,
    /// Views of panes without subfolders, with the listing order they were made from.
    listed: HashMap<PaneId, Listed>,
    /// The tiles each grid last asked pictures for (first, count).
    windows: HashMap<PaneId, (usize, usize)>,
    /// The revision of the tiles those pictures were asked for.
    asked: HashMap<PaneId, u64>,
    /// Old Content grids that wait for a listing to become Files panes.
    pub(crate) legacy: BTreeMap<PaneId, legacy::Waiting>,
    generation: u64,
    revision: u64,
}

struct Listed {
    location: VfsUri,
    order: Arc<[u32]>,
    view: Arc<GalleryView>,
}

impl std::fmt::Debug for GalleryHub {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GalleryHub")
            .field("panes", &self.panes.len())
            .finish_non_exhaustive()
    }
}

impl GalleryHub {
    pub(crate) fn is_busy(&self) -> bool {
        self.panes.values().any(|g| {
            let due = g.due && g.status.phase != Phase::Waiting;
            g.active && (g.scan.is_some() || due || !g.changed.is_empty() || g.dates.next.is_some())
        })
    }

    fn next_revision(&mut self) -> u64 {
        self.revision += 1;
        self.revision
    }

    pub(crate) fn window(&self, pane: PaneId) -> Option<(usize, usize)> {
        self.windows.get(&pane).copied()
    }

    pub(crate) fn set_window(&mut self, pane: PaneId, window: Option<(usize, usize)>) {
        match window {
            Some(w) => self.windows.insert(pane, w),
            None => self.windows.remove(&pane),
        };
    }

    /// Pictures were asked for in the tiles of `revision`.
    pub(crate) fn note_asked(&mut self, pane: PaneId, revision: u64) {
        self.asked.insert(pane, revision);
    }

    pub(crate) fn window_panes(&self) -> Vec<PaneId> {
        self.windows.keys().copied().collect()
    }

    /// Folders whose descendants a gallery shows (the property readers keep their requests).
    pub(crate) fn roots(&self) -> Vec<VfsUri> {
        self.panes
            .values()
            .filter(|g| g.active)
            .map(|g| g.root.clone())
            .collect()
    }

    /// Release what a closed pane had.
    pub(crate) fn forget(&mut self, pane: PaneId) {
        self.panes.remove(&pane);
        self.listed.remove(&pane);
        self.windows.remove(&pane);
        self.asked.remove(&pane);
        self.legacy.remove(&pane);
    }

    /// `dir` changed on disk.
    pub(crate) fn dir_changed(&mut self, dir: &VfsUri) {
        for g in self.panes.values_mut() {
            if let Some(path) = g.relative(dir)
                && (path.is_empty() || g.folders.contains_key(&path) || g.scan.is_some())
            {
                g.changed.insert(path);
                g.changed_at = Some(Instant::now());
            }
        }
    }

    /// Search every gallery of `root` again from the start (Refresh).
    pub(crate) fn restart(&mut self, root: &VfsUri) {
        for g in self.panes.values_mut().filter(|g| g.root == *root) {
            g.restart = true;
        }
    }
}

/// Whether the pane's tiles come from its folder and everything below it. Only local
/// folders: a server or phone is never walked.
pub fn includes_subfolders(state: &PaneState) -> bool {
    state.kind.is_files()
        && state.view == Some(ListingView::Thumbnails)
        && state.gallery.recursive
        && can_include_subfolders(&state.location)
}

/// Whether tiles at `location` get pictures: made from the files on this computer, or the
/// small previews a phone has of its own photos and videos. Files elsewhere are not read.
pub fn shows_pictures(location: &VfsUri) -> bool {
    matches!(location.scheme(), Scheme::File | Scheme::Mtp)
}

/// Whether "Include subfolders" works at `location`.
pub fn can_include_subfolders(location: &VfsUri) -> bool {
    location.scheme() == Scheme::File
}

fn filter_of(state: &PaneState) -> Option<String> {
    state
        .listing
        .filter
        .clone()
        .filter(|f| !f.trim().is_empty())
}

/// Which files a gallery shows, apart from folded groups.
struct Policy {
    hidden: bool,
    /// An unusable filter (too long) shows nothing rather than everything.
    test: Option<Result<NameTest, FmError>>,
}

impl Policy {
    fn of(hidden: bool, state: &PaneState) -> Self {
        Self {
            hidden,
            test: filter_of(state).as_deref().map(NameTest::parse),
        }
    }

    fn shows(&self, tile: &Tile) -> bool {
        (self.hidden || !tile.hidden)
            && match &self.test {
                None => true,
                Some(Ok(test)) => test.matches(&tile.entry.name),
                Some(Err(_)) => false,
            }
    }
}

/// The files directly in `entries` that a gallery shows.
fn files_of(entries: &[Entry], root: &Arc<Folder>) -> Vec<Arc<Tile>> {
    entries
        .iter()
        .filter(|e| !e.is_dir_like())
        .take(MAX_TILES)
        .map(|e| Tile::new(e.clone(), root))
        .collect()
}

impl Session {
    /// The gallery of `pane` while the pane really shows it.
    fn gallery(&self, pane: PaneId) -> Option<&Gallery> {
        let state = self.layout.state(pane)?;
        self.galleries
            .panes
            .get(&pane)
            .filter(|g| g.active && g.root == state.location && includes_subfolders(state))
    }

    /// The selected files of a gallery with subfolders; `None` when `pane` is not one and
    /// the listing's own selection counts. Checked against what is on show at this moment.
    pub fn gallery_targets(&self, pane: PaneId) -> Option<Vec<VfsUri>> {
        let state = self.layout.state(pane)?;
        if !includes_subfolders(state) {
            return None;
        }
        Some(
            self.gallery_selection(pane, state)
                .map(|(_, tile)| tile.entry.uri.clone())
                .collect(),
        )
    }

    /// Selected tiles that are on show, with their row, in no particular order.
    fn gallery_selection<'a>(
        &'a self,
        pane: PaneId,
        state: &PaneState,
    ) -> impl Iterator<Item = (usize, &'a Arc<Tile>)> {
        let policy = Policy::of(self.show_hidden, state);
        let grouped = state.gallery.group;
        self.gallery(pane)
            .and_then(|g| g.view.as_ref().map(|(_, view)| (g, view)))
            .into_iter()
            .flat_map(|(g, view)| {
                g.selection.iter().filter_map(move |u| {
                    let row = view.position(u)?;
                    Some((g, row, view.tiles.get(row)?))
                })
            })
            .filter(move |(g, _, tile)| {
                policy.shows(tile) && !(grouped && g.collapsed.contains(&tile.folder.path))
            })
            .map(|(_, row, tile)| (row, tile))
    }

    /// The selected entries of a gallery with subfolders in display order, at most `max`.
    pub(crate) fn gallery_entries(&self, pane: PaneId, max: usize) -> Option<Vec<Entry>> {
        let state = self.layout.state(pane)?;
        if !includes_subfolders(state) {
            return None;
        }
        let mut rows: Vec<(usize, &Arc<Tile>)> = self.gallery_selection(pane, state).collect();
        rows.sort_by_key(|(row, _)| *row);
        Some(
            rows.into_iter()
                .take(max)
                .map(|(_, tile)| tile.entry.clone())
                .collect(),
        )
    }

    /// The entry under the cursor of a gallery with subfolders: `Some(None)` when the cursor
    /// is on no tile, `None` when `pane` is not such a gallery.
    pub(crate) fn gallery_cursor_entry(&self, pane: PaneId) -> Option<Option<Entry>> {
        let state = self.layout.state(pane)?;
        if !includes_subfolders(state) {
            return None;
        }
        let policy = Policy::of(self.show_hidden, state);
        let entry = self.gallery(pane).and_then(|g| {
            let (_, view) = g.view.as_ref()?;
            let tile = view.tiles.get(view.position(g.cursor.as_ref()?)?)?;
            policy.shows(tile).then(|| tile.entry.clone())
        });
        Some(entry)
    }

    pub fn gallery_status(&self, pane: PaneId) -> Option<GalleryStatus> {
        let state = self.layout.state(pane)?;
        includes_subfolders(state).then(|| {
            self.gallery(pane)
                .map(|g| g.status.clone())
                .unwrap_or_default()
        })
    }

    /// Whether `tile` of `pane`'s view is selected.
    pub fn gallery_is_selected(&self, pane: PaneId, tile: &Tile) -> bool {
        let Some(state) = self.layout.state(pane) else {
            return false;
        };
        if includes_subfolders(state) {
            tile.usable()
                && self
                    .gallery(pane)
                    .is_some_and(|g| g.selection.contains(&tile.entry.uri))
        } else {
            state.listing.is_selected(&tile.entry.name)
        }
    }

    /// Of a gallery with subfolders: how many files are selected, how many of those have a
    /// known size, and that size. `None` when `pane` is not one.
    pub fn gallery_selected_size(&self, pane: PaneId) -> Option<(usize, usize, u64)> {
        let state = self.layout.state(pane)?;
        includes_subfolders(state).then(|| {
            self.gallery_selection(pane, state).fold(
                (0, 0, 0_u64),
                |(all, known, bytes), (_, tile)| match tile.entry.size {
                    Some(size) => (all + 1, known + 1, bytes.saturating_add(size)),
                    None => (all + 1, known, bytes),
                },
            )
        })
    }

    pub fn gallery_selected_count(&self, pane: PaneId) -> usize {
        let Some(state) = self.layout.state(pane) else {
            return 0;
        };
        if includes_subfolders(state) {
            self.gallery_selection(pane, state).count()
        } else {
            state.listing.selected_count()
        }
    }

    /// The row of the tile under the cursor; `None` while the pane's own folder has it.
    pub fn gallery_cursor(&self, pane: PaneId) -> Option<usize> {
        let state = self.layout.state(pane)?;
        if includes_subfolders(state) {
            let g = self.gallery(pane)?;
            return g.cursor.as_ref().map(|_| g.row);
        }
        let listing = &state.listing;
        (!listing.on_current && !listing.on_parent).then_some(listing.focused_row)
    }

    /// Run `with` on the gallery of `pane` and its up-to-date view.
    fn with_gallery<T>(
        &mut self,
        pane: PaneId,
        with: impl FnOnce(&mut Gallery, &GalleryView) -> T,
    ) -> Option<T> {
        self.gallery(pane)?;
        let view = self.gallery_view(pane)?;
        let g = self.galleries.panes.get_mut(&pane)?;
        Some(with(g, &view))
    }

    /// A click on the tile at `row`.
    pub fn gallery_pick(&mut self, pane: PaneId, row: usize, pick: Pick) {
        if let Some(state) = self.layout.state_mut(pane) {
            state.tree.active = false;
        }
        let recursive = self.layout.state(pane).is_some_and(includes_subfolders);
        if recursive {
            self.with_gallery(pane, |g, view| {
                let Some(uri) = view.uris.get(row) else {
                    return;
                };
                match pick {
                    Pick::Only => g.rows().select_only(Some(uri), row),
                    Pick::Toggle => g.rows().toggle(uri, row),
                    Pick::Extend => g.rows().extend_click(&view.uris, row),
                }
                g.place_cursor(view);
            });
            return;
        }
        let Some(view) = self.gallery_view(pane) else {
            return;
        };
        let (Some(name), Some(state)) = (view.names.get(row), self.layout.state_mut(pane)) else {
            return;
        };
        match pick {
            Pick::Only => state.listing.select_only(Some(name), row),
            Pick::Toggle => state.listing.toggle(name, row),
            Pick::Extend => state.listing.extend_click(&view.names, row),
        }
    }

    /// Move the cursor; with `extend` the selection grows from its fixed end. From the
    /// pane's own folder every step enters the tiles at the first one (`To` goes there).
    pub fn gallery_move(&mut self, pane: PaneId, step: Step, extend: bool) {
        let Some(view) = self.gallery_view(pane) else {
            return;
        };
        if view.tiles.is_empty() {
            return;
        }
        let row = match (self.gallery_cursor(pane), step) {
            (_, Step::To(row)) => row,
            (None, Step::By(_)) => 0,
            (Some(at), Step::By(delta)) => at.saturating_add_signed(delta),
        };
        if let Some(state) = self.layout.state_mut(pane) {
            state.tree.active = false;
        }
        if view.recursive {
            self.with_gallery(pane, |g, view| {
                g.rows().focus_absolute(&view.uris, row, extend);
                g.place_cursor(view);
            });
        } else if let Some(state) = self.layout.state_mut(pane) {
            state.listing.focus_absolute(&view.names, row, extend);
        }
    }

    /// Nothing selected, and the cursor on no tile: the pane's own folder is the subject.
    pub fn gallery_clear(&mut self, pane: PaneId) {
        if let Some(g) = self.galleries.panes.get_mut(&pane) {
            g.selection.clear();
            g.cursor = None;
            g.row = 0;
        }
        if let Some(state) = self.layout.state_mut(pane) {
            state.listing.focus_current();
        }
    }

    /// Select the tile of `uri`, unfolding its group. False when no tile has it.
    pub fn gallery_select_uri(&mut self, pane: PaneId, uri: &VfsUri) -> bool {
        let folder = self.gallery(pane).and_then(|g| {
            let dir = g.relative(&uri.parent()?)?;
            (g.collapsed.contains(&dir) && g.tiles.iter().any(|t| t.entry.uri == *uri))
                .then_some(dir)
        });
        if let Some(folder) = folder
            && let Some(g) = self.galleries.panes.get_mut(&pane)
        {
            g.collapsed.remove(&folder);
            g.view = None;
        }
        let Some(row) = self.gallery_view(pane).and_then(|v| v.position(uri)) else {
            return false;
        };
        self.gallery_pick(pane, row, Pick::Only);
        true
    }

    /// Select All / None / Invert / by pattern in a gallery with subfolders; `None` when
    /// `pane` is not one, else how many names matched.
    pub(crate) fn gallery_select(&mut self, pane: PaneId, what: Select<'_>) -> Option<usize> {
        self.layout
            .state(pane)
            .filter(|st| includes_subfolders(st))?;
        if let Some(state) = self.layout.state_mut(pane) {
            state.tree.active = false;
        }
        let matched = self.with_gallery(pane, |g, view| {
            let mut matched = 0;
            match what {
                Select::All => g.rows().select_all(&view.uris),
                Select::None => g.selection.clear(),
                Select::Invert => {
                    let old = std::mem::take(&mut g.selection);
                    let all = view.uris.iter().filter(|u| !old.contains(*u));
                    g.selection.extend(all.cloned());
                }
                Select::Matching { test, add } => {
                    let hits = view.tiles.iter().filter(|t| test(&t.entry.name));
                    for tile in hits {
                        matched += 1;
                        if add {
                            g.selection.insert(tile.entry.uri.clone());
                        } else {
                            g.selection.remove(&tile.entry.uri);
                        }
                    }
                }
            }
            g.selection.retain(|u| view.by_uri.contains_key(u));
            matched
        });
        Some(matched.unwrap_or(0))
    }

    /// Fold or unfold the group of `folder` (a relative path); without it the group under
    /// the cursor, else the one folded last. `on` is "folded"; without it that flips.
    pub(crate) fn gallery_collapse(
        &mut self,
        pane: PaneId,
        folder: Option<&str>,
        on: Option<bool>,
    ) -> Result<(), FmError> {
        let nothing = || FmError::NotFound("a folder group in this gallery".to_string());
        let grouped = self.layout.state(pane).is_some_and(|s| s.gallery.group);
        let view = self.gallery_view(pane).filter(|v| v.recursive && grouped);
        let view = view.ok_or_else(nothing)?;
        let g = self.galleries.panes.get_mut(&pane).ok_or_else(nothing)?;
        let under_cursor = || {
            let tile = view.tiles.get(view.position(g.cursor.as_ref()?)?)?;
            Some(tile.folder.path.clone())
        };
        let path = folder
            .map(str::to_string)
            .or_else(under_cursor)
            .or_else(|| g.last_group.clone())
            .filter(|p| view.groups.iter().any(|x| x.folder.path == *p))
            .ok_or_else(nothing)?;
        if on.unwrap_or(!g.collapsed.contains(&path)) {
            g.collapsed.insert(path.clone());
        } else {
            g.collapsed.remove(&path);
        }
        g.last_group = Some(path);
        g.view = None;
        // What was folded away leaves the selection now, not on the next frame.
        self.gallery_view(pane);
        Ok(())
    }

    /// Grouping was switched on: the groups of the selected files are open.
    pub(crate) fn gallery_open_selected_groups(&mut self, pane: PaneId) {
        let Some(g) = self.galleries.panes.get_mut(&pane) else {
            return;
        };
        let Some((_, view)) = &g.view else {
            return;
        };
        for uri in g.selection.iter().chain(&g.cursor) {
            if let Some(tile) = view.position(uri).and_then(|row| view.tiles.get(row)) {
                g.collapsed.remove(&tile.folder.path);
            }
        }
    }

    /// Stop searching subfolders; what was found stays.
    pub(crate) fn gallery_stop(&mut self, pane: PaneId) -> Result<(), FmError> {
        self.gallery(pane)
            .filter(|g| g.searching())
            .ok_or(FmError::Unsupported(
                "this pane is not searching subfolders",
            ))?;
        if let Some(g) = self.galleries.panes.get_mut(&pane) {
            g.stop();
        }
        Ok(())
    }

    /// Whether `pane` is searching subfolders right now.
    pub fn gallery_scanning(&self, pane: PaneId) -> bool {
        self.gallery(pane).is_some_and(Gallery::searching)
    }

    /// Tiles to draw in `pane`; `None` while its folder is loading or could not be read.
    pub fn gallery_view(&mut self, pane: PaneId) -> Option<Arc<GalleryView>> {
        let state = self.layout.state(pane)?;
        if includes_subfolders(state) {
            self.deep_view(pane)
        } else {
            self.listed_view(pane)
        }
    }

    fn listed_view(&mut self, pane: PaneId) -> Option<Arc<GalleryView>> {
        let (entries, ix) = self.pane_view(pane)?;
        let location = self.layout.state(pane)?.location.clone();
        let old = self.galleries.listed.get(&pane);
        if let Some(l) = old
            && Arc::ptr_eq(&l.order, &ix.order)
            && l.location == location
        {
            return Some(l.view.clone());
        }
        let root = Folder::root(location.clone());
        let tiles: Vec<Arc<Tile>> = ix
            .order
            .iter()
            .filter_map(|i| entries.get(*i as usize))
            .map(|e| Tile::listed(e.clone(), &root))
            .collect();
        // The cursor stays on its entry when the rows around it change.
        let row = self.layout.state(pane)?.listing.focused_row;
        let at = old
            .filter(|l| l.location == location)
            .and_then(|l| l.view.names.get(row))
            .and_then(|name| tiles.iter().position(|t| t.entry.name == *name));
        if let (Some(at), Some(state)) = (at, self.layout.state_mut(pane)) {
            state.listing.focused_row = at;
        }
        let view = Arc::new(GalleryView {
            files: tiles.len(),
            folders: 1,
            recursive: false,
            revision: self.galleries.next_revision(),
            names: tiles.iter().map(|t| t.entry.name.clone()).collect(),
            uris: Vec::new(),
            by_uri: HashMap::new(),
            groups: Vec::new(),
            tiles,
        });
        self.galleries.listed.insert(
            pane,
            Listed {
                location,
                order: ix.order,
                view: view.clone(),
            },
        );
        Some(view)
    }

    fn deep_view(&mut self, pane: PaneId) -> Option<Arc<GalleryView>> {
        self.gallery(pane)?;
        self.sync_type_rules();
        let state = self.layout.state(pane)?;
        let key = Key {
            hidden: self.show_hidden,
            filter: filter_of(state),
            sort: state.listing.sort.clone(),
            types: match state.listing.sort.key {
                SortKey::Type => self.type_generation(),
                _ => 0,
            },
            group: state.gallery.group,
        };
        let g = self.galleries.panes.get(&pane)?;
        if g.status.phase == Phase::Waiting && g.tiles.is_empty() {
            return None;
        }
        if let Some((k, view)) = &g.view
            && *k == key
            && !(g.due && g.may_rearrange())
        {
            return Some(view.clone());
        }
        let started = Instant::now();
        let policy = Policy::of(self.show_hidden, state);
        let tiles: Vec<Arc<Tile>> = g
            .tiles
            .iter()
            .filter(|t| policy.shows(t))
            .cloned()
            .collect();
        let files = tiles.len();
        let value = |tile: &Tile| self.sort_value(&key.sort, tile);
        let value: Option<ValueOf<'_>> = match key.sort.key {
            SortKey::Name => None,
            _ => Some(&value),
        };
        let done = arrange(
            tiles,
            value,
            &Order {
                descending: key.sort.dir == SortDir::Desc,
                collapsed: key.group.then_some(&g.collapsed),
            },
        );
        let view = Arc::new(GalleryView {
            files,
            folders: done.folders,
            recursive: true,
            revision: self.galleries.next_revision(),
            names: Vec::new(),
            uris: done.tiles.iter().map(|t| t.entry.uri.clone()).collect(),
            by_uri: positions(&done.tiles),
            groups: done.groups,
            tiles: done.tiles,
        });
        let g = self.galleries.panes.get_mut(&pane)?;
        g.follow(&view);
        g.view = Some((key, view.clone()));
        g.due = false;
        g.arranged = Instant::now();
        g.cost = started.elapsed();
        Some(view)
    }

    fn sort_value(&self, sort: &SortSpec, tile: &Tile) -> Option<Value> {
        match sort.key {
            SortKey::Name => None,
            SortKey::Type => Some(Value::text(&self.type_name(&tile.entry))),
            key if crate::props::filled_later(key.column()) => {
                crate::props::sort_value(self, &tile.entry, key.column())
            }
            key => fm_layout::column_key(key.column(), &tile.entry).map(Value::from),
        }
    }
}

fn positions(tiles: &[Arc<Tile>]) -> HashMap<VfsUri, usize> {
    tiles
        .iter()
        .enumerate()
        .filter(|(_, t)| t.usable())
        .map(|(row, t)| (t.entry.uri.clone(), row))
        .collect()
}

impl Gallery {
    /// New results may be sorted in now. While they keep coming this costs at most a tenth
    /// of the time.
    fn may_rearrange(&self) -> bool {
        (self.scan.is_none() && self.dates.next.is_none())
            || self.arranged.elapsed() >= REARRANGE_EVERY.max(self.cost * 10)
            || self.view.as_ref().is_none_or(|(_, v)| v.tiles.is_empty())
    }
}

/// Bring galleries in step with their panes: start one where subfolders are now included,
/// put it away (giving the selection back to the listing) where they no longer are.
pub(crate) fn settle(s: &mut Session) {
    let panes: Vec<(PaneId, bool, VfsUri)> = s
        .layout
        .states
        .iter()
        .map(|(id, st)| (*id, includes_subfolders(st), st.location.clone()))
        .collect();
    for (pane, wanted, location) in panes {
        let known = s.galleries.panes.get(&pane);
        let same = known.is_some_and(|g| g.root == location);
        let active = known.is_some_and(|g| g.active);
        match (wanted, active) {
            (true, true) if same => {}
            (true, _) => enter(s, pane, location, same),
            (false, true) => leave(s, pane, same),
            (false, false) => {
                if !same {
                    s.galleries.panes.remove(&pane);
                }
            }
        }
    }
}

/// `pane` starts showing the files below `location`.
fn enter(s: &mut Session, pane: PaneId, location: VfsUri, known: bool) {
    s.thumbs.cancel(pane);
    s.galleries.set_window(pane, None);
    let hidden = s.show_hidden;
    let entries = s.dirs.entries(&location);
    let Some(listing) = s.layout.state(pane).map(|st| st.listing.clone()) else {
        return;
    };
    let names: BTreeSet<String> = listing.selection().cloned().collect();
    // The rows as they are on screen; what is folded into them now is what gets adopted.
    let under_cursor = (!listing.on_current && !listing.on_parent)
        .then(|| s.pane_view(pane))
        .flatten()
        .and_then(|(entries, ix)| {
            entries
                .get(*ix.order.get(listing.focused_row)? as usize)
                .cloned()
        });
    if !known {
        s.galleries
            .panes
            .insert(pane, Gallery::new(location, hidden));
    }
    let Some(g) = s.galleries.panes.get_mut(&pane) else {
        return;
    };
    g.active = true;
    if g.folders.is_empty()
        && let Some(entries) = &entries
    {
        let root = Folder::root(g.root.clone());
        g.tiles = files_of(entries, &root);
        g.folders.insert(String::new(), root);
        g.status.phase = Phase::Scanning;
    }
    // Back in a gallery the pane left: its own selection still stands if nothing else was
    // picked in between.
    if !(known && g.handed.take().is_some_and(|handed| handed == names)) {
        let file = |e: &&Entry| !e.is_dir_like() && e.meta.unusable.is_none();
        g.selection = entries
            .iter()
            .flat_map(|e| e.iter())
            .filter(|e| names.contains(&e.name))
            .filter(file)
            .map(|e| e.uri.clone())
            .collect();
        g.cursor = under_cursor.as_ref().filter(file).map(|e| e.uri.clone());
        g.collapsed.remove("");
        g.before = Before {
            listing,
            adopted: g.selection.clone(),
        };
    } else {
        g.before = Before::default();
    }
    g.view = None;
    if let Some(state) = s.layout.state_mut(pane) {
        // From here the gallery holds the selection; nothing stays selected by name.
        let listing = &mut state.listing;
        let reveal = listing.reveal.take();
        listing.focus_current();
        listing.reveal = reveal;
    }
    s.gallery_view(pane);
}

/// `pane` no longer shows the subfolders. The listing gets the selected files it can show;
/// files deeper down are never selected there, only remembered here.
fn leave(s: &mut Session, pane: PaneId, same: bool) {
    s.thumbs.cancel(pane);
    s.galleries.set_window(pane, None);
    if !same {
        s.galleries.panes.remove(&pane);
        return;
    }
    let Some(g) = s.galleries.panes.get_mut(&pane) else {
        return;
    };
    g.park();
    let own = |uri: &VfsUri| {
        (uri.parent().as_ref() == Some(&g.root))
            .then(|| uri.file_name().map(str::to_string))
            .flatten()
    };
    let untouched = !g.before.adopted.is_empty() || g.before.listing.selected_count() > 0;
    let untouched = untouched && g.before.adopted == g.selection;
    let names: BTreeSet<String> = if untouched {
        g.before.listing.selection().cloned().collect()
    } else {
        g.selection.iter().filter_map(own).collect()
    };
    let cursor = g.cursor.as_ref().and_then(own);
    let old_row = untouched.then_some(g.before.listing.focused_row);
    let view = s.pane_view(pane);
    let Some(state) = s.layout.state_mut(pane) else {
        return;
    };
    let shown: Vec<String> = view
        .iter()
        .flat_map(|(entries, ix)| {
            ix.order
                .iter()
                .filter_map(|i| entries.get(*i as usize).map(|e| e.name.clone()))
        })
        .collect();
    let listing = &mut state.listing;
    let handed: BTreeSet<String> = shown
        .iter()
        .filter(|n| names.contains(*n))
        .cloned()
        .collect();
    if !handed.is_empty() {
        listing.clear_selection();
        listing.select_matching(&shown, true, |n| handed.contains(n));
    }
    let row = cursor
        .and_then(|c| shown.iter().position(|n| *n == c))
        .or(old_row.filter(|r| *r < shown.len() && !handed.is_empty()));
    if let Some(row) = row {
        if handed.is_empty() {
            listing.clear_selection();
        }
        listing.focused_row = row;
    }
    if let Some(g) = s.galleries.panes.get_mut(&pane) {
        g.handed = Some(handed);
    }
}

/// Start and apply scans. Returns whether anything changed on screen.
pub(crate) fn tick(s: &mut Session) -> bool {
    let mut changed = legacy::resolve(s);
    settle(s);
    let parked = crate::workspace::background_panes(&s.workspaces);
    let layout = &s.layout;
    s.galleries.panes.retain(|pane, g| {
        if layout.state(*pane).is_some() {
            return true;
        }
        // In a workspace that is not on screen it keeps its tiles but does no work.
        if parked.contains(pane) {
            g.park();
            return true;
        }
        false
    });
    s.galleries
        .listed
        .retain(|pane, _| layout.state(*pane).is_some() || parked.contains(pane));
    let panes: Vec<PaneId> = s
        .galleries
        .panes
        .iter()
        .filter(|(_, g)| g.active)
        .map(|(id, _)| *id)
        .collect();
    for pane in panes {
        changed |= advance(s, pane);
        changed |= drain(s, pane);
        ask_dates(s, pane);
        let due = s
            .galleries
            .panes
            .get(&pane)
            .is_some_and(|g| g.due && g.may_rearrange());
        if due {
            s.gallery_view(pane);
            changed = true;
        }
    }
    // Other tiles in the window on screen: their pictures are asked for.
    for pane in s.galleries.window_panes() {
        let Some(window) = s.galleries.window(pane) else {
            continue;
        };
        if s.layout.state(pane).is_some()
            && let Some(view) = s.gallery_view(pane)
            && s.galleries.asked.get(&pane) != Some(&view.revision)
        {
            // A vanished backend just means no pictures; the listing reports the error.
            let _ = crate::thumb_cmds::request(s, pane, window);
        }
    }
    changed
}

/// Start the work a gallery needs next.
fn advance(s: &mut Session, pane: PaneId) -> bool {
    let workspace = s
        .workspaces
        .tabs
        .get(s.workspaces.active)
        .map_or(0, |t| t.uid);
    let show_hidden = s.show_hidden;
    let Some(g) = s.galleries.panes.get_mut(&pane) else {
        return false;
    };
    if g.hidden != show_hidden {
        // Hidden folders were not entered before; leaving them out again needs no search.
        g.restart |= show_hidden || g.searching();
        g.hidden = show_hidden;
    }
    let entries = match s.dirs.state(&g.root) {
        DirState::Ready { entries, .. } => entries,
        DirState::Failed { message, .. } => {
            let failed = Phase::Failed(message);
            if g.status.phase == failed {
                g.changed.clear();
                return false;
            }
            *g = Gallery {
                collapsed: std::mem::take(&mut g.collapsed),
                ..Gallery::new(g.root.clone(), show_hidden)
            };
            g.status.phase = failed;
            return true;
        }
        DirState::Absent | DirState::Loading { .. } => return false,
    };
    let (starts, run) = if g.restart {
        let root = Folder::root(g.root.clone());
        let own = files_of(&entries, &root);
        g.scan = None;
        g.unread.clear();
        g.changed.clear();
        g.fresh = None;
        let first =
            matches!(g.status.phase, Phase::Waiting | Phase::Failed(_)) || g.folders.len() <= 1;
        if first {
            g.tiles = own;
            g.folders = HashMap::from([(String::new(), root.clone())]);
        } else {
            g.fresh = Some(Fresh::default());
        }
        g.restart = false;
        g.due = true;
        g.status = GalleryStatus {
            phase: Phase::Scanning,
            ..GalleryStatus::default()
        };
        let start = Start {
            folder: root,
            entries: Some(entries),
        };
        (vec![start], Run::Full)
    } else if g.scan.is_some() {
        return false;
    } else if !g.unread.is_empty() {
        let starts: Vec<Start> = std::mem::take(&mut g.unread)
            .into_values()
            .map(|folder| Start {
                folder,
                entries: None,
            })
            .collect();
        (starts, Run::Below)
    } else if g.changed_at.is_some_and(|at| at.elapsed() >= SETTLE) {
        g.changed_at = None;
        let starts: Vec<Start> = std::mem::take(&mut g.changed)
            .into_iter()
            .filter_map(|path| {
                let folder = g.folders.get(&path)?.clone();
                let entries = path.is_empty().then(|| entries.clone());
                Some(Start { folder, entries })
            })
            .collect();
        if starts.is_empty() {
            return false;
        }
        (starts, Run::Folders)
    } else {
        return false;
    };
    let backend = match s.backends.require(&g.root) {
        Ok(vfs) => vfs,
        Err(err) => {
            g.status.phase = Phase::Failed(err.to_string());
            return true;
        }
    };
    s.galleries.generation += 1;
    let tag = Tag {
        workspace,
        pane,
        root: g.root.clone(),
        hidden: show_hidden,
        generation: s.galleries.generation,
    };
    g.run = run;
    match Scan::start(backend, tag, starts, run != Run::Folders) {
        Ok(scan) => g.scan = Some(scan),
        Err(err) => {
            g.status.phase = Phase::Failed(err.to_string());
        }
    }
    true
}

/// Apply what the scan of `pane` found since the last frame.
fn drain(s: &mut Session, pane: PaneId) -> bool {
    let workspace = s.workspaces.tabs.get(s.workspaces.active).map(|t| t.uid);
    let Some(g) = s.galleries.panes.get_mut(&pane) else {
        return false;
    };
    let mut changed = false;
    for _ in 0..BATCHES_PER_POLL {
        let Some(scan) = &g.scan else {
            break;
        };
        let current = &scan.tag;
        match scan.results.try_recv() {
            Ok((tag, batch)) => {
                let valid = tag == *current
                    && tag.root == g.root
                    && tag.pane == pane
                    && tag.hidden == g.hidden
                    && Some(tag.workspace) == workspace;
                if !valid {
                    g.restart = true;
                    g.scan = None;
                    break;
                }
                g.apply(batch);
                changed = true;
            }
            Err(crossbeam_channel::TryRecvError::Empty) => break,
            Err(crossbeam_channel::TryRecvError::Disconnected) => {
                // The thread ended without a last batch.
                g.finish(Phase::Failed("The search ended unexpectedly.".to_string()));
                changed = true;
                break;
            }
        }
    }
    changed
}

/// A sort by a value inside the files (Date taken) asks for the missing ones, a few at a
/// time; tiles move as the values come in.
fn ask_dates(s: &mut Session, pane: PaneId) {
    let Some(key) = s.layout.state(pane).map(|st| st.listing.sort.key) else {
        return;
    };
    let column = Some(key.column()).filter(|id| crate::props::filled_later(*id));
    let generation = s.props.generation();
    let pending = s.props.has_pending();
    let Some(g) = s.galleries.panes.get_mut(&pane) else {
        return;
    };
    if g.dates.column != column {
        g.dates = Dates {
            column,
            next: column.map(|_| 0),
            seen: generation,
            tries: 0,
        };
    }
    let (Some(id), Some(mut next)) = (g.dates.column, g.dates.next) else {
        return;
    };
    while s.props.queued() < DATE_REQUESTS
        && let Some(tile) = g.tiles.get(next)
    {
        s.props.want(&tile.entry, id);
        next += 1;
    }
    g.due |= std::mem::replace(&mut g.dates.seen, generation) != generation;
    g.dates.next = Some(next);
    if next >= g.tiles.len() && g.scan.is_none() && !pending {
        // Requests of other lists can push ours out of the queue: look once more.
        let missing = g.tiles.iter().any(|t| !s.props.knows(&t.entry, id));
        if missing && g.dates.tries < 3 {
            g.dates.tries += 1;
            g.dates.next = Some(0);
        } else {
            g.dates.next = None;
            g.due = true;
        }
    }
}
