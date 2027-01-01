//! An in-process MTP device for tests: speaks the protocol at the container level over the
//! [`Transport`] trait, keeps its objects in memory, logs the operations it was asked for and
//! can inject faults. Built for tests here and, with the `fake` feature, in other crates.

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::codec::{HEADER, Header, Kind, LENGTH_UNKNOWN, Params, Reader, Writer, format_date};
use crate::dataset::{
    DeviceInfo, ObjectInfo, PropEntry, SIZE_UNKNOWN, StorageInfo, Value, encode_prop_list,
};
use crate::events::RawSink;
use crate::ops::{format, op, prop, rc, special};
use crate::session::{Transport, TransportError};

const STORAGE: u32 = 0x0001_0001;
/// Largest container the fake accepts from the host.
const MAX_IN: usize = 512 << 20;
const NO_THUMBNAIL: u16 = 0x2010;
const NO_VALID_OBJECT_INFO: u16 = 0x2015;

/// A fault applied to the next answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// The next data container claims nearly 4 GiB.
    HugeLength,
    /// The next response is cut short.
    TruncatedResponse,
    /// The next response carries another transaction id.
    WrongTransaction,
    /// The next operation is answered "busy".
    Busy,
    /// The device is gone from now on.
    Disconnect,
}

#[derive(Clone, Debug, Default)]
struct Obj {
    parent: u32,
    format: u16,
    name: String,
    data: Vec<u8>,
    reported: Option<u64>,
    thumb: Option<Vec<u8>>,
    modified: Option<i64>,
}

#[derive(Default)]
struct State {
    session: bool,
    locked: bool,
    refused: Vec<u16>,
    objects: BTreeMap<u32, Obj>,
    next: u32,
    ops: Vec<u16>,
    /// Class cancel requests received (a Pixel 7 stops answering after one).
    cancels: usize,
    faults: VecDeque<Fault>,
    gone: bool,
    inbox: Vec<u8>,
    outbox: VecDeque<(Vec<u8>, usize)>,
    pending: Option<Params>,
    sending: Option<u32>,
    listener: Option<RawSink>,
}

/// The device; clone-cheap handle shared with its transports.
#[derive(Clone)]
pub struct FakeDevice {
    state: Arc<Mutex<State>>,
}

/// The transport end a [`Session`](crate::session::Session) talks to.
pub struct FakeTransport {
    state: Arc<Mutex<State>>,
}

impl Default for FakeDevice {
    fn default() -> Self {
        Self::new()
    }
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

impl FakeDevice {
    /// An Android-like phone with one empty storage that supports every operation.
    pub fn new() -> Self {
        Self {
            state: Arc::new(Mutex::new(State {
                next: 1,
                ..State::default()
            })),
        }
    }

    pub fn transport(&self) -> FakeTransport {
        FakeTransport {
            state: Arc::clone(&self.state),
        }
    }

    fn st(&self) -> MutexGuard<'_, State> {
        lock(&self.state)
    }

    pub fn storage(&self) -> u32 {
        STORAGE
    }

    fn add(&self, parent: u32, format: u16, name: &str, data: &[u8]) -> u32 {
        let mut s = self.st();
        let h = s.next;
        s.next += 1;
        s.objects.insert(
            h,
            Obj {
                parent,
                format,
                name: name.to_owned(),
                data: data.to_vec(),
                modified: Some(1_700_000_000),
                ..Obj::default()
            },
        );
        h
    }

    /// Add a folder under `parent` (0 = root); returns its handle.
    pub fn add_folder(&self, parent: u32, name: &str) -> u32 {
        self.add(parent, format::ASSOCIATION, name, &[])
    }

    /// Add a file under `parent` (0 = root); returns its handle.
    pub fn add_file(&self, parent: u32, name: &str, data: &[u8]) -> u32 {
        self.add(parent, format::UNDEFINED, name, data)
    }

    /// Report `size` for `handle` instead of its real length.
    pub fn report_size(&self, handle: u32, size: u64) {
        if let Some(o) = self.st().objects.get_mut(&handle) {
            o.reported = Some(size);
        }
    }

    pub fn set_thumb(&self, handle: u32, thumb: &[u8]) {
        if let Some(o) = self.st().objects.get_mut(&handle) {
            o.thumb = Some(thumb.to_vec());
        }
    }

