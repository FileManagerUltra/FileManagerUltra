//! Commit panel state and git write operations (capability `git-commit`).
//!
//! Status comes from the shared cache in [`crate::git`]; this module adds what the panel
//! itself remembers per repository (what is checked, the message, the last result) and runs
//! `git` for staging, commit and push on the `local` job lane, one operation per repository
//! at a time. Workers never touch the session: their outcome waits in an inbox that
//! [`Session::pump_git_panel`] applies, and every command line is traced to the Console.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use fm_git::exec::{self, Output, Run};
use fm_git::{Change, HeadInfo, IgnoreRule, Mark, RepoState, RepoStatus};
use fm_layout::{PaneId, PaneKind};
use fm_vfs::{Entry, EntryKind, FmError, VfsUri};

use crate::console::{Level, Source};
use crate::git::Lookup;
use crate::jobs::JobLane;
use crate::session::Session;

/// Repositories whose panel state is remembered.
const MAX_PANELS: usize = 16;
/// Longest text kept for the pane's result box.
const MAX_OUTCOME_BYTES: usize = 16 * 1024;
pub(crate) const QUICK: Duration = Duration::from_secs(60);
/// A commit runs hooks (tests, linters, signing).
pub(crate) const COMMIT: Duration = Duration::from_secs(300);
const PUSH: Duration = Duration::from_secs(180);

/// A checked or selected row: which side (`true` = staged) and the repo-relative path.
pub type RowKey = (bool, Box<str>);

/// The groups of the panel, in display order. Conflicts shows only while there are any.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    /// Unmerged paths (after a conflicting stash restore, merge or rebase).
    Conflicts,
    Staged,
    Changes,
    Unversioned,
    /// Paths git ignores; folded until opened. Its rows are `RepoStatus::ignored`.
    Ignored,
}

impl Group {
    pub const ALL: [Group; 5] = [
        Group::Conflicts,
        Group::Staged,
        Group::Changes,
        Group::Unversioned,
        Group::Ignored,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Group::Conflicts => "Conflicts",
            Group::Staged => "Staged",
            Group::Changes => "Changes",
            Group::Unversioned => "Unversioned Files",
            Group::Ignored => "Ignored",
        }
    }

    /// Slot in per-group arrays. Conflicts and Ignored come last so the three persisted
    /// fold flags (`git.collapsed`) keep their meaning; Conflicts is never folded, Ignored
    /// has its own flag (`ignored_open`).
    pub fn index(self) -> usize {
        match self {
            Group::Staged => 0,
            Group::Changes => 1,
            Group::Unversioned => 2,
            Group::Conflicts => 3,
            Group::Ignored => 4,
        }
    }

    /// The entries this group's indices point into.
    pub fn entries(self, status: &RepoStatus) -> &[Change] {
        match self {
            Group::Ignored => &status.ignored,
            _ => &status.changes,
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|g| g.label().eq_ignore_ascii_case(s) || g.key() == s)
    }

    pub fn key(self) -> &'static str {
        match self {
            Group::Conflicts => "conflicts",
            Group::Staged => "staged",
            Group::Changes => "changes",
            Group::Unversioned => "unversioned",
            Group::Ignored => "ignored",
        }
    }

    /// Whether rows of this group live on the index side.
    pub fn is_staged(self) -> bool {
        self == Group::Staged
    }
}

/// What a running or finished operation is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpKind {
    Add,
    Ignore,
    Stage,
    Unstage,
    Commit,
    CommitPush,
    Push,
    Rollback,
    Head,
    Switch,
}

impl OpKind {
    pub fn label(self) -> &'static str {
        match self {
            OpKind::Add => "Adding",
            OpKind::Ignore => "Adding to .gitignore",
            OpKind::Stage => "Staging",
            OpKind::Unstage => "Unstaging",
            OpKind::Commit => "Committing",
            OpKind::CommitPush => "Committing and pushing",
            OpKind::Push => "Pushing",
            OpKind::Rollback => "Rolling back",
            OpKind::Head => "Reading the last commit",
            OpKind::Switch => "Switching branch",
        }
    }
}

/// Something the user must approve before it runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Confirm {
    /// Discard these changes (repo-relative paths).
    Rollback(Vec<String>),
    /// Push a branch that has no upstream, creating it on `remote`.
    Upstream { remote: String, branch: String },
    /// Switching to `branch` would overwrite these local changes: stash them first?
    SwitchStash {
        branch: String,
        create: bool,
        files: Vec<String>,
    },
    /// Some of `paths` are ignored (`ignored`): stage them anyway (`git add -f`)?
    StageIgnored {
        paths: Vec<String>,
        ignored: Vec<IgnoredPath>,
    },
}

/// An ignored path in a [`Confirm::StageIgnored`], with what ignores it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IgnoredPath {
    pub path: String,
    /// The matching rule; `None` when git refused the path by a rule status did not see.
    pub rule: Option<IgnoreRule>,
    /// An ignored folder: staging it adds everything inside.
    pub folder: bool,
}

/// The last result, shown in the pane until the next operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    pub ok: bool,
    pub text: String,
    pub at: Instant,
}

/// What one repository's panel remembers.
#[derive(Debug, Default)]
pub struct RepoPanel {
    pub checked: BTreeSet<RowKey>,
    pub message: String,
    pub amend: bool,
    pub selected: Option<RowKey>,
    pub busy: Option<OpKind>,
    /// When the running operation started (the pane shows how long it has been going).
    pub busy_since: Option<Instant>,
    /// Cancel was asked for and git (with its hooks) is being stopped.
    pub cancelling: bool,
    /// Set by `git.cancel`: stops the running git and the processes it started.
    cancel: Option<Arc<AtomicBool>>,
    /// The last line git (or a hook) printed while the operation runs.
    live: Arc<Mutex<Option<String>>>,
    pub outcome: Option<Outcome>,
    pub confirm: Option<Confirm>,
    /// HEAD was already pushed (amending then needs a force push).
    pub head_pushed: bool,
    /// The message the amend checkbox filled in, so unchecking can take it back out.
    prefilled: Option<String>,
    /// The branch picker is open.
    pub picker: bool,
    /// Branches for the picker, listed each time it opens.
    pub refs: Option<Arc<fm_git::refs::Refs>>,
    /// Why listing the branches failed.
    pub refs_error: Option<String>,
    /// Indices into each group's [`Group::entries`]; rebuilt when the status changes.
    groups: [Vec<u32>; 5],
    /// The rows a quick filter leaves, for the last (status, filter text) asked for.
    filtered: Option<(Arc<RepoStatus>, String, Visible)>,
    seen: Option<Arc<RepoStatus>>,
    used: Option<Instant>,
}

impl RepoPanel {
    /// The last output line of the running operation, if it printed anything yet.
    pub fn live_line(&self) -> Option<String> {
        self.busy?;
        self.live.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }

    /// Indices into [`Group::entries`] of the rows in `group`.
    pub fn group(&self, group: Group) -> &[u32] {
        self.groups.get(group.index()).map_or(&[], Vec::as_slice)
    }

    pub fn is_checked(&self, group: Group, path: &str) -> bool {
        self.checked.contains(&(group.is_staged(), path.into()))
    }

    /// How many checked rows a quick filter hides (`visible` from
    /// [`Session::git_panel_visible`]): they stay checked and are committed all the same.
    pub fn checked_hidden(&self, status: &RepoStatus, visible: &[Vec<u32>; 5]) -> usize {
        let mut shown: BTreeSet<&RowKey> = BTreeSet::new();
        for group in Group::ALL {
            let entries = group.entries(status);
            for i in visible.get(group.index()).map_or(&[][..], Vec::as_slice) {
                if let Some(change) = entries.get(*i as usize) {
                    let key = (group.is_staged(), change.path.clone());
                    if let Some(found) = self.checked.get(&key) {
                        shown.insert(found);
                    }
                }
            }
        }
        self.checked.len().saturating_sub(shown.len())
    }

    /// Checked rows of one side, as paths.
    pub fn checked_paths(&self, staged: bool) -> Vec<String> {
        self.checked
            .iter()
            .filter(|(side, _)| *side == staged)
            .map(|(_, path)| path.to_string())
            .collect()
    }
}

/// The rows a Git pane's quick filter leaves in each group: indices into
/// [`Group::entries`], in [`Group::index`] order.
pub type Visible = Arc<[Vec<u32>; 5]>;

/// Whether a change matches a quick filter: its whole repository path or, for a move or
/// rename, the path it came from.
fn change_matches(test: &crate::glob::NameTest, change: &Change) -> bool {
    test.matches(&change.path) || change.from.as_deref().is_some_and(|f| test.matches(f))
}

/// What a pane's repository lookup found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// Git markers are switched off in the preferences.
    Disabled,
    /// No folder to look at (no Files pane).
    NoFolder,
    /// The folder is not on this computer.
    Remote,
    Pending,
    NotRepo,
    Repo(PathBuf),
}

/// A finished branch listing for one repository's picker.
pub(crate) type RefsDone = Vec<(PathBuf, Result<fm_git::refs::Refs, String>)>;

/// A finished background operation.
struct Done {
    root: PathBuf,
    kind: OpKind,
    result: OpResult,
}

/// What a worker reports.
#[derive(Debug, Default)]
pub(crate) struct OpResult {
    pub(crate) ok: bool,
    pub(crate) summary: String,
    /// Command lines and what git printed, for the Console entry.
    pub(crate) detail: String,
    /// What the pane shows beneath the buttons on failure.
    pub(crate) failure: String,
    pub(crate) confirm: Option<Confirm>,
    /// A commit was made (clears the message even if the push after it failed).
    pub(crate) committed: bool,
    pub(crate) head: Option<HeadInfo>,
    /// HEAD moved to another branch (ticks and the selection no longer apply).
    pub(crate) switched: bool,
}

/// Commit panel state of the session.
#[derive(Default)]
pub struct GitPanel {
    panels: HashMap<PathBuf, RepoPanel>,
    done: Arc<Mutex<Vec<Done>>>,
    pub(crate) refs_done: Arc<Mutex<RefsDone>>,
    /// Whether a `git` executable exists; `None` until the first probe lands.
    available: Arc<Mutex<Option<bool>>>,
    probing: bool,
}

impl std::fmt::Debug for GitPanel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GitPanel")
            .field("repos", &self.panels.len())
            .finish()
    }
}

/// Rebuild a panel's groups when `status` is not the one it last saw; true when it did.
fn sync_panel(panel: &mut RepoPanel, status: Option<Arc<RepoStatus>>) -> bool {
    let same = match (&panel.seen, &status) {
        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
        (None, None) => true,
        _ => false,
    };
    if same {
        return false;
    }
    if let Some(status) = &status {
        panel.groups = groups_of(status);
        panel.checked.retain(|key| has_row(status, key));
        if panel
            .selected
            .as_ref()
            .is_some_and(|key| !has_row(status, key))
        {
            panel.selected = None;
        }
    }
    panel.seen = status;
    true
}

impl GitPanel {
    pub fn get(&self, root: &Path) -> Option<&RepoPanel> {
        self.panels.get(root)
    }

    pub(crate) fn entry(&mut self, root: &Path) -> &mut RepoPanel {
        if !self.panels.contains_key(root) && self.panels.len() >= MAX_PANELS {
            let oldest = self
                .panels
                .iter()
                .filter(|(_, p)| p.busy.is_none())
                .min_by_key(|(_, p)| p.used)
                .map(|(r, _)| r.clone());
            if let Some(oldest) = oldest {
                self.panels.remove(&oldest);
            }
        }
        let panel = self.panels.entry(root.to_path_buf()).or_default();
        panel.used = Some(Instant::now());
        panel
    }

    /// The message box's text, for the UI to edit in place.
    pub fn message_mut(&mut self, root: &Path) -> &mut String {
        &mut self.entry(root).message
    }

