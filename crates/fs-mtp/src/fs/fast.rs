//! The ADB fast path for a phone (change `add-phone-backend`, decision D3b): when the user
//! switched it on for a phone and allowed USB debugging, the phone's main storage is served
//! over ADB (listings, whole-file reads, writes, folders, moves, removals). Thumbnails,
//! free space and reads that start mid-file stay on MTP, and so does every other storage.
//!
//! Connecting may wait for the user to tap "Allow USB debugging?", so it happens only in
//! [`MtpFs::connect_fast_path`], which the engine calls on a background thread; file calls
//! use ADB only once it is connected, and MTP until then. Requests share the connection,
//! each on its own stream. A read-only call whose ADB request fails (refused folder, lost
//! connection) is answered over MTP instead; a write
//! that started over ADB reports its own error. A lost connection is reopened by the next
//! `connect_fast_path`, never by a file call.

use std::collections::HashMap;
use std::io::{self, Cursor, Read, Write};
use std::sync::mpsc::sync_channel;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, SystemTime};

use fm_vfs::{Entry, EntryKind, FmError, VfsUri};

use super::{
    CHUNK, ChannelSink, Flight, Interrupt, MtpFs, QUEUE, SCHEME, SMALL, Upload, lock, segments,
    time, usable,
};
use crate::adb::shell;
use crate::adb::{AdbError, AdbKey, Connection, Dirent, PROMPT, Shared, Stat, Sync as SyncSession};
use crate::session::{Transport, TransportError};

/// Opens the ADB transport to a phone by device key.
pub type AdbConnector =
    Box<dyn Fn(&str) -> Result<Box<dyn Transport>, TransportError> + Send + Sync>;

/// The main storage as ADB sees it (the user's own files; MTP's first storage).
pub const PRIMARY_ROOT: &str = "/sdcard";

/// The main storage's name when MTP cannot tell it (another program holds File transfer,
/// or the phone is set to charge only): what Android calls it.
pub const FALLBACK_PRIMARY: &str = "Internal shared storage";

/// The fast path's state for one phone, for Devices.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FastPath {
    Off,
    /// Switched on, not connected yet (the phone may be asking "Allow USB debugging?").
    Connecting,
    On,
    /// Switched on, but ADB cannot be used; why, worded for the user.
    Unavailable(String),
    /// Switched on, and the phone was released: connects again when the phone is used.
    Released,
}

/// A phone's ADB connection, shared by every request: each opens its own stream, so a
/// listing goes between the payloads of a long transfer and transfers run side by side.
pub(crate) type Adb = Shared<Box<dyn Transport>>;

pub(crate) struct Link {
    conn: Adb,
    /// The name of MTP's first storage, once known: the storage ADB serves.
    primary: Mutex<Option<String>>,
}

enum State {
    /// Switched on; the next `connect` tries.
    Wanted,
    Connecting,
    Ready(Arc<Link>),
    /// `retry`: a lost connection, worth trying again; otherwise only after a re-plug or the
    /// switch being turned on again (it would ask the user again).
    Failed {
        why: String,
        retry: bool,
    },
    /// Released by the user: not connected again until the phone is used.
    Released,
}

/// Every phone's fast path.
pub(crate) struct Fast {
    connect: Option<AdbConnector>,
    prompt: Duration,
    phones: Mutex<HashMap<String, State>>,
    /// Signalled whenever a phone leaves `Connecting`.
    settled: Condvar,
}

impl Fast {
    pub(crate) fn new(connect: Option<AdbConnector>) -> Self {
        Self {
            connect,
            prompt: PROMPT,
            phones: Mutex::new(HashMap::new()),
            settled: Condvar::new(),
        }
    }

    /// On keeps the current state (a refused phone is not asked again by itself); off
    /// then on starts over.
    fn set(&self, key: &str, on: bool) {
        let mut phones = lock(&self.phones);
        if on {
            phones.entry(key.to_owned()).or_insert(State::Wanted);
        } else {
            phones.remove(key);
            self.settled.notify_all();
        }
    }

    fn status(&self, key: &str) -> FastPath {
        match lock(&self.phones).get(key) {
            None => FastPath::Off,
            Some(State::Wanted | State::Connecting) => FastPath::Connecting,
            Some(State::Ready(_)) => FastPath::On,
            Some(State::Failed { why, .. }) => FastPath::Unavailable(why.clone()),
            Some(State::Released) => FastPath::Released,
        }
    }

    fn needs_connect(&self, key: &str) -> bool {
        matches!(
            lock(&self.phones).get(key),
            Some(State::Wanted | State::Failed { retry: true, .. })
        )
    }

    pub(crate) fn link(&self, key: &str) -> Option<Arc<Link>> {
        match lock(&self.phones).get(key) {
            Some(State::Ready(link)) => Some(Arc::clone(link)),
            _ => None,
        }
    }

    /// The connection `link` broke (`e`); the next `connect` opens a new one.
    pub(crate) fn lost(&self, key: &str, link: &Arc<Link>, e: &AdbError) {
        let mut phones = lock(&self.phones);
        if matches!(phones.get(key), Some(State::Ready(l)) if Arc::ptr_eq(l, link)) {
            crate::log::warn(key, || {
                format!("fast transfers (USB debugging) connection lost: {e}")
            });
            phones.insert(
                key.to_owned(),
                State::Failed {
                    why: format!("the USB debugging connection was lost ({e})"),
                    retry: true,
                },
            );
        }
    }

    /// Close the connection and keep it closed until [`Fast::wake`].
    fn release(&self, key: &str) {
        let mut phones = lock(&self.phones);
        if phones.contains_key(key) {
            phones.insert(key.to_owned(), State::Released);
            self.settled.notify_all();
        }
    }

    /// The phone is used again: a released connection is due on the next connect.
    fn wake(&self, key: &str) {
        let mut phones = lock(&self.phones);
        if matches!(phones.get(key), Some(State::Released)) {
            phones.insert(key.to_owned(), State::Wanted);
        }
    }

    /// The phone was unplugged: connect again when it is back.
    fn unplugged(&self, key: &str) {
        let mut phones = lock(&self.phones);
        // A released phone stays closed until it is opened again.
        if phones.contains_key(key) && !matches!(phones.get(key), Some(State::Released)) {
            phones.insert(key.to_owned(), State::Wanted);
            self.settled.notify_all();
        }
    }

