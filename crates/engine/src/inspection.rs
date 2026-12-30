//! What an inspector knows about a fixed selection (capabilities `file-op-commands`,
//! `content-pane`): its totals, and for a single item its entry, access, free space and the
//! metadata inside the file. Properties holds one for the selection it was opened on; a
//! Content pane holds one while it shows Information.
//!
//! Everything is read on threads of its own and written behind a mutex the UI reads each
//! frame. Folder totals come from the shared scans ([`crate::summary`]). Every count and
//! every read of the facts has a number, and only the newest may write: a late answer to an
//! older question is dropped. Dropping the inspection lets go of its scans.

use std::collections::{BTreeMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use fm_content::{Content, DirDoc};
use fm_vfs::{Entry, EntryKind, Vfs, VfsUri};

use crate::dir_scan_cache::SLOW_SCAN;
use crate::props::Details;
use crate::session::Session;
use crate::summary::{Reuse, SummaryHub, Wanted};

/// Least time between two silent re-reads after changes on disk.
const REREAD_EVERY: Duration = Duration::from_secs(1);
/// Least time between two merges of a selection's totals while they still grow.
const MERGE_EVERY: Duration = Duration::from_millis(300);

/// What is known so far.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PropsInfo {
    /// `stat` of a single item.
    pub stat: Option<Entry>,
    /// The single item could not be read (any more), and why.
    pub missing: Option<String>,
    /// For one folder what is inside it; for a selection also the selected items themselves.
    pub files: u64,
    pub dirs: u64,
    pub other: u64,
    pub bytes: u64,
    /// Folders (or selected items) that could not be read.
    pub unreadable: u64,
    /// The totals are final (or as far as they got before Stop).
    pub counted: bool,
    /// The totals are final and everything about a single item was read.
    pub done: bool,
    /// The user stopped the count.
    pub stopped: bool,
    /// The count hit its safety limits.
    pub truncated: bool,
    /// Why there are no totals (a folder that cannot be read).
    pub failed: Option<String>,
    /// Something that limits what is shown (e.g. a location that cannot be counted).
    pub note: Option<String>,
    /// Free and total space where a single item lives, as its backend reports it.
    pub space: Option<fm_vfs::SpaceInfo>,
    /// What the user may do with a single item, and its access rules (local items).
    pub access: Option<fm_vfs::AccessInfo>,
    /// Users and groups the owner pickers offer (shared: the dialog copies this every frame).
    pub principals: Option<Arc<fm_vfs::Principals>>,
    /// Metadata inside a single local file, one block per kind.
    pub details: Arc<Vec<Details>>,
}

/// The totals of an inspection as one folder summary. For several items every selected
/// folder is a "subfolder" of it.
#[derive(Clone, Debug)]
pub struct Summary {
    pub doc: Arc<DirDoc>,
    /// Name in `doc` → the item, for a selection; `""` is the folder itself for one folder.
    roots: Arc<BTreeMap<String, VfsUri>>,
}

impl Summary {
    /// The summary `doc` of `folder`.
    pub fn of_folder(folder: VfsUri, doc: Arc<DirDoc>) -> Self {
        Self {
            doc,
            roots: Arc::new(BTreeMap::from([(String::new(), folder)])),
        }
    }

    /// The item a name in the summary stands for (`docs/a.txt`).
    pub fn locate(&self, name: &str) -> Option<VfsUri> {
        let below = |root: &VfsUri, rest: &str| {
            rest.split('/')
                .filter(|part| !part.is_empty())
                .try_fold(root.clone(), |at, part| at.join(part).ok())
        };
        if let Some(folder) = self.roots.get("") {
            return below(folder, name);
        }
        // A label may hold a `/` itself, so every split is tried.
        std::iter::once(name.len())
            .chain(name.match_indices('/').map(|(i, _)| i))
            .find_map(|i| {
                let (label, rest) = name.split_at_checked(i)?;
                below(self.roots.get(label)?, rest)
            })
    }
}

