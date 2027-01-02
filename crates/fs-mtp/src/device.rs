//! What the phone file system needs from a phone, whatever carries it: the MTP session over
//! USB (Linux, macOS) or Windows Portable Devices (Windows). Objects are named by [`Id`]: a
//! 32-bit handle on MTP, a string on Windows.

use std::io::{Read, Write};
use std::sync::Arc;

use crate::dataset::{Object, StorageInfo};
use crate::events::Sink;
use crate::ops::{op, rc, special};
use crate::session::{MtpError, NewFile, Session, Transport};

/// An object or storage on a phone.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Id {
    Handle(u32),
    Name(String),
}

/// One listed object.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub id: Id,
    pub name: String,
    pub dir: bool,
    pub size: Option<u64>,
    /// Unix seconds.
    pub modified: Option<i64>,
}

impl Item {
    pub fn is_dir(&self) -> bool {
        self.dir
    }
}

/// Where a new object goes: a storage and a folder in it (`None` = the storage's root).
#[derive(Clone, Copy, Debug)]
pub struct Place<'a> {
    pub storage: &'a Id,
    pub folder: Option<&'a Id>,
}

/// Stops the call a [`Device`] is blocked in, from another thread.
pub type Interrupt = Arc<dyn Fn() + Send + Sync>;

/// Called when the device answers part of a call, from whichever thread received it.
pub type Progress = Arc<dyn Fn() + Send + Sync>;

/// A connected phone. One call at a time (the caller holds it behind a mutex).
pub trait Device: Send {
    /// Report progress inside later calls to `hook` (devices with an [`Device::interrupter`]
    /// use it so a watchdog can tell a long call from a silent phone).
    fn set_progress(&mut self, hook: Progress) {
        let _ = hook;
    }

    /// How to stop a call in progress from another thread, when the device can: the call
    /// then fails with [`MtpError::Cancelled`] and the device stays usable. Without one, a
    /// transfer stops at its next buffer.
    fn interrupter(&self) -> Option<Interrupt> {
        None
    }

    /// Report what changes on the phone to `sink` from now on, where the device can tell.
    fn listen(&mut self, sink: Sink) {
        let _ = sink;
    }

