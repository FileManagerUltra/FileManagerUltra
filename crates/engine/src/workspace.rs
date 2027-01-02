//! Workspace tabs (capability `workspaces`): named collections of panes, each with its own
//! layout, locations and per-pane settings.
//!
//! The *active* tab's layout is `Session::layout`, so every pane command keeps working
//! unchanged; inactive tabs park theirs in the tab. Per-pane engine state (terminals,
//! previews, view indexes) is keyed by `PaneId`, and every tab draws its ids from its own
//! range, so background tabs keep their shells alive. Up to [`MAX_SAVED`] tabs can be
//! saved; the saved set is the only thing written to disk (`workspaces.json`, owner-only,
//! URIs only — never a secret).

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use fm_layout::{Layout, PaneId, PaneKind};
use fm_vfs::{FmError, Scheme, VfsUri};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::content_cmds::{ContentSlot, Zoom};
use crate::content_slot::FileSettings;
use crate::session::Session;

/// Most workspaces that can be saved (open tabs are not limited).
pub const MAX_SAVED: usize = 10;
/// Longest workspace name, in characters.
pub const NAME_MAX: usize = 40;
/// File name inside the config directory.
pub const WORKSPACES_FILE: &str = "workspaces.json";
/// Larger files are ignored (the built-in workspace opens instead).
pub const MAX_WORKSPACES_BYTES: u64 = 8 * 1024 * 1024;
const FORMAT_VERSION: u32 = 1;
/// Pane ids each tab may use before the next range starts.
const PANE_RANGE: PaneId = 1 << 20;

/// What a Content pane remembers about its view (the content itself is re-rendered).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ContentSettings {
    /// Settings of the shown file, restored only if the pane opens on that file again.
    /// (Older versions wrote `pretty` and `wrap` without a file; those are ignored.)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<FileSettings>,
    /// The pane showed folders as thumbnails (before 0.7; see [`crate::gallery`]). Written
    /// only while such a pane waits to become a Files pane.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub thumbs: bool,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub thumb_size: usize,
    #[serde(default = "zoom_fit")]
    pub zoom: Zoom,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

fn zoom_fit() -> Zoom {
    Zoom::Fit
}

/// Everything a workspace restores: the pane tree with its state, plus the settings of the
/// panels that keep theirs in the engine.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Snapshot {
    layout: Layout,
    #[serde(default, alias = "previews")]
    contents: BTreeMap<PaneId, ContentSettings>,
}

/// A saved workspace.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Saved {
    pub name: String,
    /// Changes write back continuously; otherwise only an explicit save updates it.
    #[serde(default)]
    pub auto_save: bool,
    #[serde(default)]
    pub open_at_startup: bool,
    /// Opens on start when no workspace is marked for startup, and replaces the last tab
    /// when it is closed.
    #[serde(default)]
    pub default: bool,
    /// Its tab stays in the leading group of pinned tabs.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pinned: bool,
    pub(crate) snapshot: Value,
    /// Runtime identity (not persisted); an open tab of this workspace carries the same.
    #[serde(skip)]
    pub uid: u64,
}

#[derive(Serialize, Deserialize)]
struct Doc {
    #[serde(default)]
    version: u32,
    #[serde(default)]
    workspaces: Vec<Value>,
}

/// An open tab.
#[derive(Debug)]
pub struct Tab {
    pub uid: u64,
    pub name: String,
    /// Parked layout of an inactive tab; the active tab's lives in `Session::layout`.
    pub(crate) layout: Option<Layout>,
    /// Fingerprint of the state last saved (or first opened); a difference is "unsaved".
    baseline: String,
    /// The untouched built-in tab never asks to be saved.
    pub ephemeral: bool,
    /// Refreshed by [`Session::workspace_tick`] so the tab bar never serializes.
    pub dirty: bool,
    /// Kept in the leading group of the tab row.
    pub pinned: bool,
}

/// The open tabs and the saved set.
#[derive(Debug)]
pub struct Workspaces {
    pub tabs: Vec<Tab>,
    pub active: usize,
    pub saved: Vec<Saved>,
    next_uid: u64,
    next_base: PaneId,
    changed: bool,
    /// Tab uids by last use, most recent first (Ctrl+Tab in `recent` order).
    recent: Vec<u64>,
    /// A Ctrl+Tab walk in progress: the order it started from and where it is.
    walk: Option<Walk>,
    /// Recently closed tabs, newest last, for `workspace.reopen` (memory only).
    pub(crate) closed: Vec<ClosedTab>,
    /// "Close other tabs" in progress: tab uids still to close, next one first. The first
    /// stays listed until it is gone, so a cancelled one ends the rest.
    closing: std::collections::VecDeque<u64>,
    /// The tab the pinned tool dock came from.
    pub(crate) dock_home: Option<u64>,
}

/// Closed tabs kept for reopening.
pub const MAX_CLOSED_TABS: usize = 10;

/// A closed tab as it was: its set-up, name, place in the tab row and saved state.
#[derive(Debug)]
pub(crate) struct ClosedTab {
    value: Value,
    name: String,
    uid: u64,
    index: usize,
    baseline: String,
    ephemeral: bool,
    pinned: bool,
}

#[derive(Debug)]
struct Walk {
    order: Vec<u64>,
    pos: usize,
}

/// What the unsaved-changes dialog is guarding.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum AfterPrompt {
    #[default]
    Quit,
    /// A workspace tab, by uid.
    Close(u64),
    ClosePane(PaneId),
}

/// Raised when quitting or closing would lose something: one prompt lists it all
/// (`close_guard`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UnsavedPrompt {
    pub after: AfterPrompt,
    /// Workspaces with unsaved changes: names, and their tab uids.
    pub names: Vec<String>,
    pub workspaces: Vec<u64>,
    /// PDFs with filled-in fields or signatures not saved: pane and file name.
    pub pdfs: Vec<(PaneId, String)>,
    /// Archives with staged changes: root and file name.
    pub archives: Vec<(VfsUri, String)>,
    /// Editors with unsaved text (autosave off): pane and file name.
    pub editors: Vec<(PaneId, String)>,
    /// Work still running that the quit or close would stop, one line each: on quit
    /// everything, on closing a pane or tab the programs in its terminals.
    pub busy: Vec<String>,
}

/// Which per-workspace flag a command sets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flag {
    AutoSave,
    OpenAtStartup,
    Default,
}

