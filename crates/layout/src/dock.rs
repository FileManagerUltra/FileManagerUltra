//! The tool dock below a workspace's panes: which tool it shows, whether it is open and how
//! tall it is. Its Git and Terminal panes have their state in [`Layout::states`] like any other
//! pane, but are not part of the pane tree, so opening one never changes the splits. They are
//! never saved: a restored dock makes new ones.

use fm_vfs::FmError;

use crate::{ContentSource, Layout, MAX_PANES, PaneId, PaneKind, PaneState};

/// Height of a dock that was never resized, in points.
pub const DEFAULT_DOCK_HEIGHT: f32 = 260.0;
pub const MIN_DOCK_HEIGHT: f32 = 120.0;
pub const MAX_DOCK_HEIGHT: f32 = 2000.0;

/// What the dock can show.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize)]
pub enum DockTool {
    Git,
    Terminal,
    Jobs,
}

impl DockTool {
    pub const ALL: [DockTool; 3] = [Self::Git, Self::Terminal, Self::Jobs];

    pub fn label(self) -> &'static str {
        match self {
            Self::Git => "Git",
            Self::Terminal => "Terminal",
            Self::Jobs => "Jobs",
        }
    }

    /// The kind of pane that shows this tool (`None`: it needs no pane).
    pub fn kind(self) -> Option<PaneKind> {
        match self {
            Self::Git => Some(PaneKind::Git),
            Self::Terminal => Some(PaneKind::Terminal),
            Self::Jobs => None,
        }
    }

    fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|t| t.label() == name)
    }
}

/// See the module text. Only `tool`, `open` and `height` are saved.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(from = "Saved")]
pub struct Dock {
    /// The tool shown, or shown last.
    pub tool: Option<DockTool>,
    pub open: bool,
    height: f32,
    #[serde(skip)]
    git: Option<PaneId>,
    #[serde(skip)]
    terminal: Option<PaneId>,
    /// The pane of the tree that gets the focus back.
    #[serde(skip)]
    back: Option<PaneId>,
    /// The Git and Terminal panes of the tree focused last.
    #[serde(skip)]
    last_git: Option<PaneId>,
    #[serde(skip)]
    last_terminal: Option<PaneId>,
    /// Set while this dock is pinned: the workspace's own dock, waiting behind it. Its panes
    /// stay in [`Layout::states`], and it is the one that is saved with the workspace.
    #[serde(skip)]
    own: Option<Box<Dock>>,
}

/// A pinned dock on its way to another layout, with the panes it shows.
#[derive(Debug)]
pub struct PinnedDock {
    dock: Dock,
    states: Vec<(PaneId, PaneState)>,
}

/// The saved form, read forgivingly: a tool this version does not have leaves the dock
/// collapsed, a bad height is repaired.
#[derive(serde::Deserialize)]
struct Saved {
    #[serde(default)]
    tool: Option<String>,
    #[serde(default)]
    open: bool,
    #[serde(default)]
    height: Option<f32>,
}

impl From<Saved> for Dock {
    fn from(saved: Saved) -> Self {
        let tool = saved.tool.as_deref().and_then(DockTool::parse);
        let mut dock = Self {
            tool,
            open: saved.open && tool.is_some(),
            ..Self::default()
        };
        dock.set_height(saved.height.unwrap_or(DEFAULT_DOCK_HEIGHT));
        dock
    }
}

impl Default for Dock {
    fn default() -> Self {
        Self {
            tool: None,
            open: false,
            height: DEFAULT_DOCK_HEIGHT,
            git: None,
            terminal: None,
            back: None,
            last_git: None,
            last_terminal: None,
            own: None,
        }
    }
}

impl Dock {
    pub(crate) fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub fn height(&self) -> f32 {
        self.height
    }

    /// Keep `height`, within bounds; one that is no number is ignored.
    pub fn set_height(&mut self, height: f32) {
        if height.is_finite() {
            self.height = height.clamp(MIN_DOCK_HEIGHT, MAX_DOCK_HEIGHT);
        }
    }