/// One selected item in the count.
#[derive(Debug)]
struct Part {
    uri: VfsUri,
    /// Its name in the merged summary.
    label: String,
    kind: PartKind,
}

#[derive(Debug)]
enum PartKind {
    File {
        bytes: u64,
        modified: Option<SystemTime>,
        /// A regular file (not a link or a device).
        regular: bool,
        /// A link to a folder counts as a folder, as inside a scan, but is not entered.
        folder: bool,
        other: bool,
    },
    /// A folder and its summary so far.
    Folder(Option<Arc<DirDoc>>),
    Failed,
}

#[derive(Default)]
struct Shared {
    info: PropsInfo,
    parts: Vec<Part>,
    /// The count and the facts that may still write.
    count_no: u64,
    facts_no: u64,
    /// Items not counted yet: all of them until they were looked up, then folders.
    waiting: HashSet<usize>,
    looked_up: bool,
    facts_read: bool,
    /// A silent recount: the old totals stay final until the new ones are.
    silent: bool,
    counting_since: Option<Instant>,
    /// How long the last count took.
    took: Duration,
    changed: bool,
    version: u64,
}

impl Shared {
    fn settle(&mut self) {
        let finished = self.looked_up && self.waiting.is_empty();
        if finished {
            self.silent = false;
            if let Some(at) = self.counting_since.take() {
                self.took = at.elapsed();
            }
        }
        self.info.counted = finished || self.silent;
        self.info.done = self.info.counted && self.facts_read;
        self.version += 1;
    }

    /// Add the totals of all parts up again.
    fn total(&mut self) {
        let single = self.parts.len() == 1;
        let info = &mut self.info;
        (info.files, info.dirs, info.other, info.bytes) = (0, 0, 0, 0);
        (info.unreadable, info.truncated) = (0, false);
        for part in &self.parts {
            match &part.kind {
                PartKind::File {
                    bytes,
                    other,
                    folder,
                    ..
                } => {
                    if *other {
                        info.other += 1;
                    } else if *folder && !single {
                        info.dirs += 1;
                    } else {
                        info.files += 1;
                    }
                    info.bytes = info.bytes.saturating_add(*bytes);
                }
                PartKind::Folder(doc) => {
                    info.dirs += u64::from(!single);
                    if let Some(doc) = doc {
                        add(info, doc, true);
                    }
                }
                PartKind::Failed => info.unreadable += 1,
            }
        }
    }
}

/// Count `doc` in (or out again, when a newer report replaces it).
fn add(info: &mut PropsInfo, doc: &DirDoc, plus: bool) {
    let step = |total: &mut u64, n: u64| {
        *total = if plus {
            total.saturating_add(n)
        } else {
            total.saturating_sub(n)
        };
    };
    step(&mut info.files, doc.files as u64);
    step(&mut info.dirs, doc.dirs as u64);
    step(&mut info.other, doc.other as u64);
    step(&mut info.bytes, doc.bytes);
    step(&mut info.unreadable, doc.unreadable as u64);
    info.truncated |= doc.truncated;
}

fn lock(m: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Sets its flag on drop: the scans asked for with it are let go.
#[derive(Default)]
struct Release(Arc<AtomicBool>);

impl Drop for Release {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// The last merged summary: the version it is of, and when it was made.
type Merged = Option<(u64, Instant, Summary)>;

pub struct Inspection {
    /// The selection it is about, as it was asked for; never changes.
    pub items: Vec<VfsUri>,
    /// The single item is the root of this volume: shown as a drive, not counted.
    pub volume: Option<crate::devices::Volume>,
    pub recursive: bool,
    /// Items left out of the totals because a selected folder holds them.
    pub nested: usize,
    /// When a long selection was last compared with `items`.
    pub(crate) compared: Option<Instant>,
    show_hidden: bool,
    /// The items that can be read, without those inside another selected folder.
    sources: Vec<(Arc<dyn Vfs>, VfsUri)>,
    hub: SummaryHub,
    shared: Arc<Mutex<Shared>>,
    /// Lets go of the running count.
    count: Release,
    /// Stops reading the facts.
    facts: Release,
    merged: Mutex<Merged>,
    count_stale: bool,
    facts_stale: bool,
    last_reread: Option<Instant>,
}

impl std::fmt::Debug for Inspection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Inspection")
            .field("items", &self.items)
            .field("recursive", &self.recursive)
            .finish_non_exhaustive()
    }
}

