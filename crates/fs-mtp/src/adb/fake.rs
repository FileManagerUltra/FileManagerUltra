//! An in-process phone speaking ADB, for tests: authentication (it checks signatures with
//! the public keys the user "allowed", as a phone does), the "sync:" service over an
//! in-memory file tree, protocol v1 and v2, the shell commands the fast path uses (mkdir,
//! mv, rm, rmdir), and faults.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use rsa::PublicKey;
use rsa::pkcs1v15::Pkcs1v15Sign;

use super::key::{TOKEN, parse_public_key};
use super::packet::{
    self, AUTH, AUTH_RSAPUBLICKEY, AUTH_SIGNATURE, AUTH_TOKEN, CLSE, CNXN, HEADER, MAX_PAYLOAD,
    Message, OKAY, OPEN, VERSION, WRTE,
};
use super::shell;
use super::sync::DATA_MAX;
use crate::session::{Transport, TransportError};

/// What the phone may get wrong, once, on its first message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AdbFault {
    BadMagic,
    Oversized,
    BadChecksum,
}

/// Where a refused upload goes (no real path starts with a NUL).
const DENIED: &str = "\0denied";

/// The phone's payload limit: smaller than ours, so writes are split.
const PHONE_MAX: u32 = 256 * 1024;

#[derive(Clone)]
struct Node {
    dir: bool,
    data: Vec<u8>,
    mtime: u32,
}

#[derive(Default)]
struct DevStream {
    host: u32,
    input: Vec<u8>,
    upload: Option<(String, Vec<u8>)>,
    /// Payloads not sent yet: like a phone, one at a time, the next after the host's OKAY.
    backlog: VecDeque<Vec<u8>>,
    /// A payload was sent and the host has not acknowledged it.
    unacked: bool,
}

struct State {
    files: BTreeMap<String, Node>,
    raw_names: Vec<(String, String)>,
    trusted: Vec<PublicKey>,
    allow: bool,
    v2: bool,
    prompts: u32,
    sync_requests: u32,
    commands: Vec<Vec<String>>,
    /// Paths the phone refuses to list, read or write (like `Android/data`).
    denied: Vec<String>,
    fault: Option<AdbFault>,
    out: VecDeque<Vec<u8>>,
    inbuf: Vec<u8>,
    token: [u8; TOKEN],
    tokens: u8,
    connected: bool,
    streams: HashMap<u32, DevStream>,
    next: u32,
    /// Time each message takes on the wire.
    wire: Duration,
}

/// A phone with USB debugging on.
#[derive(Clone)]
pub struct FakeAdb {
    state: Arc<Mutex<State>>,
}

impl Default for FakeAdb {
    fn default() -> Self {
        Self::new()
    }
}

fn lock(s: &Mutex<State>) -> MutexGuard<'_, State> {
    s.lock().unwrap_or_else(PoisonError::into_inner)
}

fn parent(path: &str) -> &str {
    match path.rsplit_once('/') {
        Some(("", _)) => "/",
        Some((p, _)) => p,
        None => "/",
    }
}

impl FakeAdb {
    pub fn new() -> Self {
        let mut files = BTreeMap::new();
        for d in ["/", "/sdcard", "/sdcard/Download"] {
            files.insert(
                d.to_owned(),
                Node {
                    dir: true,
                    data: Vec::new(),
                    mtime: 0,
                },
            );
        }
        Self {
            state: Arc::new(Mutex::new(State {
                files,
                raw_names: Vec::new(),
                trusted: Vec::new(),
                allow: true,
                v2: true,
                prompts: 0,
                sync_requests: 0,
                commands: Vec::new(),
                denied: Vec::new(),
                fault: None,
                out: VecDeque::new(),
                inbuf: Vec::new(),
                token: [0; TOKEN],
                tokens: 0,
                connected: false,
                streams: HashMap::new(),
                next: 100,
                wire: Duration::ZERO,
            })),
        }
    }

    /// A new USB connection to the phone (the phone still remembers allowed keys).
    pub fn transport(&self) -> FakeAdbTransport {
        let mut s = lock(&self.state);
        s.out.clear();
        s.inbuf.clear();
        s.streams.clear();
        s.connected = false;
        FakeAdbTransport {
            state: Arc::clone(&self.state),
        }
    }

