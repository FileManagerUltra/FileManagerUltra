//! Git access: reads on top of pure-Rust `gix`, writes through the user's `git`.
//!
//! Everything outside [`exec`] is read-only and needs no git binary, no hooks and no
//! network: user/system config is ignored and no external program is spawned, except the
//! user's global ignore file (a list of patterns), so status agrees with the user's `git` on
//! what is ignored (see [`global_excludes_file`]). [`exec`]
//! is the one place that runs `git` (staging, commit, push) with a fixed environment.
//! Everything is bounded (entry count, blob size, output size, runtime) because
//! repositories are untrusted input.

pub mod branch;
pub mod diff;
pub mod exec;
pub mod patch;
pub mod refs;

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use gix::bstr::ByteSlice;
use gix::dir::walk::EmissionMode;
use gix::status::UntrackedFiles;

/// Maximum changed entries kept per repository.
pub const MAX_ENTRIES: usize = 200_000;
/// Maximum ignored entries listed per repository (an ignored folder counts once).
pub const MAX_IGNORED: usize = 10_000;
/// Maximum bytes of a single blob that is loaded (photos included).
pub const MAX_BLOB: usize = 64 * 1024 * 1024;
/// Maximum bytes of one side of a text diff; larger text is refused, binaries are not diffed.
pub const MAX_TEXT_DIFF: usize = 32 * 1024 * 1024;
/// Maximum parent levels walked looking for a repository.
const MAX_DEPTH: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitError(pub String);

impl std::fmt::Display for GitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for GitError {}

fn err(e: impl std::fmt::Display) -> GitError {
    GitError(e.to_string())
}

/// Status of one path; ordered by display priority (higher wins on merge).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Mark {
    Ignored,
    Untracked,
    Added,
    Renamed,
    Modified,
    Removed,
    Conflicted,
}

impl Mark {
    pub fn letter(self) -> char {
        match self {
            Mark::Ignored => '!',
            Mark::Untracked => '?',
            Mark::Added => 'A',
            Mark::Renamed => 'R',
            Mark::Modified => 'M',
            Mark::Removed => 'D',
            Mark::Conflicted => 'U',
        }
    }
}

/// One changed path with its index and worktree state, as `git status` reports it: a file
/// that was staged and edited again has both. Paths are `/`-separated, relative to the root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub path: Box<str>,
    /// HEAD versus the index (added, modified, deleted, renamed).
    pub staged: Option<Mark>,
    /// Index versus the worktree (modified, deleted, untracked, conflicted).
    pub unstaged: Option<Mark>,
    /// The path a rename came from: a staged rename, or a file moved in the worktree
    /// (then `unstaged` is [`Mark::Renamed`] and the old path has no entry of its own).
    pub from: Option<Box<str>>,
    /// An untracked folder, listed as one entry instead of every file in it.
    pub folder: bool,
}

/// An operation that leaves the repository half done; committing then is wrong.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum RepoState {
    #[default]
    Clean,
    Merge,
    Rebase,
    CherryPick,
    Revert,
}

impl RepoState {
    pub fn label(self) -> Option<&'static str> {
        match self {
            Self::Clean => None,
            Self::Merge => Some("merge in progress"),
            Self::Rebase => Some("rebase in progress"),
            Self::CherryPick => Some("cherry-pick in progress"),
            Self::Revert => Some("revert in progress"),
        }
    }
}

/// The ignore rule that matched a path: the pattern as written, where it comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IgnoreRule {
    pub pattern: String,
    /// The file the pattern is in (`None` if it was not read from a file).
    pub source: Option<PathBuf>,
    /// Its line in that file, counted from 1.
    pub line: usize,
}