/// `items` without duplicates and without what lies inside another one of them, which that
/// one's total counts already.
pub fn without_nested(items: &[VfsUri]) -> Vec<VfsUri> {
    let all: HashSet<&VfsUri> = items.iter().collect();
    let mut seen = HashSet::new();
    items
        .iter()
        .filter(|item| {
            let mut above = item.parent();
            while let Some(folder) = above {
                if all.contains(&folder) {
                    return false;
                }
                above = folder.parent();
            }
            seen.insert(*item)
        })
        .cloned()
        .collect()
}

/// A name for each of `uris` in the merged summary: the path below the folder they share,
/// so equal names in different folders stay apart.
fn labels(uris: &[VfsUri]) -> Vec<String> {
    let mut shared = uris.first().and_then(VfsUri::parent);
    for uri in uris {
        while let Some(folder) = &shared
            && !folder.is_ancestor_of(uri)
        {
            shared = folder.parent();
        }
    }
    uris.iter()
        .map(|uri| {
            let mut names = Vec::new();
            let mut at = Some(uri.clone());
            while let Some(u) = at.filter(|u| Some(u) != shared.as_ref()) {
                names.extend(u.file_name().map(str::to_string));
                at = u.parent();
            }
            names.reverse();
            if names.is_empty() {
                uri.to_string()
            } else {
                names.join("/")
            }
        })
        .collect()
}

impl Session {
    /// Start inspecting `items` (never empty).
    pub(crate) fn inspect(&self, items: Vec<VfsUri>, recursive: bool) -> Inspection {
        // A drive (volume root) shows its used and free space; counting it could take minutes.
        let volume = match items.as_slice() {
            [one] => self.volumes.volume_root(one),
            _ => None,
        };
        // The Network and Servers folders and an SMB server root have nothing to count.
        let wanted = without_nested(&items);
        let sources: Vec<(Arc<dyn Vfs>, VfsUri)> = wanted
            .iter()
            .filter(|u| crate::search_cmds::searchable(u).is_ok())
            .filter_map(|u| self.backends.get_for(u).map(|vfs| (vfs, u.clone())))
            .collect();
        let mut shared = Shared::default();
        if let Some(v) = &volume {
            let space = v
                .total
                .zip(v.free)
                .map(|(total, available)| fm_vfs::SpaceInfo { total, available });
            shared.info.bytes = space.map_or(0, |s| s.total.saturating_sub(s.available));
            shared.info.space = space;
        } else if sources.len() < wanted.len() {
            shared.info.note =
                Some("Folder contents are not counted on this kind of location".into());
        }
        let mut inspection = Inspection {
            nested: items.len().saturating_sub(wanted.len()),
            compared: None,
            items,
            volume,
            recursive,
            show_hidden: self.show_hidden,
            sources,
            hub: self.contents.summaries.clone(),
            shared: Arc::new(Mutex::new(shared)),
            count: Release::default(),
            facts: Release::default(),
            merged: Mutex::new(None),
            count_stale: false,
            facts_stale: false,
            last_reread: None,
        };
        inspection.start_count(Reuse::Kept, false);
        inspection.read_facts();
        inspection
    }
}

impl Inspection {
    pub fn info(&self) -> PropsInfo {
        lock(&self.shared).info.clone()
    }

    /// The one inspected item.
    pub fn single(&self) -> Option<&VfsUri> {
        match self.items.as_slice() {
            [one] => Some(one),
            _ => None,
        }
    }