    fn connect(&self, key: &str) -> Result<(), FmError> {
        {
            let mut phones = lock(&self.phones);
            match phones.get(key) {
                None => {
                    return Err(FmError::Unsupported(
                        "fast transfers are off for this phone",
                    ));
                }
                Some(State::Ready(_)) => return Ok(()),
                // Another caller is connecting: its outcome is this call's.
                Some(State::Connecting) => return self.join(phones, key),
                Some(_) => {}
            }
            phones.insert(key.to_owned(), State::Connecting);
        }
        crate::log::info(key, || {
            "fast transfers (USB debugging) connecting; tap Allow on the phone if it asks".into()
        });
        let started = std::time::Instant::now();
        let result = match &self.connect {
            None => Err(AdbError::Transport(TransportError::Other(NO_ADB.into()))),
            Some(open) => AdbKey::session()
                .map_err(AdbError::from)
                .and_then(|k| Ok((k, open(key)?)))
                .and_then(|(k, t)| Connection::connect(t, &k, self.prompt)),
        };
        let mut phones = lock(&self.phones);
        if !matches!(phones.get(key), Some(State::Connecting)) {
            // Switched off or unplugged meanwhile.
            return Err(FmError::Unsupported(GAVE_UP));
        }
        let outcome = match result {
            Ok(conn) => {
                let link = Link {
                    conn: Shared::new(conn),
                    primary: Mutex::new(None),
                };
                phones.insert(key.to_owned(), State::Ready(Arc::new(link)));
                crate::log::info(key, || {
                    format!(
                        "fast transfers (USB debugging) connected ({:.2} s)",
                        started.elapsed().as_secs_f64()
                    )
                });
                Ok(())
            }
            Err(e) => {
                let why = unavailable(&e);
                // A silent phone, or a USB hiccup (a phone re-enumerates for a moment after
                // a USB debugging session ends): try again on the next Devices scan. A
                // refusal, a missing interface or another program holding it waits.
                let retry = matches!(
                    e,
                    AdbError::Transport(TransportError::Timeout | TransportError::Other(_))
                );
                crate::log::warn(key, || {
                    format!("fast transfers (USB debugging) not available: {why}")
                });
                phones.insert(
                    key.to_owned(),
                    State::Failed {
                        why: why.clone(),
                        retry,
                    },
                );
                Err(FmError::backend(SCHEME, why))
            }
        };
        self.settled.notify_all();
        outcome
    }

    /// Waits for another caller's connect to `key` to finish and reports its outcome.
    fn join(
        &self,
        mut phones: std::sync::MutexGuard<'_, HashMap<String, State>>,
        key: &str,
    ) -> Result<(), FmError> {
        // The other caller waits at most `prompt` for the user, plus the USB open.
        let deadline = std::time::Instant::now() + self.prompt + Duration::from_secs(30);
        while matches!(phones.get(key), Some(State::Connecting)) {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            if left.is_zero() {
                return Err(FmError::backend(SCHEME, STILL_CONNECTING.to_owned()));
            }
            phones = match self.settled.wait_timeout(phones, left) {
                Ok((g, _)) => g,
                Err(poisoned) => poisoned.into_inner().0,
            };
        }
        match phones.get(key) {
            Some(State::Ready(_)) => Ok(()),
            Some(State::Failed { why, .. }) => Err(FmError::backend(SCHEME, why.clone())),
            _ => Err(FmError::Unsupported(GAVE_UP)),
        }
    }

    /// Whether phone `key` is still waiting for its fast path to connect.
    pub(crate) fn connecting(&self, key: &str) -> bool {
        matches!(
            lock(&self.phones).get(key),
            Some(State::Wanted | State::Connecting)
        )
    }
}

const GAVE_UP: &str =
    "fast transfers were switched off or the phone was unplugged while connecting";

/// Shown when a caller gives up waiting for another caller's connect.
pub(crate) const STILL_CONNECTING: &str = "fast transfers for this phone are still connecting: \
     unlock the phone and tap Allow on \"Allow USB debugging?\", then try again";

const NO_ADB: &str =
    "USB debugging is off on this phone (turn it on in Developer options, then plug it in again)";

const NOT_THIS_PHONE: &str =
    "this phone's USB debugging connection was not found (unplug it and plug it in again)";

/// Why the fast path cannot be used, for the user.
fn unavailable(e: &AdbError) -> String {
    match e {
        AdbError::Transport(TransportError::Busy(_)) => {
            "another program uses USB debugging (close adb or Android Studio, then try again)"
                .into()
        }
        AdbError::Transport(TransportError::Disconnected) => NO_ADB.into(),
        other => capitalised(&other.to_string()),
    }
}

fn capitalised(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map(|f| f.to_uppercase().chain(c).collect())
        .unwrap_or_default()
}

/// An error that leaves the connection unusable (as opposed to one file's trouble).
fn fatal(e: &AdbError) -> bool {
    matches!(
        e,
        AdbError::Transport(_) | AdbError::Protocol(_) | AdbError::Key(_) | AdbError::Unauthorized
    )
}

/// An ADB error for `uri`, as the file manager words it.
fn adb_error(e: AdbError, uri: &VfsUri) -> FmError {
    let at = || uri.to_string();
    match e {
        AdbError::Io(e) => FmError::Io(e),
        AdbError::Cancelled => FmError::Cancelled,
        AdbError::Refused(m) => {
            let l = m.to_ascii_lowercase();
            if l.contains("no such file") {
                FmError::NotFound(at())
            } else if l.contains("permission denied") || l.contains("read-only") {
                FmError::PermissionDenied(at())
            } else if l.contains("not empty") {
                FmError::NotEmpty(at())
            } else if l.contains("file exists") {
                FmError::AlreadyExists(at())
            } else if l.contains("not a directory") || l.contains("is a directory") {
                FmError::NotADirectory(at())
            } else if l.contains("no space") {
                FmError::NoSpace(at())
            } else {
                FmError::backend(SCHEME, capitalised(&m))
            }
        }
        other => FmError::backend(SCHEME, capitalised(&other.to_string())),
    }
}

fn kind(s: &Stat) -> EntryKind {
    if s.is_dir() {
        EntryKind::Dir
    } else {
        EntryKind::File
    }
}

fn adb_entry(uri: VfsUri, s: &Stat) -> Entry {
    let mut e = Entry::new(uri, kind(s));
    e.size = (!s.is_dir()).then_some(s.size);
    e.modified = time(Some(s.mtime));
    e
}

fn stat(c: &Adb, path: &str) -> Result<Option<Stat>, AdbError> {
    let mut s = SyncSession::open(c.clone())?;
    let st = s.stat(path)?;
    s.quit()?;
    Ok(st)
}

fn list(c: &Adb, path: &str) -> Result<Option<Vec<Dirent>>, AdbError> {
    let mut s = SyncSession::open(c.clone())?;
    let out = match s.stat(path)? {
        Some(st) if st.is_dir() => Some(s.list(path)?),
        Some(_) => return Err(AdbError::Refused("Not a directory".into())),
        None => None,
    };
    s.quit()?;
    Ok(out)
}

/// The folder and name of an ADB path.
fn split(path: &str) -> (&str, &str) {
    path.rsplit_once('/').unwrap_or(("", path))
}

fn now() -> u32 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| u32::try_from(d.as_secs()).unwrap_or(u32::MAX))
}

impl MtpFs {
    /// Phones over USB with an ADB fast path for those it is switched on for.
    pub fn with_adb(mut self, connect: AdbConnector) -> Self {
        self.fast = Arc::new(Fast::new(Some(connect)));
        self
    }

    /// ADB transports over USB: the phone's ADB interface, found by device key.
    pub fn usb_adb() -> AdbConnector {
        Box::new(|key| {
            let found = crate::usb::adb_candidates()?;
            // Keys from Windows Portable Devices come from a lowercased identity.
            let c = found
                .iter()
                .find(|c| {
                    let id = c.key();
                    super::device_key(&id) == key || super::device_key(&id.to_lowercase()) == key
                })
                .ok_or(if found.is_empty() {
                    TransportError::Disconnected
                } else {
                    TransportError::Other(NOT_THIS_PHONE.into())
                })?;
            Ok(Box::new(crate::usb::UsbTransport::open_adb(c)?) as Box<dyn Transport>)
        })
    }