    /// The dock's own pane for `tool`, open or not.
    pub fn pane(&self, tool: DockTool) -> Option<PaneId> {
        match tool {
            DockTool::Git => self.git,
            DockTool::Terminal => self.terminal,
            DockTool::Jobs => None,
        }
    }

    /// The tool on screen.
    pub fn showing(&self) -> Option<DockTool> {
        self.tool.filter(|_| self.open)
    }

    /// The pane on screen (`None` for Jobs or while collapsed).
    pub fn open_pane(&self) -> Option<PaneId> {
        self.showing().and_then(|tool| self.pane(tool))
    }

    fn tool_of(&self, pane: PaneId) -> Option<DockTool> {
        DockTool::ALL
            .into_iter()
            .find(|tool| self.pane(*tool) == Some(pane))
    }

    fn slot(&mut self, tool: DockTool) -> Option<&mut Option<PaneId>> {
        match tool {
            DockTool::Git => Some(&mut self.git),
            DockTool::Terminal => Some(&mut self.terminal),
            DockTool::Jobs => None,
        }
    }

    /// Whether this dock stays on screen in every workspace.
    pub fn pinned(&self) -> bool {
        self.own.is_some()
    }

    /// What a workspace saves: its own dock, without the panes.
    pub(crate) fn saved_part(&self) -> Self {
        self.own.as_deref().unwrap_or(self).shape()
    }

    /// The tool, visibility and height only.
    pub fn shape(&self) -> Self {
        Self {
            tool: self.tool,
            open: self.open,
            height: self.height,
            ..Self::default()
        }
    }

    fn panes(&self) -> impl Iterator<Item = PaneId> {
        [self.git, self.terminal].into_iter().flatten()
    }

    /// The panes of the workspace's own dock while a pinned one stands in front of it.
    fn waiting_panes(&self) -> impl Iterator<Item = PaneId> {
        self.own.iter().flat_map(|own| own.panes())
    }
}

impl Layout {
    pub fn is_docked(&self, pane: PaneId) -> bool {
        self.dock.tool_of(pane).is_some()
    }

    /// The panes on screen or behind a maximized one: the tree's, then the open dock's.
    pub fn visible_panes(&self) -> Vec<PaneId> {
        let mut panes = self.panes();
        panes.extend(self.dock.open_pane());
        panes
    }

    /// Every pane that goes when this workspace closes: a collapsed dock's included, a
    /// pinned dock's not.
    pub fn all_panes(&self) -> Vec<PaneId> {
        let mut panes = self.panes();
        if !self.dock.pinned() {
            panes.extend(self.dock.panes());
        }
        panes.extend(self.dock.waiting_panes());
        panes
    }

    /// Whether `pane` is in the workspace's own dock, behind a pinned one.
    pub(crate) fn is_waiting(&self, pane: PaneId) -> bool {
        self.dock.waiting_panes().any(|p| p == pane)
    }

    /// Keep this dock on screen in every workspace. The workspace's own set-up stays as it is.
    pub fn pin_dock(&mut self) {
        if !self.dock.pinned() {
            self.dock.own = Some(Box::new(self.dock.shape()));
        }
    }

    /// Show `dock`, pinned when the app last ran, in front of this workspace's own.
    pub fn pin_restored(&mut self, dock: Dock) {
        self.land_dock(PinnedDock {
            dock: dock.shape(),
            states: Vec::new(),
        });
    }

    /// Take a pinned dock out, to put it in another layout; this one shows its own again.
    pub fn lift_dock(&mut self) -> Option<PinnedDock> {
        self.dock.own.as_ref()?;
        self.focus.focused = self.tree_focused();
        let mut own = *self.dock.own.take()?;
        own.back = self.dock.back;
        own.last_git = self.dock.last_git;
        own.last_terminal = self.dock.last_terminal;
        let dock = std::mem::replace(&mut self.dock, own);
        let states = dock
            .panes()
            .filter_map(|pane| Some((pane, self.states.remove(&pane)?)))
            .collect();
        if self.focus.last_git.is_some() && self.focus.last_git == dock.git {
            self.focus.last_git = None;
        }
        Some(PinnedDock { dock, states })
    }