/// Changed entries of one repository. Paths are `/`-separated, relative to the root.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct RepoStatus {
    pub root: PathBuf,
    pub branch: Option<String>,
    /// Every changed path (ignored ones excluded), sorted by path.
    pub changes: Vec<Change>,
    pub state: RepoState,
    /// HEAD points at a branch with no commit yet.
    pub unborn: bool,
    own: HashMap<Box<str>, Mark>,
    dirs: HashMap<Box<str>, Mark>,
    /// Strongest non-ignored mark of anything in the repository (the root folder's own mark).
    top: Option<Mark>,
    /// The entry cap was hit; the map is partial.
    pub truncated: bool,
    /// Ignored paths (an ignored folder as one entry, `folder` set), sorted, at most
    /// [`MAX_IGNORED`]; `unstaged` is `Some(Mark::Ignored)`.
    pub ignored: Vec<Change>,
    /// More ignored paths exist than `ignored` lists.
    pub ignored_truncated: bool,
    rules: HashMap<Box<str>, IgnoreRule>,
}

impl RepoStatus {
    pub fn len(&self) -> usize {
        self.own.len()
    }

    /// Tracked or untracked paths that differ (ignored paths do not count).
    pub fn changed(&self) -> usize {
        self.own.values().filter(|m| **m != Mark::Ignored).count()
    }

    pub fn is_empty(&self) -> bool {
        self.own.is_empty()
    }

    /// The rule that ignores `rel`, one of the [`Self::ignored`] paths.
    pub fn ignore_rule(&self, rel: &str) -> Option<&IgnoreRule> {
        self.rules.get(rel)
    }

    /// The listed ignored entry that `rel` is, or lies inside.
    pub fn ignored_entry(&self, rel: &str) -> Option<&Change> {
        let rel = rel.trim_end_matches('/');
        let mut cur = rel;
        loop {
            if let Ok(i) = self.ignored.binary_search_by(|c| (*c.path).cmp(cur)) {
                return self.ignored.get(i).filter(|c| cur == rel || c.folder);
            }
            cur = cur.rsplit_once('/')?.0;
        }
    }

    fn insert(&mut self, rel: &str, mark: Mark) {
        let rel = rel.trim_end_matches('/');
        if rel.is_empty() {
            return;
        }
        if !self.own.contains_key(rel) && self.own.len() >= MAX_ENTRIES {
            self.truncated = true;
            return;
        }
        let slot = self.own.entry(rel.into()).or_insert(mark);
        if mark > *slot {
            *slot = mark;
        }
        if mark == Mark::Ignored {
            return;
        }
        self.top = self.top.max(Some(mark));
        let mut cur = rel;
        while let Some((parent, _)) = cur.rsplit_once('/') {
            cur = parent;
            let d = self.dirs.entry(parent.into()).or_insert(mark);
            if mark > *d {
                *d = mark;
            }
        }
    }

    /// Mark of a file or folder given a root-relative `/` path.
    /// Folders report the strongest mark of their contents.
    pub fn mark(&self, rel: &str) -> Option<Mark> {
        let own = self.own.get(rel).copied();
        let sub = self.dirs.get(rel).copied();
        match (own, sub) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (None, None) => self.inherited(rel),
            (a, b) => a.or(b),
        }
    }

    /// Entries below a collapsed untracked/ignored folder inherit its mark.
    fn inherited(&self, rel: &str) -> Option<Mark> {
        let mut cur = rel;
        while let Some((parent, _)) = cur.rsplit_once('/') {
            cur = parent;
            if let Some(m) = self.own.get(parent)
                && matches!(m, Mark::Untracked | Mark::Ignored)
            {
                return Some(*m);
            }
        }
        None
    }

    /// Mark for an absolute path inside this repository.
    pub fn mark_abs(&self, path: &Path) -> Option<Mark> {
        let rel = rel_string(path.strip_prefix(&self.root).ok()?)?;
        if rel.is_empty() {
            return self.top;
        }
        self.mark(&rel)
    }
}

