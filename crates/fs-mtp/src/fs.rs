//! The `Vfs` over MTP: `mtp://<device>/<storage>/<path>`.
//!
//! One [`MtpFs`] serves every phone. A phone is opened on first use (through the
//! [`Connector`]) and kept until it fails with "disconnected". Each phone has one session
//! behind a mutex: MTP runs one transaction at a time. Paths are resolved to object handles
//! through a per-folder listing cache that our own operations keep up to date and that
//! `read_dir` always refreshes.
//!
//! Reads of large files stream from a worker thread through a bounded channel (at most
//! [`QUEUE`] buffers of [`CHUNK`] bytes), in parts of [`PART`] bytes so a listing can run
//! between them. Writes with a known size stream the same way the other direction; without a
//! size they are held in memory (at most [`MAX_SPOOL`]) and sent at `flush`. Dropping a reader
//! cancels its transfer; dropping an unfinished writer leaves no file on the phone.

use std::collections::{HashMap, HashSet};
use std::io::{self, Cursor, Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime};

use fm_vfs::{
    Entry, EntryKind, FmError, MAX_DIR_ENTRIES, Scheme, SpaceInfo, Vfs, VfsUri, WriteOpts,
};

use crate::dataset::StorageInfo;
use crate::device::{Device, Id, Interrupt, Item, Place, Progress};
use crate::events::{Changed, Changes, RawSink};
use crate::ops::rc;
use crate::session::{CHUNK, MtpError, Session, Transport, TransportError, never};

mod fast;

pub use fast::{AdbConnector, FastPath, PRIMARY_ROOT};

const SCHEME: &str = "mtp";
/// Files up to this size are read in one transaction straight into memory.
const SMALL: u64 = 4 << 20;
/// Large reads are split into parts of this size.
const PART: u32 = 32 << 20;
/// Buffers queued between a transfer thread and its reader or writer.
const QUEUE: usize = 8;
/// A transfer whose phone moves no data for this long is stopped (devices that can be
/// interrupted: Windows). Generous, so a phone finishing a large file is not cut off.
const STALL: Duration = Duration::from_secs(60);

/// A phone set to charge only, with USB debugging on.
pub const CHARGING_ONLY: &str = "The phone is set to charge only. On the phone, tap the USB \
     notification and choose File transfer, or turn on Fast transfers (USB debugging) in the \
     phone's menu in the sidebar";

/// How long a phone held by another program is not tried again.
const BUSY_AGAIN: Duration = Duration::from_secs(3);
/// The same for one set to charge only: no other program is in the way, and the user is
/// about to change it.
const CHARGING_AGAIN: Duration = Duration::from_millis(900);

/// Added to "… has the phone open" while fast transfers are off: USB debugging is a
/// separate connection, which works beside the other program.
const USE_ANYWAY: &str = "To use it here as well, turn on Fast transfers (USB debugging) \
     in the phone's menu in the sidebar";
/// Most data held for a write whose size was not given.
pub const MAX_SPOOL: usize = 64 << 20;
/// Folders kept in the listing cache of one phone.
const CACHED_FOLDERS: usize = 256;

/// How long a listing is trusted to say a name is free or missing. Within it, copying many
/// files into a folder does not list that folder again for every file (it did: a 250-photo
/// upload listed the growing folder 500 times). Changes made on the phone itself meanwhile
/// show at the next listing; `read_dir` always lists.
const FRESH: Duration = Duration::from_secs(10);

/// How often [`MtpFs::check`] reads a folder in full although its object ids are the same
/// (a file that changed size keeps its id).
const FULL_EVERY: Duration = Duration::from_secs(60);
/// A folder that is slow to list is read in full at most this fraction of the time.
const FULL_SHARE: u32 = 20;

/// New and changed files a check asks about one by one; with more, it lists the folder.
const FEW: usize = 16;

/// A background listing asks about this many objects at a time and then looks whether the
/// user wants the phone: at most about a quarter of a second (8 to 15 ms an object on a Pixel
/// 7 over Windows Portable Devices, where a folder of 5 000 photos takes over a minute).
const ASIDE: usize = 16;
/// How often a call that lists a folder's ids (5 s for a large one) looks whether it should
/// still go on, on devices whose calls can be interrupted. WPD takes the interrupt but, on a
/// Pixel 7 (2027-01), returns only once it has the whole list.
const LOOK: Duration = Duration::from_millis(30);
/// Interrupted background listings kept per phone, and how long they can go on.
const PARTS: usize = 8;
const PART_KEPT: Duration = Duration::from_secs(600);

/// What a phone that shows no storages is asked for.
pub const UNLOCK: &str = "Unlock your phone to allow access";

/// Whether a failed listing with this `message` opens by itself once the phone is ready:
/// unlocked, set to File transfer, connected again (it drops off USB for a moment when its
/// USB mode changes), or let go by another program.
pub fn opens_later(message: &str) -> bool {
    [
        UNLOCK,
        CHARGING_ONLY,
        "disconnected",
        "has the phone open",
        "nother program is using the phone",
    ]
    .iter()
    .any(|m| message.contains(m))
}

/// Whether `message` says the phone is gone, perhaps only while its USB mode changes.
pub fn says_disconnected(message: &str) -> bool {
    message.contains("disconnected")
}

/// A folder's children as last listed, when, and how long that took.
#[derive(Clone)]
struct Listing {
    at: Instant,
    took: Duration,
    items: Vec<Item>,
    /// Files in it changed that could not be kept apart: list it again.
    old: bool,
    /// Listed files the phone reported as changed.
    changed: HashSet<Id>,
}

/// A background listing under way: what is known of the folder's objects so far (`None`: gone,
/// or without a usable name).
struct Part {
    at: Instant,
    took: Duration,
    done: HashMap<Id, Option<Item>>,
}

/// Opens a phone by device key.
pub type Connector = Box<dyn Fn(&str) -> Result<Box<dyn Device>, MtpError> + Send + Sync>;

/// Opens the MTP transport to a phone by device key (a session is opened over it).
pub type TransportConnector =
    Box<dyn Fn(&str) -> Result<Box<dyn Transport>, TransportError> + Send + Sync>;

impl Transport for Box<dyn Transport> {
    fn send(&mut self, bytes: &[u8], end: bool) -> Result<(), TransportError> {
        (**self).send(bytes, end)
    }
    fn receive(&mut self, buf: &mut [u8]) -> Result<usize, TransportError> {
        (**self).receive(buf)
    }
    fn cancel(&mut self, transaction: u32) -> Result<(), TransportError> {
        (**self).cancel(transaction)
    }
    fn discard_stale(&mut self, quiet: Duration) {
        (**self).discard_stale(quiet);
    }
    fn listen(&mut self, sink: RawSink) {
        (**self).listen(sink);
    }
}

/// The device key for a USB identity (`vendor-product-serial`): 16 lowercase hex digits
/// (FNV-1a), stable across plug-ins, not a secret. A phone reports another product id in
/// each USB mode (Pixel: File transfer, File transfer + debugging, Charging + debugging),
/// so the key is vendor and serial, any case; without a serial, vendor and product.
pub fn device_key(identity: &str) -> String {
    let lower = identity.to_lowercase();
    let mut parts = lower.splitn(3, '-');
    let basis = match (parts.next(), parts.next(), parts.next()) {
        (Some(vid), Some(_), Some(serial)) if !serial.is_empty() => format!("{vid}-{serial}"),
        _ => lower.clone(),
    };
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in basis.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{h:016x}")
}

/// `identity` (`vid-pid-serial`, lowercase) with a real serial. Windows names the MTP
/// function of a composite phone (MTP plus ADB, while USB debugging is on) by an instance
/// id such as `7&36bb9aa7&0&0000`, not by the serial: that takes the serial of the one
/// connected USB device in `usb` (identities of devices that report a serial) with the
/// same vendor and product. Unchanged when that is not exactly one device (two phones of
/// one model both debugging): such a phone keeps working, without the fast path.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn real_identity(identity: &str, usb: &[String]) -> String {
    let mut parts = identity.splitn(3, '-');
    let (Some(vid), Some(pid), Some(serial)) = (parts.next(), parts.next(), parts.next()) else {
        return identity.to_owned();
    };
    if !serial.contains('&') {
        return identity.to_owned();
    }
    let prefix = format!("{vid}-{pid}-");
    let mut same = usb.iter().map(|u| u.to_lowercase()).filter(|u| {
        u.strip_prefix(&prefix)
            .is_some_and(|s| !s.is_empty() && !s.contains('&'))
    });
    match (same.next(), same.next()) {
        (Some(one), None) => one,
        _ => identity.to_owned(),
    }
}

struct Store {
    name: String,
    id: Id,
    info: StorageInfo,
}

struct Phone {
    /// Its device key, for the Console's lines.
    key: String,
    session: Box<dyn Device>,
    interrupt: Option<Interrupt>,
    stall: Duration,
    /// Every call that is not a streamed transfer (listings, small reads, spooled writes,
    /// renames): watched like a transfer, with progress reported by the device itself.
    calls: Flight,
    /// The session failed (disconnected, or stopped responding); the next use opens a new
    /// one.
    broken: bool,
    /// It failed by not responding: the next use resets the phone first.
    stuck: bool,
    stores: Vec<Store>,
    /// Folder path → its children as last listed, kept up to date by our own changes.
    folders: HashMap<String, Listing>,
    /// Folder path → its background listing that has not ended.
    parts: HashMap<String, Part>,
}

type Shared = Arc<Mutex<Phone>>;

/// The phones (device keys) the user waits for: background calls let those go first. A plain
/// lock does not, so a folder could wait for thumbnail after thumbnail.
#[derive(Default)]
struct Urgent(Mutex<HashMap<String, usize>>, Condvar);

/// The user waits for a phone until this is dropped.
struct Waiting<'a>(&'a Urgent, String);

impl Urgent {
    fn hold(&self, key: &str) -> Waiting<'_> {
        *lock(&self.0).entry(key.to_owned()).or_default() += 1;
        Waiting(self, key.to_owned())
    }

    /// Wait until the user wants nothing from phone `key`.
    fn give_way(&self, key: &str) {
        let mut g = lock(&self.0);
        while g.contains_key(key) {
            g = self.1.wait(g).unwrap_or_else(PoisonError::into_inner);
        }
    }
}

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        let mut g = lock(&self.0.0);
        if let Some(n) = g.get_mut(&self.1) {
            *n = n.saturating_sub(1);
            if *n == 0 {
                g.remove(&self.1);
            }
        }
        self.0.1.notify_all();
    }
}

/// Who a call to the phone is for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum For {
    User,
    Background,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A reader's or writer's transfer: whether it is talking to the phone right now, and when
/// the phone last moved data, so dropping the transfer can stop that call (and only that
/// call), and a [watchdog](Flight::watch) can stop a phone that went silent.
///
/// The transfer thread enters while it holds the phone's lock and leaves before releasing
/// it. Interrupts are sent while holding the flight's own lock, so the transfer cannot end
/// and another caller's operation start in between: an interrupt never hits a listing that
/// happens to run between two parts.
#[derive(Clone, Default)]
struct Flight(Arc<(Mutex<FlightState>, Condvar)>);

#[derive(Default)]
struct FlightState {
    /// Holding the phone, in a transfer call.
    active: bool,
    /// Waiting on our own side (a slow reader or writer), not on the phone.
    paused: bool,
    /// When the phone last moved data (or the transfer last resumed).
    last: Option<Instant>,
    /// The watchdog gave up on the phone.
    stalled: bool,
    /// The transfer thread ended; the watchdog may stop.
    done: bool,
}

struct InFlight<'a>(&'a Flight);

impl Drop for InFlight<'_> {
    fn drop(&mut self) {
        lock(&self.0.0.0).active = false;
    }
}

/// Time spent waiting on our side; the phone is not to blame for it.
struct Paused<'a>(&'a Flight);

impl Drop for Paused<'_> {
    fn drop(&mut self) {
        let mut g = lock(&self.0.0.0);
        g.paused = false;
        g.last = Some(Instant::now());
    }
}

/// Marks the transfer thread's end, however it ends.
struct Landed(Flight);

impl Drop for Landed {
    fn drop(&mut self) {
        let (m, cv) = &*self.0.0;
        lock(m).done = true;
        cv.notify_all();
    }
}

impl Flight {
    /// Mark the transfer active; hold the result no longer than the phone's lock (declare it
    /// after the lock guard, so it drops first).
    fn enter(&self) -> InFlight<'_> {
        let mut g = lock(&self.0.0);
        g.active = true;
        g.stalled = false;
        g.last = Some(Instant::now());
        InFlight(self)
    }

    /// The phone moved data.
    fn touch(&self) {
        lock(&self.0.0).last = Some(Instant::now());
    }

    fn pause(&self) -> Paused<'_> {
        lock(&self.0.0).paused = true;
        Paused(self)
    }

    fn stalled(&self) -> bool {
        lock(&self.0.0).stalled
    }

    #[cfg(test)]
    fn active(&self) -> bool {
        lock(&self.0.0).active
    }

    fn abort(&self, interrupt: Option<&Interrupt>) {
        let g = lock(&self.0.0);
        if g.active
            && let Some(stop) = interrupt
        {
            stop();
        }
    }

    /// Watch until the transfer's thread ends, or everything holding the flight is gone (a
    /// phone's call flight lives as long as the phone): when the phone answers nothing for
    /// `limit` while a call holds it, interrupt the call. Only for devices that can be
    /// interrupted; USB transfers time out in the transport.
    fn watch(&self, interrupt: Interrupt, limit: Duration, key: String) {
        let flight: Weak<(Mutex<FlightState>, Condvar)> = Arc::downgrade(&self.0);
        let tick = (limit / 4).clamp(Duration::from_millis(10), Duration::from_secs(1));
        let _ = std::thread::Builder::new()
            .name("fm-mtp-watch".into())
            .spawn(move || {
                while let Some(f) = flight.upgrade() {
                    let (m, cv) = &*f;
                    let mut g = lock(m);
                    if g.done {
                        return;
                    }
                    let silent = g.last.is_some_and(|t| t.elapsed() >= limit);
                    if g.active && !g.paused && !g.stalled && silent {
                        g.stalled = true;
                        // Interrupt outside the lock: a wedged driver may block in its
                        // cancel, and the transfer must still be able to report the stall.
                        drop(g);
                        crate::log::warn(&key, || {
                            format!("no answer for {} s; interrupting the call", limit.as_secs())
                        });
                        interrupt();
                        continue;
                    }
                    // The strong reference lasts one tick, so the thread ends within a
                    // tick of the flight's last holder going away.
                    drop(cv.wait_timeout(g, tick));
                }
            });
    }
}

/// Run `f` on the phone as one watched call: a phone that answers nothing for the stall
/// limit is interrupted and the call reports so.
fn watched<R>(
    p: &mut Phone,
    f: impl FnOnce(&mut Phone) -> Result<R, FmError>,
) -> Result<R, FmError> {
    let calls = p.calls.clone();
    let result = {
        let _call = calls.enter();
        f(p)
    };
    match result {
        Err(_) if calls.stalled() => Err(stalled_error()),
        other => other,
    }
}

const STALLED: &str = "The phone stopped responding";

/// What a released phone says until the user opens it again.
const RELEASED: &str = "The phone was released. Open it from Devices to connect again";

/// Longest a release waits for a call in progress to end.
const RELEASE_WAIT: Duration = Duration::from_secs(3);

/// What a transfer the watchdog stopped reports.
fn stalled_error() -> FmError {
    FmError::backend(
        SCHEME,
        format!("{STALLED}. Check that it is unlocked and still connected, then try again"),
    )
}