    /// `Some(false)` once a probe found no `git`; `None` while unknown.
    pub fn available(&self) -> Option<bool> {
        *self.available.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Look for `git` again (it may have been installed meanwhile).
    pub fn forget_availability(&mut self) {
        *self.available.lock().unwrap_or_else(|p| p.into_inner()) = None;
    }

    fn probe(&mut self) {
        if self.probing || self.available().is_some() {
            return;
        }
        self.probing = true;
        let slot = self.available.clone();
        let spawned = std::thread::Builder::new()
            .name("git-probe".into())
            .spawn(move || {
                let found = exec::locate().is_some();
                *slot.lock().unwrap_or_else(|p| p.into_inner()) = Some(found);
            });
        if spawned.is_err() {
            self.probing = false;
        }
    }
}

fn groups_of(status: &RepoStatus) -> [Vec<u32>; 5] {
    let mut groups: [Vec<u32>; 5] = Default::default();
    if let Some(g) = groups.get_mut(Group::Ignored.index()) {
        g.extend((0..status.ignored.len()).filter_map(|i| u32::try_from(i).ok()));
    }
    for (i, change) in status.changes.iter().enumerate() {
        let Ok(i) = u32::try_from(i) else {
            break;
        };
        if change.unstaged == Some(Mark::Conflicted) {
            // Only under Conflicts: staging it (`git add`) is how it is marked resolved.
            if let Some(g) = groups.get_mut(Group::Conflicts.index()) {
                g.push(i);
            }
            continue;
        }
        if change.staged.is_some()
            && let Some(g) = groups.get_mut(Group::Staged.index())
        {
            g.push(i);
        }
        let side = match change.unstaged {
            Some(Mark::Untracked) => Group::Unversioned,
            Some(_) => Group::Changes,
            None => continue,
        };
        if let Some(g) = groups.get_mut(side.index()) {
            g.push(i);
        }
    }
    groups
}

fn change_in<'a>(status: &'a RepoStatus, path: &str) -> Option<&'a Change> {
    status
        .changes
        .binary_search_by(|c| (*c.path).cmp(path))
        .ok()
        .and_then(|i| status.changes.get(i))
}

/// Whether `path` has staged changes, so its index copy differs from HEAD.
pub(crate) fn has_staged(status: &RepoStatus, path: &str) -> bool {
    change_in(status, path).is_some_and(|c| c.staged.is_some())
}

/// The old path of `path` when it is a file moved in the worktree (not yet staged).
fn moved_from<'a>(status: &'a RepoStatus, path: &str) -> Option<&'a str> {
    change_in(status, path)
        .filter(|c| c.unstaged == Some(Mark::Renamed))?
        .from
        .as_deref()
}

/// The path a row's content came from, when that row is a rename: the left side of its diff.
pub(crate) fn rename_source(status: &RepoStatus, staged: bool, path: &str) -> Option<String> {
    let change = change_in(status, path)?;
    let mark = if staged {
        change.staged
    } else {
        change.unstaged
    };
    (mark == Some(Mark::Renamed))
        .then(|| change.from.as_deref().map(str::to_string))
        .flatten()
}

fn has_row(status: &RepoStatus, key: &RowKey) -> bool {
    change_in(status, &key.1).is_some_and(|c| if key.0 { c.staged } else { c.unstaged }.is_some())
        || (!key.0
            && status
                .ignored
                .binary_search_by(|c| (*c.path).cmp(&key.1))
                .is_ok())
}

/// Which of `paths` are ignored, with their rules.
fn ignored_among(status: &RepoStatus, paths: &[String]) -> Vec<IgnoredPath> {
    paths
        .iter()
        .filter_map(|path| {
            let entry = status.ignored_entry(path)?;
            Some(IgnoredPath {
                path: path.clone(),
                rule: status.ignore_rule(&entry.path).cloned(),
                folder: entry.folder && *entry.path == *path.trim_end_matches('/'),
            })
        })
        .collect()
}

/// An ignore rule for people: the pattern, then its file (relative to the repository, or
/// with `~` for the home folder) and line, e.g. `*.log  (.gitignore:2)`.
pub fn rule_text(root: &Path, rule: &IgnoreRule) -> String {
    match rule_source(root, rule) {
        Some(source) => format!("{}  ({source}:{})", rule.pattern, rule.line),
        None => rule.pattern.clone(),
    }
}

/// The file of an ignore rule for people: relative to the repository, or with `~` for the
/// home folder.
pub fn rule_source(root: &Path, rule: &IgnoreRule) -> Option<String> {
    let source = rule.source.as_ref()?;
    let shown = match source.strip_prefix(root) {
        Ok(rel) => rel.to_string_lossy().replace('\\', "/"),
        Err(_) => {
            let full = source.to_string_lossy().into_owned();
            match crate::goto_cmds::home_dir()
                .as_deref()
                .and_then(|home| full.strip_prefix(home))
            {
                Some(rest) if rest.starts_with(['/', '\\']) => format!("~{rest}"),
                _ => full,
            }
        }
    };
    Some(shown)
}

/// The paths of git's refusal to add ignored paths ("The following paths are ignored by
/// one of your .gitignore files:" and one path per line, then hints); empty otherwise.
pub(crate) fn refused_as_ignored(stderr: &str) -> Vec<String> {
    let mut lines = stderr.lines();
    if !lines.any(|l| l.contains("paths are ignored by one of your .gitignore files")) {
        return Vec::new();
    }
    lines
        .map(str::trim_end)
        .take_while(|l| !l.is_empty() && !l.starts_with("hint:") && !l.starts_with("fatal:"))
        .filter(|l| exec::check_path(l).is_ok())
        .map(str::to_string)
        .collect()
}

impl Session {
    /// The folder a Git pane looks at: its pinned folder, else the latest Files pane's.
    pub(crate) fn git_pane_dir(&self, pane: PaneId) -> Option<VfsUri> {
        let state = self.layout.state(pane)?;
        if let Some(pinned) = &state.git.pinned {
            return Some(pinned.clone());
        }
        let files = self.layout.latest_files_pane()?;
        self.layout.state(files).map(|st| st.location.clone())
    }

    /// The repository a Git pane shows. Never blocks: the first answer may be `Pending`.
    pub fn git_panel_target(&mut self, pane: PaneId) -> Target {
        if !self.prefs.git_enabled {
            return Target::Disabled;
        }
        self.git_panel.probe();
        let Some(dir) = self.git_pane_dir(pane) else {
            return Target::NoFolder;
        };
        let Some(path) = dir.local_path() else {
            return Target::Remote;
        };
        let target = match self.git.lookup(&path) {
            Lookup::Pending => Target::Pending,
            Lookup::NotRepo => Target::NotRepo,
            Lookup::Repo(root) => Target::Repo(root),
        };
        self.git_filter_follow(pane, &target);
        target
    }

    /// A Git pane's quick filter belongs to one repository: the first one it is used in, and
    /// it is cleared when the pane shows another one (or no repository).
    fn git_filter_follow(&mut self, pane: PaneId, target: &Target) {
        let Some(state) = self.layout.state_mut(pane) else {
            return;
        };
        let git = &mut state.git;
        if git.filter.is_none() {
            git.filter_repo = None;
            return;
        }
        match (target, &git.filter_repo) {
            (Target::Repo(root), None) => git.filter_repo = Some(root.clone()),
            (Target::Repo(root), Some(was)) if root == was => {}
            (Target::Pending, _) => {}
            _ => {
                git.filter = None;
                git.filter_focus = false;
                git.filter_repo = None;
            }
        }
    }

    /// A Git pane's quick filter text, when its bar is shown and the text is not blank.
    pub fn git_pane_filter(&self, pane: PaneId) -> Option<&str> {
        self.layout
            .state(pane)?
            .git
            .filter
            .as_deref()
            .filter(|f| !f.trim().is_empty())
    }

    /// The rows `filter` leaves in each group of `root`'s panel; `None` without a filter
    /// (every row shows). Built once per status and filter text, not every frame. A filter
    /// that cannot be used (too long) leaves no rows.
    pub fn git_panel_visible(&mut self, root: &Path, filter: Option<&str>) -> Option<Visible> {
        let filter = filter.filter(|f| !f.trim().is_empty())?;
        let panel = self.git_panel.panels.get_mut(root)?;
        let status = panel.seen.clone()?;
        if let Some((seen, text, visible)) = &panel.filtered
            && Arc::ptr_eq(seen, &status)
            && text == filter
        {
            return Some(visible.clone());
        }
        let test = crate::glob::NameTest::parse(filter).ok();
        let mut visible: [Vec<u32>; 5] = Default::default();
        for group in Group::ALL {
            let entries = group.entries(&status);
            if let Some(slot) = visible.get_mut(group.index()) {
                *slot = panel
                    .group(group)
                    .iter()
                    .copied()
                    .filter(|i| {
                        test.as_ref().is_some_and(|t| {
                            entries
                                .get(*i as usize)
                                .is_some_and(|c| change_matches(t, c))
                        })
                    })
                    .collect();
            }
        }
        let visible: Visible = Arc::new(visible);
        panel.filtered = Some((status, filter.to_string(), visible.clone()));
        Some(visible)
    }

    /// The row selected in the focused Git pane as an item the copy commands act on, or
    /// `None` when the focused pane is not a Git pane or nothing is selected.
    pub(crate) fn git_focused_item(&self) -> Option<VfsUri> {
        if !self.prefs.git_enabled {
            return None;
        }
        let pane = self.layout.focused();
        if self.layout.state(pane)?.kind != PaneKind::Git {
            return None;
        }
        let root = self
            .git
            .known_root(&self.git_pane_dir(pane)?.local_path()?)?;
        let (_, path) = self.git_panel.panels.get(&root)?.selected.clone()?;
        exec::check_path(&path).ok()?;
        VfsUri::parse(&root.join(&*path).to_string_lossy()).ok()
    }

    /// The row selected in a Git pane as the entry a following Content pane shows, with whether
    /// it is the staged side. A folder row (an untracked folder) is previewed as a folder.
    pub(crate) fn git_selected_entry(&mut self, pane: PaneId) -> Option<(Entry, bool)> {
        let Target::Repo(root) = self.git_panel_target(pane) else {
            return None;
        };
        let (staged, path) = self.git_panel.panels.get(&root)?.selected.clone()?;
        let folder = self
            .git
            .status_of(&root)
            .and_then(|st| change_in(&st, &path).map(|c| c.folder))
            .unwrap_or(false);
        let uri = VfsUri::parse(&root.join(&*path).to_string_lossy()).ok()?;
        let kind = if folder {
            EntryKind::Dir
        } else {
            EntryKind::File
        };
        Some((Entry::new(uri, kind), staged))
    }

    /// Status of `root` for the panel, kept tracked while shown.
    pub fn git_panel_status(&mut self, root: &Path) -> Option<Arc<RepoStatus>> {
        let status = self.git.touch(root);
        if status.is_some() {
            sync_panel(self.git_panel.entry(root), status.clone());
        }
        status
    }

    /// Why the last scan of `root` failed.
    pub fn git_panel_error(&self, root: &Path) -> Option<String> {
        self.git.error_of(root).map(str::to_string)
    }

    /// The repository commands act on: the focused Git pane's, else any Git pane's, else
    /// the one the latest Files pane is in.
    pub(crate) fn git_active_repo(&mut self) -> Option<PathBuf> {
        let focused = self.layout.focused();
        let git_panes: Vec<PaneId> = self
            .layout
            .panes()
            .into_iter()
            .filter(|id| {
                self.layout
                    .state(*id)
                    .is_some_and(|s| s.kind == PaneKind::Git)
            })
            .collect();
        let pane = if git_panes.contains(&focused) {
            Some(focused)
        } else {
            git_panes
                .first()
                .copied()
                .or(self.layout.latest_files_pane())
        }?;
        match self.git_panel_target(pane) {
            Target::Repo(root) => Some(root),
            _ => None,
        }
    }

    /// A repository by the path a command named: only repositories already known.
    pub(crate) fn git_known_repo(&self, root: &str) -> Result<PathBuf, FmError> {
        if root.len() > exec::MAX_PATH_BYTES || root.contains('\0') {
            return Err(FmError::InvalidParams("not a repository".to_string()));
        }
        let path = PathBuf::from(root);
        if self.git.status_of(&path).is_some() || self.git_panel.panels.contains_key(&path) {
            Ok(path)
        } else {
            Err(FmError::NotFound("repository is not open".to_string()))
        }
    }

