//! The MTP session: one transaction at a time over a [`Transport`].
//!
//! A transaction is a command container, an optional data phase in either direction and a
//! response container. Data phases stream through two fixed buffers of [`CHUNK`] bytes: a
//! download is written to the sink as each transfer arrives and an upload is read from its
//! source one chunk ahead, so nothing is held in memory and nothing is sized from what the
//! phone reports. Cancel is checked between transfers; it resets the transaction through the
//! transport and leaves the session usable.

use std::fmt;
use std::io::{ErrorKind, Read, Write};

use crate::codec::{DecodeError, HEADER, Header, Kind, MAX_DATASET, Params, Reader, Writer};
use crate::dataset::{
    DeviceInfo, Object, ObjectInfo, SIZE_UNKNOWN, StorageInfo, decode_prop_list, objects_from_props,
};
use crate::events::{RawSink, Sink, meaning};
use crate::ops::{format, op, prop, rc, special};

/// Size of one USB transfer in a data phase, and of each of the session's two buffers.
/// Large transfers keep the bus busy; the USB transport keeps several of them queued.
pub const CHUNK: usize = 1 << 20;

/// Largest thumbnail accepted from a phone.
pub const MAX_THUMB: usize = 4 << 20;

/// What the link to the device can fail with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TransportError {
    /// The device is gone (unplugged, or the link was reset).
    Disconnected,
    /// Another program holds the device; carries its name when known.
    Busy(String),
    /// The device did not answer in time.
    Timeout,
    /// Anything else, already worded for the user.
    Other(String),
}

impl fmt::Display for TransportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Disconnected => f.write_str("the phone was disconnected"),
            Self::Busy(by) if by.is_empty() => f.write_str("another program is using the phone"),
            Self::Busy(by) => write!(f, "{by} has the phone open"),
            Self::Timeout => f.write_str("the phone stopped responding"),
            Self::Other(m) => f.write_str(m),
        }
    }
}

/// The byte link to one device: bulk out, bulk in, and the class cancel request.
///
/// `receive` fills at most `buf.len()` bytes and returns at the end of a USB transfer, so a
/// container never shares a call with the next one. `send` is told when a container ends, so
/// a USB transport can add the zero-length packet a container needs when its length is a
/// multiple of the packet size.
pub trait Transport: Send {
    fn send(&mut self, bytes: &[u8], end_of_container: bool) -> Result<(), TransportError>;
    fn receive(&mut self, buf: &mut [u8]) -> Result<usize, TransportError>;
    /// Abort transaction `transaction` and wait until the device is ready for the next one.
    fn cancel(&mut self, transaction: u32) -> Result<(), TransportError>;
    /// Throw away whatever the device sent before this connection was made (an answer
    /// meant for an earlier program), waiting until it has been quiet for `quiet`. No
    /// default: a wrapper that forgot to pass it on would quietly skip it.
    fn discard_stale(&mut self, quiet: std::time::Duration);
    /// Pass the events the device sends from now on to `sink`, until this transport is
    /// dropped. A device without events keeps quiet. No default, like `discard_stale`.
    fn listen(&mut self, sink: RawSink);
}

