//! Per-pane view state: tree expansion, listing sort/selection, navigation history.

use std::collections::BTreeSet;

use fm_vfs::{Entry, EntryKind, Scheme, VfsUri};

use crate::PaneId;
use crate::columns::{ColumnId, DetailsColumns, ListingView};
use crate::density::PaneDensity;
use crate::gallery::GallerySettings;

/// Sort column.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum SortKey {
    #[default]
    Name,
    Size,
    Mtime,
    Type,
    /// Any other Details column (capability `listing-columns`). Columns whose value is read
    /// from the file's content compare equal here; the engine orders them from its cache.
    Column(ColumnId),
}

impl SortKey {
    /// The key for a catalogue column: Name, Size, Modified and Type map to their own keys.
    pub fn of_column(id: ColumnId) -> Self {
        match id {
            ColumnId::Name => Self::Name,
            ColumnId::Size => Self::Size,
            ColumnId::Modified => Self::Mtime,
            ColumnId::Type => Self::Type,
            other => Self::Column(other),
        }
    }

    /// The catalogue column this key sorts by.
    pub fn column(self) -> ColumnId {
        match self {
            Self::Name => ColumnId::Name,
            Self::Size => ColumnId::Size,
            Self::Mtime => ColumnId::Modified,
            Self::Type => ColumnId::Type,
            Self::Column(id) => id,
        }
    }
}

/// Sort direction.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum SortDir {
    #[default]
    Asc,
    Desc,
}

/// Full sort spec for one pane's listing.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SortSpec {
    pub key: SortKey,
    pub dir: SortDir,
    pub dirs_first: bool,
}

impl Default for SortSpec {
    fn default() -> Self {
        Self {
            key: SortKey::Name,
            dir: SortDir::Asc,
            dirs_first: true,
        }
    }
}

impl SortSpec {
    /// Click a header: same key flips direction, new key starts ascending.
    pub fn header_click(&mut self, key: SortKey) {
        if self.key == key {
            self.dir = match self.dir {
                SortDir::Asc => SortDir::Desc,
                SortDir::Desc => SortDir::Asc,
            };
        } else {
            self.key = key;
            self.dir = SortDir::Asc;
        }
    }

    fn rank(&self, e: &Entry) -> (u8, u8) {
        let dir = u8::from(e.is_dir());
        // Under dirs_first, directories sort before files (rank 0).
        let primary = if self.dirs_first { 1 - dir } else { 0 };
        (primary, dir)
    }

    fn cmp_secondary(&self, a: &Entry, b: &Entry) -> std::cmp::Ordering {
        let ord = match self.key {
            SortKey::Column(id) => {
                // Entries without a value sort last in both directions.
                match (column_key(id, a), column_key(id, b)) {
                    (None, None) => return std::cmp::Ordering::Equal,
                    (None, Some(_)) => return std::cmp::Ordering::Greater,
                    (Some(_), None) => return std::cmp::Ordering::Less,
                    (Some(x), Some(y)) => x.cmp(&y),
                }
            }
            SortKey::Name => natural_cmp(&a.name, &b.name),
            SortKey::Size => a.size.unwrap_or(0).cmp(&b.size.unwrap_or(0)),
            SortKey::Mtime => match (a.modified, b.modified) {
                // Entries without a date sort last in both directions, like the columns.
                (None, None) => return std::cmp::Ordering::Equal,
                (None, Some(_)) => return std::cmp::Ordering::Greater,
                (Some(_), None) => return std::cmp::Ordering::Less,
                (Some(x), Some(y)) => x.cmp(&y),
            },
            SortKey::Type => {
                let ta = kind_rank(&a.kind);
                let tb = kind_rank(&b.kind);
                ta.cmp(&tb).then_with(|| natural_cmp(&a.name, &b.name))
            }
        };
        match self.dir {
            SortDir::Asc => ord,
            SortDir::Desc => ord.reverse(),
        }
    }

    /// Total order over entries under this spec. Stable key tiebreak: name.
    pub fn compare(&self, a: &Entry, b: &Entry) -> std::cmp::Ordering {
        self.rank(a)
            .0
            .cmp(&self.rank(b).0)
            .then_with(|| self.cmp_secondary(a, b))
            .then_with(|| a.name.cmp(&b.name))
    }

    /// Sort a slice in place.
    pub fn sort(&self, entries: &mut [Entry]) {
        entries.sort_by(|a, b| self.compare(a, b));
    }
}

/// A comparable value of a listing-provided column.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ColKey {
    Num(u64),
    Time(std::time::SystemTime),
    Text(String),
}

impl Ord for ColKey {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        match (self, other) {
            (Self::Num(a), Self::Num(b)) => a.cmp(b),
            (Self::Time(a), Self::Time(b)) => a.cmp(b),
            (Self::Text(a), Self::Text(b)) => natural_cmp(a, b),
            (a, b) => a.rank().cmp(&b.rank()),
        }
    }
}

impl PartialOrd for ColKey {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl ColKey {
    fn rank(&self) -> u8 {
        match self {
            Self::Num(_) => 0,
            Self::Time(_) => 1,
            Self::Text(_) => 2,
        }
    }
}

/// The extension of a file name (`tar.gz` → `gz`); none for dot-files and names without one.
pub fn extension_of(name: &str) -> Option<&str> {
    let (stem, ext) = name.rsplit_once('.')?;
    (!stem.is_empty() && !ext.is_empty()).then_some(ext)
}

/// The value column `id` has for `e`; `None` when unknown or not listing data.
pub fn column_key(id: ColumnId, e: &Entry) -> Option<ColKey> {
    let principal = |name: &Option<std::sync::Arc<str>>, id: Option<u32>| {
        name.as_deref()
            .map(|n| ColKey::Text(n.to_string()))
            .or_else(|| id.map(|i| ColKey::Text(i.to_string())))
    };
    match id {
        ColumnId::Name => Some(ColKey::Text(e.name.clone())),
        ColumnId::Size => e.size.map(ColKey::Num),
        ColumnId::Modified => e.modified.map(ColKey::Time),
        ColumnId::Type => Some(ColKey::Num(u64::from(kind_rank(&e.kind)))),
        ColumnId::Extension => (!e.is_dir_like())
            .then(|| extension_of(&e.name))
            .flatten()
            .map(|x| ColKey::Text(x.to_string())),
        ColumnId::LinkTarget => match &e.kind {
            EntryKind::Symlink { target } => Some(ColKey::Text(target.clone())),
            _ => None,
        },
        ColumnId::Created => e.meta.created.map(ColKey::Time),
        ColumnId::Accessed => e.meta.accessed.map(ColKey::Time),
        ColumnId::Permissions | ColumnId::PermissionsOctal => {
            e.permissions.map(|p| ColKey::Num(u64::from(p)))
        }
        ColumnId::Owner => principal(&e.meta.owner, e.meta.uid),
        ColumnId::Group => principal(&e.meta.group, e.meta.gid),
        ColumnId::Attributes => e.meta.attributes.map(|a| ColKey::Num(u64::from(a))),
        _ => None,
    }
}

/// Case-insensitive name order where digit runs compare by value (`f2` < `f10`).
fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let (a, b) = (a.to_lowercase(), b.to_lowercase());
    let (mut ai, mut bi) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (ai.peek().copied(), bi.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let run = |it: &mut std::iter::Peekable<std::str::Chars<'_>>| {
                    let mut digits = String::new();
                    while let Some(c) = it.next_if(char::is_ascii_digit) {
                        digits.push(c);
                    }
                    digits
                };
                let (da, db) = (run(&mut ai), run(&mut bi));
                let (da, db) = (da.trim_start_matches('0'), db.trim_start_matches('0'));
                let ord = da.len().cmp(&db.len()).then_with(|| da.cmp(db));
                if ord != Ordering::Equal {
                    return ord;
                }
            }
            (Some(x), Some(y)) => {
                if x != y {
                    return x.cmp(&y);
                }
                ai.next();
                bi.next();
            }
        }
    }
}

fn kind_rank(kind: &EntryKind) -> u8 {
    match kind {
        EntryKind::Dir => 0,
        EntryKind::File => 1,
        EntryKind::Symlink { .. } => 2,
        EntryKind::Other => 3,
    }
}

/// Lazy tree view state. Children are never stored here — the UI reads the
/// engine's directory cache for expanded nodes only.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TreeState {
    pub root: VfsUri,
    /// Expanded nodes, always including `root`.
    expanded: BTreeSet<VfsUri>,
    /// The node holding keyboard focus. Tracked here rather than only in
    /// egui so focus survives the rows of a refreshing directory vanishing
    /// for a few frames (egui drops focus when a widget stops rendering).
    #[serde(default)]
    pub focused: Option<VfsUri>,
    /// The tree (not the listing) is the active area: file commands act on `focused`.
    #[serde(default)]
    pub active: bool,
    /// The tree should scroll the current location into view once its row exists.
    #[serde(default)]
    pub reveal: bool,
    /// The folder under the list's cursor that the target button pointed out: outlined,
    /// beside the current location, until the cursor leaves it. Nothing is opened.
    #[serde(skip)]
    pub marked: Option<VfsUri>,
    /// The focused node was moved by the keyboard off-screen: scroll it into view.
    #[serde(default)]
    pub scroll_focus: bool,
    pub scroll: f32,
}

impl TreeState {
    /// Root is always expanded.
    pub fn new(root: VfsUri) -> Self {
        let mut expanded = BTreeSet::new();
        expanded.insert(root.clone());
        Self {
            root,
            expanded,
            focused: None,
            active: false,
            reveal: false,
            marked: None,
            scroll_focus: false,
            scroll: 0.0,
        }
    }

    pub fn is_expanded(&self, uri: &VfsUri) -> bool {
        self.expanded.contains(uri)
    }

    /// Returns true if the state changed.
    pub fn expand(&mut self, uri: VfsUri) -> bool {
        self.expanded.insert(uri)
    }

    /// Collapse any node except the root. Returns true if the state changed.
    pub fn collapse(&mut self, uri: &VfsUri) -> bool {
        uri != &self.root && self.expanded.remove(uri)
    }

    /// Collapse everything below the root (root stays expanded).
    pub fn collapse_all(&mut self) {
        let root = self.root.clone();
        self.expanded.clear();
        self.expanded.insert(root);
    }

    pub fn expanded(&self) -> impl Iterator<Item = &VfsUri> {
        self.expanded.iter()
    }
}

