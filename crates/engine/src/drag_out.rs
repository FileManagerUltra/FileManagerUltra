//! Files on a phone or server for a drag to another program: what the receiver is told, and
//! how it gets them once they are dropped. Nothing is read before that. Windows reads the
//! contents itself ([`Promised`]); elsewhere a program needs files with a path, so they are
//! copied to a private temporary folder first ([`HandOver`]), or on macOS straight to where
//! the receiver wants them ([`Placement`]).

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::SystemTime;

use fm_ops::{OpReport, Progress, TransferProgress};
use fm_vfs::{EntryKind, FmError, Scheme, Vfs as _, VfsUri};

use crate::fileops::OpRequest;
use crate::jobs::JobId;
use crate::server_traffic::{JobHold, Traffic};
use crate::{Session, VfsRegistry};

/// Opens a file from a byte offset. It blocks on the phone or server: never on the UI thread.
pub type OpenAt = Arc<dyn Fn(u64) -> Result<Box<dyn Read + Send>, FmError> + Send + Sync>;

/// One file or folder another program may ask for.
pub struct Promised {
    /// Names from the dragged item down; one for a dragged item itself.
    pub path: Vec<String>,
    pub folder: bool,
    pub size: Option<u64>,
    pub modified: Option<SystemTime>,
    pub open: OpenAt,
}

/// Reads for the receiver; folder counts on the same server wait meanwhile, as for a copy.
struct Held {
    reader: Box<dyn Read + Send>,
    _hold: JobHold,
}

impl Read for Held {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.reader.read(buf)
    }
}

/// What the dragged items hold: first these items in their own order, then everything inside,
/// every folder before its contents.
pub struct Tree {
    pub items: Vec<Promised>,
    /// Links and special files in the folders, which are not handed over.
    pub left_out: usize,
}

/// Lists the folders. It blocks on the phone or server: never on the UI thread.
pub type ListTree = Arc<dyn Fn() -> Result<Tree, FmError> + Send + Sync>;

const COPY_BUFFER: usize = 256 * 1024;
/// Folders inside each other.
const MAX_DEPTH: usize = 64;
/// Left-out items named in the job's report; more are only counted.
const MAX_NAMED: usize = 100;

/// Items that are not handed over, with the reason.
type LeftOut = Vec<(VfsUri, String)>;

type Tell = Box<dyn FnOnce(Vec<PathBuf>) + Send>;

/// Files to copy for the program they were dropped on. It is told exactly once: every path
/// when all are complete, or none when the copy failed, was cancelled or never ran.
#[derive(Clone)]
pub struct HandOver(Arc<Order>);

struct Order {
    files: Vec<Wanted>,
    tell: Mutex<Option<Tell>>,
    /// Where the receiver wants each of `files`; empty for a temporary copy.
    places: Vec<Place>,
}

/// Told whether one dropped item is complete.
type Placed = Box<dyn FnOnce(Result<(), String>) + Send>;

struct Place {
    target: PathBuf,
    placed: Mutex<Option<Placed>>,
}

impl Place {
    fn tell(&self, result: Result<(), String>) {
        let placed = self
            .placed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(placed) = placed {
            placed(result);
        }
    }
}

/// A dropped item that its receiver wants at `target`. `placed` is always told once.
pub struct Placement {
    pub source: VfsUri,
    pub target: PathBuf,
    pub placed: Placed,
}

#[derive(Clone)]
struct Wanted {
    uri: VfsUri,
    /// Safe names from the dragged item down.
    path: Vec<String>,
    folder: bool,
    size: Option<u64>,
    modified: Option<SystemTime>,
}

impl Wanted {
    fn name(&self) -> String {
        self.path.join("/")
    }

    fn on_phone_or_server(&self) -> bool {
        self.uri.scheme() != Scheme::File
    }
}