/// What a session operation fails with.
#[derive(Debug)]
pub enum MtpError {
    Transport(TransportError),
    Decode(DecodeError),
    /// The device answered `code` to operation `op`.
    Refused {
        op: u16,
        code: u16,
    },
    Cancelled,
    /// The device broke the protocol.
    Protocol(&'static str),
    /// Reading the source or writing the destination on this computer failed.
    Io(std::io::Error),
}

impl MtpError {
    pub fn code(&self) -> Option<u16> {
        match self {
            Self::Refused { code, .. } => Some(*code),
            _ => None,
        }
    }
}

impl fmt::Display for MtpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Transport(e) => e.fmt(f),
            Self::Decode(e) => e.fmt(f),
            Self::Refused { code, .. } => f.write_str(describe(*code)),
            Self::Cancelled => f.write_str("cancelled"),
            Self::Protocol(what) => write!(f, "the phone answered out of turn ({what})"),
            Self::Io(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for MtpError {}

impl From<TransportError> for MtpError {
    fn from(e: TransportError) -> Self {
        Self::Transport(e)
    }
}

impl From<DecodeError> for MtpError {
    fn from(e: DecodeError) -> Self {
        Self::Decode(e)
    }
}

/// A response code in words.
pub fn describe(code: u16) -> &'static str {
    match code {
        rc::OPERATION_NOT_SUPPORTED => "the phone does not support this",
        rc::INVALID_OBJECT_HANDLE => "the file is no longer on the phone",
        rc::INVALID_STORAGE_ID | rc::STORE_NOT_AVAILABLE => "the phone's storage is not available",
        rc::STORE_FULL => "the phone's storage is full",
        rc::OBJECT_WRITE_PROTECTED | rc::STORE_READ_ONLY => "the phone's storage is read-only",
        rc::ACCESS_DENIED => "the phone refused access",
        rc::DEVICE_BUSY => "the phone is busy",
        rc::INVALID_PARENT_OBJECT => "the folder is no longer on the phone",
        rc::TRANSACTION_CANCELLED => "cancelled",
        _ => "the phone reported an error",
    }
}

/// Never cancelled.
/// The properties a listing asks for, one request each.
pub(crate) const LISTED: [u16; 5] = [
    prop::OBJECT_FILE_NAME,
    prop::OBJECT_FORMAT,
    prop::OBJECT_SIZE,
    prop::DATE_MODIFIED,
    prop::STORAGE_ID,
];

pub fn never() -> bool {
    false
}

enum Out<'a> {
    None,
    Bytes(&'a [u8]),
    Stream { src: &'a mut dyn Read, len: u64 },
}

enum In<'a> {
    None,
    /// Collect into memory, at most `cap` bytes.
    Collect {
        into: &'a mut Vec<u8>,
        cap: usize,
    },
    Sink(&'a mut dyn Write),
}

impl In<'_> {
    fn room(&self) -> Option<usize> {
        match self {
            Self::Collect { into, cap } => Some(cap.saturating_sub(into.len())),
            _ => None,
        }
    }

    fn put(&mut self, bytes: &[u8]) -> Result<(), MtpError> {
        match self {
            // Data nobody asked for is read and dropped (bounded by the transfer size).
            Self::None => Ok(()),
            Self::Collect { into, cap } => {
                if into.len() + bytes.len() > *cap {
                    return Err(DecodeError::TooLarge {
                        what: "answer",
                        len: into.len() + bytes.len(),
                    }
                    .into());
                }
                into.extend_from_slice(bytes);
                Ok(())
            }
            Self::Sink(w) => w.write_all(bytes).map_err(MtpError::Io),
        }
    }
}

/// Whether GetObjectPropList answers folder listings on this device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PropList {
    Untried,
    Works,
    Broken,
}

/// A file to upload: where it goes and what it is.
#[derive(Clone, Copy, Debug)]
pub struct NewFile<'a> {
    pub storage: u32,
    /// Folder handle, or [`special::ROOT`].
    pub parent: u32,
    pub name: &'a str,
    /// Unix seconds.
    pub modified: Option<i64>,
    pub len: u64,
}

/// One open MTP session.
pub struct Session<T: Transport> {
    transport: T,
    next: u32,
    device: DeviceInfo,
    prop_list: PropList,
    rx: Vec<u8>,
    tx: Vec<u8>,
}

impl<T: Transport> Session<T> {
    /// Open a session (closing a stale one the device still holds) and read the device info.
    pub fn open(transport: T) -> Result<Self, MtpError> {
        let mut s = Self {
            transport,
            next: 0,
            device: DeviceInfo::default(),
            prop_list: PropList::Untried,
            rx: vec![0; CHUNK],
            tx: vec![0; CHUNK],
        };
        match s.simple(op::OPEN_SESSION, &[1]) {
            Err(MtpError::Refused {
                code: rc::SESSION_ALREADY_OPEN,
                ..
            }) => {
                s.simple(op::CLOSE_SESSION, &[])?;
                s.simple(op::OPEN_SESSION, &[1])?;
            }
            other => {
                other?;
            }
        }
        let bytes = s.collect(op::GET_DEVICE_INFO, &[], MAX_DATASET)?;
        s.device = DeviceInfo::decode(&bytes)?;
        if !s.device.supports(op::GET_OBJECT_PROP_LIST) {
            s.prop_list = PropList::Broken;
        }
        Ok(s)
    }

    pub fn device(&self) -> &DeviceInfo {
        &self.device
    }

