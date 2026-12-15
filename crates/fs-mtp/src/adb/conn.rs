//! An ADB connection: the handshake (with authentication) and streams.
//!
//! Handshake: we send CNXN; the phone answers with an AUTH token, which we sign with the
//! session key. A phone that does not know the key asks again; we then offer the public key
//! and the phone shows "Allow USB debugging?". Once allowed, it answers CNXN with its banner.
//!
//! Streams: OPEN names a service ("sync:"); the phone answers OKAY with its own id. Every
//! WRTE is answered by an OKAY before the next one may go (both ways), which bounds what we
//! hold for each stream to one payload.

use std::collections::{HashMap, HashSet, VecDeque};
use std::io;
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
        };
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

    /// Largest payload of one write.
    pub fn max_payload(&self) -> usize {
        self.max as usize
    }

    fn send(&mut self, m: &Message) -> Result<(), AdbError> {
        self.t.send(&m.header(), true)?;
        if !m.data.is_empty() {
            self.t.send(&m.data, true)?;
        }
        Ok(())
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
        let m = self.recv()?;
        let (theirs, ours) = (m.arg0, m.arg1);
        match m.command {
            OKAY => {
                self.remote.entry(ours).or_insert(theirs);
                self.okays.insert(ours);
            }
            WRTE => {
                if !self.remote.contains_key(&ours) {
                    // Not a stream of ours: tell the phone it is gone.
                    self.send(&Message::new(CLSE, 0, theirs, Vec::new()))?;
                    return Ok(());
                }
                let queue = self.pending.entry(ours).or_default();
                if queue.len() >= 4 {
                    return Err(AdbError::Protocol("the phone ignored flow control"));
                }
                queue.push_back(m.data);
            }
            CLSE => {
                self.closed.insert(ours);
            }
            CNXN => return Err(AdbError::Protocol("the phone restarted the connection")),
            _ => {}
        }
        Ok(())
    }

    /// Open a service ("sync:").
    pub fn open(&mut self, service: &str) -> Result<Stream, AdbError> {
        let id = self.next_id;
        self.next_id = self.next_id.checked_add(1).unwrap_or(1);
        let mut name = service.as_bytes().to_vec();
        name.push(0);
        self.send(&Message::new(OPEN, id, 0, name))?;
        loop {
            if self.okays.remove(&id) && self.remote.contains_key(&id) {
                return Ok(Stream(id));
            }
            if self.closed.remove(&id) {
                self.forget(id);
                return Err(AdbError::Refused(format!("the {service} service")));
            }
            self.dispatch()?;
        }
    }

    /// Write `data` to a stream, a payload at a time, each acknowledged before the next.
    pub fn write(&mut self, s: Stream, data: &[u8]) -> Result<(), AdbError> {
        let theirs = *self
            .remote
            .get(&s.0)
            .ok_or(AdbError::Protocol("write to a closed stream"))?;
        for chunk in data.chunks(self.max as usize) {
            self.send(&Message::new(WRTE, s.0, theirs, chunk.to_vec()))?;
            loop {
                if self.okays.remove(&s.0) {
                    break;
                }
                if self.closed.contains(&s.0) {
                    return Err(AdbError::Refused("the phone closed the transfer".into()));
                }
                self.dispatch()?;
            }
        }
        Ok(())
    }

    /// The next data on a stream; `None` once the phone closed it.
    pub fn read(&mut self, s: Stream) -> Result<Option<Vec<u8>>, AdbError> {
        loop {
            if let Some(data) = self.pending.get_mut(&s.0).and_then(VecDeque::pop_front) {
                if let Some(theirs) = self.remote.get(&s.0).copied() {
                    self.send(&Message::new(OKAY, s.0, theirs, Vec::new()))?;
                }
                return Ok(Some(data));
            }
            if self.closed.contains(&s.0) || !self.remote.contains_key(&s.0) {
                return Ok(None);
            }
            self.dispatch()?;
        }
    }

    /// Close a stream (the phone abandons whatever it was doing on it).
    pub fn close(&mut self, s: Stream) -> Result<(), AdbError> {
        let theirs = self.remote.get(&s.0).copied();
        let open = !self.closed.contains(&s.0);
        self.forget(s.0);
        if let (Some(theirs), true) = (theirs, open) {
            self.send(&Message::new(CLSE, s.0, theirs, Vec::new()))?;
        }
        Ok(())
    }

    fn forget(&mut self, id: u32) {
        self.remote.remove(&id);
        self.pending.remove(&id);
        self.okays.remove(&id);
        self.closed.remove(&id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adb::fake::{AdbFault, FakeAdb};

    fn key() -> std::sync::Arc<AdbKey> {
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
}