fn rel_string(rel: &Path) -> Option<String> {
    let mut out = String::new();
    for c in rel.components() {
        if !out.is_empty() {
            out.push('/');
        }
        out.push_str(c.as_os_str().to_str()?);
    }
    Some(out)
}

/// Find the repository work-tree root containing `dir` (walks parents, bounded).
/// Accepts both `.git` directories and `.git` files (worktrees, submodules).
pub fn discover(dir: &Path) -> Option<PathBuf> {
    let mut cur = Some(dir);
    for _ in 0..MAX_DEPTH {
        let d = cur?;
        if std::fs::symlink_metadata(d.join(".git")).is_ok() {
            return Some(d.to_path_buf());
        }
        cur = d.parent();
    }
    None
}

/// Repository root and root-relative `/` path of an absolute file path.
pub fn locate(file: &Path) -> Option<(PathBuf, String)> {
    let root = discover(file.parent()?)?;
    let rel = rel_string(file.strip_prefix(&root).ok()?)?;
    (!rel.is_empty()).then_some((root, rel))
}

/// Modification times of `index`, `HEAD` and the branch `HEAD` points at.
pub type Stamp = (
    std::time::SystemTime,
    std::time::SystemTime,
    Option<std::time::SystemTime>,
);

/// Cheap fingerprint of repository state. The branch ref is part of it: a commit whose
/// staged content needs no index rewrite only moves `refs/heads/<branch>` (or
/// `packed-refs`), and `HEAD` itself just names the branch.
pub fn fingerprint(root: &Path) -> Option<Stamp> {
    let git = resolve_git_dir(root)?;
    let m = |p: &Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    let index = m(&git.join("index"))?;
    let head = m(&git.join("HEAD"))?;
    Some((index, head, branch_ref_stamp(&git)))
}

/// Longest `HEAD` / `commondir` file read for the fingerprint.
const MAX_POINTER_BYTES: u64 = 4096;

/// Modification time of the ref a symbolic `HEAD` names, or of `packed-refs` when that
/// ref is packed; `None` for a detached `HEAD` (then `HEAD` itself changes) or a name
/// that is not a plain relative `refs/…` path (the repo is untrusted input).
fn branch_ref_stamp(git: &Path) -> Option<std::time::SystemTime> {
    let read_small = |p: &Path| -> Option<String> {
        use std::io::Read;
        let mut text = String::new();
        std::fs::File::open(p)
            .ok()?
            .take(MAX_POINTER_BYTES)
            .read_to_string(&mut text)
            .ok()?;
        Some(text)
    };
    let head = read_small(&git.join("HEAD"))?;
    let name = head.lines().next()?.strip_prefix("ref:")?.trim();
    let rel = Path::new(name);
    let plain = name.starts_with("refs/")
        && rel
            .components()
            .all(|c| matches!(c, std::path::Component::Normal(_)));
    if !plain {
        return None;
    }
    // Linked worktrees keep their branches in the main repository's git dir.
    let common = match read_small(&git.join("commondir")) {
        Some(text) => {
            let dir = Path::new(text.lines().next()?.trim());
            if dir.is_absolute() {
                dir.to_path_buf()
            } else {
                git.join(dir)
            }
        }
        None => git.to_path_buf(),
    };
    let m = |p: &Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    m(&common.join(rel)).or_else(|| m(&common.join("packed-refs")))
}

fn resolve_git_dir(root: &Path) -> Option<PathBuf> {
    let dot = root.join(".git");
    if dot.is_dir() {
        return Some(dot);
    }
    let text = std::fs::read_to_string(&dot).ok()?;
    let target = text.lines().next()?.strip_prefix("gitdir:")?.trim();
    let p = Path::new(target);
    Some(if p.is_absolute() {
        p.to_path_buf()
    } else {
        root.join(p)
    })
}

/// Open read-only. Repository-local `filter.*` drivers are removed from the in-memory
/// config: they are shell commands, and a cloned repo must never get to run one.
fn open(root: &Path) -> Result<gix::Repository, GitError> {
    open_with(root, &mut |name| gix::path::env::var(name))
}