/// Listing view state for one pane.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ListingState {
    pub sort: SortSpec,
    /// Selected entry **names** (stable across re-reads of the same directory).
    selection: BTreeSet<String>,
    pub focused_row: usize,
    /// The cursor is on the `.` row: the pane's own folder, which has no entry.
    #[serde(default)]
    pub on_current: bool,
    /// The cursor is on the `..` row (it is not an entry, so it has no `focused_row`).
    pub on_parent: bool,
    pub scroll: f32,
    /// Horizontal offset of List view (and of Details' scrolled columns).
    #[serde(default)]
    pub scroll_x: f32,
    /// Quick filter typed into the listing (`Some` while the filter bar is shown). Transient:
    /// never persisted, and cleared when the pane changes folder.
    #[serde(skip)]
    pub filter: Option<String>,
    /// Ask the UI to put the keyboard in the filter field on the next frame.
    #[serde(skip)]
    pub filter_focus: bool,
    /// Select and scroll to this name once the listing has loaded (Show in Files).
    #[serde(skip)]
    pub reveal: Option<String>,
    /// Ask the UI to scroll the cursor into view on the next frame (after a view mode change
    /// rearranged the rows). Transient.
    #[serde(skip)]
    pub reveal_cursor: bool,
}

impl Default for ListingState {
    fn default() -> Self {
        Self {
            sort: SortSpec::default(),
            selection: BTreeSet::new(),
            focused_row: 0,
            on_current: false,
            on_parent: false,
            scroll: 0.0,
            scroll_x: 0.0,
            filter: None,
            filter_focus: false,
            reveal: None,
            reveal_cursor: false,
        }
    }
}

impl ListingState {
    pub fn is_selected(&self, name: &str) -> bool {
        self.selection.contains(name)
    }

    pub fn selection(&self) -> impl Iterator<Item = &String> {
        self.selection.iter()
    }

    pub fn selected_count(&self) -> usize {
        self.selection.len()
    }

    /// The shared Files-style selection logic over this listing's names.
    fn rows(&mut self) -> crate::selection::RangeSelection<'_, String> {
        crate::selection::RangeSelection {
            selection: &mut self.selection,
            focused_row: &mut self.focused_row,
        }
    }

    fn leave_special_rows(&mut self) {
        self.on_current = false;
        self.on_parent = false;
    }

    /// Clear the selection and select `name` (if any), focusing its row.
    pub fn select_only(&mut self, name: Option<&str>, row: usize) {
        self.leave_special_rows();
        let name = name.map(str::to_string);
        self.rows().select_only(name.as_ref(), row);
    }

    /// Ctrl-style: toggle `name`, move focus to its row.
    pub fn toggle(&mut self, name: &str, row: usize) {
        self.leave_special_rows();
        self.rows().toggle(&name.to_string(), row);
    }

    /// Shift-style: select the range between the anchor row and `row`
    /// (inclusive) in the given display order, replacing the selection.
    pub fn extend_to(&mut self, order: &[String], row: usize) {
        self.leave_special_rows();
        self.rows().extend_to(order, row);
    }

    /// Shift-click: grow the selection to `row` (see [`crate::selection::RangeSelection::extend_click`]).
    pub fn extend_click(&mut self, order: &[String], row: usize) {
        self.leave_special_rows();
        self.rows().extend_click(order, row);
    }

    /// Select every name in `order` (Ctrl+A).
    pub fn select_all(&mut self, order: &[String]) {
        self.leave_special_rows();
        self.rows().select_all(order);
    }

    /// Select exactly the names in `order` that are not selected now (Invert Selection).
    pub fn invert(&mut self, order: &[String]) {
        self.on_current = false;
        self.on_parent = false;
        self.selection = order
            .iter()
            .filter(|name| !self.selection.contains(*name))
            .cloned()
            .collect();
    }

    /// Add (`add`) or remove the names in `order` for which `matches` holds; other selected
    /// names stay as they are. Returns how many names matched.
    pub fn select_matching(
        &mut self,
        order: &[String],
        add: bool,
        matches: impl Fn(&str) -> bool,
    ) -> usize {
        self.on_current = false;
        self.on_parent = false;
        let mut count = 0;
        for name in order.iter().filter(|n| matches(n)) {
            count += 1;
            if add {
                self.selection.insert(name.clone());
            } else {
                self.selection.remove(name);
            }
        }
        if let Some(row) = order.iter().position(|n| self.selection.contains(n))
            && add
        {
            self.focused_row = row;
        }
        count
    }

    /// Drop selected names that no longer exist (after a re-read).
    pub fn prune(&mut self, existing: &BTreeSet<String>) {
        self.selection.retain(|name| existing.contains(name));
    }

    pub fn clear_selection(&mut self) {
        self.selection.clear();
        self.on_current = false;
        self.on_parent = false;
    }

    /// Put the cursor on the `.` row (nothing selected): the pane's own folder.
    pub fn focus_current(&mut self) {
        self.selection.clear();
        self.focused_row = 0;
        self.on_current = true;
        self.on_parent = false;
    }

    /// Put the cursor on the `..` row (nothing selected).
    pub fn focus_parent(&mut self) {
        self.selection.clear();
        self.focused_row = 0;
        self.on_current = false;
        self.on_parent = true;
    }

    /// `move_focus` for a listing that shows special rows above the entries: Up from the
    /// first entry lands on `..` (when present) and then on `.`; Home lands on `.`; Down
    /// walks back. Extending never includes a special row.
    pub fn move_focus_with_specials(
        &mut self,
        order: &[String],
        delta: isize,
        extend: bool,
        has_current: bool,
        has_parent: bool,
    ) {
        if self.on_current {
            if delta > 0 {
                if has_parent {
                    self.focus_parent();
                } else if !order.is_empty() {
                    self.select_only(order.first().map(String::as_str), 0);
                }
            }
            return;
        }
        if self.on_parent {
            if delta < 0 && has_current {
                self.focus_current();
                return;
            }
            if delta > 0 && !order.is_empty() {
                self.select_only(order.first().map(String::as_str), 0);
            }
            return;
        }
        let at_top = self.focused_row.min(order.len().saturating_sub(1)) == 0;
        if delta < 0 && !extend && at_top {
            if has_parent {
                self.focus_parent();
                return;
            }
            if has_current {
                self.focus_current();
                return;
            }
        }
        self.move_focus(order, delta, extend);
    }

    /// Move the focused row; with `extend` keep growing the range selection,
    /// otherwise collapse the selection to the focused name.
    pub fn move_focus(&mut self, order: &[String], delta: isize, extend: bool) {
        if !order.is_empty() {
            self.leave_special_rows();
        }
        self.rows().move_focus(order, delta, extend);
    }

    /// Jump to an absolute row (Home/End), same semantics as `move_focus`.
    pub fn focus_absolute(&mut self, order: &[String], row: usize, extend: bool) {
        if !order.is_empty() {
            self.leave_special_rows();
        }
        self.rows().focus_absolute(order, row, extend);
    }
}

/// Folders kept in each direction of a pane's history; the oldest go first. Bounds memory
/// in long sessions.
pub const MAX_HISTORY: usize = 100;

/// Per-pane back/forward navigation history.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct History {
    back: Vec<VfsUri>,
    forward: Vec<VfsUri>,
}

impl History {
    pub fn new(start: VfsUri) -> Self {
        Self {
            back: vec![start],
            forward: Vec::new(),
        }
    }

    pub fn current(&self) -> Option<&VfsUri> {
        self.back.last()
    }

    /// Navigate somewhere new: clears the forward stack.
    pub fn push(&mut self, to: VfsUri) {
        self.back.push(to);
        self.forward.clear();
        self.trim();
    }

    /// Forget the current entry (a location that turned out not to be a folder), keeping
    /// at least the one before it.
    pub fn drop_current(&mut self) {
        if self.back.len() > 1 {
            self.back.pop();
        }
    }

    /// Keep at most [`MAX_HISTORY`] entries each way.
    fn trim(&mut self) {
        if let Some(extra) = self.back.len().checked_sub(MAX_HISTORY) {
            self.back.drain(..extra);
        }
        // Both stacks end at the nearest step: drop from the far end.
        if let Some(extra) = self.forward.len().checked_sub(MAX_HISTORY) {
            self.forward.drain(..extra);
        }
    }

    pub fn can_back(&self) -> bool {
        self.back.len() > 1
    }

    pub fn can_forward(&self) -> bool {
        !self.forward.is_empty()
    }

    /// Step back; returns the new current location, or `None` at the start.
    pub fn back(&mut self) -> Option<VfsUri> {
        if !self.can_back() {
            return None;
        }
        let cur = self.back.pop()?;
        self.forward.push(cur);
        self.current().cloned()
    }

    /// Step forward; returns the new current location, or `None` at the end.
    pub fn forward(&mut self) -> Option<VfsUri> {
        let cur = self.forward.pop()?;
        self.back.push(cur);
        self.current().cloned()
    }
}

/// What a pane shows. Only `Files` state lives in [`PaneState`]; other kinds keep their
/// runtime state in the engine and merely tag the pane here.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize)]
pub enum PaneKind {
    /// `Diff` was a pane kind in unreleased builds; saved workspaces fall back to Files.
    #[default]
    Files,
    Terminal,
    /// Shows the selected file or folder: preview, editing, compare, log (was `Preview`).
    Content,
    Sftp,
    /// Legacy: SMB connects through the Network pane now. Kept so saved workspaces load.
    Smb,
    Network,
    Trash,
    Media,
    /// Commit panel: staging, commit and push for one repository.
    Git,
}

impl<'de> serde::Deserialize<'de> for PaneKind {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let value = <String as serde::Deserialize>::deserialize(deserializer)?;
        Ok(match value.as_str() {
            "Terminal" => Self::Terminal,
            "Content" | "Preview" => Self::Content,
            "Sftp" => Self::Sftp,
            "Smb" => Self::Smb,
            "Network" => Self::Network,
            "Trash" => Self::Trash,
            "Media" => Self::Media,
            "Git" => Self::Git,
            "Diff" | "Files" => Self::Files,
            _ => Self::Files,
        })
    }
}

impl PaneKind {
    pub const ALL: [PaneKind; 8] = [
        Self::Files,
        Self::Terminal,
        Self::Content,
        Self::Sftp,
        Self::Network,
        Self::Trash,
        Self::Media,
        Self::Git,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Files => "files",
            Self::Terminal => "terminal",
            Self::Content => "content",
            Self::Sftp => "sftp",
            Self::Smb => "smb",
            Self::Network => "network",
            Self::Trash => "trash",
            Self::Media => "media",
            Self::Git => "git",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Files => "Files",
            Self::Terminal => "Terminal",
            Self::Content => "Content",
            Self::Sftp => "SFTP",
            Self::Smb => "SMB",
            Self::Network => "Network",
            Self::Trash => "Trash",
            Self::Media => "Media",
            Self::Git => "Git",
        }
    }

    /// Accepts `preview`, the name before 0.4.7, as `content`.
    pub fn parse(s: &str) -> Option<Self> {
        if s == "preview" {
            return Some(Self::Content);
        }
        Self::ALL.into_iter().find(|k| k.as_str() == s)
    }

    /// The key that picks this kind in the Pane Switcher (`None` for the legacy `Smb`).
    /// `W` is reserved there for "New Workspace" and digits for workspaces.
    pub fn switcher_key(self) -> Option<char> {
        match self {
            Self::Files => Some('F'),
            Self::Terminal => Some('T'),
            Self::Content => Some('C'),
            Self::Sftp => Some('S'),
            Self::Network => Some('N'),
            Self::Trash => Some('B'),
            Self::Media => Some('M'),
            Self::Git => Some('G'),
            Self::Smb => None,
        }
    }

    /// Kinds that show a tree + listing (an `Sftp`/`Smb` pane is a Files pane on a server).
    pub fn is_files(self) -> bool {
        matches!(self, Self::Files | Self::Sftp | Self::Smb | Self::Network)
    }
}

