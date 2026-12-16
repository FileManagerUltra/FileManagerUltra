//! An ADB connection: the handshake (with authentication) and streams.
//!
//! Handshake: we send CNXN; the phone answers with an AUTH token, which we sign with the
//! session key. A phone that does not know the key asks again; we then offer the public key
//! and the phone shows "Allow USB debugging?". Once allowed, it answers CNXN with its banner.
//!
//! Streams: OPEN names a service ("sync:"); the phone answers OKAY with its own id. Every
//! WRTE is answered by an OKAY before the next one may go (both ways), which bounds what we
//! hold for each stream to one payload.
//!
//! Several streams share one connection: a [`Shared`] connection is locked for one message
//! at a time, and whoever holds it files what arrives under its stream. So a folder listing
//! goes between the payloads of a long transfer, and two transfers run side by side.

use std::collections::{HashMap, HashSet, VecDeque};
use std::io;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use super::key::{AdbKey, KeyError};
use super::packet::{
    self, AUTH, AUTH_RSAPUBLICKEY, AUTH_SIGNATURE, AUTH_TOKEN, CLSE, CNXN, HEADER, MAX_PAYLOAD,
    Message, OKAY, OPEN, STLS, VERSION, WRTE,
};
use crate::session::{Transport, TransportError};

/// What we tell the phone we can do.
const HOST_BANNER: &str = "host::features=shell_v2,cmd,stat_v2,ls_v2,fixed_push_mkdir";
/// How long the phone may take to answer during the handshake (before it shows a prompt).
const HANDSHAKE: Duration = Duration::from_secs(10);
/// How long the phone must stay silent before a connection starts: what came before is stale.
const STALE_QUIET: Duration = Duration::from_millis(200);
/// How long we wait for the user to allow USB debugging on the phone.
pub const PROMPT: Duration = Duration::from_secs(60);
/// Smallest payload size we accept from a phone's banner.
const MIN_PAYLOAD: u32 = 4096;
/// Longest banner we read.
const MAX_BANNER: usize = 8192;

/// Why an ADB call failed.
#[derive(Debug)]
pub enum AdbError {
    Transport(TransportError),
    /// The phone broke the protocol.
    Protocol(&'static str),
    /// The phone has not allowed this computer: nobody tapped "Allow" in time.
    Unauthorized,
    /// The phone refused a service or a file request; its reason.
    Refused(String),
    Key(KeyError),
    /// Reading the source or writing the destination on this computer failed.
    Io(io::Error),
    Cancelled,
}

impl std::fmt::Display for AdbError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Transport(t) => write!(f, "{t}"),
            Self::Protocol(m) => write!(f, "the phone sent something unexpected over ADB ({m})"),
            Self::Unauthorized => f.write_str(
                "USB debugging was not allowed: unlock the phone, tap Allow on \"Allow USB debugging?\", then try again",
            ),
            Self::Refused(m) => write!(f, "the phone refused: {m}"),
            Self::Key(k) => write!(f, "{k}"),
            Self::Io(e) => write!(f, "{e}"),
            Self::Cancelled => f.write_str("cancelled"),
        }
    }
}

impl std::error::Error for AdbError {}

impl From<TransportError> for AdbError {
    fn from(e: TransportError) -> Self {
        Self::Transport(e)
    }
}

impl From<KeyError> for AdbError {
    fn from(e: KeyError) -> Self {
        Self::Key(e)
    }
}

/// What the phone said about itself when it accepted the connection.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Banner {
    pub properties: Vec<(String, String)>,
    pub features: Vec<String>,
}

impl Banner {
    /// Parse `device::key=value;key=value;features=a,b`; unknown parts are ignored.
    pub fn parse(data: &[u8]) -> Self {
        let data = data.get(..data.len().min(MAX_BANNER)).unwrap_or_default();
        let text = String::from_utf8_lossy(data);
        let text = text.trim_end_matches('\0');
        let rest = text.split_once("::").map_or("", |(_, r)| r);
        let mut banner = Self::default();
        for part in rest.split(';') {
            let Some((k, v)) = part.split_once('=') else {
                continue;
            };
            if k == "features" {
                banner.features = v
                    .split(',')
                    .filter(|f| !f.is_empty())
                    .map(str::to_owned)
                    .collect();
            } else {
                banner.properties.push((k.to_owned(), v.to_owned()));
            }
        }
        banner
    }