/// [`open`] with `env` for the environment (tests point `HOME` elsewhere).
fn open_with(
    root: &Path,
    env: &mut dyn FnMut(&str) -> Option<std::ffi::OsString>,
) -> Result<gix::Repository, GitError> {
    let mut repo = gix::open_opts(root, gix::open::Options::isolated()).map_err(err)?;
    {
        let mut snapshot = repo.config_snapshot_mut();
        let drivers: Vec<_> = snapshot
            .sections_by_name("filter")
            .into_iter()
            .flatten()
            .filter_map(|section| section.header().subsection_name().map(ToOwned::to_owned))
            .collect();
        for name in drivers {
            while snapshot
                .remove_section("filter", Some(name.as_ref()))
                .is_some()
            {}
        }
    }
    default_autocrlf(&mut repo);
    global_excludes(&mut repo, env);
    Ok(repo)
}

/// The isolated open reads no user config, and gix then finds no global ignore file; the
/// user's `git` does read it. Point `core.excludesFile` at it unless the repository names one.
fn global_excludes(
    repo: &mut gix::Repository,
    env: &mut dyn FnMut(&str) -> Option<std::ffi::OsString>,
) {
    if repo.config_snapshot().string("core.excludesFile").is_some() {
        return;
    }
    let Some(path) = global_excludes_file(env) else {
        return;
    };
    let Some(path) = path.to_str() else {
        return;
    };
    let mut snapshot = repo.config_snapshot_mut();
    let _ = snapshot.set_raw_value("core.excludesFile", path);
}

/// The user's global ignore file as git finds it: `core.excludesFile` from the global config
/// (`$XDG_CONFIG_HOME/git/config`, then `~/.gitconfig`, which wins; `~/` expanded), else
/// `$XDG_CONFIG_HOME/git/ignore` or `~/.config/git/ignore`. Only that one key is read, and
/// only an absolute path is used. `env` reads environment variables (`HOME`, …).
pub fn global_excludes_file(
    env: &mut dyn FnMut(&str) -> Option<std::ffi::OsString>,
) -> Option<PathBuf> {
    let home = env("HOME").map(PathBuf::from);
    let configs = [
        gix::path::env::xdg_config("config", env),
        home.as_ref().map(|h| h.join(".gitconfig")),
    ];
    let mut configured = None;
    for path in configs.into_iter().flatten() {
        if !path.is_file() {
            continue;
        }
        if let Ok(file) = gix::config::File::from_path_no_includes(path, gix::config::Source::User)
            && let Some(value) = file.string("core.excludesFile")
            && let Ok(value) = value.to_str()
        {
            configured = Some(value.to_string());
        }
    }
    let Some(value) = configured else {
        return gix::path::env::xdg_config("ignore", env);
    };
    let path = match value.strip_prefix("~/") {
        Some(rest) => home?.join(rest),
        None if value == "~" => home?,
        None => PathBuf::from(value),
    };
    path.is_absolute().then_some(path)
}

/// Git for Windows sets `core.autocrlf=true` system-wide, which the isolated open ignores;
/// without it every CRLF checkout would look modified. Repo-local settings still win.
fn default_autocrlf(repo: &mut gix::Repository) {
    if !cfg!(windows) || repo.config_snapshot().string("core.autocrlf").is_some() {
        return;
    }
    let mut snapshot = repo.config_snapshot_mut();
    let _ = snapshot.set_raw_value("core.autocrlf", "true");
}

fn branch_of(repo: &gix::Repository) -> Option<String> {
    match repo.head_name() {
        Ok(Some(name)) => Some(name.shorten().to_string()),
        Ok(None) => repo
            .head_id()
            .ok()
            .map(|id| format!("({})", id.to_string().chars().take(7).collect::<String>())),
        Err(_) => None,
    }
}

