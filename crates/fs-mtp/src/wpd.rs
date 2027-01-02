//! Phones on Windows: a [`Device`] over Windows Portable Devices (`fm-winmtp`).
//!
//! Windows owns the phone's MTP interface, so here there is no session of our own: WPD
//! names objects by string ids and moves data through streams. The device key is the same
//! hash of `vid-pid-serial` as over USB, so a phone keeps its `mtp://` locations across
//! operating systems' views of it.

use std::io::{Read, Write};
use std::sync::Arc;

use fm_vfs::FmError;
use fm_winmtp as wpd;

use crate::dataset::StorageInfo;
use crate::device::{Device, Id, Interrupt, Item, Place, Progress};
use crate::events::{Event, Sink};
use crate::fs::{PhoneInfo, device_key, real_identity};
use crate::ops::rc;
use crate::session::{MtpError, TransportError};

/// Phones as WPD lists them, keyed like over USB: by the real serial, also when Windows
/// names a composite phone's MTP function by an instance id.
fn devices() -> Result<Vec<(String, wpd::PhoneDevice)>, wpd::Error> {
    let found = wpd::devices()?;
    let usb = if found.iter().any(|d| d.identity.contains('&')) {
        crate::usb::serial_identities()
    } else {
        Vec::new()
    };
    Ok(found
        .into_iter()
        .map(|d| (device_key(&real_identity(&d.identity, &usb)), d))
        .collect())
}

pub(crate) fn phones() -> Result<Vec<PhoneInfo>, FmError> {
    let found = devices().map_err(|e| FmError::backend("mtp", e.to_string()))?;
    let mut list: Vec<PhoneInfo> = found
        .into_iter()
        .map(|(key, d)| PhoneInfo { key, name: d.name })
        .collect();
    crate::fs::add_charging_only(&mut list);
    crate::fs::named(&list);
    Ok(list)
}

/// Open the phone whose key is `key`.
pub(crate) fn open(key: &str) -> Result<Box<dyn Device>, MtpError> {
    let found = devices().map_err(error)?;
    let (_, d) = found
        .into_iter()
        .find(|(k, _)| k == key)
        .ok_or(MtpError::Transport(TransportError::Disconnected))?;
    Ok(Box::new(Wpd(wpd::Device::open(&d.id).map_err(error)?)))
}

fn error(e: wpd::Error) -> MtpError {
    let refused = |code| MtpError::Refused { op: 0, code };
    match e {
        wpd::Error::Disconnected => MtpError::Transport(TransportError::Disconnected),
        wpd::Error::Busy => MtpError::Transport(TransportError::Busy(String::new())),
        wpd::Error::NotFound => refused(rc::INVALID_OBJECT_HANDLE),
        wpd::Error::AccessDenied => refused(rc::ACCESS_DENIED),
        wpd::Error::Unsupported => refused(rc::OPERATION_NOT_SUPPORTED),
        wpd::Error::Cancelled => MtpError::Cancelled,
        wpd::Error::Other(m) => MtpError::Transport(TransportError::Other(m)),
    }
}

fn name(id: &Id) -> Result<&str, MtpError> {
    match id {
        Id::Name(s) => Ok(s),
        Id::Handle(_) => Err(MtpError::Refused {
            op: 0,
            code: rc::INVALID_OBJECT_HANDLE,
        }),
    }
}

fn parent(place: Place<'_>) -> Result<&str, MtpError> {
    name(place.folder.unwrap_or(place.storage))
}

fn item(o: wpd::Object) -> Item {
    Item {
        id: Id::Name(o.id),
        name: o.name,
        dir: o.dir,
        size: o.size,
        modified: o.modified,
    }
}

struct Wpd(wpd::Device);

impl Device for Wpd {
    fn set_progress(&mut self, hook: Progress) {
        self.0.set_progress(hook);
    }

    fn interrupter(&self) -> Option<Interrupt> {
        let c = self.0.canceller();
        Some(Arc::new(move || c.cancel()))
    }

    fn listen(&mut self, sink: Sink) {
        self.0.listen(Arc::new(move |event| {
            sink(match event {
                wpd::Event::Listing => Event::Listing,
                wpd::Event::Object(id) => Event::Object(Id::Name(id)),
            });
        }));
    }

    fn item(&mut self, id: &Id) -> Result<Option<Item>, MtpError> {
        match self.0.object(name(id)?) {
            Ok(o) => Ok(o.map(item)),
            Err(wpd::Error::NotFound) => Ok(None),
            Err(e) => Err(error(e)),
        }
    }