    /// Report the phone's events to `sink` from now on.
    pub fn listen(&mut self, sink: Sink) {
        self.transport.listen(Box::new(move |event| {
            if let Some(event) = meaning(event) {
                sink(event);
            }
        }));
    }

    /// End the session. Errors are ignored: the device may already be gone.
    pub fn close(mut self) {
        let _ = self.simple(op::CLOSE_SESSION, &[]);
    }

    /// Storage ids and their info, in the device's order.
    pub fn storages(&mut self) -> Result<Vec<(u32, StorageInfo)>, MtpError> {
        let bytes = self.collect(op::GET_STORAGE_IDS, &[], MAX_DATASET)?;
        let ids = Reader::new(&bytes).array_u32()?;
        let mut out = Vec::with_capacity(ids.len().min(64));
        for id in ids.into_iter().take(64) {
            let info = self.collect(op::GET_STORAGE_INFO, &[id], MAX_DATASET)?;
            out.push((id, StorageInfo::decode(&info)?));
        }
        Ok(out)
    }

    /// The children of `parent` ([`special::ROOT`] for the storage root).
    ///
    /// Folders below the root are listed with one GetObjectPropList request when the device
    /// supports it (one round trip for any number of files); otherwise, and for the root,
    /// with GetObjectHandles and one GetObjectInfo per child. Sizes of 4 GiB and more are
    /// completed with the 64-bit size property.
    pub fn list(&mut self, storage: u32, parent: u32) -> Result<Vec<Object>, MtpError> {
        self.list_until(storage, parent, &|| false)
    }

    /// [`list`](Self::list) that ends with [`MtpError::Cancelled`] before its next request
    /// once `stop` says so.
    pub fn list_until(
        &mut self,
        storage: u32,
        parent: u32,
        stop: &dyn Fn() -> bool,
    ) -> Result<Vec<Object>, MtpError> {
        let mut objects = None;
        if parent != special::ROOT && self.prop_list != PropList::Broken {
            match self.list_props(parent, stop) {
                Ok(list) => {
                    self.prop_list = PropList::Works;
                    objects = Some(list);
                }
                Err(MtpError::Refused { code, .. })
                    if self.prop_list == PropList::Untried && code != rc::INVALID_OBJECT_HANDLE =>
                {
                    self.prop_list = PropList::Broken;
                }
                Err(e) => return Err(e),
            }
        }
        let mut objects = match objects {
            Some(list) => list,
            None => self.list_each(storage, parent, stop)?,
        };
        for o in &mut objects {
            if o.size.is_none() && !o.is_dir() {
                o.size = Some(self.size_of(o.handle)?);
            }
        }
        Ok(objects)
    }

    /// One request per property we use, for all children at once: asking for every
    /// property makes Android look each file up in its media database (about 4 ms a file on
    /// a Pixel 7); these few come from the file itself.
    fn list_props(
        &mut self,
        parent: u32,
        stop: &dyn Fn() -> bool,
    ) -> Result<Vec<Object>, MtpError> {
        let mut props = Vec::new();
        for code in LISTED {
            if stop() {
                return Err(MtpError::Cancelled);
            }
            let bytes = self.collect(
                op::GET_OBJECT_PROP_LIST,
                &[parent, 0, u32::from(code), 0, 1],
                MAX_DATASET,
            )?;
            props.extend(decode_prop_list(&bytes)?);
        }
        let mut objects = objects_from_props(&props);
        for o in &mut objects {
            o.parent = parent;
        }
        Ok(objects.into_iter().filter(|o| o.handle != parent).collect())
    }

    /// The handles of a folder's children, in one request.
    pub fn handles(&mut self, storage: u32, parent: u32) -> Result<Vec<u32>, MtpError> {
        let bytes = self.collect(op::GET_OBJECT_HANDLES, &[storage, 0, parent], MAX_DATASET)?;
        Ok(Reader::new(&bytes).array_u32()?)
    }