/// Everything in `top`, in the order [`Tree`] promises, and what is left out with the reason.
/// The contents of an item that `skip` names are not listed.
fn expand(
    top: &[Wanted],
    backends: &VfsRegistry,
    skip: &dyn Fn(&Wanted) -> bool,
    cancelled: &(dyn Fn() -> bool + Sync),
    listing: &mut dyn FnMut(&str),
) -> Result<(Vec<Wanted>, LeftOut), FmError> {
    let mut all = top.to_vec();
    let mut left_out = Vec::new();
    let mut next = 0;
    while let Some(folder) = all.get(next).cloned() {
        next += 1;
        if !folder.folder || skip(&folder) {
            continue;
        }
        if cancelled() {
            return Err(FmError::Cancelled);
        }
        listing(&folder.name());
        let failed = |e: FmError| match e {
            FmError::Cancelled => e,
            e => FmError::backend("drag", format!("{}: {e}", folder.name())),
        };
        if folder.path.len() >= MAX_DEPTH {
            return Err(failed(FmError::Unsupported("folders nested too deeply")));
        }
        let vfs = backends.require(&folder.uri)?;
        let mut entries = vfs.read_dir_until(&folder.uri, cancelled).map_err(failed)?;
        entries.sort_by(|a, b| a.name.cmp(&b.name));
        entries.retain(|e| {
            let why = if e.meta.unusable.is_some() {
                "its name cannot be used here"
            } else if e.is_symlink() {
                "links are not handed over"
            } else if e.is_dir() || e.kind == EntryKind::File {
                return true;
            } else {
                "special files are not handed over"
            };
            left_out.push((e.uri.clone(), why.to_owned()));
            false
        });
        if all.len() + entries.len() + left_out.len() > fm_dragout::remote::MAX_TREE {
            return Err(failed(FmError::Unsupported(
                "too many files to hand over at once; copy the folder in another pane",
            )));
        }
        let names = fm_dragout::remote::unique_names(entries.iter().map(|e| e.name.as_str()));
        for (entry, name) in entries.into_iter().zip(names) {
            let mut path = folder.path.clone();
            path.push(name);
            all.push(Wanted {
                folder: entry.is_dir(),
                size: entry.size.filter(|_| !entry.is_dir()),
                modified: entry.modified,
                uri: entry.uri,
                path,
            });
        }
    }
    Ok((all, left_out))
}

impl Order {
    fn tell(&self, paths: Vec<PathBuf>) {
        let tell = self
            .tell
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(tell) = tell {
            tell(paths);
        }
    }
}

impl Drop for Order {
    fn drop(&mut self) {
        self.tell(Vec::new());
        for place in &self.places {
            place.tell(Err("the copy was stopped".to_owned()));
        }
    }
}

impl std::fmt::Debug for HandOver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "HandOver({} items)", self.len())
    }
}

impl PartialEq for HandOver {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for HandOver {}

impl HandOver {
    pub(crate) fn len(&self) -> usize {
        self.0.files.len()
    }

    pub(crate) fn uris(&self) -> Vec<VfsUri> {
        self.0.files.iter().map(|f| f.uri.clone()).collect()
    }

    /// The phone or server sets the pace, not this computer.
    pub(crate) fn lane_uri(&self) -> Option<VfsUri> {
        let files = &self.0.files;
        let remote = files.iter().find(|f| f.on_phone_or_server());
        remote.or(files.first()).map(|f| f.uri.clone())
    }