    /// Why Commit is unavailable for `root`, or `None` when it can run.
    pub fn git_commit_block(&self, root: &Path) -> Option<String> {
        if let Some(reason) = self.git_write_block(root) {
            return Some(reason);
        }
        let status = self.git.status_of(root)?;
        let panel = self.git_panel.get(root);
        if status.state != RepoState::Clean {
            return Some(format!(
                "Cannot commit: {}",
                status.state.label().unwrap_or_default()
            ));
        }
        if status
            .changes
            .iter()
            .any(|c| c.unstaged == Some(Mark::Conflicted))
        {
            return Some(
                "Resolve the conflicts first: edit the files, then stage them".to_string(),
            );
        }
        let amend = panel.is_some_and(|p| p.amend);
        if !amend && !status.changes.iter().any(|c| c.staged.is_some()) {
            return Some("Stage some changes first".to_string());
        }
        if panel.is_none_or(|p| p.message.trim().is_empty()) {
            return Some("Write a commit message".to_string());
        }
        None
    }

    /// Why nothing that writes can run in `root` right now.
    pub fn git_write_block(&self, root: &Path) -> Option<String> {
        if self.git_panel.available() == Some(false) {
            return Some("git was not found; install it and make sure it is on PATH".to_string());
        }
        if let Some(op) = self.git_panel.get(root).and_then(|p| p.busy) {
            return Some(format!("{}…", op.label()));
        }
        None
    }

    /// Check or uncheck rows. Paths that are not rows of `staged` are ignored.
    pub fn git_panel_check(&mut self, root: &Path, staged: bool, paths: &[String], on: bool) {
        let panel = self.git_panel.entry(root);
        for path in paths {
            let key: RowKey = (staged, path.as_str().into());
            if on {
                if panel.checked.len() < exec::MAX_ARGS {
                    panel.checked.insert(key);
                }
            } else {
                panel.checked.remove(&key);
            }
        }
    }

    /// Make a row the one whose diff the Content pane shows (`None` clears it).
    pub fn git_panel_select(&mut self, root: &Path, row: Option<RowKey>) {
        self.git_panel.entry(root).selected = row;
    }

    /// Show `path` in the latest Files pane: its folder, with the file focused.
    pub fn git_panel_reveal(&mut self, root: &Path, path: &str) -> Result<(), FmError> {
        exec::check_path(path).map_err(git_err)?;
        let full = root.join(path);
        let uri = VfsUri::parse(&full.to_string_lossy())?;
        let pane = self
            .layout
            .latest_files_pane()
            .ok_or_else(|| FmError::NotFound("no Files pane".to_string()))?;
        let is_folder = self
            .git
            .status_of(root)
            .and_then(|st| change_in(&st, path).map(|c| c.folder))
            .unwrap_or(false);
        let folder = if is_folder {
            Some(uri.clone())
        } else {
            uri.parent()
        };
        let folder = folder.ok_or_else(|| FmError::NotFound(path.to_string()))?;
        let name = if is_folder {
            None
        } else {
            uri.file_name().map(str::to_string)
        };
        if let Some(state) = self.layout.state_mut(pane) {
            state.navigate(folder.clone());
            state.listing.reveal = name;
        }
        self.note_visit(&folder);
        self.ensure_read(folder)?;
        self.layout.focus_pane(pane)
    }

    /// Forget the last result and any pending question.
    pub fn git_panel_dismiss(&mut self, root: &Path) {
        let panel = self.git_panel.entry(root);
        panel.outcome = None;
        panel.confirm = None;
    }

    /// The amend checkbox: prefill (or take back) the last commit's message.
    pub fn git_panel_amend(&mut self, root: &Path, on: bool) -> Result<(), FmError> {
        if let Some(reason) = self.git_write_block(root) {
            return Err(FmError::InvalidParams(reason));
        }
        let panel = self.git_panel.entry(root);
        panel.amend = on;
        if on {
            self.git_spawn_head(root);
        } else if let Some(text) = panel.prefilled.take()
            && panel.message == text
        {
            panel.message.clear();
        }
        Ok(())
    }

    fn git_spawn_head(&mut self, root: &Path) {
        self.git_spawn_op(root, OpKind::Head, move |root, _run| {
            let head = fm_git::head_info(root).map_err(|e| e.to_string());
            match head {
                Ok(head) => OpResult {
                    ok: true,
                    head,
                    ..Default::default()
                },
                Err(e) => failed("Could not read the last commit", e),
            }
        });
    }

    /// Stage `paths` (repo-relative). The paths are checked before anything starts. Ignored
    /// paths need `force` (`git add -f`): without it the user is asked first.
    pub fn git_panel_stage(
        &mut self,
        root: &Path,
        paths: Vec<String>,
        force: bool,
    ) -> Result<(), FmError> {
        let verb: &[&str] = if force { &["add", "-f"] } else { &["add"] };
        // A file moved outside git: staging its old path too records the rename.
        let olds: Vec<String> = self.git.status_of(root).map_or_else(Vec::new, |status| {
            paths
                .iter()
                .filter_map(|p| moved_from(&status, p).map(str::to_string))
                .collect()
        });
        let all: Vec<String> = paths.iter().cloned().chain(olds).collect();
        let args = exec::with_paths(verb, &all).map_err(git_err)?;
        if !force && let Some(status) = self.git.status_of(root) {
            let ignored = ignored_among(&status, &paths);
            if !ignored.is_empty() {
                if let Some(reason) = self.git_write_block(root) {
                    return Err(FmError::InvalidParams(reason));
                }
                self.git_panel.entry(root).confirm = Some(Confirm::StageIgnored { paths, ignored });
                return Ok(());
            }
        }
        self.git_start(root, OpKind::Stage, move |_root, run| {
            let n = paths.len();
            match run.step(&args, None, QUICK) {
                Ok(out) if out.success() => done(format!("Staged {}", files(n))),
                Ok(out) if !force && !refused_as_ignored(&out.stderr).is_empty() => {
                    // A rule the status did not see: ask, as for the ones it did.
                    let refused = refused_as_ignored(&out.stderr);
                    let mut result = step_failed("Some files are ignored", Ok(out));
                    result.confirm = Some(Confirm::StageIgnored {
                        ignored: refused
                            .iter()
                            .map(|path| IgnoredPath {
                                path: path.clone(),
                                rule: None,
                                folder: false,
                            })
                            .collect(),
                        paths: refused,
                    });
                    result
                }
                other => step_failed("Stage failed", other),
            }
        })
    }

    /// The unversioned files among `paths`, or else the checked Unversioned rows.
    pub(crate) fn git_unversioned(&self, root: &Path, paths: Option<Vec<String>>) -> Vec<String> {
        let Some(status) = self.git.status_of(root) else {
            return Vec::new();
        };
        let list = paths.unwrap_or_else(|| {
            self.git_panel
                .get(root)
                .map(|p| p.checked_paths(false))
                .unwrap_or_default()
        });
        list.into_iter()
            .filter(|p| change_in(&status, p).is_some_and(|c| c.unstaged == Some(Mark::Untracked)))
            .collect()
    }

    /// Put unversioned `paths` under version control without staging their content
    /// (`git add --intent-to-add`): they move to Changes as new files.
    pub fn git_panel_add(&mut self, root: &Path, paths: Vec<String>) -> Result<(), FmError> {
        if paths.is_empty() {
            return Err(FmError::InvalidParams(
                "tick files under Unversioned Files first".to_string(),
            ));
        }
        let args = exec::with_paths(&["add", "--intent-to-add"], &paths).map_err(git_err)?;
        self.git_start(root, OpKind::Add, move |_root, run| {
            let n = paths.len();
            match run.step(&args, None, QUICK) {
                Ok(out) if out.success() => done(format!("Added {} to git", files(n))),
                other => step_failed("Add failed", other),
            }
        })
    }

    /// Take `paths` out of the index. Renames bring their old name along.
    pub fn git_panel_unstage(&mut self, root: &Path, paths: Vec<String>) -> Result<(), FmError> {
        let mut all = paths;
        if let Some(status) = self.git.status_of(root) {
            let olds: Vec<String> = all
                .iter()
                .filter_map(|p| change_in(&status, p)?.from.as_deref().map(str::to_string))
                .collect();
            all.extend(olds);
        }
        let has_head = self.git_has_head(root);
        let verb: &[&str] = if has_head {
            &["restore", "--staged"]
        } else {
            &["rm", "--cached", "-r", "-q"]
        };
        let args = exec::with_paths(verb, &all).map_err(git_err)?;
        self.git_start(root, OpKind::Unstage, move |_root, run| {
            match run.step(&args, None, QUICK) {
                Ok(out) if out.success() => done(format!("Unstaged {}", files(all.len()))),
                other => step_failed("Unstage failed", other),
            }
        })
    }

    /// Whether the repository has a commit (an unborn branch has none).
    fn git_has_head(&self, root: &Path) -> bool {
        self.git.status_of(root).is_some_and(|s| !s.unborn)
    }

    /// Commit the index with `message`, then push when `push` is set.
    pub fn git_panel_commit(
        &mut self,
        root: &Path,
        message: &str,
        amend: bool,
        push: bool,
    ) -> Result<(), FmError> {
        if message.trim().is_empty() {
            return Err(FmError::InvalidParams("write a commit message".to_string()));
        }
        if message.len() > exec::MAX_MESSAGE || message.contains('\0') {
            return Err(FmError::InvalidParams(
                "commit message is too long".to_string(),
            ));
        }
        if let Some(status) = self.git.status_of(root) {
            if status.state != RepoState::Clean {
                return Err(FmError::InvalidParams(format!(
                    "cannot commit: {}",
                    status.state.label().unwrap_or_default()
                )));
            }
            if !amend && !status.changes.iter().any(|c| c.staged.is_some()) {
                return Err(FmError::InvalidParams("nothing is staged".to_string()));
            }
        }
        let message = message.to_string();
        let kind = if push {
            OpKind::CommitPush
        } else {
            OpKind::Commit
        };
        self.git_start(root, kind, move |_root, run| {
            let mut args: Vec<String> = ["commit", "-F", "-"].map(String::from).to_vec();
            if amend {
                args.push("--amend".to_string());
            }
            let subject = message.lines().next().unwrap_or_default().to_string();
            match run.step(&args, Some(message.as_bytes()), COMMIT) {
                Ok(out) if out.success() => {}
                other => return step_failed("Commit failed", other),
            }
            let verb = if amend { "Amended" } else { "Committed" };
            if !push {
                return OpResult {
                    committed: true,
                    ..done(format!("{verb}: {subject}"))
                };
            }
            let mut result = push_step(run, false);
            result.committed = true;
            if result.ok {
                result.summary = format!("{verb} and pushed: {subject}");
            } else if result.confirm.is_some() {
                result.ok = true;
                result.summary = format!("{verb}: {subject} (not pushed yet)");
            } else {
                result.summary = format!("{verb}: {subject}; {}", result.summary);
            }
            result
        })
    }

    /// Push the current branch. Never forces; a branch without an upstream needs
    /// `set_upstream` (the confirmation).
    pub fn git_panel_push(&mut self, root: &Path, set_upstream: bool) -> Result<(), FmError> {
        self.git_start(root, OpKind::Push, move |_root, run| {
            push_step(run, set_upstream)
        })
    }

    /// Discard changes: asks first unless `confirmed`.
    pub fn git_panel_rollback(
        &mut self,
        root: &Path,
        paths: Vec<String>,
        confirmed: bool,
    ) -> Result<(), FmError> {
        if paths.is_empty() {
            return Err(FmError::InvalidParams("no files given".to_string()));
        }
        for path in &paths {
            exec::check_path(path).map_err(git_err)?;
        }
        if !confirmed {
            if let Some(reason) = self.git_write_block(root) {
                return Err(FmError::InvalidParams(reason));
            }
            self.git_panel.entry(root).confirm = Some(Confirm::Rollback(paths));
            return Ok(());
        }
        let status = self
            .git
            .status_of(root)
            .ok_or_else(|| FmError::NotFound("repository status".to_string()))?;
        let plan = Plan::of(&status, &paths)?;
        let has_head = self.git_has_head(root);
        self.git_start(root, OpKind::Rollback, move |root, run| {
            plan.run(root, run, has_head)
        })
    }