    /// Switch the fast path on or off for phone `key`. On takes effect once
    /// [`connect_fast_path`](Self::connect_fast_path) succeeds; switching on again keeps
    /// the current state, off and on again starts over (and may ask the user again).
    pub fn set_fast_path(&self, key: &str, on: bool) {
        self.fast.set(key, on);
    }

    pub fn fast_path(&self, key: &str) -> FastPath {
        self.fast.status(key)
    }

    /// Whether `connect_fast_path` has something to do for `key`: switched on and not
    /// connected, never tried or lost (not refused: that waits for a re-plug).
    pub fn fast_path_pending(&self, key: &str) -> bool {
        self.fast.needs_connect(key)
    }

    /// Connect phone `key`'s fast path. Blocks while the phone asks the user to allow USB
    /// debugging (up to a minute): call it off the UI thread.
    pub fn connect_fast_path(&self, key: &str) -> Result<(), FmError> {
        self.fast.connect(key)
    }

    pub(crate) fn fast_unplugged(&self, key: &str) {
        self.fast.unplugged(key);
    }

    /// The ADB link and path for `uri`, when the fast path serves it.
    fn adb_route(&self, uri: &VfsUri) -> Option<(Arc<Link>, String)> {
        let key = uri.mtp_device()?;
        let link = self.fast.link(key)?;
        let segs = segments(uri);
        let (store, rest) = segs.split_first()?;
        let known = lock(&link.primary).clone();
        let primary = match known {
            Some(name) => name,
            None => {
                let name = self
                    .with(uri, |p| {
                        if p.stores.is_empty() {
                            p.refresh_stores()?;
                        }
                        Ok(p.stores.first().map(|s| s.name.clone()))
                    })
                    .ok()
                    .flatten()
                    .unwrap_or_else(|| FALLBACK_PRIMARY.to_owned());
                *lock(&link.primary) = Some(name.clone());
                name
            }
        };
        if *store != primary {
            return None;
        }
        // The storage itself with a slash: `/sdcard` is a link, and a v1 stat would not
        // follow it otherwise.
        let mut path = format!("{PRIMARY_ROOT}/");
        path.push_str(&rest.join("/"));
        Some((link, path))
    }

    /// A read-only call over ADB, on its own stream beside any transfer. `None` answers it
    /// over MTP: no route, or ADB failed (a refused folder, a lost connection). A missing
    /// file is an answer.
    fn adb_read<R>(
        &self,
        uri: &VfsUri,
        f: impl FnOnce(&Adb, &str) -> Result<R, AdbError>,
    ) -> Option<Result<R, FmError>> {
        let (link, path) = self.adb_route(uri)?;
        match f(&link.conn, &path) {
            Ok(r) => Some(Ok(r)),
            Err(e) => {
                if fatal(&e) {
                    self.fast
                        .lost(uri.mtp_device().unwrap_or_default(), &link, &e);
                    return None;
                }
                match adb_error(e, uri) {
                    FmError::NotFound(p) => Some(Err(FmError::NotFound(p))),
                    _ => None,
                }
            }
        }
    }

    /// A change over ADB, waiting for the link. `None`: no route (use MTP).
    fn adb_change<R>(
        &self,
        uri: &VfsUri,
        f: impl FnOnce(&Adb, &str) -> Result<R, FmError>,
    ) -> Option<Result<R, FmError>> {
        let (link, path) = self.adb_route(uri)?;
        let r = f(&link.conn, &path);
        if matches!(&r, Err(FmError::Backend { .. }))
            && let Err(e) = stat(&link.conn, &path)
            && fatal(&e)
        {
            // A broken connection shows as a backend error; a stat tells.
            self.fast
                .lost(uri.mtp_device().unwrap_or_default(), &link, &e);
        }
        self.stale(uri);
        Some(r)
    }

    /// The main storage's name when MTP failed but the fast path is on: the phone's root
    /// then shows that storage alone. Asks MTP nothing.
    pub(super) fn fast_root(&self, uri: &VfsUri) -> Option<String> {
        let link = self.fast.link(uri.mtp_device()?)?;
        let mut known = lock(&link.primary);
        Some(
            known
                .get_or_insert_with(|| FALLBACK_PRIMARY.to_owned())
                .clone(),
        )
    }

    /// Whether the fast path for `key` is off: then a busy phone's message says how to use
    /// it anyway.
    pub(super) fn fast_release(&self, key: &str) {
        self.fast.release(key);
    }

    pub(super) fn fast_wake(&self, key: &str) {
        self.fast.wake(key);
    }

    pub(super) fn fast_off(&self, key: &str) -> bool {
        self.fast.status(key) == FastPath::Off
    }

    pub(super) fn fast_read_dir(&self, uri: &VfsUri) -> Option<Result<Vec<Entry>, FmError>> {
        let listed = self.adb_read(uri, list)?;
        Some(listed.and_then(|l| {
            let l = l.ok_or_else(|| FmError::NotFound(uri.to_string()))?;
            Ok(l.iter()
                .filter(|d| usable(&d.name))
                .filter_map(|d| Some(adb_entry(uri.join(&d.name).ok()?, &d.stat)))
                .collect())
        }))
    }

    pub(super) fn fast_stat(&self, uri: &VfsUri) -> Option<Result<Entry, FmError>> {
        let st = self.adb_read(uri, stat)?;
        Some(st.and_then(|s| {
            let s = s.ok_or_else(|| FmError::NotFound(uri.to_string()))?;
            Ok(adb_entry(uri.clone(), &s))
        }))
    }

    /// A file over ADB from `skip` bytes in (received from the start, the first `skip`
    /// bytes dropped): small ones at once, large ones streamed by a thread.
    pub(super) fn fast_open_read(
        &self,
        uri: &VfsUri,
        skip: u64,
    ) -> Option<Result<Box<dyn Read + Send>, FmError>> {
        let (link, path) = self.adb_route(uri)?;
        let st = {
            match stat(&link.conn, &path) {
                Ok(Some(st)) => st,
                Ok(None) => return Some(Err(FmError::NotFound(uri.to_string()))),
                Err(e) => {
                    if fatal(&e) {
                        self.fast
                            .lost(uri.mtp_device().unwrap_or_default(), &link, &e);
                    }
                    return None;
                }
            }
        };
        if st.is_dir() {
            return Some(Err(FmError::NotADirectory(uri.to_string())));
        }
        if st.size <= SMALL {
            let mut data = Vec::new();
            let got = self.adb_read(uri, |c, p| {
                let mut s = SyncSession::open(c.clone())?;
                s.recv(p, &mut data, &|| false)?;
                s.quit()
            })?;
            return Some(got.map(|()| {
                let mut c = Cursor::new(data);
                c.set_position(skip);
                Box::new(c) as Box<dyn Read + Send>
            }));
        }
        let key = uri.mtp_device().unwrap_or_default().to_owned();
        Some(Ok(Box::new(AdbReader::start(
            Arc::clone(&self.fast),
            key,
            link,
            path,
            skip,
        ))))
    }