    pub(crate) fn run(
        &self,
        backends: &VfsRegistry,
        cancelled: &(dyn Fn() -> bool + Sync),
        progress: &mut dyn FnMut(Progress),
    ) -> Result<OpReport, FmError> {
        if !self.0.places.is_empty() {
            return put(&self.0, backends, cancelled, progress);
        }
        let base = crate::open_cmds::roomy_temp_dir();
        let (paths, report) = stage(&self.0.files, &base, backends, cancelled, progress)?;
        self.0.tell(paths);
        Ok(report)
    }
}

fn free_space(dir: &Path) -> Option<u64> {
    let uri = VfsUri::parse(dir.to_str()?).ok()?;
    let space = fm_fs_local::LocalFs::new().space(&uri).ok().flatten()?;
    Some(space.available)
}

/// Copy the remote ones of `top`, with everything in the folders, into a new private folder
/// in `base`; the paths of all of `top`. Nothing is left behind unless every file is complete.
fn stage(
    top: &[Wanted],
    base: &Path,
    backends: &VfsRegistry,
    cancelled: &(dyn Fn() -> bool + Sync),
    progress: &mut dyn FnMut(Progress),
) -> Result<(Vec<PathBuf>, OpReport), FmError> {
    let local = |f: &Wanted| !f.on_phone_or_server();
    let (files, mut left_out) = expand(top, backends, &local, cancelled, &mut |name| {
        progress(Progress {
            current: name.to_owned(),
            ..Progress::default()
        });
    })?;
    let needed = files
        .iter()
        .filter(|f| f.on_phone_or_server())
        .fold(0u64, |sum, f| sum.saturating_add(f.size.unwrap_or(0)));
    if free_space(base).is_some_and(|free| free < needed) {
        return Err(FmError::NoSpace("the temporary copy".to_owned()));
    }
    let dir = crate::open_cmds::private_temp_dir_in(base)?;
    let inside = |f: &Wanted| f.path.iter().fold(dir.clone(), |p, n| p.join(n));
    // Those on this computer stay where they are.
    let remote: Vec<Wanted> = files
        .iter()
        .filter(|f| f.on_phone_or_server())
        .cloned()
        .collect();
    match copy_all(&remote, needed, &inside, backends, cancelled, progress) {
        Ok(()) => {
            let paths = top
                .iter()
                .map(|item| {
                    if local(item) {
                        crate::open_cmds::local_path(&item.uri)
                    } else {
                        Ok(inside(item))
                    }
                })
                .collect::<Result<_, _>>()?;
            let skipped = left_out.len() as u64;
            left_out.truncate(MAX_NAMED);
            let report = OpReport {
                done: files.len() as u64,
                skipped,
                left_out,
                ..OpReport::default()
            };
            Ok((paths, report))
        }
        Err(e) => {
            let _ = std::fs::remove_dir_all(&dir);
            Err(e)
        }
    }
}

/// Write every item of `order` where its receiver wants it. One that fails does not stop the
/// others, and leaves nothing behind.
fn put(
    order: &Order,
    backends: &VfsRegistry,
    cancelled: &(dyn Fn() -> bool + Sync),
    progress: &mut dyn FnMut(Progress),
) -> Result<OpReport, FmError> {
    let mut report = OpReport::default();
    let places = order.files.iter().zip(&order.places);
    for (nth, (item, place)) in places.enumerate() {
        let mut shown = |mut p: Progress| {
            if order.files.len() > 1 {
                p.items = TransferProgress {
                    done: nth as u64,
                    total: order.files.len() as u64,
                };
            }
            progress(p);
        };
        match put_one(item, &place.target, backends, cancelled, &mut shown) {
            Ok((done, left_out)) => {
                place.tell(Ok(()));
                report.done += done;
                report.skipped += left_out.len() as u64;
                let room = MAX_NAMED.saturating_sub(report.left_out.len());
                report.left_out.extend(left_out.into_iter().take(room));
            }
            // The rest is told when the order is dropped.
            Err(FmError::Cancelled) => return Err(FmError::Cancelled),
            Err(e) => {
                place.tell(Err(e.to_string()));
                report.failed.push((item.uri.clone(), e));
            }
        }
    }
    Ok(report)
}

fn put_one(
    item: &Wanted,
    target: &Path,
    backends: &VfsRegistry,
    cancelled: &(dyn Fn() -> bool + Sync),
    progress: &mut dyn FnMut(Progress),
) -> Result<(u64, LeftOut), FmError> {
    let folder = target.parent().filter(|_| target.is_absolute());
    let folder = folder.ok_or_else(|| FmError::InvalidParams("no folder to write to".into()))?;
    if target.symlink_metadata().is_ok() {
        return Err(FmError::AlreadyExists(target.display().to_string()));
    }
    let top = std::slice::from_ref(item);
    let (files, left_out) = expand(top, backends, &|_| false, cancelled, &mut |name| {
        progress(Progress {
            current: name.to_owned(),
            ..Progress::default()
        });
    })?;
    let needed = files
        .iter()
        .fold(0u64, |sum, f| sum.saturating_add(f.size.unwrap_or(0)));
    if free_space(folder).is_some_and(|free| free < needed) {
        return Err(FmError::NoSpace(item.name()));
    }
    let place = |f: &Wanted| {
        f.path
            .iter()
            .skip(1)
            .fold(target.to_path_buf(), |p, n| p.join(n))
    };
    let copied = copy_all(&files, needed, &place, backends, cancelled, progress);
    if let Err(e) = copied {
        // It was not there before, so what is there now is ours.
        let _ = if item.folder {
            std::fs::remove_dir_all(target)
        } else {
            std::fs::remove_file(target)
        };
        return Err(e);
    }
    Ok((files.len() as u64, left_out))
}

/// Copy `files` to where `place` says.
fn copy_all(
    files: &[Wanted],
    total: u64,
    place: &dyn Fn(&Wanted) -> PathBuf,
    backends: &VfsRegistry,
    cancelled: &dyn Fn() -> bool,
    progress: &mut dyn FnMut(Progress),
) -> Result<(), FmError> {
    let mut before = 0u64;
    for (nth, file) in files.iter().enumerate() {
        let path = place(file);
        let named = |e: FmError| match e {
            FmError::Cancelled => e,
            e if e.is_no_space() => FmError::NoSpace(file.name()),
            e => FmError::backend("drag", format!("{}: {e}", file.name())),
        };
        if file.folder {
            // Its parent came before it.
            std::fs::create_dir(&path).map_err(|e| named(FmError::Io(e)))?;
            continue;
        }
        let mut moved = |bytes: u64| {
            let done = before.saturating_add(bytes);
            progress(Progress {
                items: TransferProgress {
                    done: nth as u64,
                    total: files.len() as u64,
                },
                bytes: TransferProgress {
                    done,
                    total: total.max(done),
                },
                current: file.name(),
                ..Progress::default()
            });
        };
        let bytes = copy_one(file, &path, backends, cancelled, &mut moved).map_err(named)?;
        before = before.saturating_add(bytes);
    }
    Ok(())
}

fn copy_one(
    file: &Wanted,
    path: &Path,
    backends: &VfsRegistry,
    cancelled: &dyn Fn() -> bool,
    moved: &mut dyn FnMut(u64),
) -> Result<u64, FmError> {
    if cancelled() {
        return Err(FmError::Cancelled);
    }
    moved(0);
    let mut reader = backends.require(&file.uri)?.open_read(&file.uri)?;
    let mut out = std::fs::File::create_new(path).map_err(FmError::Io)?;
    let mut buf = vec![0u8; COPY_BUFFER];
    let mut done = 0u64;
    loop {
        if cancelled() {
            return Err(FmError::Cancelled);
        }
        let n = match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(FmError::Io(e)),
        };
        out.write_all(buf.get(..n).unwrap_or_default())
            .map_err(FmError::Io)?;
        done += n as u64;
        moved(done);
    }
    if file.size.is_some_and(|size| done < size) {
        return Err(FmError::Io(std::io::Error::new(
            std::io::ErrorKind::UnexpectedEof,
            "the file ended before its full size",
        )));
    }
    if let Some(at) = file.modified {
        // Not every file system takes every date; the contents matter.
        let _ = out.set_modified(at);
    }
    Ok(done)
}

