//! Pane layout model: a recursive tree of splits and leaves, plus per-pane view state.
//! Pure data with structural invariants — no I/O, no egui.

use std::collections::BTreeMap;

use fm_vfs::{FmError, VfsUri};

pub mod columns;
mod density;
mod dock;
mod gallery;
mod node;
mod presets;
pub mod selection;
mod state;

pub use columns::{
    ColumnGroup, ColumnId, ColumnPref, ColumnSource, ColumnsError, DEFAULT_DETAILS, DetailsColumns,
    ListingView, MAX_DETAILS_COLUMNS, MAX_DETAILS_NAME_WIDTH, MAX_DETAILS_WIDTH,
    MIN_DETAILS_NAME_WIDTH, MIN_DETAILS_WIDTH, details_name_width_ok,
};
pub use density::PaneDensity;
pub use dock::{DEFAULT_DOCK_HEIGHT, Dock, DockTool, MAX_DOCK_HEIGHT, MIN_DOCK_HEIGHT};
pub use gallery::{GallerySettings, THUMB_SIZES};
pub use node::{Axis, Edge, MAX_RATIO, MIN_RATIO, PaneNode};
pub use presets::ColumnPreset;
pub use state::{
    ColKey, ContentSource, DEFAULT_COL_WIDTHS, DEFAULT_TREE_WIDTH, DiffMode, DiffSide, DiffState,
    EditViewState, Focus, GitPaneState, History, ImageCompare, ListingState, MAX_COL_WIDTH,
    MAX_TERM_SCALE, MIN_COL_WIDTH, MIN_TERM_SCALE, MediaPaneState, PaneKind, PaneState,
    PlacesState, SortDir, SortKey, SortSpec, TreeState, column_key, extension_of, zoom_step,
};

/// Stable id of a pane (leaf). Never reused within a layout.
pub type PaneId = u64;

/// Most panes a layout may hold; larger restored layouts are rejected.
pub const MAX_PANES: usize = 64;

/// The full pane tree plus per-pane state and focus bookkeeping.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Layout {
    pub root: PaneNode,
    pub states: BTreeMap<PaneId, PaneState>,
    pub focus: Focus,
    /// When set, only this pane is shown (the others keep their state). Read under its old
    /// name too, so sessions saved before the rename keep their maximized pane.
    #[serde(default, alias = "zoomed")]
    pub maximized: Option<PaneId>,
    /// The tool dock below the panes (absent in older files: collapsed).
    #[serde(default, skip_serializing_if = "Dock::is_default")]
    pub dock: Dock,
    next_id: PaneId,
}

impl Layout {
    /// A single pane at `location` whose tree is rooted at `root`.
    pub fn single_rooted(location: VfsUri, root: VfsUri, first_id: PaneId) -> Self {
        let mut l = Self::single(location.clone());
        l.states.insert(1, PaneState::new_rooted(location, root));
        l.relabel(first_id);
        l
    }

    /// A single pane at `location`.
    pub fn single(location: VfsUri) -> Self {
        let mut states = BTreeMap::new();
        states.insert(1, PaneState::new(location));
        Self {
            root: PaneNode::Leaf(1),
            states,
            focus: Focus {
                focused: 1,
                previous: None,
                last_files: Some(1),
                last_git: None,
                last_editor: None,
            },
            maximized: None,
            dock: Dock::default(),
            next_id: 2,
        }
    }

    /// A single pane whose id is `first_id`, so layouts that share one session never clash.
    pub fn single_at(location: VfsUri, first_id: PaneId) -> Self {
        let mut l = Self::single(location);
        l.relabel(first_id);
        l
    }

    /// Renumber the panes `first_id`, `first_id + 1`, … in painting order and return the
    /// old → new map. Per-pane engine state is keyed by id, so every layout of a session
    /// takes ids from its own range.
    pub fn relabel(&mut self, first_id: PaneId) -> BTreeMap<PaneId, PaneId> {
        // The dock's panes are not in the tree; the engine makes new ones.
        *self = self.clone().without_dock_panes();
        let map: BTreeMap<PaneId, PaneId> = self
            .panes()
            .into_iter()
            .enumerate()
            .map(|(i, old)| (old, first_id.saturating_add(i as PaneId)))
            .collect();
        self.root.relabel(&map);
        let old_states = std::mem::take(&mut self.states);
        for (old, st) in old_states {
            if let Some(new) = map.get(&old) {
                self.states.insert(*new, st);
            }
        }
        for st in self.states.values_mut() {
            match st.content_source {
                ContentSource::Pane(p) => {
                    st.content_source = map
                        .get(&p)
                        .map_or(ContentSource::Follow, |n| ContentSource::Pane(*n));
                }
                ContentSource::Editor(p) => {
                    st.content_source = map
                        .get(&p)
                        .map_or(ContentSource::Follow, |n| ContentSource::Editor(*n));
                }
                ContentSource::Follow => {}
            }
        }
        let remap = |p: PaneId| map.get(&p).copied();
        self.focus.focused = remap(self.focus.focused)
            .or_else(|| self.states.keys().next().copied())
            .unwrap_or(first_id);
        self.focus.previous = self.focus.previous.and_then(remap);
        self.focus.last_files = self.focus.last_files.and_then(remap);
        self.focus.last_git = self.focus.last_git.and_then(remap);
        self.focus.last_editor = self.focus.last_editor.and_then(remap);
        self.maximized = self.maximized.and_then(remap);
        self.next_id = first_id.saturating_add(map.len() as PaneId);
        map
    }