impl Workspaces {
    /// Panes of the tabs that are not showing right now.
    pub(crate) fn parked_panes(&self) -> impl Iterator<Item = PaneId> + '_ {
        self.tabs
            .iter()
            .filter_map(|t| t.layout.as_ref())
            .flat_map(|l| l.states.keys().copied())
    }

    /// One ephemeral tab holding the session's first layout.
    pub(crate) fn new(first: &Layout) -> Self {
        let baseline = serde_json::to_value(Snapshot {
            layout: first.clone(),
            contents: BTreeMap::new(),
        })
        .map(|v| fingerprint(&v, fm_layout::ListingView::default()))
        .unwrap_or_default();
        Self {
            tabs: vec![Tab {
                uid: 1,
                name: "Workspace 1".to_string(),
                layout: None,
                baseline,
                ephemeral: true,
                dirty: false,
                pinned: false,
            }],
            active: 0,
            saved: Vec::new(),
            next_uid: 2,
            next_base: PANE_RANGE,
            changed: false,
            recent: vec![1],
            walk: None,
            closed: Vec::new(),
            closing: std::collections::VecDeque::new(),
            dock_home: None,
        }
    }

    /// Whether a Ctrl+Tab walk is waiting for Ctrl to be released.
    pub fn walking(&self) -> bool {
        self.walk.is_some()
    }

    /// Tab uids for a `recent` walk: the active tab, then the others by last use, then those
    /// never used in tab order.
    fn walk_order(&self) -> Vec<u64> {
        let active = self.tabs.get(self.active).map(|t| t.uid);
        let mut order: Vec<u64> = active.into_iter().collect();
        for uid in self.recent.iter().chain(self.tabs.iter().map(|t| &t.uid)) {
            if !order.contains(uid) && self.tabs.iter().any(|t| t.uid == *uid) {
                order.push(*uid);
            }
        }
        order
    }

    /// `uid` was just used: it moves to the front; closed tabs drop out.
    fn note_use(&mut self, uid: u64) {
        self.recent.retain(|u| *u != uid);
        self.recent.insert(0, uid);
        let tabs = &self.tabs;
        self.recent.retain(|u| tabs.iter().any(|t| t.uid == *u));
    }

    pub fn saved_for(&self, uid: u64) -> Option<&Saved> {
        self.saved.iter().find(|s| s.uid == uid)
    }

    pub fn is_saved(&self, uid: u64) -> bool {
        self.saved_for(uid).is_some()
    }

    /// Startup opens tabs in saved order, so a reorder of the tabs must reach the saved set:
    /// the saved workspaces that are open as tabs take the slots they already hold, in tab
    /// order; closed ones keep their place. Marks the set for writing when anything moved.
    fn saved_follow_tab_order(&mut self) {
        let slots: Vec<usize> = (0..self.saved.len())
            .filter(|&sx| {
                self.saved
                    .get(sx)
                    .is_some_and(|s| self.tabs.iter().any(|t| t.uid == s.uid))
            })
            .collect();
        let mut open: Vec<Saved> = self
            .tabs
            .iter()
            .filter_map(|t| self.saved.iter().find(|s| s.uid == t.uid).cloned())
            .collect();
        if open.len() != slots.len() {
            return;
        }
        let mut moved = false;
        for (sx, saved) in slots.into_iter().zip(open.drain(..)) {
            if let Some(slot) = self.saved.get_mut(sx)
                && slot.uid != saved.uid
            {
                *slot = saved;
                moved = true;
            }
        }
        self.changed |= moved;
    }

    /// How many tabs lead the row pinned.
    fn pinned_count(&self) -> usize {
        self.tabs.iter().take_while(|t| t.pinned).count()
    }

    /// Put pinned tabs first, keeping the order within both groups; the active tab stays
    /// active.
    fn group_pinned(&mut self) {
        let active = self.tabs.get(self.active).map(|t| t.uid);
        self.tabs.sort_by_key(|t| !t.pinned);
        if let Some(ix) = self.tabs.iter().position(|t| Some(t.uid) == active) {
            self.active = ix;
        }
    }

    fn saved_ix(&self, uid: u64) -> Option<usize> {
        self.saved.iter().position(|s| s.uid == uid)
    }

    fn name_taken(&self, name: &str, except: Option<u64>) -> bool {
        let same = |n: &str| n.eq_ignore_ascii_case(name);
        self.tabs
            .iter()
            .any(|t| Some(t.uid) != except && same(&t.name))
            || self
                .saved
                .iter()
                .any(|s| Some(s.uid) != except && same(&s.name))
    }

    fn fresh_name(&self) -> String {
        (1u32..)
            .map(|n| format!("Workspace {n}"))
            .find(|n| !self.name_taken(n, None))
            .unwrap_or_else(|| "Workspace".to_string())
    }

    /// "Work copy", "Work copy 2", …: free, and within [`NAME_MAX`].
    fn copy_name(&self, name: &str) -> String {
        (1u32..)
            .map(|n| {
                let end = match n {
                    1 => " copy".to_string(),
                    n => format!(" copy {n}"),
                };
                let room = NAME_MAX.saturating_sub(end.chars().count());
                let start: String = name.chars().take(room).collect();
                format!("{}{end}", start.trim_end())
            })
            .find(|n| !self.name_taken(n, None))
            .unwrap_or_else(|| self.fresh_name())
    }

    fn alloc_uid(&mut self) -> u64 {
        let uid = self.next_uid;
        self.next_uid += 1;
        uid
    }

    fn alloc_base(&mut self) -> PaneId {
        let base = self.next_base;
        self.next_base = self.next_base.saturating_add(PANE_RANGE);
        base
    }

    /// The saved workspace marked as default, if any.
    pub fn default_saved(&self) -> Option<&Saved> {
        self.saved.iter().find(|s| s.default)
    }
}

/// Validate and normalize a user-given name.
pub fn clean_name(raw: &str) -> Result<String, FmError> {
    let name = raw.trim();
    if name.is_empty() || name.chars().count() > NAME_MAX || name.chars().any(char::is_control) {
        return Err(FmError::InvalidParams(format!(
            "workspace name must be 1-{NAME_MAX} characters, without control characters"
        )));
    }
    Ok(name.to_string())
}

/// What "unsaved changes" compares: the workspace's set-up, not where its panes are.
/// Structure (panes, splits, maximized pane, pane kinds) and settings (sort, widths, pane zoom,
/// preview options, collapsed Places) count. Navigation and momentary state do not: the
/// folder shown, history, tree expansion and focus, selection, cursor, focused pane,
/// scrolling (see [`fm_layout::Layout::setup_only`]); keeping those is what Auto-save is for,
/// and a workspace without it reopens where it was explicitly saved. Pane ids are renumbered
/// from 1 first: every restore moves a workspace to a fresh id range, which is not a change.
/// `default_view` is the preferred view mode: a Files pane that has not picked one yet
/// (`view` unset, as in workspaces saved before view modes) shows the default, so the two
/// compare equal.
fn fingerprint(value: &Value, default_view: fm_layout::ListingView) -> String {
    fn strip(v: &mut Value, default_view: &str) {
        match v {
            Value::Object(map) => {
                for key in ["scroll", "reveal", "scroll_focus", "queue_scroll"] {
                    map.remove(key);
                }
                // A pane's state is the object that holds both `view` and `details`.
                if map.contains_key("details")
                    && map
                        .get("view")
                        .is_some_and(|v| v.is_null() || v.as_str() == Some(default_view))
                {
                    map.remove("view");
                }
                map.values_mut().for_each(|v| strip(v, default_view));
            }
            Value::Array(items) => items.iter_mut().for_each(|v| strip(v, default_view)),
            _ => {}
        }
    }
    let mut v = comparable(value).unwrap_or_else(|| value.clone());
    strip(&mut v, default_view.as_str());
    v.to_string()
}

/// `value`'s set-up with its panes renumbered from 1 in tree order (`None` when it is no
/// snapshot).
fn comparable(value: &Value) -> Option<Value> {
    let Snapshot {
        mut layout,
        contents,
    } = serde_json::from_value(value.clone()).ok()?;
    let map = layout.relabel(1);
    let layout = layout.setup_only();
    let contents = contents
        .into_iter()
        .filter_map(|(old, mut settings)| {
            // They come and go with the shown file: selecting another one is no change.
            settings.file = None;
            map.get(&old).map(|new| (*new, settings))
        })
        .collect();
    serde_json::to_value(Snapshot { layout, contents }).ok()
}

