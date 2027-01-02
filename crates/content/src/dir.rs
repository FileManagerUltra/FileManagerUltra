use std::time::{Duration, Instant};

/// How often a running recursive scan reports its totals so far.
const PROGRESS_EVERY: Duration = Duration::from_millis(500);
/// The first report comes sooner, so a scan that takes long shows something quickly.
const PROGRESS_FIRST: Duration = Duration::from_millis(250);

use fm_vfs::{Entry, FmError, Scheme, Vfs};

use crate::{DirDoc, Limits};

/// Counts the direct children only; `recursive` also walks every subfolder, bounded by the
/// scan caps in [`Limits`] and never following symlinks.
pub fn summarize(
    vfs: &dyn Vfs,
    entry: &Entry,
    limits: &Limits,
    recursive: bool,
) -> Result<DirDoc, FmError> {
    summarize_cancellable(vfs, entry, limits, recursive, false, None, None)
}

/// [`summarize`] that stops early (returning the partial document) once `cancel` says so
/// (asked for every entry, so it must be cheap); the caller discards that result.
pub fn summarize_cancellable(
    vfs: &dyn Vfs,
    entry: &Entry,
    limits: &Limits,
    recursive: bool,
    show_hidden: bool,
    cancel: Option<&dyn Fn() -> bool>,
    progress: Option<&dyn Fn(DirDoc)>,
) -> Result<DirDoc, FmError> {
    let children = vfs.read_dir(&entry.uri)?;
    let mut doc = DirDoc {
        truncated: children.len() > limits.dir_entries,
        ..DirDoc::empty(recursive)
    };
    if !recursive {
        for c in children.iter().take(limits.dir_entries) {
            count(&mut doc, c, &c.name);
        }
        let mut shown: Vec<&Entry> = children
            .iter()
            .filter(|c| show_hidden || !is_hidden(c))
            .collect();
        sort_entries(&mut shown);
        doc.items_truncated = shown.len() > limits.dir_items;
        doc.items = shown.into_iter().take(limits.dir_items).cloned().collect();
        return Ok(doc);
    }
    // The listing that produced `entry` may not carry the device; a stat of the folder does.
    let device = entry
        .meta
        .device
        .or_else(|| vfs.stat(&entry.uri).ok().and_then(|e| e.meta.device));
    let scan = Scan {
        limits,
        device,
        show_hidden,
        cancel,
        progress,
    };
    Ok(walk(vfs, children, &scan, doc))
}

/// What a recursive walk needs besides the tree itself.
struct Scan<'a> {
    limits: &'a Limits,
    /// The scanned folder's filesystem; subfolders on another one are not entered.
    device: Option<u64>,
    show_hidden: bool,
    cancel: Option<&'a dyn Fn() -> bool>,
    progress: Option<&'a dyn Fn(DirDoc)>,
}

/// A mount point inside the scan: its folder lives on another filesystem than the scan's
/// root (`du -x`). Unknown devices (remote backends, Windows) never count as other.
fn on_other_filesystem(scan: &Scan, child: &Entry) -> bool {
    matches!((scan.device, child.meta.device), (Some(root), Some(dev)) if root != dev)
}

/// Whether `list` is the top folder of a Linux server: it has both `/proc` and `/sys`. An
/// SFTP listing does not say which filesystem an entry is on, so its system folders are known
/// by name; a NAS that shows shares at the top may well have one called `dev`.
pub fn is_linux_server_root(list: &[Entry]) -> bool {
    let has = |path: &str| {
        list.iter()
            .any(|e| e.is_dir() && e.uri.scheme() == Scheme::Sftp && e.uri.path_str() == path)
    };
    has("/proc") && has("/sys")
}

/// A folder the kernel makes up, or that lives in memory, at the top of a Linux server.
/// Counts and searches leave these out.
pub fn is_system_folder(entry: &Entry) -> bool {
    matches!(entry.uri.path_str(), "/proc" | "/sys" | "/dev" | "/run")
}