/// Which Files (or Git) pane a Content pane shows the selection of.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ContentSource {
    /// The most recently focused Files or Git pane.
    #[default]
    Follow,
    /// A pinned Files or Git pane (falls back to `Follow` when it closes).
    Pane(PaneId),
    /// Live preview of a Content pane in Edit mode: its unsaved text (falls back to
    /// `Follow` when that pane closes).
    Editor(PaneId),
}

/// Everything one pane remembers about its view.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneState {
    /// Which body the pane shows; the Files fields below are kept while it is not `Files`.
    pub kind: PaneKind,
    pub location: VfsUri,
    pub tree: TreeState,
    pub listing: ListingState,
    /// Back/forward for this session only: never saved, so every start (and every new
    /// pane) begins without history. [`Layout::validate`](crate::Layout::validate) starts
    /// it at the restored location.
    #[serde(skip)]
    pub history: History,
    /// Width of the tree column in px (drag-resized, persisted per pane).
    #[serde(default = "default_tree_width")]
    pub tree_width: f32,
    /// Files panes: Places, Bookmarks, Devices and the tree are collapsed; `tree_width` keeps
    /// the width they come back with.
    #[serde(default)]
    pub sidebar_hidden: bool,
    /// Preferred Size, Modified and Type widths in px; zero means fit to content.
    #[serde(default = "default_col_widths")]
    pub col_widths: [f32; 3],
    /// Content panes: which Files pane to show.
    #[serde(default, alias = "preview_source")]
    pub content_source: ContentSource,
    /// Which Places sections are collapsed (persisted per pane).
    #[serde(default)]
    pub places: PlacesState,
    /// Media pane queue selection and scroll state.
    #[serde(default)]
    pub media: MediaPaneState,
    /// Git panes: pinned repository and folded groups.
    #[serde(default)]
    pub git: GitPaneState,
    /// Terminal panes: text zoom of this terminal, on top of the terminal font size.
    #[serde(default = "default_term_scale")]
    pub term_scale: f32,
    /// Terminal panes in a saved workspace: the shell's folder when it was saved. A restored
    /// terminal starts there once; live panes never set it (their folder is the shell's).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub term_dir: Option<VfsUri>,
    /// Files, Trash, Network and Media panes: zoom of this pane's text, rows and spacing, on
    /// top of the interface zoom. (Terminal and Content panes keep their own zoom.)
    #[serde(default = "default_term_scale")]
    pub view_scale: f32,
    /// Content panes in Edit mode: the edited file and where the caret was. Never the
    /// text itself; a restored pane reloads the file (capability `text-editor`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edit: Option<EditViewState>,
    /// Files panes: List, Regular, Details or Thumbnails. `None` until the engine applies the default
    /// view preference (new panes, splits, state files from before view modes).
    #[serde(default)]
    pub view: Option<ListingView>,
    /// Files panes: the columns Details shows after Name, with their widths.
    #[serde(default)]
    pub details: DetailsColumns,
    /// Files panes: the Name column's width in Details view, set by dragging the line after
    /// it; 0 = automatic (the room the other columns leave, at least a share of the pane).
    #[serde(
        default,
        deserialize_with = "lenient_name_width",
        skip_serializing_if = "is_zero"
    )]
    pub details_name: f32,
    /// Files panes: this pane's own row height; by default the one from Preferences.
    #[serde(default, skip_serializing_if = "PaneDensity::is_inherit")]
    pub density: PaneDensity,
    /// Files panes: tile size, grouping and subfolders of Thumbnails view.
    #[serde(default, skip_serializing_if = "GallerySettings::is_default")]
    pub gallery: GallerySettings,
    /// The view the pane had before Thumbnails (`content.thumbs.toggle` goes back to it).
    #[serde(skip)]
    pub view_before: Option<ListingView>,
}

fn is_zero(w: &f32) -> bool {
    *w == 0.0
}

fn name_width(v: f64) -> f32 {
    let w = v as f32;
    if crate::details_name_width_ok(w) {
        w
    } else {
        0.0
    }
}

/// A missing, malformed or out-of-range Name width reads as automatic.
fn lenient_name_width<'de, D: serde::Deserializer<'de>>(d: D) -> Result<f32, D::Error> {
    struct V;
    impl<'de> serde::de::Visitor<'de> for V {
        type Value = f32;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("a width")
        }
        fn visit_f64<E>(self, v: f64) -> Result<f32, E> {
            let w = v as f32;
            Ok(if crate::details_name_width_ok(w) {
                w
            } else {
                0.0
            })
        }
        fn visit_u64<E>(self, v: u64) -> Result<f32, E> {
            Ok(name_width(v as f64))
        }
        fn visit_i64<E>(self, v: i64) -> Result<f32, E> {
            Ok(name_width(v as f64))
        }
        fn visit_bool<E>(self, _: bool) -> Result<f32, E> {
            Ok(0.0)
        }
        fn visit_str<E>(self, _: &str) -> Result<f32, E> {
            Ok(0.0)
        }
        fn visit_unit<E>(self) -> Result<f32, E> {
            Ok(0.0)
        }
        fn visit_none<E>(self) -> Result<f32, E> {
            Ok(0.0)
        }
        fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut a: A) -> Result<f32, A::Error> {
            while a.next_element::<serde::de::IgnoredAny>()?.is_some() {}
            Ok(0.0)
        }
        fn visit_map<A: serde::de::MapAccess<'de>>(self, mut a: A) -> Result<f32, A::Error> {
            while a
                .next_entry::<serde::de::IgnoredAny, serde::de::IgnoredAny>()?
                .is_some()
            {}
            Ok(0.0)
        }
    }
    d.deserialize_any(V)
}

/// Where a Content pane in Edit mode was: file, caret and view. Absent means preview.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct EditViewState {
    pub uri: VfsUri,
    /// Caret line and column (0-based, columns in characters).
    #[serde(default)]
    pub line: usize,
    #[serde(default)]
    pub col: usize,
    /// Topmost visible line.
    #[serde(default)]
    pub top: usize,
    #[serde(default)]
    pub wrap: bool,
    /// First lines of folded blocks (checked against the file when it loads).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub folds: Vec<usize>,
}

/// View state of a Git pane. What is checked, the message and the results are runtime state
/// in the engine; only where the pane looks and what it folded away is saved.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct GitPaneState {
    /// A repository folder this pane stays on; `None` follows the latest focused Files pane.
    pub pinned: Option<VfsUri>,
    /// Folded groups: Staged, Changes, Unversioned Files.
    pub collapsed: [bool; 3],
    /// The Ignored group is unfolded (it starts folded).
    pub ignored_open: bool,
    /// Quick filter typed into the pane (`Some` while its filter bar is shown). Transient:
    /// never persisted, and cleared when the pane moves to another repository.
    #[serde(skip)]
    pub filter: Option<String>,
    /// Ask the UI to put the keyboard in the filter field on the next frame.
    #[serde(skip)]
    pub filter_focus: bool,
    /// The repository root the filter was typed for (set by the engine on first use).
    #[serde(skip)]
    pub filter_repo: Option<std::path::PathBuf>,
}

/// View state for a Media pane; queue contents are owned by the session, not the layout.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct MediaPaneState {
    /// The playlist cursor (queue index); the engine remaps it when rows move.
    pub selected: Option<usize>,
    pub queue_scroll: f32,
    /// Rows picked for multi-row actions, as queue indices. Not persisted.
    #[serde(skip)]
    pub picked: BTreeSet<usize>,
    /// The cursor's position among the visible playlist rows.
    #[serde(skip)]
    pub focused_row: usize,
    /// Queue length `picked` was made for; another length means the indices moved.
    #[serde(skip)]
    pub picked_len: usize,
}

impl MediaPaneState {
    /// The same selection logic as the Files listing, over queue indices.
    pub fn rows(&mut self) -> crate::selection::RangeSelection<'_, usize> {
        crate::selection::RangeSelection {
            selection: &mut self.picked,
            focused_row: &mut self.focused_row,
        }
    }
}

/// One side of a comparison.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum DiffSide {
    /// A file on disk (absolute OS path).
    File(String),
    /// A file as committed at `rev` (branch, tag, sha, `HEAD`, ...) in the repository at `repo`.
    Rev {
        repo: String,
        rev: String,
        rel: String,
    },
    /// A file as staged in the index of the repository at `repo`.
    Index { repo: String, rel: String },
    /// A file on a non-local backend (SFTP/SMB), as a `VfsUri` string.
    Uri(String),
}

impl DiffSide {
    /// Short label for the column header.
    pub fn label(&self) -> String {
        match self {
            Self::File(p) => p.clone(),
            Self::Rev { rev, rel, .. } => format!("{rel} @ {rev}"),
            Self::Index { rel, .. } => format!("{rel} (staged)"),
            Self::Uri(u) => u.clone(),
        }
    }
}

/// How the two sides are laid out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum DiffMode {
    #[default]
    Split,
    Unified,
}

/// How two pictures are compared.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ImageCompare {
    /// Both pictures next to each other.
    #[default]
    Side,
    /// One picture on top of the other, a draggable divider revealing old or new.
    Swipe,
    /// The new picture with every changed pixel highlighted.
    Difference,
}

/// What a Content pane's diff compares and how it is shown (session-only).
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DiffState {
    pub left: DiffSide,
    pub right: DiffSide,
    #[serde(default)]
    pub mode: DiffMode,
    #[serde(default)]
    pub ignore_eol: bool,
    /// Vertical scroll in px, shared by both columns.
    #[serde(default)]
    pub scroll: f32,
    /// Index of the change the next/previous commands last landed on.
    #[serde(default)]
    pub current: usize,
    /// Bumped on every next/previous so the view re-scrolls even when
    /// `current` does not change (a single change).
    #[serde(default)]
    pub jumps: u64,
    /// How pictures (and rendered SVGs) are compared.
    #[serde(default)]
    pub image: ImageCompare,
    /// Show the text diff of an SVG instead of the rendered pictures.
    #[serde(default)]
    pub source: bool,
}

