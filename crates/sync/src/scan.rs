//! Bounded, cancellable scan of one side into a flat, sorted map of relative paths.
//! Names failing `validate_name`, leftover copy temp files and special files never enter
//! the tree; the entry count and depth are capped so a hostile or runaway folder fails
//! the scan instead of exhausting memory.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, SystemTime};

use fm_ops::{CancelFlag, validate_name};
use fm_vfs::{EntryKind, FmError, Vfs, VfsUri};
use serde::{Deserialize, Serialize};

use crate::glob::Glob;
use crate::profile::{Filters, SymlinkPolicy};

/// Entries a scan accepts before it gives up (a partial tree would plan wrong deletes).
pub const MAX_ENTRIES: usize = 1_000_000;
/// Deepest folder level followed.
pub const MAX_DEPTH: usize = 64;
/// Most nested folder links followed on one path.
const MAX_LINK_CHAIN: usize = 16;
/// Most folders listed at once by one walk.
pub const MAX_WORKERS: usize = 16;
/// Folders listed at once on a network or phone side, where each listing mostly waits.
pub const REMOTE_WORKERS: usize = 8;
/// Folders listed at once on a local disk.
pub const LOCAL_WORKERS: usize = 4;
/// Most warnings kept; the rest are counted.
const MAX_WARNINGS: usize = 200;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NodeKind {
    File,
    Dir,
    Symlink,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    pub kind: NodeKind,
    pub size: u64,
    pub mtime: Option<SystemTime>,
    /// Link target text, for symlinks.
    pub link: Option<String>,
}

/// Root-relative, `/`-separated path → node.
pub type Tree = BTreeMap<String, Node>;

#[derive(Debug, Default)]
pub struct Scan {
    pub tree: Tree,
    pub warnings: Vec<String>,
    /// Warnings dropped beyond the cap.
    pub more_warnings: u64,
    /// Folders that could not be listed. Anything below them is unknown, not absent, so
    /// the planner never acts on those paths.
    pub unreadable: Vec<String>,
    /// The root folder does not exist (yet); it is treated as empty and created by a run.
    pub missing: bool,
    /// Folders the filter excluded, so not entered. A later filter can reuse this scan only
    /// while it still leaves all of them out (see [`Scan::serves`]).
    pub skipped: Vec<String>,
}

/// Every folder above `rel`, nearest last: `a/b/c` → `a`, `a/b`.
fn ancestors(rel: &str) -> impl Iterator<Item = &str> {
    rel.match_indices('/').filter_map(|(i, _)| rel.get(..i))
}

impl Scan {
    /// This scan holds everything `filter` lets through: no folder it allows was skipped.
    pub fn serves(&self, filter: &Filter) -> bool {
        self.skipped
            .iter()
            .all(|d| filter.is_excluded(d) || ancestors(d).any(|a| filter.is_excluded(a)))
    }

    /// What `filter` keeps of this scan: the scan stores every file of the folders it
    /// entered, so changing includes or file excludes needs no new walk.
    pub fn filtered(&self, filter: &Filter) -> Scan {
        let mut out_dirs = std::collections::HashSet::new();
        let mut tree = Tree::new();
        for (rel, node) in &self.tree {
            let is_dir = node.kind == NodeKind::Dir;
            if ancestors(rel).any(|a| out_dirs.contains(a)) {
                if is_dir {
                    out_dirs.insert(rel.as_str());
                }
                continue;
            }
            if filter.allows(rel, is_dir) {
                tree.insert(rel.clone(), node.clone());
            } else if is_dir {
                out_dirs.insert(rel.as_str());
            }
        }
        let gone =
            |rel: &str| filter.is_excluded(rel) || ancestors(rel).any(|a| filter.is_excluded(a));
        Scan {
            tree,
            warnings: self.warnings.clone(),
            more_warnings: self.more_warnings,
            unreadable: self
                .unreadable
                .iter()
                .filter(|r| !gone(r))
                .cloned()
                .collect(),
            missing: self.missing,
            skipped: self.skipped.clone(),
        }
    }