    /// Check a layout that came from outside (a saved workspace): the tree and the state
    /// map must describe the same panes, and soft values (ratios, widths, focus) are
    /// repaired. Never panics on hostile data.
    pub fn validate(&mut self) -> Result<(), FmError> {
        let panes = self.panes();
        let bad = |what: &str| FmError::InvalidParams(format!("saved layout: {what}"));
        if panes.is_empty() || panes.len() > MAX_PANES {
            return Err(bad("pane count out of range"));
        }
        let unique: std::collections::BTreeSet<PaneId> = panes.iter().copied().collect();
        if unique.len() != panes.len() {
            return Err(bad("duplicate pane"));
        }
        if self.states.len() != panes.len() || !panes.iter().all(|p| self.states.contains_key(p)) {
            return Err(bad("pane states do not match the tree"));
        }
        let f = |v: &mut f32| {
            if !v.is_finite() || *v < 0.0 {
                *v = 0.0;
            }
        };
        for st in self.states.values_mut() {
            // History is not saved: back/forward start at the restored folder.
            st.history = History::new(st.location.clone());
            f(&mut st.tree.scroll);
            f(&mut st.listing.scroll);
            if !st.tree_width.is_finite() {
                st.tree_width = DEFAULT_TREE_WIDTH;
            }
            if st.col_widths == state::LEGACY_COL_WIDTHS {
                st.col_widths = DEFAULT_COL_WIDTHS;
            }
            for ix in 0..3 {
                let w = st.col_widths.get(ix).copied().unwrap_or(0.0);
                st.set_col_width(ix, w);
                if !w.is_finite() {
                    st.reset_col_width(ix);
                }
            }
        }
        Ok(())
    }

    /// Split the pane `target`, returning the new pane's id. The new pane
    /// inherits a copy of the target's state and becomes focused; its view mode is left
    /// unset so the engine gives it the default view preference.
    pub fn split(&mut self, target: PaneId, axis: Axis, ratio: f32) -> Result<PaneId, FmError> {
        // From the dock, the pane used before it is split.
        let target = if self.is_docked(target) {
            self.tree_focused()
        } else {
            target
        };
        if !self.root.contains(target) {
            return Err(FmError::NotFound(format!("pane {target}")));
        }
        let state = self
            .states
            .get(&target)
            .cloned()
            .ok_or_else(|| FmError::NotFound(format!("pane state {target}")))?;
        let mut state = state;
        state.view = None;
        let new_id = self.next_id;
        self.next_id += 1;
        self.states.insert(new_id, state);
        self.root.split_leaf(target, axis, ratio, new_id);
        self.focus_new(new_id);
        self.fix_maximize();
        Ok(new_id)
    }

    /// Close `target`, promoting its sibling. The last pane cannot be closed.
    pub fn close(&mut self, target: PaneId) -> Result<(), FmError> {
        if self.is_docked(target) {
            self.close_docked(target);
            return Ok(());
        }
        if matches!(self.root, PaneNode::Leaf(_)) {
            return Err(FmError::Unsupported("cannot close the last pane"));
        }
        if !self.root.contains(target) {
            return Err(FmError::NotFound(format!("pane {target}")));
        }
        let panes = self.panes();
        let survivors: Vec<PaneId> = panes.iter().copied().filter(|p| *p != target).collect();
        // A focused dock keeps the keyboard.
        let docked = Some(self.focus.focused).filter(|p| self.is_docked(*p));
        let old_focused = self.tree_focused();
        let old_previous = self.focus.previous;
        let focused_after = if old_focused != target && survivors.contains(&old_focused) {
            old_focused
        } else {
            old_previous
                .filter(|p| *p != target && survivors.contains(p))
                .or_else(|| survivors.first().copied())
                .ok_or(FmError::Unsupported("cannot close the last pane"))?
        };
        self.root.close_leaf(target);
        self.states.remove(&target);
        for st in self.states.values_mut() {
            if matches!(st.content_source, ContentSource::Pane(p) | ContentSource::Editor(p) if p == target)
            {
                st.content_source = ContentSource::Follow;
            }
        }
        if self.focus.last_files == Some(target) {
            self.focus.last_files = None;
        }
        if self.focus.last_git == Some(target) {
            self.focus.last_git = None;
        }
        if self.focus.last_editor == Some(target) {
            self.focus.last_editor = None;
        }
        self.focus.focused = focused_after;
        self.focus.previous = old_previous
            .filter(|p| *p != target && *p != focused_after && survivors.contains(p))
            .or_else(|| survivors.iter().copied().find(|p| *p != focused_after));
        if let Some(pane) = docked {
            self.move_focus(pane);
        }
        self.fix_maximize();
        Ok(())
    }

    /// Swap the positions of two panes (ids — and therefore their state — follow).
    pub fn swap(&mut self, x: PaneId, y: PaneId) -> Result<(), FmError> {
        if x == y {
            return Ok(());
        }
        if !self.root.contains(x) || !self.root.contains(y) {
            return Err(FmError::NotFound("swap: unknown pane".to_string()));
        }
        self.root.swap_leaves(x, y);
        Ok(())
    }

    /// Re-insert `pane` beside `target` on `edge`; state and focus travel with the pane.
    /// Validates before touching the tree, so a failed move changes nothing.
    pub fn move_pane(&mut self, pane: PaneId, target: PaneId, edge: Edge) -> Result<(), FmError> {
        if pane == target {
            return Err(FmError::InvalidParams(
                "cannot move a pane onto itself".to_string(),
            ));
        }
        if !self.root.contains(pane) || !self.root.contains(target) {
            return Err(FmError::NotFound("move: unknown pane".to_string()));
        }
        if !self.root.close_leaf(pane) || !self.root.insert_beside(target, pane, edge) {
            return Err(FmError::Unsupported("pane could not be moved"));
        }
        self.focus_pane(pane)?;
        self.maximized = None;
        Ok(())
    }

    /// Equal space for panes along every split's axis.
    pub fn equalize(&mut self) {
        self.root.equalize();
    }

    /// The equalised ratio of one split (by handle), for a double-click reset.
    pub fn equal_ratio_at(&self, a_first: PaneId, b_first: PaneId) -> Option<f32> {
        self.root.equal_ratio_at(a_first, b_first)
    }

