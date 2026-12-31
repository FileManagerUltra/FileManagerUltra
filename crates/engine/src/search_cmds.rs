//! Find Files: a recursive name / content search below a folder.
//!
//! The walk runs on its own thread (job lanes are shared with directory reads), never
//! follows symlinks, skips hidden items unless asked, and is capped in results, depth and
//! bytes read per file. Results stream into a mutex the results window reads each frame.

use std::io::Read;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};

use std::time::{Duration, Instant};

use fm_content::dir::{is_linux_server_root, is_system_folder};
use fm_layout::{SortDir, SortSpec};
use fm_vfs::{Entry, EntryKind, FmError, Scheme, Vfs, VfsUri};

use crate::file_cmds::{focused_dir, object, parse_uri};
use crate::glob::{MAX_PATTERN_LEN, NameTest};
use crate::registry::CommandSpec;
use crate::search_preview::Preview;
use crate::session::{Session, is_hidden};

/// Most results kept; the search stops there.
pub const MAX_RESULTS: usize = 10_000;
/// Deepest folder level searched.
pub const MAX_DEPTH: usize = 64;
/// Files larger than this are not searched for content.
pub const MAX_CONTENT_BYTES: u64 = 64 * 1024 * 1024;
/// Matches counted in one file; it is not read further.
pub const MAX_COUNT: u32 = 1000;
/// Longest content needle.
pub const MAX_NEEDLE: usize = 1024;
const CHUNK: usize = 64 * 1024;

/// Recent searches kept in the preferences.
pub const MAX_HISTORY: usize = 20;
/// Longest folder kept in a remembered search.
const MAX_SAVED_ROOT: usize = 4096;

/// A remembered search: what the form held when it started.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SavedSearch {
    pub root: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub content: String,
    #[serde(default)]
    pub hidden: bool,
}

impl SavedSearch {
    /// Within the caps a search accepts, so a hand-edited file cannot smuggle more in.
    pub fn is_valid(&self) -> bool {
        self.root.len() <= MAX_SAVED_ROOT
            && VfsUri::parse(&self.root).is_ok()
            && self.name.len() <= MAX_PATTERN_LEN
            && self.content.len() <= MAX_NEEDLE
            && !(self.name.trim().is_empty() && self.content.is_empty())
    }

    /// One-line menu text: `"*.pdf" containing "invoice" in /home/alice`.
    pub fn label(&self) -> String {
        let clip = |text: &str| -> String {
            let text: String = text.chars().filter(|c| !c.is_control()).collect();
            if text.chars().count() > 60 {
                format!("{}…", text.chars().take(60).collect::<String>())
            } else {
                text
            }
        };
        let mut parts = Vec::new();
        if !self.name.trim().is_empty() {
            parts.push(format!("\"{}\"", clip(self.name.trim())));
        }
        if !self.content.is_empty() {
            parts.push(format!("containing \"{}\"", clip(&self.content)));
        }
        let place = VfsUri::parse(&self.root)
            .map(|uri| crate::item_cmds::display_path(&uri))
            .unwrap_or_default();
        format!("{} in {}", parts.join(" "), clip(&place))
    }
}

impl Session {
    /// Remembered searches that are still valid, newest first.
    pub fn recent_searches(&self) -> Vec<SavedSearch> {
        self.prefs
            .search_history
            .iter()
            .filter(|saved| saved.is_valid())
            .take(MAX_HISTORY)
            .cloned()
            .collect()
    }

    fn remember_search(&mut self, query: &SearchQuery) {
        let Some(root) = &query.root else {
            return;
        };
        let saved = SavedSearch {
            root: root.to_string(),
            name: query.name.trim().to_string(),
            content: query.content.clone(),
            hidden: query.hidden,
        };
        if !saved.is_valid() {
            return;
        }
        let history = &mut self.prefs.search_history;
        history.retain(|old| *old != saved);
        history.insert(0, saved);
        history.truncate(MAX_HISTORY);
    }
}

/// What to look for (also the form's last values).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SearchQuery {
    pub root: Option<VfsUri>,
    /// Substring, or a pattern with `* ? [..]` (empty: any name).
    pub name: String,
    /// Text the file must contain (empty: no content test). Case-insensitive ASCII.
    pub content: String,
    pub hidden: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SearchStatus {
    pub found: usize,
    pub dirs: u64,
    pub files: u64,
    pub running: bool,
    /// Stopped at [`MAX_RESULTS`] (or by the user).
    pub truncated: bool,
    pub stopped: bool,
    /// Folder being scanned.
    pub current: String,
    pub error: Option<String>,
}

/// How often a file has the text searched for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Hits {
    pub count: u32,
    /// Not counted to the end of the file.
    pub more: bool,
}

impl std::fmt::Display for Hits {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}{}", self.count, if self.more { "+" } else { "" })
    }
}

#[derive(Debug)]
struct Found {
    entry: Entry,
    /// Set in a search for text.
    hits: Option<Hits>,
}

#[derive(Debug, Default)]
struct Shared {
    results: Vec<Found>,
    status: SearchStatus,
}

#[derive(Debug)]
struct Run {
    shared: Arc<Mutex<Shared>>,
    cancel: Arc<AtomicBool>,
}

impl Drop for Run {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

/// The Find Files window: the form and the current run.
#[derive(Debug)]
pub struct Search {
    pub query: SearchQuery,
    /// Hidden from view while the search goes on; the Activity panel shows it.
    pub minimized: bool,
    /// Column the results are sorted by; `None` keeps the order they were found in.
    pub sort: Option<SortSpec>,
    /// Sorted by the number of matches instead.
    pub by_matches: Option<SortDir>,
    /// The file view below the results of a search for text.
    pub preview: Preview,
    /// Name filter over the results, as in the Files pane (`*.rs; read*`); empty shows all.
    pub filter: String,
    run: Option<Run>,
    /// Counts runs, so a new search rebuilds the view even at the same result count.
    runs: u64,
    /// Indexes into the results, in the order the window lists them.
    view: Vec<u32>,
    view_key: Option<ViewKey>,
    view_at: Option<Instant>,
}

/// What the view was built from.
#[derive(Clone, Debug, PartialEq, Eq)]
struct ViewKey {
    run: u64,
    len: usize,
    sort: Option<SortSpec>,
    by_matches: Option<SortDir>,
    filter: String,
}

/// While a sorted search is still finding things, it is re-sorted at most this often.
const RESORT_EVERY: Duration = Duration::from_millis(300);

fn lock(m: &Mutex<Shared>) -> std::sync::MutexGuard<'_, Shared> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl Search {
    pub fn status(&self) -> SearchStatus {
        self.run
            .as_ref()
            .map(|r| lock(&r.shared).status.clone())
            .unwrap_or_default()
    }

    pub(crate) fn new() -> Self {
        Self {
            query: SearchQuery::default(),
            minimized: false,
            sort: None,
            by_matches: None,
            preview: Preview::default(),
            filter: String::new(),
            run: None,
            runs: 0,
            view: Vec::new(),
            view_key: None,
            view_at: None,
        }
    }

    /// How many results the window lists: all found, or those the filter lets through.
    pub fn shown(&self) -> usize {
        self.view.len()
    }

    /// Clone of the `i`th result as listed (sorted and filtered); the window asks only for
    /// the rows it shows.
    pub fn result(&self, i: usize) -> Option<Entry> {
        self.row(i).map(|(entry, _)| entry)
    }