/// One pass over a recursive tree, depth-first so a folder's own files come before its
/// subfolders. Iterative (no recursion: hostile trees must not overflow the stack).
fn walk(vfs: &dyn Vfs, root: Vec<Entry>, scan: &Scan, mut doc: DirDoc) -> DirDoc {
    let Scan {
        limits,
        show_hidden,
        cancel,
        progress,
        ..
    } = *scan;
    let deadline = Instant::now() + Duration::from_millis(limits.dir_scan_millis);
    let mut visited = 0usize;
    let mut last_report = Instant::now();
    let mut report_after = PROGRESS_FIRST;
    let mut opened = 1usize;
    let mut stack: Vec<(Vec<Entry>, String, usize)> = vec![(root, String::new(), 1)];
    'walk: while let Some((list, prefix, depth)) = stack.pop() {
        let mut list = list;
        list.sort_by(entry_order);
        let system_root = is_linux_server_root(&list);
        let mut below: Vec<(Vec<Entry>, String, usize)> = Vec::new();
        let mut folders: Vec<(Entry, String)> = Vec::new();
        for child in list {
            if cancel.is_some_and(|c| c()) {
                break 'walk;
            }
            if visited >= limits.dir_scan_entries || Instant::now() >= deadline {
                doc.truncated = true;
                doc.items_truncated |= show_hidden || !is_hidden(&child);
                break 'walk;
            }
            visited += 1;
            let shown = format!("{prefix}{}", child.name);
            count(&mut doc, &child, &shown);
            tally_subdir(&mut doc, &prefix, &child);
            if let Some(report) = progress
                && last_report.elapsed() >= report_after
            {
                report_after = PROGRESS_EVERY;
                last_report = Instant::now();
                report(DirDoc {
                    scanning: true,
                    ..doc.clone()
                });
            }
            if show_hidden || !(is_hidden(&child) || in_hidden_dir(&prefix)) {
                if doc.items.len() < limits.dir_items {
                    let mut item = child.clone();
                    item.name = shown.clone();
                    doc.items.push(item);
                } else {
                    doc.items_truncated = true;
                }
            }
            if child.is_dir() {
                if on_other_filesystem(scan, &child) || (system_root && is_system_folder(&child)) {
                    doc.other_filesystems += 1;
                    continue;
                }
                folders.push((child, shown));
            }
        }
        // Everything in this folder is counted before the first subfolder is read: one large
        // folder on a phone takes half a minute.
        for (child, shown) in folders {
            if cancel.is_some_and(|c| c()) {
                break 'walk;
            }
            if Instant::now() >= deadline
                || depth >= limits.dir_scan_depth
                || opened >= limits.dir_scan_dirs
            {
                doc.truncated = true;
                continue;
            }
            // A local folder is read in no time: reporting early would only flicker.
            let slow = child.uri.scheme() != Scheme::File;
            if let Some(report) = progress
                && ((slow && report_after == PROGRESS_FIRST)
                    || last_report.elapsed() >= report_after)
            {
                report_after = PROGRESS_EVERY;
                last_report = Instant::now();
                report(DirDoc {
                    scanning: true,
                    ..doc.clone()
                });
            }
            match vfs.read_dir(&child.uri) {
                Ok(children) => {
                    opened += 1;
                    below.push((children, format!("{shown}/"), depth + 1));
                }
                Err(_) => doc.unreadable += 1,
            }
        }
        // Pop order reverses again: push the last folder first so the first one is walked next.
        for item in below.into_iter().rev() {
            stack.push(item);
        }
    }
    doc
}

/// Hidden on any platform: the OS flag or a leading dot.
fn is_hidden(entry: &Entry) -> bool {
    entry.hidden || entry.name.starts_with('.')
}

/// Whether a `a/.b/` style prefix passes through a dot-folder.
fn in_hidden_dir(prefix: &str) -> bool {
    prefix.split('/').any(|part| part.starts_with('.'))
}