    /// Answer "not supported" to `op` (and leave it out of the device info).
    pub fn refuse(&self, op: u16) {
        self.st().refused.push(op);
    }

    /// A locked phone lists no storages.
    pub fn lock_screen(&self, locked: bool) {
        self.st().locked = locked;
    }

    pub fn fault(&self, f: Fault) {
        self.st().faults.push_back(f);
    }

    /// Operations asked for since the last [`clear_ops`](Self::clear_ops).
    pub fn ops(&self) -> Vec<u16> {
        self.st().ops.clone()
    }

    pub fn cancels(&self) -> usize {
        self.st().cancels
    }

    pub fn clear_ops(&self) {
        self.st().ops.clear();
    }

    /// Send MTP event `code` about `handle`, as a phone does after a change made on it.
    pub fn emit(&self, code: u16, handle: u32) {
        if let Some(sink) = &self.st().listener {
            sink(&Params {
                kind: Kind::Event,
                code,
                transaction: 0,
                params: vec![handle],
            });
        }
    }

    /// Delete an object on the phone itself.
    pub fn remove(&self, handle: u32) {
        self.st().objects.remove(&handle);
    }

    pub fn exists(&self, handle: u32) -> bool {
        self.st().objects.contains_key(&handle)
    }

    pub fn data(&self, handle: u32) -> Option<Vec<u8>> {
        self.st().objects.get(&handle).map(|o| o.data.clone())
    }

    /// The handle of `name` under `parent` (0 = root).
    pub fn find(&self, parent: u32, name: &str) -> Option<u32> {
        self.st()
            .objects
            .iter()
            .find(|(_, o)| o.parent == parent && o.name == name)
            .map(|(h, _)| *h)
    }
}

fn root(parent: u32) -> u32 {
    if parent == special::ROOT { 0 } else { parent }
}

impl State {
    fn take_fault(&mut self, f: Fault) -> bool {
        if self.faults.front() == Some(&f) {
            self.faults.pop_front();
            true
        } else {
            false
        }
    }

    fn respond(&mut self, code: u16, tid: u32, params: Vec<u32>) {
        let tid = if self.take_fault(Fault::WrongTransaction) {
            tid.wrapping_add(7)
        } else {
            tid
        };
        let mut bytes = Params {
            kind: Kind::Response,
            code,
            transaction: tid,
            params,
        }
        .encode();
        if self.take_fault(Fault::TruncatedResponse) {
            bytes.truncate(8);
        }
        self.outbox.push_back((bytes, 0));
    }

    fn send_data(&mut self, code: u16, tid: u32, payload: &[u8]) {
        let mut c = crate::codec::data_header(code, tid, payload.len() as u64);
        if self.take_fault(Fault::HugeLength) {
            c.clear();
            Header {
                length: 0xFFFF_FFF0,
                kind: Kind::Data,
                code,
                transaction: tid,
            }
            .encode(&mut c);
        }
        c.extend_from_slice(payload);
        self.outbox.push_back((c, 0));
    }

    fn supported(&self) -> Vec<u16> {
        [
            op::GET_DEVICE_INFO,
            op::OPEN_SESSION,
            op::CLOSE_SESSION,
            op::GET_STORAGE_IDS,
            op::GET_STORAGE_INFO,
            op::GET_OBJECT_HANDLES,
            op::GET_OBJECT_INFO,
            op::GET_OBJECT,
            op::GET_THUMB,
            op::DELETE_OBJECT,
            op::SEND_OBJECT_INFO,
            op::SEND_OBJECT,
            op::MOVE_OBJECT,
            op::GET_PARTIAL_OBJECT,
            op::GET_OBJECT_PROP_VALUE,
            op::SET_OBJECT_PROP_VALUE,
            op::GET_OBJECT_PROP_LIST,
            op::GET_PARTIAL_OBJECT_64,
        ]
        .into_iter()
        .filter(|o| !self.refused.contains(o))
        .collect()
    }

    fn size(o: &Obj) -> u64 {
        o.reported.unwrap_or(o.data.len() as u64)
    }

    fn info(o: &Obj) -> ObjectInfo {
        ObjectInfo {
            storage: STORAGE,
            format: o.format,
            size: u32::try_from(Self::size(o)).unwrap_or(SIZE_UNKNOWN),
            parent: o.parent,
            name: o.name.clone(),
            created: o.modified,
            modified: o.modified,
        }
    }