    pub(crate) fn git_start<F>(&mut self, root: &Path, kind: OpKind, work: F) -> Result<(), FmError>
    where
        F: FnOnce(&Path, &mut Runner<'_>) -> OpResult + Send + 'static,
    {
        if let Some(reason) = self.git_write_block(root) {
            return Err(FmError::InvalidParams(reason));
        }
        self.git_panel.probe();
        self.git_spawn_op(root, kind, work);
        Ok(())
    }

    fn git_spawn_op<F>(&mut self, root: &Path, kind: OpKind, work: F)
    where
        F: FnOnce(&Path, &mut Runner<'_>) -> OpResult + Send + 'static,
    {
        let panel = self.git_panel.entry(root);
        panel.busy = Some(kind);
        panel.busy_since = Some(Instant::now());
        panel.cancelling = false;
        panel.outcome = None;
        panel.confirm = None;
        let stop = Arc::new(AtomicBool::new(false));
        panel.cancel = Some(stop.clone());
        let live = Arc::new(Mutex::new(None));
        panel.live = live.clone();
        let sink = Arc::new(self.console.trace_sink(Source::Git));
        let line_sink = sink.clone();
        // Every line git and its hooks print reaches the Console as it comes; the pane
        // shows the latest one.
        let on_line: exec::LineSink = Arc::new(move |line: &str| {
            line_sink(format!("  {line}"));
            *live.lock().unwrap_or_else(|p| p.into_inner()) = Some(line.to_string());
        });
        let inbox = self.git_panel.done.clone();
        let root = root.to_path_buf();
        self.jobs.submit(JobLane::Local, move |ctx| {
            let job_cancel = ctx.cancel_shared();
            let flags = [&*job_cancel, &*stop];
            let mut runner = Runner {
                root: &root,
                cancel: &flags,
                sink: &*sink,
                on_line,
                log: String::new(),
            };
            let mut result = work(&root, &mut runner);
            result.detail = std::mem::take(&mut runner.log);
            inbox
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .push(Done { root, kind, result });
            Ok(())
        });
    }

    /// Apply finished operations and keep each panel in step with the latest status.
    pub(crate) fn pump_git_panel(&mut self) -> bool {
        let mut changed = false;
        let finished: Vec<Done> = std::mem::take(
            &mut *self
                .git_panel
                .done
                .lock()
                .unwrap_or_else(|p| p.into_inner()),
        );
        for Done { root, kind, result } in finished {
            changed = true;
            self.git.mark_dirty(&root);
            // Rollback, switch and stash rewrite files that an editor may have open, in
            // folders no pane watches.
            if let Ok(uri) = VfsUri::parse(&root.to_string_lossy()) {
                self.editor_tree_changed(&uri);
            }
            self.finish_git_op(&root, kind, result);
        }
        changed |= self.pump_git_refs();
        let roots: Vec<PathBuf> = self.git_panel.panels.keys().cloned().collect();
        for root in roots {
            let status = self.git.status_of(&root);
            let Some(panel) = self.git_panel.panels.get_mut(&root) else {
                continue;
            };
            changed |= sync_panel(panel, status);
        }
        changed
    }

    fn finish_git_op(&mut self, root: &Path, kind: OpKind, result: OpResult) {
        let OpResult {
            ok,
            summary,
            detail,
            failure,
            confirm,
            committed,
            head,
            switched,
        } = result;
        let panel = self.git_panel.entry(root);
        panel.busy = None;
        panel.busy_since = None;
        panel.cancelling = false;
        panel.cancel = None;
        if kind == OpKind::Head {
            match (ok, head) {
                (true, Some(info)) => {
                    panel.head_pushed = info.pushed;
                    if panel.amend && panel.message.trim().is_empty() {
                        panel.prefilled = Some(info.message.clone());
                        panel.message = info.message;
                    }
                }
                (true, None) => {
                    panel.amend = false;
                    panel.outcome = Some(Outcome {
                        ok: false,
                        text: "There is no commit to amend yet".to_string(),
                        at: Instant::now(),
                    });
                }
                (false, _) => {
                    panel.amend = false;
                    panel.outcome = Some(Outcome {
                        ok: false,
                        text: cap(&failure),
                        at: Instant::now(),
                    });
                }
            }
            return;
        }
        panel.outcome = Some(Outcome {
            ok,
            text: cap(if ok { &summary } else { &failure }),
            at: Instant::now(),
        });
        panel.confirm = confirm;
        if switched {
            panel.refs = None;
            panel.checked.clear();
            panel.selected = None;
            panel.amend = false;
            panel.prefilled = None;
        }
        if committed {
            panel.message.clear();
            panel.amend = false;
            panel.prefilled = None;
            panel.checked.clear();
            panel.selected = None;
        }
        if kind == OpKind::Ignore && ok {
            // A .gitignore edit leaves the index alone, so the status stamps miss it.
            self.git.invalidate_all();
        }
        let level = if ok { Level::Info } else { Level::Error };
        self.console.push(
            Source::Git,
            level,
            &summary,
            Some(detail).filter(|d| !d.trim().is_empty()),
        );
    }

    /// Stop the running operation of `root`'s panel: git and the hooks it started are
    /// killed, and the pane reports it as cancelled. Nothing running: nothing happens.
    pub fn git_panel_cancel(&mut self, root: &Path) {
        if let Some(panel) = self.git_panel.panels.get_mut(root)
            && panel.busy.is_some()
            && let Some(stop) = &panel.cancel
        {
            stop.store(true, std::sync::atomic::Ordering::Relaxed);
            panel.cancelling = true;
            self.console.push(
                Source::Git,
                Level::Info,
                "Cancelling: stopping git and its hooks",
                None,
            );
        }
    }

    /// Whether git work for the panel is outstanding (keeps the UI repainting).
    pub(crate) fn git_panel_busy(&self) -> bool {
        self.git_panel.panels.values().any(|p| p.busy.is_some())
    }
}

fn cap(text: &str) -> String {
    let redacted = fm_vfs::redact::redact(text.trim());
    if redacted.len() <= MAX_OUTCOME_BYTES {
        return redacted;
    }
    let end = (0..=MAX_OUTCOME_BYTES)
        .rev()
        .find(|i| redacted.is_char_boundary(*i))
        .unwrap_or(0);
    format!(
        "{}\n… (output cut)",
        redacted.get(..end).unwrap_or_default()
    )
}

fn git_err(e: fm_git::GitError) -> FmError {
    FmError::InvalidParams(e.to_string())
}

fn files(n: usize) -> String {
    if n == 1 {
        "1 file".to_string()
    } else {
        format!("{n} files")
    }
}

pub(crate) fn done(summary: String) -> OpResult {
    OpResult {
        ok: true,
        summary,
        ..Default::default()
    }
}

pub(crate) fn failed(summary: &str, failure: String) -> OpResult {
    OpResult {
        ok: false,
        summary: summary.to_string(),
        failure,
        ..Default::default()
    }
}

pub(crate) fn step_failed(summary: &str, step: Result<Output, String>) -> OpResult {
    match step {
        Ok(out) if out.timed_out => failed(
            summary,
            "git did not finish in time and was stopped".to_string(),
        ),
        Ok(out) if out.cancelled => failed(
            summary,
            "Cancelled: git and the hooks it started were stopped".to_string(),
        ),
        Ok(out) => failed(summary, out.message()),
        Err(e) => failed(summary, e),
    }
}

/// Runs the git commands of one operation, tracing each to the Console.
pub(crate) struct Runner<'a> {
    root: &'a Path,
    cancel: &'a [&'a AtomicBool],
    sink: &'a (dyn Fn(String) + Send + Sync),
    on_line: exec::LineSink,
    log: String,
}

impl Runner<'_> {
    pub(crate) fn step(
        &mut self,
        args: &[String],
        stdin: Option<&[u8]>,
        timeout: Duration,
    ) -> Result<Output, String> {
        self.step_with(args, stdin, timeout, true)
    }

    /// Like [`Runner::step`]; `cancellable: false` runs even after Cancel, for the steps
    /// that put the user's changes back.
    pub(crate) fn step_with(
        &mut self,
        args: &[String],
        stdin: Option<&[u8]>,
        timeout: Duration,
        cancellable: bool,
    ) -> Result<Output, String> {
        let line = exec::command_line(args);
        (self.sink)(format!("$ {line}"));
        self.log.push_str(&format!("$ {line}\n"));
        let started = Instant::now();
        let out = exec::run(&Run {
            root: self.root,
            args,
            stdin,
            timeout,
            cancel: if cancellable { self.cancel } else { &[] },
            on_line: Some(self.on_line.clone()),
        })
        .map_err(|e| e.to_string())?;
        let code = out
            .code
            .map_or_else(|| "killed".to_string(), |c| format!("exit {c}"));
        (self.sink)(format!(
            "  {code} after {} ms",
            started.elapsed().as_millis()
        ));
        for text in [&out.stdout, &out.stderr] {
            if !text.trim().is_empty() {
                self.log.push_str(text.trim_end());
                self.log.push('\n');
            }
        }
        Ok(out)
    }

    /// Run a git command and return its trimmed stdout when it succeeded.
    pub(crate) fn query(&mut self, args: &[&str]) -> Option<String> {
        let args: Vec<String> = args.iter().map(|a| (*a).to_string()).collect();
        // Queries are quick and answer what to do next, also after Cancel.
        match self.step_with(&args, None, QUICK, false) {
            Ok(out) if out.success() => Some(out.stdout.trim().to_string()),
            _ => None,
        }
    }
}

/// `git push`, never forced. Without an upstream it needs `set_upstream` or asks.
fn push_step(run: &mut Runner<'_>, set_upstream: bool) -> OpResult {
    let has_upstream = run
        .query(&["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{u}"])
        .is_some();
    let args: Vec<String> = if has_upstream {
        vec!["push".to_string()]
    } else {
        let Some(branch) = run
            .query(&["symbolic-ref", "--short", "-q", "HEAD"])
            .filter(|b| !b.is_empty() && !b.starts_with('-'))
        else {
            return failed(
                "Cannot push",
                "HEAD is detached: check out a branch before pushing".to_string(),
            );
        };
        let remotes = run.query(&["remote"]).unwrap_or_default();
        let names: Vec<&str> = remotes
            .lines()
            .map(str::trim)
            .filter(|r| !r.is_empty())
            .collect();
        let Some(remote) = names
            .iter()
            .find(|r| **r == "origin")
            .or(names.first())
            .filter(|r| !r.starts_with('-'))
            .map(|r| (*r).to_string())
        else {
            return failed(
                "Cannot push",
                "this repository has no remote: add one with `git remote add origin <url>`"
                    .to_string(),
            );
        };
        if !set_upstream {
            return OpResult {
                ok: false,
                summary: format!("{branch} has no upstream branch"),
                confirm: Some(Confirm::Upstream { remote, branch }),
                ..Default::default()
            };
        }
        ["push", "--set-upstream", remote.as_str(), branch.as_str()]
            .map(String::from)
            .to_vec()
    };
    match run.step(&args, None, PUSH) {
        Ok(out) if out.success() => done("Pushed".to_string()),
        Ok(out) if is_rejection(&out) => failed(
            "Push rejected",
            format!(
                "The remote has commits you do not have, so the push was rejected (nothing was forced). Pull, merge or rebase, then push again.\n\n{}",
                out.message()
            ),
        ),
        other => step_failed("Push failed", other),
    }
}

fn is_rejection(out: &Output) -> bool {
    let text = out.stderr.to_lowercase();
    text.contains("rejected") || text.contains("non-fast-forward") || text.contains("fetch first")
}

/// What a rollback does, by how git knows each path.
struct Plan {
    /// Restored from HEAD (index and working tree).
    tracked: Vec<String>,
    /// Added but never committed: dropped from the index, then the file is trashed.
    added: Vec<String>,
    /// Unversioned: trashed.
    untracked: Vec<String>,
    /// Old paths of moves whose content was only ever staged: restored from the index.
    from_index: Vec<String>,
    listed: usize,
}