    /// [`Self::result`] with how often it has the text searched for.
    pub fn row(&self, i: usize) -> Option<(Entry, Option<Hits>)> {
        let ix = *self.view.get(i)? as usize;
        self.run.as_ref().and_then(|r| {
            lock(&r.shared)
                .results
                .get(ix)
                .map(|f| (f.entry.clone(), f.hits))
        })
    }

    /// Whether the results are of a search for text inside files.
    pub fn for_text(&self) -> bool {
        self.run.is_some() && !self.query.content.is_empty()
    }

    /// Where the item at `uri` is in the list.
    pub fn position(&self, uri: &VfsUri) -> Option<usize> {
        let shared = lock(&self.run.as_ref()?.shared);
        self.view.iter().position(|ix| {
            shared
                .results
                .get(*ix as usize)
                .is_some_and(|f| f.entry.uri == *uri)
        })
    }

    /// The item at `uri` among everything found, listed or filtered out.
    pub(crate) fn found(&self, uri: &VfsUri) -> Option<Entry> {
        let shared = lock(&self.run.as_ref()?.shared);
        let found = shared.results.iter().find(|f| f.entry.uri == *uri)?;
        Some(found.entry.clone())
    }

    /// Whether the item at `uri` is a file or a folder, if it is among the listed results.
    pub fn listed(&self, uri: &VfsUri) -> Option<EntryKind> {
        let shared = lock(&self.run.as_ref()?.shared);
        self.view
            .iter()
            .filter_map(|ix| shared.results.get(*ix as usize))
            .find(|f| f.entry.uri == *uri)
            .map(|f| f.entry.kind.clone())
    }

    /// Changes with every search that starts.
    pub fn run_number(&self) -> u64 {
        self.runs
    }

    /// Brings the listed order up to date with the results, the sort and the filter.
    /// While a sorted search runs, new results are sorted in at most every
    /// [`RESORT_EVERY`]. Returns whether the list changed.
    pub fn refresh_view(&mut self, now: Instant) -> bool {
        let Some(run) = &self.run else {
            let changed = !self.view.is_empty();
            self.view.clear();
            self.view_key = None;
            return changed;
        };
        let shared = lock(&run.shared);
        let key = ViewKey {
            run: self.runs,
            len: shared.results.len(),
            sort: self.sort.clone(),
            by_matches: self.by_matches,
            filter: self.filter.clone(),
        };
        if self.view_key.as_ref() == Some(&key) {
            return false;
        }
        let only_grew = self.view_key.as_ref().is_some_and(|old| {
            old.run == key.run
                && old.sort == key.sort
                && old.by_matches == key.by_matches
                && old.filter == key.filter
        });
        if only_grew
            && (self.sort.is_some() || self.by_matches.is_some())
            && shared.status.running
            && self
                .view_at
                .is_some_and(|at| now.saturating_duration_since(at) < RESORT_EVERY)
        {
            return false;
        }
        // An unusable filter (too long) shows nothing rather than everything.
        let test = match self.filter.trim() {
            "" => None,
            text => Some(NameTest::parse(text)),
        };
        let results = &shared.results;
        let mut view: Vec<u32> = (0..results.len() as u32)
            .filter(|i| match &test {
                None => true,
                Some(Ok(test)) => results
                    .get(*i as usize)
                    .is_some_and(|f| test.matches(&f.entry.name)),
                Some(Err(_)) => false,
            })
            .collect();
        if let Some(sort) = &self.sort {
            view.sort_by(
                |a, b| match (results.get(*a as usize), results.get(*b as usize)) {
                    (Some(a), Some(b)) => sort.compare(&a.entry, &b.entry),
                    _ => std::cmp::Ordering::Equal,
                },
            );
        }
        if let Some(dir) = self.by_matches {
            let hits = |i: &u32| results.get(*i as usize).and_then(|f| f.hits);
            // Stable: files with as many matches stay in the order they were found.
            view.sort_by(|a, b| match dir {
                SortDir::Asc => hits(a).cmp(&hits(b)),
                SortDir::Desc => hits(b).cmp(&hits(a)),
            });
        }
        drop(shared);
        self.view = view;
        self.view_key = Some(key);
        self.view_at = Some(now);
        true
    }
}

/// Most threads a local search walks with.
const MAX_WALKERS: usize = 8;

/// Case-insensitive (ASCII) substring test over a stream, with SIMD search.
struct Needle {
    finder: memchr::memmem::Finder<'static>,
    len: usize,
}

impl Needle {
    fn new(text: &str) -> Option<Self> {
        let lower = text.to_ascii_lowercase().into_bytes();
        (!lower.is_empty()).then(|| Self {
            len: lower.len(),
            finder: memchr::memmem::Finder::new(&lower).into_owned(),
        })
    }

    /// How often `reader` has the needle, overlapping ones once; `None` without any. Binary
    /// files (a NUL in the first 8 KiB) never match, like grep, and at most
    /// [`MAX_CONTENT_BYTES`] are read and [`MAX_COUNT`] matches counted.
    fn count(&self, mut reader: impl Read, cancel: &AtomicBool) -> Option<Hits> {
        let mut buf = vec![0u8; CHUNK + self.len];
        let mut carry = 0usize;
        let mut total = 0u64;
        let mut count = 0u32;
        let found = |count: u32, more: bool| (count > 0).then_some(Hits { count, more });
        loop {
            if cancel.load(Ordering::Relaxed) || total > MAX_CONTENT_BYTES {
                return found(count, true);
            }
            let n = match reader.read(buf.get_mut(carry..)?) {
                Ok(0) => return found(count, false),
                Err(_) => return found(count, true),
                Ok(n) => n,
            };
            let first = total == 0;
            total += n as u64;
            let filled = carry + n;
            let hay = buf.get_mut(..filled)?;
            if first && hay.iter().take(8192).any(|b| *b == 0) {
                return None;
            }
            // Only the new bytes need lower-casing; the carried tail already is.
            if let Some(fresh) = hay.get_mut(carry..) {
                fresh.make_ascii_lowercase();
            }
            let mut end = 0;
            for at in self.finder.find_iter(hay) {
                if count == MAX_COUNT {
                    return found(count, true);
                }
                count += 1;
                end = at + self.len;
            }
            // What is counted is not looked at again.
            carry = (self.len - 1).min(filled - end);
            buf.copy_within(filled - carry..filled, 0);
        }
    }
}

fn count_in(vfs: &dyn Vfs, uri: &VfsUri, needle: &Needle, cancel: &AtomicBool) -> Option<Hits> {
    needle.count(vfs.open_read(uri).ok()?, cancel)
}

struct Walker<'a> {
    vfs: &'a dyn Vfs,
    name: Option<NameTest>,
    needle: Option<Needle>,
    hidden: bool,
    shared: &'a Mutex<Shared>,
    cancel: &'a AtomicBool,
}