    /// Show a pinned dock from another layout in front of this one's own.
    pub fn land_dock(&mut self, pinned: PinnedDock) {
        self.focus.focused = self.tree_focused();
        let mut dock = pinned.dock;
        dock.back = self.dock.back;
        dock.last_git = self.dock.last_git;
        dock.last_terminal = self.dock.last_terminal;
        let own = std::mem::take(&mut self.dock);
        dock.own = Some(Box::new(own));
        self.dock = dock;
        self.states.extend(pinned.states);
    }

    /// Make the pinned dock this workspace's own. False, and nothing changes, when that would
    /// drop a pane waiting behind it.
    pub fn unpin_dock(&mut self) -> bool {
        let Some(own) = self.dock.own.as_deref() else {
            return true;
        };
        let both = |a: Option<PaneId>, b: Option<PaneId>| a.is_some() && b.is_some();
        if both(own.git, self.dock.git) || both(own.terminal, self.dock.terminal) {
            return false;
        }
        let (git, terminal) = (own.git, own.terminal);
        self.dock.own = None;
        self.dock.git = self.dock.git.or(git);
        self.dock.terminal = self.dock.terminal.or(terminal);
        true
    }

    /// The pane of the tree that is focused, or was before the dock.
    pub fn tree_focused(&self) -> PaneId {
        let focused = self.focus.focused;
        if !self.is_docked(focused) {
            return focused;
        }
        self.dock
            .back
            .filter(|p| self.root.contains(*p))
            .or_else(|| self.panes().first().copied())
            .unwrap_or(focused)
    }

    /// Whether `pane` can be closed: a dock's always, one of the tree while others are left.
    pub fn can_close(&self, pane: PaneId) -> bool {
        self.is_docked(pane) || self.panes().len() > 1
    }

    /// The pane of `kind` in the tree that was focused last, else the first one.
    pub fn latest_split_of(&self, kind: PaneKind) -> Option<PaneId> {
        let is_kind = |id: &PaneId| {
            self.root.contains(*id) && self.states.get(id).is_some_and(|s| s.kind == kind)
        };
        let last = match kind {
            PaneKind::Git => self.dock.last_git,
            PaneKind::Terminal => self.dock.last_terminal,
            _ => None,
        };
        last.filter(is_kind)
            .or_else(|| self.panes().into_iter().find(is_kind))
    }

    /// Remember which Git or Terminal pane of the tree has the focus.
    pub(crate) fn note_tool_focus(&mut self) {
        let pane = self.focus.focused;
        if self.is_docked(pane) {
            return;
        }
        match self.states.get(&pane).map(|s| s.kind) {
            Some(PaneKind::Git) => self.dock.last_git = Some(pane),
            Some(PaneKind::Terminal) => self.dock.last_terminal = Some(pane),
            _ => {}
        }
    }

    /// Give the dock a pane for `tool`; one it already has stays.
    pub fn add_dock_pane(
        &mut self,
        tool: DockTool,
        mut state: PaneState,
    ) -> Result<PaneId, FmError> {
        if let Some(pane) = self.dock.pane(tool) {
            return Ok(pane);
        }
        let kind = tool
            .kind()
            .ok_or(FmError::Unsupported("this tool has no pane"))?;
        if self.states.len() > MAX_PANES {
            return Err(FmError::Unsupported("too many panes"));
        }
        state.kind = kind;
        let id = self.next_id;
        self.next_id += 1;
        self.states.insert(id, state);
        if let Some(slot) = self.dock.slot(tool) {
            *slot = Some(id);
        }
        Ok(id)
    }