    pub fn has(&self, feature: &str) -> bool {
        self.features.iter().any(|f| f == feature)
    }

    pub fn property(&self, key: &str) -> Option<&str> {
        self.properties
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }
}

/// An open stream (our id for it).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Stream(u32);

/// A connected phone's ADB.
pub struct Connection<T: Transport> {
    t: T,
    /// Largest payload either side may send.
    max: u32,
    banner: Banner,
    next_id: u32,
    /// Our stream id → the phone's.
    remote: HashMap<u32, u32>,
    /// Data received and not yet read (one payload per stream at most, by flow control).
    pending: HashMap<u32, VecDeque<Vec<u8>>>,
    /// Streams whose OKAY arrived and was not yet consumed.
    okays: HashSet<u32>,
    /// Streams the phone closed.
    closed: HashSet<u32>,
    /// Streams asked for and not yet answered.
    opening: HashSet<u32>,
    /// The connection broke: every stream fails from then on.
    broken: Option<String>,
}

/// What a stream call needs from its connection: one connection used by one caller
/// ([`Connection`], or `&mut` one), or a [`Shared`] one.
pub trait Channel {
    fn has_feature(&self, feature: &str) -> bool;
    /// Largest payload of one write.
    fn max_payload(&self) -> usize;
    /// Open a service ("sync:").
    fn open(&mut self, service: &str) -> Result<Stream, AdbError>;
    /// Write `data` to a stream, a payload at a time, each acknowledged before the next.
    fn write(&mut self, s: Stream, data: &[u8]) -> Result<(), AdbError>;
    /// The next data on a stream; `None` once the phone closed it.
    fn read(&mut self, s: Stream) -> Result<Option<Vec<u8>>, AdbError>;
    /// Close a stream (the phone abandons whatever it was doing on it).
    fn close(&mut self, s: Stream) -> Result<(), AdbError>;
}

impl<C: Channel + ?Sized> Channel for &mut C {
    fn has_feature(&self, feature: &str) -> bool {
        (**self).has_feature(feature)
    }
    fn max_payload(&self) -> usize {
        (**self).max_payload()
    }
    fn open(&mut self, service: &str) -> Result<Stream, AdbError> {
        (**self).open(service)
    }
    fn write(&mut self, s: Stream, data: &[u8]) -> Result<(), AdbError> {
        (**self).write(s, data)
    }
    fn read(&mut self, s: Stream) -> Result<Option<Vec<u8>>, AdbError> {
        (**self).read(s)
    }
    fn close(&mut self, s: Stream) -> Result<(), AdbError> {
        (**self).close(s)
    }
}

impl<T: Transport> Connection<T> {
    /// Connect, authenticating with `key`; waits up to `prompt` for the user to allow USB
    /// debugging when the phone does not know the key.
    pub fn connect(t: T, key: &AdbKey, prompt: Duration) -> Result<Self, AdbError> {
        let mut c = Self {
            t,
            max: MAX_PAYLOAD,
            banner: Banner::default(),
            next_id: 1,
            remote: HashMap::new(),
            pending: HashMap::new(),
            okays: HashSet::new(),
            closed: HashSet::new(),
            opening: HashSet::new(),
            broken: None,
        };
        // A phone allowed after an earlier program gave up still has its "connected"
        // queued; read as this connection's answer, the phone would be waiting for this
        // key while requests went unanswered, and it would never ask the user.
        c.t.discard_stale(STALE_QUIET);
        let mut hello = HOST_BANNER.as_bytes().to_vec();
        hello.push(0);
        c.send(&Message::new(CNXN, VERSION, MAX_PAYLOAD, hello))?;
        let mut deadline = Instant::now() + HANDSHAKE;
        let mut signed = false;
        let mut offered = false;
        loop {
            let m = match c.recv() {
                Ok(m) => m,
                Err(AdbError::Transport(TransportError::Timeout)) if Instant::now() < deadline => {
                    continue;
                }
                Err(AdbError::Transport(TransportError::Timeout)) if offered => {
                    return Err(AdbError::Unauthorized);
                }
                Err(e) => return Err(e),
            };
            match m.command {
                CNXN => {
                    c.max = m.arg1.clamp(MIN_PAYLOAD, MAX_PAYLOAD);
                    c.banner = Banner::parse(&m.data);
                    return Ok(c);
                }
                AUTH if m.arg0 == AUTH_TOKEN => {
                    if !signed {
                        let sig = key.sign(&m.data)?;
                        c.send(&Message::new(AUTH, AUTH_SIGNATURE, 0, sig))?;
                        signed = true;
                    } else if !offered {
                        // The phone does not know this key: offer it; the phone asks the user.
                        let public = key.public_key().to_vec();
                        c.send(&Message::new(AUTH, AUTH_RSAPUBLICKEY, 0, public))?;
                        offered = true;
                        deadline = Instant::now() + prompt;
                    }
                }
                STLS => return Err(AdbError::Protocol("the phone asked for TLS")),
                _ => {}
            }
        }
    }