    pub fn set_ratio_at(&mut self, a_first: PaneId, b_first: PaneId, ratio: f32) -> bool {
        self.root.set_ratio_at(a_first, b_first, ratio)
    }

    pub fn equal_ratio(&self, handle: PaneId) -> Option<f32> {
        self.root.equal_ratio(handle)
    }

    /// Flip the split holding `pane` between side-by-side and stacked. False when there is none.
    pub fn rotate(&mut self, pane: PaneId) -> bool {
        self.root.rotate_parent(pane)
    }

    /// Move the nearest divider around `pane` on `axis` by `delta` (positive = right/down).
    pub fn resize(&mut self, pane: PaneId, axis: Axis, delta: f32) -> bool {
        delta.is_finite() && self.root.nudge(pane, axis, delta)
    }

    /// Show only the focused pane, or restore the full layout.
    pub fn toggle_maximize(&mut self) {
        self.maximized = match self.maximized {
            Some(_) => None,
            None if self.panes().len() > 1 && !self.is_docked(self.focus.focused) => {
                Some(self.focus.focused)
            }
            None => None,
        };
    }

    /// Remember the focused pane as the latest Files, Git or editor pane. Call once per
    /// frame/poll.
    pub fn touch_files_focus(&mut self) {
        self.note_tool_focus();
        let f = self.focus.focused;
        match self.states.get(&f).map(|s| s.kind) {
            Some(kind) if kind.is_files() => {
                self.focus.last_files = Some(f);
                self.focus.last_git = None;
                self.focus.last_editor = None;
            }
            Some(PaneKind::Git) => {
                self.focus.last_git = Some(f);
                self.focus.last_editor = None;
            }
            Some(PaneKind::Content) if self.is_live_source(f) => self.focus.last_editor = Some(f),
            _ => {}
        }
    }

    /// Makes Files pane `pane` the one a Content pane following focus shows, as if it had
    /// just been focused. Ignored for any other pane kind.
    pub fn note_files_focus(&mut self, pane: PaneId) {
        if self.states.get(&pane).is_some_and(|s| s.kind.is_files()) {
            self.focus.last_files = Some(pane);
            self.focus.last_git = None;
            self.focus.last_editor = None;
        }
    }

    /// A Content pane in Edit mode that is not itself a live preview: another Content pane
    /// may show its text live.
    fn is_live_source(&self, pane: PaneId) -> bool {
        self.states.get(&pane).is_some_and(|s| {
            s.kind == PaneKind::Content
                && s.edit.is_some()
                && !matches!(s.content_source, ContentSource::Editor(_))
        })
    }

    /// The editor a Content pane previews live: the one it is pinned to, or, while it
    /// follows focus, an editor focused more recently than any Files or Git pane. A pane in
    /// Edit mode never follows an editor.
    pub fn content_editor_source(&self, content: PaneId) -> Option<PaneId> {
        let state = self.states.get(&content)?;
        match state.content_source {
            ContentSource::Editor(id) => Some(id),
            ContentSource::Follow if state.edit.is_none() => self
                .focus
                .last_editor
                .filter(|e| *e != content && self.is_live_source(*e)),
            _ => None,
        }
    }

    /// The Git pane a Content pane shows (the selected change): the one it is pinned to, or,
    /// while it follows focus, a Git pane focused more recently than any Files pane (and no
    /// editor focused since).
    pub fn content_git_source(&self, content: PaneId) -> Option<PaneId> {
        let is_git = |id: &PaneId| self.states.get(id).is_some_and(|s| s.kind == PaneKind::Git);
        match self.states.get(&content).map(|s| s.content_source) {
            Some(ContentSource::Follow) if self.content_editor_source(content).is_none() => {
                self.focus.last_git.filter(is_git)
            }
            Some(ContentSource::Pane(id)) => Some(id).filter(is_git),
            _ => None,
        }
    }

    /// The pane a Content pane shows right now: the editor it previews live, else its Git
    /// source, else its Files target. This is what its pin pins.
    pub fn content_shown(&self, content: PaneId) -> Option<PaneId> {
        self.content_editor_source(content)
            .or_else(|| self.content_git_source(content))
            .or_else(|| self.content_target(content))
    }

    /// The Files pane focused most recently (or the first one), whose folder a Git pane
    /// follows.
    pub fn latest_files_pane(&self) -> Option<PaneId> {
        let is_files = |id: &PaneId| self.states.get(id).is_some_and(|s| s.kind.is_files());
        self.focus
            .last_files
            .filter(is_files)
            .or_else(|| self.panes().into_iter().find(is_files))
    }

    /// The Files pane a Content pane shows, or `None` when the layout has no Files pane or the
    /// Content pane is pinned to a Git pane.
    pub fn content_target(&self, content: PaneId) -> Option<PaneId> {
        let is_files =
            |id: &PaneId| *id != content && self.states.get(id).is_some_and(|s| s.kind.is_files());
        let pinned = match self.states.get(&content).map(|s| s.content_source) {
            Some(ContentSource::Pane(id)) => Some(id),
            _ => None,
        };
        if pinned.is_some_and(|id| {
            self.states
                .get(&id)
                .is_some_and(|s| s.kind == PaneKind::Git)
        }) {
            return None;
        }
        pinned
            .filter(is_files)
            .or_else(|| self.focus.last_files.filter(is_files))
            .or_else(|| self.panes().into_iter().find(is_files))
    }

    fn fix_maximize(&mut self) {
        if self
            .maximized
            .is_some_and(|z| z != self.tree_focused() || !self.root.contains(z))
        {
            self.maximized = None;
        }
    }

    /// Update a split's ratio via its handle (the left/top leaf id). No I/O.
    pub fn set_ratio(&mut self, handle: PaneId, ratio: f32) -> bool {
        self.root.set_ratio(handle, ratio)
    }