    /// Show `tool` in the dock and focus its pane, if it has one.
    pub fn expand_dock(&mut self, tool: DockTool) {
        self.note_tool_focus();
        let back = self.tree_focused();
        self.dock.tool = Some(tool);
        self.dock.open = true;
        match self.dock.pane(tool) {
            Some(pane) => {
                self.dock.back = Some(back);
                self.focus.focused = pane;
            }
            None => self.focus.focused = back,
        }
    }

    /// Hide the dock. Its panes stay as they are; the focus goes back to where it was.
    pub fn collapse_dock(&mut self) {
        self.focus.focused = self.tree_focused();
        self.dock.open = false;
    }

    /// Drop the dock's pane `pane`; the dock collapses when it was showing.
    pub(crate) fn close_docked(&mut self, pane: PaneId) {
        let Some(tool) = self.dock.tool_of(pane) else {
            return;
        };
        if self.dock.open_pane() == Some(pane) {
            self.collapse_dock();
        } else if self.focus.focused == pane {
            self.focus.focused = self.tree_focused();
        }
        if let Some(slot) = self.dock.slot(tool) {
            *slot = None;
        }
        self.states.remove(&pane);
        for st in self.states.values_mut() {
            if matches!(st.content_source, ContentSource::Pane(p) | ContentSource::Editor(p) if p == pane)
            {
                st.content_source = ContentSource::Follow;
            }
        }
        if self.focus.last_git == Some(pane) {
            self.focus.last_git = None;
        }
    }

    /// Focus `id`. The dock is no stop on the way: `previous` stays the pane of the tree used
    /// before, and focusing a dock pane opens the dock on it.
    pub(crate) fn move_focus(&mut self, id: PaneId) {
        // The pane left may have become a terminal while it was focused.
        self.note_tool_focus();
        if self.focus.focused == id {
            return;
        }
        if let Some(tool) = self.dock.tool_of(id) {
            self.expand_dock(tool);
            return;
        }
        let from = self.tree_focused();
        if from != id {
            self.focus.previous = Some(from);
        }
        self.focus.focused = id;
        self.note_tool_focus();
    }