    /// Where a write over ADB goes, after the same checks as over MTP.
    pub(super) fn fast_target(
        &self,
        uri: &VfsUri,
        create: bool,
    ) -> Option<Result<AdbTarget, FmError>> {
        let (link, path) = self.adb_route(uri)?;
        let (dir, name) = split(&path);
        let checked =
            stat(&link.conn, &format!("{dir}/")).and_then(|p| Ok((p, stat(&link.conn, &path)?)));
        let (parent, existing) = match checked {
            Ok(found) => found,
            Err(e) => {
                if fatal(&e) {
                    self.fast
                        .lost(uri.mtp_device().unwrap_or_default(), &link, &e);
                }
                return Some(Err(adb_error(e, uri)));
            }
        };
        if !parent.is_some_and(|p| p.is_dir()) {
            return Some(Err(FmError::NotFound(uri.to_string())));
        }
        match existing {
            Some(st) if st.is_dir() => {
                return Some(Err(FmError::NotADirectory(uri.to_string())));
            }
            None if !create => return Some(Err(FmError::NotFound(uri.to_string()))),
            _ => {}
        }
        let temp = format!(
            "{dir}/.{}.fmpart",
            name.chars().take(200).collect::<String>()
        );
        Some(Ok(AdbTarget {
            fast: Arc::clone(&self.fast),
            key: uri.mtp_device().unwrap_or_default().to_owned(),
            link,
            uri: uri.clone(),
            path,
            temp,
            replaces: existing.is_some(),
            stale: Arc::clone(&self.stale),
            flight: Flight::default(),
        }))
    }

    pub(super) fn fast_create_dir(&self, uri: &VfsUri) -> Option<Result<(), FmError>> {
        self.adb_change(uri, |c, path| {
            if stat(c, path).map_err(|e| adb_error(e, uri))?.is_some() {
                return Err(FmError::AlreadyExists(uri.to_string()));
            }
            shell::run(c.clone(), &["mkdir", "--", path]).map_err(|e| adb_error(e, uri))
        })
    }

    pub(super) fn fast_remove(&self, uri: &VfsUri) -> Option<Result<(), FmError>> {
        self.adb_change(uri, |c, path| {
            let st = stat(c, path)
                .map_err(|e| adb_error(e, uri))?
                .ok_or_else(|| FmError::NotFound(uri.to_string()))?;
            if st.is_dir() {
                shell::run(c.clone(), &["rmdir", "--", path])
            } else {
                shell::run(c.clone(), &["rm", "-f", "--", path])
            }
            .map_err(|e| adb_error(e, uri))
        })
    }

    /// Folder `uri` and everything in it, in one command. `None` when ADB does not serve it
    /// or it is not a folder (removed the usual way then). Never the storage itself.
    pub(super) fn fast_remove_tree(&self, uri: &VfsUri) -> Option<Result<(), FmError>> {
        let (link, path) = self.adb_route(uri)?;
        // `/sdcard/` plus at least one name: never the whole storage.
        let below = path.strip_prefix(&format!("{PRIMARY_ROOT}/"))?;
        if below.is_empty()
            || below
                .split('/')
                .any(|s| s.is_empty() || s == "." || s == "..")
        {
            return None;
        }
        match stat(&link.conn, &path) {
            Ok(Some(st)) if st.is_dir() => {}
            _ => return None,
        }
        self.adb_change(uri, |c, path| {
            shell::run(c.clone(), &["rm", "-rf", "--", path]).map_err(|e| adb_error(e, uri))
        })
    }

    /// A move or rename within the main storage.
    pub(super) fn fast_rename(&self, from: &VfsUri, to: &VfsUri) -> Option<Result<(), FmError>> {
        let (_, to_path) = self.adb_route(to)?;
        let r = self.adb_change(from, |c, path| {
            stat(c, path)
                .map_err(|e| adb_error(e, from))?
                .ok_or_else(|| FmError::NotFound(from.to_string()))?;
            if stat(c, &to_path).map_err(|e| adb_error(e, to))?.is_some() {
                return Err(FmError::AlreadyExists(to.to_string()));
            }
            shell::run(c.clone(), &["mv", "-f", "--", path, &to_path]).map_err(|e| adb_error(e, to))
        });
        self.stale(to);
        r
    }
}

/// A large file received over ADB by a thread.
struct AdbReader {
    rx: std::sync::mpsc::Receiver<Result<Vec<u8>, io::Error>>,
    current: Cursor<Vec<u8>>,
    /// Bytes still to drop before the first one read.
    skip: u64,
}

impl AdbReader {
    fn start(fast: Arc<Fast>, key: String, link: Arc<Link>, path: String, skip: u64) -> Self {
        let (tx, rx) = sync_channel(QUEUE);
        let failed = tx.clone();
        let spawned = std::thread::Builder::new()
            .name("fm-adb-read".into())
            .spawn(move || {
                let mut sink = ChannelSink {
                    tx,
                    buf: Vec::with_capacity(CHUNK),
                    flight: Flight::default(),
                };
                let result = {
                    SyncSession::open(link.conn.clone()).and_then(|mut s| {
                        // A dropped reader shows as a closed channel: the sink fails, and
                        // the transfer is abandoned.
                        s.recv(&path, &mut sink, &|| false)?;
                        s.quit()
                    })
                }
                .and_then(|()| sink.flush().map_err(AdbError::Io));
                match result {
                    Ok(()) => {}
                    Err(AdbError::Io(e)) if e.kind() == io::ErrorKind::BrokenPipe => {}
                    Err(e) => {
                        if fatal(&e) {
                            fast.lost(&key, &link, &e);
                        }
                        let uri_less = match &e {
                            AdbError::Refused(m) => capitalised(m),
                            other => capitalised(&other.to_string()),
                        };
                        let _ = sink.tx.send(Err(io::Error::other(uri_less)));
                    }
                }
            });
        if let Err(e) = spawned {
            let _ = failed.send(Err(e));
        }
        Self {
            rx,
            current: Cursor::new(Vec::new()),
            skip,
        }
    }
}

impl Read for AdbReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            let n = self.current.read(buf)?;
            if n > 0 || buf.is_empty() {
                return Ok(n);
            }
            match self.rx.recv() {
                Ok(Ok(next)) => {
                    let dropped = u64::try_from(next.len()).unwrap_or(u64::MAX).min(self.skip);
                    self.skip -= dropped;
                    self.current = Cursor::new(next);
                    self.current.set_position(dropped);
                }
                Ok(Err(e)) => return Err(e),
                Err(_) => return Ok(0),
            }
        }
    }
}

/// A file written over ADB: to its own name when new; otherwise to a temporary name in the
/// same folder, then moved over the old file, so a failed write never destroys it (the
/// phone drops a partly received file).
pub(super) struct AdbTarget {
    fast: Arc<Fast>,
    key: String,
    link: Arc<Link>,
    uri: VfsUri,
    path: String,
    temp: String,
    replaces: bool,
    stale: Arc<Mutex<super::Stale>>,
    flight: Flight,
}

impl AdbTarget {
    fn send(&self, conn: &Adb, src: &mut dyn Read, len: u64) -> Result<(), AdbError> {
        let dest = if self.replaces {
            &self.temp
        } else {
            &self.path
        };
        let mut s = SyncSession::open(conn.clone())?;
        s.send(dest, 0o644, now(), len, src, &|| false)?;
        s.quit()?;
        if self.replaces {
            let moved = shell::run(conn.clone(), &["mv", "-f", "--", &self.temp, &self.path]);
            if moved.is_err() {
                let _ = shell::run(conn.clone(), &["rm", "-f", "--", &self.temp]);
            }
            moved?;
        }
        Ok(())
    }
}

impl Upload for AdbTarget {
    fn flight(&self) -> &Flight {
        &self.flight
    }

    fn watchdog(&self) -> (Option<Interrupt>, Duration, String) {
        // A silent phone ends the transfer with the USB timeout.
        (None, Duration::MAX, String::new())
    }