/// One Files pane at home, with the tree rooted at the filesystem root.
fn home_layout(base: u64) -> Layout {
    Layout::single_rooted(home_location(), VfsUri::root_file(), base)
}

pub fn home_location() -> VfsUri {
    crate::goto_cmds::home_dir()
        .and_then(|h| VfsUri::parse(&h).ok())
        .unwrap_or_else(VfsUri::root_file)
}

impl Session {
    /// Whether a pane of tab `ix` shows an archive with unsaved staged changes (the tab
    /// bar marks it).
    pub fn tab_shows_unsaved_archive(&self, ix: usize) -> bool {
        let dirty = crate::archive_cmds::dirty_handles(self);
        if dirty.is_empty() {
            return false;
        }
        self.tab_locations(ix).iter().any(|(_, uri)| {
            uri.archive_handle()
                .is_some_and(|h| dirty.iter().any(|d| d == h))
        })
    }

    /// The panes of tab `ix` (active or parked) and their locations.
    pub(crate) fn tab_locations(&self, ix: usize) -> Vec<(PaneId, VfsUri)> {
        let layout = if ix == self.workspaces.active {
            Some(&self.layout)
        } else {
            self.workspaces.tabs.get(ix).and_then(|t| t.layout.as_ref())
        };
        layout
            .map(|l| {
                l.all_panes()
                    .into_iter()
                    .filter_map(|p| l.state(p).map(|st| (p, st.location.clone())))
                    .collect()
            })
            .unwrap_or_default()
    }
}

impl Session {
    pub(crate) fn evacuate_volume(&mut self, mount: &VfsUri, home: &VfsUri) {
        fn evacuate(layout: &mut Layout, mount: &VfsUri, home: &VfsUri) {
            for id in layout.panes() {
                if let Some(pane) = layout.state_mut(id)
                    && mount.is_same_or_descendant_of(&pane.location)
                {
                    pane.navigate(home.clone());
                    if !pane.tree.root.is_same_or_descendant_of(home) {
                        pane.tree = fm_layout::TreeState::new(VfsUri::root_file());
                    }
                    pane.reveal_location();
                }
            }
        }
        evacuate(&mut self.layout, mount, home);
        for tab in &mut self.workspaces.tabs {
            if let Some(layout) = &mut tab.layout {
                evacuate(layout, mount, home);
            }
        }
    }
    /// The kinds of the panes in workspace tab `ix` (each once, in `PaneKind::ALL` order).
    pub fn workspace_pane_kinds(&self, ix: usize) -> Vec<PaneKind> {
        let Some(layout) = self.tab_layout(ix) else {
            return Vec::new();
        };
        let present: Vec<PaneKind> = layout
            .panes()
            .into_iter()
            .filter_map(|id| layout.state(id).map(|st| st.kind))
            .map(|kind| {
                if kind == PaneKind::Smb {
                    PaneKind::Network
                } else {
                    kind
                }
            })
            .collect();
        PaneKind::ALL
            .into_iter()
            .filter(|kind| present.contains(kind))
            .collect()
    }

    fn tab_layout(&self, ix: usize) -> Option<&Layout> {
        if ix == self.workspaces.active {
            Some(&self.layout)
        } else {
            self.workspaces.tabs.get(ix)?.layout.as_ref()
        }
    }

    fn capture(&self, layout: &Layout) -> Snapshot {
        let contents = layout
            .states
            .iter()
            .filter(|(_, st)| st.kind == PaneKind::Content)
            .filter_map(|(id, _)| {
                let grid = self.galleries.legacy.get(id);
                let slot = self.contents.slots.get(id)?;
                Some((
                    *id,
                    ContentSettings {
                        file: slot.file().to_save(),
                        thumbs: grid.is_some(),
                        thumb_size: grid.map_or(0, |g| g.size),
                        zoom: slot.pane().zoom,
                    },
                ))
            })
            .collect();
        // Terminals save the folder their shell is in, so a restored one starts there.
        let mut layout = layout.clone();
        for (id, state) in &mut layout.states {
            if state.kind == PaneKind::Terminal {
                state.term_dir = self
                    .terminal_dir(*id)
                    .and_then(|dir| VfsUri::parse(&dir).ok());
            }
        }
        Snapshot {
            layout: layout.without_dock_panes(),
            contents,
        }
    }

    fn tab_value(&self, ix: usize) -> Option<Value> {
        let layout = self.tab_layout(ix)?;
        serde_json::to_value(self.capture(layout)).ok()
    }

    /// Whether tab `ix` differs from what was last saved (auto-saved tabs never do).
    pub(crate) fn compute_dirty(&self, ix: usize) -> bool {
        let Some(tab) = self.workspaces.tabs.get(ix) else {
            return false;
        };
        if tab.ephemeral
            || self
                .workspaces
                .saved_for(tab.uid)
                .is_some_and(|s| s.auto_save)
        {
            return false;
        }
        self.tab_value(ix)
            .is_some_and(|v| fingerprint(&v, self.prefs.default_view) != tab.baseline)
    }

    /// Run `change` on the workspace on screen without it counting as an unsaved edit.
    pub(crate) fn without_unsaved_mark(&mut self, change: impl FnOnce(&mut Self)) {
        let ix = self.workspaces.active;
        let edited = self.compute_dirty(ix);
        change(self);
        if !edited
            && let Some(value) = self.tab_value(ix)
            && let Some(tab) = self.workspaces.tabs.get_mut(ix)
        {
            tab.baseline = fingerprint(&value, self.prefs.default_view);
        }
    }

    /// Write the live state of auto-save tabs back into the saved set.
    fn sync_autosaved(&mut self) {
        for ix in 0..self.workspaces.tabs.len() {
            let Some(uid) = self.workspaces.tabs.get(ix).map(|t| t.uid) else {
                continue;
            };
            let Some(sx) = self.workspaces.saved_ix(uid) else {
                continue;
            };
            if !self.workspaces.saved.get(sx).is_some_and(|s| s.auto_save) {
                continue;
            }
            if let Some(value) = self.tab_value(ix)
                && let Some(saved) = self.workspaces.saved.get_mut(sx)
                && saved.snapshot != value
            {
                saved.snapshot = value;
                self.workspaces.changed = true;
            }
        }
    }

    /// Periodic housekeeping (the shell calls it about once a second): refresh the
    /// unsaved markers and sync auto-save tabs. Returns the file text when the saved set
    /// changed and must be written.
    pub fn workspace_tick(&mut self) -> Option<String> {
        let dirty: Vec<bool> = (0..self.workspaces.tabs.len())
            .map(|ix| self.compute_dirty(ix))
            .collect();
        for (tab, d) in self.workspaces.tabs.iter_mut().zip(dirty) {
            tab.dirty = d;
        }
        self.sync_autosaved();
        if !self.workspaces.changed {
            return None;
        }
        self.workspaces.changed = false;
        self.workspace_file()
    }

    /// Ask for the saved set to be returned by the next tick again (a write failed).
    pub fn workspace_retry(&mut self) {
        self.workspaces.changed = true;
    }

    fn workspace_file(&self) -> Option<String> {
        let doc = Doc {
            version: FORMAT_VERSION,
            workspaces: self
                .workspaces
                .saved
                .iter()
                .filter_map(|s| serde_json::to_value(s).ok())
                .collect(),
        };
        serde_json::to_string(&doc).ok()
    }

