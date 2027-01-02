//! Who uses a server right now (capability `remote-connections`, "Background scans give way to
//! the user's work on a server"). A folder count and a copy share one connection and the
//! server's disk, so a background scan waits before every folder it reads while the app does
//! something the user asked for there, and all scans of one server together make one request
//! at a time.
//!
//! The user's work is announced with a guard ([`JobHold`], [`ActionHold`]), released on drop:
//! an error, a cancel or a panic never leaves a server marked busy. Scans read folders
//! through [`Traffic::polite`]. Local folders are not kept here and cost nothing.
//!
//! Nothing here may wait on a job lane: the listings a scan gives way to run there.

use std::cell::Cell;
use std::collections::{BTreeSet, HashMap};
use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use fm_vfs::{Entry, FmError, Scheme, SpaceInfo, Vfs, VfsUri, WriteOpts};

/// After a short action (opening a folder or file) scans stay away this long, so they do not
/// start again between two clicks.
const LINGER: Duration = Duration::from_secs(1);
/// How often a waiting scan looks whether it is still wanted.
const TICK: Duration = Duration::from_millis(50);

#[derive(Default)]
struct Server {
    /// File jobs at work.
    jobs: usize,
    /// Listings and file reads the user waits for.
    actions: usize,
    /// When the last of those ended.
    last_action: Option<Instant>,
    /// A background scan reads a folder.
    scanning: bool,
}

impl Server {
    fn busy(&self) -> bool {
        self.jobs > 0
            || self.actions > 0
            || self.last_action.is_some_and(|at| at.elapsed() < LINGER)
    }

    fn forgettable(&self) -> bool {
        !self.scanning && !self.busy()
    }
}

#[derive(Default)]
struct Shared {
    servers: Mutex<HashMap<String, Server>>,
    changed: Condvar,
}

/// The servers in use; clones are the same record.
#[derive(Clone, Default)]
pub struct Traffic(Arc<Shared>);

impl std::fmt::Debug for Traffic {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Traffic")
    }
}

/// The server `uri` is on; `None` for local and virtual folders. An item inside an archive is
/// where the archive file is.
fn server_of(uri: &VfsUri) -> Option<String> {
    let outer;
    let uri = if uri.scheme() == Scheme::Archive {
        outer = crate::archive_cmds::outer_location(uri);
        &outer
    } else {
        uri
    };
    matches!(uri.scheme(), Scheme::Sftp | Scheme::Smb | Scheme::Mtp)
        .then(|| crate::remote::conn_key(uri.scheme(), uri.authority()))
}

impl Traffic {
    fn lock(&self) -> MutexGuard<'_, HashMap<String, Server>> {
        self.0
            .servers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn change(&self, server: &str, change: impl FnOnce(&mut Server)) {
        let mut servers = self.lock();
        servers.retain(|name, s| name == server || !s.forgettable());
        change(servers.entry(server.to_string()).or_default());
        drop(servers);
        self.0.changed.notify_all();
    }

    /// A file job works on `uris` from now on.
    pub(crate) fn job(&self, uris: &[VfsUri]) -> JobHold {
        let hold = JobHold {
            traffic: self.clone(),
            servers: uris.iter().filter_map(server_of).collect(),
            held: Cell::new(false),
        };
        hold.set(true);
        hold
    }

    /// The user waits for something short at `uri`: a listing or a file to show.
    pub(crate) fn action(&self, uri: &VfsUri) -> Option<ActionHold> {
        let server = server_of(uri)?;
        self.change(&server, |s| s.actions += 1);
        Some(ActionHold {
            traffic: self.clone(),
            server,
        })
    }

    /// Whether a file job runs on the server of `uri`, so background scans there are paused.
    pub fn job_running(&self, uri: &VfsUri) -> bool {
        server_of(uri).is_some_and(|server| self.lock().get(&server).is_some_and(|s| s.jobs > 0))
    }

    /// Whether the user waits for something on the server of `uri` at this moment.
    pub(crate) fn user_waits(&self, uri: &VfsUri) -> bool {
        server_of(uri).is_some_and(|server| self.in_use(&server))
    }

    fn in_use(&self, server: &str) -> bool {
        self.lock()
            .get(server)
            .is_some_and(|s| s.jobs > 0 || s.actions > 0)
    }