/// Every phone, as one backend for the `mtp` scheme.
pub struct MtpFs {
    connect: Connector,
    stall: Duration,
    full_every: Duration,
    phones: Mutex<HashMap<String, Shared>>,
    fast: Arc<fast::Fast>,
    /// Folders changed over ADB, whose MTP listings are out of date.
    stale: Arc<Mutex<Stale>>,
    /// Phones another program held at the last try, when, and the message.
    busy: Mutex<HashMap<String, (Instant, String)>>,
    reset: Option<Resetter>,
    /// Phones the user released: not opened again (by thumbnails, previews, queued
    /// listings) until [`MtpFs::reopen`].
    released: Mutex<HashSet<String>>,
    /// What phones reported and no check has handled yet.
    changes: Arc<Changes>,
    urgent: Urgent,
    /// List every folder in parts, whatever the device prefers.
    in_parts: bool,
}

/// Resets a phone by device key, and waits for it to come back.
pub type Resetter = Box<dyn Fn(&str) + Send + Sync>;

/// Per phone (device key): folders whose cached MTP listing is out of date; `None` when
/// there were too many to track, and every listing is.
#[derive(Default)]
struct Stale(HashMap<String, Option<Vec<VfsUri>>>);

/// Most changed folders tracked per phone.
const STALE_MAX: usize = 1024;

impl Stale {
    fn add(&mut self, uri: &VfsUri) {
        let Some(key) = uri.mtp_device() else {
            return;
        };
        let e = self
            .0
            .entry(key.to_owned())
            .or_insert_with(|| Some(Vec::new()));
        if let Some(list) = e {
            if list.len() >= STALE_MAX {
                *e = None;
            } else {
                list.push(uri.clone());
            }
        }
    }

    fn apply(&mut self, key: &str, p: &mut Phone) {
        match self.0.remove(key) {
            Some(Some(list)) => list.iter().for_each(|u| p.invalidate(u)),
            Some(None) => p.folders.clear(),
            None => {}
        }
    }
}

/// A connected phone, for Devices.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PhoneInfo {
    pub key: String,
    pub name: String,
}

/// Connected phones: over USB on Linux and macOS, through Windows Portable Devices on
/// Windows.
pub fn phones() -> Result<Vec<PhoneInfo>, FmError> {
    #[cfg(windows)]
    {
        crate::wpd::phones()
    }
    #[cfg(not(windows))]
    {
        let found =
            crate::usb::candidates().map_err(|e| FmError::backend(SCHEME, e.to_string()))?;
        let mut list: Vec<PhoneInfo> = found
            .iter()
            .map(|c| PhoneInfo {
                key: device_key(&c.key()),
                name: c.name(),
            })
            .collect();
        add_charging_only(&mut list);
        named(&list);
        Ok(list)
    }
}

/// Remember the phones' names for the Console's lines.
pub(crate) fn named(list: &[PhoneInfo]) {
    for p in list {
        crate::log::name(&p.key, &p.name);
    }
}

/// Phones with USB debugging but no File transfer (set to charge only): usable through
/// fast transfers, so listed too.
pub(crate) fn add_charging_only(list: &mut Vec<PhoneInfo>) {
    for c in crate::usb::adb_candidates().unwrap_or_default() {
        let key = device_key(&c.key());
        if !list.iter().any(|p| p.key == key) {
            list.push(PhoneInfo {
                key,
                name: c.name(),
            });
        }
    }
}

/// Whether phone `key` is connected with USB debugging but without File transfer.
fn charging_only(key: &str) -> bool {
    let has = |found: Result<Vec<crate::usb::Candidate>, TransportError>| {
        found
            .unwrap_or_default()
            .iter()
            .any(|c| device_key(&c.key()) == key)
    };
    has(crate::usb::adb_candidates()) && !has(crate::usb::candidates())
}

impl Default for MtpFs {
    fn default() -> Self {
        Self::system()
    }
}

impl MtpFs {
    /// Phones the way this OS offers them: Windows Portable Devices on Windows, USB
    /// elsewhere; with the ADB fast path over USB for phones it is switched on for.
    pub fn system() -> Self {
        #[cfg(windows)]
        let fs = Self::with_connector(Box::new(crate::wpd::open));
        #[cfg(not(windows))]
        let fs = Self::usb();
        fs.with_adb(Self::usb_adb())
    }

    /// Phones over USB, with our own MTP session; a phone that stopped responding is
    /// reset (like plugging it in again) before it is opened again.
    pub fn usb() -> Self {
        Self::with_transport(Box::new(|key| {
            let found = crate::usb::candidates()?;
            let c = found
                .iter()
                .find(|c| device_key(&c.key()) == key)
                .ok_or(TransportError::Disconnected)?;
            Ok(Box::new(crate::usb::UsbTransport::open(c)?) as Box<dyn Transport>)
        }))
        .with_reset(Box::new(|key| {
            crate::usb::reset(|c| device_key(&c.key()) == key);
        }))
    }

    /// How to reset a phone that stopped responding (by device key). Without one, such a
    /// phone is only opened again.
    pub fn with_reset(mut self, reset: Resetter) -> Self {
        self.reset = Some(reset);
        self
    }

    /// Phones over MTP transports from `connect`, each with an MTP session.
    pub fn with_transport(connect: TransportConnector) -> Self {
        Self::with_connector(Box::new(move |key| {
            let t = connect(key)?;
            Ok(Box::new(Session::open(t)?) as Box<dyn Device>)
        }))
    }

    pub fn with_connector(connect: Connector) -> Self {
        Self {
            connect,
            stall: STALL,
            full_every: FULL_EVERY,
            phones: Mutex::new(HashMap::new()),
            fast: Arc::new(fast::Fast::new(None)),
            busy: Mutex::new(HashMap::new()),
            reset: None,
            released: Mutex::new(HashSet::new()),
            changes: Arc::default(),
            urgent: Urgent::default(),
            in_parts: false,
            stale: Arc::new(Mutex::new(Stale::default())),
        }
    }

    fn phone(&self, uri: &VfsUri) -> Result<Shared, FmError> {
        let key = uri
            .mtp_device()
            .ok_or_else(|| FmError::invalid_uri(uri.to_string()))?;
        if lock(&self.released).contains(key) {
            return Err(FmError::backend(SCHEME, RELEASED.to_owned()));
        }
        let mut phones = self.phones.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(p) = phones.get(key) {
            let (broken, stuck) = {
                let p = lock(p);
                (p.broken, p.stuck)
            };
            if !broken {
                return Ok(Arc::clone(p));
            }
            phones.remove(key);
            // A phone that stopped answering stays silent until it is reconnected (a Pixel
            // 7 after an interrupted transfer): reset it, as unplugging it would.
            if stuck && let Some(reset) = &self.reset {
                crate::log::warn(key, || {
                    "it stopped responding; resetting its USB connection".into()
                });
                let started = Instant::now();
                reset(key);
                crate::log::info(key, || {
                    format!("USB connection reset ({})", secs(started.elapsed()))
                });
            }
        }
        if let Some(why) = self.refused(key) {
            return Err(why);
        }
        // Asked again every few seconds while a pane waits for it: said once.
        let last = lock(&self.busy).get(key).map(|(_, why)| why.clone());
        if last.is_none() {
            crate::log::phone(crate::log::LogLevel::Debug, key, || {
                "opening File transfer (MTP)".into()
            });
        }
        let started = Instant::now();
        let mut session = match (self.connect)(key) {
            Ok(s) => s,
            Err(e) => {
                let mut busy = matches!(e, MtpError::Transport(TransportError::Busy(_)));
                let mut why = map(e, "");
                let charging = !busy && charging_only(key);
                if charging {
                    why = FmError::backend(SCHEME, CHARGING_ONLY.to_owned());
                    busy = true;
                }
                if busy {
                    if !charging
                        && self.fast_off(key)
                        && let FmError::Backend { message, .. } = &why
                    {
                        why = FmError::backend(SCHEME, format!("{message}. {USE_ANYWAY}"));
                    }
                    if let FmError::Backend { message, .. } = &why {
                        lock(&self.busy).insert(key.to_owned(), (Instant::now(), message.clone()));
                    }
                }
                let level = if busy {
                    crate::log::LogLevel::Warn
                } else {
                    crate::log::LogLevel::Error
                };
                if last != Some(plain(&why)) {
                    crate::log::phone(level, key, || {
                        format!("File transfer (MTP) not opened: {}", plain(&why))
                    });
                }
                return Err(why);
            }
        };
        lock(&self.busy).remove(key);
        crate::log::info(key, || {
            format!(
                "File transfer (MTP) connected ({})",
                secs(started.elapsed())
            )
        });
        let interrupt = session.interrupter();
        let calls = Flight::default();
        if let Some(stop) = &interrupt {
            let seen = Arc::downgrade(&calls.0);
            let hook: Progress = Arc::new(move || {
                if let Some(f) = seen.upgrade() {
                    lock(&f.0).last = Some(Instant::now());
                }
            });
            session.set_progress(hook);
            calls.watch(Arc::clone(stop), self.stall, key.to_owned());
        }
        let changes = Arc::downgrade(&self.changes);
        let from = key.to_owned();
        let first = std::sync::Once::new();
        session.listen(Arc::new(move |event| {
            first.call_once(|| {
                crate::log::phone(crate::log::LogLevel::Debug, &from, || {
                    "it reports changes by itself".into()
                });
            });
            if let Some(c) = changes.upgrade() {
                c.note(&from, event);
            }
        }));
        let phone = Arc::new(Mutex::new(Phone {
            key: key.to_owned(),
            interrupt,
            stall: self.stall,
            calls,
            broken: false,
            stuck: false,
            session,
            stores: Vec::new(),
            folders: HashMap::new(),
            parts: HashMap::new(),
        }));
        phones.insert(key.to_owned(), Arc::clone(&phone));
        Ok(phone)
    }

    /// A recent "another program holds it" for phone `key`, still standing: not asked again
    /// for every thumbnail and listing.
    fn refused(&self, key: &str) -> Option<FmError> {
        match lock(&self.busy).get(key) {
            Some((at, why))
                if at.elapsed()
                    < if why == CHARGING_ONLY {
                        CHARGING_AGAIN
                    } else {
                        BUSY_AGAIN
                    } =>
            {
                Some(FmError::backend(SCHEME, why.clone()))
            }
            _ => None,
        }
    }

    /// Stop transfers whose phone moves no data for `limit` (default one minute).
    pub fn stall_after(mut self, limit: Duration) -> Self {
        self.stall = limit.max(Duration::from_millis(10));
        self
    }

    /// List folders the user opens in parts too, as on Windows ([`Device::lists_in_parts`]).
    pub fn list_in_parts(mut self) -> Self {
        self.in_parts = true;
        self
    }

    /// How often [`MtpFs::check`] reads a folder in full (default one minute).
    pub fn full_check_every(mut self, every: Duration) -> Self {
        self.full_every = every;
        self
    }

    /// Call `wake` when a phone reports a change (from any thread).
    pub fn set_waker(&self, wake: impl Fn() + Send + Sync + 'static) {
        self.changes.set_waker(Arc::new(wake));
    }

    /// The phones (device keys) that reported a change since the last call.
    pub fn take_changed(&self) -> Vec<String> {
        self.changes.hinted()
    }

    /// The entries of `uri` for a background refresh: asks the phone for the folder's object
    /// ids (one request) and then only about new files and those it reported as changed. It
    /// lists the folder in full when there are many of them, or when the last listing is
    /// old; that gives way to the user like [`Vfs::read_dir_aside`]. A folder that is gone is
    /// looked up once more by name.
    pub fn check(
        &self,
        uri: &VfsUri,
        stop: &(dyn Fn() -> bool + Sync),
    ) -> Result<Vec<Entry>, FmError> {
        if segments(uri).is_empty() {
            return self.read_dir(uri);
        }
        if let Some(listed) = self.fast_read_dir(uri) {
            return listed;
        }
        let known = self.call(For::Background, uri, |p| {
            p.note_changed(self.changes.take(&p.key));
            match p.check(uri, self.full_every) {
                Err(FmError::NotFound(_)) => {
                    p.folders.clear();
                    p.check(uri, self.full_every)
                }
                other => other,
            }
        })?;
        match known {
            Some(entries) => Ok(entries),
            None => self.list_aside(uri, stop, For::Background),
        }
    }

    /// List `uri` a few objects at a time, leaving the phone to others in between.
    fn list_aside(
        &self,
        uri: &VfsUri,
        stop: &(dyn Fn() -> bool + Sync),
        who: For,
    ) -> Result<Vec<Entry>, FmError> {
        // Finding a folder needs the listings of those above it, which may be large too.
        let mut above = Vec::new();
        let mut cur = uri.parent();
        while let Some(u) = cur.filter(|u| !segments(u).is_empty()) {
            cur = u.parent();
            above.push(u);
        }
        let missing = self.call(who, uri, |p| {
            above.retain(|u| !p.folders.contains_key(u.path_str()));
            Ok(above)
        })?;
        for folder in missing.iter().rev() {
            self.list_parts(folder, stop, who)?;
        }
        self.list_parts(uri, stop, who)
    }

    fn list_parts(
        &self,
        uri: &VfsUri,
        stop: &(dyn Fn() -> bool + Sync),
        who: For,
    ) -> Result<Vec<Entry>, FmError> {
        // The user gets what the phone has now, not what an earlier listing said.
        let reuse = (who == For::Background).then_some(self.full_every);
        let ids = loop {
            if stop() {
                return Err(FmError::Cancelled);
            }
            let begun = self.call(who, uri, |p| {
                p.note_changed(self.changes.take(&p.key));
                p.begin_part(uri, reuse, stop)
            });
            match begun {
                // Interrupted for somebody who is gone again.
                Err(FmError::Cancelled) => {}
                other => break other?,
            }
        };
        loop {
            let missing = self.call(who, uri, |p| Ok(p.missing(uri.path_str(), &ids)))?;
            if missing.is_empty() {
                return self.call(who, uri, |p| {
                    Ok(entries(uri, &p.end_part(uri.path_str(), &ids)))
                });
            }
            for some in missing.chunks(ASIDE) {
                if stop() {
                    return Err(FmError::Cancelled);
                }
                self.call(who, uri, |p| p.read_part(uri.path_str(), some))?;
            }
        }
    }

    /// Run `f` on the phone for the user, before any background call that waits.
    fn with<R>(
        &self,
        uri: &VfsUri,
        f: impl FnOnce(&mut Phone) -> Result<R, FmError>,
    ) -> Result<R, FmError> {
        self.call(For::User, uri, f)
    }

    /// Run `f` on the phone; a disconnected phone is forgotten so the next use reconnects.
    fn call<R>(
        &self,
        who: For,
        uri: &VfsUri,
        f: impl FnOnce(&mut Phone) -> Result<R, FmError>,
    ) -> Result<R, FmError> {
        let key = uri.mtp_device().unwrap_or_default();
        let _waiting = match who {
            For::User => Some(self.urgent.hold(key)),
            For::Background => {
                self.urgent.give_way(key);
                None
            }
        };
        let phone = self.phone(uri)?;
        let mut p = lock(&phone);
        if let Some(key) = uri.mtp_device() {
            lock(&self.stale).apply(key, &mut p);
        }
        let result = watched(&mut p, f);
        if let Err(e) = &result {
            p.lost(e);
        }
        result
    }

    /// `uri`'s folder changed behind MTP's back.
    fn stale(&self, uri: &VfsUri) {
        lock(&self.stale).add(uri);
    }