impl Walker<'_> {
    fn run(&self, root: &VfsUri) {
        let mut stack = vec![(root.clone(), 0usize)];
        while let Some((dir, depth)) = stack.pop() {
            if self.cancel.load(Ordering::Relaxed) {
                lock(self.shared).status.stopped = true;
                return;
            }
            lock(self.shared).status.current = crate::item_cmds::display_path(&dir);
            let Ok(mut children) = self.vfs.read_dir(&dir) else {
                continue;
            };
            children.sort_by(|a, b| a.name.cmp(&b.name));
            let system_root = is_linux_server_root(&children);
            let mut found = Vec::new();
            let (mut files, mut dirs) = (0u64, 0u64);
            let first_pushed = stack.len();
            for child in children {
                // Checked per entry, not only per folder: after Stop, a large folder must
                // not still open every remaining file (slow on Windows with real-time
                // scanning and on network shares).
                if self.cancel.load(Ordering::Relaxed) {
                    break;
                }
                if !self.hidden && is_hidden(&child) {
                    continue;
                }
                let is_dir = child.kind == EntryKind::Dir;
                if is_dir {
                    dirs += 1;
                    let skipped =
                        is_pseudo_folder(&child.uri) || (system_root && is_system_folder(&child));
                    if depth + 1 < MAX_DEPTH && !skipped {
                        stack.push((child.uri.clone(), depth + 1));
                    }
                } else {
                    files += 1;
                }
                if self.name.as_ref().is_some_and(|t| !t.matches(&child.name)) {
                    continue;
                }
                let mut hits = None;
                if let Some(needle) = &self.needle {
                    if child.kind == EntryKind::File {
                        hits = count_in(self.vfs, &child.uri, needle, self.cancel);
                    }
                    if hits.is_none() {
                        continue;
                    }
                }
                found.push(Found { entry: child, hits });
            }
            // Popped from the end: reverse so sub-folders are searched in name order.
            if let Some(new) = stack.get_mut(first_pushed..) {
                new.reverse();
            }
            let mut shared = lock(self.shared);
            shared.status.files += files;
            shared.status.dirs += dirs;
            if self.cancel.load(Ordering::Relaxed) {
                // Stopped: the window already shows the final results.
                shared.status.stopped = true;
                return;
            }
            let room = MAX_RESULTS.saturating_sub(shared.results.len());
            if found.len() > room {
                found.truncate(room);
                shared.status.truncated = true;
            }
            shared.results.extend(found);
            shared.status.found = shared.results.len();
            if shared.status.truncated {
                return;
            }
        }
    }
}

/// Folders waiting to be searched by the local walkers.
struct Queue {
    dirs: Vec<(VfsUri, PathBuf, usize)>,
    busy: usize,
    done: bool,
}

/// Local-disk walk on several threads. Entry types come from the directory listing
/// itself (no `stat` per entry); only matching entries are stat'ed for size and date.
struct LocalWalk<'a> {
    vfs: &'a dyn Vfs,
    name: Option<NameTest>,
    needle: Option<Needle>,
    hidden: bool,
    shared: &'a Mutex<Shared>,
    cancel: &'a AtomicBool,
    queue: Mutex<Queue>,
    wake: Condvar,
}

fn lock_queue(m: &Mutex<Queue>) -> std::sync::MutexGuard<'_, Queue> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl LocalWalk<'_> {
    fn run(&self, root: &VfsUri) {
        let mut seed = Vec::new();
        if root.is_drive_list() {
            // Windows "This PC": every drive is a starting folder.
            for drive in self.vfs.read_dir(root).unwrap_or_default() {
                if let Some(path) = drive.uri.local_path() {
                    seed.push((drive.uri, path, 1));
                }
            }
        } else if let Some(path) = root.local_path() {
            seed.push((root.clone(), path, 0));
        }
        seed.reverse();
        lock_queue(&self.queue).dirs = seed;
        let workers = std::thread::available_parallelism()
            .map_or(2, std::num::NonZero::get)
            .clamp(1, MAX_WALKERS);
        std::thread::scope(|scope| {
            for _ in 0..workers {
                scope.spawn(|| self.worker());
            }
        });
    }

    fn worker(&self) {
        loop {
            let (uri, path, depth) = {
                let mut queue = lock_queue(&self.queue);
                loop {
                    if queue.done {
                        return;
                    }
                    if let Some(item) = queue.dirs.pop() {
                        queue.busy += 1;
                        break item;
                    }
                    if queue.busy == 0 {
                        queue.done = true;
                        self.wake.notify_all();
                        return;
                    }
                    queue = self
                        .wake
                        .wait(queue)
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                }
            };
            let (mut subdirs, stop) = self.dir(&uri, &path, depth);
            let mut queue = lock_queue(&self.queue);
            queue.busy -= 1;
            // Popped from the end: reversed so sub-folders are searched in name order.
            subdirs.reverse();
            queue.dirs.append(&mut subdirs);
            queue.done |= stop;
            self.wake.notify_all();
        }
    }

    /// Search one folder; returns its sub-folders and whether the whole walk must stop.
    fn dir(
        &self,
        uri: &VfsUri,
        path: &std::path::Path,
        depth: usize,
    ) -> (Vec<(VfsUri, PathBuf, usize)>, bool) {
        if self.cancel.load(Ordering::Relaxed) {
            lock(self.shared).status.stopped = true;
            return (Vec::new(), true);
        }
        let Ok(listing) = std::fs::read_dir(path) else {
            return (Vec::new(), false);
        };
        let mut children: Vec<_> = listing.filter_map(Result::ok).collect();
        children.sort_by_key(std::fs::DirEntry::file_name);
        let mut subdirs = Vec::new();
        let mut found = Vec::new();
        let (mut files, mut dirs) = (0u64, 0u64);
        for child in children {
            // Per entry, as in `Walker::run`: Stop must not wait for the rest of the folder.
            if self.cancel.load(Ordering::Relaxed) {
                break;
            }
            let Ok(kind) = child.file_type() else {
                continue;
            };
            let name = child.file_name().to_string_lossy().into_owned();
            if !self.hidden && (name.starts_with('.') || os_hidden(&child)) {
                continue;
            }
            if kind.is_dir() {
                dirs += 1;
                if depth + 1 < MAX_DEPTH
                    && let Ok(child_uri) = uri.join(&name)
                    && !is_pseudo_folder(&child_uri)
                {
                    subdirs.push((child_uri, child.path(), depth + 1));
                }
            } else {
                files += 1;
            }
            if self.name.as_ref().is_some_and(|t| !t.matches(&name)) {
                continue;
            }
            let mut hits = None;
            if let Some(needle) = &self.needle {
                if kind.is_file() {
                    hits = std::fs::File::open(child.path())
                        .ok()
                        .and_then(|file| needle.count(file, self.cancel));
                }
                if hits.is_none() {
                    continue;
                }
            }
            if let Ok(entry) = uri.join(&name).and_then(|u| self.vfs.stat(&u)) {
                found.push(Found { entry, hits });
            }
        }
        let mut shared = lock(self.shared);
        shared.status.files += files;
        shared.status.dirs += dirs;
        if self.cancel.load(Ordering::Relaxed) {
            // Stopped: the window already shows the final results.
            shared.status.stopped = true;
            return (Vec::new(), true);
        }
        shared.status.current = path.display().to_string();
        let room = MAX_RESULTS.saturating_sub(shared.results.len());
        if found.len() > room {
            found.truncate(room);
            shared.status.truncated = true;
        }
        shared.results.extend(found);
        shared.status.found = shared.results.len();
        (subdirs, shared.status.truncated)
    }
}

/// The OS hidden flag; dot-names are checked separately. Only Windows and macOS have one,
/// so only they pay for reading the entry's metadata.
fn os_hidden(child: &std::fs::DirEntry) -> bool {
    if cfg!(any(windows, target_os = "macos")) {
        child
            .metadata()
            .is_ok_and(|meta| fm_fs_local::os_hidden(&meta))
    } else {
        false
    }
}