    fn list_each(
        &mut self,
        storage: u32,
        parent: u32,
        stop: &dyn Fn() -> bool,
    ) -> Result<Vec<Object>, MtpError> {
        let handles = self.handles(storage, parent)?;
        let mut out = Vec::with_capacity(handles.len().min(4096));
        for h in handles {
            if stop() {
                return Err(MtpError::Cancelled);
            }
            match self.object_info(h) {
                Ok(info) => out.push(info.object(h)),
                // Removed between the two requests: skip it.
                Err(MtpError::Refused {
                    code: rc::INVALID_OBJECT_HANDLE,
                    ..
                }) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(out)
    }

    pub fn object_info(&mut self, handle: u32) -> Result<ObjectInfo, MtpError> {
        let bytes = self.collect(op::GET_OBJECT_INFO, &[handle], MAX_DATASET)?;
        Ok(ObjectInfo::decode(&bytes)?)
    }

    /// The 64-bit size property.
    pub fn size_of(&mut self, handle: u32) -> Result<u64, MtpError> {
        let bytes = self.collect(
            op::GET_OBJECT_PROP_VALUE,
            &[handle, u32::from(prop::OBJECT_SIZE)],
            8,
        )?;
        Ok(Reader::new(&bytes).u64()?)
    }

    /// Stream a whole object into `sink`; returns the bytes written.
    pub fn download(
        &mut self,
        handle: u32,
        sink: &mut dyn Write,
        cancel: &dyn Fn() -> bool,
    ) -> Result<u64, MtpError> {
        let mut counted = Counted { inner: sink, n: 0 };
        self.transact(
            op::GET_OBJECT,
            &[handle],
            Out::None,
            In::Sink(&mut counted),
            cancel,
        )?;
        Ok(counted.n)
    }

    /// Stream up to `len` bytes from `offset` into `sink`; returns the bytes written. Uses
    /// the 64-bit partial read where the device has it, else the 32-bit one (offsets below
    /// 4 GiB only).
    pub fn download_range(
        &mut self,
        handle: u32,
        offset: u64,
        len: u32,
        sink: &mut dyn Write,
        cancel: &dyn Fn() -> bool,
    ) -> Result<u64, MtpError> {
        let mut counted = Counted { inner: sink, n: 0 };
        if self.device.supports(op::GET_PARTIAL_OBJECT_64) {
            let params = [handle, offset as u32, (offset >> 32) as u32, len];
            self.transact(
                op::GET_PARTIAL_OBJECT_64,
                &params,
                Out::None,
                In::Sink(&mut counted),
                cancel,
            )?;
        } else {
            let low = u32::try_from(offset).map_err(|_| MtpError::Refused {
                op: op::GET_PARTIAL_OBJECT,
                code: rc::OPERATION_NOT_SUPPORTED,
            })?;
            self.transact(
                op::GET_PARTIAL_OBJECT,
                &[handle, low, len],
                Out::None,
                In::Sink(&mut counted),
                cancel,
            )?;
        }
        Ok(counted.n)
    }

    /// The device's thumbnail of an object (a small JPEG for photos).
    pub fn thumbnail(&mut self, handle: u32) -> Result<Vec<u8>, MtpError> {
        self.collect(op::GET_THUMB, &[handle], MAX_THUMB)
    }

    /// Create a folder; returns its handle.
    pub fn create_folder(
        &mut self,
        storage: u32,
        parent: u32,
        name: &str,
    ) -> Result<u32, MtpError> {
        let info = ObjectInfo {
            storage,
            format: format::ASSOCIATION,
            size: 0,
            parent,
            name: name.to_owned(),
            created: None,
            modified: None,
        };
        self.send_info(storage, parent, &info)
    }

    /// Upload `len` bytes from `src` as a new file; returns its handle. The handle comes
    /// from the SendObjectInfo answer: no listing afterwards. On failure or cancel the
    /// half-written file is deleted.
    pub fn upload(
        &mut self,
        file: NewFile<'_>,
        src: &mut dyn Read,
        cancel: &dyn Fn() -> bool,
    ) -> Result<u32, MtpError> {
        let NewFile {
            storage,
            parent,
            name,
            modified,
            len,
        } = file;
        let info = ObjectInfo {
            storage,
            format: format::UNDEFINED,
            size: u32::try_from(len).unwrap_or(SIZE_UNKNOWN),
            parent,
            name: name.to_owned(),
            created: None,
            modified,
        };
        let handle = self.send_info(storage, parent, &info)?;
        let sent = self.transact(
            op::SEND_OBJECT,
            &[],
            Out::Stream { src, len },
            In::None,
            cancel,
        );
        if let Err(e) = sent {
            // Best effort: the session may be gone with the device.
            let _ = self.delete(handle);
            return Err(e);
        }
        Ok(handle)
    }

    fn send_info(&mut self, storage: u32, parent: u32, info: &ObjectInfo) -> Result<u32, MtpError> {
        let bytes = info.encode();
        let params = self.transact(
            op::SEND_OBJECT_INFO,
            &[storage, parent],
            Out::Bytes(&bytes),
            In::None,
            &never,
        )?;
        params
            .get(2)
            .copied()
            .ok_or(MtpError::Protocol("no handle for the new file"))
    }

    /// Delete an object (folders with their contents).
    pub fn delete(&mut self, handle: u32) -> Result<(), MtpError> {
        self.simple(op::DELETE_OBJECT, &[handle, 0]).map(|_| ())
    }

    /// Rename an object in place.
    pub fn rename(&mut self, handle: u32, name: &str) -> Result<(), MtpError> {
        let mut w = Writer::default();
        w.string(name);
        self.transact(
            op::SET_OBJECT_PROP_VALUE,
            &[handle, u32::from(prop::OBJECT_FILE_NAME)],
            Out::Bytes(&w.out),
            In::None,
            &never,
        )
        .map(|_| ())
    }

    /// Move an object to another folder (on the phone, no data copied).
    pub fn move_to(&mut self, handle: u32, storage: u32, parent: u32) -> Result<(), MtpError> {
        self.simple(op::MOVE_OBJECT, &[handle, storage, parent])
            .map(|_| ())
    }

    fn simple(&mut self, code: u16, params: &[u32]) -> Result<Vec<u32>, MtpError> {
        self.transact(code, params, Out::None, In::None, &never)
    }

    fn collect(&mut self, code: u16, params: &[u32], cap: usize) -> Result<Vec<u8>, MtpError> {
        let mut into = Vec::new();
        self.transact(
            code,
            params,
            Out::None,
            In::Collect {
                into: &mut into,
                cap,
            },
            &never,
        )?;
        Ok(into)
    }

    fn transaction_id(&mut self, code: u16) -> u32 {
        // OpenSession is transaction 0; the rest count from 1 and skip the reserved values.
        if code == op::OPEN_SESSION {
            self.next = 1;
            return 0;
        }
        let id = self.next;
        self.next = match self.next.wrapping_add(1) {
            0 | 0xFFFF_FFFF => 1,
            n => n,
        };
        id
    }

    fn transact(
        &mut self,
        code: u16,
        params: &[u32],
        out: Out<'_>,
        mut sink: In<'_>,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Vec<u32>, MtpError> {
        let tid = self.transaction_id(code);
        let command = Params {
            kind: Kind::Command,
            code,
            transaction: tid,
            params: params.to_vec(),
        };
        self.transport.send(&command.encode(), true)?;
        match out {
            Out::None => {}
            Out::Bytes(bytes) => {
                let mut c = crate::codec::data_header(code, tid, bytes.len() as u64);
                c.extend_from_slice(bytes);
                self.transport.send(&c, true)?;
            }
            Out::Stream { src, len } => self.send_stream(code, tid, src, len, cancel)?,
        }
        self.receive(code, tid, &mut sink, cancel)
    }

    fn send_stream(
        &mut self,
        code: u16,
        tid: u32,
        src: &mut dyn Read,
        len: u64,
        cancel: &dyn Fn() -> bool,
    ) -> Result<(), MtpError> {
        let header = crate::codec::data_header(code, tid, len);
        let mut fill = header.len();
        if let Some(dst) = self.tx.get_mut(..fill) {
            dst.copy_from_slice(&header);
        }
        let mut read = 0u64;
        loop {
            while fill < CHUNK && read < len {
                let want = (CHUNK - fill).min(usize::try_from(len - read).unwrap_or(CHUNK));
                let Some(dst) = self.tx.get_mut(fill..fill + want) else {
                    break;
                };
                match src.read(dst) {
                    Ok(0) => break,
                    Ok(n) => {
                        fill += n;
                        read += n as u64;
                    }
                    Err(e) if e.kind() == ErrorKind::Interrupted => {}
                    Err(e) => {
                        let _ = self.transport.cancel(tid);
                        return Err(MtpError::Io(e));
                    }
                }
            }
            let short = read < len && fill < CHUNK;
            if short {
                // The source ended before the length we announced.
                let _ = self.transport.cancel(tid);
                return Err(MtpError::Io(std::io::Error::new(
                    ErrorKind::UnexpectedEof,
                    "the file got shorter while it was being copied",
                )));
            }
            let last = read == len;
            let chunk = self.tx.get(..fill).unwrap_or_default();
            self.transport.send(chunk, last)?;
            fill = 0;
            if last {
                return Ok(());
            }
            if cancel() {
                self.transport.cancel(tid)?;
                return Err(MtpError::Cancelled);
            }
        }
    }

    fn receive(
        &mut self,
        code: u16,
        tid: u32,
        sink: &mut In<'_>,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Vec<u32>, MtpError> {
        let mut had_data = false;
        // The sink stopped taking data (a reader dropped early): the data phase was read
        // to its end and thrown away, and this is reported once the response is in.
        let mut refused: Option<MtpError> = None;
        loop {
            let n = self.transport.receive(&mut self.rx)?;
            if n == 0 {
                // The zero-length packet that ended the previous container.
                continue;
            }
            let first = self.rx.get(..n).unwrap_or_default();
            let header = Header::decode(first)?;
            if header.transaction != tid {
                return Err(MtpError::Protocol("an answer to another request"));
            }
            match header.kind {
                Kind::Response => {
                    let p = Params::decode(first)?;
                    if let Some(e) = refused {
                        return Err(e);
                    }
                    return if p.code == rc::OK {
                        Ok(p.params)
                    } else {
                        Err(MtpError::Refused {
                            op: code,
                            code: p.code,
                        })
                    };
                }
                Kind::Data if !had_data => {
                    had_data = true;
                    refused = self.receive_data(header, n, tid, sink, cancel)?;
                }
                _ => return Err(MtpError::Protocol("an unexpected container")),
            }
        }
    }

    fn receive_data(
        &mut self,
        header: Header,
        first: usize,
        tid: u32,
        sink: &mut In<'_>,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Option<MtpError>, MtpError> {
        let known = header.payload_len();
        if let (Some(len), Some(room)) = (known, sink.room())
            && len > room as u64
        {
            let _ = self.transport.cancel(tid);
            return Err(DecodeError::TooLarge {
                what: "answer",
                len: usize::try_from(len).unwrap_or(usize::MAX),
            }
            .into());
        }
        let mut n = first;
        let mut total = 0u64;
        let mut refused: Option<MtpError> = None;
        let mut body = self.rx.get(HEADER..n).unwrap_or_default();
        loop {
            total += body.len() as u64;
            if known.is_some_and(|len| total > len) {
                let _ = self.transport.cancel(tid);
                return Err(MtpError::Protocol("more data than announced"));
            }
            // A sink that stops taking data does not cancel the transfer: Android phones
            // (a Pixel 7) stop answering after a class cancel until they are reconnected.
            // The rest is read and dropped; reads ask for at most a part at a time.
            if refused.is_none()
                && let Err(e) = sink.put(body)
            {
                refused = Some(e);
            }
            let done = match known {
                Some(len) => total == len,
                // Unknown length (4 GiB and more) ends with a short transfer.
                None => n < self.rx.len(),
            };
            if done {
                return Ok(refused);
            }
            if cancel() {
                self.transport.cancel(tid)?;
                return Err(MtpError::Cancelled);
            }
            n = self.transport.receive(&mut self.rx)?;
            if n == 0 && known.is_some() {
                return Err(MtpError::Protocol("incomplete data"));
            }
            body = self.rx.get(..n).unwrap_or_default();
        }
    }
}

struct Counted<'a> {
    inner: &'a mut dyn Write,
    n: u64,
}

impl Write for Counted<'_> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let n = self.inner.write(buf)?;
        self.n += n as u64;
        Ok(n)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;
    use crate::fake::{FakeDevice, Fault};

