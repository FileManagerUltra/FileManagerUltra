//! Folder summaries shared by everything that shows one (capability `content-pane`, "Shared
//! folder analysis"): the Content pane's folder summary, its combined Information view and
//! Properties.
//!
//! A scan is named by its [`ScanKey`]: the folder (its location names the backend too), the
//! scope and the hidden-files setting. Every scan here counts by the same rules, those of
//! `fm_content::dir`: links add no bytes, other filesystems are not entered, and it runs to
//! completion. (The bounded quick look Content takes at a folder in an archive has other
//! rules, so it never comes through here.)
//!
//! Who wants a summary subscribes. A matching scan that is under way is joined, a slow one
//! made earlier is shown again ([`ScanCache`]), otherwise a new one starts. Each subscriber
//! has its own `released` flag: setting it stops its deliveries at once, and the scan itself
//! only stops when nobody is left. What a subscriber gets is always for the key it asked,
//! so a result can never land on a newer target.
//!
//! At most [`WORKERS`] local scans somebody waits for run at a time, and as many on servers;
//! the newest request goes first. A given-up scan stuck on a dead share does not take a
//! place. Scans on a server give way to the user's work there ([`Traffic`]), and a paused one
//! never keeps a local one waiting.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use fm_content::{Content, DirDoc, Limits};
use fm_vfs::{Entry, Scheme, Vfs, VfsUri};

use crate::dir_scan_cache::{SLOW_SCAN, ScanCache};
use crate::server_traffic::Traffic;

/// Whether Content counts `folder` with its subfolders completely, like Properties: local
/// folders and those on a server or phone, where the count gives way to the user's work.
pub(crate) fn counts_fully(folder: &VfsUri) -> bool {
    matches!(
        folder.scheme(),
        Scheme::File | Scheme::Sftp | Scheme::Smb | Scheme::Mtp
    )
}

/// Scans running at once, on local disks and on servers each.
pub const WORKERS: usize = 4;
/// How often a running scan looks whether somebody still waits for it.
const LOOK_EVERY: Duration = Duration::from_millis(20);

/// What a scan counts.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ScanKey {
    pub folder: VfsUri,
    pub recursive: bool,
    pub show_hidden: bool,
}

/// Takes what a scan has: a `Content::Dir` (`scanning` while more is to come) or a
/// `Content::Error`. Called on the scan's thread with the hub locked, so it only stores the
/// result and never calls the hub.
pub type Deliver = Box<dyn Fn(Arc<Content>) + Send>;

/// Whether an earlier result will do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reuse {
    /// A kept scan is fine.
    Kept,
    /// The user asked to scan again: kept scans of the folder are dropped.
    Never,
}

/// One request for a summary.
pub struct Wanted {
    pub vfs: Arc<dyn Vfs>,
    pub folder: Entry,
    pub recursive: bool,
    pub show_hidden: bool,
    pub reuse: Reuse,
    /// Set by the subscriber once it no longer wants the result.
    pub released: Arc<AtomicBool>,
    pub deliver: Deliver,
}

struct Subscriber {
    released: Arc<AtomicBool>,
    deliver: Deliver,
}

struct Scan {
    key: ScanKey,
    vfs: Arc<dyn Vfs>,
    folder: Entry,
    subscribers: Vec<Subscriber>,
    /// The last progress report, for who joins later.
    latest: Option<Arc<Content>>,
    /// When it left the queue.
    started: Option<Instant>,
    /// Something changed below the folder since it started.
    changed: bool,
}

impl Scan {
    fn local(&self) -> bool {
        self.key.folder.scheme() == Scheme::File
    }

    /// Somebody still waits for it; drops who does not.
    fn wanted(&mut self) -> bool {
        self.subscribers
            .retain(|s| !s.released.load(Ordering::Relaxed));
        !self.subscribers.is_empty()
    }

    fn deliver(&mut self, content: &Arc<Content>) {
        for s in &self.subscribers {
            if !s.released.load(Ordering::Relaxed) {
                (s.deliver)(content.clone());
            }
        }
    }

    /// A new subscriber may join: the scan did not miss a change, or it has run so long that
    /// starting over for every change would never finish (it is marked outdated instead).
    fn joinable(&self) -> bool {
        !self.changed || self.started.is_some_and(|at| at.elapsed() >= SLOW_SCAN)
    }
}