    /// Forget one phone's session (it was unplugged); the next use opens a new one, and its
    /// fast path connects again when asked to.
    pub fn forget_device(&self, key: &str) {
        self.fast_unplugged(key);
        self.changes.forget(key);
        lock(&self.busy).remove(key);
        let had = self
            .phones
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(key)
            .is_some();
        if had {
            crate::log::info(key, || "unplugged".into());
        }
    }

    /// Close this app's connections to phone `key` (File transfer and fast transfers), so it
    /// can be unplugged or used by other programs, and give it back to GNOME Files if it was
    /// taken from there. Waits for a call in progress (not for a streamed transfer, which
    /// ends with its session). The next use opens it again. Returns whether GNOME was asked
    /// to mount it again.
    pub fn release(&self, key: &str) -> bool {
        // First, so nothing queued (thumbnails, previews) opens it again meanwhile.
        lock(&self.released).insert(key.to_owned());
        self.fast_release(key);
        let phone = self
            .phones
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(key);
        if let Some(phone) = phone {
            // A call in progress finishes first; one that hangs is not waited for.
            let started = Instant::now();
            loop {
                match phone.try_lock() {
                    Ok(mut p) => {
                        // A transfer thread still holding it stops at its next part.
                        p.broken = true;
                        p.folders.clear();
                        break;
                    }
                    Err(_) if started.elapsed() >= RELEASE_WAIT => {
                        crate::log::warn(key, || {
                            "a call to the phone is still running; releasing anyway".into()
                        });
                        break;
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(20)),
                }
            }
            // The USB connection closes with the last holder of the session.
            let started = Instant::now();
            while Arc::strong_count(&phone) > 1 && started.elapsed() < RELEASE_WAIT {
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        lock(&self.busy).remove(key);
        crate::log::info(key, || "released by the user".into());
        let back = crate::usb::give_back(key);
        if back {
            crate::log::info(key, || "given back to GNOME Files".into());
        }
        back
    }

    /// The user opens phone `key` again after a release: connect it when next used (and its
    /// fast transfers on the next Devices scan).
    pub fn reopen(&self, key: &str) {
        if lock(&self.released).remove(key) {
            self.fast_wake(key);
            crate::log::info(key, || "opened again by the user".into());
        }
    }

    /// Whether phone `key` was released and not opened again.
    pub fn is_released(&self, key: &str) -> bool {
        lock(&self.released).contains(key)
    }

    /// Forget every phone (closing nothing: their sessions end when dropped or unplugged).
    pub fn disconnect_all(&self) {
        self.phones
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
    }
}

fn transport_error(e: &TransportError) -> FmError {
    FmError::backend(
        SCHEME,
        match e {
            TransportError::Disconnected => "The phone was disconnected".to_owned(),
            other => capitalised(&other.to_string()),
        },
    )
}

/// An error's message without the "backend mtp:" prefix, for the Console (whose lines
/// already say they are about a phone).
fn plain(e: &FmError) -> String {
    match e {
        FmError::Backend { message, .. } => message.clone(),
        other => other.to_string(),
    }
}

/// `d` for people: "0.58 s".
fn secs(d: Duration) -> String {
    format!("{:.2} s", d.as_secs_f64())
}

fn capitalised(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(first) => first.to_uppercase().chain(c).collect(),
        None => String::new(),
    }
}

fn map(e: MtpError, path: &str) -> FmError {
    match e {
        MtpError::Cancelled => FmError::Cancelled,
        MtpError::Io(e) => FmError::Io(e),
        MtpError::Transport(t) => transport_error(&t),
        MtpError::Refused { code, .. } => match code {
            rc::INVALID_OBJECT_HANDLE | rc::INVALID_PARENT_OBJECT => {
                FmError::NotFound(path.to_owned())
            }
            rc::ACCESS_DENIED | rc::STORE_READ_ONLY | rc::OBJECT_WRITE_PROTECTED => {
                FmError::PermissionDenied(path.to_owned())
            }
            rc::OPERATION_NOT_SUPPORTED => FmError::Unsupported("the phone does not support this"),
            _ => FmError::backend(SCHEME, capitalised(&e.to_string())),
        },
        other => FmError::backend(SCHEME, capitalised(&other.to_string())),
    }
}

fn is_disconnected(e: &FmError) -> bool {
    matches!(e, FmError::Backend { message, .. } if message.contains("disconnected"))
}

/// Whether the phone's session is no use any more: it was disconnected, or it stopped
/// responding (a driver that was interrupted may not recover). The next use reconnects.
fn session_lost(e: &FmError) -> bool {
    is_disconnected(e)
        || matches!(e, FmError::Backend { message, .. } if message.starts_with(STALLED))
}

fn segments(uri: &VfsUri) -> Vec<&str> {
    uri.path_str()
        .split('/')
        .filter(|s| !s.is_empty())
        .collect()
}

fn time(secs: Option<i64>) -> Option<SystemTime> {
    let secs = u64::try_from(secs?).ok()?;
    SystemTime::UNIX_EPOCH.checked_add(Duration::from_secs(secs))
}

fn dir_entry(uri: VfsUri) -> Entry {
    Entry::new(uri, EntryKind::Dir)
}

fn entry(uri: VfsUri, o: &Item) -> Entry {
    let mut e = Entry::new(
        uri,
        if o.is_dir() {
            EntryKind::Dir
        } else {
            EntryKind::File
        },
    );
    e.size = if o.is_dir() { None } else { o.size };
    e.modified = time(o.modified);
    e
}

/// The entries of folder `uri`. A name that cannot be a path segment is dropped, not
/// trusted; of two objects with one name, the first is shown.
fn entries(uri: &VfsUri, items: &[Item]) -> Vec<Entry> {
    let mut seen = HashSet::with_capacity(items.len());
    items
        .iter()
        .filter(|o| usable(&o.name) && seen.insert(o.name.as_str()))
        .filter_map(|o| Some(entry(uri.join(&o.name).ok()?, o)))
        .collect()
}

/// Whether `name` may stand in a path: the same rules as joining a URI.
fn usable(name: &str) -> bool {
    VfsUri::root_file().join(name).is_ok() && !name.contains('\\')
}

impl Phone {
    /// After a failed call: a session that is no use any more is replaced at the next use,
    /// after a reset when the phone stopped responding.
    fn lost(&mut self, e: &FmError) {
        if session_lost(e) {
            let was = self.broken;
            self.broken = true;
            self.stuck = !is_disconnected(e);
            if !was {
                if self.stuck {
                    crate::log::error(&self.key, || {
                        format!("File transfer (MTP) connection lost: {}", plain(e))
                    });
                } else {
                    crate::log::warn(&self.key, || "disconnected".into());
                }
            }
        }
    }

    fn refresh_stores(&mut self) -> Result<(), FmError> {
        let list = self.session.storages().map_err(|e| map(e, "/"))?;
        let mut stores: Vec<Store> = Vec::with_capacity(list.len());
        for (i, (id, info)) in list.into_iter().enumerate() {
            let base = [info.description.trim(), info.label.trim()]
                .into_iter()
                .find(|n| usable(n))
                .map_or_else(|| format!("Storage {}", i + 1), str::to_owned);
            let mut name = base.clone();
            let mut n = 2;
            while stores.iter().any(|s| s.name == name) {
                name = format!("{base} ({n})");
                n += 1;
            }
            stores.push(Store { name, id, info });
        }
        if stores.is_empty() {
            return Err(FmError::backend(SCHEME, UNLOCK));
        }
        self.stores = stores;
        Ok(())
    }

    fn store(&mut self, name: &str) -> Result<(Id, usize), FmError> {
        let find = |stores: &[Store]| stores.iter().position(|s| s.name == name);
        let i = match find(&self.stores) {
            Some(i) => i,
            None => {
                self.refresh_stores()?;
                find(&self.stores).ok_or_else(|| FmError::NotFound(format!("/{name}")))?
            }
        };
        let id = self
            .stores
            .get(i)
            .map(|s| s.id.clone())
            .ok_or_else(|| FmError::NotFound(format!("/{name}")))?;
        Ok((id, i))
    }

    /// List a folder from the phone and remember it.
    fn list(&mut self, path: &str, at: &Folder) -> Result<Vec<Item>, FmError> {
        self.list_until(path, at, &|| false)
    }

    fn list_until(
        &mut self,
        path: &str,
        at: &Folder,
        stop: &dyn Fn() -> bool,
    ) -> Result<Vec<Item>, FmError> {
        let started = Instant::now();
        let list = self
            .session
            .list_until(at.place(), stop)
            .map_err(|e| map(e, path))?;
        if list.len() > MAX_DIR_ENTRIES {
            return Err(FmError::backend(
                SCHEME,
                format!("folder too large (> {MAX_DIR_ENTRIES} entries)"),
            ));
        }
        self.remember(path, Instant::now(), started.elapsed(), list.clone());
        Ok(list)
    }

    /// Keep a listing. When there are too many, the one that is quickest to ask again goes.
    fn remember(&mut self, path: &str, at: Instant, took: Duration, items: Vec<Item>) {
        if self.folders.len() >= CACHED_FOLDERS && !self.folders.contains_key(path) {
            let quickest = self.folders.iter().min_by_key(|(_, l)| (l.took, l.at));
            if let Some(key) = quickest.map(|(k, _)| k.clone()) {
                self.folders.remove(&key);
            }
        }
        self.folders.insert(
            path.to_owned(),
            Listing {
                at,
                took,
                items,
                old: false,
                changed: HashSet::new(),
            },
        );
    }

    /// Start or go on with a background listing: the ids now in the folder. What an
    /// interrupted one knows is not asked again, nor what a listing younger than `reuse` does.
    fn begin_part(
        &mut self,
        uri: &VfsUri,
        reuse: Option<Duration>,
        stop: &(dyn Fn() -> bool + Sync),
    ) -> Result<Vec<Id>, FmError> {
        let at = self.folder(uri)?;
        let path = uri.path_str();
        let started = Instant::now();
        let ids = self.ids_until(&at, stop).map_err(|e| map(e, path))?;
        if ids.len() > MAX_DIR_ENTRIES {
            return Err(FmError::backend(
                SCHEME,
                format!("folder too large (> {MAX_DIR_ENTRIES} entries)"),
            ));
        }
        self.parts.retain(|_, p| p.at.elapsed() < PART_KEPT);
        if !self.parts.contains_key(path) {
            let recent = self.folders.get(path).filter(|l| {
                reuse.is_some_and(|every| {
                    !l.old && l.at.elapsed() < every.max(l.took.saturating_mul(FULL_SHARE))
                })
            });
            let part = match recent {
                Some(l) => Part {
                    at: l.at,
                    took: l.took,
                    done: l
                        .items
                        .iter()
                        .filter(|o| !l.changed.contains(&o.id))
                        .map(|o| (o.id.clone(), Some(o.clone())))
                        .collect(),
                },
                None => Part {
                    at: started,
                    took: started.elapsed(),
                    done: HashMap::new(),
                },
            };
            if self.parts.len() >= PARTS {
                let oldest = self.parts.iter().min_by_key(|(_, p)| p.at);
                if let Some(key) = oldest.map(|(k, _)| k.clone()) {
                    self.parts.remove(&key);
                }
            }
            self.parts.insert(path.to_owned(), part);
        }
        Ok(ids)
    }

    /// The ids in a folder; interrupted once `stop` says so, where the device can be.
    fn ids_until(
        &mut self,
        at: &Folder,
        stop: &(dyn Fn() -> bool + Sync),
    ) -> Result<Vec<Id>, MtpError> {
        let Some(interrupt) = self.interrupt.clone() else {
            return self.session.ids(at.place());
        };
        let (call, done) = (Flight::default(), AtomicBool::new(false));
        std::thread::scope(|s| {
            let watcher = s.spawn(|| {
                while !done.load(Ordering::Acquire) {
                    std::thread::park_timeout(LOOK);
                    if !done.load(Ordering::Acquire) && stop() {
                        // Only while this very call runs: see `Flight`.
                        call.abort(Some(&interrupt));
                    }
                }
            });
            let ids = {
                let _call = call.enter();
                self.session.ids(at.place())
            };
            done.store(true, Ordering::Release);
            watcher.thread().unpark();
            ids
        })
    }

    /// Those of `ids` the background listing of `path` does not know yet.
    fn missing(&self, path: &str, ids: &[Id]) -> Vec<Id> {
        let part = self.parts.get(path);
        ids.iter()
            .filter(|id| part.is_none_or(|p| !p.done.contains_key(id)))
            .cloned()
            .collect()
    }

    /// Ask about some objects of folder `path`.
    fn read_part(&mut self, path: &str, ids: &[Id]) -> Result<(), FmError> {
        let started = Instant::now();
        let found = self.session.items(ids).map_err(|e| map(e, path))?;
        let part = self.parts.entry(path.to_owned()).or_insert_with(|| Part {
            at: started,
            took: Duration::ZERO,
            done: HashMap::new(),
        });
        part.took += started.elapsed();
        part.done.extend(ids.iter().map(|id| (id.clone(), None)));
        part.done
            .extend(found.into_iter().map(|o| (o.id.clone(), Some(o))));
        Ok(())
    }

    /// The background listing of `path` knows all of `ids`: keep it like any other.
    fn end_part(&mut self, path: &str, ids: &[Id]) -> Vec<Item> {
        let Some(mut part) = self.parts.remove(path) else {
            return Vec::new();
        };
        let items: Vec<Item> = ids
            .iter()
            .filter_map(|id| part.done.remove(id).flatten())
            .collect();
        self.remember(path, part.at, part.took, items.clone());
        items
    }

    /// Remember what the phone reported as changed with the listings it is in. A file in
    /// none of them is asked about when it is first listed.
    fn note_changed(&mut self, changed: Changed) {
        match changed {
            Changed::TooMany => {
                self.folders.values_mut().for_each(|l| l.old = true);
                self.parts.clear();
            }
            Changed::These(ids) if ids.is_empty() => {}
            Changed::These(ids) => {
                for p in self.parts.values_mut() {
                    p.done.retain(|id, _| !ids.contains(id));
                }
                for l in self.folders.values_mut() {
                    let here = l.items.iter().filter(|o| ids.contains(&o.id));
                    l.changed.extend(here.map(|o| o.id.clone()));
                }
            }
        }
    }

    /// See [`MtpFs::check`]; `None` when the folder has to be listed.
    fn check(&mut self, uri: &VfsUri, full_every: Duration) -> Result<Option<Vec<Entry>>, FmError> {
        let at = self.folder(uri)?;
        let path = uri.path_str();
        if let Some(l) = self.folders.get_mut(path)
            && !l.old
            && l.at.elapsed() < full_every.max(l.took.saturating_mul(FULL_SHARE))
        {
            let ids = self.session.ids(at.place()).map_err(|e| map(e, path))?;
            let now: HashSet<&Id> = ids.iter().collect();
            let known: HashSet<&Id> = l.items.iter().map(|o| &o.id).collect();
            let ask: Vec<Id> = ids
                .iter()
                .filter(|id| !known.contains(id) || l.changed.contains(id))
                .cloned()
                .collect();
            if ask.len() <= FEW {
                let mut found = Vec::with_capacity(ask.len());
                for id in &ask {
                    found.extend(self.session.item(id).map_err(|e| map(e, path))?);
                }
                l.items.retain(|o| now.contains(&o.id));
                for o in found {
                    match l.items.iter_mut().find(|old| old.id == o.id) {
                        Some(old) => *old = o,
                        None => l.items.push(o),
                    }
                }
                l.changed.clear();
                return Ok(Some(entries(uri, &l.items)));
            }
        }
        Ok(None)
    }

    fn children(&mut self, path: &str, at: &Folder) -> Result<Vec<Item>, FmError> {
        match self.folders.get(path) {
            Some(l) => Ok(l.items.clone()),
            None => self.list(path, at),
        }
    }