impl DiffState {
    pub fn new(left: DiffSide, right: DiffSide) -> Self {
        Self {
            left,
            right,
            mode: DiffMode::Split,
            ignore_eol: false,
            scroll: 0.0,
            current: 0,
            jumps: 0,
            image: ImageCompare::Side,
            source: false,
        }
    }
}

/// Collapse state of the Places sections above the tree. All start expanded.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct PlacesState {
    pub devices_collapsed: bool,
    pub places_collapsed: bool,
    pub bookmarks_collapsed: bool,
}

fn default_tree_width() -> f32 {
    DEFAULT_TREE_WIDTH
}

fn default_col_widths() -> [f32; 3] {
    DEFAULT_COL_WIDTHS
}

fn default_term_scale() -> f32 {
    1.0
}

/// Terminal text zoom bounds (same as the Content pane's).
pub const MIN_TERM_SCALE: f32 = 0.5;
pub const MAX_TERM_SCALE: f32 = 4.0;

/// One zoom step: pane, terminal and preview zoom all move along the levels 1.2^k (…, 83%,
/// 100%, 120%, 144%, …), clamped to `min..=max`. `dir` > 0 goes to the next level above
/// `current`, < 0 to the next below, 0 resets to 100%. Snapping to the levels (instead of
/// multiplying) brings a zoom that hit a bound, or any stored value, back to exactly 100%.
pub fn zoom_step(current: f32, dir: i8, min: f32, max: f32) -> f32 {
    const STEP: f32 = 1.2;
    // Tolerance for float error: 1.2^k computed and stored is still "on" level k.
    const EPS: f32 = 1e-3;
    if dir == 0 {
        return 1.0;
    }
    let current = if current.is_finite() && current > 0.0 {
        current.clamp(min, max)
    } else {
        1.0
    };
    let level = current.ln() / STEP.ln();
    let next = if dir > 0 {
        (level + EPS).floor() + 1.0
    } else {
        (level - EPS).ceil() - 1.0
    };
    STEP.powf(next).clamp(min, max)
}

/// Default tree width in px.
pub const DEFAULT_TREE_WIDTH: f32 = 220.0;
/// Detail columns fit to content until manually resized.
pub const DEFAULT_COL_WIDTHS: [f32; 3] = [0.0; 3];
pub(crate) const LEGACY_COL_WIDTHS: [f32; 3] = [90.0, 140.0, 72.0];
pub const MIN_COL_WIDTH: f32 = 40.0;
pub const MAX_COL_WIDTH: f32 = 400.0;

impl PaneState {
    /// A pane rooted at `location`: the tree starts expanded at the same uri.
    pub fn new(location: VfsUri) -> Self {
        let root = location.clone();
        Self::new_rooted(location, root)
    }

    /// A pane at `location` whose tree is rooted at `root` (an ancestor, e.g. `/`).
    pub fn new_rooted(location: VfsUri, root: VfsUri) -> Self {
        let mut pane = Self {
            kind: PaneKind::Files,
            tree: TreeState::new(root),
            history: History::new(location.clone()),
            location,
            listing: ListingState::default(),
            tree_width: DEFAULT_TREE_WIDTH,
            sidebar_hidden: false,
            col_widths: DEFAULT_COL_WIDTHS,
            content_source: ContentSource::Follow,
            places: PlacesState::default(),
            media: MediaPaneState::default(),
            git: GitPaneState::default(),
            term_scale: 1.0,
            term_dir: None,
            view_scale: 1.0,
            edit: None,
            view: None,
            details: DetailsColumns::default(),
            details_name: 0.0,
            density: PaneDensity::default(),
            gallery: GallerySettings::default(),
            view_before: None,
        };
        if pane.location != pane.tree.root {
            pane.reveal_location();
        }
        pane
    }

    /// How the pane is set up, without where it is or what is picked: location, history,
    /// the tree's root, expanded and focused nodes, the selection and cursor, scrolling and
    /// the media cursor are reset. The kind, sort, widths, zoom, preview source and collapsed
    /// Places sections stay. A workspace counts as changed only when this differs:
    /// navigating is using the pane, not editing the workspace.
    pub fn setup_only(&self) -> Self {
        let mut pane = Self::new_rooted(VfsUri::root_file(), VfsUri::root_file());
        pane.kind = self.kind;
        pane.listing.sort = self.listing.sort.clone();
        pane.tree_width = self.tree_width;
        pane.sidebar_hidden = self.sidebar_hidden;
        pane.col_widths = self.col_widths;
        pane.content_source = self.content_source;
        pane.places = self.places;
        pane.git = self.git.clone();
        pane.term_scale = self.term_scale;
        pane.view_scale = self.view_scale;
        pane.view = self.view;
        pane.details = self.details.clone();
        pane.details_name = self.details_name;
        pane.density = self.density;
        pane.gallery = self.gallery;
        pane.view_before = self.view_before;
        pane
    }

    /// Collapse or bring back the sidebar. Its width, expanded folders and scroll position
    /// stay; the keyboard goes to the list when the tree that had it goes away.
    pub fn show_sidebar(&mut self, show: bool) {
        self.sidebar_hidden = !show;
        if !show {
            self.tree.active = false;
        }
    }

    /// The pane's view mode, or `default` while the engine has not set one yet.
    pub fn view_or(&self, default: ListingView) -> ListingView {
        self.view.unwrap_or(default)
    }

    /// This terminal's text zoom, bounded; a hostile or corrupt stored value reads as 100%.
    pub fn term_scale(&self) -> f32 {
        if self.term_scale.is_finite() {
            self.term_scale.clamp(MIN_TERM_SCALE, MAX_TERM_SCALE)
        } else {
            1.0
        }
    }

    /// This pane's zoom (Files, Trash, Network, Media), bounded like [`Self::term_scale`].
    pub fn view_scale(&self) -> f32 {
        if self.view_scale.is_finite() {
            self.view_scale.clamp(MIN_TERM_SCALE, MAX_TERM_SCALE)
        } else {
            1.0
        }
    }

    /// Resize detail column `ix` (0 Size, 1 Modified, 2 Type); zero restores content
    /// fitting. Non-finite widths and unknown columns are ignored; the rest is clamped.
    pub fn set_col_width(&mut self, ix: usize, width: f32) {
        if let Some(w) = self.col_widths.get_mut(ix)
            && width.is_finite()
        {
            *w = if width == 0.0 {
                0.0
            } else {
                width.clamp(MIN_COL_WIDTH, MAX_COL_WIDTH)
            };
        }
    }

    /// Restore column `ix` to its default width.
    pub fn reset_col_width(&mut self, ix: usize) {
        if let (Some(w), Some(d)) = (self.col_widths.get_mut(ix), DEFAULT_COL_WIDTHS.get(ix)) {
            *w = *d;
        }
    }

    /// Commit a navigation: history push, selection reset. The caller
    /// (engine) is responsible for submitting the directory read.
    ///
    /// Re-opening the location the pane is already on is a no-op: it must not
    /// push a duplicate history entry nor wipe the user's selection, focus
    /// and scroll (re-opening the current directory is a reload, not a jump).
    pub fn navigate(&mut self, to: VfsUri) {
        if to == self.location {
            return;
        }
        // A pane restored without history (it is never saved) starts it where it is.
        if self.history.current().is_none() {
            self.history = History::new(self.location.clone());
        }
        self.history.push(to.clone());
        self.location = to;
        self.listing.filter = None;
        self.listing.focus_current();
        self.listing.scroll = 0.0;
        self.reveal_location();
    }

    /// Make the tree follow `location`: expand its ancestors (never the node itself, so a
    /// tree click can still collapse it), focus it and ask for it to be scrolled into view.
    /// A phone is a tree of its own, so going to one (or leaving it) changes the tree's
    /// root; other locations outside the root are ignored.
    pub fn reveal_location(&mut self) {
        self.reveal_location_via(&VfsUri::parent);
    }

    /// [`Self::reveal_location`] with the tree's own idea of a parent: the engine passes
    /// one that steps from an archive's root to the folder holding the archive file.
    pub fn reveal_location_via(&mut self, parent_of: &dyn Fn(&VfsUri) -> Option<VfsUri>) {
        let mut chain = Vec::new();
        let mut cur = parent_of(&self.location);
        while let Some(p) = cur {
            chain.push(p.clone());
            if p == self.tree.root {
                for uri in chain {
                    self.tree.expand(uri);
                }
                self.tree.focused = Some(self.location.clone());
                self.tree.reveal = !self.tree.active;
                return;
            }
            cur = parent_of(&p);
        }
        // Hosts have no parent: under a Network tree they hang off its root.
        if matches!(self.tree.root.scheme(), Scheme::Network | Scheme::Servers)
            && self.location.scheme() != self.tree.root.scheme()
        {
            for uri in chain {
                self.tree.expand(uri);
            }
            self.tree.focused = Some(self.location.clone());
            self.tree.reveal = !self.tree.active;
            return;
        }
        // An archive on a phone stays in the phone's tree: the engine finds its place.
        let to_phone = self.location.scheme() == Scheme::Mtp;
        let left_phone = self.tree.root.scheme() == Scheme::Mtp
            && !matches!(self.location.scheme(), Scheme::Mtp | Scheme::Archive);
        if self.location != self.tree.root && (to_phone || left_phone) {
            let root = match self.location.scheme() {
                Scheme::File => VfsUri::root_file(),
                _ => chain.last().unwrap_or(&self.location).clone(),
            };
            self.tree = TreeState::new(root);
            for uri in chain {
                self.tree.expand(uri);
            }
            self.tree.focused = Some(self.location.clone());
            self.tree.reveal = true;
            return;
        }
        if self.location == self.tree.root {
            self.tree.focused = Some(self.location.clone());
            self.tree.reveal = !self.tree.active;
        }
    }

    pub fn can_go_back(&self) -> bool {
        self.history.can_back()
    }

    pub fn can_go_forward(&self) -> bool {
        self.history.can_forward()
    }

    /// Returns false when there is nowhere to go back to.
    pub fn go_back(&mut self) -> bool {
        match self.history.back() {
            Some(loc) => {
                self.location = loc;
                self.listing.filter = None;
                self.listing.focus_current();
                self.reveal_location();
                true
            }
            None => false,
        }
    }

    /// Returns false when there is nowhere to go forward to.
    pub fn go_forward(&mut self) -> bool {
        match self.history.forward() {
            Some(loc) => {
                self.location = loc;
                self.listing.filter = None;
                self.listing.focus_current();
                self.reveal_location();
                true
            }
            None => false,
        }
    }