    fn incoming(&mut self, bytes: &[u8]) {
        self.inbox.extend_from_slice(bytes);
        loop {
            let Ok(header) = Header::decode(&self.inbox) else {
                if self.inbox.len() >= HEADER {
                    self.inbox.clear();
                }
                return;
            };
            let len = header.length as usize;
            if header.length == LENGTH_UNKNOWN || len > MAX_IN {
                self.inbox.clear();
                return;
            }
            if self.inbox.len() < len {
                return;
            }
            let container: Vec<u8> = self.inbox.drain(..len).collect();
            match header.kind {
                Kind::Command => {
                    if let Ok(p) = Params::decode(&container) {
                        self.command(p);
                    }
                }
                Kind::Data => {
                    if let Some(p) = self.pending.take() {
                        self.with_data(p, container.get(HEADER..).unwrap_or_default());
                    }
                }
                _ => {}
            }
        }
    }

    fn command(&mut self, p: Params) {
        self.ops.push(p.code);
        if self.take_fault(Fault::Busy) {
            return self.respond(rc::DEVICE_BUSY, p.transaction, vec![]);
        }
        if matches!(
            p.code,
            op::SEND_OBJECT_INFO | op::SEND_OBJECT | op::SET_OBJECT_PROP_VALUE
        ) {
            self.pending = Some(p);
            return;
        }
        if !self.supported().contains(&p.code) {
            return self.respond(rc::OPERATION_NOT_SUPPORTED, p.transaction, vec![]);
        }
        let tid = p.transaction;
        let arg = |i: usize| p.params.get(i).copied().unwrap_or(0);
        match p.code {
            op::OPEN_SESSION => {
                if self.session {
                    return self.respond(rc::SESSION_ALREADY_OPEN, tid, vec![]);
                }
                self.session = true;
                self.respond(rc::OK, tid, vec![]);
            }
            op::CLOSE_SESSION => {
                self.session = false;
                self.respond(rc::OK, tid, vec![]);
            }
            op::GET_DEVICE_INFO => {
                let d = DeviceInfo {
                    vendor_extension: "microsoft.com: 1.0; android.com: 1.0;".into(),
                    operations: self.supported(),
                    events: vec![],
                    manufacturer: "Fake".into(),
                    model: "Fake Phone".into(),
                    version: "1.0".into(),
                    serial: "FAKE0001".into(),
                };
                self.send_data(p.code, tid, &d.encode());
                self.respond(rc::OK, tid, vec![]);
            }
            op::GET_STORAGE_IDS => {
                let mut w = Writer::default();
                w.array_u32(if self.locked { &[] } else { &[STORAGE] });
                self.send_data(p.code, tid, &w.out);
                self.respond(rc::OK, tid, vec![]);
            }
            op::GET_STORAGE_INFO => {
                if arg(0) != STORAGE {
                    return self.respond(rc::INVALID_STORAGE_ID, tid, vec![]);
                }
                let s = StorageInfo {
                    storage_type: 3,
                    filesystem: 2,
                    access: 0,
                    capacity: 64 << 30,
                    free: 32 << 30,
                    description: "Internal shared storage".into(),
                    label: String::new(),
                };
                self.send_data(p.code, tid, &s.encode());
                self.respond(rc::OK, tid, vec![]);
            }
            op::GET_OBJECT_HANDLES => {
                let parent = arg(2);
                if root(parent) != 0 && !self.objects.contains_key(&parent) {
                    return self.respond(rc::INVALID_PARENT_OBJECT, tid, vec![]);
                }
                let handles: Vec<u32> = self
                    .objects
                    .iter()
                    .filter(|(_, o)| parent == 0 || o.parent == root(parent))
                    .map(|(h, _)| *h)
                    .collect();
                let mut w = Writer::default();
                w.array_u32(&handles);
                self.send_data(p.code, tid, &w.out);
                self.respond(rc::OK, tid, vec![]);
            }
            op::GET_OBJECT_INFO => match self.objects.get(&arg(0)).map(Self::info) {
                Some(info) => {
                    self.send_data(p.code, tid, &info.encode());
                    self.respond(rc::OK, tid, vec![]);
                }
                None => self.respond(rc::INVALID_OBJECT_HANDLE, tid, vec![]),
            },
            op::GET_OBJECT_PROP_VALUE => {
                let Some(size) = self.objects.get(&arg(0)).map(Self::size) else {
                    return self.respond(rc::INVALID_OBJECT_HANDLE, tid, vec![]);
                };
                if arg(1) != u32::from(prop::OBJECT_SIZE) {
                    return self.respond(rc::OPERATION_NOT_SUPPORTED, tid, vec![]);
                }
                self.send_data(p.code, tid, &size.to_le_bytes());
                self.respond(rc::OK, tid, vec![]);
            }
            op::GET_OBJECT_PROP_LIST => {
                let parent = arg(0);
                if arg(4) != 1 || !self.objects.contains_key(&parent) {
                    return self.respond(rc::INVALID_OBJECT_HANDLE, tid, vec![]);
                }
                let mut entries = Vec::new();
                for (h, o) in self.objects.iter().filter(|(_, o)| o.parent == parent) {
                    let e = |code, value| PropEntry {
                        handle: *h,
                        code,
                        value,
                    };
                    entries.push(e(prop::STORAGE_ID, Value::Uint(u128::from(STORAGE))));
                    entries.push(e(prop::OBJECT_FORMAT, Value::Uint(u128::from(o.format))));
                    entries.push(e(prop::PARENT_OBJECT, Value::Uint(u128::from(o.parent))));
                    entries.push(e(prop::OBJECT_SIZE, Value::Uint(u128::from(Self::size(o)))));
                    entries.push(e(prop::OBJECT_FILE_NAME, Value::Str(o.name.clone())));
                    if let Some(m) = o.modified {
                        entries.push(e(prop::DATE_MODIFIED, Value::Str(format_date(m))));
                    }
                }
                // One property, or all of them.
                let wanted = arg(2);
                if wanted != special::ALL {
                    entries.retain(|e| u32::from(e.code) == wanted);
                }
                self.send_data(p.code, tid, &encode_prop_list(&entries));
                self.respond(rc::OK, tid, vec![]);
            }
            op::GET_OBJECT => match self.objects.get(&arg(0)).map(|o| o.data.clone()) {
                Some(data) => {
                    self.send_data(p.code, tid, &data);
                    self.respond(rc::OK, tid, vec![]);
                }
                None => self.respond(rc::INVALID_OBJECT_HANDLE, tid, vec![]),
            },
            op::GET_PARTIAL_OBJECT | op::GET_PARTIAL_OBJECT_64 => {
                let (offset, max) = if p.code == op::GET_PARTIAL_OBJECT {
                    (u64::from(arg(1)), arg(2))
                } else {
                    (u64::from(arg(1)) | (u64::from(arg(2)) << 32), arg(3))
                };
                let Some(data) = self.objects.get(&arg(0)).map(|o| o.data.clone()) else {
                    return self.respond(rc::INVALID_OBJECT_HANDLE, tid, vec![]);
                };
                let start = usize::try_from(offset)
                    .unwrap_or(usize::MAX)
                    .min(data.len());
                let end = start.saturating_add(max as usize).min(data.len());
                let part = data.get(start..end).unwrap_or_default();
                self.send_data(p.code, tid, part);
                self.respond(rc::OK, tid, vec![part.len() as u32]);
            }
            op::GET_THUMB => match self.objects.get(&arg(0)).map(|o| o.thumb.clone()) {
                Some(Some(t)) => {
                    self.send_data(p.code, tid, &t);
                    self.respond(rc::OK, tid, vec![]);
                }
                Some(None) => self.respond(NO_THUMBNAIL, tid, vec![]),
                None => self.respond(rc::INVALID_OBJECT_HANDLE, tid, vec![]),
            },
            op::DELETE_OBJECT => {
                let h = arg(0);
                if !self.objects.contains_key(&h) {
                    return self.respond(rc::INVALID_OBJECT_HANDLE, tid, vec![]);
                }
                let mut doomed = vec![h];
                let mut i = 0;
                while let Some(&d) = doomed.get(i) {
                    doomed.extend(
                        self.objects
                            .iter()
                            .filter(|(_, o)| o.parent == d)
                            .map(|(c, _)| *c),
                    );
                    i += 1;
                }
                for d in doomed {
                    self.objects.remove(&d);
                }
                self.respond(rc::OK, tid, vec![]);
            }
            op::MOVE_OBJECT => {
                let parent = root(arg(2));
                if parent != 0 && !self.objects.contains_key(&parent) {
                    return self.respond(rc::INVALID_PARENT_OBJECT, tid, vec![]);
                }
                match self.objects.get_mut(&arg(0)) {
                    Some(o) => {
                        o.parent = parent;
                        self.respond(rc::OK, tid, vec![]);
                    }
                    None => self.respond(rc::INVALID_OBJECT_HANDLE, tid, vec![]),
                }
            }
            _ => self.respond(rc::OPERATION_NOT_SUPPORTED, tid, vec![]),
        }
    }

