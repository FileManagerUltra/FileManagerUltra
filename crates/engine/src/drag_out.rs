//! Files on a phone or server for a drag to another program: what the receiver is told, and
//! how it gets them once they are dropped. Nothing is read before that. Windows reads the
//! contents itself ([`Promised`]); elsewhere a program needs files with a path, so they are
//! copied to a private temporary folder first ([`HandOver`]).

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::SystemTime;

use fm_ops::{Progress, TransferProgress};

use fm_vfs::{FmError, Scheme, Vfs as _, VfsUri};

use crate::fileops::OpRequest;
use crate::jobs::JobId;
use crate::server_traffic::JobHold;
use crate::{Session, VfsRegistry};

/// Opens a file from a byte offset. It blocks on the phone or server: never on the UI thread.
pub type OpenAt = Arc<dyn Fn(u64) -> Result<Box<dyn Read + Send>, FmError> + Send + Sync>;

/// One file another program may ask for.
pub struct Promised {
    pub name: String,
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

const COPY_BUFFER: usize = 256 * 1024;

type Tell = Box<dyn FnOnce(Vec<PathBuf>) + Send>;

/// Files to copy for the program they were dropped on. It is told exactly once: every path
/// when all are complete, or none when the copy failed, was cancelled or never ran.
#[derive(Clone)]
pub struct HandOver(Arc<Order>);

struct Order {
    files: Vec<Wanted>,
    tell: Mutex<Option<Tell>>,
}

struct Wanted {
    uri: VfsUri,
    name: String,
    size: Option<u64>,
    modified: Option<SystemTime>,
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
    }
}

impl std::fmt::Debug for HandOver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "HandOver({} files)", self.len())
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
        let remote = files.iter().find(|f| f.uri.scheme() != Scheme::File);
        remote.or(files.first()).map(|f| f.uri.clone())
    }

    pub(crate) fn run(
        &self,
        backends: &VfsRegistry,
        cancelled: &dyn Fn() -> bool,
        progress: &mut dyn FnMut(Progress),
    ) -> Result<(), FmError> {
        let base = crate::open_cmds::roomy_temp_dir();
        let paths = stage(&self.0.files, &base, backends, cancelled, progress)?;
        self.0.tell(paths);
        Ok(())
    }
}

fn free_space(dir: &Path) -> Option<u64> {
    let uri = VfsUri::parse(dir.to_str()?).ok()?;
    let space = fm_fs_local::LocalFs::new().space(&uri).ok().flatten()?;
    Some(space.available)
}

/// Copy the remote ones of `files` into a new private folder in `base`; the paths of all of
/// them. Nothing is left behind unless every file is complete.
fn stage(
    files: &[Wanted],
    base: &Path,
    backends: &VfsRegistry,
    cancelled: &dyn Fn() -> bool,
    progress: &mut dyn FnMut(Progress),
) -> Result<Vec<PathBuf>, FmError> {
    let needed = files
        .iter()
        .filter(|f| f.uri.scheme() != Scheme::File)
        .fold(0u64, |sum, f| sum.saturating_add(f.size.unwrap_or(0)));
    if free_space(base).is_some_and(|free| free < needed) {
        return Err(FmError::NoSpace("the temporary copy".to_owned()));
    }
    let dir = crate::open_cmds::private_temp_dir_in(base)?;
    let copied = copy_all(files, needed, &dir, backends, cancelled, progress);
    if copied.is_err() {
        let _ = std::fs::remove_dir_all(&dir);
    }
    copied
}