    /// The totals with their subfolders, statistics and types; `None` for a single file, a
    /// drive, or before the first result.
    pub fn summary(&self) -> Option<Summary> {
        let shared = lock(&self.shared);
        let mut merged = self.merged.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((version, made, summary)) = &*merged
            && (*version == shared.version
                || (!shared.info.counted && made.elapsed() < MERGE_EVERY))
        {
            return Some(summary.clone());
        }
        let summary = merge(&shared, self.recursive)?;
        *merged = Some((shared.version, Instant::now(), summary.clone()));
        Some(summary)
    }

    /// Count again, with every folder scanned anew. The old totals stay until then.
    pub fn refresh(&mut self) {
        self.start_count(Reuse::Never, false);
        self.read_facts();
    }

    /// Count with or without subfolders.
    pub fn set_recursive(&mut self, recursive: bool) {
        if self.recursive != recursive {
            self.recursive = recursive;
            // The other scope's totals say nothing about this one.
            for part in &mut lock(&self.shared).parts {
                if let PartKind::Folder(doc) = &mut part.kind {
                    *doc = None;
                }
            }
            self.start_count(Reuse::Kept, false);
        }
    }

    /// Stop counting and keep what was counted; the shared scans go on for who else wants
    /// them. `false` when nothing was being counted.
    pub fn stop(&mut self) -> bool {
        let mut shared = lock(&self.shared);
        if shared.info.counted {
            return false;
        }
        self.count = Release::default();
        shared.count_no += 1;
        shared.waiting.clear();
        shared.looked_up = true;
        shared.info.stopped = true;
        for part in &mut shared.parts {
            if let PartKind::Folder(Some(doc)) = &mut part.kind
                && doc.scanning
            {
                *doc = Arc::new(DirDoc {
                    scanning: false,
                    stopped: true,
                    ..doc.without_items()
                });
            }
        }
        shared.settle();
        true
    }

    fn start_count(&mut self, reuse: Reuse, silent: bool) {
        self.count = Release::default();
        self.count_stale = false;
        let released = self.count.0.clone();
        let no = {
            let mut shared = lock(&self.shared);
            shared.count_no += 1;
            shared.waiting.clear();
            shared.looked_up = self.volume.is_some() || self.sources.is_empty();
            shared.silent = silent && shared.info.counted;
            shared.counting_since = Some(Instant::now());
            shared.changed = false;
            shared.info.stopped = false;
            shared.info.failed = None;
            shared.settle();
            shared.count_no
        };
        if self.volume.is_none() && !self.sources.is_empty() {
            let job = Count {
                no,
                single: self.items.len() == 1,
                sources: self.sources.clone(),
                recursive: self.recursive,
                show_hidden: self.show_hidden,
                reuse,
                released,
                hub: self.hub.clone(),
                shared: self.shared.clone(),
            };
            let spawned = std::thread::Builder::new()
                .name("fm-props".into())
                .spawn(move || job.run());
            if spawned.is_err() {
                let mut shared = lock(&self.shared);
                shared.looked_up = true;
                shared.info.failed = Some("could not start counting".into());
                shared.settle();
            }
        }
    }