    /// Leaf ids in painting order.
    pub fn panes(&self) -> Vec<PaneId> {
        self.root.panes()
    }

    /// The layout's set-up without navigation (see [`PaneState::setup_only`]): the pane tree,
    /// split ratios and maximized pane stay; every pane drops where it is, and which pane has
    /// focus is reset to the first.
    pub fn setup_only(&self) -> Self {
        let mut layout = self.clone();
        for state in layout.states.values_mut() {
            *state = state.setup_only();
        }
        // A collapsed dock is no set-up, whatever it showed last.
        let dock = layout.dock.saved_part();
        layout.dock = if dock.open { dock } else { Dock::default() };
        if let Some(first) = layout.panes().first().copied() {
            layout.focus = Focus {
                focused: first,
                previous: None,
                last_files: None,
                last_git: None,
                last_editor: None,
            };
        }
        layout
    }

    /// Keep the first Media pane in painting order and demote any restored duplicates.
    pub fn normalize_media_panes(&mut self) -> bool {
        let mut found = false;
        let mut changed = false;
        for pane in self.panes() {
            let Some(state) = self.states.get_mut(&pane) else {
                continue;
            };
            if state.kind != PaneKind::Media {
                continue;
            }
            if found {
                state.kind = PaneKind::Files;
                changed = true;
            } else {
                found = true;
            }
        }
        changed
    }

    pub fn state(&self, id: PaneId) -> Option<&PaneState> {
        self.states.get(&id)
    }

    pub fn state_mut(&mut self, id: PaneId) -> Option<&mut PaneState> {
        self.states.get_mut(&id)
    }

    /// Move focus to `id` (stashing the old one as previous). Errors if unknown.
    pub fn focus_pane(&mut self, id: PaneId) -> Result<(), FmError> {
        if !self.states.contains_key(&id) {
            return Err(FmError::NotFound(format!("pane {id}")));
        }
        if self.is_waiting(id) {
            return Err(FmError::Unsupported(
                "this pane is behind the dock kept open in all workspaces",
            ));
        }
        self.move_focus(id);
        self.fix_maximize();
        Ok(())
    }

    pub fn focused(&self) -> PaneId {
        self.focus.focused
    }

    /// Focus the next leaf in painting order, wrapping.
    pub fn focus_next(&mut self) {
        let panes = self.visible_panes();
        if panes.is_empty() {
            return;
        }
        let pos = panes
            .iter()
            .position(|p| *p == self.focus.focused)
            .unwrap_or(0);
        let Some(&next) = panes.get((pos + 1) % panes.len()) else {
            return;
        };
        // focus_next cycles without stashing "previous" as the swap partner —
        // Tab-swap uses `swap_focused_with_previous`, not this.
        if self.is_docked(next) || self.is_docked(self.focus.focused) {
            let previous = self.focus.previous;
            self.move_focus(next);
            self.focus.previous = previous;
        } else {
            self.focus.focused = next;
        }
        self.fix_maximize();
    }

    /// Commander-style Tab: swap the focused pane with the previously focused
    /// one; focus lands on the swap partner (the pane that was focused before).
    pub fn swap_focused_with_previous(&mut self) -> Result<(), FmError> {
        // The dock swaps with nothing: Tab goes back to the pane used before it.
        if self.is_docked(self.focus.focused) {
            self.focus.focused = self.tree_focused();
            return Ok(());
        }
        let prev = self
            .focus
            .previous
            .ok_or(FmError::Unsupported("no previous pane to swap with"))?;
        let cur = self.focus.focused;
        self.swap(cur, prev)?;
        // After the exchange, follow the pane that used to be `prev`.
        self.focus.focused = prev;
        self.focus.previous = Some(cur);
        self.fix_maximize();
        Ok(())
    }