fn copy_all(
    files: &[Wanted],
    total: u64,
    dir: &Path,
    backends: &VfsRegistry,
    cancelled: &dyn Fn() -> bool,
    progress: &mut dyn FnMut(Progress),
) -> Result<Vec<PathBuf>, FmError> {
    let mut paths = Vec::with_capacity(files.len());
    let mut before = 0u64;
    for (nth, file) in files.iter().enumerate() {
        if file.uri.scheme() == Scheme::File {
            paths.push(crate::open_cmds::local_path(&file.uri)?);
            continue;
        }
        let path = dir.join(&file.name);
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
                current: file.name.clone(),
                ..Progress::default()
            });
        };
        let bytes =
            copy_one(file, &path, backends, cancelled, &mut moved).map_err(|e| match e {
                FmError::Cancelled => e,
                e if e.is_no_space() => FmError::NoSpace(file.name.clone()),
                e => FmError::backend("drag", format!("{}: {e}", file.name)),
            })?;
        before = before.saturating_add(bytes);
        paths.push(path);
    }
    Ok(paths)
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
        };
        if sources.len() > fm_dragout::MAX_PATHS {
            return Err(FmError::InvalidParams(format!(
                "at most {} items can be dragged out at once",
                fm_dragout::MAX_PATHS
            )));
        }
        let promised = self.promise_files(sources)?;
        let names = fm_dragout::remote::unique_names(promised.iter().map(|p| p.name.as_str()));
        order.files = (sources.iter().zip(promised).zip(names))
            .map(|((uri, file), name)| Wanted {
                uri: uri.clone(),
                name,
                size: file.size,
                modified: file.modified,
            })
            .collect();
        self.submit_op(OpRequest::HandOver(HandOver(Arc::new(order))))
    }

    /// The files `sources` for a drag out of the window. Local ones may be among them.
    pub fn promise_files(&self, sources: &[VfsUri]) -> Result<Vec<Promised>, FmError> {
        sources.iter().map(|uri| self.promise(uri)).collect()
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
        // The top of a server or phone has no name to give a file.
        let name = match (&entry, uri.file_name()) {
            (Some(e), Some(_)) if !e.is_dir_like() => e.name.clone(),
            // A folder that was listed here is one, also when the folder above it was not.
            (None, Some(name)) if self.dirs.entries(uri).is_none() => name.to_string(),
            _ => {
                return Err(FmError::Unsupported(
                    "folders on a phone or server cannot be dragged to another program yet; \
                     copy them to a folder in another pane",
                ));
            }
        };
        let vfs = self.backends.require(uri)?;
        let traffic = self.contents.summaries.traffic().clone();
        let at = uri.clone();
        Ok(Promised {
            name,
            size: entry.as_ref().and_then(|e| e.size),
            modified: entry.as_ref().and_then(|e| e.modified),
            open: Arc::new(move |from| {
                let hold = traffic.job(std::slice::from_ref(&at));
                let reader = match from {
                    0 => vfs.open_read(&at)?,
                    from => vfs.open_read_at(&at, from)?,
                };
                Ok(Box::new(Held {
                    reader,
                    _hold: hold,
                }))
            }),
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
        assert_eq!((first.name.as_str(), first.size), ("a.jpg", Some(10)));
        assert!(!s.contents.summaries.traffic().job_running(&file));
        let mut text = String::new();
        let mut reader = (first.open)(4).expect("open");
        reader.read_to_string(&mut text).expect("read");
        assert_eq!(text, "456789");
        assert!(s.contents.summaries.traffic().job_running(&file));
        drop(reader);
        assert!(!s.contents.summaries.traffic().job_running(&file));

        let folder = at.join("sub").expect("uri");
        assert!(s.promise_files(&[file, folder]).is_err(), "no folders yet");
        assert!(
            s.promise_files(&[at]).is_err(),
            "a folder whose parent was never listed"
        );
        // A file that went away fails when it is read, not before.
        let gone = s.promise_files(&[uri("sftp://host/gone.txt")]);
        let gone = gone.expect("offered");
        assert!(gone.iter().all(|f| (f.open)(0).is_err()));
    }

    fn wanted(uri: &VfsUri, name: &str, size: u64) -> Wanted {
        Wanted {
            uri: uri.clone(),
            name: name.into(),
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
        let files = [wanted(&files[0], "a.jpg", 4), wanted(&files[1], "b.jpg", 6)];
        let mut seen = Vec::new();
        let paths = stage(&files, base.path(), &backends, &|| false, &mut |p| {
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
        let whole = || wanted(&root.join("a.jpg").expect("uri"), "a.jpg", 4);
        for bad in ["cut.mp4", "gone.mp4"] {
            let files = [whole(), wanted(&root.join(bad).expect("uri"), bad, 1000)];
            let err = stage(&files, base.path(), &backends, &|| false, &mut |_| {});
            assert!(
                err.expect_err("fails").to_string().contains(bad),
                "names it"
            );
            assert_eq!(left_in(base.path()), 0);
        }
        let err = stage(&[whole()], base.path(), &backends, &|| true, &mut |_| {});
        assert!(matches!(err, Err(FmError::Cancelled)));
        let huge = [wanted(&root.join("a.jpg").expect("uri"), "a.jpg", u64::MAX)];
        let err = stage(&huge, base.path(), &backends, &|| false, &mut |_| {});
        assert!(matches!(err, Err(FmError::NoSpace(_))));
        assert_eq!(left_in(base.path()), 0);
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
}