/// Compute the status (changed entries only) of the repository at `root`.
pub fn status(root: &Path) -> Result<RepoStatus, GitError> {
    status_with(root, &mut |name| gix::path::env::var(name))
}

/// [`status`] with `env` for the environment.
fn status_with(
    root: &Path,
    env: &mut dyn FnMut(&str) -> Option<std::ffi::OsString>,
) -> Result<RepoStatus, GitError> {
    use gix::status::Item;
    use gix::status::index_worktree::Item as WtItem;
    use gix::status::index_worktree::iter::Summary;

    let repo = open_with(root, env)?;
    let mut out = RepoStatus {
        root: root.to_path_buf(),
        branch: branch_of(&repo),
        ..Default::default()
    };
    out.state = repo_state(root);
    out.unborn = repo.head_id().is_err();
    let normalise = eol_normalised(&repo);
    let mut budget = EOL_CHECKS;
    let mut changes: std::collections::BTreeMap<Box<str>, Change> =
        std::collections::BTreeMap::new();
    let mut ignored: std::collections::BTreeMap<Box<str>, Change> =
        std::collections::BTreeMap::new();
    let iter = repo
        .status(gix::progress::Discard)
        .map_err(err)?
        .untracked_files(UntrackedFiles::Files)
        // Pair a tracked file missing from disk with an untracked one of similar content:
        // a move made outside git shows as one rename. Git's tree defaults (renames only,
        // 50 % alike, at most 1000 candidate pairs) keep the search bounded.
        .index_worktree_rewrites(gix::diff::Rewrites::default())
        .dirwalk_options(|o| o.emit_ignored(Some(EmissionMode::Matching)))
        .into_iter(None)
        .map_err(err)?;
    for item in iter {
        let item = item.map_err(err)?;
        let Ok(path) = item.location().to_str() else {
            continue;
        };
        let mut side = Side::Unstaged;
        let mut from = None;
        let mut folder = false;
        let mut ignored_dir = false;
        let mark = match &item {
            Item::TreeIndex(change) => {
                side = Side::Staged;
                if let gix::diff::index::Change::Rewrite {
                    source_location, ..
                } = change
                {
                    from = source_location.to_str().ok().map(Box::<str>::from);
                }
                tree_mark(change)
            }
            Item::IndexWorktree(WtItem::DirectoryContents { entry, .. }) => match entry.status {
                gix::dir::entry::Status::Ignored(_) => {
                    ignored_dir = path.ends_with('/')
                        || entry.disk_kind == Some(gix::dir::entry::Kind::Directory);
                    Mark::Ignored
                }
                gix::dir::entry::Status::Untracked => {
                    folder = path.ends_with('/')
                        || entry.disk_kind == Some(gix::dir::entry::Kind::Directory);
                    Mark::Untracked
                }
                _ => continue,
            },
            Item::IndexWorktree(WtItem::Rewrite { source, copy, .. }) => {
                if *copy {
                    // Not requested; a copy leaves its source in place, so it is new.
                    Mark::Untracked
                } else {
                    from = source.rela_path().to_str().ok().map(Box::<str>::from);
                    Mark::Renamed
                }
            }
            Item::IndexWorktree(wt) => match wt.summary() {
                Some(Summary::Removed) => Mark::Removed,
                Some(Summary::Added | Summary::IntentToAdd) => Mark::Added,
                Some(Summary::Renamed | Summary::Copied) => Mark::Renamed,
                Some(Summary::Conflict) => Mark::Conflicted,
                Some(Summary::Modified)
                    if normalise && budget > 0 && {
                        budget -= 1;
                        same_modulo_eol(&repo, root, path)
                    } =>
                {
                    continue;
                }
                Some(_) => Mark::Modified,
                None => continue,
            },
        };
        out.insert(path, mark);
        if out.truncated {
            break;
        }
        if mark == Mark::Ignored {
            let key: Box<str> = path.trim_end_matches('/').into();
            if ignored.len() >= MAX_IGNORED {
                out.ignored_truncated = true;
            } else if !key.is_empty() {
                ignored.insert(
                    key.clone(),
                    Change {
                        path: key,
                        staged: None,
                        unstaged: Some(Mark::Ignored),
                        from: None,
                        folder: ignored_dir,
                    },
                );
            }
        } else {
            let key: Box<str> = path.trim_end_matches('/').into();
            let change = changes.entry(key.clone()).or_insert_with(|| Change {
                path: key,
                staged: None,
                unstaged: None,
                from: None,
                folder,
            });
            match side {
                Side::Staged => change.staged = change.staged.max(Some(mark)),
                Side::Unstaged => change.unstaged = change.unstaged.max(Some(mark)),
            }
            if from.is_some() {
                change.from = from;
            }
        }
    }
    out.changes = changes.into_values().collect();
    out.ignored = ignored.into_values().collect();
    out.rules = ignore_rules(&repo, &out.ignored);
    Ok(out)
}