    fn warn(&mut self, msg: String) {
        if self.warnings.len() < MAX_WARNINGS {
            self.warnings.push(msg);
        } else {
            self.more_warnings += 1;
        }
    }
}

/// Compiled include/exclude lists.
#[derive(Clone, Debug, Default)]
pub struct Filter {
    include: Vec<Glob>,
    exclude: Vec<Glob>,
}

impl Filter {
    pub fn compile(f: &Filters) -> Result<Filter, FmError> {
        let all = |v: &[String]| -> Result<Vec<Glob>, FmError> {
            v.iter().map(|g| Glob::compile(g)).collect()
        };
        Ok(Filter {
            include: all(&f.include)?,
            exclude: all(&f.exclude)?,
        })
    }

    pub fn is_excluded(&self, rel: &str) -> bool {
        self.exclude.iter().any(|g| g.is_match(rel))
    }

    /// Folders are always entered unless excluded; files must also match an include.
    pub fn allows(&self, rel: &str, is_dir: bool) -> bool {
        !self.is_excluded(rel)
            && (is_dir || self.include.is_empty() || self.include.iter().any(|g| g.is_match(rel)))
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ScanLimits {
    pub max_entries: usize,
    pub max_depth: usize,
    /// Folders listed at the same time (1 walks one folder after another).
    pub workers: usize,
}

impl Default for ScanLimits {
    fn default() -> Self {
        Self {
            max_entries: MAX_ENTRIES,
            max_depth: MAX_DEPTH,
            workers: LOCAL_WORKERS,
        }
    }
}

struct Frame {
    uri: VfsUri,
    rel: String,
    depth: usize,
    /// Targets of the folder links entered on the way here (cycle guard).
    chain: Arc<Vec<String>>,
}

/// Set-aside originals, and partial files left by versions before 0.6.2. Partial files are
/// now called `name.part`, which can also be the user's own: see `fm_ops::is_partial`.
pub fn is_copy_temp(name: &str) -> bool {
    name.starts_with(".fmpart-") || name.starts_with(".fmbak-")
}

/// One folder's worth of results, gathered without holding any lock.
#[derive(Default)]
struct Found {
    nodes: Vec<(String, Node)>,
    warnings: Vec<String>,
    skipped: Vec<String>,
    unreadable: Option<String>,
    folders: Vec<Frame>,
}

/// List one folder and sort its entries into nodes, folders to enter and warnings.
fn visit(
    vfs: &dyn Vfs,
    frame: &Frame,
    filter: &Filter,
    symlinks: SymlinkPolicy,
) -> Result<Found, FmError> {
    let mut found = Found::default();
    let entries = match vfs.read_dir(&frame.uri) {
        Ok(e) => e,
        // The root must be readable; a vanished or locked subfolder is a warning, and
        // its contents are then simply absent (never "deleted" — see planner guard).
        Err(e) if frame.depth > 0 => {
            found.warnings.push(format!("{}: {e}", frame.rel));
            found.unreadable = Some(frame.rel.clone());
            return Ok(found);
        }
        Err(e) => return Err(e),
    };
    for entry in entries {
        if validate_name(&entry.name).is_err() {
            found
                .warnings
                .push(format!("skipped unsafe name {:?}", entry.name));
            continue;
        }
        if is_copy_temp(&entry.name) {
            continue;
        }
        let rel = if frame.rel.is_empty() {
            entry.name.clone()
        } else {
            format!("{}/{}", frame.rel, entry.name)
        };
        let Ok(child_uri) = frame.uri.join(&entry.name) else {
            found
                .warnings
                .push(format!("skipped unsafe name {:?}", entry.name));
            continue;
        };
        if fm_ops::is_partial(&child_uri) {
            continue;
        }
        let (kind, descend, chain) = match &entry.kind {
            EntryKind::Dir => (NodeKind::Dir, true, frame.chain.clone()),
            EntryKind::File => (NodeKind::File, false, frame.chain.clone()),
            EntryKind::Symlink { .. } if symlinks == SymlinkPolicy::Skip => continue,
            EntryKind::Symlink { target } if symlinks == SymlinkPolicy::Follow => {
                if !entry.link_to_dir {
                    found
                        .warnings
                        .push(format!("{rel}: file links are not followed; skipped"));
                    continue;
                }
                if frame.chain.contains(target) || frame.chain.len() >= MAX_LINK_CHAIN {
                    found
                        .warnings
                        .push(format!("{rel}: link cycle, not entered"));
                    continue;
                }
                let mut chain = (*frame.chain).clone();
                chain.push(target.clone());
                (NodeKind::Dir, true, Arc::new(chain))
            }
            EntryKind::Symlink { .. } => (NodeKind::Symlink, false, frame.chain.clone()),
            _ => {
                found.warnings.push(format!("{rel}: special file skipped"));
                continue;
            }
        };
        if kind == NodeKind::Dir && filter.is_excluded(&rel) {
            found.skipped.push(rel);
            continue;
        }
        let link = match &entry.kind {
            EntryKind::Symlink { target } if kind == NodeKind::Symlink => Some(target.clone()),
            _ => None,
        };
        found.nodes.push((
            rel.clone(),
            Node {
                kind,
                size: if kind == NodeKind::File {
                    entry.size.unwrap_or(0)
                } else {
                    0
                },
                mtime: entry.modified,
                link,
            },
        ));
        if descend {
            found.folders.push(Frame {
                uri: child_uri,
                rel,
                depth: frame.depth + 1,
                chain,
            });
        }
    }
    Ok(found)
}

/// Folders waiting to be listed, and how many workers are listing one right now.
struct Queue {
    frames: Vec<Frame>,
    busy: usize,
}

/// The state the workers of one walk share.
struct Walk<'a> {
    vfs: &'a dyn Vfs,
    filter: &'a Filter,
    symlinks: SymlinkPolicy,
    limits: ScanLimits,
    cancel: &'a CancelFlag,
    progress: &'a (dyn Fn(usize) + Sync),
    queue: Mutex<Queue>,
    more: Condvar,
    out: Mutex<Scan>,
    error: Mutex<Option<FmError>>,
    /// Set on the first error: the other workers stop.
    stop: AtomicBool,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl Walk<'_> {
    fn halted(&self) -> bool {
        self.stop.load(Ordering::SeqCst) || self.cancel.is_cancelled()
    }

    fn fail(&self, e: FmError) {
        lock(&self.error).get_or_insert(e);
        self.stop.store(true, Ordering::SeqCst);
    }

    /// The next folder to list, or `None` once the walk is over (or stopped).
    fn next(&self) -> Option<Frame> {
        let mut q = lock(&self.queue);
        loop {
            if self.halted() {
                return None;
            }
            if let Some(frame) = q.frames.pop() {
                q.busy += 1;
                return Some(frame);
            }
            if q.busy == 0 {
                return None;
            }
            // Woken when a busy worker adds folders or finishes; the timeout notices a cancel.
            q = self
                .more
                .wait_timeout(q, Duration::from_millis(100))
                .map_or_else(|e| e.into_inner().0, |(g, _)| g);
        }
    }

    fn worker(&self) {
        while let Some(frame) = self.next() {
            let folders = match visit(self.vfs, &frame, self.filter, self.symlinks)
                .and_then(|found| self.add(found))
            {
                Ok(folders) => folders,
                Err(e) => {
                    self.fail(e);
                    Vec::new()
                }
            };
            let mut q = lock(&self.queue);
            q.frames.extend(folders);
            q.busy -= 1;
            drop(q);
            self.more.notify_all();
        }
        // Wake the others so they see the walk is over.
        self.more.notify_all();
    }

    /// Store one folder's results; returns the folders to enter next.
    fn add(&self, found: Found) -> Result<Vec<Frame>, FmError> {
        if found
            .folders
            .iter()
            .any(|f| f.depth > self.limits.max_depth)
        {
            return Err(FmError::InvalidParams(format!(
                "folders nested deeper than {} levels",
                self.limits.max_depth
            )));
        }
        let mut out = lock(&self.out);
        let before = out.tree.len();
        if before + found.nodes.len() > self.limits.max_entries {
            return Err(FmError::InvalidParams(format!(
                "more than {} entries; narrow the folder or add filters",
                self.limits.max_entries
            )));
        }
        out.tree.extend(found.nodes);
        for w in found.warnings {
            out.warn(w);
        }
        out.skipped.extend(found.skipped);
        out.unreadable.extend(found.unreadable);
        let after = out.tree.len();
        drop(out);
        if after / 500 != before / 500 {
            (self.progress)(after);
        }
        Ok(found.folders)
    }
}

/// Scan `root` on `vfs`. Folders `filter` excludes are not entered; every file is kept, so
/// [`Scan::filtered`] can apply any later filter. `limits.workers` folders are listed at a
/// time (a network folder spends most of its time waiting on each answer). `progress`
/// receives the running entry count, from any of the workers.
pub fn scan(
    vfs: &dyn Vfs,
    root: &VfsUri,
    filter: &Filter,
    symlinks: SymlinkPolicy,
    limits: ScanLimits,
    cancel: &CancelFlag,
    progress: &(dyn Fn(usize) + Sync),
) -> Result<Scan, FmError> {
    let root_entry = vfs.stat(root)?;
    if !root_entry.is_dir() {
        return Err(FmError::NotADirectory(root.to_string()));
    }
    let walk = Walk {
        vfs,
        filter,
        symlinks,
        limits,
        cancel,
        progress,
        queue: Mutex::new(Queue {
            frames: vec![Frame {
                uri: root.clone(),
                rel: String::new(),
                depth: 0,
                chain: Arc::new(Vec::new()),
            }],
            busy: 0,
        }),
        more: Condvar::new(),
        out: Mutex::new(Scan::default()),
        error: Mutex::new(None),
        stop: AtomicBool::new(false),
    };
    std::thread::scope(|scope| {
        // A worker that cannot start just leaves the others more to do.
        for n in 1..limits.workers.clamp(1, MAX_WORKERS) {
            let walk = &walk;
            std::thread::Builder::new()
                .name(format!("fm-sync-walk-{n}"))
                .spawn_scoped(scope, move || walk.worker())
                .ok();
        }
        walk.worker();
    });
    if let Some(e) = walk.error.into_inner().unwrap_or_else(|e| e.into_inner()) {
        return Err(e);
    }
    if cancel.is_cancelled() {
        return Err(FmError::Cancelled);
    }
    let mut out = walk.out.into_inner().unwrap_or_else(|e| e.into_inner());
    // Workers finish in any order; keep the lists stable.
    out.skipped.sort();
    out.unreadable.sort();
    progress(out.tree.len());
    Ok(out)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]
    use super::*;
    use fm_testkit::MemFs;