    fn storages(&mut self) -> Result<Vec<(Id, StorageInfo)>, MtpError>;
    fn list(&mut self, place: Place<'_>) -> Result<Vec<Item>, MtpError>;
    /// [`list`](Device::list) that ends with [`MtpError::Cancelled`] at its next request once
    /// `stop` says so.
    fn list_until(
        &mut self,
        place: Place<'_>,
        stop: &dyn Fn() -> bool,
    ) -> Result<Vec<Item>, MtpError> {
        let _ = stop;
        self.list(place)
    }
    /// Whether [`ids`](Device::ids) and then a few [`items`](Device::items) at a time take no
    /// longer than one [`list`](Device::list).
    fn lists_in_parts(&self) -> bool {
        false
    }
    /// The ids of a folder's children, without their names: much cheaper than [`list`](Device::list).
    fn ids(&mut self, place: Place<'_>) -> Result<Vec<Id>, MtpError> {
        Ok(self.list(place)?.into_iter().map(|o| o.id).collect())
    }
    /// One object as [`list`](Device::list) gives it; `None` when it is gone or unusable.
    fn item(&mut self, id: &Id) -> Result<Option<Item>, MtpError>;
    /// Some objects as [`list`](Device::list) gives them, without those that are gone.
    fn items(&mut self, ids: &[Id]) -> Result<Vec<Item>, MtpError> {
        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            out.extend(self.item(id)?);
        }
        Ok(out)
    }
    /// Whether `download_range` works for an object of this size.
    fn ranges(&self, size: Option<u64>) -> bool;
    /// Whether a long read may be split into ranged parts (so other calls can go between
    /// them). Windows Portable Devices may not: each part would be a new stream that
    /// abandons the previous one mid-file, which has crashed the phone's driver.
    fn split_reads(&self) -> bool {
        true
    }
    /// The size of the largest file the device can read, when it has a limit. Windows
    /// Portable Devices stall on the first read of a file over 4 GiB, and the phone's driver
    /// crashes when that read is given up.
    fn read_limit(&self) -> Option<u64> {
        None
    }
    /// Read from `offset` to the end in one call.
    fn read_from(
        &mut self,
        id: &Id,
        offset: u64,
        sink: &mut dyn Write,
        cancel: &dyn Fn() -> bool,
    ) -> Result<u64, MtpError> {
        if offset == 0 {
            return self.download(id, sink, cancel);
        }
        let mut at = offset;
        loop {
            let n = self.download_range(id, at, u32::MAX, sink, cancel)?;
            at += n;
            if n < u64::from(u32::MAX) {
                return Ok(at - offset);
            }
        }
    }
    fn download(
        &mut self,
        id: &Id,
        sink: &mut dyn Write,
        cancel: &dyn Fn() -> bool,
    ) -> Result<u64, MtpError>;
    fn download_range(
        &mut self,
        id: &Id,
        offset: u64,
        len: u32,
        sink: &mut dyn Write,
        cancel: &dyn Fn() -> bool,
    ) -> Result<u64, MtpError>;
    fn thumbnail(&mut self, id: &Id) -> Result<Vec<u8>, MtpError>;
    fn create_folder(&mut self, place: Place<'_>, name: &str) -> Result<Id, MtpError>;
    /// Upload `len` bytes as a new file; a failed or cancelled upload leaves no file.
    fn upload(
        &mut self,
        place: Place<'_>,
        name: &str,
        len: u64,
        src: &mut dyn Read,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Id, MtpError>;
    fn delete(&mut self, id: &Id) -> Result<(), MtpError>;
    /// Delete folder `id` with everything in it in one request. `None`: not offered (the
    /// caller deletes item by item). Android deletes a folder's contents with it.
    fn delete_tree(&mut self, id: &Id) -> Option<Result<(), MtpError>> {
        let _ = id;
        None
    }
    fn rename(&mut self, id: &Id, name: &str) -> Result<(), MtpError>;
    fn move_to(&mut self, id: &Id, place: Place<'_>) -> Result<(), MtpError>;
}

fn handle(id: &Id) -> Result<u32, MtpError> {
    match id {
        Id::Handle(h) => Ok(*h),
        Id::Name(_) => Err(MtpError::Refused {
            op: 0,
            code: rc::INVALID_OBJECT_HANDLE,
        }),
    }
}

fn folder(place: Place<'_>) -> Result<(u32, u32), MtpError> {
    Ok((
        handle(place.storage)?,
        place.folder.map_or(Ok(special::ROOT), handle)?,
    ))
}

fn item(o: Object) -> Item {
    Item {
        dir: o.is_dir(),
        id: Id::Handle(o.handle),
        name: o.name,
        size: o.size,
        modified: o.modified,
    }
}

impl<T: Transport> Device for Session<T> {
    fn listen(&mut self, sink: Sink) {
        Session::listen(self, sink);
    }

    fn item(&mut self, id: &Id) -> Result<Option<Item>, MtpError> {
        let h = handle(id)?;
        let found = self.object_info(h).and_then(|info| {
            let mut o = info.object(h);
            if o.size.is_none() && !o.is_dir() {
                o.size = Some(self.size_of(h)?);
            }
            Ok(o)
        });
        match found {
            Ok(o) => Ok(Some(item(o))),
            Err(MtpError::Refused {
                code: rc::INVALID_OBJECT_HANDLE,
                ..
            }) => Ok(None),
            Err(e) => Err(e),
        }
    }

    fn storages(&mut self) -> Result<Vec<(Id, StorageInfo)>, MtpError> {
        Ok(Session::storages(self)?
            .into_iter()
            .map(|(id, info)| (Id::Handle(id), info))
            .collect())
    }

    fn list(&mut self, place: Place<'_>) -> Result<Vec<Item>, MtpError> {
        Device::list_until(self, place, &|| false)
    }

    fn list_until(
        &mut self,
        place: Place<'_>,
        stop: &dyn Fn() -> bool,
    ) -> Result<Vec<Item>, MtpError> {
        let (storage, parent) = folder(place)?;
        Ok(Session::list_until(self, storage, parent, stop)?
            .into_iter()
            .map(item)
            .collect())
    }

    fn ids(&mut self, place: Place<'_>) -> Result<Vec<Id>, MtpError> {
        let (storage, parent) = folder(place)?;
        Ok(Session::handles(self, storage, parent)?
            .into_iter()
            .map(Id::Handle)
            .collect())
    }

    fn ranges(&self, size: Option<u64>) -> bool {
        let d = self.device();
        d.supports(op::GET_PARTIAL_OBJECT_64)
            || (d.supports(op::GET_PARTIAL_OBJECT) && size.unwrap_or(u64::MAX) < 1 << 32)
    }

    fn download(
        &mut self,
        id: &Id,
        sink: &mut dyn Write,
        cancel: &dyn Fn() -> bool,
    ) -> Result<u64, MtpError> {
        Session::download(self, handle(id)?, sink, cancel)
    }

    fn download_range(
        &mut self,
        id: &Id,
        offset: u64,
        len: u32,
        sink: &mut dyn Write,
        cancel: &dyn Fn() -> bool,
    ) -> Result<u64, MtpError> {
        Session::download_range(self, handle(id)?, offset, len, sink, cancel)
    }

    fn thumbnail(&mut self, id: &Id) -> Result<Vec<u8>, MtpError> {
        Session::thumbnail(self, handle(id)?)
    }

    fn create_folder(&mut self, place: Place<'_>, name: &str) -> Result<Id, MtpError> {
        let (storage, parent) = folder(place)?;
        Session::create_folder(self, storage, parent, name).map(Id::Handle)
    }

    fn upload(
        &mut self,
        place: Place<'_>,
        name: &str,
        len: u64,
        src: &mut dyn Read,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Id, MtpError> {
        let (storage, parent) = folder(place)?;
        let file = NewFile {
            storage,
            parent,
            name,
            modified: None,
            len,
        };
        Session::upload(self, file, src, cancel).map(Id::Handle)
    }

    fn delete(&mut self, id: &Id) -> Result<(), MtpError> {
        Session::delete(self, handle(id)?)
    }

    fn delete_tree(&mut self, id: &Id) -> Option<Result<(), MtpError>> {
        Some(handle(id).and_then(|h| Session::delete(self, h)))
    }

    fn rename(&mut self, id: &Id, name: &str) -> Result<(), MtpError> {
        Session::rename(self, handle(id)?, name)
    }

    fn move_to(&mut self, id: &Id, place: Place<'_>) -> Result<(), MtpError> {
        let (storage, parent) = folder(place)?;
        Session::move_to(self, handle(id)?, storage, parent)
    }
}