    /// The phone was allowed after the previous program gave up: its "connected" is still
    /// queued for whoever reads next, and the phone waits for that old key.
    pub fn leave_stale_connect(&self) {
        let mut s = lock(&self.state);
        s.accept();
        s.connected = false;
    }

    /// How long each message takes on the wire, as a USB read in flight would.
    pub fn wire_delay(&self, d: Duration) {
        lock(&self.state).wire = d;
    }

    pub fn user_allows(&self, allow: bool) {
        lock(&self.state).allow = allow;
    }

    pub fn protocol_v2(&self, v2: bool) {
        lock(&self.state).v2 = v2;
    }

    pub fn fault(&self, fault: Option<AdbFault>) {
        lock(&self.state).fault = fault;
    }

    /// How often the phone asked the user to allow a computer.
    pub fn prompts(&self) -> u32 {
        lock(&self.state).prompts
    }

    /// Sync requests the phone received.
    pub fn sync_requests(&self) -> u32 {
        lock(&self.state).sync_requests
    }

    /// Shell commands run so far, as words.
    pub fn commands(&self) -> Vec<Vec<String>> {
        lock(&self.state).commands.clone()
    }

    /// Refuse every request for `path` and below with "Permission denied".
    pub fn deny(&self, path: &str) {
        lock(&self.state).denied.push(path.to_owned());
    }

    /// Whether `path` exists.
    pub fn exists(&self, path: &str) -> bool {
        lock(&self.state).files.contains_key(path)
    }

    /// Every path in the tree.
    pub fn paths(&self) -> Vec<String> {
        lock(&self.state).files.keys().cloned().collect()
    }

    pub fn add_dir(&self, path: &str) {
        let mut s = lock(&self.state);
        s.make_dirs(path);
    }

    pub fn add_file(&self, path: &str, data: &[u8]) {
        let mut s = lock(&self.state);
        s.put(path, data.to_vec(), 0);
    }

    /// A name the phone lists in `dir` that is not a real path component.
    pub fn add_raw_name(&self, dir: &str, name: &str) {
        lock(&self.state)
            .raw_names
            .push((dir.to_owned(), name.to_owned()));
    }

    pub fn file(&self, path: &str) -> Option<Vec<u8>> {
        lock(&self.state)
            .files
            .get(path)
            .filter(|n| !n.dir)
            .map(|n| n.data.clone())
    }

    pub fn mtime(&self, path: &str) -> Option<u32> {
        lock(&self.state).files.get(path).map(|n| n.mtime)
    }
}

impl State {
    fn make_dirs(&mut self, path: &str) {
        let mut at = String::new();
        for part in path.split('/').filter(|p| !p.is_empty()) {
            at.push('/');
            at.push_str(part);
            self.files.entry(at.clone()).or_insert(Node {
                dir: true,
                data: Vec::new(),
                mtime: 0,
            });
        }
    }

    fn put(&mut self, path: &str, data: Vec<u8>, mtime: u32) {
        self.make_dirs(parent(path));
        self.files.insert(
            path.to_owned(),
            Node {
                dir: false,
                data,
                mtime,
            },
        );
    }

    fn emit(&mut self, m: Message) {
        let mut head = m.header();
        let mut data = m.data;
        match self.fault.take() {
            Some(AdbFault::BadMagic) => {
                if let Some(b) = head.get_mut(20) {
                    *b ^= 0xff;
                }
            }
            Some(AdbFault::Oversized) => {
                if let Some(len) = head.get_mut(12..16) {
                    len.copy_from_slice(&(MAX_PAYLOAD + 1).to_le_bytes());
                }
                data.clear();
            }
            Some(AdbFault::BadChecksum) => {
                if let Some(b) = head.get_mut(16) {
                    *b ^= 0xff;
                }
            }
            None => {}
        }
        self.out.push_back(head.to_vec());
        if !data.is_empty() {
            self.out.push_back(data);
        }
    }

    fn new_token(&mut self) {
        self.tokens = self.tokens.wrapping_add(1);
        for (i, b) in self.token.iter_mut().enumerate() {
            *b = self.tokens.wrapping_mul(31).wrapping_add(i as u8);
        }
        let token = self.token.to_vec();
        self.emit(Message::new(AUTH, AUTH_TOKEN, 0, token));
    }