    /// `vfs` for a background scan of `folder`: on a server every folder read waits its turn,
    /// until `ended` says the scan is not wanted any more. The time spent waiting is added to
    /// `waited`. Local folders get `vfs` itself.
    pub(crate) fn polite(
        &self,
        vfs: Arc<dyn Vfs>,
        folder: &VfsUri,
        ended: impl Fn() -> bool + Send + Sync + 'static,
        waited: Arc<Mutex<Duration>>,
    ) -> Arc<dyn Vfs> {
        match server_of(folder) {
            Some(server) => Arc::new(Polite {
                vfs,
                traffic: self.clone(),
                server,
                ended: Box::new(ended),
                waited,
            }),
            None => vfs,
        }
    }

    /// Wait until a scan may read a folder on `server`; `None` once the scan ended.
    fn turn(&self, server: &str, ended: &dyn Fn() -> bool) -> Option<Turn> {
        loop {
            // Asked without the lock: it may take one of the scan's own.
            if ended() {
                return None;
            }
            let mut servers = self.lock();
            let entry = servers.entry(server.to_string()).or_default();
            if !entry.scanning && !entry.busy() {
                entry.scanning = true;
                return Some(Turn {
                    traffic: self.clone(),
                    server: server.to_string(),
                });
            }
            let woken = self.0.changed.wait_timeout(servers, TICK);
            drop(woken.unwrap_or_else(PoisonError::into_inner));
        }
    }
}

/// A running file job; made and dropped on the job's own thread.
pub(crate) struct JobHold {
    traffic: Traffic,
    servers: BTreeSet<String>,
    held: Cell<bool>,
}

impl JobHold {
    fn set(&self, held: bool) {
        if self.held.replace(held) == held {
            return;
        }
        for server in &self.servers {
            self.traffic.change(server, |s| {
                s.jobs = if held {
                    s.jobs + 1
                } else {
                    s.jobs.saturating_sub(1)
                };
            });
        }
    }

    /// Run `wait`, in which the job waits for the user and leaves its servers alone.
    pub(crate) fn aside<T>(&self, wait: impl FnOnce() -> T) -> T {
        self.set(false);
        let out = wait();
        self.set(true);
        out
    }
}

impl Drop for JobHold {
    fn drop(&mut self) {
        self.set(false);
    }
}

/// A short action under way.
pub(crate) struct ActionHold {
    traffic: Traffic,
    server: String,
}

impl Drop for ActionHold {
    fn drop(&mut self) {
        self.traffic.change(&self.server, |s| {
            s.actions = s.actions.saturating_sub(1);
            s.last_action = Some(Instant::now());
        });
    }
}

/// One folder read of a background scan.
struct Turn {
    traffic: Traffic,
    server: String,
}

impl Drop for Turn {
    fn drop(&mut self) {
        self.traffic.change(&self.server, |s| s.scanning = false);
    }
}

/// A backend whose folder reads wait for the user's work.
struct Polite {
    vfs: Arc<dyn Vfs>,
    traffic: Traffic,
    server: String,
    ended: Box<dyn Fn() -> bool + Send + Sync>,
    waited: Arc<Mutex<Duration>>,
}