    fn run(fs: &MemFs, f: &Filters, sym: SymlinkPolicy, lim: ScanLimits) -> Result<Scan, FmError> {
        scan(
            fs,
            &VfsUri::parse("/r").expect("uri"),
            &Filter::compile(f).expect("filter"),
            sym,
            lim,
            &CancelFlag::new(),
            &|_| {},
        )
    }

    fn tree() -> MemFs {
        let fs = MemFs::new();
        fs.put_str("/r/a.txt", b"a").expect("put");
        fs.put_str("/r/d/b.txt", b"bb").expect("put");
        fs.put_str("/r/d/e/c.tmp", b"c").expect("put");
        fs.put_str("/r/.fmpart-1-1", b"x").expect("put");
        fs
    }

    #[test]
    fn scans_relative_paths_and_skips_copy_temps() {
        let s = run(
            &tree(),
            &Filters::default(),
            SymlinkPolicy::Preserve,
            ScanLimits::default(),
        )
        .expect("scan");
        let keys: Vec<&str> = s.tree.keys().map(String::as_str).collect();
        assert_eq!(keys, ["a.txt", "d", "d/b.txt", "d/e", "d/e/c.tmp"]);
        assert_eq!(s.tree.get("d/b.txt").map(|n| n.size), Some(2));
    }