    fn with_data(&mut self, p: Params, payload: &[u8]) {
        let tid = p.transaction;
        if !self.supported().contains(&p.code) {
            return self.respond(rc::OPERATION_NOT_SUPPORTED, tid, vec![]);
        }
        let arg = |i: usize| p.params.get(i).copied().unwrap_or(0);
        match p.code {
            op::SEND_OBJECT_INFO => {
                let Ok(info) = ObjectInfo::decode(payload) else {
                    return self.respond(rc::GENERAL_ERROR, tid, vec![]);
                };
                let parent = root(arg(1));
                if parent != 0 && !self.objects.contains_key(&parent) {
                    return self.respond(rc::INVALID_PARENT_OBJECT, tid, vec![]);
                }
                let h = self.next;
                self.next += 1;
                self.objects.insert(
                    h,
                    Obj {
                        parent,
                        format: info.format,
                        name: info.name,
                        modified: info.modified,
                        ..Obj::default()
                    },
                );
                // Like Android, the file exists from here on, empty until SendObject.
                self.sending = (info.format != format::ASSOCIATION).then_some(h);
                self.respond(rc::OK, tid, vec![STORAGE, arg(1), h]);
            }
            op::SEND_OBJECT => match self.sending.take() {
                Some(h) => {
                    if let Some(o) = self.objects.get_mut(&h) {
                        o.data = payload.to_vec();
                    }
                    self.respond(rc::OK, tid, vec![]);
                }
                None => self.respond(NO_VALID_OBJECT_INFO, tid, vec![]),
            },
            op::SET_OBJECT_PROP_VALUE => {
                let name = Reader::new(payload).string().unwrap_or_default();
                if arg(1) != u32::from(prop::OBJECT_FILE_NAME) || name.is_empty() {
                    return self.respond(rc::GENERAL_ERROR, tid, vec![]);
                }
                match self.objects.get_mut(&arg(0)) {
                    Some(o) => {
                        o.name = name;
                        self.respond(rc::OK, tid, vec![]);
                    }
                    None => self.respond(rc::INVALID_OBJECT_HANDLE, tid, vec![]),
                }
            }
            _ => self.respond(rc::OPERATION_NOT_SUPPORTED, tid, vec![]),
        }
    }
}