/// Attribute `child` to the direct subfolder of the scanned folder that contains it.
fn tally_subdir(doc: &mut DirDoc, prefix: &str, child: &Entry) {
    let top = match prefix.split('/').next() {
        Some("") | None if child.is_dir() => child.name.as_str(),
        Some(t) if !t.is_empty() => t,
        _ => return,
    };
    if !doc.subdirs.contains_key(top) && doc.subdirs.len() >= crate::SUBDIRS_MAX {
        return;
    }
    let slot = doc.subdirs.entry(top.to_string()).or_default();
    if !prefix.is_empty() && (child.is_file() || child.is_symlink()) {
        slot.0 += 1;
        slot.1 = slot.1.saturating_add(own_size(child));
    }
}

/// Bytes an entry adds to the totals. A symlink adds none: listings report its target's
/// size, which is counted where the target lives (or is not on disk at all: `/dev/core`
/// points at `/proc/kcore`, 128 TiB of kernel address space). Nor does that file itself, when
/// `/proc` is what is counted.
fn own_size(entry: &Entry) -> u64 {
    let kernel_memory = matches!(entry.uri.scheme(), Scheme::File | Scheme::Sftp)
        && entry.uri.path_str() == "/proc/kcore";
    if entry.is_symlink() || kernel_memory {
        0
    } else {
        entry.size.unwrap_or(0)
    }
}

fn count(doc: &mut DirDoc, entry: &Entry, shown: &str) {
    if entry.is_dir_like() {
        doc.dirs += 1;
    } else if entry.is_file() || entry.is_symlink() {
        doc.files += 1;
        let size = own_size(entry);
        doc.bytes = doc.bytes.saturating_add(size);
        tally_type(doc, &entry.name, size);
        if entry.is_file() && doc.largest.as_ref().is_none_or(|(_, s)| size > *s) {
            doc.largest = Some((shown.to_string(), size));
        }
    } else {
        doc.other += 1;
    }
    if entry.hidden {
        doc.hidden += 1;
    }
    // The newest and oldest *file*: a folder's time only says when its list changed.
    let Some(m) = entry.modified.filter(|_| entry.is_file()) else {
        return;
    };
    if doc.oldest.as_ref().is_none_or(|(_, t)| m < *t) {
        doc.oldest = Some((shown.to_string(), m));
    }
    if doc.newest.as_ref().is_none_or(|(_, t)| m > *t) {
        doc.newest = Some((shown.to_string(), m));
    }
}

/// The type a file name says it has: its lower-case extension, or nothing.
pub fn type_of(name: &str) -> std::borrow::Cow<'_, str> {
    /// Longer "extensions" are part of a name (`report.final version`).
    const LONGEST: usize = 12;
    match name.rsplit_once('.') {
        Some((stem, ext))
            if !stem.is_empty()
                && !ext.is_empty()
                && ext.len() <= LONGEST
                && !ext.contains(char::is_whitespace) =>
        {
            if ext.chars().any(char::is_uppercase) {
                ext.to_lowercase().into()
            } else {
                ext.into()
            }
        }
        _ => "".into(),
    }
}

fn tally_type(doc: &mut DirDoc, name: &str, size: u64) {
    add_type(&mut doc.types, &type_of(name), 1, size);
}

/// Add `files` files of `bytes` to type `kind`, within [`crate::TYPES_MAX`] types.
pub fn add_type(
    types: &mut std::collections::BTreeMap<String, (usize, u64)>,
    kind: &str,
    files: usize,
    bytes: u64,
) {
    if let Some(slot) = types.get_mut(kind) {
        slot.0 += files;
        slot.1 = slot.1.saturating_add(bytes);
        return;
    }
    let kind = if types.len() >= crate::TYPES_MAX {
        crate::OTHER_TYPES
    } else {
        kind
    };
    let slot = types.entry(kind.to_string()).or_default();
    slot.0 += files;
    slot.1 = slot.1.saturating_add(bytes);
}

fn entry_order(a: &Entry, b: &Entry) -> std::cmp::Ordering {
    b.is_dir_like()
        .cmp(&a.is_dir_like())
        .then_with(|| natural_cmp(&a.name, &b.name))
}

fn sort_entries(list: &mut [&Entry]) {
    list.sort_by(|a, b| entry_order(a, b));
}