    /// Read what is known about a single item (again), off the UI thread.
    pub(crate) fn read_facts(&mut self) {
        self.facts_stale = false;
        self.facts = Release::default();
        let single = (self.items.len() == 1)
            .then(|| self.sources.first().cloned())
            .flatten();
        let no = {
            let mut shared = lock(&self.shared);
            shared.facts_no += 1;
            if single.is_none() {
                shared.facts_read = true;
                shared.settle();
            }
            shared.facts_no
        };
        let Some((vfs, item)) = single else {
            return;
        };
        let (shared, cancelled) = (self.shared.clone(), self.facts.0.clone());
        let volume = self.volume.is_some();
        let work = move || {
            // Only the newest read may write. What was known stays until it is replaced.
            let write = |f: &dyn Fn(&mut PropsInfo)| {
                let mut shared = lock(&shared);
                let newest = shared.facts_no == no;
                if newest {
                    f(&mut shared.info);
                }
                newest
            };
            let stat = vfs.stat(&item);
            let entry = stat.as_ref().ok().cloned();
            // Reading inside the file can be slow (ffprobe): not again for the same bytes.
            let (known, principals_known) = {
                let shared = lock(&shared);
                let same =
                    |old: &Entry, new: &Entry| (old.size, old.modified) == (new.size, new.modified);
                let info = &shared.info;
                let unchanged = info.stat.as_ref().zip(entry.as_ref());
                (
                    shared.facts_read && unchanged.is_some_and(|(old, new)| same(old, new)),
                    info.principals.is_some(),
                )
            };
            let found = write(&|info| match &stat {
                Ok(e) => {
                    info.stat = Some(e.clone());
                    info.missing = None;
                }
                Err(e) => {
                    info.missing = Some(e.to_string());
                    // What the user could do with it says nothing now.
                    info.access = None;
                }
            });
            if let Some(entry) = entry.filter(|_| found) {
                if !volume {
                    let space = vfs.space(&item).ok().flatten();
                    write(&|info| info.space = space);
                }
                let access = vfs.access(&item).ok().flatten();
                write(&|info| info.access = access.clone());
                if !principals_known {
                    let principals = vfs.principals(&item).ok().flatten().map(Arc::new);
                    write(&|info| info.principals = principals.clone());
                }
                if !known {
                    let details = Arc::new(crate::props::read_details(&entry, &cancelled));
                    write(&|info| info.details = details.clone());
                }
            }
            let mut shared = lock(&shared);
            if shared.facts_no == no {
                shared.facts_read = true;
                shared.settle();
            }
        };
        let spawned = std::thread::Builder::new()
            .name("fm-props-facts".into())
            .spawn(work);
        if spawned.is_err() {
            let mut shared = lock(&self.shared);
            shared.facts_read = true;
            shared.settle();
        }
    }

    /// Something changed in folder `dir`.
    pub(crate) fn changed(&mut self, dir: &VfsUri) {
        let inside = self
            .sources
            .iter()
            .any(|(_, item)| item.is_same_or_descendant_of(dir));
        let beside = self
            .sources
            .iter()
            .any(|(_, item)| item.parent().as_ref() == Some(dir));
        if inside {
            let mut shared = lock(&self.shared);
            shared.changed = true;
            shared.version += 1;
            self.count_stale = true;
        }
        self.facts_stale |= inside || beside;
    }

    /// Read again what changed on disk: totals that are quick to count come back exact, slow
    /// ones only say they are outdated.
    pub(crate) fn tick(&mut self, now: Instant) {
        if !(self.count_stale || self.facts_stale)
            || self
                .last_reread
                .is_some_and(|at| now.saturating_duration_since(at) < REREAD_EVERY)
        {
            return;
        }
        let quick = {
            let shared = lock(&self.shared);
            // A count under way is joined to what it finds; a stopped one stays stopped.
            if !shared.info.done {
                return;
            }
            !shared.info.stopped && shared.took < SLOW_SCAN
        };
        self.last_reread = Some(now);
        // A changed file beside others in the selection changes the total too.
        let files = self.items.len() > 1 || self.info().dirs == 0;
        if quick && self.volume.is_none() && (self.count_stale || files) {
            self.start_count(Reuse::Kept, true);
        }
        self.count_stale = false;
        self.read_facts();
    }
}

/// One count of the selection, on its own thread.
struct Count {
    no: u64,
    /// One item was selected (not: one is left).
    single: bool,
    sources: Vec<(Arc<dyn Vfs>, VfsUri)>,
    recursive: bool,
    show_hidden: bool,
    reuse: Reuse,
    released: Arc<AtomicBool>,
    hub: SummaryHub,
    shared: Arc<Mutex<Shared>>,
}