impl Plan {
    fn of(status: &RepoStatus, paths: &[String]) -> Result<Self, FmError> {
        let mut plan = Plan {
            tracked: Vec::new(),
            added: Vec::new(),
            untracked: Vec::new(),
            from_index: Vec::new(),
            listed: paths.len(),
        };
        for path in paths {
            let change = change_in(status, path)
                .ok_or_else(|| FmError::NotFound(format!("no change at {path}")))?;
            match (change.staged, change.unstaged) {
                (Some(Mark::Added), _) => plan.added.push(path.clone()),
                (Some(Mark::Renamed), _) => {
                    plan.added.push(path.clone());
                    plan.tracked
                        .extend(change.from.as_deref().map(str::to_string));
                }
                (None, Some(Mark::Untracked)) => plan.untracked.push(path.clone()),
                (None, Some(Mark::Renamed)) => {
                    // Moved outside git: put the old path back, trash the new file.
                    plan.untracked.push(path.clone());
                    if let Some(from) = change.from.as_deref() {
                        let only_staged =
                            change_in(status, from).is_some_and(|c| c.staged == Some(Mark::Added));
                        if only_staged {
                            plan.from_index.push(from.to_string());
                        } else {
                            plan.tracked.push(from.to_string());
                        }
                    }
                }
                _ => plan.tracked.push(path.clone()),
            }
        }
        Ok(plan)
    }

    fn run(self, root: &Path, run: &mut Runner<'_>, has_head: bool) -> OpResult {
        // Rows the user rolled back: a rename counts once, though it touches two paths.
        let total = self.listed;
        if !self.from_index.is_empty() {
            let args = match exec::with_paths(&["restore", "--worktree"], &self.from_index) {
                Ok(args) => args,
                Err(e) => return failed("Rollback failed", e.to_string()),
            };
            match run.step(&args, None, QUICK) {
                Ok(out) if out.success() => {}
                other => return step_failed("Rollback failed", other),
            }
        }
        if !self.tracked.is_empty() {
            let verb: &[&str] = if has_head {
                &["restore", "--source=HEAD", "--staged", "--worktree"]
            } else {
                &["rm", "--cached", "-r", "-q", "-f"]
            };
            let args = match exec::with_paths(verb, &self.tracked) {
                Ok(args) => args,
                Err(e) => return failed("Rollback failed", e.to_string()),
            };
            match run.step(&args, None, QUICK) {
                Ok(out) if out.success() => {}
                other => return step_failed("Rollback failed", other),
            }
        }
        if !self.added.is_empty() {
            let args = match exec::with_paths(&["rm", "--cached", "-r", "-q", "-f"], &self.added) {
                Ok(args) => args,
                Err(e) => return failed("Rollback failed", e.to_string()),
            };
            match run.step(&args, None, QUICK) {
                Ok(out) if out.success() => {}
                other => return step_failed("Rollback failed", other),
            }
        }
        let mut problems = Vec::new();
        for path in self.added.iter().chain(&self.untracked) {
            let line = format!("move {path} to the trash");
            (run.sink)(format!("$ {line}"));
            run.log.push_str(&format!("$ {line}\n"));
            if let Err(e) = trash_path(root, path) {
                problems.push(format!("{path}: {e}"));
            }
        }
        if problems.is_empty() {
            done(format!("Rolled back {}", files(total)))
        } else {
            failed(
                "Rollback incomplete",
                format!("Could not trash:\n{}", problems.join("\n")),
            )
        }
    }
}