impl Vfs for Polite {
    fn scheme(&self) -> Scheme {
        self.vfs.scheme()
    }
    fn read_dir(&self, uri: &VfsUri) -> Result<Vec<Entry>, FmError> {
        // The folder the user just opened is counted at once: nobody has to wait for that.
        if let Some(listed) = self.vfs.listed_just_now(uri) {
            return Ok(listed);
        }
        loop {
            let asked = Instant::now();
            let turn = self.traffic.turn(&self.server, &*self.ended);
            *self.waited.lock().unwrap_or_else(PoisonError::into_inner) += asked.elapsed();
            let _turn = turn.ok_or(FmError::Cancelled)?;
            // A phone stops half-way a folder when the user wants something: then it waits
            // for its turn again and goes on.
            let gave_way = AtomicBool::new(false);
            let stop = || {
                let wanted = self.traffic.in_use(&self.server);
                gave_way.store(wanted, Ordering::Relaxed);
                wanted || (self.ended)()
            };
            match self.vfs.read_dir_aside(uri, &stop) {
                Err(FmError::Cancelled) if gave_way.load(Ordering::Relaxed) => {}
                listed => return listed,
            }
        }
    }
    fn stat(&self, uri: &VfsUri) -> Result<Entry, FmError> {
        self.vfs.stat(uri)
    }
    fn open_read(&self, uri: &VfsUri) -> Result<Box<dyn Read + Send>, FmError> {
        self.vfs.open_read(uri)
    }
    fn open_write(&self, uri: &VfsUri, opts: WriteOpts) -> Result<Box<dyn Write + Send>, FmError> {
        self.vfs.open_write(uri, opts)
    }
    fn create_dir(&self, uri: &VfsUri) -> Result<(), FmError> {
        self.vfs.create_dir(uri)
    }
    fn remove(&self, uri: &VfsUri) -> Result<(), FmError> {
        self.vfs.remove(uri)
    }
    fn rename(&self, from: &VfsUri, to: &VfsUri) -> Result<(), FmError> {
        self.vfs.rename(from, to)
    }
    fn same_device(&self, a: &VfsUri, b: &VfsUri) -> bool {
        self.vfs.same_device(a, b)
    }
    fn space(&self, uri: &VfsUri) -> Result<Option<SpaceInfo>, FmError> {
        self.vfs.space(uri)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fm_testkit::MemFs;

    fn uri(u: &str) -> VfsUri {
        VfsUri::parse(u).expect("uri")
    }

    const NAS: &str = "sftp://me@nas/r";

    /// Whether a scan of `at` may read a folder within a moment.
    fn free(t: &Traffic, at: &str) -> bool {
        let Some(server) = server_of(&uri(at)) else {
            return true;
        };
        let until = Instant::now() + Duration::from_millis(120);
        t.turn(&server, &|| Instant::now() >= until).is_some()
    }

    #[test]
    fn a_job_keeps_scans_off_its_servers_only() {
        let t = Traffic::default();
        let job = t.job(&[uri(NAS), uri("smb://box/share/a"), uri("file:///tmp")]);
        assert!(!free(&t, NAS) && !free(&t, "smb://box/other"));
        assert!(free(&t, "sftp://me@elsewhere/r") && free(&t, "sftp://you@nas/r"));
        assert!(t.job_running(&uri(NAS)) && !t.job_running(&uri("file:///tmp")));
        drop(job);
        assert!(free(&t, NAS) && !t.job_running(&uri(NAS)));
    }

    #[test]
    fn two_jobs_are_counted_and_a_parked_one_steps_aside() {
        let t = Traffic::default();
        let (a, b) = (t.job(&[uri(NAS)]), t.job(&[uri(NAS)]));
        drop(b);
        assert!(!free(&t, NAS));
        assert!(a.aside(|| free(&t, NAS)));
        assert!(!free(&t, NAS));
        drop(a);
        assert!(free(&t, NAS));
    }

    #[test]
    fn a_panicking_job_leaves_no_server_busy() {
        let t = Traffic::default();
        for parked in [false, true] {
            let mine = t.clone();
            let ended = std::thread::spawn(move || {
                let job = mine.job(&[uri(NAS)]);
                if parked {
                    job.aside(|| panic!("while parked"));
                }
                panic!("while working");
            })
            .join();
            assert!(ended.is_err());
            assert!(free(&t, NAS));
        }
    }

    #[test]
    fn a_short_action_lingers() {
        let t = Traffic::default();
        assert!(t.action(&uri("file:///tmp")).is_none());
        let action = t.action(&uri(NAS));
        assert!(action.is_some() && !free(&t, NAS));
        assert!(!t.job_running(&uri(NAS)), "nothing to tell the user");
        drop(action);
        assert!(!free(&t, NAS));
        std::thread::sleep(LINGER);
        assert!(free(&t, NAS));
    }

    #[test]
    fn scans_of_a_server_take_turns() {
        let t = Traffic::default();
        let server = server_of(&uri(NAS)).expect("server");
        let turn = t.turn(&server, &|| false);
        assert!(!free(&t, NAS));
        drop(turn);
        assert!(free(&t, NAS));
    }

    #[test]
    fn a_waiting_scan_ends_when_it_is_not_wanted_and_its_wait_is_known() {
        let mem = MemFs::new().with_scheme(Scheme::Sftp);
        mem.mkdirs_str("/r").expect("dirs");
        let t = Traffic::default();
        let (ended, waited) = (Arc::new(AtomicBool::new(false)), Arc::default());
        let stop = ended.clone();
        let vfs = t.polite(
            Arc::new(mem),
            &uri(NAS),
            move || stop.load(Ordering::Relaxed),
            Arc::clone(&waited),
        );
        let job = t.job(&[uri(NAS)]);
        let scan = std::thread::spawn(move || vfs.read_dir(&uri(NAS)));
        std::thread::sleep(Duration::from_millis(100));
        assert!(!scan.is_finished());
        ended.store(true, Ordering::Relaxed);
        let result = scan.join().expect("scan");
        assert!(matches!(result, Err(FmError::Cancelled)));
        assert!(*waited.lock().expect("waited") >= Duration::from_millis(50));
        drop(job);
    }

    #[test]
    fn servers_not_in_use_are_forgotten() {
        let t = Traffic::default();
        for i in 0..50 {
            drop(t.job(&[uri(&format!("sftp://h{i}/r"))]));
        }
        assert!(t.lock().len() <= 1);
    }

    /// A session with `/r` on a server (`a.bin`, and `in/a.bin` in its way); reads of files
    /// wait for the returned gate.
    fn session() -> (crate::Session, VfsUri, Arc<AtomicBool>) {
        let mem = MemFs::new().with_scheme(Scheme::Sftp);
        let at = uri(NAS);
        mem.mkdirs(&at.join("in").expect("uri")).expect("dirs");
        mem.mkdirs(&at.join("empty").expect("uri")).expect("dirs");
        for name in ["a.bin", "in/a.bin"] {
            mem.put_file(&uri(&format!("{NAS}/{name}")), b"12345")
                .expect("file");
        }
        let fs = fm_testkit::FaultFs::new(mem);
        let gate = Arc::new(AtomicBool::new(false));
        let open = gate.clone();
        fs.faults().read_hook = Some(Arc::new(move || {
            let deadline = Instant::now() + Duration::from_secs(10);
            while !open.load(Ordering::Relaxed) && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(2));
            }
        }));
        let mut s = crate::Session::new().expect("session");
        s.backends.register_at(at.authority(), Arc::new(fs));
        (s, at, gate)
    }

    fn until(s: &mut crate::Session, what: &str, done: impl Fn(&crate::Session) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !done(s) {
            assert!(Instant::now() < deadline, "timed out: {what}");
            s.poll();
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn copy(at: &VfsUri, to: &str) -> crate::fileops::OpRequest {
        crate::fileops::OpRequest::Copy {
            sources: vec![at.join("a.bin").expect("uri")],
            dest: at.join(to).expect("uri"),
            policy: fm_ops::ConflictPolicy::Ask,
        }
    }

    #[test]
    fn a_copy_pauses_scans_until_it_ends_or_is_cancelled() {
        for cancel in [false, true] {
            let (mut s, at, gate) = session();
            assert!(!s.scans_paused(&at));
            let id = s.submit_op(copy(&at, "empty")).expect("copy");
            until(&mut s, "copying", |s| s.scans_paused(&at));
            if cancel {
                s.cancel_op(id).expect("cancel");
            }
            gate.store(true, Ordering::Relaxed);
            until(&mut s, "the end", |s| !s.scans_paused(&at));
            assert!(!s.scans_paused(&uri("file:///r")));
        }
    }

    #[test]
    fn a_copy_that_waits_for_an_answer_pauses_nothing() {
        let (mut s, at, gate) = session();
        gate.store(true, Ordering::Relaxed);
        let id = s.submit_op(copy(&at, "in")).expect("copy");
        let asks = |s: &crate::Session| s.fileops.get(id).is_some_and(|j| j.conflict.is_some());
        until(&mut s, "the question", asks);
        until(&mut s, "scans may go on", |s| !s.scans_paused(&at));
        let skip = fm_ops::Decision {
            choice: fm_ops::Choice::Skip,
            apply_to_all: false,
        };
        s.resolve_conflict(id, skip).expect("answer");
        until(&mut s, "the end", |s| {
            s.fileops.get(id).is_none_or(|j| j.state.is_finished())
        });
        assert!(!s.scans_paused(&at));
    }

    #[test]
    fn opening_a_folder_goes_before_a_scan() {
        let (mut s, at, _gate) = session();
        s.submit_read(at.clone()).expect("read");
        assert!(!free(s.contents.summaries.traffic(), NAS));
        assert!(!s.scans_paused(&at), "too short to mention");
    }
}