    fn upload(&mut self, src: &mut dyn Read, len: u64, _spooled: bool) -> Result<(), FmError> {
        let r = {
            let _active = self.flight.enter();
            self.send(&self.link.conn, src, len)
        };
        lock(&self.stale).add(&self.uri);
        match r {
            Ok(()) => {
                // A later flush replaces this file.
                self.replaces = true;
                Ok(())
            }
            Err(e) => {
                if fatal(&e) {
                    self.fast.lost(&self.key, &self.link, &e);
                }
                Err(adb_error(e, &self.uri))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};

    use fm_vfs::{Vfs, WriteOpts};

    use super::*;
    use crate::adb::fake::FakeAdb;
    use crate::dataset::StorageInfo;
    use crate::device::{Device, Id, Item, Place};
    use crate::device_key;
    use crate::fake::FakeDevice;
    use crate::session::{MtpError, Session};

    const STORE: &str = "/Internal shared storage";

    fn key() -> String {
        device_key("18d1-4ee2-TEST")
    }

    fn at(path: &str) -> VfsUri {
        let root = VfsUri::mtp_root(&key()).unwrap_or_else(|_| VfsUri::root_file());
        root.with_path(path).unwrap_or(root)
    }

    /// A transport that can be unplugged.
    struct Flaky {
        inner: Box<dyn Transport>,
        gone: Arc<AtomicBool>,
    }

    impl Transport for Flaky {
        fn send(&mut self, bytes: &[u8], end: bool) -> Result<(), TransportError> {
            if self.gone.load(Ordering::SeqCst) {
                return Err(TransportError::Disconnected);
            }
            self.inner.send(bytes, end)
        }
        fn receive(&mut self, buf: &mut [u8]) -> Result<usize, TransportError> {
            if self.gone.load(Ordering::SeqCst) {
                return Err(TransportError::Disconnected);
            }
            self.inner.receive(buf)
        }
        fn cancel(&mut self, t: u32) -> Result<(), TransportError> {
            self.inner.cancel(t)
        }
        fn listen(&mut self, _: crate::events::RawSink) {}
        fn discard_stale(&mut self, quiet: Duration) {
            self.inner.discard_stale(quiet);
        }
    }

    struct Phone {
        mtp: FakeDevice,
        adb: FakeAdb,
        gone: Arc<AtomicBool>,
        fs: MtpFs,
    }

    /// A phone with MTP and USB debugging; the fast path switched on and connected.
    fn phone() -> Phone {
        let mtp = FakeDevice::new();
        mtp.add_file(0, "only-over-mtp.txt", b"mtp");
        let adb = FakeAdb::new();
        adb.add_file("/sdcard/Download/a.txt", b"hello");
        adb.add_dir("/sdcard/DCIM");
        let gone = Arc::new(AtomicBool::new(false));
        let (m, a, g) = (mtp.clone(), adb.clone(), Arc::clone(&gone));
        let fs = MtpFs::with_transport(Box::new(move |_| {
            Ok(Box::new(m.transport()) as Box<dyn Transport>)
        }))
        .with_adb(Box::new(move |_| {
            Ok(Box::new(Flaky {
                inner: Box::new(a.transport()),
                gone: Arc::clone(&g),
            }) as Box<dyn Transport>)
        }));
        fs.set_fast_path(&key(), true);
        assert_eq!(fs.fast_path(&key()), FastPath::Connecting);
        assert!(fs.fast_path_pending(&key()));
        fs.connect_fast_path(&key()).expect("connect");
        assert_eq!(fs.fast_path(&key()), FastPath::On);
        assert!(!fs.fast_path_pending(&key()));
        Phone { mtp, adb, gone, fs }
    }

    fn names(fs: &MtpFs, path: &str) -> Vec<String> {
        let mut v: Vec<String> = fs
            .read_dir(&at(path))
            .unwrap_or_default()
            .into_iter()
            .map(|e| e.name)
            .collect();
        v.sort();
        v
    }

    fn write(fs: &MtpFs, path: &str, data: &[u8], size: Option<u64>) -> Result<(), FmError> {
        let mut w = fs.open_write(
            &at(path),
            WriteOpts {
                size,
                ..WriteOpts::default()
            },
        )?;
        w.write_all(data)?;
        w.flush()?;
        Ok(())
    }

    fn read(fs: &MtpFs, path: &str) -> Result<Vec<u8>, FmError> {
        let mut out = Vec::new();
        fs.open_read(&at(path))?.read_to_end(&mut out)?;
        Ok(out)
    }

    #[test]
    fn with_file_transfer_held_by_the_desktop_the_main_storage_still_works() {
        let adb = FakeAdb::new();
        adb.add_file("/sdcard/Download/a.txt", b"hello");
        let tries = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let t = Arc::clone(&tries);
        let fs = MtpFs::with_transport(Box::new(move |_| {
            t.fetch_add(1, Ordering::SeqCst);
            Err(TransportError::Busy(
                "the desktop's file manager (GNOME Files)".into(),
            ))
        }))
        .with_adb(Box::new(move |_| {
            Ok(Box::new(adb.transport()) as Box<dyn Transport>)
        }));
        // Off: the message names the holder and the way out.
        let why = fs
            .read_dir(&at("/"))
            .err()
            .map(|e| e.to_string())
            .unwrap_or_default();
        assert!(why.contains("GNOME Files) has the phone open"), "{why}");
        assert!(why.contains("Fast transfers (USB debugging)"), "{why}");
        // Asked again within moments: the same answer, without opening the phone again.
        assert!(fs.stat(&at(&format!("{STORE}/x"))).is_err());
        assert_eq!(tries.load(Ordering::SeqCst), 1);
        fs.set_fast_path(&key(), true);
        fs.connect_fast_path(&key())
            .expect("USB debugging is a separate connection");
        assert_eq!(names(&fs, "/"), ["Internal shared storage"]);
        assert_eq!(fs.stat(&at("/")).map(|e| e.kind).ok(), Some(EntryKind::Dir));
        assert_eq!(names(&fs, &format!("{STORE}/Download")), ["a.txt"]);
        write(&fs, &format!("{STORE}/Download/new.jpg"), b"jpeg", Some(4)).expect("write");
        assert_eq!(
            read(&fs, &format!("{STORE}/Download/new.jpg"))
                .ok()
                .as_deref(),
            Some(&b"jpeg"[..])
        );
    }

    #[test]
    fn a_released_phone_is_closed_until_used_again() {
        let p = phone();
        assert_eq!(names(&p.fs, STORE), ["DCIM", "Download"]);
        assert!(
            !p.fs.release(&key()),
            "not taken from GNOME: nothing to give back"
        );
        assert_eq!(p.fs.fast_path(&key()), FastPath::Released);
        assert!(
            !p.fs.fast_path_pending(&key()),
            "a Devices scan does not reconnect it"
        );
        // Background use (thumbnails, the tree) leaves it closed.
        assert!(names(&p.fs, STORE).is_empty());
        assert!(!p.fs.fast_path_pending(&key()));
        // Unplugging and plugging it in again leaves it closed too.
        p.fs.forget_device(&key());
        assert_eq!(p.fs.fast_path(&key()), FastPath::Released);
        // Opened again by the user: MTP opens, and fast transfers are due on the next scan.
        p.fs.reopen(&key());
        assert_eq!(names(&p.fs, STORE), ["only-over-mtp.txt"]);
        assert!(p.fs.fast_path_pending(&key()));
        p.fs.connect_fast_path(&key()).expect("connect again");
        assert_eq!(names(&p.fs, STORE), ["DCIM", "Download"]);
    }

    #[test]
    fn off_until_switched_on_and_connected() {
        let mtp = FakeDevice::new();
        mtp.add_file(0, "only-over-mtp.txt", b"mtp");
        let adb = FakeAdb::new();
        let fs = MtpFs::with_transport(Box::new(move |_| {
            Ok(Box::new(mtp.transport()) as Box<dyn Transport>)
        }))
        .with_adb(Box::new(move |_| {
            Ok(Box::new(adb.transport()) as Box<dyn Transport>)
        }));
        assert_eq!(fs.fast_path(&key()), FastPath::Off);
        assert!(
            fs.connect_fast_path(&key()).is_err(),
            "never connects unasked"
        );
        assert_eq!(names(&fs, STORE), ["only-over-mtp.txt"]);
        // Switched on but not connected yet: still MTP, nothing waits on the phone.
        fs.set_fast_path(&key(), true);
        assert_eq!(names(&fs, STORE), ["only-over-mtp.txt"]);
    }

    #[test]
    fn the_main_storage_is_listed_and_read_over_adb() {
        let p = phone();
        assert_eq!(names(&p.fs, STORE), ["DCIM", "Download"]);
        assert_eq!(names(&p.fs, &format!("{STORE}/Download")), ["a.txt"]);
        let e =
            p.fs.stat(&at(&format!("{STORE}/Download/a.txt")))
                .expect("stat");
        assert_eq!((e.kind, e.size), (EntryKind::File, Some(5)));
        assert_eq!(
            p.fs.stat(&at(STORE)).map(|e| e.kind).ok(),
            Some(EntryKind::Dir)
        );
        assert!(matches!(
            p.fs.stat(&at(&format!("{STORE}/missing"))),
            Err(FmError::NotFound(_))
        ));
        assert!(matches!(
            p.fs.read_dir(&at(&format!("{STORE}/missing"))),
            Err(FmError::NotFound(_))
        ));
        assert_eq!(
            read(&p.fs, &format!("{STORE}/Download/a.txt"))
                .ok()
                .as_deref(),
            Some(&b"hello"[..])
        );
        // Large files stream from a thread.
        let big: Vec<u8> = (0..(SMALL as usize + 300_000))
            .map(|i| (i % 251) as u8)
            .collect();
        p.adb.add_file("/sdcard/Movies/big.mp4", &big);
        assert_eq!(
            read(&p.fs, &format!("{STORE}/Movies/big.mp4")).ok(),
            Some(big)
        );
        // The phone itself still lists its storages over MTP.
        assert_eq!(names(&p.fs, "/"), ["Internal shared storage"]);
    }

    #[test]
    fn reads_from_the_middle_and_thumbnails_stay_on_mtp() {
        let p = phone();
        let mut r =
            p.fs.open_read_at(&at(&format!("{STORE}/only-over-mtp.txt")), 1)
                .expect("ranged read over MTP");
        let mut out = Vec::new();
        r.read_to_end(&mut out).expect("read");
        assert_eq!(out, b"tp");
        assert!(
            p.fs.thumbnail(&at(&format!("{STORE}/only-over-mtp.txt")))
                .is_ok()
        );
    }

    #[test]
    fn writes_land_over_adb_and_replace_safely() {
        let p = phone();
        let file = format!("{STORE}/Download/new.bin");
        write(&p.fs, &file, b"first", Some(5)).expect("streamed");
        assert_eq!(
            p.adb.file("/sdcard/Download/new.bin").as_deref(),
            Some(&b"first"[..])
        );
        write(&p.fs, &file, b"second!", None).expect("spooled replace");
        assert_eq!(
            p.adb.file("/sdcard/Download/new.bin").as_deref(),
            Some(&b"second!"[..])
        );
        assert!(
            p.adb
                .commands()
                .iter()
                .any(|c| c.first().map(String::as_str) == Some("mv")),
            "a replace goes through a temporary name"
        );
        // An abandoned replace leaves the old file alone and no temporary file behind.
        {
            let mut w =
                p.fs.open_write(
                    &at(&file),
                    WriteOpts {
                        size: Some(1000),
                        ..WriteOpts::default()
                    },
                )
                .expect("open");
            w.write_all(b"partial").expect("write");
        }
        assert_eq!(
            p.adb.file("/sdcard/Download/new.bin").as_deref(),
            Some(&b"second!"[..])
        );
        assert!(
            !p.adb.paths().iter().any(|f| f.ends_with(".fmpart")),
            "{:?}",
            p.adb.paths()
        );
        // The same checks as over MTP.
        assert!(matches!(
            write(&p.fs, &format!("{STORE}/nowhere/x"), b"x", Some(1)),
            Err(FmError::NotFound(_))
        ));
        assert!(matches!(
            write(&p.fs, &format!("{STORE}/DCIM"), b"x", Some(1)),
            Err(FmError::NotADirectory(_))
        ));
        assert!(matches!(
            p.fs.open_write(
                &at(&format!("{STORE}/Download/absent")),
                WriteOpts {
                    create: false,
                    size: Some(1),
                    ..WriteOpts::default()
                }
            ),
            Err(FmError::NotFound(_))
        ));
    }

    #[test]
    fn folders_moves_and_removals_go_over_adb() {
        let p = phone();
        let dir = at(&format!("{STORE}/Trip"));
        p.fs.create_dir(&dir).expect("mkdir");
        assert!(p.adb.exists("/sdcard/Trip"));
        assert!(matches!(
            p.fs.create_dir(&dir),
            Err(FmError::AlreadyExists(_))
        ));
        let from = at(&format!("{STORE}/Download/a.txt"));
        let to = at(&format!("{STORE}/Trip/it's $(here).txt"));
        p.fs.rename(&from, &to).expect("move with a hostile name");
        assert_eq!(
            p.adb.file("/sdcard/Trip/it's $(here).txt").as_deref(),
            Some(&b"hello"[..])
        );
        assert!(!p.adb.exists("/sdcard/Download/a.txt"));
        assert!(matches!(p.fs.rename(&from, &to), Err(FmError::NotFound(_))));
        assert!(matches!(p.fs.remove(&dir), Err(FmError::NotEmpty(_))));
        p.fs.remove(&to).expect("remove file");
        p.fs.remove(&dir).expect("remove empty folder");
        assert!(!p.adb.exists("/sdcard/Trip"));
        assert!(matches!(p.fs.remove(&dir), Err(FmError::NotFound(_))));
    }

    #[test]
    fn refused_folders_are_read_over_mtp_and_refused_writes_say_so() {
        let p = phone();
        p.adb.add_file("/sdcard/Android/data/app/x", b"x");
        p.adb.deny("/sdcard/Android/data");
        let data = p.mtp.add_folder(0, "Android");
        p.mtp.add_folder(data, "data");
        assert_eq!(names(&p.fs, &format!("{STORE}/Android")), ["data"]);
        assert!(
            names(&p.fs, &format!("{STORE}/Android/data")).is_empty(),
            "listed over MTP, which shows it empty"
        );
        let refused = write(
            &p.fs,
            &format!("{STORE}/Android/data/app/x"),
            b"new",
            Some(3),
        );
        assert!(
            matches!(refused, Err(FmError::PermissionDenied(_))),
            "{refused:?}"
        );
        assert_eq!(
            p.adb.file("/sdcard/Android/data/app/x").as_deref(),
            Some(&b"x"[..])
        );
        // The link survived the refusals.
        assert_eq!(p.fs.fast_path(&key()), FastPath::On);
    }

    #[test]
    fn a_lost_link_falls_back_to_mtp_until_connected_again() {
        let p = phone();
        p.gone.store(true, Ordering::SeqCst);
        assert_eq!(names(&p.fs, STORE), ["only-over-mtp.txt"], "MTP answers");
        assert!(matches!(p.fs.fast_path(&key()), FastPath::Unavailable(_)));
        assert!(p.fs.fast_path_pending(&key()), "worth another try");
        p.gone.store(false, Ordering::SeqCst);
        p.fs.connect_fast_path(&key()).expect("reconnect");
        assert_eq!(names(&p.fs, STORE), ["DCIM", "Download"]);
        // Unplugged: connect again once the phone is back.
        p.fs.forget_device(&key());
        assert!(p.fs.fast_path_pending(&key()));
        p.fs.set_fast_path(&key(), false);
        assert_eq!(p.fs.fast_path(&key()), FastPath::Off);
        assert_eq!(names(&p.fs, STORE), ["only-over-mtp.txt"]);
    }

    #[test]
    fn a_phone_that_does_not_allow_debugging_is_not_asked_again_by_itself() {
        let mtp = FakeDevice::new();
        let adb = FakeAdb::new();
        adb.user_allows(false);
        let a = adb.clone();
        let mut fs = MtpFs::with_transport(Box::new(move |_| {
            Ok(Box::new(mtp.transport()) as Box<dyn Transport>)
        }))
        .with_adb(Box::new(move |_| {
            Ok(Box::new(a.transport()) as Box<dyn Transport>)
        }));
        if let Some(f) = Arc::get_mut(&mut fs.fast) {
            f.prompt = Duration::from_millis(50);
        }
        fs.set_fast_path(&key(), true);
        let err = fs.connect_fast_path(&key()).expect_err("not allowed");
        assert!(err.to_string().contains("Allow"), "{err}");
        assert_eq!(adb.prompts(), 1);
        assert!(matches!(fs.fast_path(&key()), FastPath::Unavailable(_)));
        assert!(!fs.fast_path_pending(&key()), "no prompt loop");
        // Switching it on again (as every Devices scan does) does not ask again; off and
        // on again does.
        fs.set_fast_path(&key(), true);
        assert!(!fs.fast_path_pending(&key()));
        fs.set_fast_path(&key(), false);
        fs.set_fast_path(&key(), true);
        assert!(fs.fast_path_pending(&key()));
    }

    #[test]
    fn a_late_allow_from_an_earlier_program_does_not_fake_a_connection() {
        let mtp = FakeDevice::new();
        let adb = FakeAdb::new();
        let a = adb.clone();
        let fs = MtpFs::with_transport(Box::new(move |_| {
            Ok(Box::new(mtp.transport()) as Box<dyn Transport>)
        }))
        .with_adb(Box::new(move |_| {
            // Through the same boxed connector the app uses.
            let t = a.transport();
            a.leave_stale_connect();
            Ok(Box::new(t) as Box<dyn Transport>)
        }));
        fs.set_fast_path(&key(), true);
        fs.connect_fast_path(&key()).expect("connect");
        assert_eq!(
            adb.prompts(),
            1,
            "the phone was asked about this program's key"
        );
        adb.add_file("/sdcard/DCIM/x.jpg", b"jpg");
        assert_eq!(names(&fs, &format!("{STORE}/DCIM")), ["x.jpg"]);
    }

    #[test]
    fn many_photos_in_a_row_all_arrive() {
        let p = phone();
        p.adb.wire_delay(Duration::from_micros(50));
        let sizes = [3 << 20, 5 << 20, (4 << 20) + 1, 2 << 20, 4 << 20, 6 << 20];
        let mut want = Vec::new();
        for i in 0..40 {
            let size = sizes[i % sizes.len()] + i;
            let data: Vec<u8> = (0..size).map(|b| ((b + i) % 251) as u8).collect();
            p.adb
                .add_file(&format!("/sdcard/DCIM/Camera/p{i:03}.jpg"), &data);
            want.push(data);
        }
        for (i, data) in want.iter().enumerate() {
            let mut r =
                p.fs.open_read(&at(&format!("{STORE}/DCIM/Camera/p{i:03}.jpg")))
                    .expect("open");
            let mut got = Vec::new();
            r.read_to_end(&mut got).expect("read");
            assert!(&got == data, "photo {i}");
        }
        assert_eq!(p.fs.fast_path(&key()), FastPath::On);
    }

    #[test]
    fn a_folder_of_photos_goes_in_one_command() {
        let p = phone();
        for i in 0..20 {
            p.adb
                .add_file(&format!("/sdcard/DCIM/Trip/p{i}.jpg"), b"jpg");
        }
        p.adb.add_file("/sdcard/DCIM/Trip/Sub/x.jpg", b"x");
        p.adb.add_file("/sdcard/DCIM/keep.jpg", b"k");
        let before = p.adb.commands().len();
        let r = p.fs.remove_tree(&at(&format!("{STORE}/DCIM/Trip")));
        assert!(matches!(r, Some(Ok(()))), "{r:?}");
        assert_eq!(p.adb.commands().len() - before, 1, "one command");
        assert!(!p.adb.exists("/sdcard/DCIM/Trip"));
        assert!(!p.adb.exists("/sdcard/DCIM/Trip/Sub/x.jpg"));
        assert!(p.adb.exists("/sdcard/DCIM/keep.jpg"));
        // Never a storage, and a file goes the usual way.
        assert!(p.fs.remove_tree(&at(STORE)).is_none());
        assert!(
            p.fs.remove_tree(&at(&format!("{STORE}/DCIM/keep.jpg")))
                .is_none()
        );
        assert!(p.adb.exists("/sdcard/DCIM/keep.jpg"));
    }

    #[test]
    fn a_second_connect_waits_for_the_first_ones_outcome() {
        let mtp = FakeDevice::new();
        let adb = FakeAdb::new();
        adb.user_allows(false);
        let a = adb.clone();
        let mut fs = MtpFs::with_transport(Box::new(move |_| {
            Ok(Box::new(mtp.transport()) as Box<dyn Transport>)
        }))
        .with_adb(Box::new(move |_| {
            Ok(Box::new(a.transport()) as Box<dyn Transport>)
        }));
        if let Some(f) = Arc::get_mut(&mut fs.fast) {
            f.prompt = Duration::from_millis(300);
        }
        fs.set_fast_path(&key(), true);
        let fs = Arc::new(fs);
        let first = {
            let fs = Arc::clone(&fs);
            std::thread::spawn(move || fs.connect_fast_path(&key()))
        };
        while adb.prompts() == 0 {
            std::thread::yield_now();
        }
        // The phone is asking: a second caller must not hear "connected".
        let second = fs.connect_fast_path(&key());
        assert!(first.join().expect("thread").is_err());
        let err = second.expect_err("not allowed either");
        assert!(err.to_string().contains("Allow"), "{err}");
        assert_eq!(adb.prompts(), 1, "asked once");
    }

    #[test]
    fn listings_go_over_adb_while_a_large_file_streams() {
        let p = phone();
        let big: Vec<u8> = (0..(SMALL as usize + (3 << 20)))
            .map(|i| (i % 251) as u8)
            .collect();
        p.adb.add_file("/sdcard/Download/big.bin", &big);
        p.adb.add_file("/sdcard/DCIM/x.jpg", b"jpg");
        let mut r =
            p.fs.open_read(&at(&format!("{STORE}/Download/big.bin")))
                .expect("open");
        let mut head = vec![0u8; 1000];
        r.read_exact(&mut head).expect("first bytes");
        // Only ADB knows DCIM: an answer over MTP would be empty.
        assert_eq!(names(&p.fs, &format!("{STORE}/DCIM")), ["x.jpg"]);
        assert!(p.fs.stat(&at(&format!("{STORE}/DCIM/x.jpg"))).is_ok());
        let mut rest = Vec::new();
        r.read_to_end(&mut rest).expect("the rest");
        head.extend_from_slice(&rest);
        assert!(head == big);
    }

    #[test]
    fn a_usb_hiccup_while_connecting_is_tried_again() {
        let mtp = FakeDevice::new();
        let adb = FakeAdb::new();
        let tries = Arc::new(std::sync::atomic::AtomicU32::new(0));
        let t = Arc::clone(&tries);
        let fs = MtpFs::with_transport(Box::new(move |_| {
            Ok(Box::new(mtp.transport()) as Box<dyn Transport>)
        }))
        .with_adb(Box::new(move |_| {
            // Seen on Windows right after another USB debugging session ended.
            if t.fetch_add(1, Ordering::SeqCst) == 0 {
                return Err(TransportError::Other(
                    "USB transfer failed: endpoint stalled".into(),
                ));
            }
            Ok(Box::new(adb.transport()) as Box<dyn Transport>)
        }));
        fs.set_fast_path(&key(), true);
        assert!(fs.connect_fast_path(&key()).is_err());
        assert!(matches!(fs.fast_path(&key()), FastPath::Unavailable(_)));
        assert!(fs.fast_path_pending(&key()), "tried again on the next scan");
        fs.connect_fast_path(&key()).expect("second try");
        assert_eq!(fs.fast_path(&key()), FastPath::On);
        assert_eq!(tries.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn without_an_adb_interface_the_reason_is_usb_debugging() {
        let mtp = FakeDevice::new();
        let fs = MtpFs::with_transport(Box::new(move |_| {
            Ok(Box::new(mtp.transport()) as Box<dyn Transport>)
        }))
        .with_adb(Box::new(|_| Err(TransportError::Disconnected)));
        fs.set_fast_path(&key(), true);
        let err = fs.connect_fast_path(&key()).expect_err("no ADB");
        assert!(err.to_string().contains("USB debugging is off"), "{err}");
    }

    #[test]
    fn changes_over_adb_expire_mtp_listings() {
        let p = phone();
        p.fs.create_dir(&at(&format!("{STORE}/New")))
            .expect("mkdir");
        assert!(lock(&p.fs.stale).0.contains_key(&key()));
        // The next MTP call applies it.
        let _ = p.fs.space(&at(STORE));
        assert!(!lock(&p.fs.stale).0.contains_key(&key()));
    }

    /// A device that cannot read files over `limit` bytes, as Windows Portable Devices
    /// cannot read files over 4 GiB.
    struct Limited(Box<dyn Device>, u64);

    impl Device for Limited {
        fn item(&mut self, id: &Id) -> Result<Option<Item>, MtpError> {
            self.0.item(id)
        }
        fn storages(&mut self) -> Result<Vec<(Id, StorageInfo)>, MtpError> {
            self.0.storages()
        }
        fn list(&mut self, place: Place<'_>) -> Result<Vec<Item>, MtpError> {
            self.0.list(place)
        }
        fn ranges(&self, size: Option<u64>) -> bool {
            self.0.ranges(size)
        }
        fn read_limit(&self) -> Option<u64> {
            Some(self.1)
        }
        fn download(
            &mut self,
            id: &Id,
            sink: &mut dyn Write,
            cancel: &dyn Fn() -> bool,
        ) -> Result<u64, MtpError> {
            self.0.download(id, sink, cancel)
        }
        fn download_range(
            &mut self,
            id: &Id,
            offset: u64,
            len: u32,
            sink: &mut dyn Write,
            cancel: &dyn Fn() -> bool,
        ) -> Result<u64, MtpError> {
            self.0.download_range(id, offset, len, sink, cancel)
        }
        fn thumbnail(&mut self, id: &Id) -> Result<Vec<u8>, MtpError> {
            self.0.thumbnail(id)
        }
        fn create_folder(&mut self, place: Place<'_>, name: &str) -> Result<Id, MtpError> {
            self.0.create_folder(place, name)
        }
        fn upload(
            &mut self,
            place: Place<'_>,
            name: &str,
            len: u64,
            src: &mut dyn Read,
            cancel: &dyn Fn() -> bool,
        ) -> Result<Id, MtpError> {
            self.0.upload(place, name, len, src, cancel)
        }
        fn delete(&mut self, id: &Id) -> Result<(), MtpError> {
            self.0.delete(id)
        }
        fn rename(&mut self, id: &Id, name: &str) -> Result<(), MtpError> {
            self.0.rename(id, name)
        }
        fn move_to(&mut self, id: &Id, place: Place<'_>) -> Result<(), MtpError> {
            self.0.move_to(id, place)
        }
    }

    #[test]
    fn files_over_the_mtp_read_limit_are_read_over_adb_or_refused() {
        const LIMIT: u64 = 4 << 20;
        let big: Vec<u8> = (0..LIMIT + (1 << 20)).map(|i| (i % 251) as u8).collect();
        let mtp = FakeDevice::new();
        mtp.add_file(0, "big.bin", &big);
        mtp.add_file(0, "small.bin", b"small");
        let adb = FakeAdb::new();
        adb.add_file("/sdcard/big.bin", &big);
        let m = mtp;
        let fs = MtpFs::with_connector(Box::new(move |_| {
            let session = Session::open(Box::new(m.transport()) as Box<dyn Transport>)?;
            Ok(Box::new(Limited(Box::new(session), LIMIT)) as Box<dyn Device>)
        }))
        .with_adb(Box::new(move |_| {
            Ok(Box::new(adb.transport()) as Box<dyn Transport>)
        }));
        let path = format!("{STORE}/big.bin");
        // Without the fast path: refused at once, with what to do, never attempted.
        let err = fs.open_read(&at(&path)).err().expect("refused");
        assert!(err.to_string().contains("Fast transfers"), "{err}");
        assert!(fs.open_read_at(&at(&path), 7).is_err());
        assert_eq!(
            read(&fs, &format!("{STORE}/small.bin")).expect("small"),
            b"small"
        );
        // With it: the whole file, and from the middle by skipping over ADB.
        fs.set_fast_path(&key(), true);
        fs.connect_fast_path(&key()).expect("connect");
        assert!(read(&fs, &path).expect("whole") == big);
        for offset in [7, LIMIT + 3] {
            let mut out = Vec::new();
            fs.open_read_at(&at(&path), offset)
                .expect("from the middle")
                .read_to_end(&mut out)
                .expect("read");
            let from = usize::try_from(offset).expect("offset");
            assert!(out == big[from..], "from {offset}: {} bytes", out.len());
        }
    }
}