#[derive(Default)]
struct Inner {
    kept: ScanCache,
    scans: HashMap<u64, Scan>,
    /// The scan to join for a key.
    by_key: HashMap<ScanKey, u64>,
    queue: VecDeque<u64>,
    /// Scans that left the queue and have not ended.
    active: Vec<u64>,
    last: u64,
    /// Scans started so far.
    started: u64,
}

impl Inner {
    fn remove(&mut self, id: u64) -> Option<Scan> {
        let scan = self.scans.remove(&id)?;
        self.active.retain(|a| *a != id);
        if self.by_key.get(&scan.key) == Some(&id) {
            self.by_key.remove(&scan.key);
        }
        Some(scan)
    }
}

/// The shared scans of one session; clones are the same hub.
#[derive(Clone, Default)]
pub struct SummaryHub {
    inner: Arc<Mutex<Inner>>,
    traffic: Traffic,
}

impl std::fmt::Debug for SummaryHub {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SummaryHub")
    }
}

impl SummaryHub {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The servers in use, which scans give way to.
    pub(crate) fn traffic(&self) -> &Traffic {
        &self.traffic
    }

    /// Ask for a summary. A kept one is returned at once and `deliver` is not used;
    /// otherwise every report goes to `deliver`, ending with one that is not `scanning`.
    pub fn subscribe(&self, wanted: Wanted) -> Option<Arc<Content>> {
        let key = ScanKey {
            folder: wanted.folder.uri.clone(),
            recursive: wanted.recursive,
            show_hidden: wanted.show_hidden,
        };
        let subscriber = Subscriber {
            released: wanted.released,
            deliver: wanted.deliver,
        };
        let mut inner = self.lock();
        match wanted.reuse {
            Reuse::Never => inner.kept.forget(&key.folder),
            Reuse::Kept if key.recursive => {
                if let Some(kept) = inner.kept.get(&wanted.folder, key.show_hidden) {
                    return Some(kept);
                }
            }
            Reuse::Kept => {}
        }
        let running = inner.by_key.get(&key).copied();
        if let Some(scan) = running.and_then(|id| inner.scans.get_mut(&id))
            && scan.joinable()
        {
            if let Some(latest) = &scan.latest {
                (subscriber.deliver)(latest.clone());
            }
            scan.subscribers.push(subscriber);
            return None;
        }
        inner.last += 1;
        let id = inner.last;
        inner.scans.insert(
            id,
            Scan {
                key: key.clone(),
                vfs: wanted.vfs,
                folder: wanted.folder,
                subscribers: vec![subscriber],
                latest: None,
                started: None,
                changed: false,
            },
        );
        inner.by_key.insert(key, id);
        inner.queue.push_back(id);
        drop(inner);
        self.pump();
        None
    }

    /// Start waiting scans while there is room. The session calls this too, so a place that a
    /// given-up scan still holds is used without waiting for that scan to notice.
    pub(crate) fn pump(&self) {
        loop {
            let id = {
                let mut guard = self.lock();
                let inner = &mut *guard;
                let (mut local, mut remote) = (0, 0);
                for id in &inner.active {
                    if let Some(scan) = inner.scans.get_mut(id)
                        && scan.wanted()
                    {
                        *(if scan.local() {
                            &mut local
                        } else {
                            &mut remote
                        }) += 1;
                    }
                }
                // The newest request that has room; one that is gone is cleared away below.
                let next = inner.queue.iter().rposition(|id| {
                    let running = match inner.scans.get(id) {
                        Some(scan) if scan.local() => local,
                        Some(_) => remote,
                        None => 0,
                    };
                    running < WORKERS
                });
                let Some(id) = next.and_then(|at| inner.queue.remove(at)) else {
                    return;
                };
                let Some(scan) = inner.scans.get_mut(&id) else {
                    continue;
                };
                if !scan.wanted() {
                    inner.remove(id);
                    continue;
                }
                scan.started = Some(Instant::now());
                inner.started += 1;
                inner.active.push(id);
                id
            };
            let hub = self.clone();
            // A full scan has no time budget, so it never holds a job lane.
            let spawned = std::thread::Builder::new()
                .name("fm-dirscan".into())
                .spawn(move || {
                    hub.run(id);
                    hub.pump();
                });
            if spawned.is_err() {
                self.finish(
                    id,
                    Err("could not start the folder scan".into()),
                    Duration::ZERO,
                );
            }
        }
    }