    /// Whether `path` was listed within [`FRESH`].
    fn fresh(&self, path: &str) -> bool {
        self.folders
            .get(path)
            .is_some_and(|l| l.at.elapsed() < FRESH)
    }

    /// The children of `path`, listed again unless the listing is [`FRESH`]: for checks
    /// that a name is free or present before a change.
    fn current(&mut self, path: &str, at: &Folder) -> Result<Vec<Item>, FmError> {
        match self.folders.get(path) {
            Some(l) if l.at.elapsed() < FRESH => Ok(l.items.clone()),
            _ => self.list(path, at),
        }
    }

    /// We created `item` in folder `parent`: add it to that folder's listing.
    fn added(&mut self, parent: &str, item: Item) {
        self.parts.remove(parent);
        if let Some(l) = self.folders.get_mut(parent) {
            l.items.retain(|o| o.name != item.name);
            l.items.push(item);
        }
    }

    /// We removed `uri`: drop it from its folder's listing, and its own listings.
    fn removed(&mut self, uri: &VfsUri) {
        let path = uri.path_str().to_owned();
        let below = format!("{path}/");
        self.folders
            .retain(|k, _| *k != path && !k.starts_with(&below));
        self.parts.remove(&path);
        if let Some(parent) = uri.parent() {
            self.parts.remove(parent.path_str());
        }
        if let (Some(parent), Some(name)) = (uri.parent(), uri.file_name())
            && let Some(l) = self.folders.get_mut(parent.path_str())
        {
            l.items.retain(|o| o.name != name);
        }
    }

    /// The storage and folder of a folder path below a storage.
    fn folder(&mut self, uri: &VfsUri) -> Result<Folder, FmError> {
        let segs = segments(uri);
        let Some((store, rest)) = segs.split_first() else {
            return Err(FmError::Unsupported("open a storage of the phone first"));
        };
        let (storage, _) = self.store(store)?;
        if rest.is_empty() {
            return Ok(Folder {
                storage,
                folder: None,
            });
        }
        let o = self.object(uri)?;
        if !o.is_dir() {
            return Err(FmError::NotADirectory(uri.to_string()));
        }
        Ok(Folder {
            storage,
            folder: Some(o.id),
        })
    }

    /// The object at a path below a storage, from the cache where it is fresh enough,
    /// listing a folder again once when a name is missing.
    fn object(&mut self, uri: &VfsUri) -> Result<Item, FmError> {
        let segs = segments(uri);
        let Some((store, rest)) = segs.split_first() else {
            return Err(FmError::Unsupported("the phone itself is not a file"));
        };
        let (storage, _) = self.store(store)?;
        let mut path = format!("/{store}");
        let mut at = Folder {
            storage,
            folder: None,
        };
        let mut found = None;
        for name in rest {
            let pick = |list: &[Item]| list.iter().find(|o| o.name == *name).cloned();
            let mut hit = pick(&self.children(&path, &at)?);
            // Missing from a listing older than FRESH: perhaps new on the phone.
            if hit.is_none() && !self.fresh(&path) {
                hit = pick(&self.list(&path, &at)?);
            }
            let o = hit.ok_or_else(|| FmError::NotFound(uri.to_string()))?;
            path.push('/');
            path.push_str(name);
            at.folder = Some(o.id.clone());
            found = Some(o);
        }
        found.ok_or(FmError::Unsupported("the storage itself is not a file"))
    }

    /// Drop the cached listing of `uri`'s folder and of everything below `uri`.
    fn invalidate(&mut self, uri: &VfsUri) {
        let path = uri.path_str().to_owned();
        let below = format!("{path}/");
        self.folders
            .retain(|k, _| *k != path && !k.starts_with(&below));
        self.parts.remove(&path);
        if let Some(parent) = uri.parent() {
            self.folders.remove(parent.path_str());
            self.parts.remove(parent.path_str());
        }
    }
}

/// A file opened for reading: whole when small, else streamed.
enum Opened {
    Small(Vec<u8>),
    Large(Item, bool),
    /// Over the device's read limit.
    TooBig,
}

/// Why a file over the device's read limit cannot be read.
const TOO_BIG: &str = "Windows cannot read files over 4 GB from a phone over MTP; switch on \
     Fast transfers (USB debugging) for this phone in Devices to copy them";

/// A folder on a phone: its storage and, below the storage's root, its id.
#[derive(Clone, Debug)]
struct Folder {
    storage: Id,
    folder: Option<Id>,
}

impl Folder {
    fn place(&self) -> Place<'_> {
        Place {
            storage: &self.storage,
            folder: self.folder.as_ref(),
        }
    }
}

impl Vfs for MtpFs {
    fn scheme(&self) -> Scheme {
        Scheme::Mtp
    }

    fn read_dir(&self, uri: &VfsUri) -> Result<Vec<Entry>, FmError> {
        if !segments(uri).is_empty()
            && let Some(r) = self.fast_read_dir(uri)
        {
            return r;
        }
        let listed = self.with(uri, |p| {
            if segments(uri).is_empty() {
                p.refresh_stores()?;
                return p
                    .stores
                    .iter()
                    .filter_map(|s| uri.join(&s.name).ok())
                    .map(|u| Ok(dir_entry(u)))
                    .collect();
            }
            let at = p.folder(uri)?;
            let list = p.list(uri.path_str(), &at)?;
            Ok(entries(uri, &list))
        });
        // MTP is held by another program (or off) while the fast path is on: the phone
        // shows its main storage, served over ADB.
        if listed.is_err()
            && segments(uri).is_empty()
            && let Some(name) = self.fast_root(uri)
            && let Ok(store) = uri.join(&name)
        {
            return Ok(vec![dir_entry(store)]);
        }
        listed
    }

    /// The listing of folder `uri` when it was read moments ago and nothing in it is known
    /// to have changed: for a second look at a folder that is being opened.
    fn listed_just_now(&self, uri: &VfsUri) -> Option<Vec<Entry>> {
        let listed = self.call(For::Background, uri, |p| {
            let l = p.folders.get(uri.path_str());
            Ok(
                l.filter(|l| !l.old && l.changed.is_empty() && l.at.elapsed() < FRESH)
                    .map(|l| entries(uri, &l.items)),
            )
        });
        listed.ok().flatten()
    }

    /// The folder `uri` for a pane, always as the phone has it now. Ends with
    /// [`FmError::Cancelled`] soon after `stop` says the user went elsewhere; where the
    /// device lists in parts, asking again then goes on where it ended.
    fn read_dir_until(
        &self,
        uri: &VfsUri,
        stop: &(dyn Fn() -> bool + Sync),
    ) -> Result<Vec<Entry>, FmError> {
        if stop() {
            return Err(FmError::Cancelled);
        }
        if segments(uri).is_empty() {
            return self.read_dir(uri);
        }
        if let Some(listed) = self.fast_read_dir(uri) {
            return listed;
        }
        let _waiting = self.urgent.hold(uri.mtp_device().unwrap_or_default());
        let listed = self.with(uri, |p| {
            if self.in_parts || p.session.lists_in_parts() {
                return Ok(None);
            }
            let at = p.folder(uri)?;
            let list = p.list_until(uri.path_str(), &at, stop)?;
            Ok(Some(entries(uri, &list)))
        })?;
        match listed {
            Some(entries) => Ok(entries),
            None => self.list_aside(uri, stop, For::User),
        }
    }

    fn read_dir_aside(
        &self,
        uri: &VfsUri,
        stop: &(dyn Fn() -> bool + Sync),
    ) -> Result<Vec<Entry>, FmError> {
        if segments(uri).is_empty() {
            return self.read_dir(uri);
        }
        if let Some(listed) = self.fast_read_dir(uri) {
            return listed;
        }
        match self.listed_just_now(uri) {
            Some(entries) => Ok(entries),
            None => self.list_aside(uri, stop, For::Background),
        }
    }

    fn stat(&self, uri: &VfsUri) -> Result<Entry, FmError> {
        if !segments(uri).is_empty()
            && let Some(r) = self.fast_stat(uri)
        {
            return r;
        }
        if segments(uri).is_empty() && self.fast_root(uri).is_some() {
            return Ok(dir_entry(uri.clone()));
        }
        self.with(uri, |p| match segments(uri).len() {
            0 => Ok(dir_entry(uri.clone())),
            1 => {
                p.folder(uri)?;
                Ok(dir_entry(uri.clone()))
            }
            _ => Ok(entry(uri.clone(), &p.object(uri)?)),
        })
    }

    fn open_read(&self, uri: &VfsUri) -> Result<Box<dyn Read + Send>, FmError> {
        self.open_read_at(uri, 0)
    }

    fn open_read_at(&self, uri: &VfsUri, offset: u64) -> Result<Box<dyn Read + Send>, FmError> {
        // ADB reads whole files only; a read from the middle uses MTP's ranged reads.
        if offset == 0
            && segments(uri).len() >= 2
            && let Some(r) = self.fast_open_read(uri, 0)
        {
            return r;
        }
        let opened = self.with(uri, |p| {
            let o = p.object(uri)?;
            if o.is_dir() {
                return Err(FmError::NotADirectory(uri.to_string()));
            }
            if let (Some(limit), Some(size)) = (p.session.read_limit(), o.size)
                && size > limit
            {
                return Ok(Opened::TooBig);
            }
            let ranges = p.session.ranges(o.size);
            if o.size.is_some_and(|s| s <= SMALL) && offset == 0 {
                let mut data = Vec::new();
                p.session
                    .download(&o.id, &mut data, &never)
                    .map_err(|e| map(e, uri.path_str()))?;
                return Ok(Opened::Small(data));
            }
            Ok(Opened::Large(o, ranges))
        })?;
        let (o, ranges) = match opened {
            Opened::Small(data) => return Ok(Box::new(Cursor::new(data))),
            Opened::Large(o, ranges) => (o, ranges),
            // ADB reads any size: from the middle too, by skipping (the phone sends from the
            // start either way).
            Opened::TooBig => {
                return self.fast_open_read(uri, offset).unwrap_or_else(|| {
                    let connecting = uri.mtp_device().is_some_and(|k| self.fast.connecting(k));
                    Err(if connecting {
                        FmError::backend(SCHEME, fast::STILL_CONNECTING.to_owned())
                    } else {
                        FmError::Unsupported(TOO_BIG)
                    })
                });
            }
        };
        let phone = self.phone(uri)?;
        if offset > 0 && !ranges {
            // Without ranged reads, skip by reading from the start.
            let mut r = self.open_read_at(uri, 0)?;
            io::copy(&mut (&mut r).take(offset), &mut io::sink())?;
            return Ok(r);
        }
        Ok(Box::new(PhoneReader::start(phone, o, offset, ranges)))
    }

    fn open_write(&self, uri: &VfsUri, opts: WriteOpts) -> Result<Box<dyn Write + Send>, FmError> {
        if opts.append {
            return Err(FmError::Unsupported("phones cannot append to a file"));
        }
        let name = uri
            .file_name()
            .filter(|_| segments(uri).len() >= 2)
            .ok_or(FmError::Unsupported("choose a folder on the phone"))?
            .to_owned();
        let parent = uri
            .parent()
            .ok_or_else(|| FmError::NotFound(uri.to_string()))?;
        if let Some(target) = self.fast_target(uri, opts.create) {
            return Ok(writer(target?, opts.size));
        }
        let (at, existing) = self.with(uri, |p| {
            let at = p.folder(&parent)?;
            let list = p.current(parent.path_str(), &at)?;
            let existing = list.into_iter().find(|o| o.name == name);
            if existing.as_ref().is_some_and(Item::is_dir) {
                return Err(FmError::NotADirectory(uri.to_string()));
            }
            if existing.is_none() && !opts.create {
                return Err(FmError::NotFound(uri.to_string()));
            }
            Ok((at, existing.map(|o| o.id)))
        })?;
        let phone = self.phone(uri)?;
        let target = Target {
            phone,
            uri: uri.clone(),
            at,
            name,
            replaces: existing,
            flight: Flight::default(),
        };
        Ok(writer(target, opts.size))
    }

    fn create_dir(&self, uri: &VfsUri) -> Result<(), FmError> {
        let name = uri
            .file_name()
            .filter(|_| segments(uri).len() >= 2)
            .ok_or(FmError::Unsupported("phones cannot add storages"))?;
        let parent = uri
            .parent()
            .ok_or_else(|| FmError::NotFound(uri.to_string()))?;
        if let Some(r) = self.fast_create_dir(uri) {
            return r;
        }
        self.with(uri, |p| {
            let at = p.folder(&parent)?;
            let list = p.current(parent.path_str(), &at)?;
            if list.iter().any(|o| o.name == name) {
                return Err(FmError::AlreadyExists(uri.to_string()));
            }
            let id = p
                .session
                .create_folder(at.place(), name)
                .map_err(|e| map(e, uri.path_str()))?;
            p.removed(uri);
            p.added(
                parent.path_str(),
                Item {
                    id,
                    name: name.to_owned(),
                    dir: true,
                    size: None,
                    modified: None,
                },
            );
            Ok(())
        })
    }

    fn remove_tree(&self, uri: &VfsUri) -> Option<Result<(), FmError>> {
        if segments(uri).len() < 2 {
            return None;
        }
        if let Some(r) = self.fast_remove_tree(uri) {
            return Some(r);
        }
        let done = self.with(uri, |p| {
            // Not found or not a folder: the item-by-item way reports it.
            let Ok(o) = p.object(uri) else {
                return Ok(None);
            };
            if !o.is_dir() {
                return Ok(None);
            }
            let Some(r) = p.session.delete_tree(&o.id) else {
                return Ok(None);
            };
            // Gone or partly gone: whatever is left is listed again.
            p.removed(uri);
            r.map_err(|e| map(e, uri.path_str()))?;
            Ok(Some(()))
        });
        match done {
            Ok(Some(())) => Some(Ok(())),
            Ok(None) => None,
            Err(e) => Some(Err(e)),
        }
    }

    fn remove(&self, uri: &VfsUri) -> Result<(), FmError> {
        if segments(uri).len() < 2 {
            return Err(FmError::Unsupported("phones cannot remove a storage"));
        }
        if let Some(r) = self.fast_remove(uri) {
            return r;
        }
        self.with(uri, |p| {
            let o = p.object(uri)?;
            if o.is_dir() {
                let at = p.folder(uri)?;
                if !p.current(uri.path_str(), &at)?.is_empty() {
                    return Err(FmError::NotEmpty(uri.to_string()));
                }
            }
            p.session
                .delete(&o.id)
                .map_err(|e| map(e, uri.path_str()))?;
            p.removed(uri);
            Ok(())
        })
    }

    fn rename(&self, from: &VfsUri, to: &VfsUri) -> Result<(), FmError> {
        let (a, b) = (segments(from), segments(to));
        if a.len() < 2 || b.len() < 2 {
            return Err(FmError::Unsupported("phones cannot rename a storage"));
        }
        if !self.same_device(from, to) {
            return Err(FmError::Unsupported(
                "moving between storages copies instead",
            ));
        }
        if let Some(r) = self.fast_rename(from, to) {
            return r;
        }
        let name = to.file_name().unwrap_or_default();
        let to_parent = to
            .parent()
            .ok_or_else(|| FmError::NotFound(to.to_string()))?;
        self.with(from, |p| {
            let o = p.object(from)?;
            let dest = p.folder(&to_parent)?;
            let there = p.current(to_parent.path_str(), &dest)?;
            if there.iter().any(|x| x.name == name) {
                return Err(FmError::AlreadyExists(to.to_string()));
            }
            if from.parent() != Some(to_parent.clone()) {
                p.session
                    .move_to(&o.id, dest.place())
                    .map_err(|e| map(e, from.path_str()))?;
            }
            p.invalidate(from);
            p.invalidate(to);
            if o.name != name {
                p.session
                    .rename(&o.id, name)
                    .map_err(|e| map(e, from.path_str()))?;
            }
            Ok(())
        })
    }