impl Transport for FakeTransport {
    fn send(&mut self, bytes: &[u8], _end: bool) -> Result<(), TransportError> {
        let mut s = lock(&self.state);
        if s.gone || s.take_fault(Fault::Disconnect) {
            s.gone = true;
            return Err(TransportError::Disconnected);
        }
        s.incoming(bytes);
        Ok(())
    }

    fn receive(&mut self, buf: &mut [u8]) -> Result<usize, TransportError> {
        let mut s = lock(&self.state);
        if s.gone {
            return Err(TransportError::Disconnected);
        }
        let Some((c, at)) = s.outbox.front_mut() else {
            return Err(TransportError::Timeout);
        };
        let n = buf.len().min(c.len().saturating_sub(*at));
        if let (Some(dst), Some(src)) = (buf.get_mut(..n), c.get(*at..*at + n)) {
            dst.copy_from_slice(src);
        }
        *at += n;
        if *at >= c.len() {
            s.outbox.pop_front();
        }
        Ok(n)
    }

    /// The fake MTP device never leaves answers from an earlier connection.
    fn discard_stale(&mut self, _quiet: std::time::Duration) {}

    fn listen(&mut self, sink: RawSink) {
        lock(&self.state).listener = Some(sink);
    }

    fn cancel(&mut self, _transaction: u32) -> Result<(), TransportError> {
        let mut s = lock(&self.state);
        if s.gone {
            return Err(TransportError::Disconnected);
        }
        s.cancels += 1;
        s.inbox.clear();
        s.outbox.clear();
        s.pending = None;
        Ok(())
    }
}