    fn accept(&mut self) {
        self.connected = true;
        let features = if self.v2 {
            "shell_v2,cmd,stat_v2,ls_v2,fixed_push_mkdir"
        } else {
            "shell_v2,cmd"
        };
        let banner =
            format!("device::ro.product.name=panther;ro.product.model=Pixel 7;features={features}");
        self.emit(Message::new(CNXN, VERSION, PHONE_MAX, banner.into_bytes()));
    }

    fn handle(&mut self, m: Message) {
        match m.command {
            CNXN => {
                self.connected = false;
                self.new_token();
            }
            AUTH if m.arg0 == AUTH_SIGNATURE => {
                let token = self.token;
                let known = self.trusted.iter().any(|k| {
                    k.verify(Pkcs1v15Sign::new::<sha1::Sha1>(), &token, &m.data)
                        .is_ok()
                });
                if known {
                    self.accept();
                } else {
                    self.new_token();
                }
            }
            AUTH if m.arg0 == AUTH_RSAPUBLICKEY => {
                self.prompts += 1;
                if self.allow
                    && let Some(k) = parse_public_key(&m.data)
                {
                    self.trusted.push(k);
                    self.accept();
                }
            }
            OPEN if self.connected => {
                let name = String::from_utf8_lossy(&m.data).into_owned();
                let name = name.trim_end_matches('\0');
                if let Some(line) = name.strip_prefix("shell:") {
                    let id = self.next;
                    self.next += 1;
                    self.emit(Message::new(OKAY, id, m.arg0, Vec::new()));
                    let output = self.shell(line);
                    self.emit(Message::new(WRTE, id, m.arg0, output.into_bytes()));
                    self.emit(Message::new(CLSE, id, m.arg0, Vec::new()));
                } else if name == "sync:" {
                    let id = self.next;
                    self.next += 1;
                    self.streams.insert(
                        id,
                        DevStream {
                            host: m.arg0,
                            ..DevStream::default()
                        },
                    );
                    self.emit(Message::new(OKAY, id, m.arg0, Vec::new()));
                } else {
                    self.emit(Message::new(CLSE, 0, m.arg0, Vec::new()));
                }
            }
            WRTE if self.connected => {
                let dev = m.arg1;
                let Some(stream) = self.streams.get_mut(&dev) else {
                    return;
                };
                let host = stream.host;
                stream.input.extend_from_slice(&m.data);
                self.emit(Message::new(OKAY, dev, host, Vec::new()));
                self.sync(dev);
            }
            OKAY if self.connected => {
                if let Some(stream) = self.streams.get_mut(&m.arg1) {
                    stream.unacked = false;
                }
                self.flush(m.arg1);
            }
            CLSE => {
                // A partly received file is dropped with the stream.
                self.streams.remove(&m.arg1);
            }
            _ => {}
        }
    }

    fn is_denied(&self, path: &str) -> bool {
        self.denied
            .iter()
            .any(|d| path == d || path.starts_with(&format!("{d}/")))
    }

    /// Run a command line the way the phone's shell would, for the commands the fast path
    /// sends; the output ends with the status marker.
    fn shell(&mut self, line: &str) -> String {
        let Some(words) = shell::words(line) else {
            return format!("sh: syntax error\n{}2\n", shell::MARKER);
        };
        self.commands.push(words.clone());
        let args: Vec<&str> = words.iter().map(String::as_str).collect();
        let result = match args.as_slice() {
            ["mkdir", "--", path] => self.mkdir(path),
            ["mv", "-f", "--", from, to] => self.mv(from, to),
            ["rm", "-f", "--", path] => match self.files.get(*path) {
                Some(n) if n.dir => Err(format!("rm: {path}: Is a directory")),
                _ if self.is_denied(path) => Err(format!("rm: {path}: Permission denied")),
                _ => {
                    self.files.remove(*path);
                    Ok(())
                }
            },
            ["rm", "-rf", "--", path] => {
                let below = format!("{path}/");
                if self.is_denied(path) {
                    Err(format!("rm: {path}: Permission denied"))
                } else {
                    self.files
                        .retain(|k, _| k != path && !k.starts_with(&below));
                    Ok(())
                }
            }
            ["rmdir", "--", path] => {
                let below = format!("{path}/");
                match self.files.get(*path) {
                    None => Err(format!("rmdir: {path}: No such file or directory")),
                    Some(n) if !n.dir => Err(format!("rmdir: {path}: Not a directory")),
                    _ if self.files.keys().any(|k| k.starts_with(&below)) => {
                        Err(format!("rmdir: {path}: Directory not empty"))
                    }
                    _ => {
                        self.files.remove(*path);
                        Ok(())
                    }
                }
            }
            _ => Err(format!("{}: not found", args.first().unwrap_or(&"sh"))),
        };
        match result {
            Ok(()) => format!("{}0\n", shell::MARKER),
            Err(e) => format!("{e}\n{}1\n", shell::MARKER),
        }
    }