    fn open(dev: &FakeDevice) -> Session<crate::fake::FakeTransport> {
        match Session::open(dev.transport()) {
            Ok(s) => s,
            Err(e) => panic!("open: {e}"),
        }
    }

    fn names(list: &[Object]) -> Vec<String> {
        let mut v: Vec<String> = list.iter().map(|o| o.name.clone()).collect();
        v.sort();
        v
    }

    #[test]
    fn opens_and_lists_storages() {
        let dev = FakeDevice::new();
        let mut s = open(&dev);
        assert_eq!(s.device().model, "Fake Phone");
        let st = s.storages().unwrap_or_default();
        assert_eq!(st.len(), 1);
        assert_eq!(st[0].1.description, "Internal shared storage");
    }

    #[test]
    fn a_stale_session_is_closed_and_reopened() {
        let dev = FakeDevice::new();
        let first = open(&dev);
        drop(first); // never closed: the device still has a session open
        let mut s = open(&dev);
        assert!(s.storages().is_ok());
    }

    #[test]
    fn folders_list_with_one_property_list_request() {
        let dev = FakeDevice::new();
        let dcim = dev.add_folder(0, "DCIM");
        for i in 0..300 {
            dev.add_file(dcim, &format!("IMG_{i:04}.jpg"), b"jpeg");
        }
        let mut s = open(&dev);
        let storage = dev.storage();
        let root = s.list(storage, special::ROOT).unwrap_or_default();
        assert_eq!(names(&root), ["DCIM"]);
        assert!(root[0].is_dir());
        dev.clear_ops();
        let photos = s.list(storage, dcim).unwrap_or_default();
        assert_eq!(photos.len(), 300);
        assert_eq!(photos[0].size, Some(4));
        assert_eq!(
            dev.ops(),
            [op::GET_OBJECT_PROP_LIST; LISTED.len()],
            "one request per property, for 300 files at once"
        );
    }