    /// Names of open tabs with unsaved changes (computed now, not from the cache).
    pub fn workspace_unsaved(&self) -> Vec<(u64, String)> {
        (0..self.workspaces.tabs.len())
            .filter(|ix| self.compute_dirty(*ix))
            .filter_map(|ix| self.workspaces.tabs.get(ix))
            .map(|t| (t.uid, t.name.clone()))
            .collect()
    }

    /// Release what a layout's panes own (shells, previews, thumbnails, view indexes).
    fn forget_layout(&mut self, layout: &Layout) {
        for pane in layout.states.keys().copied() {
            self.drop_terminal(pane);
            self.contents.slots.remove(&pane);
            self.thumbs.cancel(pane);
            self.galleries.forget(pane);
            self.invalidate_view(pane);
        }
        // No thumbnail grid left anywhere: give back the in-memory thumbnails (the disk
        // cache still serves them when a grid opens again).
        let parked = self
            .workspaces
            .tabs
            .iter()
            .filter_map(|t| t.layout.as_ref());
        let grid = |l: &Layout| {
            l.states
                .values()
                .any(|st| st.view == Some(fm_layout::ListingView::Thumbnails))
        };
        if !grid(&self.layout) && !parked.into_iter().any(grid) {
            self.thumbs.clear_memory();
        }
    }

    fn kick_reads(&mut self) {
        // Unconnected SFTP panes fall back to Servers instead of asking to sign in.
        self.normalize_sftp_panes();
        self.restore_dock();
        self.media_visibility_changed();
        let locations: Vec<VfsUri> = self
            .layout
            .states
            .values()
            .filter(|st| {
                !matches!(
                    st.kind,
                    PaneKind::Terminal
                        | PaneKind::Content
                        | PaneKind::Trash
                        | PaneKind::Media
                        | PaneKind::Git
                )
            })
            .map(|st| st.location.clone())
            .collect();
        for uri in locations {
            let _ = self.ensure_read(uri);
        }
    }

    /// Give an open dock its pane again. One that cannot open is collapsed, which is no
    /// change the user made.
    pub(crate) fn restore_dock(&mut self) {
        let dock = &self.layout.dock;
        if dock.showing().is_none() || dock.open_pane().is_some() {
            return;
        }
        let ix = self.workspaces.active;
        let clean = !self.compute_dirty(ix);
        if self.dock_restore() || !clean {
            return;
        }
        let now = self
            .tab_value_of_active()
            .map(|v| fingerprint(&v, self.prefs.default_view));
        if let (Some(now), Some(tab)) = (now, self.workspaces.tabs.get_mut(ix)) {
            tab.baseline = now;
        }
    }

    /// Rebuild a layout from a saved snapshot, on a fresh id range.
    pub(crate) fn restore(&mut self, value: &Value) -> Result<Layout, FmError> {
        let snap: Snapshot = serde_json::from_value(value.clone())
            .map_err(|e| FmError::InvalidParams(format!("saved workspace: {e}")))?;
        let Snapshot {
            mut layout,
            contents,
        } = snap;
        layout.validate()?;
        for st in layout.states.values_mut() {
            // SMB panes were folded into the Network pane.
            if st.kind == PaneKind::Smb {
                let net = VfsUri::network();
                st.kind = PaneKind::Network;
                st.tree = fm_layout::TreeState::new(net.clone());
                st.navigate(net);
            }
            // Saved before trees followed a pane to a phone.
            if st.kind == PaneKind::Files
                && st.location.scheme() == Scheme::Mtp
                && st.tree.root.scheme() != Scheme::Mtp
            {
                st.reveal_location();
            }
            // Only the selected folder is saved: local trees always start at `/`.
            if st.kind == PaneKind::Files
                && st.location.scheme() == Scheme::File
                && st.tree.root.scheme() == Scheme::File
                && st.tree.root != VfsUri::root_file()
            {
                st.tree = fm_layout::TreeState::new(VfsUri::root_file());
                st.reveal_location();
            }
        }
        layout.normalize_media_panes();
        let recursive = self.prefs.recursive_content;
        let (waiting, lost) = crate::gallery::legacy::convert(&mut layout, &contents, recursive);
        if lost {
            self.notice = Some(
                "The folder of a saved thumbnail view is not known; it opens your home folder."
                    .to_string(),
            );
        }
        let base = self.workspaces.alloc_base();
        let map = layout.relabel(base);
        for (old, grid) in waiting {
            if let (Some(new), Some(grid)) = (map.get(&old), grid.relabel(&map)) {
                self.galleries.legacy.insert(*new, grid);
            }
        }
        for (old, settings) in contents {
            let Some(new) = map.get(&old) else { continue };
            if layout.state(*new).map(|s| s.kind) != Some(PaneKind::Content) {
                continue;
            }
            let mut slot = ContentSlot::new();
            *slot.file_mut() = settings.file.unwrap_or_default();
            slot.pane_mut().zoom = settings.zoom;
            self.contents.slots.insert(*new, slot);
        }
        Ok(layout)
    }

    /// A brand-new tab layout: the default workspace when one is marked (and not open in a
    /// tab other than `replacing`, the one this layout takes the place of), else a single
    /// files pane at home.
    fn fresh_layout(&mut self, replacing: Option<u64>) -> (Layout, Option<u64>) {
        let default = self
            .workspaces
            .default_saved()
            .map(|s| (s.snapshot.clone(), s.uid));
        if let Some((value, uid)) = default
            && !self
                .workspaces
                .tabs
                .iter()
                .any(|t| t.uid == uid && Some(t.uid) != replacing)
            && let Ok(layout) = self.restore(&value)
        {
            return (layout, Some(uid));
        }
        let base = self.workspaces.alloc_base();
        (home_layout(base), None)
    }

    fn push_tab(&mut self, layout: Layout, uid: Option<u64>, name: Option<String>) -> usize {
        let uid = uid.unwrap_or_else(|| self.workspaces.alloc_uid());
        let name = name
            .or_else(|| self.workspaces.saved_for(uid).map(|s| s.name.clone()))
            .unwrap_or_else(|| self.workspaces.fresh_name());
        // The state as opened, not the saved text: restoring repairs and migrates the
        // snapshot (fresh pane ids, tree roots, folded panes), and none of that is an edit.
        let baseline = serde_json::to_value(self.capture(&layout))
            .ok()
            .map(|v| fingerprint(&v, self.prefs.default_view))
            .unwrap_or_default();
        let pinned = self.workspaces.saved_for(uid).is_some_and(|s| s.pinned);
        self.workspaces.tabs.push(Tab {
            uid,
            name,
            layout: Some(layout),
            baseline,
            ephemeral: false,
            dirty: false,
            pinned,
        });
        self.workspaces.tabs.len() - 1
    }

    /// Make tab `ix` the active one and count it as used (ending a Ctrl+Tab walk first).
    fn activate(&mut self, ix: usize) -> Result<(), FmError> {
        self.workspace_walk_end();
        self.activate_tab(ix)?;
        if let Some(uid) = self.workspaces.tabs.get(ix).map(|t| t.uid) {
            self.workspaces.note_use(uid);
        }
        Ok(())
    }