/// Whether a folder has files to walk (Find Files, Properties sizes): local folders, SFTP
/// servers and SMB shares do. SFTP and SMB walk on a thread of their own, never a job lane,
/// so a hung server blocks only that walk. The Network and Servers folders and an SMB
/// server root list servers or shares, not files.
pub(crate) fn searchable(uri: &VfsUri) -> Result<(), FmError> {
    match uri.scheme() {
        Scheme::File | Scheme::Sftp | Scheme::Archive | Scheme::Mtp => Ok(()),
        Scheme::Smb if uri.share().is_some() => Ok(()),
        Scheme::Smb => Err(FmError::Unsupported("Open a share to search it")),
        Scheme::Network | Scheme::Servers => {
            Err(FmError::Unsupported("Open a share or server to search it"))
        }
    }
}

fn start(s: &mut Session, query: SearchQuery) -> Result<(), FmError> {
    let root = query
        .root
        .clone()
        .ok_or_else(|| FmError::InvalidParams("no folder to search".to_string()))?;
    searchable(&root)?;
    let vfs = s.backends.require(&root)?;
    let name = match query.name.trim() {
        "" => None,
        text => Some(NameTest::parse(text)?),
    };
    if query.content.len() > MAX_NEEDLE {
        return Err(FmError::InvalidParams(format!(
            "content text is limited to {MAX_NEEDLE} bytes"
        )));
    }
    if name.is_none() && query.content.is_empty() {
        return Err(FmError::InvalidParams(
            "enter a name or some text to look for".to_string(),
        ));
    }
    let needle = Needle::new(&query.content);
    let shared = Arc::new(Mutex::new(Shared::default()));
    lock(&shared).status.running = true;
    let cancel = Arc::new(AtomicBool::new(false));
    let (thread_shared, thread_cancel, hidden) = (shared.clone(), cancel.clone(), query.hidden);
    std::thread::Builder::new()
        .name("fm-search".into())
        .spawn(move || {
            if vfs.is_native_local() && root.scheme() == Scheme::File {
                LocalWalk {
                    vfs: vfs.as_ref(),
                    name,
                    needle,
                    hidden,
                    shared: &thread_shared,
                    cancel: &thread_cancel,
                    queue: Mutex::new(Queue {
                        dirs: Vec::new(),
                        busy: 0,
                        done: false,
                    }),
                    wake: Condvar::new(),
                }
                .run(&root);
            } else {
                Walker {
                    vfs: vfs.as_ref(),
                    name,
                    needle,
                    hidden,
                    shared: &thread_shared,
                    cancel: &thread_cancel,
                }
                .run(&root);
            }
            let mut shared = lock(&thread_shared);
            shared.status.running = false;
            shared.status.current.clear();
        })
        .map_err(FmError::Io)?;
    let search = s.search.get_or_insert_with(Search::new);
    search.query = query.clone();
    search.run = Some(Run { shared, cancel });
    // A new search keeps the column it is sorted by, but not the filter on the old results.
    search.runs += 1;
    search.filter.clear();
    search.preview = Preview::default();
    if query.content.is_empty() {
        search.by_matches = None;
    }
    search.refresh_view(Instant::now());
    s.remember_search(&query);
    Ok(())
}

fn text_param(
    map: Option<&crate::file_cmds::Obj>,
    key: &str,
    cap: usize,
) -> Result<String, FmError> {
    match map.and_then(|m| m.get(key)) {
        None => Ok(String::new()),
        Some(v) => {
            let t = v
                .as_str()
                .ok_or_else(|| FmError::InvalidParams(format!("{key} must be a string")))?;
            if t.len() > cap {
                return Err(FmError::InvalidParams(format!("{key} is too long")));
            }
            Ok(t.to_string())
        }
    }
}

/// `search.open` — show the Find Files window for a folder (default: the focused one).
pub fn open() -> CommandSpec {
    CommandSpec {
        id: "search.open",
        label: "Find Files…",
        menu: &["File", "Find Files…"],
        shortcut: Some("Ctrl+F"),
        params: "root?: uri",
        enabled: |s| focused_dir(s).is_some(),
        run: |s, params| {
            let map = object(params)?;
            let root = match map.and_then(|m| m.get("root")) {
                Some(v) => Some(parse_uri(v)?),
                None => focused_dir(s),
            };
            let search = s.search.get_or_insert_with(Search::new);
            if root.is_some() {
                search.query.root = root;
            }
            Ok(())
        },
    }
}

/// `search.open_everywhere` — Find Files over the whole computer: `/` on Linux and
/// macOS, every drive on Windows (system pseudo-folders are skipped by the walk).
pub fn open_everywhere() -> CommandSpec {
    CommandSpec {
        id: "search.open_everywhere",
        label: "Find Files Everywhere…",
        menu: &["File", "Find Files Everywhere…"],
        shortcut: Some("Ctrl+Shift+F"),
        params: "none",
        enabled: |_| true,
        run: |s, params| {
            object(params)?;
            let search = s.search.get_or_insert_with(Search::new);
            search.query.root = Some(VfsUri::root_file());
            Ok(())
        },
    }
}

/// Kernel and system pseudo-folders of this computer that a whole-disk search must not walk: they are
/// endless, mirror the disk again, or block on reads.
fn is_pseudo_folder(uri: &VfsUri) -> bool {
    if uri.scheme() != Scheme::File {
        return false;
    }
    let path = uri.path_str();
    let linux = ["/proc", "/sys", "/dev", "/run"];
    let macos = [
        "/System/Volumes",
        "/dev",
        "/private/var/vm",
        "/Volumes/Recovery",
    ];
    if cfg!(target_os = "macos") {
        macos.contains(&path)
    } else if cfg!(windows) {
        false
    } else {
        linux.contains(&path)
    }
}

/// `search.start` — search below `root` for names and/or content.
pub fn start_cmd() -> CommandSpec {
    CommandSpec {
        id: "search.start",
        label: "Search",
        menu: &["File", "Find Files…", "Search"],
        shortcut: None,
        params: "name|content: string (at least one), root?: path as shown or typed (absolute), hidden?: bool",
        enabled: |s| s.search.is_some() || focused_dir(s).is_some(),
        run: |s, params| {
            let map = object(params)?;
            let root = match map.and_then(|m| m.get("root")) {
                Some(v) => Some(
                    v.as_str()
                        .ok_or_else(|| FmError::InvalidParams("root must be a string".into()))
                        .and_then(|text| s.resolve_absolute(text))?,
                ),
                None => s
                    .search
                    .as_ref()
                    .and_then(|x| x.query.root.clone())
                    .or_else(|| focused_dir(s)),
            };
            let hidden = match map.and_then(|m| m.get("hidden")) {
                None => false,
                Some(v) => v
                    .as_bool()
                    .ok_or_else(|| FmError::InvalidParams("hidden must be a boolean".into()))?,
            };
            let query = SearchQuery {
                root,
                name: text_param(map, "name", MAX_PATTERN_LEN)?,
                content: text_param(map, "content", MAX_NEEDLE)?,
                hidden,
            };
            start(s, query)
        },
    }
}

/// `search.minimize` — keep the search running in the Activity panel, without its window.
pub fn minimize() -> CommandSpec {
    CommandSpec {
        id: "search.minimize",
        label: "Run Search in Background",
        menu: &["File", "Find Files…", "Minimize"],
        shortcut: None,
        params: "none",
        enabled: |s| s.search.as_ref().is_some_and(|x| !x.minimized),
        run: |s, params| {
            object(params)?;
            let search = s
                .search
                .as_mut()
                .ok_or_else(|| FmError::InvalidParams("no search is open".to_string()))?;
            search.minimized = true;
            Ok(())
        },
    }
}