    fn run(&self, id: u64) {
        let Some((vfs, folder, key)) = self
            .lock()
            .scans
            .get(&id)
            .map(|s| (s.vfs.clone(), s.folder.clone(), s.key.clone()))
        else {
            return;
        };
        let waited = Arc::new(Mutex::new(Duration::ZERO));
        let hub = self.clone();
        let vfs = self.traffic.polite(
            vfs,
            &key.folder,
            move || hub.give_up(id),
            Arc::clone(&waited),
        );
        let looked = std::cell::Cell::new(Instant::now());
        let given_up = std::cell::Cell::new(false);
        let cancel = || {
            if !given_up.get() && looked.get().elapsed() >= LOOK_EVERY {
                looked.set(Instant::now());
                given_up.set(self.give_up(id));
            }
            given_up.get()
        };
        let progress = |doc: DirDoc| {
            let content = Arc::new(Content::Dir(doc));
            if let Some(scan) = self.lock().scans.get_mut(&id) {
                scan.latest = Some(content.clone());
                scan.deliver(&content);
            }
        };
        let started = Instant::now();
        let walk = std::panic::AssertUnwindSafe(|| {
            fm_content::dir::summarize_cancellable(
                &*vfs,
                &folder,
                &Limits::unbounded_scan(),
                key.recursive,
                key.show_hidden,
                Some(&cancel),
                Some(&progress),
            )
        });
        let result = match std::panic::catch_unwind(walk) {
            Ok(Ok(doc)) => Ok(doc),
            Ok(Err(e)) => Err(e.to_string()),
            Err(_) => Err("the folder scan failed".into()),
        };
        // Waiting for a copy does not make it a slow scan.
        let waited = *waited.lock().unwrap_or_else(PoisonError::into_inner);
        self.finish(id, result, started.elapsed().saturating_sub(waited));
    }

    /// Nobody waits for scan `id` any more: it is gone, and whoever asks next gets a new one.
    fn give_up(&self, id: u64) -> bool {
        let mut inner = self.lock();
        let wanted = inner.scans.get_mut(&id).is_some_and(Scan::wanted);
        if !wanted {
            inner.remove(id);
        }
        !wanted
    }

    fn finish(&self, id: u64, result: Result<DirDoc, String>, took: Duration) {
        let mut guard = self.lock();
        let inner = &mut *guard;
        // A given-up scan holds a partial count: it is not kept either.
        let Some(mut scan) = inner.remove(id) else {
            return;
        };
        if !scan.wanted() {
            return;
        }
        let content = match result {
            Ok(mut doc) => {
                if scan.key.recursive && took >= SLOW_SCAN {
                    let (folder, now) = (&scan.folder, SystemTime::now());
                    inner
                        .kept
                        .put(folder, scan.key.show_hidden, &mut doc, now, took);
                    if scan.changed {
                        inner.kept.changed(&folder.uri);
                    }
                }
                doc.outdated = scan.changed;
                Content::Dir(doc)
            }
            Err(why) => Content::Error(why),
        };
        scan.deliver(&Arc::new(content));
    }

    /// Drop the kept scans of `folder`: the next request scans it again.
    pub(crate) fn forget(&self, folder: &VfsUri) {
        self.lock().kept.forget(folder);
    }

    /// Something changed in `dir`: scans of it or a folder above it are outdated.
    pub(crate) fn changed(&self, dir: &VfsUri) {
        let mut inner = self.lock();
        inner.kept.changed(dir);
        for scan in inner.scans.values_mut() {
            scan.changed |= scan.started.is_some() && scan.key.folder.is_same_or_descendant_of(dir);
        }
    }

    /// Scans started since the session began (tests count them).
    pub fn scans_started(&self) -> u64 {
        self.lock().started
    }