impl Count {
    fn run(self) {
        let uris: Vec<VfsUri> = self.sources.iter().map(|(_, u)| u.clone()).collect();
        let mut parts = Vec::with_capacity(uris.len());
        let mut folders = Vec::new();
        let mut trouble = None;
        for (i, ((vfs, uri), label)) in self.sources.iter().zip(labels(&uris)).enumerate() {
            if self.released.load(Ordering::Relaxed) {
                return;
            }
            let kind = match vfs.stat(uri) {
                Ok(entry) if entry.kind == EntryKind::Dir => {
                    folders.push((i, vfs.clone(), entry));
                    PartKind::Folder(None)
                }
                Ok(entry) => PartKind::File {
                    // A link in a selection adds nothing, as inside a folder; one looked at on
                    // its own shows the size its listing does.
                    bytes: entry
                        .size
                        .filter(|_| self.single || !entry.is_symlink())
                        .unwrap_or(0),
                    modified: entry.modified,
                    regular: entry.is_file(),
                    folder: entry.is_dir_like(),
                    other: !entry.is_file() && !entry.is_symlink(),
                },
                Err(e) => {
                    trouble.get_or_insert(e.to_string());
                    PartKind::Failed
                }
            };
            parts.push(Part {
                uri: uri.clone(),
                label,
                kind,
            });
        }
        {
            let mut shared = lock(&self.shared);
            if shared.count_no != self.no {
                return;
            }
            // The old summaries stay until the new ones arrive.
            let mut old: std::collections::HashMap<VfsUri, Arc<DirDoc>> =
                std::mem::take(&mut shared.parts)
                    .into_iter()
                    .filter_map(|p| match p.kind {
                        PartKind::Folder(Some(doc)) => Some((p.uri, doc)),
                        _ => None,
                    })
                    .collect();
            for part in &mut parts {
                if let PartKind::Folder(doc) = &mut part.kind {
                    *doc = old.remove(&part.uri);
                }
            }
            shared.parts = parts;
            shared.waiting = folders.iter().map(|(i, _, _)| *i).collect();
            shared.looked_up = true;
            shared.total();
            if self.single {
                shared.info.failed = trouble;
            }
            shared.settle();
        }
        // The hub starts the newest request first: ask in reverse, so the first item leads.
        for (i, vfs, folder) in folders.into_iter().rev() {
            let (shared, no) = (self.shared.clone(), self.no);
            let kept = self.hub.subscribe(Wanted {
                vfs,
                folder,
                recursive: self.recursive,
                show_hidden: self.show_hidden,
                reuse: self.reuse,
                released: self.released.clone(),
                deliver: Box::new(move |content| report(&shared, no, i, &content)),
            });
            if let Some(content) = kept {
                report(&self.shared, self.no, i, &content);
            }
        }
    }
}

/// Take what the scan of part `i` has, if count `no` is still the current one.
fn report(shared: &Mutex<Shared>, no: u64, i: usize, content: &Content) {
    let new = match content {
        Content::Dir(doc) => Ok(Arc::new(doc.without_items())),
        Content::Error(why) => Err(why.clone()),
        _ => return,
    };
    let mut guard = lock(shared);
    let shared = &mut *guard;
    if shared.count_no != no {
        return;
    }
    let single = shared.parts.len() == 1;
    let Some(part) = shared.parts.get_mut(i) else {
        return;
    };
    let finished = match new {
        // While a renewed count runs its old totals stay, except that a long one shows how
        // far it is.
        Ok(doc) => {
            let finished = !doc.scanning;
            if let PartKind::Folder(old) = &mut part.kind {
                if let Some(old) = old {
                    add(&mut shared.info, old, false);
                }
                add(&mut shared.info, &doc, true);
                *old = Some(doc);
            }
            finished
        }
        Err(why) => {
            part.kind = PartKind::Failed;
            if single {
                shared.info.failed = Some(why);
            }
            shared.total();
            true
        }
    };
    if finished {
        shared.waiting.remove(&i);
        if shared.waiting.is_empty() {
            // Flags of replaced reports do not stick.
            shared.total();
        }
    }
    shared.settle();
}