fn wanted(sources: &[VfsUri], promised: Vec<Promised>) -> Vec<Wanted> {
    (sources.iter().zip(promised))
        .map(|(uri, item)| Wanted {
            uri: uri.clone(),
            path: item.path,
            folder: item.folder,
            size: item.size,
            modified: item.modified,
        })
        .collect()
}

fn opener(vfs: Arc<dyn fm_vfs::Vfs>, traffic: Traffic, uri: VfsUri) -> OpenAt {
    Arc::new(move |from| {
        let hold = traffic.job(std::slice::from_ref(&uri));
        let reader = match from {
            0 => vfs.open_read(&uri)?,
            from => vfs.open_read_at(&uri, from)?,
        };
        Ok(Box::new(Held {
            reader,
            _hold: hold,
        }))
    })
}

impl Session {
    /// Copy `sources`, dropped on another program, to where it can open them, as a job.
    /// `tell` gets their paths, or none when that did not work.
    pub fn hand_over(
        &mut self,
        sources: &[VfsUri],
        tell: impl FnOnce(Vec<PathBuf>) + Send + 'static,
    ) -> Result<JobId, FmError> {
        // Made first: whatever goes wrong, the receiver gets an answer.
        let mut order = Order {
            files: Vec::new(),
            tell: Mutex::new(Some(Box::new(tell))),
            places: Vec::new(),
        };
        if sources.len() > fm_dragout::MAX_PATHS {
            return Err(FmError::InvalidParams(format!(
                "at most {} items can be dragged out at once",
                fm_dragout::MAX_PATHS
            )));
        }
        let promised = self.promise_files(sources)?;
        order.files = wanted(sources, promised);
        self.submit_op(OpRequest::HandOver(HandOver(Arc::new(order))))
    }