    /// Scans waiting or running (a given-up one until it notices).
    pub fn scans_open(&self) -> usize {
        self.lock().scans.len()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use fm_testkit::{FaultFs, MemFs};
    use fm_vfs::FmError;
    use std::sync::Condvar;

    fn uri(p: &str) -> VfsUri {
        VfsUri::parse(p).expect("uri")
    }

    /// A tree whose folders open only when the gate does.
    pub(crate) struct Gated {
        inner: MemFs,
        open: Mutex<bool>,
        bell: Condvar,
    }

    impl Gated {
        pub(crate) fn new(open: bool) -> Arc<Self> {
            let inner = MemFs::new();
            for i in 0..3 {
                inner.mkdirs_str(&format!("/r/d{i}")).expect("dirs");
                inner
                    .put_str(&format!("/r/d{i}/f.txt"), b"12345")
                    .expect("file");
            }
            inner.mkdirs_str("/other").expect("dirs");
            inner.put_str("/other/x.bin", b"1").expect("file");
            Arc::new(Self {
                inner,
                open: Mutex::new(open),
                bell: Condvar::new(),
            })
        }

        pub(crate) fn close(&self) {
            *self.open.lock().expect("gate") = false;
        }

        pub(crate) fn release(&self) {
            *self.open.lock().expect("gate") = true;
            self.bell.notify_all();
        }
    }

    impl Vfs for Gated {
        fn scheme(&self) -> Scheme {
            self.inner.scheme()
        }
        fn read_dir(&self, uri: &VfsUri) -> Result<Vec<Entry>, FmError> {
            let mut open = self.open.lock().expect("gate");
            while !*open {
                open = self.bell.wait(open).expect("gate");
            }
            drop(open);
            self.inner.read_dir(uri)
        }
        fn stat(&self, uri: &VfsUri) -> Result<Entry, FmError> {
            self.inner.stat(uri)
        }
        fn open_read(&self, uri: &VfsUri) -> Result<Box<dyn std::io::Read + Send>, FmError> {
            self.inner.open_read(uri)
        }
        fn open_write(
            &self,
            uri: &VfsUri,
            opts: fm_vfs::WriteOpts,
        ) -> Result<Box<dyn std::io::Write + Send>, FmError> {
            self.inner.open_write(uri, opts)
        }
        fn create_dir(&self, uri: &VfsUri) -> Result<(), FmError> {
            self.inner.create_dir(uri)
        }
        fn remove(&self, uri: &VfsUri) -> Result<(), FmError> {
            self.inner.remove(uri)
        }
        fn rename(&self, from: &VfsUri, to: &VfsUri) -> Result<(), FmError> {
            self.inner.rename(from, to)
        }
        fn same_device(&self, a: &VfsUri, b: &VfsUri) -> bool {
            self.inner.same_device(a, b)
        }
        fn space(&self, uri: &VfsUri) -> Result<Option<fm_vfs::SpaceInfo>, FmError> {
            self.inner.space(uri)
        }
    }

    struct Reader {
        got: Arc<Mutex<Vec<Arc<Content>>>>,
        released: Arc<AtomicBool>,
    }

    impl Reader {
        fn last(&self) -> Option<Arc<Content>> {
            self.got.lock().expect("got").last().cloned()
        }

        fn wait(&self) -> DirDoc {
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                if let Some(c) = self.last()
                    && let Content::Dir(d) = &*c
                    && !d.scanning
                {
                    return d.clone();
                }
                assert!(Instant::now() < deadline, "no result: {:?}", self.last());
                std::thread::sleep(Duration::from_millis(2));
            }
        }
    }

    fn ask(hub: &SummaryHub, vfs: &Arc<dyn Vfs>, folder: &str, recursive: bool) -> Reader {
        ask_with(hub, vfs, folder, recursive, false, Reuse::Kept)
    }

    fn ask_with(
        hub: &SummaryHub,
        vfs: &Arc<dyn Vfs>,
        folder: &str,
        recursive: bool,
        show_hidden: bool,
        reuse: Reuse,
    ) -> Reader {
        let reader = Reader {
            got: Arc::default(),
            released: Arc::default(),
        };
        let got = reader.got.clone();
        let kept = hub.subscribe(Wanted {
            vfs: vfs.clone(),
            folder: vfs.stat(&uri(folder)).expect("stat"),
            recursive,
            show_hidden,
            reuse,
            released: reader.released.clone(),
            deliver: Box::new(move |c| got.lock().expect("got").push(c)),
        });
        reader.got.lock().expect("got").extend(kept);
        reader
    }