    pub fn banner(&self) -> &Banner {
        &self.banner
    }

    fn send(&mut self, m: &Message) -> Result<(), AdbError> {
        self.alive()?;
        let sent = self.t.send(&m.header(), true).and_then(|()| {
            if m.data.is_empty() {
                Ok(())
            } else {
                self.t.send(&m.data, true)
            }
        });
        sent.map_err(|e| self.broke(AdbError::Transport(e)))
    }

    /// An error if the connection broke earlier.
    fn alive(&self) -> Result<(), AdbError> {
        match &self.broken {
            None => Ok(()),
            Some(why) => Err(AdbError::Transport(TransportError::Other(why.clone()))),
        }
    }

    /// Remember that the connection broke (a message half read or half sent leaves it
    /// unusable for every stream).
    fn broke(&mut self, e: AdbError) -> AdbError {
        if self.broken.is_none() {
            self.broken = Some(e.to_string());
        }
        e
    }

    fn read_exact(&mut self, buf: &mut [u8]) -> Result<(), AdbError> {
        let mut got = 0;
        while got < buf.len() {
            let Some(rest) = buf.get_mut(got..) else {
                break;
            };
            got += self.t.receive(rest)?;
        }
        Ok(())
    }

    fn recv(&mut self) -> Result<Message, AdbError> {
        let mut head = [0u8; HEADER];
        self.read_exact(&mut head)?;
        let h =
            packet::decode_header(&head, self.max.max(MAX_PAYLOAD)).map_err(AdbError::Protocol)?;
        let mut data = vec![0u8; h.len as usize];
        self.read_exact(&mut data)?;
        if !packet::verify(&h, &data) {
            return Err(AdbError::Protocol("bad payload checksum"));
        }
        Ok(Message::new(h.command, h.arg0, h.arg1, data))
    }

    /// Take in one message and file it under its stream.
    fn dispatch(&mut self) -> Result<(), AdbError> {
        self.alive()?;
        let m = self.recv().map_err(|e| self.broke(e))?;
        let (theirs, ours) = (m.arg0, m.arg1);
        let known = self.remote.contains_key(&ours);
        match m.command {
            OKAY if self.opening.remove(&ours) => {
                self.remote.insert(ours, theirs);
                self.okays.insert(ours);
            }
            OKAY if known => {
                self.okays.insert(ours);
            }
            WRTE => {
                if !known {
                    // Not a stream of ours (any more): tell the phone it is gone.
                    self.send(&Message::new(CLSE, 0, theirs, Vec::new()))?;
                    return Ok(());
                }
                let queue = self.pending.entry(ours).or_default();
                if queue.len() >= 4 {
                    return Err(self.broke(AdbError::Protocol("the phone ignored flow control")));
                }
                queue.push_back(m.data);
            }
            CLSE if known || self.opening.remove(&ours) => {
                self.closed.insert(ours);
            }
            CNXN => {
                return Err(self.broke(AdbError::Protocol("the phone restarted the connection")));
            }
            _ => {}
        }
        Ok(())
    }

    /// Wait for `ready` to have an answer, taking in messages meanwhile.
    fn wait<R>(
        &mut self,
        mut ready: impl FnMut(&mut Self) -> Option<Result<R, AdbError>>,
    ) -> Result<R, AdbError> {
        loop {
            if let Some(r) = ready(self) {
                return r;
            }
            self.dispatch()?;
        }
    }