    fn mkdir(&mut self, path: &str) -> Result<(), String> {
        if self.files.contains_key(path) {
            return Err(format!("mkdir: '{path}': File exists"));
        }
        if !self.files.get(parent(path)).is_some_and(|n| n.dir) || self.is_denied(path) {
            return Err(format!("mkdir: '{path}': No such file or directory"));
        }
        self.files.insert(
            path.to_owned(),
            Node {
                dir: true,
                data: Vec::new(),
                mtime: 0,
            },
        );
        Ok(())
    }

    fn mv(&mut self, from: &str, to: &str) -> Result<(), String> {
        if !self.files.contains_key(from) {
            return Err(format!("mv: bad '{from}': No such file or directory"));
        }
        if !self.files.get(parent(to)).is_some_and(|n| n.dir) {
            return Err(format!("mv: '{to}': No such file or directory"));
        }
        if self.is_denied(from) || self.is_denied(to) {
            return Err(format!("mv: '{to}': Permission denied"));
        }
        let below = format!("{from}/");
        let moved: Vec<String> = self
            .files
            .keys()
            .filter(|k| *k == from || k.starts_with(&below))
            .cloned()
            .collect();
        for old in moved {
            if let Some(node) = self.files.remove(&old) {
                let new = format!("{to}{}", old.strip_prefix(from).unwrap_or_default());
                self.files.insert(new, node);
            }
        }
        Ok(())
    }

    fn reply(&mut self, dev: u32, bytes: Vec<u8>) {
        let Some(stream) = self.streams.get_mut(&dev) else {
            return;
        };
        stream
            .backlog
            .extend(bytes.chunks(PHONE_MAX as usize).map(<[u8]>::to_vec));
        self.flush(dev);
    }

    /// Send stream `dev`'s next payload, unless one waits for the host's OKAY.
    fn flush(&mut self, dev: u32) {
        let Some(stream) = self.streams.get_mut(&dev) else {
            return;
        };
        if stream.unacked {
            return;
        }
        let Some(next) = stream.backlog.pop_front() else {
            return;
        };
        stream.unacked = true;
        let host = stream.host;
        self.emit(Message::new(WRTE, dev, host, next));
    }

    fn stat_fields(&self, path: &str) -> Option<(u32, u64, u32)> {
        self.files.get(path).map(|n| {
            if n.dir {
                (0o040_755, 4096, n.mtime)
            } else {
                (0o100_644, n.data.len() as u64, n.mtime)
            }
        })
    }