    fn same_device(&self, a: &VfsUri, b: &VfsUri) -> bool {
        a.mtp_device().is_some()
            && a.mtp_device() == b.mtp_device()
            && segments(a).first() == segments(b).first()
    }

    fn space(&self, uri: &VfsUri) -> Result<Option<SpaceInfo>, FmError> {
        let Some(store) = segments(uri).first().map(|s| (*s).to_owned()) else {
            return Ok(None);
        };
        self.with(uri, |p| {
            p.refresh_stores()?;
            let (_, i) = p.store(&store)?;
            Ok(p.stores.get(i).map(|s| SpaceInfo {
                total: s.info.capacity,
                available: s.info.free,
            }))
        })
    }

    fn thumbnail(&self, uri: &VfsUri) -> Result<Option<Vec<u8>>, FmError> {
        if segments(uri).len() < 2 {
            return Ok(None);
        }
        self.call(For::Background, uri, |p| {
            let o = p.object(uri)?;
            if o.is_dir() {
                return Ok(None);
            }
            match p.session.thumbnail(&o.id) {
                Ok(bytes) if !bytes.is_empty() => Ok(Some(bytes)),
                Ok(_) => Ok(None),
                Err(e) if e.code().is_some() => Ok(None),
                Err(e) => Err(map(e, uri.path_str())),
            }
        })
    }

    fn writable(&self, uri: &VfsUri) -> Option<bool> {
        let store = segments(uri).first().map(|s| (*s).to_owned())?;
        self.with(uri, |p| {
            let (_, i) = p.store(&store)?;
            Ok(p.stores.get(i).map(|s| !s.info.read_only()))
        })
        .ok()
        .flatten()
    }
}

/// Sends what a transfer thread reads to the reader, a buffer at a time.
struct ChannelSink {
    tx: SyncSender<Result<Vec<u8>, io::Error>>,
    buf: Vec<u8>,
    flight: Flight,
}

impl Write for ChannelSink {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.flight.touch();
        self.buf.extend_from_slice(data);
        if self.buf.len() >= CHUNK {
            self.flush()?;
        }
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        if self.buf.is_empty() {
            return Ok(());
        }
        let full = std::mem::replace(&mut self.buf, Vec::with_capacity(CHUNK));
        // A full queue waits on the reader (a slow destination), not on the phone.
        let _ours = self.flight.pause();
        self.tx
            .send(Ok(full))
            // The reader was dropped: stop the transfer.
            .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "reader closed"))
    }
}

/// A large file read from a transfer thread.
struct PhoneReader {
    rx: Receiver<Result<Vec<u8>, io::Error>>,
    current: Cursor<Vec<u8>>,
    flight: Flight,
    interrupt: Option<Interrupt>,
}

impl PhoneReader {
    fn start(phone: Shared, o: Item, offset: u64, ranges: bool) -> Self {
        let (tx, rx) = sync_channel(QUEUE);
        let failed = tx.clone();
        let (interrupt, stall, key) = {
            let p = lock(&phone);
            (p.interrupt.clone(), p.stall, p.key.clone())
        };
        let flight = Flight::default();
        let in_thread = flight.clone();
        let spawned = std::thread::Builder::new()
            .name("fm-mtp-read".into())
            .spawn(move || {
                let _landed = Landed(in_thread.clone());
                let mut sink = ChannelSink {
                    tx,
                    buf: Vec::with_capacity(CHUNK),
                    flight: in_thread.clone(),
                };
                let result = read_parts(&phone, &in_thread, &o, offset, ranges, &mut sink)
                    .and_then(|()| sink.flush().map_err(MtpError::Io));
                if let Err(e) = result
                    && !matches!(&e, MtpError::Io(io) if io.kind() == io::ErrorKind::BrokenPipe)
                {
                    let e = if in_thread.stalled() {
                        stalled_error()
                    } else {
                        map(e, &o.name)
                    };
                    lock(&phone).lost(&e);
                    let _ = sink.tx.send(Err(io::Error::other(e.to_string())));
                }
            });
        match spawned {
            Ok(_) => {
                if let Some(stop) = &interrupt {
                    flight.watch(Arc::clone(stop), stall, key);
                }
            }
            Err(e) => {
                let _ = failed.send(Err(e));
            }
        }
        Self {
            rx,
            current: Cursor::new(Vec::new()),
            flight,
            interrupt,
        }
    }
}

impl Drop for PhoneReader {
    /// A reader dropped early (a cancelled copy, a preview that read only the start) stops
    /// the phone's transfer now instead of when the next buffer arrives, so a stalled phone
    /// does not hold the lock for everyone else.
    fn drop(&mut self) {
        self.flight.abort(self.interrupt.as_ref());
    }
}

fn read_parts(
    phone: &Mutex<Phone>,
    flight: &Flight,
    o: &Item,
    offset: u64,
    ranges: bool,
    sink: &mut ChannelSink,
) -> Result<(), MtpError> {
    let split = lock(phone).session.split_reads();
    if !split && ranges {
        // One call to the end (Windows: one stream, never abandoned between parts).
        let mut p = lock(phone);
        let _active = flight.enter();
        return p.session.read_from(&o.id, offset, sink, &never).map(|_| ());
    }
    if !ranges {
        let mut p = lock(phone);
        let _active = flight.enter();
        return p.session.download(&o.id, sink, &never).map(|_| ());
    }
    let mut at = offset;
    loop {
        if o.size.is_some_and(|size| at >= size) {
            return Ok(());
        }
        // The lock is released between parts so listings can go in between.
        let n = {
            let mut p = lock(phone);
            let _active = flight.enter();
            p.session.download_range(&o.id, at, PART, sink, &never)?
        };
        at += n;
        if n < u64::from(PART) {
            return Ok(());
        }
    }
}

impl Read for PhoneReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            let n = self.current.read(buf)?;
            if n > 0 || buf.is_empty() {
                return Ok(n);
            }
            match self.rx.recv() {
                Ok(Ok(next)) => self.current = Cursor::new(next),
                Ok(Err(e)) => return Err(e),
                // The thread finished and every buffer was read.
                Err(_) => return Ok(0),
            }
        }
    }
}

/// Where a write goes.
struct Target {
    phone: Shared,
    uri: VfsUri,
    at: Folder,
    name: String,
    /// The file this write replaces, removed once the new one is complete.
    replaces: Option<Id>,
    flight: Flight,
}

/// Where a writer's data goes: a folder over MTP, or a path over ADB.
trait Upload: Send + 'static {
    /// The transfer's flight, for the watchdog.
    fn flight(&self) -> &Flight;
    /// How to interrupt a silent phone, and after how long.
    /// The interrupt, stall limit and device key (for the Console) of its watchdog.
    fn watchdog(&self) -> (Option<Interrupt>, Duration, String);
    /// Upload `len` bytes from `src`; a later upload replaces this one.
    fn upload(&mut self, src: &mut dyn Read, len: u64, spooled: bool) -> Result<(), FmError>;
}

/// A writer for `target`: streamed when the size is known, else held until `flush`.
fn writer(target: impl Upload, size: Option<u64>) -> Box<dyn Write + Send> {
    match size.filter(|s| *s > 0) {
        Some(size) => Box::new(StreamWriter::start(target, size)),
        None => Box::new(SpoolWriter {
            target: Box::new(target),
            data: Vec::new(),
            dirty: true,
        }),
    }
}

impl Upload for Target {
    fn flight(&self) -> &Flight {
        &self.flight
    }

    fn watchdog(&self) -> (Option<Interrupt>, Duration, String) {
        let p = lock(&self.phone);
        (p.interrupt.clone(), p.stall, p.key.clone())
    }

    fn upload(&mut self, src: &mut dyn Read, len: u64, spooled: bool) -> Result<(), FmError> {
        match self.put(src, len, spooled) {
            Ok(handle) => {
                self.replaces = Some(handle);
                Ok(())
            }
            Err(e) => {
                lock(&self.phone).lost(&e);
                Err(e)
            }
        }
    }
}

impl Target {
    /// Upload `src` and put it in place: under the final name when nothing is there yet;
    /// otherwise under a temporary name, then the old file is deleted and the new one
    /// renamed, so a failed write never destroys the old file.
    ///
    /// A streamed upload is watched by its own flight (which knows when the writer is the
    /// slow side); a spooled one, whose data is all here, runs as one watched call.
    fn put(&self, src: &mut dyn Read, len: u64, spooled: bool) -> Result<Id, FmError> {
        let mut p = lock(&self.phone);
        if spooled {
            return watched(&mut p, |p| self.upload_on(p, src, len));
        }
        self.upload_on(&mut p, src, len)
    }

    fn upload_on(&self, p: &mut Phone, src: &mut dyn Read, len: u64) -> Result<Id, FmError> {
        let temp = format!(
            ".{}.fmpart",
            self.name.chars().take(200).collect::<String>()
        );
        let name = if self.replaces.is_some() {
            temp.as_str()
        } else {
            self.name.as_str()
        };
        let path = self.uri.path_str();
        let handle = {
            let _active = self.flight.enter();
            p.session
                .upload(self.at.place(), name, len, src, &never)
                .map_err(|e| {
                    if self.flight.stalled() {
                        stalled_error()
                    } else {
                        map(e, path)
                    }
                })?
        };
        if let Some(old) = &self.replaces {
            p.session.delete(old).map_err(|e| map(e, path))?;
            p.session
                .rename(&handle, &self.name)
                .map_err(|e| map(e, path))?;
        }
        p.removed(&self.uri);
        if let Some(parent) = self.uri.parent() {
            p.added(
                parent.path_str(),
                Item {
                    id: handle.clone(),
                    name: self.name.clone(),
                    dir: false,
                    size: Some(len),
                    modified: None,
                },
            );
        }
        Ok(handle)
    }
}

/// Pulls the written bytes into the upload.
struct ChannelSource {
    rx: Receiver<Vec<u8>>,
    current: Cursor<Vec<u8>>,
    flight: Flight,
}

impl Read for ChannelSource {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            let n = self.current.read(buf)?;
            if n > 0 || buf.is_empty() {
                // The phone took the previous buffer.
                self.flight.touch();
                return Ok(n);
            }
            // Waiting for the writer (a slow source) is not the phone's fault.
            let next = {
                let _ours = self.flight.pause();
                self.rx.recv()
            };
            match next {
                Ok(next) => self.current = Cursor::new(next),
                // The writer was dropped or finished: end of data.
                Err(_) => return Ok(0),
            }
        }
    }
}

/// A write of known size, streamed to the phone by a transfer thread.
struct StreamWriter {
    tx: Option<SyncSender<Vec<u8>>>,
    flight: Flight,
    interrupt: Option<Interrupt>,
    buf: Vec<u8>,
    size: u64,
    written: u64,
    thread: Option<JoinHandle<Result<(), FmError>>>,
}

impl StreamWriter {
    fn start(mut target: impl Upload, size: u64) -> Self {
        let (tx, rx) = sync_channel::<Vec<u8>>(QUEUE);
        let flight = target.flight().clone();
        let (interrupt, stall, key) = target.watchdog();
        let thread = std::thread::Builder::new()
            .name("fm-mtp-write".into())
            .spawn(move || {
                let _landed = Landed(target.flight().clone());
                let mut src = ChannelSource {
                    rx,
                    current: Cursor::new(Vec::new()),
                    flight: target.flight().clone(),
                };
                target.upload(&mut src, size, false)
            })
            .ok();
        if thread.is_some()
            && let Some(stop) = &interrupt
        {
            flight.watch(Arc::clone(stop), stall, key);
        }
        Self {
            tx: Some(tx),
            flight,
            interrupt,
            buf: Vec::with_capacity(CHUNK),
            size,
            written: 0,
            thread,
        }
    }

    fn push(&mut self) -> io::Result<()> {
        if self.buf.is_empty() {
            return Ok(());
        }
        let full = std::mem::replace(&mut self.buf, Vec::with_capacity(CHUNK));
        let sent = self.tx.as_ref().map(|tx| tx.send(full));
        if matches!(sent, Some(Ok(()))) {
            return Ok(());
        }
        // The upload stopped: report why.
        Err(self.finish().err().unwrap_or_else(|| {
            io::Error::new(io::ErrorKind::BrokenPipe, "the phone stopped the transfer")
        }))
    }

    fn finish(&mut self) -> io::Result<()> {
        self.tx = None;
        match self.thread.take().map(JoinHandle::join) {
            Some(Ok(Ok(()))) => Ok(()),
            Some(Ok(Err(e))) => Err(io::Error::other(e.to_string())),
            Some(Err(_)) | None => Err(io::Error::other("the transfer to the phone stopped")),
        }
    }
}

impl Write for StreamWriter {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if self.written + data.len() as u64 > self.size {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "the file grew while it was being copied",
            ));
        }
        self.buf.extend_from_slice(data);
        self.written += data.len() as u64;
        if self.buf.len() >= CHUNK {
            self.push()?;
        }
        Ok(data.len())
    }

    /// Commits once every announced byte was written; before that it only hands over
    /// what is buffered.
    fn flush(&mut self) -> io::Result<()> {
        self.push()?;
        if self.written == self.size && self.thread.is_some() {
            return self.finish();
        }
        Ok(())
    }
}