    #[test]
    fn matching_requests_share_one_scan() {
        let fs = Gated::new(false);
        let vfs: Arc<dyn Vfs> = fs.clone();
        let hub = SummaryHub::default();
        let (a, b) = (ask(&hub, &vfs, "/r", true), ask(&hub, &vfs, "/r", true));
        assert_eq!((hub.scans_started(), hub.scans_open()), (1, 1));
        fs.release();
        let (a, b) = (a.wait(), b.wait());
        assert_eq!((a.files, a.dirs, a.bytes), (3, 3, 15));
        assert_eq!(a, b);
        assert_eq!(hub.scans_open(), 0);
    }

    #[test]
    fn another_scope_folder_or_hidden_setting_is_another_scan() {
        let fs = Gated::new(false);
        let vfs: Arc<dyn Vfs> = fs.clone();
        let hub = SummaryHub::default();
        let all = ask(&hub, &vfs, "/r", true);
        let direct = ask(&hub, &vfs, "/r", false);
        let hidden = ask_with(&hub, &vfs, "/r", true, true, Reuse::Kept);
        let other = ask(&hub, &vfs, "/other", true);
        assert_eq!(hub.scans_started(), 4);
        fs.release();
        assert_eq!(all.wait().bytes, 15);
        assert_eq!(direct.wait().bytes, 0, "never the recursive count");
        assert_eq!(hidden.wait().bytes, 15);
        assert_eq!(other.wait().bytes, 1);
    }

    #[test]
    fn releasing_one_subscriber_keeps_the_scan_for_the_other() {
        let fs = Gated::new(false);
        let vfs: Arc<dyn Vfs> = fs.clone();
        let hub = SummaryHub::default();
        let content = ask(&hub, &vfs, "/r", true);
        let properties = ask(&hub, &vfs, "/r", true);
        content.released.store(true, Ordering::Relaxed);
        fs.release();
        assert_eq!(properties.wait().bytes, 15);
        assert!(content.last().is_none(), "nothing arrives after release");
        assert_eq!(hub.scans_started(), 1);
    }