    /// Ask the phone for a service; [`Self::opened`] tells the answer.
    fn start_open(&mut self, service: &str) -> Result<u32, AdbError> {
        let id = self.next_id;
        self.next_id = self.next_id.checked_add(1).unwrap_or(1);
        let mut name = service.as_bytes().to_vec();
        name.push(0);
        self.opening.insert(id);
        self.send(&Message::new(OPEN, id, 0, name))?;
        Ok(id)
    }

    fn opened(&mut self, id: u32, service: &str) -> Option<Result<Stream, AdbError>> {
        if self.okays.remove(&id) && self.remote.contains_key(&id) {
            return Some(Ok(Stream(id)));
        }
        if self.closed.remove(&id) {
            self.forget(id);
            return Some(Err(AdbError::Refused(format!("the {service} service"))));
        }
        None
    }

    fn start_write(&mut self, s: Stream, chunk: &[u8]) -> Result<(), AdbError> {
        let theirs = *self
            .remote
            .get(&s.0)
            .ok_or(AdbError::Protocol("write to a closed stream"))?;
        self.send(&Message::new(WRTE, s.0, theirs, chunk.to_vec()))
    }

    fn written(&mut self, s: Stream) -> Option<Result<(), AdbError>> {
        if self.okays.remove(&s.0) {
            return Some(Ok(()));
        }
        if self.closed.contains(&s.0) {
            return Some(Err(AdbError::Refused(
                "the phone closed the transfer".into(),
            )));
        }
        None
    }

    fn received(&mut self, s: Stream) -> Option<Result<Option<Vec<u8>>, AdbError>> {
        if let Some(data) = self.pending.get_mut(&s.0).and_then(VecDeque::pop_front) {
            if let Some(theirs) = self.remote.get(&s.0).copied()
                && let Err(e) = self.send(&Message::new(OKAY, s.0, theirs, Vec::new()))
            {
                return Some(Err(e));
            }
            return Some(Ok(Some(data)));
        }
        if self.closed.contains(&s.0) || !self.remote.contains_key(&s.0) {
            return Some(Ok(None));
        }
        None
    }

    fn forget(&mut self, id: u32) {
        self.remote.remove(&id);
        self.pending.remove(&id);
        self.okays.remove(&id);
        self.closed.remove(&id);
        self.opening.remove(&id);
    }

    /// Streams open now (for tests: none may be left behind).
    pub fn open_streams(&self) -> usize {
        self.remote.len() + self.opening.len()
    }
}

impl<T: Transport> Channel for Connection<T> {
    fn has_feature(&self, feature: &str) -> bool {
        self.banner.has(feature)
    }

    fn max_payload(&self) -> usize {
        self.max as usize
    }

    fn open(&mut self, service: &str) -> Result<Stream, AdbError> {
        let id = self.start_open(service)?;
        self.wait(|c| c.opened(id, service))
    }

    fn write(&mut self, s: Stream, data: &[u8]) -> Result<(), AdbError> {
        let max = self.max as usize;
        for chunk in data.chunks(max) {
            self.start_write(s, chunk)?;
            self.wait(|c| c.written(s))?;
        }
        Ok(())
    }

    fn read(&mut self, s: Stream) -> Result<Option<Vec<u8>>, AdbError> {
        self.wait(|c| c.received(s))
    }

    fn close(&mut self, s: Stream) -> Result<(), AdbError> {
        let theirs = self.remote.get(&s.0).copied();
        let open = !self.closed.contains(&s.0);
        self.forget(s.0);
        if let (Some(theirs), true) = (theirs, open) {
            self.send(&Message::new(CLSE, s.0, theirs, Vec::new()))?;
        }
        Ok(())
    }
}

/// One connection for several streams at once (cheap to clone; clones share it). Each call
/// holds the connection for one message at a time.
pub struct Shared<T: Transport> {
    conn: Arc<Mutex<Connection<T>>>,
    /// Callers take the connection in turn: a plain mutex lets a stream that only receives
    /// (a long read) take it back every time and starve a writer.
    turns: Arc<Turns>,
    max: usize,
    features: Arc<Vec<String>>,
}

impl<T: Transport> Clone for Shared<T> {
    fn clone(&self) -> Self {
        Self {
            conn: Arc::clone(&self.conn),
            turns: Arc::clone(&self.turns),
            max: self.max,
            features: Arc::clone(&self.features),
        }
    }
}