fn merge(shared: &Shared, recursive: bool) -> Option<Summary> {
    if let [part] = shared.parts.as_slice() {
        let PartKind::Folder(Some(doc)) = &part.kind else {
            return None;
        };
        let doc = if shared.changed && !doc.outdated && !doc.scanning {
            Arc::new(DirDoc {
                outdated: true,
                ..doc.without_items()
            })
        } else {
            doc.clone()
        };
        return Some(Summary::of_folder(part.uri.clone(), doc));
    }
    if shared.parts.is_empty() {
        return None;
    }
    let mut out = DirDoc::empty(recursive);
    let mut roots = BTreeMap::new();
    let later = |new: SystemTime, old: &Option<(String, SystemTime)>| {
        old.as_ref().is_none_or(|(_, t)| new > *t)
    };
    let earlier = |new: SystemTime, old: &Option<(String, SystemTime)>| {
        old.as_ref().is_none_or(|(_, t)| new < *t)
    };
    let larger = |new: u64, old: &Option<(String, u64)>| old.as_ref().is_none_or(|(_, s)| new > *s);
    for part in &shared.parts {
        roots.insert(part.label.clone(), part.uri.clone());
        let within = |name: &str| format!("{}/{name}", part.label);
        match &part.kind {
            PartKind::File {
                bytes,
                modified,
                regular,
                folder,
                other,
            } => {
                if *other {
                    out.other += 1;
                    continue;
                }
                if *folder {
                    out.dirs += 1;
                    continue;
                }
                out.files += 1;
                out.bytes = out.bytes.saturating_add(*bytes);
                let kind = fm_content::dir::type_of(part.uri.file_name().unwrap_or_default());
                fm_content::dir::add_type(&mut out.types, &kind, 1, *bytes);
                if !regular {
                    continue;
                }
                if larger(*bytes, &out.largest) {
                    out.largest = Some((part.label.clone(), *bytes));
                }
                if let Some(at) = modified {
                    if later(*at, &out.newest) {
                        out.newest = Some((part.label.clone(), *at));
                    }
                    if earlier(*at, &out.oldest) {
                        out.oldest = Some((part.label.clone(), *at));
                    }
                }
            }
            PartKind::Folder(doc) => {
                out.dirs += 1;
                let empty = DirDoc::empty(recursive);
                let doc = doc.as_deref().unwrap_or(&empty);
                out.files += doc.files;
                out.dirs += doc.dirs;
                out.other += doc.other;
                out.bytes = out.bytes.saturating_add(doc.bytes);
                out.hidden += doc.hidden;
                out.unreadable += doc.unreadable;
                out.other_filesystems += doc.other_filesystems;
                out.truncated |= doc.truncated;
                out.outdated |= doc.outdated;
                out.scanned_at = match (out.scanned_at, doc.scanned_at) {
                    (Some(a), Some(b)) => Some(a.min(b)),
                    (a, b) => a.or(b),
                };
                out.subdirs
                    .insert(part.label.clone(), (doc.files, doc.bytes));
                for (kind, (files, bytes)) in &doc.types {
                    fm_content::dir::add_type(&mut out.types, kind, *files, *bytes);
                }
                if let Some((name, size)) = &doc.largest
                    && larger(*size, &out.largest)
                {
                    out.largest = Some((within(name), *size));
                }
                if let Some((name, at)) = &doc.newest
                    && later(*at, &out.newest)
                {
                    out.newest = Some((within(name), *at));
                }
                if let Some((name, at)) = &doc.oldest
                    && earlier(*at, &out.oldest)
                {
                    out.oldest = Some((within(name), *at));
                }
            }
            PartKind::Failed => out.unreadable += 1,
        }
    }
    out.scanning = !shared.info.counted;
    out.stopped = shared.info.stopped;
    out.outdated |= shared.changed && !out.scanning;
    Some(Summary {
        doc: Arc::new(out),
        roots: Arc::new(roots),
    })
}

#[cfg(test)]
mod tests;