    #[test]
    fn without_property_lists_it_falls_back_once() {
        let dev = FakeDevice::new();
        dev.refuse(op::GET_OBJECT_PROP_LIST);
        let a = dev.add_folder(0, "Music");
        dev.add_file(a, "song.mp3", b"abc");
        let b = dev.add_folder(a, "Album");
        let mut s = open(&dev);
        let storage = dev.storage();
        assert_eq!(
            names(&s.list(storage, a).unwrap_or_default()),
            ["Album", "song.mp3"]
        );
        dev.clear_ops();
        assert!(s.list(storage, b).unwrap_or_default().is_empty());
        assert!(
            !dev.ops().contains(&op::GET_OBJECT_PROP_LIST),
            "not tried again"
        );
    }

    #[test]
    fn huge_sizes_come_from_the_size_property() {
        let dev = FakeDevice::new();
        dev.refuse(op::GET_OBJECT_PROP_LIST);
        let f = dev.add_file(0, "movie.mp4", b"x");
        dev.report_size(f, 6 << 30);
        let mut s = open(&dev);
        let list = s.list(dev.storage(), special::ROOT).unwrap_or_default();
        assert_eq!(list[0].size, Some(6 << 30));
    }

    #[test]
    fn upload_then_download_round_trips() {
        let dev = FakeDevice::new();
        let mut s = open(&dev);
        let data: Vec<u8> = (0..(3 * CHUNK + 17)).map(|i| (i % 251) as u8).collect();
        let h = s
            .upload(
                NewFile {
                    storage: dev.storage(),
                    parent: special::ROOT,
                    name: "big.bin",
                    modified: Some(1_700_000_000),
                    len: data.len() as u64,
                },
                &mut data.as_slice(),
                &never,
            )
            .unwrap_or_default();
        assert_eq!(dev.data(h).as_deref(), Some(data.as_slice()));
        let mut back = Vec::new();
        let n = s.download(h, &mut back, &never).unwrap_or_default();
        assert_eq!(n, data.len() as u64);
        assert_eq!(back, data);
        let mut part = Vec::new();
        s.download_range(h, CHUNK as u64 + 5, 10, &mut part, &never)
            .unwrap_or_default();
        assert_eq!(part, data[CHUNK + 5..CHUNK + 15]);
    }