    fn lists_in_parts(&self) -> bool {
        // Measured on a Pixel 7 (2027-01): 16 objects a request are as fast as 128.
        true
    }

    fn items(&mut self, ids: &[Id]) -> Result<Vec<Item>, MtpError> {
        let names = ids
            .iter()
            .map(|id| name(id).map(str::to_owned))
            .collect::<Result<Vec<_>, _>>()?;
        let found = self.0.objects(&names).map_err(error)?;
        Ok(found.into_iter().map(item).collect())
    }

    fn storages(&mut self) -> Result<Vec<(Id, StorageInfo)>, MtpError> {
        Ok(self
            .0
            .storages()
            .map_err(error)?
            .into_iter()
            .map(|s| {
                let info = StorageInfo {
                    access: u16::from(s.read_only),
                    capacity: s.capacity,
                    free: s.free,
                    description: s.name,
                    ..StorageInfo::default()
                };
                (Id::Name(s.id), info)
            })
            .collect())
    }

    fn list(&mut self, place: Place<'_>) -> Result<Vec<Item>, MtpError> {
        Ok(self
            .0
            .children(parent(place)?)
            .map_err(error)?
            .into_iter()
            .map(item)
            .collect())
    }

    fn ids(&mut self, place: Place<'_>) -> Result<Vec<Id>, MtpError> {
        Ok(self
            .0
            .child_ids(parent(place)?)
            .map_err(error)?
            .into_iter()
            .map(Id::Name)
            .collect())
    }

    fn ranges(&self, _: Option<u64>) -> bool {
        true
    }

    fn split_reads(&self) -> bool {
        false
    }

    fn read_limit(&self) -> Option<u64> {
        // Measured on a Pixel 7 (Windows 11, 2026-12): 4 285 585 705 bytes read fine, every
        // file over 4 GiB stalled and took the driver down.
        Some(u64::from(u32::MAX))
    }

    fn read_from(
        &mut self,
        id: &Id,
        offset: u64,
        sink: &mut dyn Write,
        cancel: &dyn Fn() -> bool,
    ) -> Result<u64, MtpError> {
        // One stream for the whole read; it seeks once, only when starting mid-file.
        self.0
            .read(name(id)?, offset, u64::MAX, sink, cancel)
            .map_err(error)
    }

    fn download(
        &mut self,
        id: &Id,
        sink: &mut dyn Write,
        cancel: &dyn Fn() -> bool,
    ) -> Result<u64, MtpError> {
        self.0
            .read(name(id)?, 0, u64::MAX, sink, cancel)
            .map_err(error)
    }

    fn download_range(
        &mut self,
        id: &Id,
        offset: u64,
        len: u32,
        sink: &mut dyn Write,
        cancel: &dyn Fn() -> bool,
    ) -> Result<u64, MtpError> {
        self.0
            .read(name(id)?, offset, u64::from(len), sink, cancel)
            .map_err(error)
    }

    fn thumbnail(&mut self, id: &Id) -> Result<Vec<u8>, MtpError> {
        Ok(self
            .0
            .thumbnail(name(id)?)
            .map_err(error)?
            .unwrap_or_default())
    }

    fn create_folder(&mut self, place: Place<'_>, folder: &str) -> Result<Id, MtpError> {
        self.0
            .create_folder(parent(place)?, folder)
            .map(Id::Name)
            .map_err(error)
    }

    fn upload(
        &mut self,
        place: Place<'_>,
        file: &str,
        len: u64,
        src: &mut dyn Read,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Id, MtpError> {
        self.0
            .upload(parent(place)?, file, len, src, cancel)
            .map(Id::Name)
            .map_err(error)
    }

    fn delete(&mut self, id: &Id) -> Result<(), MtpError> {
        self.0.delete(name(id)?).map_err(error)
    }

    fn delete_tree(&mut self, id: &Id) -> Option<Result<(), MtpError>> {
        Some(name(id).and_then(|n| self.0.delete_tree(n).map_err(error)))
    }

    fn rename(&mut self, id: &Id, to: &str) -> Result<(), MtpError> {
        self.0.rename(name(id)?, to).map_err(error)
    }

    fn move_to(&mut self, id: &Id, place: Place<'_>) -> Result<(), MtpError> {
        self.0.move_to(name(id)?, parent(place)?).map_err(error)
    }
}