/// The rule that ignores each of `ignored`, from the same ignore files the walk used.
fn ignore_rules(repo: &gix::Repository, ignored: &[Change]) -> HashMap<Box<str>, IgnoreRule> {
    use gix::index::entry::Mode;
    let mut rules = HashMap::new();
    if ignored.is_empty() {
        return rules;
    }
    let Ok(index) = repo.index_or_empty() else {
        return rules;
    };
    let source = gix::worktree::stack::state::ignore::Source::WorktreeThenIdMappingIfNotSkipped;
    let Ok(mut stack) = repo.excludes(&index, None, source) else {
        return rules;
    };
    for change in ignored {
        let mode = if change.folder { Mode::DIR } else { Mode::FILE };
        let Ok(platform) = stack.at_entry(change.path.as_bytes().as_bstr(), Some(mode)) else {
            continue;
        };
        if let Some(m) = platform.matching_exclude_pattern() {
            rules.insert(
                change.path.clone(),
                IgnoreRule {
                    pattern: m.pattern.to_string(),
                    source: m.source.map(Path::to_path_buf),
                    line: m.sequence_number,
                },
            );
        }
    }
    rules
}

#[derive(Clone, Copy)]
enum Side {
    Staged,
    Unstaged,
}

/// A merge, rebase, cherry-pick or revert that is not finished, from the marker files git
/// leaves in its directory.
fn repo_state(root: &Path) -> RepoState {
    let Some(git) = resolve_git_dir(root) else {
        return RepoState::Clean;
    };
    let has = |name: &str| std::fs::symlink_metadata(git.join(name)).is_ok();
    if has("rebase-merge") || has("rebase-apply") {
        RepoState::Rebase
    } else if has("MERGE_HEAD") {
        RepoState::Merge
    } else if has("CHERRY_PICK_HEAD") {
        RepoState::CherryPick
    } else if has("REVERT_HEAD") {
        RepoState::Revert
    } else {
        RepoState::Clean
    }
}

/// The last commit, for the Amend option.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeadInfo {
    /// Full message of HEAD (capped).
    pub message: String,
    /// Some remote-tracking branch points at HEAD: amending would rewrite published history.
    pub pushed: bool,
}

/// Longest commit message loaded for Amend.
const MAX_MESSAGE: usize = 64 * 1024;

/// HEAD's message and whether a remote-tracking branch already has it; `Ok(None)` before
/// the first commit.
pub fn head_info(root: &Path) -> Result<Option<HeadInfo>, GitError> {
    let repo = open(root)?;
    let Ok(commit) = repo.head_commit() else {
        return Ok(None);
    };
    let mut message = commit.message_raw_sloppy().to_str_lossy().into_owned();
    if message.len() > MAX_MESSAGE {
        let end = (0..=MAX_MESSAGE)
            .rev()
            .find(|i| message.is_char_boundary(*i))
            .unwrap_or(0);
        message.truncate(end);
    }
    let head = commit.id;
    let mut pushed = false;
    if let Ok(platform) = repo.references()
        && let Ok(remotes) = platform.remote_branches()
    {
        for mut reference in remotes.take(5_000).flatten() {
            if reference.peel_to_id().is_ok_and(|id| id.detach() == head) {
                pushed = true;
                break;
            }
        }
    }
    Ok(Some(HeadInfo {
        message: message.trim_end().to_string(),
        pushed,
    }))
}