    /// Write dropped items where their receiver wants them, as one job.
    pub fn place(&mut self, items: Vec<Placement>) -> Result<JobId, FmError> {
        let mut order = Order {
            files: Vec::new(),
            tell: Mutex::new(None),
            places: Vec::new(),
        };
        let mut sources = Vec::new();
        for item in items {
            sources.push(item.source);
            order.places.push(Place {
                target: item.target,
                placed: Mutex::new(Some(item.placed)),
            });
        }
        let promised = self.promise_files(&sources)?;
        order.files = wanted(&sources, promised);
        self.submit_op(OpRequest::HandOver(HandOver(Arc::new(order))))
    }

    /// The items `sources` for a drag out of the window, each under a safe name of its own.
    /// Local ones may be among them.
    pub fn promise_files(&self, sources: &[VfsUri]) -> Result<Vec<Promised>, FmError> {
        let mut all = sources
            .iter()
            .map(|uri| self.promise(uri))
            .collect::<Result<Vec<_>, _>>()?;
        let given = all.iter().filter_map(|p| p.path.first());
        let names = fm_dragout::remote::unique_names(given.map(String::as_str));
        for (item, name) in all.iter_mut().zip(names) {
            item.path = vec![name];
        }
        Ok(all)
    }

    /// Lists everything in `sources`; `None` when there is no folder among them.
    pub fn promise_tree(&self, sources: &[VfsUri]) -> Result<Option<ListTree>, FmError> {
        let promised = self.promise_files(sources)?;
        if !promised.iter().any(|p| p.folder) {
            return Ok(None);
        }
        let top = wanted(sources, promised);
        let backends = self.backends.clone();
        let traffic = self.contents.summaries.traffic().clone();
        Ok(Some(Arc::new(move || {
            let uris: Vec<VfsUri> = top.iter().map(|w| w.uri.clone()).collect();
            let _hold = traffic.job(&uris);
            let (all, left_out) = expand(&top, &backends, &|_| false, &|| false, &mut |_| {})?;
            let items = all
                .into_iter()
                .map(|w| {
                    let vfs = backends.require(&w.uri)?;
                    Ok(Promised {
                        path: w.path,
                        folder: w.folder,
                        size: w.size,
                        modified: w.modified,
                        open: opener(vfs, traffic.clone(), w.uri),
                    })
                })
                .collect::<Result<_, FmError>>()?;
            Ok(Tree {
                items,
                left_out: left_out.len(),
            })
        })))
    }