    fn v2_stat(out: &mut Vec<u8>, id: &[u8], error: u32, mode: u32, size: u64, mtime: u32) {
        out.extend_from_slice(id);
        out.extend_from_slice(&error.to_le_bytes());
        out.extend_from_slice(&[0; 16]); // dev, ino
        out.extend_from_slice(&mode.to_le_bytes());
        out.extend_from_slice(&[0; 12]); // nlink, uid, gid
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&[0; 8]); // atime
        out.extend_from_slice(&i64::from(mtime).to_le_bytes());
        out.extend_from_slice(&[0; 8]); // ctime
    }

    /// Serve every complete sync request waiting on stream `dev`.
    fn sync(&mut self, dev: u32) {
        loop {
            let Some(stream) = self.streams.get_mut(&dev) else {
                return;
            };
            let input = &stream.input;
            let id = input.get(..4).and_then(|b| <[u8; 4]>::try_from(b).ok());
            let len = input.get(4..8).and_then(|b| <[u8; 4]>::try_from(b).ok());
            let (Some(id), Some(len)) = (id, len) else {
                return;
            };
            let len = u32::from_le_bytes(len) as usize;
            let body = input.get(8..8 + len).map(<[u8]>::to_vec);
            if let Some((path, data)) = stream.upload.as_mut() {
                match &id {
                    b"DATA" => {
                        let Some(body) = body else {
                            return;
                        };
                        data.extend_from_slice(&body);
                        stream.input.drain(..8 + len);
                    }
                    b"DONE" => {
                        let (path, data) = (path.clone(), std::mem::take(data));
                        stream.upload = None;
                        stream.input.drain(..8);
                        let mut reply = Vec::new();
                        if path == DENIED {
                            let msg = b"Permission denied";
                            reply.extend_from_slice(b"FAIL");
                            reply.extend_from_slice(&(msg.len() as u32).to_le_bytes());
                            reply.extend_from_slice(msg);
                        } else {
                            self.put(&path, data, len as u32);
                            reply.extend_from_slice(b"OKAY");
                            reply.extend_from_slice(&[0; 4]);
                        }
                        self.reply(dev, reply);
                    }
                    _ => {
                        self.streams.remove(&dev);
                        return;
                    }
                }
                continue;
            }
            let Some(body) = body else {
                return;
            };
            let arg = String::from_utf8_lossy(&body).into_owned();
            // Like a real file system: a trailing slash names the same folder.
            let arg = match arg.trim_end_matches('/') {
                "" if arg.starts_with('/') => "/".to_owned(),
                trimmed => trimmed.to_owned(),
            };
            stream.input.drain(..8 + len);
            self.sync_requests += 1;
            let mut out = Vec::new();
            let target = arg.rsplit_once(',').map_or(arg.as_str(), |(p, _)| p);
            if self.is_denied(target) && &id != b"QUIT" {
                if &id == b"SEND" {
                    // The phone takes the data, then refuses it.
                    if let Some(s) = self.streams.get_mut(&dev) {
                        s.upload = Some((DENIED.to_owned(), Vec::new()));
                    }
                    continue;
                }
                // As adbd answers: a stat carries the errno, a listing is empty, a read fails.
                match &id {
                    b"STA2" => Self::v2_stat(&mut out, b"STA2", 13, 0, 0, 0),
                    b"STAT" => {
                        out.extend_from_slice(b"STAT");
                        out.extend_from_slice(&[0; 12]);
                    }
                    b"LIS2" => {
                        Self::v2_stat(&mut out, b"DONE", 0, 0, 0, 0);
                        out.extend_from_slice(&[0; 4]);
                    }
                    b"LIST" => {
                        out.extend_from_slice(b"DONE");
                        out.extend_from_slice(&[0; 16]);
                    }
                    _ => {
                        let msg = b"Permission denied";
                        out.extend_from_slice(b"FAIL");
                        out.extend_from_slice(&(msg.len() as u32).to_le_bytes());
                        out.extend_from_slice(msg);
                    }
                }
                self.reply(dev, out);
                continue;
            }
            match &id {
                b"STAT" => {
                    let (mode, size, mtime) = self.stat_fields(&arg).unwrap_or((0, 0, 0));
                    out.extend_from_slice(b"STAT");
                    for w in [mode, size as u32, mtime] {
                        out.extend_from_slice(&w.to_le_bytes());
                    }
                }
                b"STA2" => match self.stat_fields(&arg) {
                    Some((mode, size, mtime)) => {
                        Self::v2_stat(&mut out, b"STA2", 0, mode, size, mtime);
                    }
                    None => Self::v2_stat(&mut out, b"STA2", 2, 0, 0, 0),
                },
                b"LIST" | b"LIS2" => {
                    let v2 = &id == b"LIS2";
                    let prefix = if arg == "/" {
                        "/".to_owned()
                    } else {
                        format!("{arg}/")
                    };
                    let mut entries: Vec<(String, (u32, u64, u32))> = self
                        .files
                        .keys()
                        .filter(|k| {
                            k.strip_prefix(&prefix)
                                .is_some_and(|rest| !rest.is_empty() && !rest.contains('/'))
                        })
                        .filter_map(|k| {
                            let name = k.strip_prefix(&prefix)?.to_owned();
                            Some((name, self.stat_fields(k)?))
                        })
                        .collect();
                    entries.push((".".into(), (0o040_755, 4096, 0)));
                    for (dir, name) in &self.raw_names {
                        if *dir == arg {
                            entries.push((name.clone(), (0o100_644, 1, 0)));
                        }
                    }
                    for (name, (mode, size, mtime)) in entries {
                        if v2 {
                            Self::v2_stat(&mut out, b"DNT2", 0, mode, size, mtime);
                        } else {
                            out.extend_from_slice(b"DENT");
                            for w in [mode, size as u32, mtime] {
                                out.extend_from_slice(&w.to_le_bytes());
                            }
                        }
                        out.extend_from_slice(&(name.len() as u32).to_le_bytes());
                        out.extend_from_slice(name.as_bytes());
                    }
                    if v2 {
                        Self::v2_stat(&mut out, b"DONE", 0, 0, 0, 0);
                        out.extend_from_slice(&[0; 4]);
                    } else {
                        out.extend_from_slice(b"DONE");
                        out.extend_from_slice(&[0; 16]);
                    }
                }
                b"RECV" => match self.files.get(&arg).filter(|n| !n.dir) {
                    Some(n) => {
                        for chunk in n.data.chunks(DATA_MAX) {
                            out.extend_from_slice(b"DATA");
                            out.extend_from_slice(&(chunk.len() as u32).to_le_bytes());
                            out.extend_from_slice(chunk);
                        }
                        out.extend_from_slice(b"DONE");
                        out.extend_from_slice(&[0; 4]);
                    }
                    None => {
                        let msg = b"No such file or directory";
                        out.extend_from_slice(b"FAIL");
                        out.extend_from_slice(&(msg.len() as u32).to_le_bytes());
                        out.extend_from_slice(msg);
                    }
                },
                b"SEND" => {
                    let path = arg.rsplit_once(',').map_or(arg.as_str(), |(p, _)| p);
                    // adbd removes a regular file before receiving its replacement.
                    if self.files.get(path).is_some_and(|n| !n.dir) {
                        self.files.remove(path);
                    }
                    if let Some(s) = self.streams.get_mut(&dev) {
                        s.upload = Some((path.to_owned(), Vec::new()));
                    }
                    continue;
                }
                b"QUIT" => {
                    if let Some(s) = self.streams.remove(&dev) {
                        self.emit(Message::new(CLSE, dev, s.host, Vec::new()));
                    }
                    return;
                }
                _ => {
                    self.streams.remove(&dev);
                    return;
                }
            }
            self.reply(dev, out);
        }
    }
}