    /// Swap tab `ix`'s layout in, without touching the recent order.
    fn activate_tab(&mut self, ix: usize) -> Result<(), FmError> {
        let active = self.workspaces.active;
        if ix == active {
            return Ok(());
        }
        let incoming = self
            .workspaces
            .tabs
            .get_mut(ix)
            .and_then(|t| t.layout.take())
            .ok_or_else(|| FmError::NotFound(format!("workspace tab {ix}")))?;
        let pinned = self.layout.lift_dock();
        let outgoing = std::mem::replace(&mut self.layout, incoming);
        if let Some(dock) = pinned {
            self.layout.land_dock(dock);
        }
        if let Some(tab) = self.workspaces.tabs.get_mut(active) {
            tab.layout = Some(outgoing);
        }
        self.workspaces.active = ix;
        self.path_edit = None;
        self.terminal_selection = None;
        self.pending_kind = None;
        self.kick_reads();
        Ok(())
    }

    /// `workspace.new`
    pub fn workspace_new(&mut self, name: Option<&str>) -> Result<(), FmError> {
        let name = name.map(clean_name).transpose()?;
        if let Some(n) = &name
            && self.workspaces.name_taken(n, None)
        {
            return Err(FmError::InvalidParams(format!("name in use: {n}")));
        }
        let base = self.workspaces.alloc_base();
        let layout = home_layout(base);
        let ix = self.push_tab(layout, None, name);
        self.activate(ix)
    }

    /// `workspace.next` / `workspace.prev`: one step in the `workspace_tab_order` order.
    /// In `recent` order, `hold` keeps the walk open until [`Self::workspace_walk_end`]
    /// (Ctrl released); without it the step is committed at once.
    pub fn workspace_step(&mut self, forward: bool, hold: bool) -> Result<(), FmError> {
        let n = self.workspaces.tabs.len();
        if n < 2 {
            return Ok(());
        }
        if self.prefs.workspace_tab_order == crate::prefs::WorkspaceTabOrder::Cycle {
            let active = self.workspaces.active.min(n - 1);
            let ix = if forward {
                (active + 1) % n
            } else {
                (active + n - 1) % n
            };
            return self.activate(ix);
        }
        if self.workspaces.walk.is_none() {
            let order = self.workspaces.walk_order();
            self.workspaces.walk = Some(Walk { order, pos: 0 });
        }
        let target = self.workspaces.walk.as_mut().and_then(|walk| {
            let len = walk.order.len().max(1);
            walk.pos = if forward {
                (walk.pos + 1) % len
            } else {
                (walk.pos + len - 1) % len
            };
            walk.order.get(walk.pos).copied()
        });
        let ix = target.and_then(|uid| self.workspaces.tabs.iter().position(|t| t.uid == uid));
        let result = match ix {
            Some(ix) => self.activate_tab(ix),
            // The tab closed during the walk: start over from the current order.
            None => {
                self.workspaces.walk = None;
                Ok(())
            }
        };
        if !hold {
            self.workspace_walk_end();
        }
        result
    }

    /// End a Ctrl+Tab walk: the tab it reached becomes the most recently used.
    pub fn workspace_walk_end(&mut self) {
        if self.workspaces.walk.take().is_some()
            && let Some(uid) = self
                .workspaces
                .tabs
                .get(self.workspaces.active)
                .map(|t| t.uid)
        {
            self.workspaces.note_use(uid);
        }
    }

    /// `workspace.switch` (0-based).
    pub fn workspace_switch(&mut self, ix: usize) -> Result<(), FmError> {
        if ix >= self.workspaces.tabs.len() {
            return Err(FmError::NotFound(format!("workspace tab {}", ix + 1)));
        }
        self.activate(ix)
    }

    /// Reorder tabs; the active tab stays active. A tab stays in its group: a pinned one lands
    /// at most after the last pinned one, another at least there.
    pub fn workspace_move(&mut self, from: usize, to: usize) -> Result<(), FmError> {
        let n = self.workspaces.tabs.len();
        if from >= n || to >= n {
            return Err(FmError::NotFound("workspace tab".to_string()));
        }
        let active_uid = self
            .workspaces
            .tabs
            .get(self.workspaces.active)
            .map(|t| t.uid);
        let pinned = self.workspaces.pinned_count();
        let to = if from < pinned {
            to.min(pinned.saturating_sub(1))
        } else {
            to.max(pinned)
        };
        let tab = self.workspaces.tabs.remove(from);
        self.workspaces.tabs.insert(to, tab);
        if let Some(uid) = active_uid
            && let Some(ix) = self.workspaces.tabs.iter().position(|t| t.uid == uid)
        {
            self.workspaces.active = ix;
        }
        self.workspaces.saved_follow_tab_order();
        Ok(())
    }

    /// Close tab `ix` without asking. The last tab is replaced by a fresh default.
    pub fn workspace_close_now(&mut self, ix: usize) -> Result<(), FmError> {
        if ix >= self.workspaces.tabs.len() {
            return Err(FmError::NotFound(format!("workspace tab {}", ix + 1)));
        }
        self.workspace_walk_end();
        self.sync_autosaved();
        self.remember_closed(ix);
        let active = self.workspaces.active;
        if self.workspaces.tabs.len() == 1 {
            let closing = self.workspaces.tabs.first().map(|t| t.uid);
            let (layout, uid) = self.fresh_layout(closing);
            let pinned = self.layout.lift_dock();
            let old = std::mem::replace(&mut self.layout, layout);
            self.forget_layout(&old);
            if let Some(dock) = pinned {
                self.layout.land_dock(dock);
            }
            let fresh_name = self.workspaces.fresh_name();
            let saved_name = uid.and_then(|u| self.workspaces.saved_for(u).map(|s| s.name.clone()));
            let pinned = uid
                .and_then(|u| self.workspaces.saved_for(u))
                .is_some_and(|s| s.pinned);
            let new_uid = uid.unwrap_or_else(|| self.workspaces.alloc_uid());
            let baseline = self
                .tab_value_of_active()
                .map(|v| fingerprint(&v, self.prefs.default_view))
                .unwrap_or_default();
            if let Some(tab) = self.workspaces.tabs.get_mut(0) {
                *tab = Tab {
                    uid: new_uid,
                    name: saved_name.unwrap_or(fresh_name),
                    layout: None,
                    baseline,
                    ephemeral: uid.is_none(),
                    dirty: false,
                    pinned,
                };
            }
            self.kick_reads();
            return Ok(());
        }
        if ix == active {
            let next = if ix + 1 < self.workspaces.tabs.len() {
                ix + 1
            } else {
                ix - 1
            };
            self.activate(next)?;
        }
        let tab = self.workspaces.tabs.remove(ix);
        if let Some(layout) = tab.layout {
            self.forget_layout(&layout);
        }
        if let Some(a) = self.workspaces.tabs.iter().position(|t| t.layout.is_none()) {
            self.workspaces.active = a;
        }
        Ok(())
    }

    /// Keep tab `ix` as it is now so `workspace.reopen` can bring it back. The untouched
    /// built-in tab has nothing worth reopening.
    fn remember_closed(&mut self, ix: usize) {
        let Some(tab) = self.workspaces.tabs.get(ix) else {
            return;
        };
        if tab.ephemeral && !self.compute_dirty(ix) {
            return;
        }
        let Some(value) = self.tab_value(ix) else {
            return;
        };
        let closed = ClosedTab {
            value,
            name: tab.name.clone(),
            uid: tab.uid,
            index: ix,
            baseline: tab.baseline.clone(),
            ephemeral: tab.ephemeral,
            pinned: tab.pinned,
        };
        let list = &mut self.workspaces.closed;
        list.push(closed);
        if list.len() > MAX_CLOSED_TABS {
            list.remove(0);
        }
    }

    /// Closed tabs `workspace.reopen` can bring back.
    pub fn workspace_closed_count(&self) -> usize {
        self.workspaces.closed.len()
    }