    #[test]
    fn ranges_fall_back_to_32_bit_partial_reads() {
        let dev = FakeDevice::new();
        dev.refuse(op::GET_PARTIAL_OBJECT_64);
        let f = dev.add_file(0, "a.txt", b"0123456789");
        let mut s = open(&dev);
        let mut part = Vec::new();
        s.download_range(f, 3, 4, &mut part, &never)
            .unwrap_or_default();
        assert_eq!(part, b"3456");
        assert!(dev.ops().contains(&op::GET_PARTIAL_OBJECT));
        assert!(s.download_range(f, 5 << 30, 4, &mut part, &never).is_err());
    }

    #[test]
    fn folders_rename_move_and_delete() {
        let dev = FakeDevice::new();
        let mut s = open(&dev);
        let st = dev.storage();
        let a = s.create_folder(st, special::ROOT, "A").unwrap_or_default();
        let b = s.create_folder(st, a, "B").unwrap_or_default();
        let f = s
            .upload(
                NewFile {
                    storage: st,
                    parent: b,
                    name: "f.txt",
                    modified: None,
                    len: 2,
                },
                &mut &b"hi"[..],
                &never,
            )
            .unwrap_or_default();
        assert!(s.rename(f, "g.txt").is_ok());
        assert!(s.move_to(f, st, a).is_ok());
        assert_eq!(names(&s.list(st, a).unwrap_or_default()), ["B", "g.txt"]);
        assert!(s.delete(a).is_ok());
        assert!(s.list(st, special::ROOT).unwrap_or_default().is_empty());
        assert!(!dev.exists(f), "contents go with the folder");
        let gone = s.delete(f);
        assert_eq!(
            gone.err().and_then(|e| e.code()),
            Some(rc::INVALID_OBJECT_HANDLE)
        );
    }