    /// The parent of the current location, or `None` at the tree root.
    pub fn up_target(&self) -> Option<VfsUri> {
        if self.location == self.tree.root {
            return None;
        }
        self.location.parent()
    }
}

/// Focus bookkeeping layered on the pane tree.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Focus {
    pub focused: PaneId,
    #[serde(default)]
    pub previous: Option<PaneId>,
    /// The most recently focused Files pane (what a following Content pane shows).
    #[serde(default)]
    pub last_files: Option<PaneId>,
    /// The Git pane focused after the latest Files pane, if any: a following Content pane shows
    /// its selected row instead.
    #[serde(default)]
    pub last_git: Option<PaneId>,
    /// The Content pane in Edit mode focused after the latest Files or Git pane, if any:
    /// a following Content pane shows its unsaved text live instead.
    #[serde(default)]
    pub last_editor: Option<PaneId>,
}

#[cfg(test)]
mod tests {
    #[test]
    fn zoom_steps_stay_on_the_levels_and_find_their_way_back() {
        let (lo, hi) = (MIN_TERM_SCALE, MAX_TERM_SCALE);
        let near = |a: f32, b: f32| (a - b).abs() < 1e-4;
        assert!(near(zoom_step(1.0, 1, lo, hi), 1.2));
        assert!(near(zoom_step(1.2, 1, lo, hi), 1.44));
        assert!(near(zoom_step(1.2, -1, lo, hi), 1.0));
        assert!(near(zoom_step(1.0, -1, lo, hi), 1.0 / 1.2));
        // From a bound that is not a level, the next step is the nearest level inward.
        assert!(near(zoom_step(lo, 1, lo, hi), 1.2_f32.powi(-3)));
        assert!(near(zoom_step(hi, -1, lo, hi), 1.2_f32.powi(7)));
        assert_eq!(zoom_step(hi, 1, lo, hi), hi);
        assert_eq!(zoom_step(lo, -1, lo, hi), lo);
        // A drifted stored value (old builds stepped from the bound) snaps back.
        assert!(near(zoom_step(1.0368, -1, lo, hi), 1.0));
        assert!(near(zoom_step(1.0368, 1, lo, hi), 1.2));
        assert_eq!(zoom_step(2.5, 0, lo, hi), 1.0);
        for bad in [f32::NAN, f32::INFINITY, -1.0, 0.0] {
            assert!(near(zoom_step(bad, 1, lo, hi), 1.2), "{bad}");
        }
    }

    use super::*;

    #[test]
    fn history_is_not_saved_and_a_restored_pane_starts_it_where_it_is() {
        let uri = |s: &str| VfsUri::parse(s).expect("uri");
        let mut pane = PaneState::new(uri("/a"));
        pane.navigate(uri("/b"));
        let text = serde_json::to_string(&pane).expect("save");
        assert!(!text.contains("history"), "{text}");
        let mut restored: PaneState = serde_json::from_str(&text).expect("load");
        assert!(!restored.can_go_back() && !restored.can_go_forward());
        restored.navigate(uri("/c"));
        assert!(restored.go_back());
        assert_eq!(
            restored.location,
            uri("/b"),
            "back to where it was restored"
        );
    }

    #[test]
    fn edit_state_is_optional_and_not_part_of_the_set_up() {
        let uri = |s: &str| VfsUri::parse(s).expect("uri");
        let mut pane = PaneState::new(uri("/home/u"));
        pane.kind = PaneKind::Content;
        // A state file from before Edit mode has no `edit` key: it loads as preview.
        let mut old = serde_json::to_value(&pane).expect("json");
        assert!(old.get("edit").is_none(), "absent field is not written");
        old.as_object_mut().expect("object").remove("edit");
        let back: PaneState = serde_json::from_value(old).expect("legacy loads");
        assert_eq!(back.edit, None);
        let mut edited = pane.clone();
        edited.edit = Some(EditViewState {
            uri: uri("/home/u/a.rs"),
            line: 12,
            col: 3,
            top: 4,
            wrap: false,
            folds: vec![1],
        });
        let json = serde_json::to_value(&edited).expect("json");
        let again: PaneState = serde_json::from_value(json).expect("round trip");
        assert_eq!(again.edit, edited.edit);
        assert_eq!(
            pane.setup_only(),
            edited.setup_only(),
            "editing is using a pane"
        );
    }

    #[test]
    fn the_sidebar_keeps_its_width_tree_and_scroll_and_old_states_load() {
        let uri = |s: &str| VfsUri::parse(s).expect("uri");
        let mut pane = PaneState::new_rooted(uri("/home/u"), VfsUri::root_file());
        let mut old = serde_json::to_value(&pane).expect("json");
        assert!(
            old.as_object_mut()
                .expect("map")
                .remove("sidebar_hidden")
                .is_some()
        );
        let old: PaneState = serde_json::from_value(old).expect("a state from before");
        assert!(!old.sidebar_hidden, "shown, as it was");

        pane.tree_width = 300.0;
        pane.tree.expand(uri("/usr"));
        pane.tree.scroll = 120.0;
        pane.tree.active = true;
        let shown = pane.clone();
        pane.show_sidebar(false);
        assert!(!pane.tree.active, "the list takes the keyboard");
        assert_ne!(pane.setup_only(), shown.setup_only(), "it is saved");
        let json = serde_json::to_value(&pane).expect("json");
        let mut again: PaneState = serde_json::from_value(json).expect("round trip");
        assert!(again.sidebar_hidden);
        again.show_sidebar(true);
        assert_eq!(again.tree_width, 300.0);
        assert!(again.tree.is_expanded(&uri("/usr")) && again.tree.scroll == 120.0);
        assert_eq!(again.setup_only(), shown.setup_only());
    }

    #[test]
    fn setup_only_ignores_navigation_and_keeps_settings() {
        let uri = |s: &str| VfsUri::parse(s).expect("uri");
        let start = PaneState::new_rooted(uri("/home/u"), VfsUri::root_file());
        let mut used = start.clone();
        used.navigate(uri("/tmp/elsewhere"));
        used.go_back();
        used.tree.expand(uri("/usr"));
        used.tree.focused = Some(uri("/usr"));
        used.tree.active = true;
        used.tree.root = uri("/tmp");
        used.listing.select_only(Some("a.txt"), 3);
        used.listing.on_parent = true;
        used.listing.scroll = 120.0;
        used.media.selected = Some(2);
        assert_eq!(
            start.setup_only(),
            used.setup_only(),
            "using a pane is no edit"
        );

        let mut set_up = start.clone();
        set_up.listing.sort.header_click(SortKey::Size);
        assert_ne!(start.setup_only(), set_up.setup_only(), "sort counts");
        let mut set_up = start.clone();
        set_up.set_col_width(0, 200.0);
        assert_ne!(
            start.setup_only(),
            set_up.setup_only(),
            "column widths count"
        );
        let mut set_up = start.clone();
        set_up.kind = PaneKind::Terminal;
        assert_ne!(
            start.setup_only(),
            set_up.setup_only(),
            "the pane's kind counts"
        );
    }

    #[test]
    fn rooted_pane_keeps_the_tree_at_the_root_and_reveals_the_location() {
        let p = PaneState::new_rooted(VfsUri::parse("/home/u").expect("uri"), VfsUri::root_file());
        assert_eq!(p.tree.root, VfsUri::root_file());
        assert_eq!(p.location, VfsUri::parse("/home/u").expect("uri"));
        assert!(p.tree.is_expanded(&VfsUri::parse("/home").expect("uri")));
    }