/// Most files re-checked for line-ending-only differences per scan.
const EOL_CHECKS: usize = 1_000;

/// `core.autocrlf` is true/input: the worktree has CRLF where the index has LF.
fn eol_normalised(repo: &gix::Repository) -> bool {
    repo.config_snapshot()
        .string("core.autocrlf")
        .is_some_and(|v| matches!(v.to_string().as_str(), "true" | "input"))
}

/// Whether the worktree file equals its staged content once CRLF is folded to LF.
fn same_modulo_eol(repo: &gix::Repository, root: &Path, rel: &str) -> bool {
    fn fold(bytes: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(bytes.len());
        for (i, b) in bytes.iter().enumerate() {
            if !(*b == b'\r' && bytes.get(i + 1) == Some(&b'\n')) {
                out.push(*b);
            }
        }
        out
    }
    let Ok(meta) = std::fs::symlink_metadata(root.join(rel)) else {
        return false;
    };
    if !meta.is_file() || meta.len() > MAX_BLOB as u64 {
        return false;
    }
    let Ok(work) = std::fs::read(root.join(rel)) else {
        return false;
    };
    let Ok(id) = repo.rev_parse_single(format!(":{rel}").as_bytes().as_bstr()) else {
        return false;
    };
    let Ok(obj) = repo.find_object(id.detach()) else {
        return false;
    };
    obj.data.len() <= MAX_BLOB && fold(&work) == fold(&obj.data)
}

fn tree_mark(change: &gix::diff::index::Change) -> Mark {
    use gix::diff::index::Change;
    match change {
        Change::Addition { .. } => Mark::Added,
        Change::Deletion { .. } => Mark::Removed,
        Change::Modification { .. } => Mark::Modified,
        Change::Rewrite { .. } => Mark::Renamed,
    }
}

/// Where committed/staged content comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Rev {
    /// Committed content at any revision spec (`HEAD`, branch, tag, sha).
    Commit(String),
    /// Staged content.
    Index,
}