    #[test]
    fn a_running_copy_is_skipped_but_the_users_part_files_are_not() {
        let tmp = tempfile::tempdir().expect("tmp");
        let at = |n: &str| VfsUri::parse(&tmp.path().join(n).to_string_lossy()).expect("uri");
        std::fs::create_dir(tmp.path().join("r")).expect("dir");
        std::fs::write(tmp.path().join("big.bin"), vec![1u8; 3 << 20]).expect("write");
        std::fs::write(tmp.path().join("r/own.part"), b"mine").expect("write");
        let fs = fm_fs_local::LocalFs::new();
        let backends = fm_ops::SingleBackend(Arc::new(fm_fs_local::LocalFs::new()));
        let mut during = Vec::new();
        let mut progress = |_: &fm_ops::Progress| {
            let on_disk = tmp.path().join("r/big.bin.part").exists();
            let filter = Filter::compile(&Filters::default()).expect("filter");
            let s = scan(
                &fs,
                &at("r"),
                &filter,
                SymlinkPolicy::Preserve,
                ScanLimits::default(),
                &CancelFlag::new(),
                &|_| {},
            )
            .expect("scan");
            during.push((on_disk, s.tree.keys().cloned().collect::<Vec<_>>()));
        };
        let mut conflict = |_: &fm_ops::Conflict| fm_ops::Decision {
            choice: fm_ops::Choice::Cancel,
            apply_to_all: false,
        };
        let mut ctx = fm_ops::OpCtx::new(fm_ops::ConflictPolicy::Ask, &mut progress, &mut conflict);
        fm_ops::copy(&backends, &[at("big.bin")], &at("r"), &mut ctx).expect("copy");
        let written: Vec<_> = during.iter().filter(|(on_disk, _)| *on_disk).collect();
        assert!(
            !written.is_empty(),
            "the partial file is named after the file"
        );
        assert!(
            written.iter().all(|(_, k)| *k == ["own.part"]),
            "{during:?}"
        );
    }