/// `search.restore` — show the Find Files window of a minimised search again.
pub fn restore() -> CommandSpec {
    CommandSpec {
        id: "search.restore",
        label: "Show Search",
        menu: &["File", "Find Files…", "Show"],
        shortcut: None,
        params: "none",
        enabled: |s| s.search.as_ref().is_some_and(|x| x.minimized),
        run: |s, params| {
            object(params)?;
            let search = s
                .search
                .as_mut()
                .ok_or_else(|| FmError::InvalidParams("no search is open".to_string()))?;
            search.minimized = false;
            Ok(())
        },
    }
}

/// `search.history.run {index}` — run a remembered search again (newest is 0).
pub fn history_run() -> CommandSpec {
    CommandSpec {
        id: "search.history.run",
        label: "Run Recent Search",
        menu: &["File", "Find Files…", "Recent"],
        shortcut: None,
        params: "index: number (0 = newest)",
        enabled: |s| !s.recent_searches().is_empty(),
        run: |s, params| {
            let index = object(params)?
                .and_then(|m| m.get("index"))
                .and_then(serde_json::Value::as_u64)
                .and_then(|i| usize::try_from(i).ok())
                .ok_or_else(|| FmError::InvalidParams("index must be a number".to_string()))?;
            let saved = s
                .recent_searches()
                .into_iter()
                .nth(index)
                .ok_or_else(|| FmError::InvalidParams("no such recent search".to_string()))?;
            let query = SearchQuery {
                root: Some(VfsUri::parse(&saved.root)?),
                name: saved.name,
                content: saved.content,
                hidden: saved.hidden,
            };
            start(s, query)?;
            if let Some(search) = s.search.as_mut() {
                search.minimized = false;
            }
            Ok(())
        },
    }
}

/// `search.history.clear` — forget every remembered search.
pub fn history_clear() -> CommandSpec {
    CommandSpec {
        id: "search.history.clear",
        label: "Clear Recent Searches",
        menu: &["File", "Find Files…", "Clear recent"],
        shortcut: None,
        params: "none",
        enabled: |s| !s.prefs.search_history.is_empty(),
        run: |s, params| {
            object(params)?;
            s.prefs.search_history.clear();
            Ok(())
        },
    }
}

pub fn stop() -> CommandSpec {
    CommandSpec {
        id: "search.stop",
        label: "Stop Search",
        menu: &["File", "Find Files…", "Stop"],
        shortcut: None,
        params: "none",
        enabled: |s| s.search.as_ref().is_some_and(|x| x.status().running),
        run: |s, params| {
            object(params)?;
            if let Some(run) = s.search.as_ref().and_then(|x| x.run.as_ref()) {
                run.cancel.store(true, Ordering::Relaxed);
                // The window shows the search as stopped at once; the walker threads
                // finish the file they are reading in the background and add nothing more.
                let mut shared = lock(&run.shared);
                shared.status.running = false;
                shared.status.stopped = true;
                shared.status.current.clear();
            }
            Ok(())
        },
    }
}

pub fn close() -> CommandSpec {
    CommandSpec {
        id: "search.close",
        label: "Close Find Files",
        menu: &["File", "Find Files…", "Close"],
        shortcut: None,
        params: "none",
        enabled: |s| s.search.is_some(),
        run: |s, params| {
            object(params)?;
            s.search = None;
            Ok(())
        },
    }
}

/// `file.reveal` — show an item in a Files pane: open its folder and select it.
pub fn reveal() -> CommandSpec {
    CommandSpec {
        id: "file.reveal",
        label: "Show in Files",
        menu: &["File", "Show in Files"],
        shortcut: None,
        params: "uri: string",
        enabled: |_| true,
        run: |s, params| {
            let uri = object(params)?
                .and_then(|m| m.get("uri"))
                .ok_or_else(|| FmError::InvalidParams("uri is required".to_string()))
                .and_then(parse_uri)?;
            let parent = uri
                .parent()
                .ok_or_else(|| FmError::InvalidParams("a root has no folder".to_string()))?;
            let name = uri.file_name().unwrap_or_default().to_string();
            show_in_files(s, parent, Some(name))
        },
    }
}

/// Open `folder` in the Files pane focused last (with none, a new one split off the focused
/// pane), focus it, bring the folder into view in its tree and, with `select`, select and
/// scroll to that item.
pub(crate) fn show_in_files(
    s: &mut Session,
    folder: VfsUri,
    select: Option<String>,
) -> Result<(), FmError> {
    s.backends.require(&folder)?;
    let pane = match s.reveal_pane(&folder) {
        Some(pane) => pane,
        None => {
            // Only terminals, previews or media here: open a fresh Files pane beside the
            // focused one instead of failing.
            let pane = s
                .layout
                .split(s.layout.focused(), fm_layout::Axis::Horizontal, 0.5)?;
            if let Some(state) = s.layout.state_mut(pane) {
                *state = fm_layout::PaneState::new_rooted(folder.clone(), folder.root());
            }
            pane
        }
    };
    s.layout.focus_pane(pane)?;
    if let Some(state) = s.layout.state_mut(pane) {
        if state.location != folder {
            state.navigate(folder.clone());
        } else if select.is_some() {
            // The quick filter could hide the item; navigating clears it as well.
            state.listing.filter = None;
        }
        state.tree.active = false;
        // Also when the pane is there already: its tree may be scrolled elsewhere.
        state.reveal_location_via(&crate::archive_cmds::tree_parent);
        state.listing.reveal = select;
    }
    s.note_visit(&folder);
    s.ensure_read(folder)?;
    Ok(())
}