    fn focus_new(&mut self, id: PaneId) {
        self.move_focus(id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layout() -> Layout {
        Layout::single(VfsUri::parse("/home/alice").expect("static uri"))
    }

    #[test]
    fn single_pane_is_leaf() {
        let l = layout();
        assert_eq!(l.panes(), vec![1]);
        assert!(l.state(1).is_some());
        assert_eq!(l.focused(), 1);
    }

    #[test]
    fn split_adds_a_pane_and_keeps_ids_stable() {
        let mut l = layout();
        let b = l.split(1, Axis::Vertical, 0.3).expect("split");
        assert_eq!(l.panes(), vec![1, b]);
        assert_eq!(l.panes(), vec![1, 2]);
        let c = l.split(1, Axis::Horizontal, 0.5).expect("split");
        assert_eq!(l.panes(), vec![1, c, b]);
        assert_ne!(b, c);
        // ratios are clamped
        if let PaneNode::Split { ratio, .. } = &l.root {
            assert!((ratio - 0.3).abs() < f32::EPSILON);
        } else {
            panic!("expected split");
        }
        assert_eq!(l.focused(), c, "new pane is focused");
    }

    #[test]
    fn media_normalization_keeps_first_pane_in_painting_order() {
        let mut l = layout();
        let second = l.split(1, Axis::Vertical, 0.5).expect("split");
        l.state_mut(1).expect("first").kind = PaneKind::Media;
        l.state_mut(second).expect("second").kind = PaneKind::Media;
        assert!(l.normalize_media_panes());
        assert_eq!(l.state(1).expect("first").kind, PaneKind::Media);
        assert_eq!(l.state(second).expect("second").kind, PaneKind::Files);
        assert!(!l.normalize_media_panes());
    }

    #[test]
    fn ratio_clamping_and_nan() {
        let mut l = layout();
        l.split(1, Axis::Horizontal, f32::NAN).expect("split");
        if let PaneNode::Split { ratio, .. } = &l.root {
            assert_eq!(*ratio, 0.5);
        } else {
            panic!("expected split");
        }
        let mut l3 = layout();
        l3.split(1, Axis::Horizontal, 7.0).expect("split");
        if let PaneNode::Split { ratio, .. } = &l3.root {
            assert_eq!(*ratio, MAX_RATIO);
        } else {
            panic!("expected split");
        }
        let mut l4 = layout();
        l4.split(1, Axis::Horizontal, -1.0).expect("split");
        if let PaneNode::Split { ratio, .. } = &l4.root {
            assert_eq!(*ratio, MIN_RATIO);
        } else {
            panic!("expected split");
        }
    }

    #[test]
    fn close_promotes_sibling_and_last_is_undeletable() {
        let mut l = layout();
        let b = l.split(1, Axis::Vertical, 0.5).expect("split");
        l.close(b).expect("close");
        assert_eq!(l.panes(), vec![1]);
        assert!(l.state(b).is_none());
        assert_eq!(l.focused(), 1, "focus moves to the survivor");
        let err = l.close(1).expect_err("close last");
        assert!(err.to_string().contains("last pane"));
    }

    #[test]
    fn closing_new_split_returns_focus_to_previously_active_pane() {
        let mut l = layout();
        let b = l.split(1, Axis::Vertical, 0.5).expect("split");
        let c = l.split(b, Axis::Horizontal, 0.5).expect("split");

        assert_eq!(l.focused(), c);
        assert_eq!(l.focus.previous, Some(b));
        l.close(c).expect("close");

        assert_eq!(l.focused(), b, "restore the pane active before the split");
        assert_ne!(l.focus.previous, Some(c));
        assert!(l.focus.previous.is_none_or(|p| l.state(p).is_some()));
    }

    #[test]
    fn close_nested() {
        let mut l = layout();
        let b = l.split(1, Axis::Vertical, 0.5).expect("split");
        let c = l.split(1, Axis::Horizontal, 0.5).expect("split");
        l.close(c).expect("close");
        assert_eq!(l.panes(), vec![1, b]);
    }

    #[test]
    fn swap_preserves_pane_set() {
        let mut l = layout();
        let b = l.split(1, Axis::Vertical, 0.5).expect("split");
        let before: Vec<_> = l.panes();
        l.swap(1, b).expect("swap");
        assert_eq!(l.panes(), vec![b, 1]);
        let mut sorted = l.panes();
        sorted.sort();
        let mut expected = before;
        expected.sort();
        assert_eq!(sorted, expected);
        l.swap(99, 1).expect_err("unknown pane");
    }

    #[test]
    fn split_unknown_pane_errors() {
        let mut l = layout();
        assert!(l.split(42, Axis::Vertical, 0.5).is_err());
    }

    #[test]
    fn split_preserves_sibling_state_and_moves_it() {
        let mut l = layout();
        {
            let s = l.state_mut(1).expect("state");
            s.tree
                .expand(VfsUri::parse("/home/alice/docs").expect("uri"));
            s.listing.sort.header_click(SortKey::Size);
            s.listing.select_only(Some("file.txt"), 3);
        }
        let b = l.split(1, Axis::Vertical, 0.5).expect("split");
        // The original pane keeps its view state.
        let s1 = l.state(1).expect("state");
        assert!(
            s1.tree
                .is_expanded(&VfsUri::parse("/home/alice/docs").expect("uri"))
        );
        assert_eq!(s1.listing.sort.key, SortKey::Size);
        assert!(s1.listing.is_selected("file.txt"));
        assert_eq!(s1.listing.focused_row, 3);
        // The new pane inherits a copy.
        let sb = l.state(b).expect("state");
        assert_eq!(sb.listing.sort.key, SortKey::Size);
    }

    #[test]
    fn focus_tracking_and_next_cycles() {
        let mut l = layout();
        let b = l.split(1, Axis::Vertical, 0.5).expect("split");
        assert_eq!(l.focused(), b);
        let c = l.split(1, Axis::Horizontal, 0.5).expect("split");
        assert_eq!(l.focused(), c);
        l.focus_next();
        assert_eq!(l.focused(), b, "next leaf in painting order");
        l.focus_next();
        assert_eq!(l.focused(), 1, "wraps to the first leaf");
        l.focus_pane(b).expect("focus");
        assert_eq!(l.focused(), b);
        l.focus_pane(99).expect_err("unknown");
    }

    #[test]
    fn tab_swaps_two_most_recent_panes() {
        let mut l = layout();
        let b = l.split(1, Axis::Vertical, 0.5).expect("split");
        // focused b (new), previous 1
        l.swap_focused_with_previous().expect("tab");
        assert_eq!(l.focused(), 1, "focus lands on the swap partner");
        assert_eq!(l.panes(), vec![b, 1], "positions exchanged");
        // state followed the ids
        assert_eq!(l.focus.previous, Some(b));
        l.swap_focused_with_previous().expect("tab back");
        assert_eq!(l.focused(), b);
        assert_eq!(l.panes(), vec![1, b]);
        // no previous on a fresh single pane
        let mut solo = layout();
        solo.swap_focused_with_previous().expect_err("no previous");
    }

    #[test]
    fn nested_splits_with_the_same_first_leaf_have_separate_handles() {
        // (A | B) over C: both splits start at A.
        let mut l = Layout::single(VfsUri::root_file());
        let a = l.focused();
        let c = l.split(a, Axis::Vertical, 0.5).expect("split");
        let b = l.split(a, Axis::Horizontal, 0.5).expect("split");
        let PaneNode::Split { ratio: outer, .. } = l.root else {
            panic!("root is a split");
        };
        assert!(l.set_ratio_at(a, b, 0.8));
        let PaneNode::Split { ratio, a: top, .. } = &l.root else {
            panic!("root is a split");
        };
        assert_eq!(*ratio, outer, "the outer split is untouched");
        assert!(matches!(&**top, PaneNode::Split { ratio, .. } if (*ratio - 0.8).abs() < 1e-6));
        assert!(l.set_ratio_at(a, c, 0.3));
        assert!(matches!(&l.root, PaneNode::Split { ratio, .. } if (*ratio - 0.3).abs() < 1e-6));
    }

    #[test]
    fn set_ratio_through_layout() {
        let mut l = layout();
        l.split(1, Axis::Horizontal, 0.5).expect("split");
        assert!(l.set_ratio(1, 0.7));
        if let PaneNode::Split { ratio, .. } = &l.root {
            assert!((ratio - 0.7).abs() < f32::EPSILON);
        } else {
            panic!("expected split");
        }
    }

    #[test]
    fn pane_state_history() {
        let home = VfsUri::parse("/home").expect("uri");
        let docs = VfsUri::parse("/home/Docs").expect("uri");
        let pics = VfsUri::parse("/home/Pics").expect("uri");
        let mut s = PaneState::new(home.clone());
        assert!(!s.can_go_back());
        s.navigate(docs.clone());
        s.navigate(pics.clone());
        assert!(s.go_back());
        assert_eq!(s.location, docs);
        assert!(s.go_forward());
        assert_eq!(s.location, pics);
        assert!(!s.go_forward());
        // navigating from the middle truncates forward history
        s.go_back();
        s.navigate(home);
        assert!(!s.can_go_forward());
    }

    fn three_in_a_row() -> (Layout, PaneId, PaneId, PaneId) {
        let mut l = layout();
        let b = l.split(1, Axis::Horizontal, 0.5).expect("split");
        let c = l.split(b, Axis::Horizontal, 0.5).expect("split");
        (l, 1, b, c)
    }

    fn invariants(l: &Layout) {
        let mut leaves = l.panes();
        leaves.sort_unstable();
        let keys: Vec<PaneId> = l.states.keys().copied().collect();
        assert_eq!(leaves, keys, "leaf set equals state set");
        fn ratios(n: &PaneNode) {
            if let PaneNode::Split { ratio, a, b, .. } = n {
                assert!((MIN_RATIO..=MAX_RATIO).contains(ratio), "ratio {ratio}");
                ratios(a);
                ratios(b);
            }
        }
        ratios(&l.root);
        assert!(l.root.contains(l.focus.focused));
        if let Some(p) = l.focus.previous {
            assert!(l.states.contains_key(&p));
        }
        if let Some(z) = l.maximized {
            assert_eq!(z, l.focus.focused);
        }
    }

    #[test]
    fn move_to_an_edge_reinserts_and_keeps_state() {
        let (mut l, a, b, c) = three_in_a_row();
        l.state_mut(a).expect("state").listing.sort.key = SortKey::Size;
        l.move_pane(a, c, Edge::Bottom).expect("move");
        invariants(&l);
        assert_eq!(l.panes(), vec![b, c, a]);
        assert_eq!(l.state(a).expect("state").listing.sort.key, SortKey::Size);
        assert_eq!(l.focused(), a);
        let PaneNode::Split {
            axis, b: second, ..
        } = &l.root
        else {
            panic!("root must be a split");
        };
        assert_eq!(*axis, Axis::Horizontal);
        assert!(matches!(
            &**second,
            PaneNode::Split {
                axis: Axis::Vertical,
                ..
            }
        ));
    }

    #[test]
    fn move_left_and_top_take_the_first_slot() {
        let (mut l, a, b, _c) = three_in_a_row();
        l.move_pane(b, a, Edge::Top).expect("move");
        invariants(&l);
        assert_eq!(l.panes()[..2], [b, a]);
    }

    #[test]
    fn invalid_moves_change_nothing() {
        let (mut l, a, _b, _c) = three_in_a_row();
        let before = l.root.clone();
        assert!(l.move_pane(a, a, Edge::Left).is_err());
        assert!(l.move_pane(a, 99, Edge::Left).is_err());
        assert!(l.move_pane(99, a, Edge::Left).is_err());
        assert_eq!(l.root, before);
        let mut single = layout();
        assert!(single.move_pane(1, 2, Edge::Left).is_err());
    }

    #[test]
    fn equalize_weights_by_leaves_along_the_axis() {
        let (mut l, a, _b, _c) = three_in_a_row();
        l.set_ratio(a, 0.8);
        l.equalize();
        let PaneNode::Split { ratio, b, .. } = &l.root else {
            panic!("split");
        };
        assert!((ratio - 1.0 / 3.0).abs() < 1e-5, "{ratio}");
        let PaneNode::Split { ratio: inner, .. } = &**b else {
            panic!("split");
        };
        assert!((inner - 0.5).abs() < 1e-5);
        assert_eq!(l.equal_ratio(a), Some(*ratio));
    }

    #[test]
    fn rotate_flips_the_parent_axis_only() {
        let (mut l, _a, b, _c) = three_in_a_row();
        assert!(l.rotate(b));
        let PaneNode::Split { axis, b: inner, .. } = &l.root else {
            panic!("split");
        };
        assert_eq!(*axis, Axis::Horizontal);
        assert!(matches!(
            &**inner,
            PaneNode::Split {
                axis: Axis::Vertical,
                ..
            }
        ));
        assert!(!layout().rotate(1));
    }

    #[test]
    fn resize_moves_the_nearest_divider_on_that_axis() {
        let (mut l, a, _b, c) = three_in_a_row();
        assert!(l.resize(c, Axis::Horizontal, -0.1));
        let PaneNode::Split { ratio, b, .. } = &l.root else {
            panic!("split");
        };
        assert!((ratio - 0.5).abs() < 1e-5, "outer divider untouched");
        assert!(matches!(&**b, PaneNode::Split { ratio: r, .. } if (r - 0.4).abs() < 1e-5));
        // a has no vertical divider; NaN and clamping are safe
        assert!(!l.resize(a, Axis::Vertical, 0.1));
        assert!(!l.resize(a, Axis::Horizontal, f32::NAN));
        assert!(l.resize(a, Axis::Horizontal, 10.0));
        invariants(&l);
    }

    #[test]
    fn sessions_saved_with_the_old_field_name_stay_maximized() {
        let (mut l, _a, b, _c) = three_in_a_row();
        l.focus_pane(b).expect("focus");
        l.toggle_maximize();
        let json = serde_json::to_string(&l)
            .expect("save")
            .replace("\"maximized\"", "\"zoomed\"");
        let back: Layout = serde_json::from_str(&json).expect("load");
        assert_eq!(back.maximized, Some(b));
    }

    #[test]
    fn maximize_toggles_and_ends_when_focus_leaves() {
        let (mut l, a, b, _c) = three_in_a_row();
        l.focus_pane(b).expect("focus");
        l.toggle_maximize();
        assert_eq!(l.maximized, Some(b));
        l.toggle_maximize();
        assert_eq!(l.maximized, None);
        l.toggle_maximize();
        l.focus_pane(a).expect("focus");
        assert_eq!(l.maximized, None);
        l.toggle_maximize();
        l.close(a).expect("close");
        assert_eq!(l.maximized, None);
        assert!(layout().maximized.is_none());
        let mut one = layout();
        one.toggle_maximize();
        assert_eq!(
            one.maximized, None,
            "nothing to maximize with a single pane"
        );
    }

    #[test]
    fn random_operations_keep_the_invariants() {
        let mut seed = 0x2545_F491_4F6C_DD1Du64;
        let mut next = move |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        };
        let mut l = layout();
        for _ in 0..3000 {
            let panes = l.panes();
            let p = panes[next(panes.len())];
            let q = panes[next(panes.len())];
            let axis = if next(2) == 0 {
                Axis::Horizontal
            } else {
                Axis::Vertical
            };
            match next(9) {
                0 if panes.len() < 8 => {
                    let _ = l.split(p, axis, 0.5);
                }
                1 => {
                    let _ = l.close(p);
                }
                2 => {
                    let _ = l.swap(p, q);
                }
                3 => {
                    let _ = l.move_pane(p, q, Edge::ALL[next(4)]);
                }
                4 => l.equalize(),
                5 => {
                    l.rotate(p);
                }
                6 => {
                    l.resize(p, axis, (next(21) as f32 - 10.0) / 20.0);
                }
                7 => {
                    let _ = l.focus_pane(q);
                }
                _ => l.toggle_maximize(),
            }
            invariants(&l);
        }
    }

    #[test]
    fn content_follows_the_last_focused_files_pane() {
        let mut l = Layout::single(VfsUri::root_file());
        let b = l.split(1, Axis::Horizontal, 0.5).expect("split");
        let p = l.split(b, Axis::Horizontal, 0.5).expect("split");
        l.state_mut(p).expect("state").kind = PaneKind::Content;
        l.touch_files_focus();
        assert_eq!(
            l.content_target(p),
            Some(1),
            "touch happened on the preview itself"
        );
        l.focus_pane(b).expect("focus");
        l.touch_files_focus();
        l.focus_pane(p).expect("focus");
        l.touch_files_focus();
        assert_eq!(
            l.content_target(p),
            Some(b),
            "focusing the preview keeps the last Files pane"
        );
    }

    #[test]
    fn content_shows_a_git_pane_until_a_files_pane_is_focused_again() {
        let mut l = Layout::single(VfsUri::root_file());
        let g = l.split(1, Axis::Horizontal, 0.5).expect("split");
        let p = l.split(g, Axis::Horizontal, 0.5).expect("split");
        l.state_mut(g).expect("state").kind = PaneKind::Git;
        l.state_mut(p).expect("state").kind = PaneKind::Content;
        l.touch_files_focus();
        assert_eq!(l.content_git_source(p), None);
        l.focus_pane(g).expect("focus");
        l.touch_files_focus();
        assert_eq!(l.content_git_source(p), Some(g));
        l.focus_pane(p).expect("focus");
        l.touch_files_focus();
        assert_eq!(l.content_git_source(p), Some(g), "the preview keeps it");
        l.state_mut(p).expect("state").content_source = ContentSource::Pane(1);
        assert_eq!(l.content_git_source(p), None, "a pinned preview ignores it");
        l.state_mut(p).expect("state").content_source = ContentSource::Pane(g);
        l.focus_pane(1).expect("focus");
        l.touch_files_focus();
        assert_eq!(
            l.content_git_source(p),
            Some(g),
            "a preview pinned to the Git pane keeps it whatever has focus"
        );
        assert_eq!(l.content_target(p), None, "and shows no Files pane");
        assert_eq!(l.content_shown(p), Some(g));
        l.focus_pane(g).expect("focus");
        l.touch_files_focus();
        l.state_mut(p).expect("state").content_source = ContentSource::Follow;
        l.focus_pane(1).expect("focus");
        l.touch_files_focus();
        assert_eq!(l.content_git_source(p), None);
        l.focus_pane(g).expect("focus");
        l.touch_files_focus();
        l.close(g).expect("close");
        assert_eq!(l.content_git_source(p), None);
    }

    #[test]
    fn a_following_content_pane_shows_the_editor_focused_last() {
        let mut l = Layout::single(VfsUri::root_file());
        let e = l.split(1, Axis::Horizontal, 0.5).expect("split");
        let p = l.split(e, Axis::Horizontal, 0.5).expect("split");
        let g = l.split(p, Axis::Horizontal, 0.5).expect("split");
        l.state_mut(g).expect("state").kind = PaneKind::Git;
        for c in [e, p] {
            l.state_mut(c).expect("state").kind = PaneKind::Content;
        }
        l.state_mut(e).expect("state").edit = Some(EditViewState {
            uri: VfsUri::root_file(),
            line: 0,
            col: 0,
            top: 0,
            wrap: false,
            folds: Vec::new(),
        });
        l.focus_pane(1).expect("focus");
        l.touch_files_focus();
        assert_eq!(l.content_editor_source(p), None);
        l.focus_pane(e).expect("focus");
        l.touch_files_focus();
        assert_eq!(l.content_editor_source(p), Some(e), "follows the editor");
        assert_eq!(l.content_shown(p), Some(e), "so its pin pins the editor");
        assert_eq!(l.content_git_source(p), None);
        assert_eq!(
            l.content_editor_source(e),
            None,
            "an editor follows no editor"
        );
        l.focus_pane(p).expect("focus");
        l.touch_files_focus();
        assert_eq!(
            l.content_editor_source(p),
            Some(e),
            "focusing the preview keeps it"
        );
        l.focus_pane(g).expect("focus");
        l.touch_files_focus();
        assert_eq!(l.content_editor_source(p), None);
        assert_eq!(l.content_shown(p), Some(g), "a later Git pane wins");
        l.focus_pane(e).expect("focus");
        l.touch_files_focus();
        l.state_mut(e).expect("state").edit = None;
        assert_eq!(
            l.content_editor_source(p),
            None,
            "out of Edit mode: no live source"
        );
        assert_eq!(l.content_shown(p), Some(g));
        l.focus_pane(1).expect("focus");
        l.touch_files_focus();
        assert_eq!(l.content_shown(p), Some(1));
    }

    #[test]
    fn pinned_source_falls_back_when_closed_or_not_files() {
        let mut l = Layout::single(VfsUri::root_file());
        let b = l.split(1, Axis::Horizontal, 0.5).expect("split");
        let p = l.split(b, Axis::Horizontal, 0.5).expect("split");
        l.state_mut(p).expect("state").kind = PaneKind::Content;
        l.state_mut(p).expect("state").content_source = ContentSource::Pane(1);
        assert_eq!(l.content_target(p), Some(1));
        l.state_mut(1).expect("state").kind = PaneKind::Terminal;
        assert_eq!(
            l.content_target(p),
            Some(b),
            "a pinned non-Files pane is ignored"
        );
        l.state_mut(1).expect("state").kind = PaneKind::Files;
        l.close(1).expect("close");
        assert_eq!(
            l.state(p).expect("state").content_source,
            ContentSource::Follow
        );
        assert_eq!(l.content_target(p), Some(b));
    }

    #[test]
    fn a_live_preview_follows_focus_again_when_its_editor_closes() {
        let mut l = Layout::single(VfsUri::root_file());
        let editor = l.split(1, Axis::Horizontal, 0.5).expect("split");
        let live = l.split(editor, Axis::Horizontal, 0.5).expect("split");
        for p in [editor, live] {
            l.state_mut(p).expect("state").kind = PaneKind::Content;
        }
        l.state_mut(live).expect("state").content_source = ContentSource::Editor(editor);
        let mut moved = l.clone();
        let map = moved.relabel(10);
        let (new_editor, new_live) = (map[&editor], map[&live]);
        assert_eq!(
            moved.state(new_live).expect("state").content_source,
            ContentSource::Editor(new_editor)
        );
        l.close(editor).expect("close");
        assert_eq!(
            l.state(live).expect("state").content_source,
            ContentSource::Follow
        );
    }

    #[test]
    fn content_without_files_pane_has_no_target() {
        let mut l = Layout::single(VfsUri::root_file());
        l.state_mut(1).expect("state").kind = PaneKind::Content;
        assert_eq!(l.content_target(1), None);
    }

    #[test]
    fn relabel_moves_every_id_and_keeps_pins() {
        let mut l = Layout::single(VfsUri::root_file());
        let b = l.split(1, Axis::Horizontal, 0.5).expect("split");
        let c = l.split(b, Axis::Vertical, 0.5).expect("split");
        l.state_mut(c).expect("state").content_source = ContentSource::Pane(1);
        let map = l.relabel(1000);
        assert_eq!(l.panes(), vec![1000, 1001, 1002]);
        assert_eq!(map.get(&1), Some(&1000));
        assert_eq!(
            l.state(1002).expect("state").content_source,
            ContentSource::Pane(1000)
        );
        assert!(l.states.keys().all(|k| *k >= 1000));
        let d = l.split(1000, Axis::Vertical, 0.5).expect("split");
        assert_eq!(d, 1003, "new ids continue after the range");
        let single = Layout::single_at(VfsUri::root_file(), 5000);
        assert_eq!(single.panes(), vec![5000]);
        assert_eq!(single.focused(), 5000);
    }

    #[test]
    fn serde_round_trip_and_validate_reject_hostile_layouts() {
        let mut l = Layout::single(VfsUri::root_file());
        l.split(1, Axis::Horizontal, 0.3).expect("split");
        let json = serde_json::to_string(&l).expect("ser");
        let mut back: Layout = serde_json::from_str(&json).expect("de");
        back.validate().expect("valid");
        back.focus.focused = 99;
        back.relabel(1);
        assert!(
            back.state(back.focused()).is_some(),
            "focus repaired by relabel"
        );
        assert_eq!(back.panes(), l.panes());

        let mut dup = back.clone();
        dup.root = PaneNode::Split {
            axis: Axis::Horizontal,
            ratio: f32::NAN,
            a: Box::new(PaneNode::Leaf(1)),
            b: Box::new(PaneNode::Leaf(1)),
        };
        assert!(dup.validate().is_err(), "duplicate leaf");

        let mut orphan = back.clone();
        orphan.states.remove(&2);
        assert!(orphan.validate().is_err(), "leaf without state");

        let mut nan = back.clone();
        if let Some(st) = nan.state_mut(1) {
            st.tree_width = f32::NAN;
            st.listing.scroll = f32::INFINITY;
        }
        nan.validate().expect("soft values are repaired");
        let st = nan.state(1).expect("state");
        assert!(st.tree_width.is_finite() && st.listing.scroll == 0.0);
    }
}