    #[test]
    fn filters_hide_paths_and_excluded_folders_are_not_entered() {
        let f = Filters {
            include: vec![],
            exclude: vec!["*.tmp".into(), "e".into()],
        };
        let raw = run(&tree(), &f, SymlinkPolicy::Preserve, ScanLimits::default()).expect("scan");
        assert_eq!(raw.skipped, ["d/e"], "the excluded folder is not entered");
        let s = raw.filtered(&Filter::compile(&f).expect("filter"));
        assert!(!s.tree.contains_key("d/e") && !s.tree.contains_key("d/e/c.tmp"));
        let f = Filters {
            include: vec!["*.txt".into()],
            exclude: vec![],
        };
        let raw = run(&tree(), &f, SymlinkPolicy::Preserve, ScanLimits::default()).expect("scan");
        let s = raw.filtered(&Filter::compile(&f).expect("filter"));
        assert!(s.tree.contains_key("a.txt") && !s.tree.contains_key("d/e/c.tmp"));
        assert!(
            s.tree.contains_key("d/e"),
            "folders stay visible under includes"
        );
    }

    #[test]
    fn a_new_filter_reuses_the_scan_unless_it_lets_a_skipped_folder_in() {
        let compile = |include: &[&str], exclude: &[&str]| {
            Filter::compile(&Filters {
                include: include.iter().map(|s| s.to_string()).collect(),
                exclude: exclude.iter().map(|s| s.to_string()).collect(),
            })
            .expect("filter")
        };
        let raw = run(
            &tree(),
            &Filters {
                include: vec![],
                exclude: vec!["e".into()],
            },
            SymlinkPolicy::Preserve,
            ScanLimits::default(),
        )
        .expect("scan");
        // Narrowing, or changing which files count, keeps the scan.
        let narrower = compile(&["*.txt"], &["e", "a.txt"]);
        assert!(raw.serves(&narrower));
        let keys: Vec<String> = raw.filtered(&narrower).tree.into_keys().collect();
        assert_eq!(keys, ["d", "d/b.txt"]);
        // Excluding a parent of the skipped folder still covers it.
        assert!(raw.serves(&compile(&[], &["d"])));
        assert!(
            raw.filtered(&compile(&[], &["d"]))
                .tree
                .keys()
                .eq(["a.txt"])
        );
        // Letting the skipped folder back in needs a new walk.
        assert!(!raw.serves(&compile(&[], &[])));
    }