/// Content of a file at `rev`; `rel` is root-relative with `/` separators.
/// Returns `Ok(None)` when the file does not exist at that revision.
pub fn blob(root: &Path, rev: &Rev, rel: &str) -> Result<Option<Vec<u8>>, GitError> {
    if rel.contains('\0') || rel.starts_with('/') || rel.split('/').any(|c| c == "..") {
        return Err(GitError("invalid path".into()));
    }
    let spec = match rev {
        Rev::Commit(r) => {
            if r.is_empty() || r.len() > 256 || r.starts_with('-') || r.contains('\0') {
                return Err(GitError("invalid revision".into()));
            }
            format!("{r}:{rel}")
        }
        Rev::Index => format!(":{rel}"),
    };
    let repo = open(root)?;
    // An unborn HEAD (no commits yet) simply has no content.
    if let Rev::Commit(r) = rev
        && r != "HEAD"
        && repo.rev_parse_single(r.as_bytes().as_bstr()).is_err()
    {
        return Err(GitError(format!("unknown revision '{r}'")));
    }
    let Ok(id) = repo.rev_parse_single(spec.as_bytes().as_bstr()) else {
        return Ok(None);
    };
    let obj = repo.find_object(id.detach()).map_err(err)?;
    if obj.data.len() > MAX_BLOB {
        return Err(GitError(format!(
            "file larger than {} MiB",
            MAX_BLOB / 1024 / 1024
        )));
    }
    Ok(Some(obj.data.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;
    use std::process::Command;

    fn git(dir: &Path, args: &[&str]) {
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

    /// An environment with only `HOME` (and optionally `XDG_CONFIG_HOME`) set.
    fn env_of(home: &Path, xdg: Option<&Path>) -> impl FnMut(&str) -> Option<OsString> {
        let home = home.as_os_str().to_owned();
        let xdg = xdg.map(|x| x.as_os_str().to_owned());
        move |name| match name {
            "HOME" => Some(home.clone()),
            "XDG_CONFIG_HOME" => xdg.clone(),
            _ => None,
        }
    }

    #[test]
    fn the_global_ignore_file_is_found_like_git_finds_it() {
        let home = tempfile::tempdir().expect("home");
        let h = home.path();
        // Default: ~/.config/git/ignore (even before it exists, as git does).
        assert_eq!(
            global_excludes_file(&mut env_of(h, None)),
            Some(h.join(".config/git/ignore"))
        );
        let xdg = h.join("xdg");
        assert_eq!(
            global_excludes_file(&mut env_of(h, Some(&xdg))),
            Some(xdg.join("git/ignore"))
        );
        // Configured in the XDG config, then overridden by ~/.gitconfig; `~/` expanded.
        std::fs::create_dir_all(xdg.join("git")).expect("mkdir");
        std::fs::write(
            xdg.join("git/config"),
            "[core]\n\texcludesFile = ~/from-xdg\n",
        )
        .expect("w");
        assert_eq!(
            global_excludes_file(&mut env_of(h, Some(&xdg))),
            Some(h.join("from-xdg"))
        );
        std::fs::write(
            h.join(".gitconfig"),
            "[core]\n\texcludesfile = ~/from-home\n",
        )
        .expect("w");
        assert_eq!(
            global_excludes_file(&mut env_of(h, Some(&xdg))),
            Some(h.join("from-home"))
        );
        // A relative path is not used.
        std::fs::write(h.join(".gitconfig"), "[core]\n\texcludesFile = relative\n").expect("w");
        assert_eq!(global_excludes_file(&mut env_of(h, Some(&xdg))), None);
    }

    #[test]
    fn status_honours_the_global_ignore_file_and_names_the_rule() {
        let home = tempfile::tempdir().expect("home");
        let ignore = home.path().join(".config/git/ignore");
        std::fs::create_dir_all(ignore.parent().expect("parent")).expect("mkdir");
        std::fs::write(&ignore, "# mine\n**/.claude/settings.local.json\n").expect("w");
        let repo = tempfile::tempdir().expect("repo");
        let d = repo.path();
        git(d, &["init", "-q", "-b", "main"]);
        std::fs::create_dir_all(d.join(".claude")).expect("mkdir");
        std::fs::write(d.join(".claude/settings.local.json"), "{}").expect("w");
        std::fs::write(d.join("kept.txt"), "x").expect("w");

        let s = status_with(d, &mut env_of(home.path(), None)).expect("status");
        let path = ".claude/settings.local.json";
        assert_eq!(s.mark(path), Some(Mark::Ignored));
        assert!(s.changes.iter().all(|c| &*c.path != path), "not untracked");
        assert!(s.ignored.iter().any(|c| &*c.path == path));
        let rule = s.ignore_rule(path).expect("rule");
        assert_eq!(rule.pattern, "**/.claude/settings.local.json");
        assert_eq!(rule.source.as_deref(), Some(ignore.as_path()));
        assert_eq!(rule.line, 2);

        // Without that file (another home) it is just untracked again.
        let other = tempfile::tempdir().expect("other");
        let s = status_with(d, &mut env_of(other.path(), None)).expect("status");
        assert!(s.ignored.is_empty());
        assert!(s.changes.iter().any(|c| c.path.starts_with(".claude")));
    }
}