impl Drop for StreamWriter {
    fn drop(&mut self) {
        // An unfinished upload sees its data end early and deletes the partial file. A phone
        // stalled in the middle of a write is interrupted, so dropping never hangs on it. A
        // complete upload is left to finish.
        self.tx = None;
        if self.written < self.size {
            self.flight.abort(self.interrupt.as_ref());
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// A write of unknown size: held in memory, sent at `flush`.
struct SpoolWriter {
    target: Box<dyn Upload>,
    data: Vec<u8>,
    dirty: bool,
}

impl Write for SpoolWriter {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if self.data.len() + data.len() > MAX_SPOOL {
            return Err(io::Error::other(
                "this file is too large to save to the phone without knowing its size",
            ));
        }
        self.data.extend_from_slice(data);
        self.dirty = true;
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        if !self.dirty {
            return Ok(());
        }
        let len = self.data.len() as u64;
        // The next flush replaces what this one wrote.
        self.target
            .upload(&mut self.data.as_slice(), len, true)
            .map_err(|e| io::Error::other(e.to_string()))?;
        self.dirty = false;
        Ok(())
    }
}

impl Drop for SpoolWriter {
    fn drop(&mut self) {
        // Best effort, as the Vfs contract allows.
        let _ = self.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::{FakeDevice, Fault};
    use crate::ops::{ev, op};

    fn fs(dev: &FakeDevice) -> MtpFs {
        let dev = dev.clone();
        MtpFs::with_transport(Box::new(move |_| {
            Ok(Box::new(dev.transport()) as Box<dyn Transport>)
        }))
    }

    fn root() -> VfsUri {
        VfsUri::mtp_root(&device_key("18d1-4ee1-TEST")).unwrap_or_else(|_| VfsUri::root_file())
    }

    #[test]
    fn a_composite_phone_on_windows_is_keyed_by_its_serial() {
        // What WPD and nusb reported for a Pixel 7 with USB debugging on.
        let usb = vec![
            "18d1-4ee2-2C191FDH2007AC".to_owned(),
            "046d-c52b-ABC".to_owned(),
        ];
        let wpd = "18d1-4ee2-7&36bb9aa7&0&0000";
        assert_eq!(real_identity(wpd, &usb), "18d1-4ee2-2c191fdh2007ac");
        // The key the fast path finds its ADB interface by.
        assert_eq!(
            device_key(&real_identity(wpd, &usb)),
            device_key(&"18d1-4ee2-2C191FDH2007AC".to_lowercase())
        );
        // A serial in the path already: unchanged.
        let plain = "18d1-4ee1-2c191fdh2007ac";
        assert_eq!(real_identity(plain, &usb), plain);
        // Two phones of one model, or none found: unchanged, never a guess.
        let twins = vec![usb[0].clone(), "18d1-4ee2-OTHER".to_owned()];
        assert_eq!(real_identity(wpd, &twins), wpd);
        assert_eq!(real_identity(wpd, &[]), wpd);
        for odd in ["", "18d1", "18d1-4ee2", "-&-&"] {
            assert_eq!(real_identity(odd, &usb), odd);
        }
    }

    fn at(path: &str) -> VfsUri {
        root().with_path(path).unwrap_or_else(|_| root())
    }

    fn names(fs: &MtpFs, uri: &VfsUri) -> Vec<String> {
        let mut v: Vec<String> = fs
            .read_dir(uri)
            .unwrap_or_default()
            .into_iter()
            .map(|e| e.name)
            .collect();
        v.sort();
        v
    }

    fn write(fs: &MtpFs, uri: &VfsUri, data: &[u8], size: Option<u64>) -> Result<(), FmError> {
        let mut w = fs.open_write(
            uri,
            WriteOpts {
                size,
                ..WriteOpts::default()
            },
        )?;
        w.write_all(data)?;
        w.flush()?;
        Ok(())
    }

    fn read(fs: &MtpFs, uri: &VfsUri, offset: u64) -> Vec<u8> {
        let mut out = Vec::new();
        if let Ok(mut r) = fs.open_read_at(uri, offset) {
            let _ = r.read_to_end(&mut out);
        }
        out
    }

    const STORE: &str = "/Internal shared storage";

    #[test]
    fn a_phone_keeps_its_key_in_every_usb_mode() {
        // Pixel 7: File transfer + debugging, charging + debugging, File transfer only.
        let modes = [
            "18d1-4ee2-2C191FDH2007AC",
            "18d1-4ee7-2C191FDH2007AC",
            "18d1-4ee1-2c191fdh2007ac",
        ];
        let keys: Vec<String> = modes.iter().map(|m| device_key(m)).collect();
        assert!(keys.iter().all(|k| *k == keys[0]), "{keys:?}");
        assert_ne!(keys[0], device_key("18d1-4ee2-OTHERPHONE"));
        // Without a serial, product ids still tell devices apart.
        assert_ne!(device_key("18d1-4ee2-"), device_key("18d1-4ee7-"));
    }

    /// A transport that stops answering until it is reset.
    struct Silent {
        inner: Box<dyn Transport>,
        stuck: Arc<AtomicBool>,
    }

    impl Transport for Silent {
        fn send(&mut self, bytes: &[u8], end: bool) -> Result<(), TransportError> {
            self.inner.send(bytes, end)
        }
        fn receive(&mut self, buf: &mut [u8]) -> Result<usize, TransportError> {
            if self.stuck.load(Ordering::SeqCst) {
                return Err(TransportError::Timeout);
            }
            self.inner.receive(buf)
        }
        fn cancel(&mut self, t: u32) -> Result<(), TransportError> {
            self.inner.cancel(t)
        }
        fn listen(&mut self, _: RawSink) {}
        fn discard_stale(&mut self, quiet: Duration) {
            self.inner.discard_stale(quiet);
        }
    }

    #[test]
    fn a_phone_that_stops_responding_is_reset_and_opened_again() {
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        let dev = FakeDevice::new();
        dev.add_file(0, "a.jpg", b"jpg");
        let stuck = Arc::new(AtomicBool::new(false));
        let resets = Arc::new(AtomicUsize::new(0));
        let (d, st) = (dev.clone(), Arc::clone(&stuck));
        let (st2, r, d2) = (Arc::clone(&stuck), Arc::clone(&resets), dev.clone());
        let fs = MtpFs::with_transport(Box::new(move |_| {
            Ok(Box::new(Silent {
                inner: Box::new(d.transport()),
                stuck: Arc::clone(&st),
            }) as Box<dyn Transport>)
        }))
        .with_reset(Box::new(move |_| {
            r.fetch_add(1, Ordering::SeqCst);
            st2.store(false, Ordering::SeqCst);
            // What a reset does to the link: nothing half-sent is left.
            let _ = d2.transport().cancel(0);
        }));
        assert_eq!(names(&fs, &at(STORE)), ["a.jpg"]);
        stuck.store(true, Ordering::SeqCst);
        let e = fs
            .open_read(&at(&format!("{STORE}/a.jpg")))
            .err()
            .map(|e| e.to_string());
        assert!(
            e.as_deref()
                .is_some_and(|e| e.contains("stopped responding")),
            "{e:?}"
        );
        assert_eq!(
            resets.load(Ordering::SeqCst),
            0,
            "reset on the next use, not mid-call"
        );
        assert_eq!(read(&fs, &at(&format!("{STORE}/a.jpg")), 0), b"jpg");
        assert_eq!(resets.load(Ordering::SeqCst), 1);
        // A phone that was unplugged is not reset, only opened again.
        dev.fault(Fault::Disconnect);
        assert!(fs.stat(&at(&format!("{STORE}/b.jpg"))).is_err());
        let _ = fs.stat(&at(&format!("{STORE}/b.jpg")));
        assert_eq!(resets.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn connections_losses_and_releases_go_to_the_console() {
        use crate::log::LogLevel;
        use std::sync::atomic::{AtomicBool, Ordering};
        // A key of its own: other tests' lines may reach the sink while this one runs.
        let key = device_key("18d1-4ee1-LOGTEST");
        let file = VfsUri::mtp_root(&key)
            .and_then(|r| r.with_path(&format!("{STORE}/a.jpg")))
            .unwrap_or_else(|_| VfsUri::root_file());
        let dev = FakeDevice::new();
        dev.add_file(0, "a.jpg", b"jpg");
        let stuck = Arc::new(AtomicBool::new(false));
        let (d, st, st2) = (dev.clone(), Arc::clone(&stuck), Arc::clone(&stuck));
        let d2 = dev.clone();
        let fs = MtpFs::with_transport(Box::new(move |_| {
            Ok(Box::new(Silent {
                inner: Box::new(d.transport()),
                stuck: Arc::clone(&st),
            }) as Box<dyn Transport>)
        }))
        .with_reset(Box::new(move |_| {
            st2.store(false, Ordering::SeqCst);
            let _ = d2.transport().cancel(0);
        }));
        let lines = crate::log::tests::capture(|| {
            crate::log::name(&key, "Pixel 7");
            assert_eq!(read(&fs, &file, 0), b"jpg");
            stuck.store(true, Ordering::SeqCst);
            assert!(fs.open_read(&file).is_err());
            assert_eq!(read(&fs, &file, 0), b"jpg");
            dev.fault(Fault::Disconnect);
            assert!(fs.open_read(&file).is_err());
            fs.release(&key);
        });
        let short: String = key.chars().take(8).collect();
        let ours: Vec<(LogLevel, String)> = lines
            .into_iter()
            .filter_map(|(l, t)| {
                t.strip_prefix(&format!("Pixel 7 ({short}): "))
                    .map(|t| (l, t.to_owned()))
            })
            .filter(|(l, _)| *l != LogLevel::Debug)
            .collect();
        let has = |level: LogLevel, start: &str| {
            ours.iter()
                .position(|(l, t)| *l == level && t.starts_with(start))
                .unwrap_or_else(|| panic!("no {level:?} {start:?} in {ours:#?}"))
        };
        let connected = has(LogLevel::Info, "File transfer (MTP) connected");
        let lost = has(LogLevel::Error, "File transfer (MTP) connection lost");
        let reset = has(LogLevel::Warn, "it stopped responding; resetting");
        let gone = has(LogLevel::Warn, "disconnected");
        let released = has(LogLevel::Info, "released by the user");
        assert!(connected < lost && lost < reset && reset < gone && gone < released);
    }

    #[test]
    fn keys_are_hex_and_parse_as_locations() {
        let key = device_key("18d1-4ee1-2C191FDH2007AC");
        assert_eq!(key.len(), 16);
        let uri = VfsUri::parse(&format!("mtp://{key}{STORE}/DCIM"));
        assert_eq!(
            uri.ok().and_then(|u| u.mtp_device().map(str::to_owned)),
            Some(key)
        );
        assert!(VfsUri::parse("mtp://Pixel/x").is_err());
    }

    #[test]
    fn round_trip_against_the_fake_device() {
        let dev = FakeDevice::new();
        let fs = fs(&dev);
        assert_eq!(names(&fs, &root()), ["Internal shared storage"]);
        let docs = at(&format!("{STORE}/Documents"));
        fs.create_dir(&docs).unwrap_or_default();
        let file = at(&format!("{STORE}/Documents/a.txt"));
        assert!(write(&fs, &file, b"0123456789", Some(10)).is_ok());
        assert_eq!(names(&fs, &docs), ["a.txt"]);
        let st = fs.stat(&file).ok();
        assert_eq!(st.as_ref().and_then(|e| e.size), Some(10));
        assert_eq!(read(&fs, &file, 5), b"56789");
        let moved = at(&format!("{STORE}/b.txt"));
        assert!(fs.rename(&file, &moved).is_ok());
        assert!(names(&fs, &docs).is_empty());
        assert_eq!(read(&fs, &moved, 0), b"0123456789");
        assert!(matches!(
            fs.remove(&at(STORE)),
            Err(FmError::Unsupported(_))
        ));
        assert!(fs.remove(&moved).is_ok());
        assert!(fs.remove(&docs).is_ok());
        assert!(names(&fs, &at(STORE)).is_empty());
        let space = fs.space(&at(STORE)).ok().flatten();
        assert_eq!(space.map(|s| s.total), Some(64 << 30));
    }

    #[test]
    fn large_files_stream_both_ways() {
        let dev = FakeDevice::new();
        let fs = fs(&dev);
        let data: Vec<u8> = (0..(5 * CHUNK + 3)).map(|i| (i % 253) as u8).collect();
        let file = at(&format!("{STORE}/big.bin"));
        assert!(write(&fs, &file, &data, Some(data.len() as u64)).is_ok());
        assert_eq!(read(&fs, &file, 0), data);
        assert_eq!(read(&fs, &file, 3 * CHUNK as u64), data[3 * CHUNK..]);
    }

    #[test]
    fn writes_without_a_size_are_held_until_flush() {
        let dev = FakeDevice::new();
        let fs = fs(&dev);
        let file = at(&format!("{STORE}/notes.txt"));
        assert!(write(&fs, &file, b"first", None).is_ok());
        assert!(write(&fs, &file, b"second version", None).is_ok());
        assert_eq!(read(&fs, &file, 0), b"second version");
        assert_eq!(
            names(&fs, &at(STORE)),
            ["notes.txt"],
            "the old file was replaced"
        );
    }

    #[test]
    fn an_unfinished_write_leaves_no_file() {
        let dev = FakeDevice::new();
        let fs = fs(&dev);
        let file = at(&format!("{STORE}/half.bin"));
        if let Ok(mut w) = fs.open_write(
            &file,
            WriteOpts {
                size: Some(3 * CHUNK as u64),
                ..WriteOpts::default()
            },
        ) {
            let _ = w.write_all(&vec![1u8; CHUNK + 10]);
        }
        assert!(names(&fs, &at(STORE)).is_empty());
    }

    #[test]
    fn a_dropped_reader_keeps_the_phone_usable() {
        let dev = FakeDevice::new();
        dev.add_file(0, "big", &vec![9u8; 6 * CHUNK]);
        let fs = fs(&dev);
        if let Ok(mut r) = fs.open_read(&at(&format!("{STORE}/big"))) {
            let mut first = [0u8; 10];
            let _ = r.read(&mut first);
        }
        assert_eq!(names(&fs, &at(STORE)), ["big"]);
        // The rest was read and dropped, never cancelled: a Pixel 7 stops answering after a
        // cancel until it is plugged in again (a preview reads only a photo's start).
        assert_eq!(dev.cancels(), 0);
        assert_eq!(read(&fs, &at(&format!("{STORE}/big")), 0).len(), 6 * CHUNK);
    }

    #[test]
    fn folders_must_be_empty_to_remove_and_names_must_be_free() {
        let dev = FakeDevice::new();
        let a = dev.add_folder(0, "A");
        dev.add_file(a, "x", b"1");
        dev.add_file(0, "y", b"2");
        let fs = fs(&dev);
        assert!(matches!(
            fs.remove(&at(&format!("{STORE}/A"))),
            Err(FmError::NotEmpty(_))
        ));
        assert!(matches!(
            fs.create_dir(&at(&format!("{STORE}/A"))),
            Err(FmError::AlreadyExists(_))
        ));
        assert!(matches!(
            fs.rename(&at(&format!("{STORE}/y")), &at(&format!("{STORE}/A/x"))),
            Err(FmError::AlreadyExists(_))
        ));
        assert!(matches!(
            fs.stat(&at(&format!("{STORE}/nope"))),
            Err(FmError::NotFound(_))
        ));
    }

    #[test]
    fn hostile_names_are_dropped() {
        let dev = FakeDevice::new();
        for bad in ["a/b", "..", ".", "x\u{7}y", "back\\slash"] {
            dev.add_file(0, bad, b"!");
        }
        dev.add_file(0, "ok.txt", b"1");
        dev.add_file(0, "ok.txt", b"2");
        let fs = fs(&dev);
        assert_eq!(names(&fs, &at(STORE)), ["ok.txt"]);
    }

    #[test]
    fn changes_made_on_the_phone_are_found() {
        let dev = FakeDevice::new();
        let fs = fs(&dev);
        assert!(names(&fs, &at(STORE)).is_empty());
        dev.add_file(0, "new.jpg", b"jpeg");
        // A folder shown again lists it again.
        assert_eq!(names(&fs, &at(STORE)), ["new.jpg"]);
        assert_eq!(read(&fs, &at(&format!("{STORE}/new.jpg")), 0), b"jpeg");
    }

    fn checked(fs: &MtpFs, uri: &VfsUri) -> Vec<(String, Option<u64>)> {
        let mut v: Vec<_> = fs
            .check(uri, &|| false)
            .expect("check")
            .into_iter()
            .map(|e| (e.name, e.size))
            .collect();
        v.sort();
        v
    }

    #[test]
    fn an_unchanged_folder_is_checked_with_one_request() {
        let dev = FakeDevice::new();
        let dcim = dev.add_folder(0, "DCIM");
        let old = dev.add_file(dcim, "a.jpg", b"one");
        let fs = fs(&dev);
        let at = at(&format!("{STORE}/DCIM"));
        let a = ("a.jpg".to_owned(), Some(3));
        assert_eq!(names(&fs, &at), ["a.jpg"]);
        dev.clear_ops();
        assert_eq!(checked(&fs, &at), [a]);
        assert_eq!(dev.ops(), [op::GET_OBJECT_HANDLES]);
        dev.add_file(dcim, "b.jpg", b"four");
        dev.remove(old);
        assert_eq!(checked(&fs, &at), [("b.jpg".to_owned(), Some(4))]);
    }

    #[test]
    fn new_and_reported_files_are_asked_about_one_by_one() {
        let dev = FakeDevice::new();
        let dcim = dev.add_folder(0, "DCIM");
        let a = dev.add_file(dcim, "a.jpg", b"one");
        let fs = fs(&dev);
        let at = at(&format!("{STORE}/DCIM"));
        assert_eq!(names(&fs, &at), ["a.jpg"]);
        let b = dev.add_file(dcim, "b.jpg", b"");
        dev.emit(ev::OBJECT_ADDED, b);
        assert_eq!(fs.take_changed(), [at.mtp_device().expect("key")]);
        dev.report_size(a, 9);
        dev.emit(ev::OBJECT_INFO_CHANGED, a);
        dev.clear_ops();
        let size = |n: &str, s| (n.to_owned(), Some(s));
        assert_eq!(checked(&fs, &at), [size("a.jpg", 9), size("b.jpg", 0)]);
        assert_eq!(
            dev.ops(),
            [
                op::GET_OBJECT_HANDLES,
                op::GET_OBJECT_INFO,
                op::GET_OBJECT_INFO
            ]
        );
        // The new file was still being written.
        dev.report_size(b, 7);
        dev.emit(ev::OBJECT_INFO_CHANGED, b);
        assert_eq!(checked(&fs, &at), [size("a.jpg", 9), size("b.jpg", 7)]);
    }

    #[test]
    fn a_background_listing_gives_way_and_goes_on_where_it_was() {
        use std::sync::atomic::AtomicUsize;
        let dev = FakeDevice::new();
        let big = dev.add_folder(0, "Big");
        let inner = dev.add_folder(big, "Sent");
        dev.add_file(inner, "s.jpg", b"s");
        for i in 0..99 {
            dev.add_file(big, &format!("{i:02}.jpg"), b"x");
        }
        let fs = fs(&dev);
        let at = at(&format!("{STORE}/Big"));
        fs.stat(&at).expect("the folder above is known");
        dev.clear_ops();
        // Wanted by the user after two parts.
        let asked = AtomicUsize::new(0);
        let stop = || asked.fetch_add(1, Ordering::SeqCst) >= 3;
        assert!(matches!(
            fs.read_dir_aside(&at, &stop),
            Err(FmError::Cancelled)
        ));
        let infos = |dev: &FakeDevice| {
            dev.ops()
                .iter()
                .filter(|o| **o == op::GET_OBJECT_INFO)
                .count()
        };
        assert_eq!(infos(&dev), 2 * ASIDE);
        // Meanwhile one file went and one came.
        dev.remove(dev.find(big, "00.jpg").expect("file"));
        dev.add_file(big, "new.jpg", b"n");
        let mut found: Vec<String> = fs
            .read_dir_aside(&at, &|| false)
            .expect("listing")
            .into_iter()
            .map(|e| e.name)
            .collect();
        found.sort();
        assert_eq!(found.len(), 100);
        assert!(found.contains(&"new.jpg".to_owned()) && !found.contains(&"00.jpg".to_owned()));
        assert!(infos(&dev) <= 101, "nothing was asked twice");
        // A folder inside it needs no second listing of the large one.
        dev.clear_ops();
        let sent = at.join("Sent").expect("uri");
        assert_eq!(fs.read_dir_aside(&sent, &|| false).expect("list").len(), 1);
        assert_eq!(infos(&dev), 1);
    }

    #[test]
    fn a_folder_the_user_left_goes_on_when_opened_again() {
        use std::sync::atomic::AtomicUsize;
        let dev = FakeDevice::new();
        let big = dev.add_folder(0, "Big");
        for i in 0..100 {
            dev.add_file(big, &format!("{i:02}.jpg"), b"x");
        }
        let fs = fs(&dev).list_in_parts();
        let at = at(&format!("{STORE}/Big"));
        let asked = AtomicUsize::new(0);
        let left = || asked.fetch_add(1, Ordering::SeqCst) >= 6;
        assert!(matches!(
            fs.read_dir_until(&at, &left),
            Err(FmError::Cancelled)
        ));
        dev.clear_ops();
        let all = fs.read_dir_until(&at, &|| false).expect("listing");
        assert_eq!(all.len(), 100);
        let infos = |dev: &FakeDevice| {
            let asked = dev.ops();
            asked.iter().filter(|o| **o == op::GET_OBJECT_INFO).count()
        };
        assert!(infos(&dev) < 100, "went on where it was");
        // Refreshed by the user: everything is read again.
        dev.clear_ops();
        assert!(fs.read_dir_until(&at, &|| false).is_ok());
        assert_eq!(infos(&dev), 100);
    }

    #[test]
    fn a_listing_over_usb_stops_between_its_requests() {
        use std::sync::atomic::AtomicUsize;
        let dev = FakeDevice::new();
        let big = dev.add_folder(0, "Big");
        dev.add_file(big, "a.jpg", b"x");
        let fs = fs(&dev);
        let at = at(&format!("{STORE}/Big"));
        fs.read_dir(&at).expect("connected");
        dev.clear_ops();
        let asked = AtomicUsize::new(0);
        let left = || asked.fetch_add(1, Ordering::SeqCst) >= 2;
        assert!(matches!(
            fs.read_dir_until(&at, &left),
            Err(FmError::Cancelled)
        ));
        assert_eq!(dev.ops(), [op::GET_OBJECT_PROP_LIST]);
        assert_eq!(fs.read_dir(&at).expect("usable").len(), 1);
    }

    #[test]
    fn a_background_call_waits_for_the_user() {
        let dev = FakeDevice::new();
        let photo = dev.add_file(0, "IMG.jpg", b"photo");
        dev.set_thumb(photo, b"thumb");
        let fs = Arc::new(fs(&dev));
        let file = at(&format!("{STORE}/IMG.jpg"));
        fs.stat(&file).expect("connected");
        let waiting = fs.urgent.hold(file.mtp_device().expect("key"));
        let (other, photo) = (Arc::clone(&fs), file.clone());
        let thumb = std::thread::spawn(move || other.thumbnail(&photo));
        std::thread::sleep(Duration::from_millis(100));
        assert!(!thumb.is_finished());
        // The user's own calls go on meanwhile.
        assert!(fs.stat(&file).is_ok());
        assert!(!thumb.is_finished());
        drop(waiting);
        let got = thumb.join().expect("thread").ok().flatten();
        assert_eq!(got.as_deref(), Some(&b"thumb"[..]));
    }

    #[test]
    fn a_slow_list_of_ids_is_interrupted() {
        let dev = Stalling::default();
        lock(&dev.state.0).quiet_list = true;
        let fs = stalling_fs(&dev).list_in_parts();
        let began = Instant::now();
        let left = || began.elapsed() > Duration::from_millis(150);
        let listed = fs.read_dir_until(&at("/Internal"), &left);
        assert!(matches!(listed, Err(FmError::Cancelled)), "{listed:?}");
        assert!(began.elapsed() < Duration::from_secs(5));
        assert_eq!(dev.counts().0, 1);
        lock(&dev.state.0).quiet_list = false;
        assert!(fs.read_dir(&at("/Internal")).is_ok(), "still usable");
    }

    #[test]
    fn the_quickest_listing_makes_room() {
        let dev = FakeDevice::new();
        let fs = fs(&dev);
        let root = at(STORE);
        fs.read_dir(&root).expect("connected");
        fs.with(&root, |p| {
            p.folders.clear();
            let now = Instant::now();
            p.remember("/slow", now, Duration::from_secs(70), Vec::new());
            for i in 0..2 * CACHED_FOLDERS {
                p.remember(&format!("/{i}"), now, Duration::from_millis(5), Vec::new());
            }
            assert_eq!(p.folders.len(), CACHED_FOLDERS);
            assert!(p.folders.contains_key("/slow"));
            Ok(())
        })
        .expect("phone");
    }

    #[test]
    fn many_new_files_are_listed_together() {
        let dev = FakeDevice::new();
        let dcim = dev.add_folder(0, "DCIM");
        let fs = fs(&dev);
        let at = at(&format!("{STORE}/DCIM"));
        assert!(names(&fs, &at).is_empty());
        for i in 0..=FEW {
            dev.add_file(dcim, &format!("{i}.jpg"), b"x");
        }
        dev.clear_ops();
        assert_eq!(checked(&fs, &at).len(), FEW + 1);
        let asked = dev.ops();
        let infos = asked.iter().filter(|o| **o == op::GET_OBJECT_INFO).count();
        assert_eq!(infos, FEW + 1, "each new file once");
    }

    #[test]
    fn a_resized_file_shows_at_the_next_full_check() {
        let dev = FakeDevice::new();
        let a = dev.add_file(0, "a.txt", b"one");
        let at = at(STORE);
        let quick = fs(&dev);
        let full = fs(&dev).full_check_every(Duration::ZERO);
        for fs in [&quick, &full] {
            assert_eq!(names(fs, &at), ["a.txt"]);
        }
        dev.report_size(a, 9);
        assert_eq!(checked(&quick, &at), [("a.txt".to_owned(), Some(3))]);
        // A slow listing waits longer; this one took microseconds.
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(checked(&full, &at), [("a.txt".to_owned(), Some(9))]);
    }

    #[test]
    fn a_folder_deleted_or_replaced_on_the_phone_is_noticed() {
        let dev = FakeDevice::new();
        let dcim = dev.add_folder(0, "DCIM");
        let fs = fs(&dev);
        let at = at(&format!("{STORE}/DCIM"));
        assert!(names(&fs, &at).is_empty());
        dev.remove(dcim);
        assert!(matches!(
            fs.check(&at, &|| false),
            Err(FmError::NotFound(_))
        ));
        let again = dev.add_folder(0, "DCIM");
        dev.add_file(again, "new.jpg", b"x");
        assert_eq!(checked(&fs, &at), [("new.jpg".to_owned(), Some(1))]);
    }

    #[test]
    fn a_folder_goes_in_one_request() {
        let dev = FakeDevice::new();
        let trip = dev.add_folder(0, "Trip");
        for i in 0..20 {
            dev.add_file(trip, &format!("p{i}.jpg"), b"jpg");
        }
        let sub = dev.add_folder(trip, "Sub");
        dev.add_file(sub, "x.jpg", b"x");
        dev.add_file(0, "keep.jpg", b"k");
        let fs = fs(&dev);
        assert_eq!(names(&fs, &at(STORE)), ["Trip", "keep.jpg"]);
        dev.clear_ops();
        let r = fs.remove_tree(&at(&format!("{STORE}/Trip")));
        assert!(matches!(r, Some(Ok(()))), "{r:?}");
        let deletes = dev
            .ops()
            .iter()
            .filter(|&&o| o == op::DELETE_OBJECT)
            .count();
        assert_eq!(deletes, 1);
        assert_eq!(names(&fs, &at(STORE)), ["keep.jpg"]);
        // A file is not a tree; a storage never is.
        assert!(fs.remove_tree(&at(&format!("{STORE}/keep.jpg"))).is_none());
        assert!(fs.remove_tree(&at(STORE)).is_none());
    }

    #[test]
    fn copying_many_files_in_does_not_list_the_folder_for_each() {
        let dev = FakeDevice::new();
        dev.add_folder(0, "Up");
        let fs = fs(&dev);
        let dir = format!("{STORE}/Up");
        assert!(names(&fs, &at(&dir)).is_empty());
        dev.clear_ops();
        for i in 0..50 {
            let uri = at(&format!("{dir}/p{i}.jpg"));
            // What a copy job does: look for a clash, then write.
            assert!(matches!(fs.stat(&uri), Err(FmError::NotFound(_))));
            let mut w = fs
                .open_write(
                    &uri,
                    WriteOpts {
                        size: Some(3),
                        ..WriteOpts::default()
                    },
                )
                .expect("open");
            w.write_all(b"jpg").expect("write");
            w.flush().expect("flush");
        }
        let lists = dev
            .ops()
            .iter()
            .filter(|&&o| o == op::GET_OBJECT_PROP_LIST)
            .count();
        assert!(
            lists <= crate::session::LISTED.len(),
            "{lists} listing requests"
        );
        assert_eq!(names(&fs, &at(&dir)).len(), 50);
        // Deleting them does not list for each either.
        dev.clear_ops();
        for i in 0..50 {
            fs.remove(&at(&format!("{dir}/p{i}.jpg"))).expect("remove");
        }
        let lists = dev
            .ops()
            .iter()
            .filter(|&&o| o == op::GET_OBJECT_PROP_LIST)
            .count();
        assert!(
            lists <= crate::session::LISTED.len(),
            "{lists} listing requests"
        );
        assert!(names(&fs, &at(&dir)).is_empty());
    }

    #[test]
    fn an_unplugged_phone_reconnects_on_next_use() {
        let slot = Arc::new(Mutex::new(FakeDevice::new()));
        let fs = MtpFs::with_transport({
            let slot = Arc::clone(&slot);
            Box::new(move |_| {
                let dev = slot.lock().unwrap_or_else(PoisonError::into_inner).clone();
                Ok(Box::new(dev.transport()) as Box<dyn Transport>)
            })
        });
        assert!(fs.read_dir(&at(STORE)).is_ok());
        slot.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .fault(Fault::Disconnect);
        let err = fs.read_dir(&at(STORE)).err().map(|e| e.to_string());
        assert!(err.is_some_and(|e| e.contains("disconnected")));
        // Plugged in again: the next use opens a new session.
        let again = FakeDevice::new();
        again.add_file(0, "back", b"1");
        *slot.lock().unwrap_or_else(PoisonError::into_inner) = again;
        assert_eq!(names(&fs, &at(STORE)), ["back"]);
    }

    #[test]
    fn thumbnails_come_from_the_phone() {
        let dev = FakeDevice::new();
        let photo = dev.add_file(0, "IMG.jpg", &vec![0u8; 3 * CHUNK]);
        dev.set_thumb(photo, b"jpeg thumb");
        dev.add_file(0, "plain.txt", b"x");
        let fs = fs(&dev);
        let thumb = fs.thumbnail(&at(&format!("{STORE}/IMG.jpg")));
        assert_eq!(thumb.ok().flatten().as_deref(), Some(&b"jpeg thumb"[..]));
        assert!(matches!(
            fs.thumbnail(&at(&format!("{STORE}/plain.txt"))),
            Ok(None)
        ));
        assert!(matches!(fs.thumbnail(&at(STORE)), Ok(None)));
    }

    #[test]
    fn a_locked_phone_says_so() {
        let dev = FakeDevice::new();
        dev.lock_screen(true);
        let fs = fs(&dev);
        let err = fs.read_dir(&root()).err().map(|e| e.to_string());
        assert!(err.is_some_and(|e| e.contains("Unlock your phone")));
        dev.lock_screen(false);
        assert_eq!(names(&fs, &root()), ["Internal shared storage"]);
    }

    /// A phone whose transfers stall until they are interrupted, as a phone that stops
    /// answering mid-file does. Listings never stall.
    #[derive(Clone, Default)]
    struct Stalling {
        state: Arc<(Mutex<StallState>, Condvar)>,
        /// Reads deliver [`STEADY`] buffers and end instead of stalling.
        steady: bool,
    }

    const STEADY: usize = 20;

    #[derive(Default)]
    struct StallState {
        /// Listings go silent until interrupted.
        quiet_list: bool,
        /// Listings take long but report progress all along.
        slow_list: bool,
        /// Reads must go as one call to the end (like Windows Portable Devices).
        one_stream: bool,
        /// Reads fail with "disconnected" after their first buffer.
        drop_reads: bool,
        /// Read calls, in order: "from <offset>" or "range".
        reads: Vec<String>,
        /// Sessions opened.
        connects: u32,
        progress: Option<Progress>,
        stalled: bool,
        interrupted: u32,
        /// Interrupts that arrived while no transfer was stalled (they would have hit
        /// someone else's operation).
        stray: u32,
    }

    impl Stalling {
        fn stall(&self) -> Result<u64, MtpError> {
            let (m, cv) = &*self.state;
            let mut g = lock(m);
            g.stalled = true;
            cv.notify_all();
            let start = g.interrupted;
            while g.interrupted == start {
                g = cv
                    .wait_timeout(g, Duration::from_secs(20))
                    .unwrap_or_else(PoisonError::into_inner)
                    .0;
                if !g.stalled {
                    break;
                }
            }
            g.stalled = false;
            Err(MtpError::Cancelled)
        }

        fn wait_stalled(&self) {
            let (m, cv) = &*self.state;
            let mut g = lock(m);
            let until = Instant::now() + Duration::from_secs(10);
            while !g.stalled && Instant::now() < until {
                g = cv
                    .wait_timeout(g, Duration::from_millis(50))
                    .unwrap_or_else(PoisonError::into_inner)
                    .0;
            }
        }

        fn counts(&self) -> (u32, u32) {
            let g = lock(&self.state.0);
            (g.interrupted, g.stray)
        }
    }

    impl Device for Stalling {
        fn interrupter(&self) -> Option<Interrupt> {
            let state = Arc::clone(&self.state);
            Some(Arc::new(move || {
                let (m, cv) = &*state;
                let mut g = lock(m);
                if g.stalled {
                    g.interrupted += 1;
                } else {
                    g.stray += 1;
                }
                cv.notify_all();
            }))
        }
        fn set_progress(&mut self, hook: Progress) {
            lock(&self.state.0).progress = Some(hook);
        }
        fn storages(&mut self) -> Result<Vec<(Id, StorageInfo)>, MtpError> {
            let info = StorageInfo {
                description: "Internal".into(),
                ..StorageInfo::default()
            };
            Ok(vec![(Id::Name("s1".into()), info)])
        }
        fn list(&mut self, _: Place<'_>) -> Result<Vec<Item>, MtpError> {
            let (quiet, slow, progress) = {
                let g = lock(&self.state.0);
                (g.quiet_list, g.slow_list, g.progress.clone())
            };
            if quiet {
                self.stall()?;
            }
            if slow {
                for _ in 0..12 {
                    std::thread::sleep(Duration::from_millis(50));
                    if let Some(tick) = &progress {
                        tick();
                    }
                }
            }
            Ok(vec![
                Item {
                    id: Id::Name("big".into()),
                    name: "big.mp4".into(),
                    dir: false,
                    size: Some(1 << 30),
                    modified: None,
                },
                Item {
                    id: Id::Name("small".into()),
                    name: "small.jpg".into(),
                    dir: false,
                    size: Some(1000),
                    modified: None,
                },
            ])
        }
        fn item(&mut self, _: &Id) -> Result<Option<Item>, MtpError> {
            Ok(None)
        }
        fn ranges(&self, _: Option<u64>) -> bool {
            true
        }
        fn split_reads(&self) -> bool {
            !lock(&self.state.0).one_stream
        }
        fn read_from(
            &mut self,
            _: &Id,
            offset: u64,
            sink: &mut dyn Write,
            _: &dyn Fn() -> bool,
        ) -> Result<u64, MtpError> {
            lock(&self.state.0).reads.push(format!("from {offset}"));
            for _ in 0..STEADY {
                sink.write_all(&vec![7u8; CHUNK]).map_err(MtpError::Io)?;
            }
            Ok((STEADY * CHUNK) as u64)
        }
        fn download(
            &mut self,
            _: &Id,
            _: &mut dyn Write,
            _: &dyn Fn() -> bool,
        ) -> Result<u64, MtpError> {
            self.stall()
        }
        fn download_range(
            &mut self,
            _: &Id,
            _: u64,
            _: u32,
            sink: &mut dyn Write,
            _: &dyn Fn() -> bool,
        ) -> Result<u64, MtpError> {
            let drop_reads = {
                let mut g = lock(&self.state.0);
                g.reads.push("range".into());
                g.drop_reads
            };
            if drop_reads {
                sink.write_all(&vec![7u8; CHUNK]).map_err(MtpError::Io)?;
                return Err(MtpError::Transport(TransportError::Disconnected));
            }
            if self.steady {
                for _ in 0..STEADY {
                    sink.write_all(&vec![7u8; CHUNK]).map_err(MtpError::Io)?;
                }
                return Ok((STEADY * CHUNK) as u64);
            }
            // Some data first, then the phone stops answering.
            sink.write_all(&vec![7u8; CHUNK]).map_err(MtpError::Io)?;
            self.stall()
        }
        fn thumbnail(&mut self, _: &Id) -> Result<Vec<u8>, MtpError> {
            Ok(Vec::new())
        }
        fn create_folder(&mut self, _: Place<'_>, _: &str) -> Result<Id, MtpError> {
            Ok(Id::Name("dir".into()))
        }
        fn upload(
            &mut self,
            _: Place<'_>,
            _: &str,
            _: u64,
            src: &mut dyn Read,
            _: &dyn Fn() -> bool,
        ) -> Result<Id, MtpError> {
            // Takes part of the data, then stalls.
            let mut part = [0u8; 16];
            src.read_exact(&mut part).map_err(MtpError::Io)?;
            self.stall().map(|_| Id::Name("new".into()))
        }
        fn delete(&mut self, _: &Id) -> Result<(), MtpError> {
            Ok(())
        }
        fn rename(&mut self, _: &Id, _: &str) -> Result<(), MtpError> {
            Ok(())
        }
        fn move_to(&mut self, _: &Id, _: Place<'_>) -> Result<(), MtpError> {
            Ok(())
        }
    }

    fn stalling_fs(dev: &Stalling) -> MtpFs {
        let dev = dev.clone();
        MtpFs::with_connector(Box::new(move |_| {
            lock(&dev.state.0).connects += 1;
            Ok(Box::new(dev.clone()) as Box<dyn Device>)
        }))
    }

    fn connects(dev: &Stalling) -> u32 {
        lock(&dev.state.0).connects
    }

    /// Run `f` on a thread; `None` if it did not finish in time (it hangs).
    fn within<R: Send + 'static>(f: impl FnOnce() -> R + Send + 'static) -> Option<R> {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(f());
        });
        rx.recv_timeout(Duration::from_secs(10)).ok()
    }

    #[test]
    fn dropping_a_reader_stops_a_stalled_phone_and_frees_it() {
        let dev = Stalling::default();
        let fs = Arc::new(stalling_fs(&dev));
        let file = at("/Internal/big.mp4");
        let mut r = fs.open_read(&file).expect("open");
        let mut head = [0u8; 4096];
        r.read_exact(&mut head).expect("first bytes");
        assert_eq!(head[0], 7);
        dev.wait_stalled();
        drop(r);
        // The phone answers again: a listing no longer waits behind the stalled transfer.
        let lister = Arc::clone(&fs);
        let listed = within(move || {
            lister
                .read_dir(&at("/Internal"))
                .map(|v| v.len())
                .unwrap_or(0)
        });
        assert_eq!(listed, Some(2));
        assert_eq!(dev.counts(), (1, 0), "one interrupt, aimed at the transfer");
    }

    #[test]
    fn dropping_an_unfinished_writer_does_not_hang_on_a_stalled_phone() {
        let dev = Stalling::default();
        let fs = Arc::new(stalling_fs(&dev));
        let opts = WriteOpts {
            create: true,
            size: Some(1 << 20),
            ..WriteOpts::default()
        };
        let mut w = fs.open_write(&at("/Internal/new.bin"), opts).expect("open");
        w.write_all(&[1u8; 64]).expect("write");
        w.flush().expect("hand over");
        dev.wait_stalled();
        assert_eq!(within(move || drop(w)), Some(()), "drop returned");
        assert_eq!(dev.counts(), (1, 0));
    }

    #[test]
    fn a_reader_dropped_between_transfers_interrupts_nothing() {
        let dev = Stalling::default();
        let fs = stalling_fs(&dev);
        let file = at("/Internal/big.mp4");
        let phone = fs.phone(&file).expect("phone");
        let item = lock(&phone).object(&file).expect("object");
        let r = PhoneReader::start(Arc::clone(&phone), item, 0, true);
        dev.wait_stalled();
        // The transfer ends on its own (the phone answered).
        {
            let (m, cv) = &*dev.state;
            lock(m).stalled = false;
            cv.notify_all();
        }
        let until = Instant::now() + Duration::from_secs(10);
        while r.flight.active() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(!r.flight.active(), "the read thread left the phone");
        // A listing runs; then the reader goes. Nothing may be interrupted.
        assert_eq!(fs.read_dir(&at("/Internal")).map(|v| v.len()).ok(), Some(2));
        drop(r);
        assert_eq!(
            dev.counts(),
            (0, 0),
            "no interrupt once the transfer is over"
        );
    }

    #[test]
    fn a_silent_phone_is_stopped_while_reading_and_says_so() {
        let dev = Stalling::default();
        let fs = Arc::new(stalling_fs(&dev).stall_after(Duration::from_millis(200)));
        let mut r = fs.open_read(&at("/Internal/big.mp4")).expect("open");
        let mut head = [0u8; 4096];
        r.read_exact(&mut head).expect("first bytes");
        let rest = within(move || {
            let mut sink = Vec::new();
            r.read_to_end(&mut sink).map_err(|e| e.to_string())
        });
        let err = rest
            .expect("the read ended")
            .expect_err("a stalled phone fails the read");
        assert!(err.contains("stopped responding"), "{err}");
        assert_eq!(
            dev.counts(),
            (1, 0),
            "the watchdog interrupted the stalled call"
        );
        let lister = Arc::clone(&fs);
        let listed = within(move || lister.read_dir(&at("/Internal")).map(|v| v.len()).ok());
        assert_eq!(listed, Some(Some(2)), "the phone is usable again");
        assert_eq!(
            connects(&dev),
            2,
            "on a new session: the stalled one may be wedged"
        );
    }

    #[test]
    fn a_silent_phone_is_stopped_while_writing_and_says_so() {
        let dev = Stalling::default();
        let fs = stalling_fs(&dev).stall_after(Duration::from_millis(200));
        let opts = WriteOpts {
            create: true,
            size: Some(1 << 20),
            ..WriteOpts::default()
        };
        let mut w = fs.open_write(&at("/Internal/new.bin"), opts).expect("open");
        let done = within(move || {
            w.write_all(&vec![1u8; 1 << 20])?;
            w.flush()
        });
        let err = done
            .expect("the write ended")
            .expect_err("a stalled phone fails the write");
        assert!(err.to_string().contains("stopped responding"), "{err}");
        assert_eq!(dev.counts(), (1, 0));
    }

    #[test]
    fn a_slow_reader_is_not_mistaken_for_a_silent_phone() {
        let dev = Stalling {
            steady: true,
            ..Stalling::default()
        };
        let fs = stalling_fs(&dev).stall_after(Duration::from_millis(100));
        let mut r = fs.open_read(&at("/Internal/big.mp4")).expect("open");
        let mut head = vec![0u8; CHUNK];
        r.read_exact(&mut head).expect("first buffer");
        // The destination is slow: the transfer waits on us, far past the stall limit.
        std::thread::sleep(Duration::from_millis(600));
        let mut rest = Vec::new();
        r.read_to_end(&mut rest).expect("the read completes");
        assert_eq!(head.len() + rest.len(), STEADY * CHUNK);
        assert_eq!(dev.counts(), (0, 0), "no interrupt");
    }

    fn set(dev: &Stalling, f: impl FnOnce(&mut StallState)) {
        f(&mut lock(&dev.state.0));
    }

    #[test]
    fn a_silent_phone_is_stopped_during_a_small_read() {
        let dev = Stalling::default();
        let fs = Arc::new(stalling_fs(&dev).stall_after(Duration::from_millis(200)));
        let reader = Arc::clone(&fs);
        let read = within(move || {
            reader
                .open_read(&at("/Internal/small.jpg"))
                .map(|_| ())
                .map_err(|e| e.to_string())
        });
        let err = read
            .expect("the read ended")
            .expect_err("a stalled phone fails it");
        assert!(err.contains("stopped responding"), "{err}");
        assert_eq!(dev.counts(), (1, 0));
        let lister = Arc::clone(&fs);
        let listed = within(move || lister.read_dir(&at("/Internal")).map(|v| v.len()).ok());
        assert_eq!(listed, Some(Some(2)), "the phone is usable again");
    }

    #[test]
    fn a_silent_listing_is_stopped_and_the_next_one_works() {
        let dev = Stalling::default();
        let fs = Arc::new(stalling_fs(&dev).stall_after(Duration::from_millis(200)));
        set(&dev, |s| s.quiet_list = true);
        let lister = Arc::clone(&fs);
        let listed = within(move || {
            lister
                .read_dir(&at("/Internal"))
                .map(|v| v.len())
                .map_err(|e| e.to_string())
        });
        let err = listed
            .expect("the listing ended")
            .expect_err("silent listing fails");
        assert!(err.contains("stopped responding"), "{err}");
        assert_eq!(dev.counts(), (1, 0));
        set(&dev, |s| s.quiet_list = false);
        assert_eq!(fs.read_dir(&at("/Internal")).map(|v| v.len()).ok(), Some(2));
        assert_eq!(connects(&dev), 2, "a new session after the stall");
    }

    #[test]
    fn a_long_listing_that_shows_progress_is_not_stopped() {
        let dev = Stalling::default();
        let fs = stalling_fs(&dev).stall_after(Duration::from_millis(400));
        set(&dev, |s| s.slow_list = true);
        // 600 ms in all, more than the limit, but about 50 ms between answers: a busy
        // machine may oversleep a lot before that looks like a stall.
        assert_eq!(fs.read_dir(&at("/Internal")).map(|v| v.len()).ok(), Some(2));
        assert_eq!(dev.counts(), (0, 0), "no interrupt");
    }

    #[test]
    fn a_usb_phone_is_unaffected_by_a_short_stall_limit() {
        // The fake USB phone: transfers time out in the transport instead.
        let dev = FakeDevice::new();
        let fs = fs(&dev).stall_after(Duration::from_millis(10));
        std::thread::sleep(Duration::from_millis(50));
        assert!(fs.read_dir(&root()).is_ok());
    }

    #[test]
    fn one_stream_devices_read_large_files_in_one_call() {
        let dev = Stalling::default();
        set(&dev, |s| s.one_stream = true);
        let fs = stalling_fs(&dev);
        let file = at("/Internal/big.mp4");
        let mut all = Vec::new();
        fs.open_read(&file)
            .expect("open")
            .read_to_end(&mut all)
            .expect("read");
        assert_eq!(all.len(), STEADY * CHUNK);
        let mut tail = Vec::new();
        fs.open_read_at(&file, 5000)
            .expect("open mid-file")
            .read_to_end(&mut tail)
            .expect("read");
        assert_eq!(
            lock(&dev.state.0).reads,
            ["from 0", "from 5000"],
            "no ranged parts: each read is one stream, seeking only when asked to"
        );
    }

    #[test]
    fn a_phone_lost_during_a_read_gets_a_new_session_next_time() {
        let dev = Stalling::default();
        set(&dev, |s| s.drop_reads = true);
        let fs = stalling_fs(&dev);
        let mut r = fs.open_read(&at("/Internal/big.mp4")).expect("open");
        let err = r
            .read_to_end(&mut Vec::new())
            .expect_err("the phone went away");
        assert!(err.to_string().contains("disconnected"), "{err}");
        assert_eq!(connects(&dev), 1);
        set(&dev, |s| s.drop_reads = false);
        assert_eq!(fs.read_dir(&at("/Internal")).map(|v| v.len()).ok(), Some(2));
        assert_eq!(connects(&dev), 2, "the lost session was not reused");
    }
}