    #[test]
    fn a_cancelled_upload_leaves_no_file_and_the_session_works() {
        let dev = FakeDevice::new();
        let mut s = open(&dev);
        let data = vec![7u8; 4 * CHUNK];
        let calls = Cell::new(0);
        let cancel = || {
            calls.set(calls.get() + 1);
            calls.get() > 1
        };
        let r = s.upload(
            NewFile {
                storage: dev.storage(),
                parent: special::ROOT,
                name: "half.bin",
                modified: None,
                len: data.len() as u64,
            },
            &mut data.as_slice(),
            &cancel,
        );
        assert!(matches!(r, Err(MtpError::Cancelled)));
        assert!(
            s.list(dev.storage(), special::ROOT)
                .unwrap_or_default()
                .is_empty()
        );
    }

    #[test]
    fn a_cancelled_download_keeps_the_session() {
        let dev = FakeDevice::new();
        let f = dev.add_file(0, "big", &vec![1u8; 3 * CHUNK]);
        let mut s = open(&dev);
        let mut sink = Vec::new();
        let r = s.download(f, &mut sink, &|| true);
        assert!(matches!(r, Err(MtpError::Cancelled)));
        assert!(sink.len() <= CHUNK);
        assert_eq!(
            s.list(dev.storage(), special::ROOT)
                .unwrap_or_default()
                .len(),
            1
        );
    }

    #[test]
    fn a_source_that_shrinks_is_an_error_not_a_short_file() {
        let dev = FakeDevice::new();
        let mut s = open(&dev);
        let r = s.upload(
            NewFile {
                storage: dev.storage(),
                parent: special::ROOT,
                name: "x",
                modified: None,
                len: 10,
            },
            &mut &b"abc"[..],
            &never,
        );
        assert!(matches!(r, Err(MtpError::Io(_))));
        assert!(
            s.list(dev.storage(), special::ROOT)
                .unwrap_or_default()
                .is_empty()
        );
    }

    #[test]
    fn thumbnails_come_from_the_device() {
        let dev = FakeDevice::new();
        let f = dev.add_file(0, "IMG.jpg", &vec![0u8; 2 * CHUNK]);
        dev.set_thumb(f, b"small jpeg");
        let mut s = open(&dev);
        dev.clear_ops();
        assert_eq!(s.thumbnail(f).unwrap_or_default(), b"small jpeg");
        assert_eq!(dev.ops(), [op::GET_THUMB], "no full download");
    }

    #[test]
    fn hostile_answers_fail_cleanly() {
        let dev = FakeDevice::new();
        let mut s = open(&dev);
        dev.fault(Fault::HugeLength);
        assert!(matches!(
            s.storages(),
            Err(MtpError::Decode(DecodeError::TooLarge { .. }))
        ));
        assert!(s.storages().is_ok(), "the session survives");
        dev.fault(Fault::TruncatedResponse);
        assert!(matches!(s.storages(), Err(MtpError::Decode(_))));
        dev.fault(Fault::WrongTransaction);
        assert!(matches!(s.storages(), Err(MtpError::Protocol(_))));
        dev.fault(Fault::Busy);
        assert_eq!(
            s.storages().err().and_then(|e| e.code()),
            Some(rc::DEVICE_BUSY)
        );
        dev.fault(Fault::Disconnect);
        assert!(matches!(
            s.storages(),
            Err(MtpError::Transport(TransportError::Disconnected))
        ));
    }
}