impl<T: Transport> Shared<T> {
    pub fn new(conn: Connection<T>) -> Self {
        Self {
            max: conn.max as usize,
            features: Arc::new(conn.banner.features.clone()),
            conn: Arc::new(Mutex::new(conn)),
            turns: Arc::new(Turns::default()),
        }
    }

    /// The connection, after every caller that asked before.
    fn lock(&self) -> Held<'_, T> {
        let turn = self.turns.take();
        Held {
            conn: self.conn.lock().unwrap_or_else(PoisonError::into_inner),
            _turn: turn,
        }
    }

    /// Like [`Connection::wait`], letting go of the connection between messages.
    fn wait<R>(
        &self,
        mut ready: impl FnMut(&mut Connection<T>) -> Option<Result<R, AdbError>>,
    ) -> Result<R, AdbError> {
        loop {
            {
                let mut c = self.lock();
                if let Some(r) = ready(&mut c) {
                    return r;
                }
                c.dispatch()?;
            }
        }
    }

    /// Streams open now (for tests).
    pub fn open_streams(&self) -> usize {
        self.lock().open_streams()
    }
}

/// First come, first served: a ticket per caller, served in order.
#[derive(Default)]
struct Turns {
    /// The next ticket to hand out, and the ticket being served.
    tickets: Mutex<(u64, u64)>,
    served: Condvar,
}

impl Turns {
    fn take(&self) -> Turn<'_> {
        let mut t = self.tickets.lock().unwrap_or_else(PoisonError::into_inner);
        let mine = t.0;
        t.0 = t.0.wrapping_add(1);
        while t.1 != mine {
            t = self.served.wait(t).unwrap_or_else(PoisonError::into_inner);
        }
        Turn(self)
    }
}

/// A caller's turn; dropping it serves the next ticket.
struct Turn<'a>(&'a Turns);

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        let mut t = self
            .0
            .tickets
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        t.1 = t.1.wrapping_add(1);
        self.0.served.notify_all();
    }
}

/// The connection during a turn (released before the turn passes on).
struct Held<'a, T: Transport> {
    conn: MutexGuard<'a, Connection<T>>,
    _turn: Turn<'a>,
}

impl<T: Transport> std::ops::Deref for Held<'_, T> {
    type Target = Connection<T>;
    fn deref(&self) -> &Connection<T> {
        &self.conn
    }
}

impl<T: Transport> std::ops::DerefMut for Held<'_, T> {
    fn deref_mut(&mut self) -> &mut Connection<T> {
        &mut self.conn
    }
}

impl<T: Transport> Channel for Shared<T> {
    fn has_feature(&self, feature: &str) -> bool {
        self.features.iter().any(|f| f == feature)
    }

    fn max_payload(&self) -> usize {
        self.max
    }

    fn open(&mut self, service: &str) -> Result<Stream, AdbError> {
        let id = self.lock().start_open(service)?;
        let r = self.wait(|c| c.opened(id, service));
        if r.is_err() {
            self.lock().forget(id);
        }
        r
    }

    fn write(&mut self, s: Stream, data: &[u8]) -> Result<(), AdbError> {
        for chunk in data.chunks(self.max) {
            self.lock().start_write(s, chunk)?;
            self.wait(|c| c.written(s))?;
        }
        Ok(())
    }

    fn read(&mut self, s: Stream) -> Result<Option<Vec<u8>>, AdbError> {
        self.wait(|c| c.received(s))
    }