    fn promise(&self, uri: &VfsUri) -> Result<Promised, FmError> {
        if !matches!(
            uri.scheme(),
            Scheme::File | Scheme::Mtp | Scheme::Sftp | Scheme::Smb
        ) {
            return Err(FmError::Unsupported(
                "these items cannot be dragged to another program; copy them to a folder first",
            ));
        }
        let entry = uri
            .parent()
            .and_then(|folder| self.dirs.entries(&folder))
            .and_then(|all| all.iter().find(|e| e.uri == *uri).cloned());
        // The top of a server or phone has no name to give.
        let (name, folder) = match (&entry, uri.file_name()) {
            (Some(e), Some(_)) => (e.name.clone(), e.is_dir_like()),
            // A folder that was listed here is one, also when the folder above it was not.
            (None, Some(name)) => (name.to_string(), self.dirs.entries(uri).is_some()),
            (_, None) => {
                return Err(FmError::Unsupported(
                    "a whole phone or server cannot be dragged to another program; \
                     drag the folders in it",
                ));
            }
        };
        // The size of a link is not that of the file it leads to.
        let plain = entry.as_ref().filter(|e| e.kind == EntryKind::File);
        let vfs = self.backends.require(uri)?;
        let traffic = self.contents.summaries.traffic().clone();
        Ok(Promised {
            path: vec![name],
            folder,
            size: plain.and_then(|e| e.size),
            modified: entry.as_ref().and_then(|e| e.modified),
            open: opener(vfs, traffic, uri.clone()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fm_testkit::{FaultFs, MemFs};
    use std::time::{Duration, Instant};

    fn uri(at: &str) -> VfsUri {
        VfsUri::parse(at).expect("uri")
    }

    #[test]
    fn a_remote_file_is_read_only_when_asked_and_counts_wait() {
        let at = uri("sftp://host/r");
        let mem = MemFs::new().with_scheme(Scheme::Sftp);
        mem.mkdirs(&at.join("sub").expect("uri")).expect("dirs");
        let file = at.join("a.jpg").expect("uri");
        mem.put_file(&file, b"0123456789").expect("file");
        let mut s = Session::new().expect("session");
        s.backends
            .register_at(at.authority(), Arc::new(FaultFs::new(mem)));
        s.ensure_read(at.clone()).expect("read");
        let until = Instant::now() + Duration::from_secs(10);
        while !s.dirs.state(&at).is_ready() && Instant::now() < until {
            s.poll();
            std::thread::sleep(Duration::from_millis(2));
        }
        let files = s.promise_files(std::slice::from_ref(&file)).expect("files");
        let first = files.first().expect("one");
        assert_eq!(
            (first.path.join("/"), first.size),
            ("a.jpg".into(), Some(10))
        );
        assert!(!s.contents.summaries.traffic().job_running(&file));
        let mut text = String::new();
        let mut reader = (first.open)(4).expect("open");
        reader.read_to_string(&mut text).expect("read");
        assert_eq!(text, "456789");
        assert!(s.contents.summaries.traffic().job_running(&file));
        drop(reader);
        assert!(!s.contents.summaries.traffic().job_running(&file));

        let folder = at.join("sub").expect("uri");
        let both = s.promise_files(&[file.clone(), folder]).expect("offered");
        assert_eq!(
            both.iter().map(|p| p.folder).collect::<Vec<_>>(),
            [false, true]
        );
        let listed = s.promise_files(std::slice::from_ref(&at)).expect("offered");
        assert!(
            listed.iter().all(|p| p.folder),
            "its parent was never listed"
        );
        assert!(s.promise_files(&[at.root()]).is_err(), "not a whole server");
        assert!(
            s.promise_tree(&[file]).expect("tree").is_none(),
            "no folder"
        );
        let list = s.promise_tree(&[at]).expect("tree").expect("a folder");
        let tree = list().expect("listed");
        let paths: Vec<String> = tree.items.iter().map(|p| p.path.join("/")).collect();
        assert_eq!(paths, ["r", "r/a.jpg", "r/sub"]);
        // A file that went away fails when it is read, not before.
        let gone = s.promise_files(&[uri("sftp://host/gone.txt")]);
        let gone = gone.expect("offered");
        assert!(gone.iter().all(|f| (f.open)(0).is_err()));
    }

    fn item(uri: &VfsUri, name: &str, size: u64) -> Wanted {
        Wanted {
            uri: uri.clone(),
            path: vec![name.into()],
            folder: false,
            size: Some(size),
            modified: Some(std::time::UNIX_EPOCH + Duration::from_secs(86_400)),
        }
    }

    fn server(files: &[(&str, &[u8])]) -> (VfsUri, Arc<VfsRegistry>) {
        let root = uri("sftp://host/r");
        let mem = MemFs::new().with_scheme(Scheme::Sftp);
        mem.mkdirs(&root).expect("dirs");
        for (name, data) in files {
            let file = root.join(name).expect("uri");
            mem.put_file(&file, data).expect("file");
        }
        let mut backends = VfsRegistry::new();
        backends.register_at(root.authority(), Arc::new(mem));
        (root, Arc::new(backends))
    }

    fn left_in(base: &Path) -> usize {
        std::fs::read_dir(base).expect("read").count()
    }

    #[test]
    fn files_are_copied_whole_into_a_private_folder() {
        let (root, backends) = server(&[("a.jpg", b"0123"), ("b.jpg", b"456789")]);
        let base = tempfile::tempdir().expect("base");
        let files = ["a.jpg", "b.jpg"].map(|n| root.join(n).expect("uri"));
        let files = [item(&files[0], "a.jpg", 4), item(&files[1], "b.jpg", 6)];
        let mut seen = Vec::new();
        let (paths, _) = stage(&files, base.path(), &backends, &|| false, &mut |p| {
            seen.push((p.bytes.done, p.bytes.total));
        })
        .expect("staged");
        let read: Vec<_> = paths
            .iter()
            .map(|p| std::fs::read(p).expect("read"))
            .collect();
        assert_eq!(read, [b"0123".to_vec(), b"456789".to_vec()]);
        assert_eq!(seen.last(), Some(&(10, 10)));
        let about = paths[0].metadata().expect("metadata");
        assert_eq!(about.modified().ok(), files[0].modified);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let dir = paths[0].parent().expect("folder").metadata();
            assert_eq!(dir.expect("metadata").permissions().mode() & 0o777, 0o700);
            assert_eq!(about.permissions().mode() & 0o111, 0, "not executable");
        }
    }

    #[test]
    fn nothing_is_left_when_a_file_is_cut_short_missing_or_cancelled() {
        let (root, backends) = server(&[("a.jpg", b"0123"), ("cut.mp4", b"01")]);
        let base = tempfile::tempdir().expect("base");
        let whole = || item(&root.join("a.jpg").expect("uri"), "a.jpg", 4);
        for bad in ["cut.mp4", "gone.mp4"] {
            let files = [whole(), item(&root.join(bad).expect("uri"), bad, 1000)];
            let err = stage(&files, base.path(), &backends, &|| false, &mut |_| {});
            assert!(
                err.expect_err("fails").to_string().contains(bad),
                "names it"
            );
            assert_eq!(left_in(base.path()), 0);
        }
        let err = stage(&[whole()], base.path(), &backends, &|| true, &mut |_| {});
        assert!(matches!(err, Err(FmError::Cancelled)));
        let huge = [item(&root.join("a.jpg").expect("uri"), "a.jpg", u64::MAX)];
        let err = stage(&huge, base.path(), &backends, &|| false, &mut |_| {});
        assert!(matches!(err, Err(FmError::NoSpace(_))));
        assert_eq!(left_in(base.path()), 0);
    }

    #[test]
    fn a_folder_is_copied_with_everything_in_it() {
        let root = uri("sftp://host/r");
        let mut backends = VfsRegistry::new();
        let mem = MemFs::new().with_scheme(Scheme::Sftp);
        let trip = root.join("trip").expect("uri");
        let day = trip.join("day 1").expect("uri");
        mem.mkdirs(&day).expect("dirs");
        mem.mkdirs(&trip.join("empty").expect("uri")).expect("dirs");
        for (folder, name) in [(&day, "a.jpg"), (&day, "A.jpg"), (&trip, "notes.txt")] {
            let file = folder.join(name).expect("uri");
            mem.put_file(&file, name.as_bytes()).expect("file");
        }
        backends.register_at(root.authority(), Arc::new(mem));
        let base = tempfile::tempdir().expect("base");
        let mut top = item(&trip, "trip", 0);
        top.folder = true;
        let (paths, report) = stage(
            &[top.clone()],
            base.path(),
            &backends,
            &|| false,
            &mut |_| {},
        )
        .expect("staged");
        assert_eq!(paths.len(), 1, "only what was dragged is handed over");
        let trip = &paths[0];
        assert!(trip.ends_with("trip") && trip.join("empty").is_dir());
        assert_eq!(
            std::fs::read(trip.join("notes.txt")).ok(),
            Some(b"notes.txt".to_vec())
        );
        // Names that differ only in case would be one file on some disks.
        assert_eq!(
            std::fs::read(trip.join("day 1/A.jpg")).ok(),
            Some(b"A.jpg".to_vec())
        );
        assert_eq!(
            std::fs::read(trip.join("day 1/a (2).jpg")).ok(),
            Some(b"a.jpg".to_vec())
        );
        assert_eq!((report.done, report.skipped), (6, 0));
        std::fs::remove_dir_all(trip.parent().expect("folder")).expect("removed");

        let err = stage(&[top], base.path(), &backends, &|| true, &mut |_| {});
        assert!(matches!(err, Err(FmError::Cancelled)));
        assert_eq!(left_in(base.path()), 0);
    }

    #[cfg(unix)]
    #[test]
    fn links_in_a_folder_are_left_out_and_reported() {
        let dir = tempfile::tempdir().expect("dir");
        std::fs::write(dir.path().join("a.txt"), b"a").expect("file");
        std::os::unix::fs::symlink("/etc", dir.path().join("etc")).expect("link");
        std::os::unix::fs::symlink(".", dir.path().join("loop")).expect("link");
        let mut backends = VfsRegistry::new();
        backends.register(Arc::new(fm_fs_local::LocalFs::new()));
        let mut top = item(&uri(dir.path().to_str().expect("utf8")), "top", 0);
        top.folder = true;
        let (all, left_out) =
            expand(&[top], &backends, &|_| false, &|| false, &mut |_| {}).expect("listed");
        let names: Vec<String> = all.iter().map(Wanted::name).collect();
        assert_eq!(names, ["top", "top/a.txt"]);
        assert_eq!(left_out.len(), 2);
    }

    #[test]
    fn the_receiver_is_always_told_once() {
        let (root, _) = server(&[]);
        let mem = MemFs::new().with_scheme(Scheme::Sftp);
        mem.mkdirs(&root).expect("dirs");
        let file = root.join("a.jpg").expect("uri");
        mem.put_file(&file, b"0123").expect("file");
        let mut s = Session::new().expect("session");
        s.backends.register_at(root.authority(), Arc::new(mem));
        let (tx, rx) = std::sync::mpsc::channel();
        let gone = root.join("gone.jpg").expect("uri");
        let many = vec![file.clone(); fm_dragout::MAX_PATHS + 1];
        let mut told = |sources: &[VfsUri]| {
            let tx = tx.clone();
            let job = s.hand_over(sources, move |paths| {
                let _ = tx.send(paths);
            });
            let paths = rx.recv_timeout(Duration::from_secs(10)).expect("told");
            (job.is_ok(), paths)
        };
        let (ok, paths) = told(&[file]);
        assert!(ok && paths.len() == 1);
        for path in paths {
            assert_eq!(std::fs::read(&path).expect("read"), b"0123");
            let _ = path.parent().map(std::fs::remove_dir_all);
        }
        assert_eq!(told(&[gone]), (true, Vec::new()), "the job fails");
        assert_eq!(told(&many), (false, Vec::new()), "no job");
        assert!(rx.try_recv().is_err(), "told once each");
    }

    #[test]
    fn items_are_written_where_the_receiver_wants_them() {
        let root = uri("sftp://host/r");
        let trip = root.join("trip").expect("uri");
        let mem = MemFs::new().with_scheme(Scheme::Sftp);
        mem.mkdirs(&trip.join("empty").expect("uri")).expect("dirs");
        mem.put_file(&trip.join("a.jpg").expect("uri"), b"0123")
            .expect("file");
        let mut backends = VfsRegistry::new();
        backends.register_at(root.authority(), Arc::new(mem));
        let base = tempfile::tempdir().expect("base");
        let (tx, rx) = std::sync::mpsc::channel();
        let place = |name: &str| {
            let (tx, at) = (tx.clone(), name.to_owned());
            Place {
                target: base.path().join(name),
                placed: Mutex::new(Some(Box::new(move |r: Result<(), String>| {
                    let _ = tx.send((at, r.is_ok()));
                }))),
            }
        };
        std::fs::write(base.path().join("taken"), b"mine").expect("file");
        let mut folder = item(&trip, "trip", 0);
        folder.folder = true;
        let order = Order {
            files: vec![
                // The receiver may choose another name.
                folder.clone(),
                item(&trip.join("a.jpg").expect("uri"), "cut.jpg", 1000),
                item(&trip.join("a.jpg").expect("uri"), "a.jpg", 4),
                item(&trip.join("a.jpg").expect("uri"), "a.jpg", 4),
            ],
            tell: Mutex::new(None),
            places: ["trip 2", "cut.jpg", "taken", "a.jpg"].map(place).into(),
        };
        let report = put(&order, &backends, &|| false, &mut |_| {}).expect("report");
        drop(order);
        assert_eq!((report.done, report.failed.len()), (4, 2));
        let told: Vec<_> = rx.try_iter().collect();
        let ok = |name: &str, ok| (name.to_owned(), ok);
        assert_eq!(
            told,
            [
                ok("trip 2", true),
                ok("cut.jpg", false),
                ok("taken", false),
                ok("a.jpg", true)
            ]
        );
        let read = |name: &str| std::fs::read(base.path().join(name)).ok();
        assert_eq!(read("trip 2/a.jpg"), Some(b"0123".to_vec()));
        assert!(base.path().join("trip 2/empty").is_dir());
        assert_eq!(read("taken"), Some(b"mine".to_vec()), "never overwritten");
        assert_eq!(read("cut.jpg"), None, "no half file");

        let order = Order {
            files: vec![folder],
            tell: Mutex::new(None),
            places: vec![place("trip 3")],
        };
        assert!(put(&order, &backends, &|| true, &mut |_| {}).is_err());
        drop(order);
        assert_eq!(rx.try_iter().collect::<Vec<_>>(), [ok("trip 3", false)]);
        assert!(!base.path().join("trip 3").exists());
    }
}