pub fn specs() -> Vec<CommandSpec> {
    vec![
        open(),
        open_everywhere(),
        start_cmd(),
        minimize(),
        restore(),
        history_run(),
        history_clear(),
        stop(),
        close(),
        reveal(),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::Params;
    use serde_json::json;

    /// Run one walker over `root` and return the sorted result paths.
    fn walk(root: &VfsUri, name: &str, content: &str, hidden: bool, local: bool) -> Vec<String> {
        let vfs = fm_fs_local::LocalFs::default();
        let shared = Mutex::new(Shared::default());
        let cancel = AtomicBool::new(false);
        let name = (!name.is_empty()).then(|| NameTest::parse(name).expect("pattern"));
        let needle = Needle::new(content);
        if local {
            LocalWalk {
                vfs: &vfs,
                name,
                needle,
                hidden,
                shared: &shared,
                cancel: &cancel,
                queue: Mutex::new(Queue {
                    dirs: Vec::new(),
                    busy: 0,
                    done: false,
                }),
                wake: Condvar::new(),
            }
            .run(root);
        } else {
            Walker {
                vfs: &vfs,
                name,
                needle,
                hidden,
                shared: &shared,
                cancel: &cancel,
            }
            .run(root);
        }
        let mut paths: Vec<String> = lock(&shared)
            .results
            .iter()
            .map(|e| e.entry.uri.to_string())
            .collect();
        paths.sort();
        paths
    }

    /// Reads at most `step` bytes at a time.
    struct Slow<'a>(&'a [u8], usize);

    impl Read for Slow<'_> {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let n = self.1.min(buf.len()).min(self.0.len());
            let (now, later) = self.0.split_at(n);
            buf[..n].copy_from_slice(now);
            self.0 = later;
            Ok(n)
        }
    }

    #[test]
    fn matches_are_counted_the_same_however_the_file_is_read() {
        let go = AtomicBool::new(false);
        let count = |text: &str, body: &[u8], step: usize| {
            Needle::new(text)
                .expect("needle")
                .count(Slow(body, step), &go)
                .map(|h| h.to_string())
        };
        for step in [1, 2, 3, 7, CHUNK] {
            for (text, body, want) in [
                ("aa", "aaaaa", Some("2")),
                ("aba", "ababababa", Some("2")),
                ("ab", "xAB abX aB", Some("3")),
                ("abc", "ababcabcab", Some("2")),
                ("q", "abc", None),
            ] {
                let got = count(text, body.as_bytes(), step);
                assert_eq!(got.as_deref(), want, "{text} in {body} by {step}");
            }
        }
        // Across the end of a chunk, and past the most that is counted.
        let long = "x".repeat(CHUNK - 1) + "abcabc";
        assert_eq!(count("abc", long.as_bytes(), CHUNK).as_deref(), Some("2"));
        let many = "ab".repeat(1000);
        assert_eq!(count("ab", many.as_bytes(), 5).as_deref(), Some("1000"));
        let more = many + "ab";
        assert_eq!(count("ab", more.as_bytes(), 5).as_deref(), Some("1000+"));
        assert_eq!(count("ab", b"ab\0ab", CHUNK), None, "binary");
        // Stopped before anything was read.
        go.store(true, Ordering::Relaxed);
        assert_eq!(count("ab", b"ab", CHUNK), None);
    }

    #[test]
    fn a_very_large_file_is_counted_as_far_as_it_is_read() {
        let body = std::io::repeat(b'x');
        let start: &[u8] = b"needle ";
        let hits = Needle::new("needle")
            .expect("needle")
            .count(start.chain(body), &AtomicBool::new(false));
        assert_eq!(
            hits,
            Some(Hits {
                count: 1,
                more: true
            })
        );
    }

    #[test]
    fn the_fast_local_walk_finds_exactly_what_the_backend_walk_finds() {
        let tmp = tempfile::tempdir().expect("tmp");
        let t = tmp.path();
        for dir in ["a/b/c", "a/.hidden/d", "e", "f g/ü"] {
            std::fs::create_dir_all(t.join(dir)).expect("dirs");
        }
        for (path, body) in [
            ("a/one.txt", &b"needle here"[..]),
            ("a/b/two.TXT", b"NeEdLe"),
            ("a/b/c/bin.txt", b"\0\0needle"),
            ("a/.hidden/d/three.txt", b"needle"),
            ("e/.dot.txt", b"needle"),
            ("f g/ü/four.txt", b"no match"),
            ("e/other.log", b"needle"),
        ] {
            std::fs::write(t.join(path), body).expect("write");
        }
        // A needle split across the chunk boundary.
        let mut big = vec![b'x'; CHUNK - 2];
        big.extend_from_slice(b"NEEDLE");
        std::fs::write(t.join("e/big.txt"), &big).expect("big");
        #[cfg(unix)]
        std::os::unix::fs::symlink(t, t.join("a/b/loop")).expect("symlink loop");
        let root = VfsUri::parse(t.to_str().expect("utf8")).expect("uri");
        for (name, content, hidden) in [
            ("*.txt", "", false),
            ("*.txt", "", true),
            ("", "needle", false),
            ("*.txt", "needle", true),
            ("ü", "", false),
            ("loop", "", false),
        ] {
            let fast = walk(&root, name, content, hidden, true);
            let slow = walk(&root, name, content, hidden, false);
            assert_eq!(fast, slow, "{name:?} {content:?} hidden={hidden}");
        }
        assert_eq!(walk(&root, "", "needle", false, true).len(), 4);
    }

    #[test]
    fn stop_during_a_content_search_skips_the_rest_of_the_folder() {
        use std::sync::atomic::AtomicUsize;
        let mem = fm_testkit::MemFs::new();
        mem.mkdirs_str("/big").expect("dir");
        for i in 0..100 {
            mem.put_str(&format!("/big/f{i:03}.txt"), b"nothing to find here")
                .expect("file");
        }
        let vfs = fm_testkit::FaultFs::new(mem);
        let cancel = Arc::new(AtomicBool::new(false));
        let reads = Arc::new(AtomicUsize::new(0));
        {
            let (cancel, reads) = (cancel.clone(), reads.clone());
            // The user presses Stop while the first file is being read.
            vfs.faults().read_hook = Some(Arc::new(move || {
                reads.fetch_add(1, Ordering::Relaxed);
                cancel.store(true, Ordering::Relaxed);
            }));
        }
        let shared = Mutex::new(Shared::default());
        Walker {
            vfs: &vfs,
            name: None,
            needle: Needle::new("needle"),
            hidden: false,
            shared: &shared,
            cancel: &cancel,
        }
        .run(&VfsUri::parse("/big").expect("uri"));
        let shared = lock(&shared);
        assert!(shared.status.stopped);
        assert_eq!(reads.load(Ordering::Relaxed), 1, "one read, then stop");
        assert!(
            shared.status.files < 5,
            "the remaining files were not visited: {}",
            shared.status.files
        );
    }

    #[test]
    fn a_cancelled_fast_walk_stops() {
        let tmp = tempfile::tempdir().expect("tmp");
        for i in 0..50 {
            std::fs::create_dir_all(tmp.path().join(format!("d{i}/x"))).expect("dir");
        }
        let root = VfsUri::parse(tmp.path().to_str().expect("utf8")).expect("uri");
        let vfs = fm_fs_local::LocalFs::default();
        let shared = Mutex::new(Shared::default());
        let cancel = AtomicBool::new(true);
        LocalWalk {
            vfs: &vfs,
            name: Some(NameTest::parse("x").expect("pattern")),
            needle: None,
            hidden: false,
            shared: &shared,
            cancel: &cancel,
            queue: Mutex::new(Queue {
                dirs: Vec::new(),
                busy: 0,
                done: false,
            }),
            wake: Condvar::new(),
        }
        .run(&root);
        let shared = lock(&shared);
        assert!(shared.status.stopped);
        assert!(shared.results.is_empty());
    }

    #[test]
    fn searches_are_remembered_newest_first_without_duplicates_and_capped() {
        let tmp = tempfile::tempdir().expect("tmp");
        std::fs::write(tmp.path().join("a.pdf"), b"x").expect("w");
        let root = tmp.path().to_str().expect("utf8").to_string();
        let mut s = Session::new().expect("session");
        for i in 0..25 {
            s.dispatch(
                "search.start",
                &json!({"root": root, "name": format!("n{i}")}),
            )
            .expect("start");
            finish(&s);
        }
        let recent = s.recent_searches();
        assert_eq!(recent.len(), MAX_HISTORY);
        assert_eq!(recent[0].name, "n24");
        // Running an older one again moves it to the front instead of duplicating it.
        s.dispatch("search.start", &json!({"root": root, "name": "n10"}))
            .expect("again");
        finish(&s);
        let recent = s.recent_searches();
        assert_eq!(recent.len(), MAX_HISTORY);
        assert_eq!(recent[0].name, "n10");
        assert_eq!(recent.iter().filter(|r| r.name == "n10").count(), 1);
        // Survives a save and load.
        let encoded = toml::to_string(&s.prefs).expect("serialize");
        let decoded: crate::prefs::Prefs = toml::from_str(&encoded).expect("deserialize");
        assert_eq!(decoded.search_history, s.prefs.search_history);
        // Run a remembered search: same query, window shown.
        s.dispatch("search.history.run", &json!({"index": 3}))
            .expect("run");
        let expected = recent[3].clone();
        let search = s.search.as_ref().expect("search");
        assert_eq!(search.query.name, expected.name);
        assert!(!search.minimized);
        finish(&s);
        s.dispatch("search.history.clear", &Params::Null)
            .expect("clear");
        assert!(s.recent_searches().is_empty());
        assert!(!s.command_enabled("search.history.run"));
    }

    #[test]
    fn hand_edited_history_entries_that_break_the_caps_are_ignored() {
        let mut s = Session::new().expect("session");
        let ok = SavedSearch {
            root: "/home".into(),
            name: "*.txt".into(),
            content: String::new(),
            hidden: false,
        };
        s.prefs.search_history = vec![
            SavedSearch {
                name: "x".repeat(MAX_PATTERN_LEN + 1),
                ..ok.clone()
            },
            SavedSearch {
                content: "y".repeat(MAX_NEEDLE + 1),
                ..ok.clone()
            },
            SavedSearch {
                root: "not a uri\0".into(),
                ..ok.clone()
            },
            SavedSearch {
                name: " ".into(),
                ..ok.clone()
            },
            ok.clone(),
        ];
        assert_eq!(s.recent_searches(), vec![ok.clone()]);
        let home = crate::item_cmds::display_path(&VfsUri::parse("/home").expect("uri"));
        assert!(ok.label().contains(&format!("\"*.txt\" in {home}")));
        for params in [
            json!({"index": 1}),
            json!({"index": -1}),
            json!({"index": "0"}),
            json!({}),
            json!(null),
        ] {
            assert!(
                s.dispatch("search.history.run", &params).is_err(),
                "{params}"
            );
        }
    }

    #[test]
    fn stop_shows_the_search_stopped_at_once_and_adds_nothing_after() {
        let tmp = tempfile::tempdir().expect("tmp");
        for i in 0..300 {
            std::fs::create_dir_all(tmp.path().join(format!("d{i}"))).expect("dir");
            std::fs::write(tmp.path().join(format!("d{i}/hit.txt")), b"needle").expect("w");
        }
        let root = tmp.path().to_str().expect("utf8").to_string();
        let mut s = Session::new().expect("session");
        s.dispatch(
            "search.start",
            &json!({"root": root, "name": "*.txt", "content": "needle"}),
        )
        .expect("start");
        s.dispatch("search.stop", &Params::Null).expect("stop");
        let status = s.search.as_ref().expect("search").status();
        assert!(!status.running, "not running right after Stop");
        assert!(status.stopped);
        assert!(!s.command_enabled("search.stop"));
        let found = status.found;
        std::thread::sleep(Duration::from_millis(300));
        let later = s.search.as_ref().expect("search").status();
        assert_eq!(later.found, found, "nothing is added after Stop");
        assert!(later.stopped && !later.running);
    }

    #[test]
    fn a_minimised_search_keeps_running_and_comes_back() {
        let tmp = tempfile::tempdir().expect("tmp");
        for i in 0..200 {
            std::fs::create_dir_all(tmp.path().join(format!("d{i}"))).expect("dir");
            std::fs::write(tmp.path().join(format!("d{i}/hit.txt")), b"x").expect("w");
        }
        let root = tmp.path().to_str().expect("utf8").to_string();
        let mut s = Session::new().expect("session");
        assert!(s.dispatch("search.minimize", &Params::Null).is_err());
        s.dispatch("search.start", &json!({"root": root, "name": "hit.txt"}))
            .expect("start");
        s.dispatch("search.minimize", &Params::Null)
            .expect("minimize");
        assert!(s.search.as_ref().expect("search").minimized);
        assert!(!s.command_enabled("search.minimize"));
        assert_eq!(finish(&s).found, 200, "minimising does not stop the search");
        s.dispatch("search.restore", &Params::Null)
            .expect("restore");
        assert!(!s.search.as_ref().expect("search").minimized);
        assert!(s.dispatch("search.restore", &json!([1])).is_err());
    }

    /// Capability `file-search`: `/proc` and the like of a Linux server are not walked; a NAS
    /// share with such a name is.
    #[test]
    fn a_search_from_the_top_of_a_server_skips_its_system_folders() {
        let search = |folders: &[&str], root: &str| {
            let fs = fm_testkit::MemFs::new().with_scheme(Scheme::Sftp);
            let at = |p: &str| VfsUri::parse(&format!("sftp://me@nas{p}")).expect("uri");
            for folder in folders {
                fs.mkdirs(&at(folder)).expect("dirs");
                fs.put_file(&at(&format!("{folder}/hit.txt")), b"x")
                    .expect("file");
            }
            let mut s = Session::new().expect("session");
            s.backends.register_at(at("/").authority(), Arc::new(fs));
            s.dispatch(
                "search.start",
                &json!({"name": "hit.txt", "root": at(root).to_string()}),
            )
            .expect("start");
            finish(&s).found
        };
        let linux = ["/proc", "/sys", "/dev", "/run", "/home", "/srv/dev"];
        assert_eq!(search(&linux, "/"), 2, "home and srv/dev");
        assert_eq!(search(&linux, "/proc"), 1, "chosen itself");
        assert_eq!(search(&["/dev", "/run", "/video"], "/"), 3, "shares");
    }

    #[test]
    fn everywhere_searches_the_whole_computer_without_pseudo_folders() {
        let mut s = Session::new().expect("session");
        s.dispatch("search.open_everywhere", &Params::Null)
            .expect("open");
        let root = s.search.as_ref().and_then(|x| x.query.root.clone());
        assert_eq!(root, Some(VfsUri::root_file()));
        assert!(s.dispatch("search.open_everywhere", &json!([1])).is_err());
        let pseudo = |p: &str| is_pseudo_folder(&VfsUri::parse(p).expect("uri"));
        if cfg!(target_os = "linux") {
            assert!(pseudo("/proc") && pseudo("/sys") && pseudo("/dev") && pseudo("/run"));
        }
        if cfg!(target_os = "macos") {
            assert!(pseudo("/System/Volumes") && pseudo("/dev"));
        }
        assert!(!pseudo("/home") && !pseudo("/proc/x") && !pseudo("/procs"));
    }

    fn finish(s: &Session) -> SearchStatus {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let st = s.search.as_ref().expect("search").status();
            if !st.running {
                return st;
            }
            assert!(Instant::now() < deadline, "search never finished");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn names(s: &Session) -> Vec<String> {
        // In the order found: the window's sorted, filtered view is tested on its own.
        let search = s.search.as_ref().expect("search");
        search.run.as_ref().map_or_else(Vec::new, |r| {
            lock(&r.shared)
                .results
                .iter()
                .map(|e| e.entry.name.clone())
                .collect()
        })
    }

    /// A session with an in-memory SMB server `nas` holding share `media`.
    fn smb_session() -> (Session, VfsUri) {
        let share = VfsUri::parse("smb://nas/media").expect("uri");
        let fs = fm_testkit::MemFs::new().with_scheme(Scheme::Smb);
        let at = |rel: &str| {
            rel.split('/')
                .try_fold(share.clone(), |uri, name| uri.join(name))
                .expect("uri")
        };
        fs.mkdirs(&at("Movies/2024")).expect("dirs");
        fs.put_file(&at("Movies/2024/trip.mkv"), b"video")
            .expect("file");
        fs.put_file(&at("Movies/notes.txt"), b"the NEEDLE is here")
            .expect("file");
        fs.put_file(&at("readme.txt"), b"nothing").expect("file");
        let mut s = Session::new().expect("session");
        s.backends.register_at(share.authority(), Arc::new(fs));
        (s, share)
    }

    #[test]
    fn an_smb_share_is_searched_by_name_and_content() {
        let (mut s, share) = smb_session();
        s.dispatch(
            "search.start",
            &json!({"root": share.as_str(), "name": "*.mkv"}),
        )
        .expect("start");
        assert_eq!(names_after(&s), ["trip.mkv"]);
        s.dispatch(
            "search.start",
            &json!({"root": share.as_str(), "content": "needle"}),
        )
        .expect("start");
        assert_eq!(names_after(&s), ["notes.txt"]);
        s.dispatch("search.close", &Params::Null).expect("close");
    }

    #[test]
    fn places_without_files_are_refused_with_what_to_open() {
        let (mut s, _share) = smb_session();
        for (root, hint) in [
            ("smb://nas/", "Open a share to search it"),
            ("network:///", "Open a share or server to search it"),
            ("servers:///", "Open a share or server to search it"),
        ] {
            let err = s
                .dispatch("search.start", &json!({"root": root, "name": "x"}))
                .expect_err(root);
            assert!(err.to_string().contains(hint), "{root}: {err}");
            assert!(
                !s.search.as_ref().is_some_and(|x| x.status().running),
                "{root}: no search runs"
            );
        }
    }

    #[test]
    fn finds_names_and_content_recursively_but_not_hidden_or_binary() {
        let tmp = tempfile::tempdir().expect("tmp");
        let t = tmp.path();
        std::fs::create_dir_all(t.join("a/b")).expect("dirs");
        std::fs::create_dir_all(t.join(".git")).expect("dirs");
        std::fs::write(t.join("notes.txt"), b"Hello World").expect("w");
        std::fs::write(t.join("a/b/deep.TXT"), b"...hello...").expect("w");
        std::fs::write(t.join(".git/config.txt"), b"hello").expect("w");
        std::fs::write(t.join("a/blob.bin"), b"\0\0hello").expect("w");
        // A needle split across the 64 KiB chunk boundary is still found.
        let mut big = vec![b'x'; CHUNK - 3];
        big.extend_from_slice(b"NEEDLE");
        std::fs::write(t.join("a/big.log"), &big).expect("w");
        let root = VfsUri::parse(t.to_str().expect("utf8")).expect("uri");
        let mut s = Session::new().expect("session");

        s.dispatch(
            "search.start",
            &json!({"root": root.as_str(), "name": "*.txt"}),
        )
        .expect("start");
        finish(&s);
        assert_eq!(names(&s), ["notes.txt", "deep.TXT"]);

        s.dispatch(
            "search.start",
            &json!({"root": root.as_str(), "content": "HELLO"}),
        )
        .expect("start");
        finish(&s);
        let mut found = names(&s);
        found.sort();
        assert_eq!(found, ["deep.TXT", "notes.txt"]);

        s.dispatch(
            "search.start",
            &json!({"root": root.as_str(), "content": "hello", "hidden": true}),
        )
        .expect("start");
        assert!(names_after(&s).contains(&"config.txt".to_string()));

        s.dispatch(
            "search.start",
            &json!({"root": root.as_str(), "content": "needle"}),
        )
        .expect("start");
        assert_eq!(names_after(&s), ["big.log"]);
        let st = s.search.as_ref().expect("search").status();
        assert!(st.dirs >= 2 && st.files >= 3 && !st.truncated);

        s.dispatch("search.close", &Params::Null).expect("close");
        assert!(s.search.is_none());
    }

    fn names_after(s: &Session) -> Vec<String> {
        finish(s);
        names(s)
    }

    #[test]
    fn reveal_opens_the_folder_and_selects_the_item() {
        let tmp = tempfile::tempdir().expect("tmp");
        std::fs::write(tmp.path().join("x.txt"), b"x").expect("w");
        let file = VfsUri::parse(tmp.path().join("x.txt").to_str().expect("utf8")).expect("uri");
        let mut s = Session::new().expect("session");
        s.dispatch("file.reveal", &json!({"uri": file.as_str()}))
            .expect("reveal");
        let pane = s.layout.focused();
        let state = s.layout.state(pane).expect("pane");
        assert_eq!(Some(&state.location), file.parent().as_ref());
        assert_eq!(state.listing.reveal.as_deref(), Some("x.txt"));
    }

    #[test]
    fn reveal_without_a_files_pane_opens_one() {
        let tmp = tempfile::tempdir().expect("tmp");
        std::fs::write(tmp.path().join("x.txt"), b"x").expect("w");
        let file = VfsUri::parse(tmp.path().join("x.txt").to_str().expect("utf8")).expect("uri");
        let mut s = Session::new().expect("session");
        let term = s.layout.focused();
        s.layout.state_mut(term).expect("pane").kind = fm_layout::PaneKind::Terminal;
        assert_eq!(s.layout.panes().len(), 1);

        s.dispatch("file.reveal", &json!({"uri": file.as_str()}))
            .expect("reveal");

        assert_eq!(s.layout.panes().len(), 2);
        assert_eq!(
            s.layout.state(term).map(|x| x.kind),
            Some(fm_layout::PaneKind::Terminal)
        );
        let pane = s.layout.focused();
        assert_ne!(pane, term);
        let state = s.layout.state(pane).expect("pane");
        assert!(state.kind.is_files());
        assert_eq!(Some(&state.location), file.parent().as_ref());
        assert_eq!(state.listing.reveal.as_deref(), Some("x.txt"));

        // A second reveal reuses the new pane rather than splitting again.
        s.dispatch("file.reveal", &json!({"uri": file.as_str()}))
            .expect("reveal");
        assert_eq!(s.layout.panes().len(), 2);
    }

    #[test]
    fn the_folder_accepts_typed_forms_and_rejects_relative_text() {
        let tmp = tempfile::tempdir().expect("tmp");
        let shown = tmp.path().to_str().expect("utf8").to_string();
        let mut s = Session::new().expect("session");
        s.dispatch("search.start", &json!({"root": shown, "name": "x"}))
            .expect("native path");
        let root = s.search.as_ref().and_then(|x| x.query.root.clone());
        assert_eq!(
            root.as_ref().map(|r| r.local_path_string()),
            Some(Some(shown))
        );
        s.dispatch("search.start", &json!({"root": "~", "name": "x"}))
            .expect("home");
        for bad in ["Documents", "a/b", ""] {
            assert!(
                s.dispatch("search.start", &json!({"root": bad, "name": "x"}))
                    .is_err(),
                "{bad}"
            );
        }
        s.dispatch("search.close", &Params::Null).expect("close");
    }

    #[test]
    fn bad_params_are_errors() {
        let mut s = Session::new().expect("session");
        for (id, p) in [
            ("search.start", json!({"root": "/tmp"})),
            ("search.start", json!({"root": "/tmp", "name": 3})),
            (
                "search.start",
                json!({"root": "/tmp", "name": "x", "hidden": "y"}),
            ),
            (
                "search.start",
                json!({"root": "/tmp", "content": "x".repeat(MAX_NEEDLE + 1)}),
            ),
            (
                "search.start",
                json!({"root": "smb://nas/share", "name": "x"}),
            ),
            ("search.open", json!({"root": 1})),
            ("file.reveal", json!({})),
            ("file.reveal", json!({"uri": "/"})),
        ] {
            assert!(s.dispatch(id, &p).is_err(), "{id} {p}");
        }
    }
}