fn trash_path(root: &Path, rel: &str) -> Result<(), FmError> {
    exec::check_path(rel).map_err(git_err)?;
    let full = root.join(rel);
    let uri = VfsUri::parse(&full.to_string_lossy())?;
    match fm_ops::trash::trash_local(&uri) {
        // Already gone (a deleted-then-added file): nothing left to discard.
        Err(FmError::NotFound(_)) => Ok(()),
        other => other,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::registry::Params;
    use serde_json::json;
    use std::process::Command;

    pub(crate) fn git(dir: &Path, args: &[&str]) {
        let out = Command::new("git")
            .args([
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .current_dir(dir)
            .output()
            .expect("git runs");
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    pub(crate) fn repo() -> tempfile::TempDir {
        let t = tempfile::tempdir().expect("tempdir");
        let d = t.path();
        git(d, &["init", "-q", "-b", "main"]);
        // The panel's own commits and stashes run git without the `-c` overrides above:
        // they need an identity in the repository, as CI runners have no global one.
        for (key, value) in [
            ("user.name", "t"),
            ("user.email", "t@t"),
            ("commit.gpgsign", "false"),
            // Windows runners set core.autocrlf=true globally: checkouts would then write
            // CRLF and the tests compare file contents byte for byte.
            ("core.autocrlf", "false"),
        ] {
            git(d, &["config", key, value]);
        }
        std::fs::write(d.join("a.txt"), "one\n").expect("write");
        std::fs::write(d.join("b.txt"), "b\n").expect("write");
        git(d, &["add", "."]);
        git(d, &["commit", "-q", "-m", "init"]);
        t
    }

    /// A session whose first Files pane sits in `dir`, with the repository resolved.
    pub(crate) fn session_in(dir: &Path) -> (Session, PathBuf) {
        let mut s = Session::new().expect("session");
        let pane = s.layout.focused();
        let uri = VfsUri::parse(&dir.to_string_lossy()).expect("uri");
        if let Some(state) = s.layout.state_mut(pane) {
            state.navigate(uri);
        }
        let root = wait_for(&mut s, |s| match s.git_panel_target(s.layout.focused()) {
            Target::Repo(root) => Some(root),
            _ => None,
        });
        (s, root)
    }

    pub(crate) fn wait_for<T>(s: &mut Session, mut f: impl FnMut(&mut Session) -> Option<T>) -> T {
        let started = Instant::now();
        loop {
            s.poll();
            if let Some(v) = f(s) {
                return v;
            }
            assert!(started.elapsed() < Duration::from_secs(30), "timed out");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Wait until the status of `root` satisfies `ok` (a rescan is in flight after changes).
    pub(crate) fn settle(
        s: &mut Session,
        root: &Path,
        ok: impl Fn(&RepoStatus) -> bool,
    ) -> Arc<RepoStatus> {
        wait_for(s, |s| {
            s.git.mark_dirty(root);
            s.git_panel_status(root).filter(|st| ok(st))
        })
    }

    pub(crate) fn idle(s: &mut Session, root: &Path) -> RepoPanelSnapshot {
        wait_for(s, |s| {
            let p = s.git_panel.get(root)?;
            p.busy.is_none().then(|| RepoPanelSnapshot {
                outcome: p.outcome.clone(),
                confirm: p.confirm.clone(),
                message: p.message.clone(),
            })
        })
    }

    #[derive(Debug)]
    pub(crate) struct RepoPanelSnapshot {
        pub(crate) outcome: Option<Outcome>,
        pub(crate) confirm: Option<Confirm>,
        pub(crate) message: String,
    }

    pub(crate) fn repo_arg(root: &Path) -> serde_json::Value {
        json!({"repo": root.to_string_lossy()})
    }

    pub(crate) fn with(root: &Path, extra: serde_json::Value) -> Params {
        let mut v = repo_arg(root);
        if let (Some(a), Some(b)) = (v.as_object_mut(), extra.as_object()) {
            a.extend(b.clone());
        }
        v
    }

    #[test]
    fn showing_a_repository_fills_its_groups_without_any_prior_action() {
        let t = repo();
        let d = t.path();
        std::fs::write(d.join("new.txt"), "x\n").expect("write");
        let (mut s, root) = session_in(d);
        wait_for(&mut s, |s| {
            s.git_panel_status(&root)?;
            let panel = s.git_panel.get(&root)?;
            (!panel.group(Group::Unversioned).is_empty()).then_some(())
        });
    }

    #[test]
    fn the_content_diffs_the_row_selected_in_the_git_pane() {
        use fm_layout::{Axis, DiffSide};
        let t = repo();
        let d = t.path();
        std::fs::write(d.join("a.txt"), "two\n").expect("write");
        git(d, &["add", "a.txt"]);
        std::fs::write(d.join("a.txt"), "three\n").expect("write");
        let (mut s, root) = session_in(d);
        settle(&mut s, &root, |st| {
            st.changes
                .iter()
                .any(|c| c.staged.is_some() && c.unstaged.is_some())
        });
        let files = s.layout.focused();
        let content = s.layout.split(files, Axis::Horizontal, 0.5).expect("split");
        s.layout.state_mut(content).expect("pane").kind = PaneKind::Content;
        s.layout.focus_pane(files).expect("focus");
        s.dispatch("git.panel.show", &Params::Null).expect("show");

        for (group, staged) in [("staged", true), ("changes", false)] {
            s.dispatch(
                "git.select",
                &with(&root, json!({"group": group, "path": "a.txt"})),
            )
            .expect("select");
            let diff = wait_for(&mut s, |s| {
                s.pane_diff(content)
                    .filter(|d| d.git_staged == Some(staged))
                    .cloned()
            });
            let (left, right) = (diff.state.left.clone(), diff.state.right.clone());
            if staged {
                assert!(matches!(left, DiffSide::Rev { .. }), "{left:?}");
                assert!(matches!(right, DiffSide::Index { .. }), "{right:?}");
            } else {
                assert!(matches!(left, DiffSide::Index { .. }), "{left:?}");
                assert!(matches!(right, DiffSide::File(_)), "{right:?}");
            }
            assert!(diff.is_pair(), "no revision picker for a Git-driven diff");
            // A Git pane row opens as a diff without the user choosing Diff.
            assert!(diff.active && diff.shown.is_none(), "{group}");
        }

        s.layout.focus_pane(files).expect("focus");
        wait_for(&mut s, |s| {
            s.pane_diff(content).is_none().then_some(()).or_else(|| {
                s.pane_diff(content)
                    .filter(|d| d.git_staged.is_none())
                    .map(|_| ())
            })
        });
        // The same modified file from the Files pane opens in the preview: the Git pane's
        // diff is not a choice that carries over.
        let uri = VfsUri::parse(&d.join("a.txt").to_string_lossy()).expect("uri");
        s.dispatch("content.open", &json!({ "uri": uri.to_string() }))
            .expect("open");
        let diff = wait_for(&mut s, |s| {
            s.pane_diff(content)
                .filter(|d| d.git_staged.is_none() && d.path.ends_with("a.txt"))
                .cloned()
        });
        assert!(!diff.active, "a Files selection opens in the preview");
    }

    #[test]
    fn copy_commands_take_the_row_selected_in_a_focused_git_pane() {
        let t = repo();
        let d = t.path();
        std::fs::create_dir(d.join("src")).expect("mkdir");
        std::fs::write(d.join("src/new.rs"), "x").expect("write");
        let (mut s, root) = session_in(d);
        settle(&mut s, &root, |st| !st.changes.is_empty());
        s.dispatch("git.panel.show", &Params::Null).expect("show");
        let git = s
            .layout
            .panes()
            .into_iter()
            .find(|id| {
                s.layout
                    .state(*id)
                    .is_some_and(|st| st.kind == PaneKind::Git)
            })
            .expect("a Git pane");
        s.layout.focus_pane(git).expect("focus");
        wait_for(&mut s, |s| {
            matches!(s.git_panel_target(git), Target::Repo(_)).then_some(())
        });
        assert!(
            !s.command_enabled("file.clip_copy"),
            "nothing selected, nothing to copy"
        );
        let path = s
            .git_panel_status(&root)
            .and_then(|st| st.changes.first().map(|c| c.path.to_string()))
            .expect("a change");
        s.dispatch(
            "git.select",
            &with(&root, json!({"group": "unversioned", "path": path})),
        )
        .expect("select");
        let full = root.join(&path).to_string_lossy().to_string();

        s.dispatch("file.copy_path", &Params::Null)
            .expect("copy path");
        let copied = s.clipboard_out.take().expect("copied");
        assert_eq!(
            VfsUri::parse(&copied).expect("uri"),
            VfsUri::parse(&full).expect("uri")
        );
        s.dispatch("file.copy_name", &Params::Null)
            .expect("copy name");
        assert_eq!(s.clipboard_out.take().as_deref(), Some(last(&path)));
        s.dispatch("git.copy_path", &with(&root, json!({"path": path})))
            .expect("relative");
        assert_eq!(s.clipboard_out.take().as_deref(), Some(path.as_str()));

        s.dispatch("file.clip_copy", &Params::Null).expect("copy");
        let clip = s.clipboard.clone().expect("file clipboard");
        assert!(!clip.cut);
        assert_eq!(clip.sources, vec![VfsUri::parse(&full).expect("uri")]);
        assert!(
            !s.command_enabled("file.clip_cut"),
            "a Git row is copied, never cut"
        );
    }

    fn last(path: &str) -> &str {
        path.trim_end_matches('/')
            .rsplit('/')
            .next()
            .unwrap_or(path)
    }

    #[test]
    fn stage_and_unstage_follow_the_checkboxes_and_hostile_names_are_literal() {
        let t = repo();
        let d = t.path();
        let hostile = "--force; rm -rf ~";
        std::fs::write(d.join(hostile), "x").expect("write");
        std::fs::write(d.join("a.txt"), "two\n").expect("write");
        let (mut s, root) = session_in(d);
        settle(&mut s, &root, |st| st.changes.len() == 2);
        s.poll();

        s.dispatch(
            "git.check",
            &with(
                &root,
                json!({"group": "unversioned", "paths": [hostile], "on": true}),
            ),
        )
        .expect("check");
        s.dispatch("git.stage", &repo_arg(&root)).expect("stage");
        let panel = idle(&mut s, &root);
        assert!(panel.outcome.expect("outcome").ok);
        let st = settle(&mut s, &root, |st| {
            st.changes
                .iter()
                .any(|c| &*c.path == hostile && c.staged.is_some())
        });
        let a = st
            .changes
            .iter()
            .find(|c| &*c.path == "a.txt")
            .expect("a.txt");
        assert!(a.staged.is_none(), "unchecked files stay where they were");

        s.dispatch(
            "git.check",
            &with(
                &root,
                json!({"group": "staged", "paths": [hostile], "on": true}),
            ),
        )
        .expect("check");
        s.dispatch("git.unstage", &repo_arg(&root))
            .expect("unstage");
        idle(&mut s, &root);
        settle(&mut s, &root, |st| {
            st.changes.iter().all(|c| c.staged.is_none())
        });
    }

    #[test]
    fn add_tracks_unversioned_files_without_staging_them() {
        let t = repo();
        let d = t.path();
        std::fs::write(d.join("new.txt"), "x").expect("write");
        std::fs::write(d.join("a.txt"), "two\n").expect("write");
        let (mut s, root) = session_in(d);
        settle(&mut s, &root, |st| st.changes.len() == 2);
        s.poll();
        assert!(
            s.dispatch("git.add", &repo_arg(&root)).is_err(),
            "nothing ticked, nothing to add"
        );
        for (group, path) in [("unversioned", "new.txt"), ("changes", "a.txt")] {
            s.dispatch(
                "git.check",
                &with(&root, json!({"group": group, "paths": [path], "on": true})),
            )
            .expect("check");
        }
        s.dispatch("git.add", &repo_arg(&root)).expect("add");
        let panel = idle(&mut s, &root);
        assert!(panel.outcome.expect("outcome").ok);
        let st = settle(&mut s, &root, |st| {
            st.changes
                .iter()
                .any(|c| &*c.path == "new.txt" && c.unstaged.is_some_and(|m| m != Mark::Untracked))
        });
        for c in st.changes.iter() {
            assert!(c.staged.is_none(), "{} was staged", c.path);
        }
        let panel = s.git_panel.get(&root).expect("panel");
        let changes: Vec<&str> = panel
            .group(Group::Changes)
            .iter()
            .filter_map(|i| st.changes.get(*i as usize))
            .map(|c| &*c.path)
            .collect();
        assert!(changes.contains(&"new.txt"), "{changes:?}");
        assert!(panel.group(Group::Unversioned).is_empty());
    }

    #[test]
    fn ignore_writes_the_root_gitignore_and_the_file_moves_to_ignored() {
        let t = repo();
        let d = t.path();
        std::fs::write(d.join("notes.txt"), "x").expect("write");
        std::fs::create_dir(d.join("build")).expect("mkdir");
        std::fs::write(d.join("build/out.bin"), "x").expect("write");
        let (mut s, root) = session_in(d);
        settle(&mut s, &root, |st| st.changes.len() == 2);
        s.poll();
        s.dispatch(
            "git.check",
            &with(
                &root,
                json!({"group": "unversioned", "paths": ["notes.txt"], "on": true}),
            ),
        )
        .expect("check");
        s.dispatch("git.ignore", &repo_arg(&root)).expect("ignore");
        let panel = idle(&mut s, &root);
        let outcome = panel.outcome.expect("outcome");
        assert!(outcome.ok, "{}", outcome.text);
        assert_eq!(
            std::fs::read_to_string(d.join(".gitignore")).expect("read"),
            "/notes.txt\n"
        );
        // The folder through its row's menu (explicit paths).
        s.dispatch("git.ignore", &with(&root, json!({"paths": ["build"]})))
            .expect("ignore folder");
        idle(&mut s, &root);
        let st = settle(&mut s, &root, |st| {
            st.ignored.iter().any(|c| &*c.path == "notes.txt")
                && !st.changes.iter().any(|c| c.path.starts_with("build"))
        });
        assert!(st.changes.iter().any(|c| &*c.path == ".gitignore"));
        assert_eq!(
            std::fs::read_to_string(d.join(".gitignore")).expect("read"),
            "/notes.txt\n/build/\n"
        );
    }

    #[test]
    fn staging_an_ignored_file_asks_first_names_the_rule_then_forces() {
        let t = repo();
        let d = t.path();
        std::fs::write(d.join(".gitignore"), "# logs\n*.log\n").expect("write");
        std::fs::write(d.join("debug.log"), "l").expect("write");
        let (mut s, root) = session_in(d);
        settle(&mut s, &root, |st| {
            st.ignored.iter().any(|c| &*c.path == "debug.log")
        });
        let ignored_rows = s
            .git_panel
            .get(&root)
            .map_or(0, |p| p.group(Group::Ignored).len());
        assert_eq!(ignored_rows, 1);

        s.dispatch(
            "git.check",
            &with(
                &root,
                json!({"group": "ignored", "paths": ["debug.log"], "on": true}),
            ),
        )
        .expect("check");
        s.dispatch("git.stage", &repo_arg(&root)).expect("stage");
        let panel = s.git_panel.get(&root).expect("panel");
        assert!(panel.busy.is_none(), "nothing runs before the answer");
        let Some(Confirm::StageIgnored { paths, ignored }) = panel.confirm.clone() else {
            panic!("asks first: {:?}", panel.confirm);
        };
        assert_eq!(paths, ["debug.log"]);
        let rule = ignored
            .first()
            .and_then(|i| i.rule.clone())
            .expect("the rule");
        assert_eq!((rule.pattern.as_str(), rule.line), ("*.log", 2));

        // Cancel: nothing staged, still ticked.
        s.dispatch("git.dismiss", &repo_arg(&root))
            .expect("dismiss");
        let panel = s.git_panel.get(&root).expect("panel");
        assert!(panel.confirm.is_none());
        assert!(panel.is_checked(Group::Ignored, "debug.log"));

        // Stage anyway.
        s.dispatch("git.stage", &with(&root, json!({"force": true})))
            .expect("force");
        let outcome = idle(&mut s, &root).outcome.expect("outcome");
        assert!(outcome.ok, "{}", outcome.text);
        settle(&mut s, &root, |st| {
            st.changes
                .iter()
                .any(|c| &*c.path == "debug.log" && c.staged.is_some())
        });
    }

    #[test]
    fn rules_read_as_pattern_file_and_line() {
        let root = Path::new("/r/repo");
        let rule = |source: Option<&str>| IgnoreRule {
            pattern: "*.log".to_string(),
            source: source.map(PathBuf::from),
            line: 2,
        };
        assert_eq!(
            rule_text(root, &rule(Some("/r/repo/.gitignore"))),
            "*.log  (.gitignore:2)"
        );
        assert_eq!(
            rule_text(root, &rule(Some("/r/repo/src/.gitignore"))),
            "*.log  (src/.gitignore:2)"
        );
        assert_eq!(
            rule_text(root, &rule(Some("/etc/ignore"))),
            "*.log  (/etc/ignore:2)"
        );
        assert_eq!(rule_text(root, &rule(None)), "*.log");
        if let Some(home) = crate::goto_cmds::home_dir() {
            let global = format!("{home}/.config/git/ignore");
            assert_eq!(
                rule_text(root, &rule(Some(&global))),
                "*.log  (~/.config/git/ignore:2)"
            );
        }
    }

    #[test]
    fn gits_refusal_of_ignored_paths_is_recognised() {
        let stderr = "The following paths are ignored by one of your .gitignore files:\n.claude/settings.local.json\ndir/x.log\nhint: Use -f if you really want to add them.\nhint: Disable this message with \"git config set advice.addIgnoredFile false\"\n";
        assert_eq!(
            refused_as_ignored(stderr),
            [".claude/settings.local.json", "dir/x.log"]
        );
        assert!(refused_as_ignored("fatal: pathspec 'x' did not match any files").is_empty());
        // Hostile lines are not taken as paths.
        let hostile =
            "The following paths are ignored by one of your .gitignore files:\n../escape\n";
        assert!(refused_as_ignored(hostile).is_empty());
    }

    #[test]
    fn commit_needs_staged_files_a_message_and_a_finished_merge() {
        let t = repo();
        let d = t.path();
        std::fs::write(d.join("a.txt"), "two\n").expect("write");
        let (mut s, root) = session_in(d);
        settle(&mut s, &root, |st| !st.changes.is_empty());
        assert_eq!(
            s.git_commit_block(&root).as_deref(),
            Some("Stage some changes first")
        );
        s.dispatch("git.stage", &with(&root, json!({"paths": ["a.txt"]})))
            .expect("stage");
        idle(&mut s, &root);
        settle(&mut s, &root, |st| {
            st.changes.iter().any(|c| c.staged.is_some())
        });
        s.poll();
        assert_eq!(
            s.git_commit_block(&root).as_deref(),
            Some("Write a commit message")
        );
        let err = s.dispatch("git.commit", &with(&root, json!({"message": "  "})));
        assert!(err.is_err(), "an empty message never starts git");

        s.dispatch(
            "git.commit",
            &with(&root, json!({"message": "Change a\n\nwhy"})),
        )
        .expect("commit");
        let panel = idle(&mut s, &root);
        assert!(panel.outcome.expect("outcome").ok);
        assert!(
            panel.message.is_empty(),
            "a successful commit clears the message"
        );
        let head = fm_git::head_info(&root).expect("head").expect("commit");
        assert_eq!(head.message, "Change a\n\nwhy");
        assert!(
            s.console
                .entries()
                .any(|e| e.text.starts_with("Committed: Change a"))
        );
    }

    #[test]
    fn a_failing_hook_keeps_the_message_and_shows_what_it_said() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let t = repo();
            let d = t.path();
            let hook = d.join(".git/hooks/pre-commit");
            std::fs::write(&hook, "#!/bin/sh\necho 'lint failed' >&2\nexit 1\n").expect("hook");
            std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).expect("chmod");
            std::fs::write(d.join("a.txt"), "two\n").expect("write");
            let (mut s, root) = session_in(d);
            settle(&mut s, &root, |st| !st.changes.is_empty());
            s.dispatch("git.stage", &with(&root, json!({"paths": ["a.txt"]})))
                .expect("stage");
            idle(&mut s, &root);
            *s.git_panel.message_mut(&root) = "keep me".to_string();
            settle(&mut s, &root, |st| {
                st.changes.iter().any(|c| c.staged.is_some())
            });
            s.dispatch("git.commit", &repo_arg(&root)).expect("starts");
            let panel = idle(&mut s, &root);
            let outcome = panel.outcome.expect("outcome");
            assert!(
                !outcome.ok && outcome.text.contains("lint failed"),
                "{outcome:?}"
            );
            assert_eq!(panel.message, "keep me");
            assert_eq!(
                fm_git::head_info(&root).expect("head").expect("c").message,
                "init"
            );
        }
    }

    /// A slow hook streams its output live (Console and pane) and Cancel stops it, the
    /// hook's own child processes included, leaving the message and HEAD alone.
    #[test]
    fn a_slow_hook_streams_output_and_cancel_stops_it() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let t = repo();
            let d = t.path();
            let hook = d.join(".git/hooks/pre-commit");
            std::fs::write(
                &hook,
                "#!/bin/sh\necho 'checking 1 of 3'\nsleep 3\ntouch hook-finished\n",
            )
            .expect("hook");
            std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).expect("chmod");
            std::fs::write(d.join("a.txt"), "two\n").expect("write");
            let (mut s, root) = session_in(d);
            settle(&mut s, &root, |st| !st.changes.is_empty());
            s.dispatch("git.stage", &with(&root, json!({"paths": ["a.txt"]})))
                .expect("stage");
            idle(&mut s, &root);
            settle(&mut s, &root, |st| {
                st.changes.iter().any(|c| c.staged.is_some())
            });
            *s.git_panel.message_mut(&root) = "keep me".to_string();
            assert!(!s.command_enabled("git.cancel"), "nothing to cancel yet");
            s.dispatch("git.commit", &repo_arg(&root)).expect("starts");
            let line = wait_for(&mut s, |s| s.git_panel.get(&root)?.live_line());
            assert_eq!(line, "checking 1 of 3");
            assert!(
                s.git_panel
                    .get(&root)
                    .is_some_and(|p| p.busy_since.is_some())
            );
            assert!(s.command_enabled("git.cancel"));
            let asked = Instant::now();
            s.dispatch("git.cancel", &repo_arg(&root)).expect("cancel");
            assert!(s.git_panel.get(&root).is_some_and(|p| p.cancelling));
            let panel = idle(&mut s, &root);
            assert!(asked.elapsed() < Duration::from_secs(2), "cancel was slow");
            let outcome = panel.outcome.expect("outcome");
            assert!(
                !outcome.ok && outcome.text.contains("Cancelled"),
                "{outcome:?}"
            );
            assert_eq!(panel.message, "keep me");
            assert!(
                s.console
                    .entries()
                    .any(|e| e.text.contains("checking 1 of 3"))
            );
            std::thread::sleep(Duration::from_millis(3500));
            assert!(!d.join("hook-finished").exists(), "the hook kept running");
            assert_eq!(
                fm_git::head_info(&root).expect("head").expect("c").message,
                "init"
            );
            let after = s.git_panel.get(&root).expect("panel");
            assert!(after.live_line().is_none() && !after.cancelling);
        }
    }

    #[test]
    fn push_never_forces_and_a_missing_upstream_needs_confirmation() {
        let t = repo();
        let d = t.path();
        let remote = tempfile::tempdir().expect("remote");
        git(remote.path(), &["init", "-q", "--bare", "-b", "main"]);
        git(
            d,
            &["remote", "add", "origin", &remote.path().to_string_lossy()],
        );
        let (mut s, root) = session_in(d);
        settle(&mut s, &root, |st| st.branch.is_some());

        s.dispatch("git.push", &repo_arg(&root)).expect("starts");
        let panel = idle(&mut s, &root);
        assert_eq!(
            panel.confirm,
            Some(Confirm::Upstream {
                remote: "origin".into(),
                branch: "main".into()
            })
        );
        assert!(
            !remote.path().join("refs/heads/main").exists(),
            "nothing was pushed"
        );

        s.dispatch("git.push", &with(&root, json!({"set_upstream": true})))
            .expect("starts");
        let panel = idle(&mut s, &root);
        assert!(panel.outcome.expect("outcome").ok);
        assert!(panel.confirm.is_none());

        // Someone else pushes first: ours is rejected, not forced.
        let other = tempfile::tempdir().expect("other");
        git(
            other.path(),
            &["clone", "-q", &remote.path().to_string_lossy(), "."],
        );
        std::fs::write(other.path().join("c.txt"), "c").expect("write");
        git(other.path(), &["add", "."]);
        git(other.path(), &["commit", "-q", "-m", "theirs"]);
        git(other.path(), &["push", "-q"]);
        std::fs::write(d.join("a.txt"), "two\n").expect("write");
        git(d, &["commit", "-q", "-am", "ours"]);
        s.dispatch("git.push", &repo_arg(&root)).expect("starts");
        let panel = idle(&mut s, &root);
        let outcome = panel.outcome.expect("outcome");
        assert!(
            !outcome.ok && outcome.text.contains("rejected"),
            "{outcome:?}"
        );
        let theirs = Command::new("git")
            .arg("--git-dir")
            .arg(remote.path())
            .args(["log", "-1", "--format=%s", "main"])
            .output()
            .expect("log");
        assert_eq!(
            String::from_utf8_lossy(&theirs.stdout).trim(),
            "theirs",
            "{}",
            String::from_utf8_lossy(&theirs.stderr)
        );
    }

    #[test]
    fn commit_and_push_reports_both_halves() {
        let t = repo();
        let d = t.path();
        let remote = tempfile::tempdir().expect("remote");
        git(remote.path(), &["init", "-q", "--bare", "-b", "main"]);
        git(
            d,
            &["remote", "add", "origin", &remote.path().to_string_lossy()],
        );
        git(d, &["push", "-q", "-u", "origin", "main"]);
        std::fs::write(d.join("a.txt"), "two\n").expect("write");
        let (mut s, root) = session_in(d);
        settle(&mut s, &root, |st| !st.changes.is_empty());
        s.dispatch("git.stage", &with(&root, json!({"paths": ["a.txt"]})))
            .expect("stage");
        idle(&mut s, &root);
        settle(&mut s, &root, |st| {
            st.changes.iter().any(|c| c.staged.is_some())
        });
        s.dispatch("git.commit_push", &with(&root, json!({"message": "Both"})))
            .expect("start");
        let panel = idle(&mut s, &root);
        let outcome = panel.outcome.expect("outcome");
        assert!(outcome.ok && outcome.text.contains("pushed"), "{outcome:?}");
        let pushed = fm_git::head_info(&root).expect("head").expect("c");
        assert!(pushed.pushed);
    }

    #[test]
    fn amend_prefills_the_message_and_unchecking_takes_it_back() {
        let t = repo();
        let (mut s, root) = session_in(t.path());
        settle(&mut s, &root, |st| st.branch.is_some());
        s.dispatch("git.amend", &with(&root, json!({"on": true})))
            .expect("amend");
        let panel = idle(&mut s, &root);
        assert_eq!(panel.message, "init");
        assert!(s.git_panel.get(&root).is_some_and(|p| p.amend));
        s.dispatch("git.amend", &with(&root, json!({"on": false})))
            .expect("amend off");
        assert!(
            s.git_panel
                .get(&root)
                .is_some_and(|p| p.message.is_empty() && !p.amend)
        );
    }

    #[test]
    fn an_editor_showing_a_rolled_back_file_reloads_it() {
        let t = repo();
        let d = t.path();
        std::fs::create_dir_all(d.join("sub")).expect("dir");
        std::fs::write(d.join("sub/c.txt"), "committed\n").expect("write");
        git(d, &["add", "."]);
        git(d, &["commit", "-q", "-m", "sub"]);
        std::fs::write(d.join("sub/c.txt"), "edited in the editor\n").expect("write");
        let (mut s, root) = session_in(d);
        settle(&mut s, &root, |st| st.changes.len() == 1);
        let file = VfsUri::parse(&root.join("sub/c.txt").to_string_lossy()).expect("uri");
        s.dispatch("editor.open", &json!({"uri": file.as_str()}))
            .expect("open");
        let pane = s.layout.focused();
        wait_for(&mut s, |s| {
            s.editor(pane)
                .filter(|d| d.buffer.to_text() == "edited in the editor\n")
                .map(|_| ())
        });
        s.dispatch(
            "git.rollback",
            &with(&root, json!({"paths": ["sub/c.txt"], "confirm": true})),
        )
        .expect("rollback");
        idle(&mut s, &root);
        assert_eq!(
            std::fs::read_to_string(d.join("sub/c.txt")).expect("read"),
            "committed\n"
        );
        wait_for(&mut s, |s| {
            s.editor(pane)
                .filter(|d| d.buffer.to_text() == "committed\n")
                .map(|_| ())
        });
    }

    #[test]
    fn rollback_asks_first_restores_tracked_files_and_trashes_new_ones() {
        let t = repo();
        let d = t.path();
        std::fs::write(d.join("a.txt"), "changed\n").expect("write");
        std::fs::write(d.join("new.txt"), "n\n").expect("write");
        std::fs::write(d.join("staged.txt"), "s\n").expect("write");
        git(d, &["add", "staged.txt"]);
        let (mut s, root) = session_in(d);
        settle(&mut s, &root, |st| st.changes.len() == 3);
        s.dispatch(
            "git.rollback",
            &with(&root, json!({"paths": ["a.txt", "new.txt", "staged.txt"]})),
        )
        .expect("asks");
        assert!(matches!(
            s.git_panel.get(&root).and_then(|p| p.confirm.clone()),
            Some(Confirm::Rollback(_))
        ));
        assert_eq!(
            std::fs::read_to_string(d.join("a.txt")).expect("read"),
            "changed\n"
        );

        // Only a confirmed rollback discards anything; trashing needs a desktop trash, so
        // a headless machine may report the files it could not trash.
        s.dispatch(
            "git.rollback",
            &with(&root, json!({"paths": ["a.txt"], "confirm": true})),
        )
        .expect("rollback");
        idle(&mut s, &root);
        assert_eq!(
            std::fs::read_to_string(d.join("a.txt")).expect("read"),
            "one\n"
        );
    }

    /// `LICENSE` committed, then moved to `docs/LICENSE` outside git.
    fn moved_licence() -> tempfile::TempDir {
        let t = repo();
        let d = t.path();
        std::fs::write(d.join("LICENSE"), "Permission is granted.\n".repeat(20)).expect("write");
        git(d, &["add", "LICENSE"]);
        git(d, &["commit", "-q", "-m", "licence"]);
        std::fs::create_dir(d.join("docs")).expect("mkdir");
        std::fs::rename(d.join("LICENSE"), d.join("docs/LICENSE")).expect("move");
        t
    }

    fn is_move(st: &RepoStatus) -> bool {
        st.changes.iter().any(|c| {
            &*c.path == "docs/LICENSE"
                && c.unstaged == Some(Mark::Renamed)
                && c.from.as_deref() == Some("LICENSE")
        })
    }

    #[test]
    fn a_move_is_one_row_and_staging_it_records_a_rename() {
        let t = moved_licence();
        let d = t.path();
        let (mut s, root) = session_in(d);
        let st = settle(&mut s, &root, is_move);
        s.poll();
        let panel = s.git_panel.get(&root).expect("panel");
        assert_eq!(panel.group(Group::Changes).len(), 1, "{:?}", st.changes);
        assert!(panel.group(Group::Unversioned).is_empty());

        s.dispatch(
            "git.check",
            &with(
                &root,
                json!({"group": "changes", "paths": ["docs/LICENSE"], "on": true}),
            ),
        )
        .expect("check");
        s.dispatch("git.stage", &repo_arg(&root)).expect("stage");
        assert!(idle(&mut s, &root).outcome.expect("outcome").ok);
        let out = Command::new("git")
            .args(["status", "--porcelain"])
            .current_dir(d)
            .output()
            .expect("git status");
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            "R  LICENSE -> docs/LICENSE\n"
        );
        settle(&mut s, &root, |st| {
            st.changes.iter().any(|c| {
                &*c.path == "docs/LICENSE"
                    && c.staged == Some(Mark::Renamed)
                    && c.unstaged.is_none()
            })
        });
    }

    #[test]
    fn rolling_back_a_move_restores_the_old_path_and_trashes_the_new_one() {
        let change = |path: &str, staged, unstaged, from: Option<&str>| Change {
            path: path.into(),
            staged,
            unstaged,
            from: from.map(Into::into),
            folder: false,
        };
        let mut status = RepoStatus::default();
        status.changes = vec![
            change("docs/LICENSE", None, Some(Mark::Renamed), Some("LICENSE")),
            change("lib/new.rs", None, Some(Mark::Renamed), Some("new.rs")),
            change("new.rs", Some(Mark::Added), None, None),
        ];
        let paths = vec!["docs/LICENSE".to_string(), "lib/new.rs".to_string()];
        let plan = Plan::of(&status, &paths).expect("plan");
        assert_eq!(plan.untracked, paths, "the new files go to the trash");
        assert_eq!(plan.tracked, vec!["LICENSE".to_string()], "back from HEAD");
        assert_eq!(
            plan.from_index,
            vec!["new.rs".to_string()],
            "never committed: back from the index"
        );
        assert!(plan.added.is_empty());
        assert_eq!(plan.listed, 2);
    }

    #[test]
    fn the_diff_of_a_move_compares_with_its_old_path() {
        use fm_layout::{Axis, DiffSide};
        let t = moved_licence();
        let (mut s, root) = session_in(t.path());
        settle(&mut s, &root, is_move);
        let files = s.layout.focused();
        let content = s.layout.split(files, Axis::Horizontal, 0.5).expect("split");
        s.layout.state_mut(content).expect("pane").kind = PaneKind::Content;
        s.layout.focus_pane(files).expect("focus");
        s.dispatch("git.panel.show", &Params::Null).expect("show");
        s.dispatch(
            "git.select",
            &with(&root, json!({"group": "changes", "path": "docs/LICENSE"})),
        )
        .expect("select");
        let diff = wait_for(&mut s, |s| {
            s.pane_diff(content)
                .filter(|d| d.git_staged == Some(false))
                .cloned()
        });
        // Nothing is staged, so the old side is the last commit, labelled HEAD.
        assert!(
            matches!(&diff.state.left, DiffSide::Rev { rel, rev, .. } if rel == "LICENSE" && rev == "HEAD"),
            "{:?}",
            diff.state.left
        );
        assert!(matches!(diff.state.right, DiffSide::File(_)));
    }

    #[test]
    fn rollback_refuses_paths_that_are_not_changes() {
        let t = repo();
        let (mut s, root) = session_in(t.path());
        settle(&mut s, &root, |st| st.branch.is_some());
        let err = s.dispatch(
            "git.rollback",
            &with(&root, json!({"paths": ["b.txt"], "confirm": true})),
        );
        assert!(err.is_err());
        assert!(
            s.dispatch(
                "git.rollback",
                &with(&root, json!({"paths": ["../x"], "confirm": true}))
            )
            .is_err()
        );
    }

    #[test]
    fn an_unfinished_merge_blocks_commit_with_its_name() {
        let t = repo();
        let d = t.path();
        git(d, &["checkout", "-q", "-b", "side"]);
        std::fs::write(d.join("a.txt"), "side\n").expect("write");
        git(d, &["commit", "-q", "-am", "side"]);
        git(d, &["checkout", "-q", "main"]);
        std::fs::write(d.join("a.txt"), "main\n").expect("write");
        git(d, &["commit", "-q", "-am", "main"]);
        let merged = Command::new("git")
            .args(["merge", "side"])
            .current_dir(d)
            .output()
            .expect("merge");
        assert!(!merged.status.success());
        let (mut s, root) = session_in(d);
        settle(&mut s, &root, |st| st.state != RepoState::Clean);
        *s.git_panel.message_mut(&root) = "x".to_string();
        assert_eq!(
            s.git_commit_block(&root).as_deref(),
            Some("Cannot commit: merge in progress")
        );
        assert!(s.dispatch("git.commit", &repo_arg(&root)).is_err());
    }

    /// Tracked files in folders, all edited, one renamed, one new: the filter's test bed.
    fn filter_repo() -> tempfile::TempDir {
        let t = repo();
        let d = t.path();
        for (path, text) in [
            ("crates/ui/src/kit.rs", "fn a() {}\n"),
            ("src/Lib.RS", "fn b() {}\n"),
            ("docs/manual.md", "# Manual\n"),
            ("README.md", "# Readme\n"),
            ("old_name.txt", "Permission is granted.\n"),
        ] {
            let file = d.join(path);
            if let Some(dir) = file.parent() {
                std::fs::create_dir_all(dir).expect("mkdir");
            }
            std::fs::write(&file, text.repeat(20)).expect("write");
        }
        git(d, &["add", "."]);
        git(d, &["commit", "-q", "-m", "tree"]);
        for path in [
            "crates/ui/src/kit.rs",
            "src/Lib.RS",
            "docs/manual.md",
            "README.md",
        ] {
            std::fs::write(d.join(path), "changed\n").expect("edit");
        }
        std::fs::create_dir_all(d.join("moved")).expect("mkdir");
        std::fs::rename(d.join("old_name.txt"), d.join("moved/new.txt")).expect("move");
        std::fs::write(d.join("notes.txt"), "new\n").expect("write");
        t
    }

    fn filter_ready(st: &RepoStatus) -> bool {
        st.changes.len() >= 6 && st.changes.iter().any(|c| &*c.path == "moved/new.txt")
    }

    /// The paths a filter leaves in a group.
    fn shown(s: &mut Session, root: &Path, filter: &str, group: Group) -> Vec<String> {
        let visible = s.git_panel_visible(root, Some(filter)).expect("filtered");
        let status = s.git_panel_status(root).expect("status");
        let entries = group.entries(&status);
        visible
            .get(group.index())
            .map_or(&[][..], Vec::as_slice)
            .iter()
            .filter_map(|i| entries.get(*i as usize).map(|c| c.path.to_string()))
            .collect()
    }

    #[test]
    fn the_quick_filter_matches_whole_paths_and_old_names() {
        let t = filter_repo();
        let (mut s, root) = session_in(t.path());
        settle(&mut s, &root, filter_ready);
        let changes = |s: &mut Session, f: &str| shown(s, &root, f, Group::Changes);
        // A folder name in the middle of the path matches; plain text ignores case.
        assert_eq!(changes(&mut s, "ui"), ["crates/ui/src/kit.rs"]);
        assert_eq!(changes(&mut s, "LIB.rs"), ["src/Lib.RS"]);
        // `*` crosses folders: every Rust file, anywhere.
        assert_eq!(
            changes(&mut s, "*.rs"),
            ["crates/ui/src/kit.rs", "src/Lib.RS"]
        );
        assert_eq!(changes(&mut s, "docs/*"), ["docs/manual.md"]);
        assert_eq!(changes(&mut s, "readme.m?"), ["README.md"]);
        assert_eq!(changes(&mut s, "src/[l]ib.rs"), ["src/Lib.RS"]);
        assert_eq!(
            changes(&mut s, "*.md; *kit*"),
            ["README.md", "crates/ui/src/kit.rs", "docs/manual.md"]
        );
        // A move matches on the path it came from too.
        assert_eq!(changes(&mut s, "old_name"), ["moved/new.txt"]);
        assert_eq!(
            shown(&mut s, &root, "notes", Group::Unversioned),
            ["notes.txt"]
        );
        assert!(shown(&mut s, &root, "notes", Group::Changes).is_empty());
        // No filter: every row shows (no filtered view at all).
        assert!(s.git_panel_visible(&root, None).is_none());
        assert!(s.git_panel_visible(&root, Some("  ")).is_none());
        // An unusable filter shows nothing rather than everything.
        let long = "x".repeat(crate::glob::MAX_PATTERN_LEN + 1);
        let visible = s.git_panel_visible(&root, Some(&long)).expect("filtered");
        assert!(visible.iter().all(Vec::is_empty));
        // Hostile patterns stay literal and bounded.
        for hostile in [
            "[",
            "]]][[[",
            "*?*?*?*?*?*?*?*?*?*?*?*?*?*?*?*?a",
            "\u{202e}",
            ";;;",
        ] {
            let _ = s.git_panel_visible(&root, Some(hostile));
        }
    }

    fn focused_git_pane(s: &mut Session) -> PaneId {
        s.dispatch("git.panel.show", &Params::Null).expect("show");
        let git = s
            .layout
            .panes()
            .into_iter()
            .find(|id| {
                s.layout
                    .state(*id)
                    .is_some_and(|st| st.kind == PaneKind::Git)
            })
            .expect("a Git pane");
        s.layout.focus_pane(git).expect("focus");
        wait_for(s, |s| {
            matches!(s.git_panel_target(git), Target::Repo(_)).then_some(())
        });
        git
    }

    #[test]
    fn filtering_a_git_pane_keeps_checks_and_leaves_files_panes_alone() {
        let t = filter_repo();
        let (mut s, root) = session_in(t.path());
        settle(&mut s, &root, filter_ready);
        let files = s.layout.focused();
        let git = focused_git_pane(&mut s);
        s.dispatch(
            "git.check",
            &with(
                &root,
                json!({"group": "changes", "paths": ["README.md", "src/Lib.RS"], "on": true}),
            ),
        )
        .expect("check");
        s.dispatch("view.filter", &json!({"text": "*.rs"}))
            .expect("filter");
        assert_eq!(s.git_pane_filter(git), Some("*.rs"));
        let listing = s.layout.state(files).expect("files").listing.clone();
        assert!(listing.filter.is_none(), "the Files pane is not filtered");
        let visible = s
            .git_panel_visible(&root, s.git_pane_filter(git).map(str::to_owned).as_deref())
            .expect("filtered");
        let status = s.git_panel_status(&root).expect("status");
        let panel = s.git_panel.get(&root).expect("panel");
        assert_eq!(panel.checked.len(), 2, "filtering never unchecks");
        assert_eq!(
            panel.checked_hidden(&status, &visible),
            1,
            "README.md is hidden"
        );
        // Opening the bar without text keeps the text and asks for focus.
        s.dispatch("view.filter", &json!({})).expect("open");
        let state = s.layout.state(git).expect("git").git.clone();
        assert_eq!(state.filter.as_deref(), Some("*.rs"));
        assert!(state.filter_focus);
        assert!(s.command_enabled("view.filter.clear"));
        s.dispatch("view.filter.clear", &json!({})).expect("clear");
        assert_eq!(s.git_pane_filter(git), None);
        assert!(!s.command_enabled("view.filter.clear"));
        assert_eq!(s.git_panel.get(&root).expect("panel").checked.len(), 2);
        // Malformed params fail without changing anything, in a Git pane too.
        let long = "x".repeat(crate::glob::MAX_PATTERN_LEN + 1);
        for bad in [
            json!({"text": 5}),
            json!({"focus": "yes"}),
            json!({"text": long}),
            json!([1]),
            json!("*.rs"),
        ] {
            assert!(s.dispatch("view.filter", &bad).is_err(), "{bad}");
            assert_eq!(s.git_pane_filter(git), None, "{bad}");
        }
    }

    #[test]
    fn a_git_pane_filter_clears_in_another_repository() {
        let first = filter_repo();
        let second = repo();
        let (mut s, root) = session_in(first.path());
        settle(&mut s, &root, filter_ready);
        let files = s.layout.focused();
        let git = focused_git_pane(&mut s);
        s.dispatch("view.filter", &json!({"text": "ui"}))
            .expect("filter");
        // Status refreshes keep it.
        s.git.mark_dirty(&root);
        s.poll();
        let _ = s.git_panel_target(git);
        assert_eq!(s.git_pane_filter(git), Some("ui"));
        // The Files pane it follows moves to another repository: the filter goes.
        let uri = VfsUri::parse(&second.path().to_string_lossy()).expect("uri");
        if let Some(state) = s.layout.state_mut(files) {
            state.navigate(uri);
        }
        s.layout.focus_pane(files).expect("focus files");
        wait_for(&mut s, |s| match s.git_panel_target(git) {
            Target::Repo(r) if r != root => Some(()),
            _ => None,
        });
        assert_eq!(s.git_pane_filter(git), None);
        assert!(s.layout.state(git).expect("git").git.filter_repo.is_none());
    }
}