    /// `workspace.reopen`: bring back the most recently closed tab where it was, with its
    /// panes, name and unsaved state, and switch to it. Terminals start new shells.
    pub fn workspace_reopen(&mut self) -> Result<(), FmError> {
        let closed = self
            .workspaces
            .closed
            .pop()
            .ok_or_else(|| FmError::NotFound("a closed workspace tab".to_string()))?;
        let layout = self.restore(&closed.value)?;
        // Opened again meanwhile (from the saved list): this one gets its own identity.
        let uid = (!self.workspaces.tabs.iter().any(|t| t.uid == closed.uid)).then_some(closed.uid);
        let name = if self.workspaces.name_taken(&closed.name, None) {
            None
        } else {
            Some(closed.name.clone())
        };
        let ix = self.push_tab(layout, uid, name);
        if let Some(tab) = self.workspaces.tabs.get_mut(ix) {
            tab.pinned = closed.pinned;
            if uid.is_some() {
                tab.baseline = closed.baseline;
                tab.ephemeral = closed.ephemeral;
            }
        }
        // Back to its old place in the row, or the nearest one in its group.
        let pinned = self.workspaces.pinned_count();
        let to = if closed.pinned {
            closed.index.min(pinned)
        } else {
            closed.index.max(pinned)
        }
        .min(ix);
        if to != ix {
            let tab = self.workspaces.tabs.remove(ix);
            self.workspaces.tabs.insert(to, tab);
            if self.workspaces.active >= to {
                self.workspaces.active += 1;
            }
        }
        self.activate(to)?;
        self.workspaces.saved_follow_tab_order();
        Ok(())
    }

    /// `workspace.duplicate`: a new tab right after tab `ix` with the same set-up. Shells and
    /// other running work are not copied: its terminals start new ones.
    pub fn workspace_duplicate(&mut self, ix: usize) -> Result<(), FmError> {
        let missing = || FmError::NotFound(format!("workspace tab {}", ix + 1));
        let (name, pinned) = self
            .workspaces
            .tabs
            .get(ix)
            .map(|t| (t.name.clone(), t.pinned))
            .ok_or_else(missing)?;
        let value = self.tab_value(ix).ok_or_else(missing)?;
        let layout = self.restore(&value)?;
        let name = self.workspaces.copy_name(&name);
        let new = self.push_tab(layout, None, Some(name));
        if let Some(tab) = self.workspaces.tabs.get_mut(new) {
            tab.pinned = pinned;
        }
        self.activate(new)?;
        // The active tab is found again by its layout, wherever it lands.
        let tab = self.workspaces.tabs.remove(new);
        self.workspaces.tabs.insert(ix + 1, tab);
        self.workspaces.active = ix + 1;
        Ok(())
    }

    /// `workspace.pin`: move tab `ix` to the end of the pinned tabs, or out of them to the
    /// first place after. Kept with the workspace when it is a saved one.
    pub fn workspace_pin(&mut self, ix: usize, on: Option<bool>) -> Result<(), FmError> {
        let tab = self
            .workspaces
            .tabs
            .get_mut(ix)
            .ok_or_else(|| FmError::NotFound(format!("workspace tab {}", ix + 1)))?;
        let on = on.unwrap_or(!tab.pinned);
        if tab.pinned == on {
            return Ok(());
        }
        tab.pinned = on;
        let uid = tab.uid;
        self.workspaces.group_pinned();
        if let Some(sx) = self.workspaces.saved_ix(uid)
            && let Some(saved) = self.workspaces.saved.get_mut(sx)
        {
            saved.pinned = on;
            self.workspaces.changed = true;
        }
        self.workspaces.saved_follow_tab_order();
        Ok(())
    }

    /// The tabs `workspace.close_others` closes: all but `ix` and the pinned ones.
    pub fn workspace_others(&self, ix: usize) -> usize {
        let tabs = self.workspaces.tabs.iter().enumerate();
        tabs.filter(|(other, t)| *other != ix && !t.pinned).count()
    }

    /// `workspace.close_others`: close every tab but `ix` and the pinned ones, one by one, each
    /// asking what a single close asks. A cancelled one stays open and ends the rest.
    pub fn workspace_close_others(&mut self, ix: usize) -> Result<(), FmError> {
        self.workspace_switch(ix)?;
        let tabs = self.workspaces.tabs.iter().enumerate();
        self.workspaces.closing = tabs
            .filter(|(other, t)| *other != ix && !t.pinned)
            .map(|(_, t)| t.uid)
            .collect();
        self.close_next_other(false)
    }

    /// Go on with `workspace.close_others` once the close it waits for has been answered and
    /// its saves are done.
    pub(crate) fn close_others_tick(&mut self) {
        if self.workspaces.closing.is_empty() {
            return;
        }
        if let Err(err) = self.close_next_other(true) {
            self.notice = Some(err.to_string());
        }
    }

    /// `asked`: the first tab in the queue has been tried already.
    fn close_next_other(&mut self, mut asked: bool) -> Result<(), FmError> {
        while let Some(uid) = self.workspaces.closing.front().copied() {
            if self.unsaved_prompt.is_some() || self.pending_close.is_some() {
                return Ok(());
            }
            let ix = self.workspaces.tabs.iter().position(|t| t.uid == uid);
            match ix {
                // Still there after its question: cancelled, or saving it failed.
                Some(_) if asked => self.workspaces.closing.clear(),
                Some(ix) => {
                    asked = true;
                    if let Err(err) = self.workspace_close(ix) {
                        self.workspaces.closing.clear();
                        return Err(err);
                    }
                }
                None => {
                    asked = false;
                    self.workspaces.closing.pop_front();
                }
            }
        }
        Ok(())
    }

    fn tab_value_of_active(&self) -> Option<Value> {
        self.tab_value(self.workspaces.active)
    }

    /// Close tab `ix`, asking first when it has unsaved changes (or shows an archive or
    /// PDF with unsaved changes no other tab shows).
    pub fn workspace_close(&mut self, ix: usize) -> Result<(), FmError> {
        let uid = self
            .workspaces
            .tabs
            .get(ix)
            .map(|t| t.uid)
            .ok_or_else(|| FmError::NotFound(format!("workspace tab {}", ix + 1)))?;
        self.close_or_ask(AfterPrompt::Close(uid))
    }

    /// Apply the remembered answer to "Unsaved workspace changes" (`unsaved_workspaces`)
    /// to tabs `uids`. False when the question must be asked: no answer remembered, or
    /// saving failed (the notice says why), so nothing is lost without asking.
    pub(crate) fn answer_unsaved_unasked(&mut self, uids: &[u64]) -> bool {
        match self.prefs.unsaved_workspaces {
            crate::prefs::UnsavedWorkspaces::Ask => false,
            crate::prefs::UnsavedWorkspaces::Discard => true,
            crate::prefs::UnsavedWorkspaces::Save => match self.save_tabs(uids) {
                Ok(()) => true,
                Err(err) => {
                    self.notice = Some(format!("Could not save the workspace: {err}"));
                    false
                }
            },
        }
    }

    fn save_tabs(&mut self, uids: &[u64]) -> Result<(), FmError> {
        for uid in uids {
            if let Some(ix) = self.workspaces.tabs.iter().position(|t| t.uid == *uid) {
                self.workspace_save(ix, None)?;
            }
        }
        Ok(())
    }