    #[test]
    fn invert_and_pattern_selection_work_on_the_visible_order() {
        let order: Vec<String> = ["a.jpg", "b.png", "c.jpg", "d.txt"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let mut l = ListingState::default();
        l.select_only(Some("a.jpg"), 0);
        l.invert(&order);
        assert!(!l.is_selected("a.jpg"));
        assert_eq!(l.selected_count(), 3);
        l.clear_selection();
        let jpg = |n: &str| n.ends_with(".jpg");
        assert_eq!(l.select_matching(&order, true, jpg), 2);
        assert!(l.is_selected("a.jpg") && l.is_selected("c.jpg"));
        assert_eq!(l.focused_row, 0);
        l.select_matching(&order, true, |n| n == "d.txt");
        assert_eq!(l.select_matching(&order, false, jpg), 2);
        assert_eq!(l.selection().collect::<Vec<_>>(), vec!["d.txt"]);
        l.invert(&[]);
        assert_eq!(l.selected_count(), 0);
    }

    #[test]
    fn the_quick_filter_is_transient_and_cleared_on_navigation() {
        let mut p = PaneState::new(VfsUri::parse("/d").expect("uri"));
        p.listing.filter = Some("jpg".into());
        let json = serde_json::to_string(&p).expect("ser");
        let back: PaneState = serde_json::from_str(&json).expect("de");
        assert_eq!(back.listing.filter, None);
        p.navigate(VfsUri::parse("/d/e").expect("uri"));
        assert_eq!(p.listing.filter, None);
        p.listing.filter = Some("x".into());
        assert!(p.go_back());
        assert_eq!(p.listing.filter, None);
        p.listing.filter = Some("x".into());
        assert!(p.go_forward());
        assert_eq!(p.listing.filter, None);
    }

    #[test]
    fn pane_zoom_round_trips_defaults_to_100_and_reads_bounded() {
        let mut p = PaneState::new(VfsUri::parse("/d").expect("uri"));
        assert_eq!(p.view_scale(), 1.0);
        p.view_scale = 1.44;
        let json = serde_json::to_string(&p).expect("ser");
        let back: PaneState = serde_json::from_str(&json).expect("de");
        assert_eq!(back.view_scale(), 1.44);
        let mut v = serde_json::to_value(&p).expect("value");
        if let Some(o) = v.as_object_mut() {
            o.remove("view_scale");
        }
        let legacy: PaneState = serde_json::from_value(v).expect("legacy");
        assert_eq!(legacy.view_scale(), 1.0);
        for (stored, read) in [
            (f32::NAN, 1.0),
            (f32::INFINITY, 1.0),
            (100.0, MAX_TERM_SCALE),
            (0.0, MIN_TERM_SCALE),
            (-3.0, MIN_TERM_SCALE),
        ] {
            p.view_scale = stored;
            assert_eq!(p.view_scale(), read, "stored {stored}");
        }
    }

    #[test]
    fn places_collapse_state_round_trips_and_defaults_to_expanded() {
        let mut p = PaneState::new(VfsUri::parse("/d").expect("uri"));
        assert_eq!(p.places, PlacesState::default());
        p.places.bookmarks_collapsed = true;
        p.places.devices_collapsed = true;
        let json = serde_json::to_string(&p).expect("ser");
        let back: PaneState = serde_json::from_str(&json).expect("de");
        assert!(back.places.bookmarks_collapsed && !back.places.places_collapsed);
        assert!(back.places.devices_collapsed);
        let mut v = serde_json::to_value(&p).expect("value");
        if let Some(o) = v.as_object_mut() {
            o.remove("places");
        }
        let legacy: PaneState = serde_json::from_value(v).expect("legacy");
        assert_eq!(legacy.places, PlacesState::default());
    }

    #[test]
    fn switcher_keys_are_unique_and_cover_every_selectable_kind() {
        let keys: Vec<char> = PaneKind::ALL
            .iter()
            .map(|k| k.switcher_key().expect("every selectable kind has a key"))
            .collect();
        let mut sorted = keys.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(
            sorted.len(),
            keys.len(),
            "duplicate switcher key in {keys:?}"
        );
        assert!(keys.iter().all(|c| c.is_ascii_uppercase() && *c != 'W'));
        assert_eq!(PaneKind::Smb.switcher_key(), None);
        assert_eq!(PaneKind::Content.label(), "Content");
        assert_eq!(PaneKind::Content.switcher_key(), Some('C'));
    }

    #[test]
    fn a_045_preview_pane_loads_as_a_content_pane_and_saves_under_the_new_names() {
        let mut v =
            serde_json::to_value(PaneState::new(VfsUri::parse("/d").expect("uri"))).expect("value");
        if let Some(o) = v.as_object_mut() {
            o.insert("kind".into(), "Preview".into());
            o.remove("content_source");
            o.insert("preview_source".into(), serde_json::json!({ "Pane": 7 }));
        }
        let old: PaneState = serde_json::from_value(v).expect("0.4.5 pane");
        assert_eq!(old.kind, PaneKind::Content);
        assert_eq!(old.content_source, ContentSource::Pane(7));
        let saved = serde_json::to_value(&old).expect("value");
        assert_eq!(saved["kind"], "Content");
        assert_eq!(saved["content_source"], serde_json::json!({ "Pane": 7 }));
        assert!(saved.get("preview_source").is_none());
        assert_eq!(PaneKind::parse("preview"), Some(PaneKind::Content));
        assert_eq!(PaneKind::parse("content"), Some(PaneKind::Content));
    }

    #[test]
    fn legacy_smb_kind_still_parses_from_saved_workspaces() {
        let k: PaneKind = serde_json::from_str("\"Smb\"").expect("legacy kind");
        assert_eq!(k, PaneKind::Smb);
        assert!(!PaneKind::ALL.contains(&PaneKind::Smb));
    }

    #[test]
    fn unknown_saved_pane_kinds_fall_back_to_files() {
        assert_eq!(
            serde_json::from_str::<PaneKind>("\"Diff\"").expect("legacy diff"),
            PaneKind::Files
        );
        assert_eq!(
            serde_json::from_str::<PaneKind>("\"FutureKind\"").expect("unknown kind"),
            PaneKind::Files
        );
        assert_eq!(
            serde_json::from_str::<PaneKind>("\"Media\"").expect("media kind"),
            PaneKind::Media
        );
    }

    #[test]
    fn media_view_state_round_trips_and_defaults_for_older_panes() {
        let mut pane = PaneState::new(VfsUri::parse("/d").expect("uri"));
        pane.media.selected = Some(3);
        pane.media.queue_scroll = 24.0;
        let value = serde_json::to_value(&pane).expect("serialize");
        let restored: PaneState = serde_json::from_value(value.clone()).expect("restore");
        assert_eq!(restored.media, pane.media);
        let mut legacy = value;
        legacy.as_object_mut().expect("pane object").remove("media");
        let restored: PaneState = serde_json::from_value(legacy).expect("legacy pane");
        assert_eq!(restored.media, MediaPaneState::default());
    }

    #[test]
    fn git_pane_state_round_trips_and_defaults_for_older_panes() {
        assert_eq!(
            serde_json::from_str::<PaneKind>("\"Git\"").expect("git kind"),
            PaneKind::Git
        );
        assert_eq!(PaneKind::parse("git"), Some(PaneKind::Git));
        let mut pane = PaneState::new(VfsUri::parse("/d").expect("uri"));
        pane.git.pinned = Some(VfsUri::parse("/repo").expect("uri"));
        pane.git.collapsed = [false, true, true];
        let value = serde_json::to_value(&pane).expect("serialize");
        let restored: PaneState = serde_json::from_value(value.clone()).expect("restore");
        assert_eq!(restored.git, pane.git);
        let mut legacy = value;
        legacy.as_object_mut().expect("pane object").remove("git");
        let restored: PaneState = serde_json::from_value(legacy).expect("legacy pane");
        assert_eq!(restored.git, GitPaneState::default());
        // The quick filter is transient: never written, never restored.
        let mut filtered = pane.clone();
        filtered.git.filter = Some("*.rs".into());
        filtered.git.filter_focus = true;
        filtered.git.filter_repo = Some("/repo".into());
        let value = serde_json::to_value(&filtered).expect("serialize");
        assert!(!value.to_string().contains("*.rs"));
        let restored: PaneState = serde_json::from_value(value).expect("restore");
        assert_eq!(restored.git, pane.git);
    }

    #[test]
    fn column_widths_clamp_reject_garbage_and_reset() {
        let mut p = PaneState::new(VfsUri::parse("/d").expect("uri"));
        p.set_col_width(1, 10_000.0);
        assert_eq!(p.col_widths[1], MAX_COL_WIDTH);
        p.set_col_width(1, 1.0);
        assert_eq!(p.col_widths[1], MIN_COL_WIDTH);
        p.set_col_width(0, f32::NAN);
        p.set_col_width(9, 100.0);
        assert_eq!(p.col_widths[0], DEFAULT_COL_WIDTHS[0]);
        p.reset_col_width(1);
        assert_eq!(p.col_widths, DEFAULT_COL_WIDTHS);
        p.reset_col_width(9);
    }

    #[test]
    fn content_fit_and_legacy_column_widths_survive_workspace_validation() {
        let mut layout = crate::Layout::single(VfsUri::parse("/d").expect("uri"));
        layout.states.get_mut(&1).expect("pane").col_widths = [0.0, 180.0, 72.0];
        let text = serde_json::to_string(&layout).expect("serialize");
        let mut restored: crate::Layout = serde_json::from_str(&text).expect("restore");
        restored.validate().expect("validate");
        assert_eq!(
            restored.state(1).expect("pane").col_widths,
            [0.0, 180.0, 72.0]
        );
        let mut legacy = serde_json::to_value(&restored).expect("json");
        legacy["states"]["1"]
            .as_object_mut()
            .expect("state")
            .remove("col_widths");
        let mut restored: crate::Layout = serde_json::from_value(legacy).expect("legacy");
        restored.validate().expect("validate");
        assert_eq!(restored.state(1).expect("pane").col_widths, [0.0; 3]);
        restored.states.get_mut(&1).expect("pane").col_widths = LEGACY_COL_WIDTHS;
        restored.validate().expect("migrate defaults");
        assert_eq!(restored.state(1).expect("pane").col_widths, [0.0; 3]);
    }

    fn uri(p: &str) -> VfsUri {
        VfsUri::parse(p).expect("static uri")
    }

    fn entry(name: &str, kind: EntryKind, size: Option<u64>) -> Entry {
        Entry {
            uri: uri(&format!("/d/{name}")),
            name: name.to_string(),
            kind,
            size,
            modified: None,
            permissions: None,
            hidden: false,
            link_to_dir: false,
            label: None,
            meta: Default::default(),
        }
    }

    #[test]
    fn sort_by_name_dirs_first_asc_desc() {
        let mut es = vec![
            entry("b.txt", EntryKind::File, None),
            entry("A_dir", EntryKind::Dir, None),
            entry("a.txt", EntryKind::File, None),
            entry("Z_dir", EntryKind::Dir, None),
        ];
        let mut spec = SortSpec::default();
        spec.sort(&mut es);
        let names: Vec<_> = es.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, vec!["A_dir", "Z_dir", "a.txt", "b.txt"]);
        spec.header_click(SortKey::Name); // now descending (within each group)
        spec.sort(&mut es);
        let names: Vec<_> = es.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, vec!["Z_dir", "A_dir", "b.txt", "a.txt"]);
    }

    #[test]
    fn sort_by_name_is_natural() {
        let mut es: Vec<_> = ["f10", "F2", "f1", "f11", "f02", "a100b", "a99b"]
            .iter()
            .map(|n| entry(n, EntryKind::File, None))
            .collect();
        SortSpec::default().sort(&mut es);
        let names: Vec<_> = es.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(
            names,
            vec!["a99b", "a100b", "f1", "F2", "f02", "f10", "f11"]
        );
    }

    #[test]
    fn sort_dirs_first_off_and_size() {
        let mut es = vec![
            entry("big", EntryKind::File, Some(100)),
            entry("adir", EntryKind::Dir, None),
            entry("small", EntryKind::File, Some(5)),
        ];
        let spec = SortSpec {
            key: SortKey::Size,
            dir: SortDir::Asc,
            dirs_first: false,
        };
        spec.sort(&mut es);
        let names: Vec<_> = es.iter().map(|e| e.name.as_str()).collect();
        // dirs have size 0 under Size sort, so adir first when dirs_first is off
        assert_eq!(names, vec!["adir", "small", "big"]);
    }

    #[test]
    fn header_click_toggles_same_key_flips_new_key_resets() {
        let mut spec = SortSpec::default();
        assert_eq!(spec.key, SortKey::Name);
        spec.header_click(SortKey::Name);
        assert_eq!(spec.dir, SortDir::Desc);
        spec.header_click(SortKey::Size);
        assert_eq!(spec.key, SortKey::Size);
        assert_eq!(spec.dir, SortDir::Asc);
    }

    #[test]
    fn tree_root_stays_expanded() {
        let root = uri("/home");
        let mut t = TreeState::new(root.clone());
        assert!(t.is_expanded(&root));
        assert!(!t.collapse(&root), "root cannot collapse");
        let sub = uri("/home/docs");
        assert!(t.expand(sub.clone()));
        assert!(t.is_expanded(&sub));
        assert!(t.collapse(&sub));
        assert!(!t.is_expanded(&sub));
        t.expand(uri("/home/a"));
        t.expand(uri("/home/b"));
        t.collapse_all();
        assert!(t.is_expanded(&root));
        assert_eq!(t.expanded().count(), 1);
    }

    #[test]
    fn selection_click_shift_ctrl_all() {
        let order: Vec<String> = ["a", "b", "c", "d"].iter().map(|s| s.to_string()).collect();
        let mut l = ListingState::default();
        l.select_only(Some("b"), 1);
        assert_eq!(l.selected_count(), 1);
        assert!(l.is_selected("b"));
        l.extend_to(&order, 3); // shift-click d from b
        assert_eq!(l.selected_count(), 3); // b,c,d
        assert!(l.is_selected("c") && l.is_selected("d") && !l.is_selected("a"));
        l.toggle("a", 0); // ctrl-click a
        assert!(l.is_selected("a"));
        l.toggle("a", 0);
        assert!(!l.is_selected("a"));
        l.select_all(&order);
        assert_eq!(l.selected_count(), 4);
    }

    #[test]
    fn shift_click_adds_below_and_above_the_selection() {
        let order: Vec<String> = ["a", "b", "c", "d", "e", "f", "g"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let picked = |l: &ListingState| l.selection().cloned().collect::<Vec<_>>().join("");
        let mut l = ListingState::default();
        l.select_only(Some("c"), 2);
        l.extend_click(&order, 3);
        assert_eq!(picked(&l), "cd");
        l.extend_click(&order, 5); // below: keeps c, d
        assert_eq!(picked(&l), "cdef");
        l.extend_click(&order, 0); // above: keeps everything down to f
        assert_eq!(picked(&l), "abcdef");
        l.extend_click(&order, 2); // inside: shrinks from the first row
        assert_eq!(picked(&l), "abc");
        l.select_only(None, 4);
        l.extend_click(&order, 6); // nothing selected: from the cursor row
        assert_eq!(picked(&l), "efg");
    }

    #[test]
    fn selection_prune_and_reselect_survives_reread() {
        let order: Vec<String> = ["a", "b"].iter().map(|s| s.to_string()).collect();
        let mut l = ListingState::default();
        l.select_only(Some("b"), 1);
        // re-read: b still there, a gone → b survives
        let mut existing = BTreeSet::new();
        existing.insert("b".to_string());
        l.prune(&existing);
        assert!(l.is_selected("b"));
        // now b gone too
        l.prune(&BTreeSet::new());
        assert_eq!(l.selected_count(), 0);
        // move_focus collapses multi-selection
        l.select_all(&order);
        l.move_focus(&order, 1, false);
        assert_eq!(l.selected_count(), 1);
        assert!(l.is_selected("b"));
    }

    #[test]
    fn the_special_rows_are_reachable_with_up_and_leave_with_down() {
        let order: Vec<String> = ["a", "b"].iter().map(|s| s.to_string()).collect();
        let mut l = ListingState::default();
        l.select_only(Some("a"), 0);
        // `..` is nearer than `.`, so Up walks entry → `..` → `.`.
        l.move_focus_with_specials(&order, -1, false, true, true);
        assert!(l.on_parent && !l.on_current);
        assert_eq!(l.selected_count(), 0);
        l.move_focus_with_specials(&order, -1, false, true, true);
        assert!(l.on_current && !l.on_parent);
        l.move_focus_with_specials(&order, 1, false, true, true);
        assert!(l.on_parent && !l.on_current);
        l.move_focus_with_specials(&order, 1, false, true, true);
        assert!(!l.on_parent && !l.on_current);
        assert!(l.is_selected("a"));
        // Without a parent (a root) Down leaves `.` for the first entry.
        l.focus_current();
        l.move_focus_with_specials(&order, 1, false, true, false);
        assert!(!l.on_current && !l.on_parent);
        assert_eq!(l.focused_row, 0);
        assert!(l.is_selected("a"));
        // An empty directory can still reach both rows.
        let mut e = ListingState::default();
        e.move_focus_with_specials(&[], -1, false, true, true);
        assert!(e.on_parent);
        e.move_focus_with_specials(&[], -1, false, true, true);
        assert!(e.on_current);
        e.move_focus_with_specials(&[], 1, false, true, true);
        assert!(e.on_parent);
    }

    #[test]
    fn the_special_rows_never_join_the_selection() {
        let order: Vec<String> = ["a", "b"].iter().map(|s| s.to_string()).collect();
        let mut l = ListingState::default();
        l.focus_current();
        l.select_all(&order);
        assert!(!l.on_current && !l.on_parent);
        assert_eq!(l.selected_count(), 2);
        l.focus_parent();
        l.select_only(Some("b"), 1);
        assert!(!l.on_parent && !l.on_current);
        l.focus_current();
        l.clear_selection();
        assert!(!l.on_current && !l.on_parent);
    }

    #[test]
    fn move_focus_extend_and_bounds() {
        let order: Vec<String> = ["a", "b", "c"].iter().map(|s| s.to_string()).collect();
        let mut l = ListingState::default();
        l.select_only(Some("a"), 0);
        l.move_focus(&order, 2, true); // shift+down,down
        assert_eq!(l.selected_count(), 3);
        l.move_focus(&order, 100, false); // clamps to end
        assert_eq!(l.focused_row, 2);
        assert_eq!(l.selected_count(), 1);
        l.focus_absolute(&order, 0, true); // shift+home extends from the anchor
        assert_eq!(l.focused_row, 0);
        assert_eq!(l.selected_count(), 3); // rows 0..=2
        // empty order never panics
        let mut e = ListingState::default();
        e.move_focus(&[], 5, true);
        e.select_all(&[]);
        e.extend_to(&[], 3);
        assert_eq!(e.focused_row, 0);
    }

    #[test]
    fn repeated_shift_down_keeps_the_anchor() {
        let order: Vec<String> = ["a", "b", "c", "d", "e"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let mut l = ListingState::default();
        l.select_only(Some("b"), 1);
        for _ in 0..3 {
            l.move_focus(&order, 1, true);
        }
        assert_eq!(l.selected_count(), 4); // b..=e
        l.move_focus(&order, -1, true); // shrinks from the bottom
        assert_eq!(l.selected_count(), 3);
        for _ in 0..3 {
            l.move_focus(&order, -1, true);
        }
        assert_eq!(l.focused_row, 0);
        assert_eq!(l.selected_count(), 2); // a..=b, flipped over the anchor
    }

    #[test]
    fn history_back_forward_push() {
        let a = uri("/a");
        let b = uri("/b");
        let c = uri("/c");
        let mut h = History::new(a.clone());
        assert!(!h.can_back());
        h.push(b.clone());
        h.push(c.clone());
        assert!(h.can_back());
        assert!(!h.can_forward());
        assert_eq!(h.back().unwrap(), b);
        assert_eq!(h.back().unwrap(), a);
        assert!(!h.can_back());
        assert_eq!(h.forward().unwrap(), b);
        h.push(c.clone()); // push clears forward
        assert!(!h.can_forward());
        assert_eq!(h.current(), Some(&c));
    }

    #[test]
    fn pane_state_navigation_resets_view() {
        let home = uri("/home");
        let docs = uri("/home/Docs");
        let pics = uri("/home/Pics");
        let mut s = PaneState::new(home.clone());
        assert_eq!(s.tree.root, home);
        assert!(s.tree.is_expanded(&home));
        s.navigate(docs.clone());
        s.navigate(pics.clone());
        s.listing.select_only(Some("x"), 0);
        assert!(s.go_back());
        assert_eq!(s.location, docs);
        assert_eq!(s.listing.selected_count(), 0);
        assert!(s.go_forward());
        assert_eq!(s.location, pics);
        // up_target: at the pane's tree root there is nowhere to go
        let s2 = PaneState::new(uri("/home/alice"));
        assert_eq!(s2.up_target(), None);
        let mut s3 = PaneState::new(uri("/home/alice"));
        s3.navigate(uri("/home/alice/docs"));
        assert_eq!(s3.up_target(), Some(uri("/home/alice")));
        let mut rooted = PaneState::new(uri("/"));
        assert_eq!(rooted.up_target(), None);
        rooted.navigate(uri("/tmp")); // location left root via open
        assert_eq!(rooted.up_target(), Some(uri("/")));
    }

    #[test]
    fn selection_on_adversarial_names() {
        let names = [
            "🦀.txt",
            "日本語.tar",
            "same.txt",
            "SAME.TXT",
            "same.txt", // duplicate display name (hostile listing)
            " leading-space.txt",
            " trailing space .txt",
        ];
        let order: Vec<String> = names.iter().map(|s| s.to_string()).collect();
        let mut l = ListingState::default();
        l.select_all(&order);
        assert_eq!(l.selected_count(), 6, "BTreeSet dedupes the duplicate");
        l.toggle("SAME.TXT", 3);
        assert!(!l.is_selected("SAME.TXT"));
        l.prune(&order.iter().cloned().collect());
        assert!(!l.is_selected("same.txt") || l.is_selected("same.txt"));
        // Out-of-range row indices never panic.
        l.extend_to(&order, 999);
        l.move_focus(&order, isize::MIN, true);
        l.move_focus(&order, isize::MAX, false);
        l.focus_absolute(&order, usize::MAX, true);
    }

    #[test]
    fn history_survives_pathological_push_sequences() {
        let mut h = History::new(uri("/a"));
        for i in 0..1000 {
            h.push(uri(&format!("/p{i}")));
            assert!(h.can_back());
            assert!(!h.can_forward());
        }
        // Drain to the start without underflowing; only the last MAX_HISTORY are kept.
        let mut backs = 0;
        while h.back().is_some() {
            backs += 1;
            assert!(backs <= 1000);
        }
        assert_eq!(backs, MAX_HISTORY - 1);
        assert!(!h.can_back());
        assert_eq!(h.current(), Some(&uri("/p900")));
        // Forward to the end and one step beyond.
        let mut fwds = 0;
        while h.forward().is_some() {
            fwds += 1;
        }
        assert_eq!(fwds, MAX_HISTORY - 1);
        assert_eq!(h.current(), Some(&uri("/p999")));
        assert!(!h.can_forward());
        // Push from the middle clears the forward stack.
        let mut h2 = History::new(uri("/a"));
        h2.push(uri("/b"));
        h2.back();
        assert!(h2.can_forward());
        h2.push(uri("/c"));
        assert!(!h2.can_forward());
    }

    #[test]
    fn sort_on_empty_singleton_and_all_duplicates() {
        let mut empty: Vec<Entry> = vec![];
        SortSpec::default().sort(&mut empty);
        assert!(empty.is_empty());

        let mut one = vec![entry("only.bin", EntryKind::File, Some(1))];
        SortSpec::default().sort(&mut one);
        assert_eq!(one[0].name, "only.bin");

        let dup = entry("dup", EntryKind::File, Some(7));
        let mut dups: Vec<Entry> = (0..50).map(|_| dup.clone()).collect();
        let spec = SortSpec {
            key: SortKey::Size,
            dir: SortDir::Desc,
            dirs_first: false,
        };
        spec.sort(&mut dups);
        assert_eq!(dups.len(), 50);
        assert!(dups.windows(2).all(|w| spec.compare(&w[0], &w[1]).is_le()));
        // Sorting twice is stable for equal keys.
        let once: Vec<Entry> = dups.clone();
        spec.sort(&mut dups);
        assert_eq!(dups, once);
    }

    #[test]
    fn history_moves_also_start_on_the_current_folder_row() {
        let mut p = PaneState::new(uri("/a"));
        p.navigate(uri("/b"));
        assert!(p.listing.on_current);
        p.listing.select_only(Some("x"), 2);
        assert!(p.go_back());
        assert_eq!(p.location, uri("/a"));
        assert!(p.listing.on_current && p.listing.selected_count() == 0);
        p.listing.select_only(Some("y"), 1);
        assert!(p.go_forward());
        assert_eq!(p.location, uri("/b"));
        assert!(p.listing.on_current && p.listing.selected_count() == 0);
    }

    #[test]
    fn an_old_session_file_without_on_current_still_loads() {
        let json = r#"{"sort":{"key":"Name","dir":"Asc","dirs_first":true},"selection":[],"focused_row":2,"on_parent":false,"scroll":0.0}"#;
        let l: ListingState = serde_json::from_str(json).expect("deserialize");
        assert!(!l.on_current);
        assert_eq!(l.focused_row, 2);
    }

    #[test]
    fn the_tree_changes_root_for_a_phone_and_back() {
        let phone = VfsUri::mtp_root("0123456789abcdef").expect("phone");
        let store = phone.join("Internal shared storage").expect("uri");
        let dcim = store.join("DCIM").expect("uri");
        let mut p = PaneState::new(uri("/"));
        p.navigate(uri("/a/b"));
        p.navigate(dcim.clone());
        assert_eq!(p.tree.root, phone);
        assert!(p.tree.is_expanded(&store));
        assert_eq!(p.tree.focused.as_ref(), Some(&dcim));
        assert!(p.tree.reveal);
        // Within the phone the tree keeps what was expanded.
        p.tree.expand(dcim.clone());
        p.navigate(phone.clone());
        assert!(p.tree.is_expanded(&dcim));
        // Another phone is another tree; Back returns to the first, then to local files.
        let other = VfsUri::mtp_root("fedcba9876543210").expect("phone");
        p.navigate(other.clone());
        assert_eq!(p.tree.root, other);
        assert!(p.go_back());
        assert_eq!(p.tree.root, phone);
        p.navigate(uri("/a/b"));
        assert_eq!(p.tree.root, VfsUri::root_file());
        assert!(p.tree.is_expanded(&uri("/a")));
    }

    #[test]
    fn navigating_makes_the_tree_follow() {
        let mut p = PaneState::new(uri("/"));
        p.navigate(uri("/a/b/c"));
        assert!(p.tree.is_expanded(&uri("/a")) && p.tree.is_expanded(&uri("/a/b")));
        assert!(
            !p.tree.is_expanded(&uri("/a/b/c")),
            "the node itself is left alone"
        );
        assert_eq!(p.tree.focused.as_ref(), Some(&uri("/a/b/c")));
        assert!(p.tree.reveal);
        p.tree.reveal = false;
        p.tree.active = true;
        p.navigate(uri("/a/b/d"));
        assert!(
            !p.tree.reveal,
            "tree-driven navigation does not re-scroll the tree"
        );
    }

    #[test]
    fn navigate_to_the_current_location_keeps_the_panes_place() {
        let mut p = PaneState::new(uri("/work"));
        p.listing.select_only(Some("b.txt"), 3);
        p.listing.scroll = 120.0;
        p.tree.expand(uri("/work/sub"));
        p.tree.focused = Some(uri("/work/sub"));
        p.tree.scroll = 60.0;

        // Re-opening where the pane already is is a reload, not a jump:
        // nothing is cleared and no duplicate history entry appears.
        p.navigate(uri("/work"));
        assert!(p.listing.is_selected("b.txt"));
        assert_eq!(p.listing.focused_row, 3);
        assert_eq!(p.listing.scroll, 120.0);
        assert_eq!(p.tree.scroll, 60.0);
        assert_eq!(p.tree.focused.as_ref(), Some(&uri("/work/sub")));
        assert!(!p.can_go_back(), "no duplicate history entry");

        // A real jump still resets selection, focus and scroll, and parks the cursor on `.`
        // so the folder just opened is what a following Content pane shows.
        p.navigate(uri("/elsewhere"));
        assert_eq!(p.listing.selected_count(), 0);
        assert_eq!(p.listing.focused_row, 0);
        assert!(p.listing.on_current);
        assert_eq!(p.listing.scroll, 0.0);
        assert!(p.can_go_back());
    }
}

#[cfg(test)]
mod view_tests {
    use super::*;
    use crate::{Axis, Layout};

    fn entry(name: &str, owner: Option<&str>) -> Entry {
        let mut e = Entry::new(
            VfsUri::parse(&format!("/d/{name}")).expect("uri"),
            EntryKind::File,
        );
        e.meta.owner = owner.and_then(fm_vfs::EntryMeta::principal);
        e
    }

    #[test]
    fn column_sort_puts_unknown_values_last_both_ways() {
        let mut v = vec![
            entry("a", None),
            entry("b", Some("zed")),
            entry("c", Some("amy")),
        ];
        let mut spec = SortSpec {
            key: SortKey::Column(ColumnId::Owner),
            dir: SortDir::Asc,
            dirs_first: true,
        };
        spec.sort(&mut v);
        let names: Vec<_> = v.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["c", "b", "a"]);
        spec.dir = SortDir::Desc;
        spec.sort(&mut v);
        let names: Vec<_> = v.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["b", "c", "a"]);
    }

    #[test]
    fn column_keys_map_to_the_classic_keys() {
        assert_eq!(SortKey::of_column(ColumnId::Modified), SortKey::Mtime);
        assert_eq!(
            SortKey::of_column(ColumnId::Owner),
            SortKey::Column(ColumnId::Owner)
        );
        for id in ColumnId::ALL {
            assert_eq!(SortKey::of_column(*id).column(), *id);
        }
        let json = serde_json::to_string(&SortKey::Column(ColumnId::DateTaken)).expect("ser");
        assert_eq!(
            serde_json::from_str::<SortKey>(&json).expect("de"),
            SortKey::Column(ColumnId::DateTaken)
        );
        assert_eq!(
            serde_json::from_str::<SortKey>(r#""Mtime""#).expect("old"),
            SortKey::Mtime
        );
    }

    #[test]
    fn extension_rules() {
        assert_eq!(extension_of("a.tar.gz"), Some("gz"));
        assert_eq!(extension_of(".bashrc"), None);
        assert_eq!(extension_of("README"), None);
        assert_eq!(extension_of("x."), None);
    }

    #[test]
    fn details_name_width_is_saved_and_read_leniently() {
        let mut pane = PaneState::new(VfsUri::root_file());
        pane.details_name = 300.0;
        let json = serde_json::to_value(&pane).expect("json");
        let back: PaneState = serde_json::from_value(json.clone()).expect("back");
        assert_eq!(back.details_name, 300.0);
        assert_eq!(pane.setup_only().details_name, 300.0);
        for bad in [
            serde_json::json!(5.0),
            serde_json::json!(1e9),
            serde_json::json!("wide"),
            serde_json::json!([1]),
            serde_json::json!({"a": 1}),
            serde_json::json!(null),
        ] {
            let mut j = json.clone();
            if let Some(map) = j.as_object_mut() {
                map.insert("details_name".into(), bad.clone());
            }
            let back: PaneState = serde_json::from_value(j).expect("lenient");
            assert_eq!(back.details_name, 0.0, "{bad}");
        }
        pane.details_name = 0.0;
        let json = serde_json::to_value(&pane).expect("json");
        assert!(
            json.get("details_name").is_none(),
            "automatic is not written"
        );
    }

    #[test]
    fn old_state_has_no_view_and_setup_keeps_it() {
        let pane = PaneState::new(VfsUri::parse("/d").expect("uri"));
        let mut json = serde_json::to_value(&pane).expect("ser");
        if let Some(map) = json.as_object_mut() {
            map.remove("view");
            map.remove("details");
        }
        let back: PaneState = serde_json::from_value(json).expect("old state loads");
        assert_eq!(back.view, None);
        assert_eq!(back.details, DetailsColumns::default());
        let mut set = back.clone();
        set.view = Some(ListingView::List);
        assert_eq!(set.setup_only().view, Some(ListingView::List));
        assert_eq!(set.view_or(ListingView::Details), ListingView::List);
        assert_eq!(back.view_or(ListingView::Details), ListingView::Details);
    }

    #[test]
    fn a_split_pane_waits_for_the_default_view() {
        let mut layout = Layout::single(VfsUri::parse("/d").expect("uri"));
        let first = layout.focused();
        if let Some(st) = layout.state_mut(first) {
            st.view = Some(ListingView::List);
        }
        let new = layout.split(first, Axis::Horizontal, 0.5).expect("split");
        assert_eq!(layout.state(new).and_then(|s| s.view), None);
        assert_eq!(
            layout.state(first).and_then(|s| s.view),
            Some(ListingView::List)
        );
    }

    #[test]
    fn gallery_settings_are_kept_and_the_defaults_are_not_written() {
        let mut pane = PaneState::new(VfsUri::parse("/d").expect("uri"));
        let json = serde_json::to_value(&pane).expect("json");
        assert!(
            json.get("gallery").is_none(),
            "older versions see no change"
        );
        pane.gallery = GallerySettings {
            size: 2,
            group: false,
            recursive: true,
        };
        assert_eq!(pane.setup_only().gallery, pane.gallery);
        let json = serde_json::to_value(&pane).expect("json");
        let back: PaneState = serde_json::from_value(json).expect("back");
        assert_eq!(back.gallery, pane.gallery);
    }

    #[test]
    fn entries_without_a_date_sort_last_both_ways() {
        let entry = |name: &str, secs: Option<u64>| {
            let mut e = Entry::new(
                VfsUri::parse(&format!("/d/{name}")).expect("uri"),
                EntryKind::File,
            );
            e.name = name.to_string();
            e.modified = secs.map(|n| std::time::UNIX_EPOCH + std::time::Duration::from_secs(n));
            e
        };
        for (dir, expected) in [
            (SortDir::Asc, ["old", "new", "none"]),
            (SortDir::Desc, ["new", "old", "none"]),
        ] {
            let mut all = [
                entry("none", None),
                entry("new", Some(9)),
                entry("old", Some(1)),
            ];
            let sort = SortSpec {
                key: SortKey::Mtime,
                dir,
                ..SortSpec::default()
            };
            all.sort_by(|a, b| sort.compare(a, b));
            assert_eq!(all.each_ref().map(|e| e.name.as_str()), expected);
        }
    }
}