/// Case-insensitive name order that sorts digit runs by value (`img2` before `img10`).
pub fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let (mut a, mut b) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (a.peek().copied(), b.peek().copied()) {
            (None, None) => return std::cmp::Ordering::Equal,
            (None, _) => return std::cmp::Ordering::Less,
            (_, None) => return std::cmp::Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let run = |it: &mut std::iter::Peekable<std::str::Chars>| {
                    let mut digits = String::new();
                    while let Some(c) = it.peek().copied().filter(char::is_ascii_digit) {
                        digits.push(c);
                        it.next();
                    }
                    digits.trim_start_matches('0').to_string()
                };
                let (da, db) = (run(&mut a), run(&mut b));
                let ord = da.len().cmp(&db.len()).then_with(|| da.cmp(&db));
                if ord != std::cmp::Ordering::Equal {
                    return ord;
                }
            }
            (Some(x), Some(y)) => {
                let ord = x.to_lowercase().cmp(y.to_lowercase());
                if ord != std::cmp::Ordering::Equal {
                    return ord;
                }
                a.next();
                b.next();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{natural_cmp, summarize, summarize_cancellable};
    use crate::Limits;
    use fm_testkit::{FaultFs, MemFs};
    use fm_vfs::{Entry, Scheme, Vfs, VfsUri};
    use std::cmp::Ordering;

    fn uri(path: &str) -> VfsUri {
        VfsUri::parse(path).expect("uri")
    }

    fn entry(fs: &dyn Vfs, path: &str) -> Entry {
        fs.stat(&uri(path)).expect("stat")
    }

    fn summarize_all(
        fs: &MemFs,
        entry: &Entry,
        limits: &Limits,
        recursive: bool,
    ) -> Result<crate::DirDoc, fm_vfs::FmError> {
        summarize_cancellable(fs, entry, limits, recursive, true, None, None)
    }

    fn tree() -> MemFs {
        let fs = MemFs::new();
        fs.mkdirs_str("/r/docs/deep").expect("dirs");
        fs.mkdirs_str("/r/.hidden").expect("dirs");
        fs.put_str("/r/a.txt", b"abc").expect("a");
        fs.put_str("/r/z.bin", b"12345").expect("z");
        fs.put_str("/r/docs/b.txt", b"1234567").expect("b");
        fs.put_str("/r/docs/deep/c.txt", b"123456789").expect("c");
        fs.put_str("/r/.hidden/h.txt", b"hid").expect("h");
        fs
    }

    #[test]
    fn a_remote_folder_reports_its_own_contents_before_reading_a_subfolder() {
        let fs = MemFs::new().with_scheme(Scheme::Sftp);
        let at = uri("sftp://host/r");
        let sub = at.join("sub").expect("uri");
        fs.mkdirs(&sub).expect("dirs");
        for (folder, name) in [(&at, "a.txt"), (&at, "b.txt"), (&sub, "c.txt")] {
            fs.put_file(&folder.join(name).expect("uri"), b"x")
                .expect("file");
        }
        let seen = std::cell::RefCell::new(Vec::new());
        let report = |d: crate::DirDoc| seen.borrow_mut().push((d.scanning, d.files, d.dirs));
        let folder = Entry::new(at, fm_vfs::EntryKind::Dir);
        let limits = Limits::default();
        let doc = summarize_cancellable(&fs, &folder, &limits, true, true, None, Some(&report))
            .expect("summary");
        assert_eq!(seen.borrow().first(), Some(&(true, 2, 1)));
        assert_eq!((doc.files, doc.dirs), (3, 1));
    }

    #[test]
    fn shallow_summary_counts_direct_children_only() {
        let fs = tree();
        let doc =
            summarize_all(&fs, &entry(&fs, "/r"), &Limits::default(), false).expect("summary");
        assert!(!doc.recursive && doc.unreadable == 0);
        assert_eq!((doc.files, doc.dirs), (2, 2));
        assert_eq!(doc.bytes, 8);
        let names: Vec<&str> = doc.items.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, [".hidden", "docs", "a.txt", "z.bin"]);
    }

    #[test]
    fn recursive_summary_reports_subfolder_sizes_and_the_largest_file() {
        let fs = tree();
        let doc = summarize(&fs, &entry(&fs, "/r"), &Limits::default(), true).expect("summary");
        assert_eq!(doc.largest.as_ref().map(|l| l.1), Some(9));
        assert_eq!(doc.subdirs.get("docs"), Some(&(2, 16)));
        assert_eq!(doc.subdirs.get(".hidden"), Some(&(1, 3)));
        assert_eq!(doc.subdirs.len(), 2);
        assert!(doc.oldest.is_some() || doc.newest.is_none());
    }

    /// MemFs as a local disk would list it: symlinks report their target's size (like
    /// `/dev/core` → `/proc/kcore`), every entry carries a device, and the folders in
    /// `mounts` belong to another filesystem.
    struct Disk {
        inner: MemFs,
        link_size: u64,
        mounts: Vec<&'static str>,
    }

    impl Disk {
        fn tag(&self, mut e: Entry) -> Entry {
            if e.is_symlink() || e.uri.path_str() == "/proc/kcore" {
                e.size = Some(self.link_size);
            }
            let other = self.mounts.iter().any(|m| e.uri.to_string().ends_with(m));
            e.meta.device = Some(if other { 2 } else { 1 });
            e
        }
    }

    impl Vfs for Disk {
        fn scheme(&self) -> Scheme {
            self.inner.scheme()
        }
        fn read_dir(&self, uri: &VfsUri) -> Result<Vec<Entry>, fm_vfs::FmError> {
            Ok(self
                .inner
                .read_dir(uri)?
                .into_iter()
                .map(|e| self.tag(e))
                .collect())
        }
        fn stat(&self, uri: &VfsUri) -> Result<Entry, fm_vfs::FmError> {
            self.inner.stat(uri).map(|e| self.tag(e))
        }
        fn open_read(
            &self,
            uri: &VfsUri,
        ) -> Result<Box<dyn std::io::Read + Send>, fm_vfs::FmError> {
            self.inner.open_read(uri)
        }
        fn open_write(
            &self,
            uri: &VfsUri,
            opts: fm_vfs::WriteOpts,
        ) -> Result<Box<dyn std::io::Write + Send>, fm_vfs::FmError> {
            self.inner.open_write(uri, opts)
        }
        fn create_dir(&self, uri: &VfsUri) -> Result<(), fm_vfs::FmError> {
            self.inner.create_dir(uri)
        }
        fn remove(&self, uri: &VfsUri) -> Result<(), fm_vfs::FmError> {
            self.inner.remove(uri)
        }
        fn rename(&self, from: &VfsUri, to: &VfsUri) -> Result<(), fm_vfs::FmError> {
            self.inner.rename(from, to)
        }
        fn same_device(&self, a: &VfsUri, b: &VfsUri) -> bool {
            self.inner.same_device(a, b)
        }
        fn space(&self, uri: &VfsUri) -> Result<Option<fm_vfs::SpaceInfo>, fm_vfs::FmError> {
            self.inner.space(uri)
        }
    }

    #[test]
    fn symlinks_add_no_bytes_even_when_listed_with_their_target_size() {
        let fs = tree();
        fs.put_symlink(&uri("/r/core"), "/proc/kcore")
            .expect("link");
        fs.put_symlink(&uri("/r/docs/b-again"), "/r/docs/b.txt")
            .expect("link");
        let disk = Disk {
            inner: fs,
            link_size: 1 << 47,
            mounts: Vec::new(),
        };
        let root = disk.stat(&uri("/r")).expect("stat");
        let doc = summarize(&disk, &root, &Limits::default(), true).expect("summary");
        assert_eq!(doc.bytes, 27, "only the regular files count");
        assert_eq!(doc.files, 7, "links are still counted as entries");
        assert_eq!(doc.largest, Some(("docs/deep/c.txt".to_string(), 9)));
        assert_eq!(doc.subdirs.get("docs"), Some(&(3, 16)));
        let shallow = summarize(&disk, &root, &Limits::default(), false).expect("summary");
        assert_eq!(shallow.bytes, 8);
    }

    /// A server at `sftp://me@nas` with a file of five bytes in each of `folders`, where
    /// `/proc/kcore` reports 128 TiB.
    fn server(folders: &[&str]) -> Disk {
        let inner = MemFs::new().with_scheme(Scheme::Sftp);
        for folder in folders {
            let dir = uri(&format!("sftp://me@nas{folder}"));
            inner.mkdirs(&dir).expect("dirs");
            let name = if *folder == "/proc" { "kcore" } else { "file" };
            inner
                .put_file(&dir.join(name).expect("uri"), b"12345")
                .expect("file");
        }
        Disk {
            inner,
            link_size: 1 << 47,
            mounts: Vec::new(),
        }
    }

    #[test]
    fn the_system_folders_of_a_linux_server_are_not_counted() {
        let count = |disk: &Disk, folder: &str| {
            let root = Entry::new(
                uri(&format!("sftp://me@nas{folder}")),
                fm_vfs::EntryKind::Dir,
            );
            summarize(disk, &root, &Limits::default(), true).expect("summary")
        };
        let linux = server(&[
            "/proc",
            "/sys",
            "/dev",
            "/run",
            "/home",
            "/mnt/data",
            "/srv/dev",
        ]);
        let doc = count(&linux, "/");
        assert_eq!(
            (doc.files, doc.bytes),
            (3, 15),
            "home, mnt/data and srv/dev"
        );
        assert_eq!(doc.other_filesystems, 4);
        // Chosen itself, it is counted, without the kernel's address space.
        let proc = count(&linux, "/proc");
        assert_eq!((proc.files, proc.bytes), (1, 0));
        // Shares at the top of a NAS are only names.
        let nas = server(&["/dev", "/run", "/video"]);
        let doc = count(&nas, "/");
        assert_eq!((doc.bytes, doc.other_filesystems), (15, 0));
    }

    #[test]
    fn recursive_summary_stays_on_the_scanned_filesystem() {
        let disk = Disk {
            inner: tree(),
            link_size: 0,
            mounts: vec!["/r/docs"],
        };
        let root = disk.stat(&uri("/r")).expect("stat");
        let doc = summarize(&disk, &root, &Limits::default(), true).expect("summary");
        assert_eq!(doc.other_filesystems, 1);
        assert_eq!(doc.bytes, 11, "a.txt, z.bin and .hidden/h.txt");
        assert_eq!(doc.subdirs.get("docs"), Some(&(0, 0)), "listed, not walked");
        assert!(!doc.items.iter().any(|e| e.name.starts_with("docs/")));
        assert!(!doc.truncated);
    }

    #[test]
    fn unknown_devices_never_stop_the_walk() {
        let fs = tree();
        let doc = summarize(&fs, &entry(&fs, "/r"), &Limits::default(), true).expect("summary");
        assert_eq!((doc.other_filesystems, doc.bytes), (0, 27));
    }

    #[test]
    fn recursive_summary_counts_the_whole_tree() {
        let fs = tree();
        let doc = summarize_all(&fs, &entry(&fs, "/r"), &Limits::default(), true).expect("summary");
        assert!(doc.recursive);
        assert_eq!((doc.files, doc.dirs), (5, 3));
        assert_eq!(doc.bytes, 27);
        assert!(!doc.truncated && !doc.items_truncated);
        let names: Vec<&str> = doc.items.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(
            names,
            [
                ".hidden",
                "docs",
                "a.txt",
                "z.bin",
                ".hidden/h.txt",
                "docs/deep",
                "docs/b.txt",
                "docs/deep/c.txt",
            ]
        );
        // Names in the grid are relative paths, so every tile has a unique name.
        assert_eq!(doc.items[7].uri, uri("/r/docs/deep/c.txt"));
        assert!(doc.newest.is_some());
    }

    #[test]
    fn recursive_scan_respects_the_entry_and_depth_caps() {
        let fs = tree();
        let caps = Limits {
            dir_scan_entries: 4,
            ..Limits::default()
        };
        let doc = summarize(&fs, &entry(&fs, "/r"), &caps, true).expect("summary");
        assert!(doc.truncated && doc.items_truncated);
        assert_eq!(doc.files + doc.dirs, 4);

        let shallow_depth = Limits {
            dir_scan_depth: 1,
            ..Limits::default()
        };
        let doc = summarize(&fs, &entry(&fs, "/r"), &shallow_depth, true).expect("summary");
        assert!(doc.truncated);
        assert_eq!(doc.files, 2, "only the root's own files were counted");
        assert_eq!(doc.dirs, 2, "subfolders are counted but not entered");
    }

    #[test]
    fn recursive_scan_marks_unreadable_subfolders_and_keeps_going() {
        let fs = FaultFs::new(tree());
        fs.faults().unreadable_dirs.push(uri("/r/docs"));
        let doc = summarize(&fs, &entry(&fs, "/r"), &Limits::default(), true).expect("summary");
        assert_eq!(doc.unreadable, 1);
        assert!(!doc.truncated);
        assert_eq!((doc.files, doc.dirs), (3, 2));
        assert_eq!(doc.bytes, 11);
        assert!(doc.items.iter().all(|e| !e.name.starts_with("docs/")));
    }

    #[test]
    fn a_zero_time_budget_stops_immediately() {
        let fs = tree();
        let limits = Limits {
            dir_scan_millis: 0,
            ..Limits::default()
        };
        let doc = summarize_all(&fs, &entry(&fs, "/r"), &limits, true).expect("summary");
        assert!(doc.truncated && doc.items_truncated);
    }

    #[test]
    fn files_are_grouped_by_type_and_links_add_no_bytes_to_theirs() {
        let fs = tree();
        fs.put_str("/r/docs/B.TXT", b"1").expect("f");
        fs.put_str("/r/Makefile", b"12").expect("f");
        fs.put_str("/r/.bashrc", b"1").expect("f");
        let doc = summarize_all(&fs, &entry(&fs, "/r"), &Limits::default(), true).expect("summary");
        assert_eq!(doc.types.get("txt"), Some(&(5, 23)));
        assert_eq!(doc.types.get("bin"), Some(&(1, 5)));
        assert_eq!(doc.types.get(""), Some(&(2, 3)), "no extension, dot-file");
        let (files, bytes) = doc
            .types
            .values()
            .fold((0, 0), |a, t| (a.0 + t.0, a.1 + t.1));
        assert_eq!((files, bytes), (doc.files, doc.bytes));
    }

    #[test]
    fn types_beyond_the_cap_are_counted_together() {
        let mut types = std::collections::BTreeMap::new();
        for i in 0..crate::TYPES_MAX + 5 {
            super::add_type(&mut types, &format!("t{i}"), 1, 2);
        }
        assert_eq!(types.get(crate::OTHER_TYPES), Some(&(5, 10)));
        assert_eq!(types.len(), crate::TYPES_MAX + 1);
    }

    #[test]
    fn natural_order_compares_numbers_by_value() {
        assert_eq!(natural_cmp("img2.jpg", "img10.jpg"), Ordering::Less);
        assert_eq!(natural_cmp("IMG_01", "img_1"), Ordering::Equal);
        assert_eq!(natural_cmp("a", "B"), Ordering::Less);
        assert_eq!(natural_cmp("a", "a1"), Ordering::Less);
        assert_eq!(natural_cmp("", ""), Ordering::Equal);
    }

    #[test]
    fn dot_entries_are_listed_only_when_hidden_files_are_shown() {
        let fs = MemFs::new();
        fs.mkdirs_str("/r/.cfg").expect("dirs");
        fs.put_str("/r/.dot.png", b"x").expect("f");
        fs.put_str("/r/a.png", b"x").expect("f");
        fs.put_str("/r/.cfg/in.png", b"x").expect("f");
        for recursive in [false, true] {
            let run = |show| {
                let doc = summarize_cancellable(
                    &fs,
                    &entry(&fs, "/r"),
                    &Limits::default(),
                    recursive,
                    show,
                    None,
                    None,
                )
                .expect("summary");
                doc.items.into_iter().map(|e| e.name).collect::<Vec<_>>()
            };
            assert_eq!(run(false), ["a.png"], "recursive={recursive}");
            assert!(run(true).len() > 1, "recursive={recursive}");
        }
    }
}