/// One USB connection to a [`FakeAdb`].
pub struct FakeAdbTransport {
    state: Arc<Mutex<State>>,
}

impl Transport for FakeAdbTransport {
    fn send(&mut self, bytes: &[u8], _end: bool) -> Result<(), TransportError> {
        let mut s = lock(&self.state);
        s.inbuf.extend_from_slice(bytes);
        loop {
            let Some(head) = s
                .inbuf
                .get(..HEADER)
                .and_then(|h| <[u8; HEADER]>::try_from(h).ok())
            else {
                return Ok(());
            };
            let Ok(h) = packet::decode_header(&head, MAX_PAYLOAD) else {
                return Err(TransportError::Other("the host sent a bad message".into()));
            };
            let total = HEADER + h.len as usize;
            if s.inbuf.len() < total {
                return Ok(());
            }
            let data = s
                .inbuf
                .get(HEADER..total)
                .map(<[u8]>::to_vec)
                .unwrap_or_default();
            s.inbuf.drain(..total);
            if !packet::verify(&h, &data) {
                return Err(TransportError::Other("the host sent a bad checksum".into()));
            }
            s.handle(Message::new(h.command, h.arg0, h.arg1, data));
        }
    }

    fn receive(&mut self, buf: &mut [u8]) -> Result<usize, TransportError> {
        let (next, wire) = {
            let mut s = lock(&self.state);
            (s.out.pop_front(), s.wire)
        };
        if next.is_some() && !wire.is_zero() {
            std::thread::sleep(wire);
        }
        let Some(mut item) = next else {
            std::thread::sleep(Duration::from_millis(2));
            return Err(TransportError::Timeout);
        };
        if item.len() > buf.len() {
            let rest = item.split_off(buf.len());
            lock(&self.state).out.push_front(rest);
        }
        if let Some(dst) = buf.get_mut(..item.len()) {
            dst.copy_from_slice(&item);
        }
        Ok(item.len())
    }

    fn cancel(&mut self, _transaction: u32) -> Result<(), TransportError> {
        Ok(())
    }

    fn listen(&mut self, _: crate::events::RawSink) {}
    fn discard_stale(&mut self, _quiet: Duration) {
        lock(&self.state).out.clear();
    }
}