    /// `app.quit` (and closing the window): one prompt when anything would be lost or
    /// work is still running, else stop now.
    pub fn request_quit(&mut self) {
        if let Err(e) = self.close_or_ask(AfterPrompt::Quit) {
            self.notice = Some(e.to_string());
        }
    }

    /// Save tab `ix` (optionally under `name`): creates the saved entry or updates it.
    pub fn workspace_save(&mut self, ix: usize, name: Option<&str>) -> Result<(), FmError> {
        if let Some(n) = name {
            self.workspace_rename(ix, n)?;
        }
        let value = self
            .tab_value(ix)
            .ok_or_else(|| FmError::NotFound(format!("workspace tab {}", ix + 1)))?;
        let (uid, tab_name, pinned) = self
            .workspaces
            .tabs
            .get(ix)
            .map(|t| (t.uid, t.name.clone(), t.pinned))
            .ok_or_else(|| FmError::NotFound(format!("workspace tab {}", ix + 1)))?;
        match self.workspaces.saved_ix(uid) {
            Some(sx) => {
                if let Some(s) = self.workspaces.saved.get_mut(sx) {
                    s.snapshot = value.clone();
                    s.name = tab_name;
                    s.pinned = pinned;
                }
            }
            None => {
                if self.workspaces.saved.len() >= MAX_SAVED {
                    return Err(FmError::Unsupported(
                        "at most 10 workspaces can be saved; delete one first",
                    ));
                }
                self.workspaces.saved.push(Saved {
                    name: tab_name,
                    auto_save: false,
                    open_at_startup: false,
                    default: false,
                    pinned,
                    snapshot: value.clone(),
                    uid,
                });
            }
        }
        if let Some(tab) = self.workspaces.tabs.get_mut(ix) {
            tab.baseline = fingerprint(&value, self.prefs.default_view);
            tab.ephemeral = false;
            tab.dirty = false;
        }
        self.workspaces.changed = true;
        Ok(())
    }

    pub fn workspace_rename(&mut self, ix: usize, raw: &str) -> Result<(), FmError> {
        let name = clean_name(raw)?;
        let uid = self
            .workspaces
            .tabs
            .get(ix)
            .map(|t| t.uid)
            .ok_or_else(|| FmError::NotFound(format!("workspace tab {}", ix + 1)))?;
        if self.workspaces.name_taken(&name, Some(uid)) {
            return Err(FmError::InvalidParams(format!("name in use: {name}")));
        }
        if let Some(tab) = self.workspaces.tabs.get_mut(ix) {
            tab.name = name.clone();
            tab.ephemeral = false;
        }
        if let Some(sx) = self.workspaces.saved_ix(uid)
            && let Some(s) = self.workspaces.saved.get_mut(sx)
        {
            s.name = name;
            self.workspaces.changed = true;
        }
        Ok(())
    }

    /// Set a per-workspace flag, saving the tab first when it is not saved yet.
    pub fn workspace_set_flag(&mut self, ix: usize, flag: Flag, on: bool) -> Result<(), FmError> {
        let uid = self
            .workspaces
            .tabs
            .get(ix)
            .map(|t| t.uid)
            .ok_or_else(|| FmError::NotFound(format!("workspace tab {}", ix + 1)))?;
        if !self.workspaces.is_saved(uid) {
            self.workspace_save(ix, None)?;
        }
        self.set_saved_flag(uid, flag, on)
    }

    /// Set a flag on a saved workspace (open or not), addressed by its uid.
    pub fn set_saved_flag(&mut self, uid: u64, flag: Flag, on: bool) -> Result<(), FmError> {
        if flag == Flag::Default && on {
            for s in &mut self.workspaces.saved {
                s.default = false;
            }
        }
        let sx = self
            .workspaces
            .saved_ix(uid)
            .ok_or_else(|| FmError::NotFound("saved workspace".to_string()))?;
        if let Some(s) = self.workspaces.saved.get_mut(sx) {
            match flag {
                Flag::AutoSave => s.auto_save = on,
                Flag::OpenAtStartup => s.open_at_startup = on,
                Flag::Default => s.default = on,
            }
        }
        self.workspaces.changed = true;
        Ok(())
    }

    /// Open a saved workspace by name (switches to it when it is already open).
    pub fn workspace_open_saved(&mut self, name: &str) -> Result<(), FmError> {
        let (uid, value) = self
            .workspaces
            .saved
            .iter()
            .find(|s| s.name.eq_ignore_ascii_case(name))
            .map(|s| (s.uid, s.snapshot.clone()))
            .ok_or_else(|| FmError::NotFound(format!("saved workspace {name:?}")))?;
        if let Some(ix) = self.workspaces.tabs.iter().position(|t| t.uid == uid) {
            return self.activate(ix);
        }
        let layout = self.restore(&value)?;
        let ix = self.push_tab(layout, Some(uid), None);
        self.activate(ix)?;
        self.workspaces.group_pinned();
        Ok(())
    }

    /// Remove a workspace from the saved set. An open tab stays open, unsaved.
    pub fn workspace_delete_saved(&mut self, name: &str) -> Result<(), FmError> {
        let sx = self
            .workspaces
            .saved
            .iter()
            .position(|s| s.name.eq_ignore_ascii_case(name))
            .ok_or_else(|| FmError::NotFound(format!("saved workspace {name:?}")))?;
        let removed = self.workspaces.saved.remove(sx);
        if let Some(ix) = self
            .workspaces
            .tabs
            .iter()
            .position(|t| t.uid == removed.uid)
            && let Some(tab) = self.workspaces.tabs.get_mut(ix)
        {
            tab.baseline.clear();
        }
        self.workspaces.changed = true;
        Ok(())
    }

    /// Replace the built-in tab with the workspaces marked for startup (or the default one).
    /// `text` is the content of `workspaces.json`; anything unreadable is skipped and the
    /// built-in workspace stays. Returns a notice for entries that could not be restored.
    pub fn workspace_startup(&mut self, text: &str) -> Option<String> {
        let doc: Doc = serde_json::from_str(text).ok()?;
        let mut skipped = 0usize;
        let mut saved: Vec<Saved> = Vec::new();
        for value in doc.workspaces.into_iter().take(MAX_SAVED) {
            match serde_json::from_value::<Saved>(value) {
                Ok(mut s) => match clean_name(&s.name) {
                    Ok(name) if !saved.iter().any(|o| o.name.eq_ignore_ascii_case(&name)) => {
                        s.name = name;
                        s.default &= !saved.iter().any(|o| o.default);
                        s.uid = self.workspaces.alloc_uid();
                        saved.push(s);
                    }
                    _ => skipped += 1,
                },
                Err(_) => skipped += 1,
            }
        }
        self.workspaces.saved = saved;

        let mut start: Vec<u64> = self
            .workspaces
            .saved
            .iter()
            .filter(|s| s.open_at_startup)
            .map(|s| s.uid)
            .collect();
        if start.is_empty()
            && let Some(d) = self.workspaces.default_saved()
        {
            start.push(d.uid);
        }
        let mut layouts: Vec<(u64, Layout)> = Vec::new();
        for uid in start {
            let Some(value) = self.workspaces.saved_for(uid).map(|s| s.snapshot.clone()) else {
                continue;
            };
            match self.restore(&value) {
                Ok(mut layout) => {
                    // The dock is a helper: closed when the app starts, whatever was saved.
                    layout.collapse_dock();
                    layouts.push((uid, layout));
                }
                Err(_) => skipped += 1,
            }
        }
        if !layouts.is_empty() {
            let active_uid = layouts
                .iter()
                .find(|(uid, _)| self.workspaces.saved_for(*uid).is_some_and(|s| s.default))
                .map(|(uid, _)| *uid)
                .or_else(|| layouts.first().map(|(uid, _)| *uid));
            let pinned = self.layout.lift_dock();
            let builtin = std::mem::replace(&mut self.layout, Layout::single(VfsUri::root_file()));
            self.forget_layout(&builtin);
            self.workspaces.tabs.clear();
            for (uid, layout) in layouts {
                self.push_tab(layout, Some(uid), None);
            }
            self.workspaces.active = self
                .workspaces
                .tabs
                .iter()
                .position(|t| Some(t.uid) == active_uid)
                .unwrap_or(0);
            self.workspaces.group_pinned();
            let ix = self.workspaces.active;
            if let Some(layout) = self
                .workspaces
                .tabs
                .get_mut(ix)
                .and_then(|t| t.layout.take())
            {
                self.layout = layout;
            }
            if let Some(dock) = pinned {
                self.layout.land_dock(dock);
            }
            self.kick_reads();
        }
        (skipped > 0).then(|| format!("{skipped} saved workspace(s) could not be restored"))
    }
}