    fn close(&mut self, s: Stream) -> Result<(), AdbError> {
        Channel::close(&mut *self.lock(), s)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use crate::adb::fake::{AdbFault, FakeAdb};

    fn key() -> Arc<AdbKey> {
        AdbKey::session().expect("key")
    }

    #[test]
    fn a_new_computer_is_offered_and_allowed_then_remembered() {
        let phone = FakeAdb::new();
        let c = Connection::connect(phone.transport(), &key(), Duration::from_secs(5))
            .expect("connect");
        assert_eq!(c.banner().property("ro.product.model"), Some("Pixel 7"));
        assert!(c.banner().has("ls_v2"));
        assert_eq!(phone.prompts(), 1, "the phone asked the user once");
        // The same key next time: the signature is accepted, no prompt.
        let _again = Connection::connect(phone.transport(), &key(), Duration::from_secs(5))
            .expect("reconnect");
        assert_eq!(phone.prompts(), 1);
    }

    #[test]
    fn an_answer_left_from_an_earlier_program_is_not_taken_as_this_ones() {
        let phone = FakeAdb::new();
        let t = phone.transport();
        phone.leave_stale_connect();
        let mut c = Connection::connect(t, &key(), Duration::from_secs(5)).expect("connect");
        assert_eq!(phone.prompts(), 1, "this key was offered and allowed");
        let s = c.open("sync:").expect("the phone answers");
        c.close(s).expect("close");
    }

    #[test]
    fn nobody_tapping_allow_ends_with_advice() {
        let phone = FakeAdb::new();
        phone.user_allows(false);
        let r = Connection::connect(phone.transport(), &key(), Duration::from_millis(100));
        let e = r.err().expect("refused");
        assert!(matches!(e, AdbError::Unauthorized));
        assert!(e.to_string().contains("Allow USB debugging"));
    }

    #[test]
    fn unknown_services_are_refused_and_the_connection_stays_usable() {
        let phone = FakeAdb::new();
        let mut c = Connection::connect(phone.transport(), &key(), Duration::from_secs(5))
            .expect("connect");
        assert!(matches!(c.open("reboot:"), Err(AdbError::Refused(_))));
        let s = c.open("sync:").expect("sync opens");
        c.close(s).expect("close");
    }

    #[test]
    fn hostile_messages_are_errors() {
        for fault in [
            AdbFault::BadMagic,
            AdbFault::Oversized,
            AdbFault::BadChecksum,
        ] {
            let phone = FakeAdb::new();
            phone.fault(Some(fault));
            let r = Connection::connect(phone.transport(), &key(), Duration::from_secs(5));
            assert!(matches!(r, Err(AdbError::Protocol(_))), "{fault:?}");
        }
    }

    #[test]
    fn banners_are_parsed_leniently() {
        let b = Banner::parse(b"device::ro.product.model=Pixel 7;features=a,b,,c;junk\0");
        assert_eq!(b.property("ro.product.model"), Some("Pixel 7"));
        assert_eq!(b.features, ["a", "b", "c"]);
        assert_eq!(Banner::parse(b"\xff\xfe"), Banner::default());
    }

    /// A sink that takes its time, like a slow disk, and counts what it got.
    struct Slow(Arc<AtomicUsize>);

    impl io::Write for Slow {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            std::thread::sleep(Duration::from_millis(5));
            self.0.fetch_add(buf.len(), Ordering::SeqCst);
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_listing_goes_between_the_payloads_of_a_long_read() {
        use crate::adb::sync::Sync;
        use crate::session::never;

        let phone = FakeAdb::new();
        let size = 8 << 20;
        phone.add_file("/sdcard/big.bin", &vec![7u8; size]);
        phone.add_file("/sdcard/Download/a.txt", b"a");
        let c = Connection::connect(phone.transport(), &key(), Duration::from_secs(5))
            .expect("connect");
        let shared = Shared::new(c);
        let got = Arc::new(AtomicUsize::new(0));
        let reader = {
            let (conn, got) = (shared.clone(), Arc::clone(&got));
            std::thread::spawn(move || {
                let mut s = Sync::open(conn)?;
                let n = s.recv("/sdcard/big.bin", &mut Slow(got), &never)?;
                s.quit()?;
                Ok::<u64, AdbError>(n)
            })
        };
        while got.load(Ordering::SeqCst) == 0 {
            std::thread::sleep(Duration::from_millis(1));
        }
        // While the file streams: a listing and a stat, each on a stream of its own.
        let mut s = Sync::open(shared.clone()).expect("second stream");
        let names: Vec<String> = s
            .list("/sdcard/Download")
            .expect("list")
            .into_iter()
            .map(|d| d.name)
            .collect();
        assert_eq!(names, ["a.txt"]);
        assert!(s.stat("/sdcard/big.bin").expect("stat").is_some());
        s.quit().expect("quit");
        let during = got.load(Ordering::SeqCst);
        assert!(during < size, "the listing waited for the whole read");
        let n = reader.join().expect("thread").expect("read");
        assert_eq!(n as usize, size);
        assert_eq!(got.load(Ordering::SeqCst), size);
        assert_eq!(shared.open_streams(), 0, "every stream closed");
    }

    #[test]
    fn two_transfers_run_side_by_side() {
        use crate::adb::sync::Sync;
        use crate::session::never;

        let phone = FakeAdb::new();
        let a: Vec<u8> = (0..3 << 20).map(|i| (i % 251) as u8).collect();
        let b: Vec<u8> = (0..2 << 20).map(|i| (i % 13) as u8).collect();
        phone.add_file("/sdcard/a.bin", &a);
        let c = Connection::connect(phone.transport(), &key(), Duration::from_secs(5))
            .expect("connect");
        let shared = Shared::new(c);
        let down = {
            let conn = shared.clone();
            std::thread::spawn(move || {
                let mut s = Sync::open(conn)?;
                let mut out = Vec::new();
                s.recv("/sdcard/a.bin", &mut out, &never)?;
                s.quit()?;
                Ok::<Vec<u8>, AdbError>(out)
            })
        };
        let up = {
            let (conn, data) = (shared.clone(), b.clone());
            std::thread::spawn(move || {
                let mut s = Sync::open(conn)?;
                s.send(
                    "/sdcard/b.bin",
                    0o644,
                    0,
                    data.len() as u64,
                    &mut &data[..],
                    &never,
                )?;
                s.quit()
            })
        };
        assert!(down.join().expect("thread").expect("download") == a);
        up.join().expect("thread").expect("upload");
        assert!(phone.file("/sdcard/b.bin").expect("uploaded") == b);
        assert_eq!(shared.open_streams(), 0);
    }

    /// Counts what a download has received so far.
    struct Counting(Arc<AtomicUsize>);

    impl io::Write for Counting {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0.fetch_add(buf.len(), Ordering::SeqCst);
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_long_read_does_not_starve_an_upload() {
        use crate::adb::sync::Sync;
        use crate::session::never;

        let phone = FakeAdb::new();
        phone.wire_delay(Duration::from_micros(200));
        let size = 32 << 20;
        phone.add_file("/sdcard/big.bin", &vec![7u8; size]);
        let c = Connection::connect(phone.transport(), &key(), Duration::from_secs(5))
            .expect("connect");
        let shared = Shared::new(c);
        let got = Arc::new(AtomicUsize::new(0));
        let reader = {
            let (conn, got) = (shared.clone(), Arc::clone(&got));
            std::thread::spawn(move || {
                let mut s = Sync::open(conn)?;
                s.recv("/sdcard/big.bin", &mut Counting(got), &never)?;
                s.quit()
            })
        };
        while got.load(Ordering::SeqCst) < (1 << 20) {
            std::thread::yield_now();
        }
        let up: Vec<u8> = vec![1u8; 2 << 20];
        let mut s = Sync::open(shared).expect("open");
        s.send(
            "/sdcard/up.bin",
            0o644,
            0,
            up.len() as u64,
            &mut &up[..],
            &never,
        )
        .expect("upload");
        s.quit().expect("quit");
        let when = got.load(Ordering::SeqCst);
        reader.join().expect("thread").expect("download");
        // In turns the read gets about three times the upload's bytes here (it has more
        // messages in flight); a free-for-all lock let it take up to ten times that.
        assert!(
            when < (1 << 20) + 4 * up.len(),
            "upload finished after {when} of {size} bytes read"
        );
        assert!(phone.file("/sdcard/up.bin").expect("uploaded") == up);
    }

    #[test]
    fn a_dropped_session_closes_its_stream() {
        use crate::adb::sync::Sync;

        let phone = FakeAdb::new();
        phone.add_file("/sdcard/a.txt", b"a");
        let c = Connection::connect(phone.transport(), &key(), Duration::from_secs(5))
            .expect("connect");
        let shared = Shared::new(c);
        {
            let mut s = Sync::open(shared.clone()).expect("sync");
            assert!(s.stat("/sdcard/a.txt").expect("stat").is_some());
        }
        assert_eq!(shared.open_streams(), 0);
        // The connection stays usable.
        let mut s = Sync::open(shared).expect("again");
        assert!(s.stat("/sdcard/a.txt").expect("stat").is_some());
    }
}