    #[test]
    fn many_workers_walk_the_same_tree_as_one() {
        let fs = MemFs::new();
        for a in 0..12 {
            for b in 0..6 {
                fs.put_str(&format!("/r/d{a}/s{b}/f.txt"), b"x")
                    .expect("put");
                fs.put_str(&format!("/r/d{a}/s{b}/skip/g.txt"), b"y")
                    .expect("put");
            }
            fs.put_str(&format!("/r/d{a}/top.bin"), b"zz").expect("put");
        }
        let f = Filters {
            include: vec![],
            exclude: vec!["skip".into()],
        };
        let walk = |workers| {
            let lim = ScanLimits {
                workers,
                ..ScanLimits::default()
            };
            run(&fs, &f, SymlinkPolicy::Preserve, lim).expect("scan")
        };
        let (one, many) = (walk(1), walk(8));
        assert_eq!(one.tree, many.tree);
        assert_eq!(one.skipped, many.skipped);
        assert_eq!(many.tree.len(), 12 * (1 + 6 * 2 + 1));
        assert_eq!(many.skipped.len(), 72, "no excluded folder entered");
        // The cap still fails the whole walk, whichever worker crosses it.
        let lim = ScanLimits {
            workers: 8,
            max_entries: 50,
            ..ScanLimits::default()
        };
        assert!(run(&fs, &f, SymlinkPolicy::Preserve, lim).is_err());
    }

    #[test]
    fn a_cancelled_parallel_walk_stops_with_cancelled() {
        let cancel = CancelFlag::new();
        cancel.cancel();
        let res = scan(
            &tree(),
            &VfsUri::parse("/r").expect("uri"),
            &Filter::default(),
            SymlinkPolicy::Preserve,
            ScanLimits {
                workers: 4,
                ..ScanLimits::default()
            },
            &cancel,
            &|_| {},
        );
        assert!(matches!(res, Err(FmError::Cancelled)));
    }

    #[test]
    fn caps_fail_the_scan_instead_of_truncating() {
        let lim = ScanLimits {
            max_entries: 3,
            ..ScanLimits::default()
        };
        assert!(run(&tree(), &Filters::default(), SymlinkPolicy::Preserve, lim).is_err());
        let lim = ScanLimits {
            max_depth: 1,
            ..ScanLimits::default()
        };
        assert!(run(&tree(), &Filters::default(), SymlinkPolicy::Preserve, lim).is_err());
    }

    #[test]
    fn symlinks_follow_the_policy() {
        let fs = tree();
        fs.put_symlink(&VfsUri::parse("/r/l").expect("uri"), "a.txt")
            .expect("link");
        let s = run(
            &fs,
            &Filters::default(),
            SymlinkPolicy::Preserve,
            ScanLimits::default(),
        )
        .expect("scan");
        assert_eq!(
            s.tree.get("l").and_then(|n| n.link.as_deref()),
            Some("a.txt")
        );
        let s = run(
            &fs,
            &Filters::default(),
            SymlinkPolicy::Skip,
            ScanLimits::default(),
        )
        .expect("scan");
        assert!(!s.tree.contains_key("l"));
    }

    #[test]
    fn cancel_stops_the_scan() {
        let c = CancelFlag::new();
        c.cancel();
        let r = scan(
            &tree(),
            &VfsUri::parse("/r").expect("uri"),
            &Filter::default(),
            SymlinkPolicy::Preserve,
            ScanLimits::default(),
            &c,
            &|_| {},
        );
        assert!(matches!(r, Err(FmError::Cancelled)));
    }

    #[test]
    fn a_file_root_is_rejected() {
        let fs = tree();
        let r = scan(
            &fs,
            &VfsUri::parse("/r/a.txt").expect("uri"),
            &Filter::default(),
            SymlinkPolicy::Preserve,
            ScanLimits::default(),
            &CancelFlag::new(),
            &|_| {},
        );
        assert!(r.is_err());
    }
}