    #[test]
    fn a_scan_nobody_waits_for_ends_and_gives_its_place_to_the_next() {
        let fs = Gated::new(false);
        let vfs: Arc<dyn Vfs> = fs.clone();
        let hub = SummaryHub::default();
        // Every place is taken by scans that hang in a folder read.
        let stuck: Vec<Reader> = (0..WORKERS)
            .map(|i| ask(&hub, &vfs, &format!("/r/d{}", i.min(2)), i == 3))
            .collect();
        let live: Arc<dyn Vfs> = Gated::new(true);
        let next = ask(&hub, &live, "/other", true);
        assert_eq!(hub.scans_started(), WORKERS as u64, "the fifth waits");
        for s in &stuck {
            s.released.store(true, Ordering::Relaxed);
        }
        hub.pump();
        assert_eq!(next.wait().bytes, 1, "although the others still hang");
        fs.release();
        let deadline = Instant::now() + Duration::from_secs(10);
        while hub.scans_open() > 0 {
            assert!(Instant::now() < deadline, "given-up scans never ended");
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(stuck.iter().all(|s| s.last().is_none()));
    }

    #[test]
    fn a_change_during_a_quick_scan_is_not_missed_by_the_next_request() {
        let fs = Gated::new(false);
        let vfs: Arc<dyn Vfs> = fs.clone();
        let hub = SummaryHub::default();
        let first = ask(&hub, &vfs, "/r", true);
        hub.changed(&uri("/other"));
        let same = ask(&hub, &vfs, "/r", true);
        assert_eq!(hub.scans_started(), 1, "a change elsewhere is none");
        hub.changed(&uri("/r/d1"));
        let second = ask(&hub, &vfs, "/r", true);
        // On a very slow machine the first scan may count as long already and is joined.
        let started = hub.scans_started();
        fs.release();
        assert!(first.wait().outdated && same.wait().outdated);
        assert_eq!(second.wait().outdated, started == 1);
    }

    #[test]
    fn a_long_scan_is_kept_joined_and_marked_after_a_change() {
        let fs = Gated::new(false);
        let vfs: Arc<dyn Vfs> = fs.clone();
        let hub = SummaryHub::default();
        let first = ask(&hub, &vfs, "/r", true);
        std::thread::sleep(SLOW_SCAN + Duration::from_millis(20));
        hub.changed(&uri("/r/d1"));
        let second = ask(&hub, &vfs, "/r", true);
        assert_eq!(hub.scans_started(), 1, "not started over for a change");
        fs.release();
        assert!(first.wait().outdated && second.wait().outdated);
        // Slow, so kept: shown again without a scan, still marked, until asked to scan again.
        let kept = ask(&hub, &vfs, "/r", true).wait();
        assert!(kept.outdated && kept.scanned_at.is_some());
        assert_eq!(hub.scans_started(), 1);
        let again = ask_with(&hub, &vfs, "/r", true, false, Reuse::Never).wait();
        assert!(!again.outdated);
        assert_eq!(hub.scans_started(), 2);
    }

    #[test]
    fn an_unreadable_folder_is_an_error_and_can_be_asked_again() {
        let mem = MemFs::new();
        mem.mkdirs_str("/r").expect("dirs");
        mem.put_str("/r/a", b"1").expect("file");
        let fs = Arc::new(FaultFs::new(mem));
        fs.faults().unreadable_dirs.push(uri("/r"));
        let vfs: Arc<dyn Vfs> = fs.clone();
        let hub = SummaryHub::default();
        let reader = ask(&hub, &vfs, "/r", true);
        let deadline = Instant::now() + Duration::from_secs(10);
        while !matches!(reader.last().as_deref(), Some(Content::Error(_))) {
            assert!(Instant::now() < deadline, "no error");
            std::thread::sleep(Duration::from_millis(2));
        }
        fs.faults().unreadable_dirs.clear();
        assert_eq!(ask(&hub, &vfs, "/r", true).wait().files, 1);
    }

    #[test]
    fn an_empty_folder_has_zero_bytes_and_is_done() {
        let mem = MemFs::new();
        mem.mkdirs_str("/r").expect("dirs");
        let vfs: Arc<dyn Vfs> = Arc::new(mem);
        let doc = ask(&SummaryHub::default(), &vfs, "/r", true).wait();
        assert_eq!((doc.files, doc.dirs, doc.bytes), (0, 0, 0));
        assert!(!doc.truncated && !doc.stopped);
    }

    /// Capability `remote-connections`, "Background scans give way to the user's work".
    fn on_server() -> (Arc<dyn Vfs>, VfsUri) {
        let mem = MemFs::new().with_scheme(Scheme::Sftp);
        let at = uri("sftp://me@nas/r");
        for i in 0..3 {
            let dir = at.join(&format!("d{i}")).expect("uri");
            mem.mkdirs(&dir).expect("dirs");
            mem.put_file(&dir.join("f.txt").expect("uri"), b"12345")
                .expect("file");
        }
        (Arc::new(mem), at)
    }

    #[test]
    fn a_count_on_a_server_waits_for_a_job_there_and_then_goes_on() {
        let (vfs, at) = on_server();
        let hub = SummaryHub::default();
        let job = hub.traffic().job(std::slice::from_ref(&at));
        let counts: Vec<Reader> = (0..=WORKERS)
            .map(|i| ask(&hub, &vfs, &format!("{at}/d{}", i.min(2)), i > 2))
            .collect();
        let all = ask(&hub, &vfs, &at.as_str(), true);
        // Neither another server nor the local disk waits, however many counts are paused.
        let local: Arc<dyn Vfs> = Gated::new(true);
        assert_eq!(ask(&hub, &local, "/r", true).wait().bytes, 15);
        std::thread::sleep(SLOW_SCAN + Duration::from_millis(50));
        assert!(all.last().is_none() && counts.iter().all(|c| c.last().is_none()));
        drop(job);
        let doc = all.wait();
        assert_eq!((doc.files, doc.dirs, doc.bytes), (3, 3, 15));
        assert_eq!(doc.unreadable, 0);
        assert!(doc.scanned_at.is_none(), "the wait does not make it slow");
        assert!(counts.iter().all(|c| c.wait().bytes == 5));
    }

    #[test]
    fn a_paused_count_nobody_wants_ends_at_once() {
        let (vfs, at) = on_server();
        let hub = SummaryHub::default();
        let _job = hub.traffic().job(std::slice::from_ref(&at));
        let count = ask(&hub, &vfs, &at.as_str(), true);
        assert_eq!(hub.scans_open(), 1);
        count.released.store(true, Ordering::Relaxed);
        let deadline = Instant::now() + Duration::from_secs(5);
        while hub.scans_open() > 0 {
            assert!(Instant::now() < deadline, "still waiting for the job");
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}