/// Read the saved-workspaces file from the config directory (size-capped).
pub fn load_file(dir: &Path) -> Option<String> {
    let path = dir.join(WORKSPACES_FILE);
    if std::fs::metadata(&path).ok()?.len() > MAX_WORKSPACES_BYTES {
        return None;
    }
    std::fs::read_to_string(path).ok()
}

/// Write the saved-workspaces file (owner-only, atomic).
pub fn save_file(dir: &Path, text: &str) -> Result<(), FmError> {
    crate::prefs::write_atomic(dir, WORKSPACES_FILE, text.as_bytes())
}

/// Pane ids of every parked (inactive) tab.
pub(crate) fn background_panes(ws: &Workspaces) -> BTreeSet<PaneId> {
    ws.tabs
        .iter()
        .filter_map(|t| t.layout.as_ref())
        .flat_map(|l| l.states.keys().copied())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Params;

    #[test]
    fn an_unset_view_compares_equal_to_the_default_view() {
        use fm_layout::ListingView;
        let layout = Layout::single_rooted(VfsUri::root_file(), VfsUri::root_file(), 1);
        let snap = |view: Option<ListingView>| {
            let mut l = layout.clone();
            for st in l.states.values_mut() {
                st.view = view;
            }
            serde_json::to_value(Snapshot {
                layout: l,
                contents: BTreeMap::new(),
            })
            .expect("value")
        };
        let unset = fingerprint(&snap(None), ListingView::Regular);
        assert_eq!(
            unset,
            fingerprint(&snap(Some(ListingView::Regular)), ListingView::Regular)
        );
        assert_ne!(
            unset,
            fingerprint(&snap(Some(ListingView::List)), ListingView::Regular)
        );
        let details = |v| fingerprint(&snap(v), ListingView::Details);
        assert_eq!(details(None), details(Some(ListingView::Details)));
    }

    #[test]
    fn a_closed_tab_reopens_where_it_was_with_its_panes() {
        let mut s = Session::new().expect("session");
        for name in ["Work", "Media", "Docs"] {
            s.dispatch("workspace.new", &serde_json::json!({ "name": name }))
                .expect("new");
        }
        // Make "Media" (tab 2) distinct: split it.
        s.workspace_switch(2).expect("switch");
        s.dispatch("pane.split.vertical", &Params::Null)
            .expect("split");
        let panes = s.layout.panes().len();
        assert!(
            s.dispatch("workspace.reopen", &Params::Null).is_err(),
            "nothing closed yet"
        );
        s.workspace_close_now(2).expect("close");
        assert_eq!(s.workspaces.tabs.len(), 3);
        s.workspace_switch(0).expect("switch");

        s.dispatch("workspace.reopen", &Params::Null)
            .expect("reopen");
        let names: Vec<_> = s.workspaces.tabs.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names.get(2), Some(&"Media"));
        assert_eq!(s.workspaces.active, 2);
        assert_eq!(s.layout.panes().len(), panes);
        assert!(s.workspaces.closed.is_empty());
        assert!(s.dispatch("workspace.reopen", &Params::Null).is_err());
    }

    #[test]
    fn closed_tabs_are_capped_and_the_untouched_built_in_tab_is_not_kept() {
        let mut s = Session::new().expect("session");
        // Closing the only, untouched tab: nothing to bring back.
        s.workspace_close_now(0).expect("close");
        assert!(s.workspaces.closed.is_empty());
        for _ in 0..(MAX_CLOSED_TABS + 3) {
            s.dispatch("workspace.new", &Params::Null).expect("new");
            let last = s.workspaces.tabs.len() - 1;
            s.workspace_close_now(last).expect("close");
        }
        assert_eq!(s.workspaces.closed.len(), MAX_CLOSED_TABS);
    }

    #[test]
    fn fresh_layout_roots_the_tree_at_the_filesystem_root() {
        let l = home_layout(10);
        let st = l.state(l.focused()).expect("pane");
        assert_eq!(st.tree.root, VfsUri::root_file());
        assert_eq!(st.location, home_location());
    }

    #[test]
    fn legacy_smb_pane_restores_as_a_network_pane() {
        let mut s = Session::new().expect("session");
        let mut layout = home_layout(10);
        let focused = layout.focused();
        if let Some(st) = layout.state_mut(focused) {
            st.kind = PaneKind::Smb;
        }
        let value = serde_json::to_value(Snapshot {
            layout,
            contents: BTreeMap::new(),
        })
        .expect("json");
        let restored = s.restore(&value).expect("restore");
        let st = restored.state(restored.focused()).expect("pane");
        assert_eq!(st.kind, PaneKind::Network);
        assert_eq!(st.location, VfsUri::network());
    }

    #[test]
    fn duplicate_media_panes_in_saved_workspace_restore_as_files() {
        let mut s = Session::new().expect("session");
        let mut layout = home_layout(10);
        let first = layout.focused();
        let second = layout
            .split(first, fm_layout::Axis::Vertical, 0.5)
            .expect("split");
        layout.state_mut(first).expect("first").kind = PaneKind::Media;
        layout.state_mut(second).expect("second").kind = PaneKind::Media;
        let value = serde_json::to_value(Snapshot {
            layout,
            contents: BTreeMap::new(),
        })
        .expect("json");
        let restored = s.restore(&value).expect("restore");
        let panes = restored.panes();
        assert_eq!(
            restored.state(panes[0]).expect("first").kind,
            PaneKind::Media
        );
        assert_eq!(
            restored.state(panes[1]).expect("second").kind,
            PaneKind::Files
        );
    }

    #[test]
    fn restored_local_pane_roots_its_tree_at_the_filesystem_root() {
        let mut s = Session::new().expect("session");
        let loc = VfsUri::parse("/home/u/code").expect("uri");
        let layout = Layout::single_rooted(loc.clone(), VfsUri::parse("/home/u").expect("uri"), 10);
        let value = serde_json::to_value(Snapshot {
            layout,
            contents: BTreeMap::new(),
        })
        .expect("json");
        let restored = s.restore(&value).expect("restore");
        let st = restored.state(restored.focused()).expect("pane");
        assert_eq!(st.tree.root, VfsUri::root_file());
        assert_eq!(st.location, loc);
        assert!(st.tree.is_expanded(&VfsUri::parse("/home/u").expect("uri")));
    }
}