    /// This layout as it is saved: without the dock's panes, and the focus in the tree.
    pub fn without_dock_panes(mut self) -> Self {
        self.focus.focused = self.tree_focused();
        let docked: Vec<PaneId> = self.dock.panes().chain(self.dock.waiting_panes()).collect();
        for pane in docked {
            self.states.remove(&pane);
            if self.focus.last_git == Some(pane) {
                self.focus.last_git = None;
            }
        }
        self.dock = self.dock.saved_part();
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Axis;
    use fm_vfs::VfsUri;

    fn layout() -> Layout {
        Layout::single(VfsUri::parse("/home/alice").expect("uri"))
    }

    fn state() -> PaneState {
        PaneState::new(VfsUri::root_file())
    }

    #[test]
    fn a_dock_pane_leaves_the_tree_alone_and_gives_the_focus_back() {
        let mut l = layout();
        let b = l.split(1, Axis::Horizontal, 0.5).expect("split");
        let tree = l.root.clone();
        let term = l.add_dock_pane(DockTool::Terminal, state()).expect("add");
        assert_eq!(
            l.add_dock_pane(DockTool::Terminal, state()).ok(),
            Some(term)
        );
        l.expand_dock(DockTool::Terminal);
        assert_eq!((l.focused(), l.tree_focused()), (term, b));
        assert_eq!(l.root, tree);
        assert_eq!(l.panes(), [1, b]);
        assert_eq!(l.visible_panes(), [1, b, term]);
        l.collapse_dock();
        assert_eq!(l.focused(), b);
        assert_eq!(l.focus.previous, Some(1), "the dock is no swap partner");
        assert!(l.state(term).is_some(), "the pane lives on");
        assert_eq!(l.visible_panes(), [1, b]);
        assert_eq!(l.all_panes(), [1, b, term]);
        // Focusing it (from a pin, say) opens the dock again.
        l.focus_pane(term).expect("focus");
        assert_eq!(l.dock.showing(), Some(DockTool::Terminal));
        // A tool without a pane leaves the keyboard in the tree.
        l.expand_dock(DockTool::Jobs);
        assert_eq!(l.focused(), b);
        l.focus_pane(1).expect("focus");
        assert_eq!(l.focus.previous, Some(b));
    }

    /// Capability `workspaces`: a pinned dock moves along; what a workspace has itself waits.
    #[test]
    fn a_pinned_dock_moves_between_layouts_and_hides_no_pane_for_good() {
        let mut a = layout();
        let shell = a.add_dock_pane(DockTool::Terminal, state()).expect("add");
        a.expand_dock(DockTool::Terminal);
        assert!(a.lift_dock().is_none(), "not pinned");
        let saved = a.dock.saved_part();
        a.pin_dock();
        a.pin_dock();
        assert_eq!(a.all_panes(), [1], "it does not close with the workspace");
        let mut b = Layout::single_at(VfsUri::root_file(), 100);
        let own = b.add_dock_pane(DockTool::Terminal, state()).expect("add");
        b.expand_dock(DockTool::Terminal);

        let dock = a.lift_dock().expect("pinned");
        assert_eq!((a.focused(), a.states.len()), (1, 1));
        assert_eq!(a.dock.saved_part(), saved, "the set-up of A is as it was");
        b.land_dock(dock);
        assert_eq!(b.dock.open_pane(), Some(shell));
        assert_eq!(b.focused(), 100, "the keyboard is in the panes");
        assert_eq!(b.visible_panes(), [100, shell]);
        assert_eq!(b.all_panes(), [100, own]);
        assert!(b.focus_pane(own).is_err(), "not on screen");
        assert_eq!(b.clone().without_dock_panes().states.len(), 1);
        b.focus_pane(shell).expect("focus");
        assert!(!b.unpin_dock(), "its own shell would be lost");
        assert!(b.dock.pinned());

        let dock = b.lift_dock().expect("pinned");
        assert_eq!((b.dock.open_pane(), b.focused()), (Some(own), 100));
        a.land_dock(dock);
        assert!(a.unpin_dock());
        assert_eq!(a.dock.open_pane(), Some(shell));
        assert_eq!(a.all_panes(), [1, shell]);
        assert_eq!(a.dock.saved_part(), saved);
    }

    #[test]
    fn unpinning_takes_in_the_waiting_pane_of_another_tool() {
        let mut a = layout();
        a.add_dock_pane(DockTool::Terminal, state()).expect("add");
        a.pin_dock();
        let mut b = Layout::single_at(VfsUri::root_file(), 100);
        let git = b.add_dock_pane(DockTool::Git, state()).expect("add");
        b.land_dock(a.lift_dock().expect("pinned"));
        assert!(b.unpin_dock());
        assert_eq!(b.dock.pane(DockTool::Git), Some(git));
        assert!(b.dock.pane(DockTool::Terminal).is_some());
    }

    #[test]
    fn tree_commands_work_from_the_dock() {
        let mut l = layout();
        let b = l.split(1, Axis::Horizontal, 0.5).expect("split");
        l.add_dock_pane(DockTool::Git, state()).expect("add");
        l.expand_dock(DockTool::Git);
        let git = l.focused();
        l.toggle_maximize();
        assert_eq!(l.maximized, None, "a dock pane has no place in the tree");
        // Closing another pane keeps the dock focused.
        l.close(b).expect("close");
        assert_eq!((l.focused(), l.tree_focused()), (git, 1));
        // Splitting splits the pane used before.
        let c = l.split(git, Axis::Vertical, 0.5).expect("split");
        assert_eq!(l.panes(), [1, c]);
        assert_eq!(l.focused(), c);
        assert_eq!(l.focus.previous, Some(1));
        // Next Pane visits the open dock too.
        l.focus_next();
        assert_eq!(l.focused(), git);
        l.focus_next();
        assert_eq!(l.focused(), 1);
        l.focus_pane(git).expect("focus");
        l.swap_focused_with_previous().expect("leaves the dock");
        assert_eq!(l.focused(), 1);
        assert_eq!(l.panes(), [1, c], "nothing swapped");
        l.close(git).expect("closes the tool");
        assert!(!l.dock.open && l.state(git).is_none());
    }

    #[test]
    fn a_maximized_pane_stays_maximized_under_the_dock() {
        let mut l = layout();
        let b = l.split(1, Axis::Horizontal, 0.5).expect("split");
        l.toggle_maximize();
        let term = l.add_dock_pane(DockTool::Terminal, state()).expect("add");
        l.focus_pane(term).expect("focus");
        assert_eq!(l.maximized, Some(b));
        l.focus_pane(b).expect("focus");
        assert_eq!(l.maximized, Some(b));
        l.focus_pane(term).expect("focus");
        l.focus_pane(1).expect("focus");
        assert_eq!(l.maximized, None);
    }

    #[test]
    fn the_split_used_last_is_found() {
        let mut l = layout();
        let b = l.split(1, Axis::Horizontal, 0.5).expect("split");
        let c = l.split(b, Axis::Vertical, 0.5).expect("split");
        for id in [b, c] {
            l.state_mut(id).expect("pane").kind = PaneKind::Terminal;
        }
        assert_eq!(l.latest_split_of(PaneKind::Terminal), Some(b));
        l.focus_pane(1).expect("focus");
        l.focus_pane(c).expect("focus");
        l.focus_pane(1).expect("focus");
        assert_eq!(l.latest_split_of(PaneKind::Terminal), Some(c));
        l.close(c).expect("close");
        assert_eq!(l.latest_split_of(PaneKind::Terminal), Some(b));
        assert_eq!(l.latest_split_of(PaneKind::Git), None);
    }

    #[test]
    fn only_tool_visibility_and_height_are_saved() {
        let mut l = layout();
        let old = serde_json::to_value(&l).expect("json");
        assert!(old.get("dock").is_none(), "an unused dock writes nothing");
        l.add_dock_pane(DockTool::Terminal, state()).expect("add");
        l.expand_dock(DockTool::Terminal);
        l.dock.set_height(333.0);
        l.dock.set_height(f32::NAN);
        let value = serde_json::to_value(l.clone().without_dock_panes()).expect("json");
        assert_eq!(
            value.get("dock"),
            Some(&serde_json::json!({"tool": "Terminal", "open": true, "height": 333.0}))
        );
        let mut back: Layout = serde_json::from_value(value).expect("layout");
        back.validate().expect("valid");
        assert_eq!(back.focused(), 1);
        assert_eq!(back.dock.showing(), Some(DockTool::Terminal));
        assert_eq!(back.dock.open_pane(), None);
        // What an unused or collapsed dock remembers is no change of the set-up.
        l.collapse_dock();
        let setup = l.without_dock_panes().setup_only();
        assert_eq!(serde_json::to_value(setup.dock).ok(), {
            serde_json::to_value(Dock::default()).ok()
        });
    }

    #[test]
    fn a_saved_dock_is_read_forgivingly() {
        for (text, tool, open, height) in [
            (r#"{}"#, None, false, DEFAULT_DOCK_HEIGHT),
            (
                r#"{"tool":"Chat","open":true}"#,
                None,
                false,
                DEFAULT_DOCK_HEIGHT,
            ),
            (
                r#"{"tool":"Jobs","open":true,"height":null}"#,
                Some(DockTool::Jobs),
                true,
                DEFAULT_DOCK_HEIGHT,
            ),
            (
                r#"{"tool":"Git","height":-5}"#,
                Some(DockTool::Git),
                false,
                MIN_DOCK_HEIGHT,
            ),
        ] {
            let dock: Dock = serde_json::from_str(text).expect("dock");
            assert_eq!((dock.tool, dock.open, dock.height()), (tool, open, height));
        }
    }
}
