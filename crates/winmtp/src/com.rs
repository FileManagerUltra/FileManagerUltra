//! The Windows Portable Devices COM calls: the only module of this crate allowed to use
//! `unsafe`.
//!
//! Invariants every block relies on:
//! - COM is initialised on the calling thread ([`com`]) before any COM call.
//! - Strings passed in are owned, NUL-terminated UTF-16 buffers (`wide`) that outlive the
//!   call. Strings WPD returns are allocated with `CoTaskMemAlloc`; [`take`] reads them with a
//!   length cap and frees them exactly once.
//! - Buffers handed to `IStream::Read`/`Write` are owned `Vec<u8>`s, and the length passed is
//!   never more than the buffer's.
//! - PROPVARIANTs built here own their string (allocated with `CoTaskMemAlloc`) and are cleared
//!   with `PropVariantClear` after use; ones WPD fills are read by type tag and cleared.
//! - The device is created through the free-threaded marshaler (`PortableDeviceFTM`), so its
//!   interfaces may be used from any thread in the multithreaded apartment; the owner
//!   serialises calls.
#![allow(unsafe_code)]

use std::cell::Cell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::io::{Read, Write};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use windows::Win32::Devices::PortableDevices::{
    IPortableDevice, IPortableDeviceContent, IPortableDeviceDataStream,
    IPortableDeviceEventCallback, IPortableDeviceEventCallback_Impl, IPortableDeviceKeyCollection,
    IPortableDeviceManager, IPortableDevicePropVariantCollection, IPortableDeviceProperties,
    IPortableDevicePropertiesBulk, IPortableDevicePropertiesBulkCallback,
    IPortableDevicePropertiesBulkCallback_Impl, IPortableDeviceResources, IPortableDeviceValues,
    IPortableDeviceValuesCollection, PortableDeviceFTM, PortableDeviceKeyCollection,
    PortableDeviceManager, PortableDevicePropVariantCollection, PortableDeviceValues,
    WPD_CLIENT_MAJOR_VERSION, WPD_CLIENT_MINOR_VERSION, WPD_CLIENT_NAME, WPD_CLIENT_REVISION,
    WPD_CLIENT_SECURITY_QUALITY_OF_SERVICE, WPD_CONTENT_TYPE_FOLDER,
    WPD_CONTENT_TYPE_FUNCTIONAL_OBJECT, WPD_CONTENT_TYPE_GENERIC_FILE, WPD_DEVICE_OBJECT_ID,
    WPD_EVENT_OBJECT_ADDED, WPD_EVENT_OBJECT_REMOVED, WPD_EVENT_OBJECT_UPDATED,
    WPD_EVENT_PARAMETER_EVENT_ID, WPD_FUNCTIONAL_CATEGORY_STORAGE, WPD_FUNCTIONAL_OBJECT_CATEGORY,
    WPD_OBJECT_CONTENT_TYPE, WPD_OBJECT_DATE_MODIFIED, WPD_OBJECT_FORMAT,
    WPD_OBJECT_FORMAT_UNSPECIFIED, WPD_OBJECT_ID, WPD_OBJECT_NAME, WPD_OBJECT_ORIGINAL_FILE_NAME,
    WPD_OBJECT_PARENT_ID, WPD_OBJECT_SIZE, WPD_RESOURCE_DEFAULT, WPD_RESOURCE_THUMBNAIL,
    WPD_STORAGE_ACCESS_CAPABILITY, WPD_STORAGE_CAPACITY, WPD_STORAGE_DESCRIPTION,
    WPD_STORAGE_FREE_SPACE_IN_BYTES,
};
use windows::Win32::Foundation::{PROPERTYKEY, RPC_E_CHANGED_MODE};
use windows::Win32::System::Com::StructuredStorage::{PROPVARIANT, PropVariantClear};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemAlloc,
    CoTaskMemFree, IStream, STGC_DEFAULT, STGM_READ, STREAM_SEEK_SET,
};
use windows::Win32::System::Variant::{VT_DATE, VT_LPWSTR};
use windows_core::{GUID, HRESULT, Interface, PCWSTR, PWSTR, Ref, implement};

use crate::{
    Error, Event, EventSink, MAX_CHILDREN, MAX_TEXT, MAX_THUMB, Object, PhoneDevice, Progress,
    Storage, device_text, ole_date_to_unix, usb_identity,
};

/// Transfer buffer when the device suggests none (or an absurd one).
const BUFFER: usize = 1 << 20;
const MAX_BUFFER: usize = 8 << 20;
/// Ids fetched per enumeration call.
const BATCH: usize = 64;
/// A bulk listing that reports nothing for this long is given up.
const STALL: Duration = Duration::from_secs(60);
/// Impersonation, so WPD may act for this user (`SECURITY_IMPERSONATION`).
const QOS_IMPERSONATION: u32 = 0x0002_0000;
/// `PORTABLE_DEVICE_DELETE_NO_RECURSION`: a folder must be empty.
const DELETE_NO_RECURSION: u32 = 0;
/// `PORTABLE_DEVICE_DELETE_WITH_RECURSION`: a folder goes with its contents.
const DELETE_WITH_RECURSION: u32 = 1;

thread_local! {
    static COM_READY: Cell<bool> = const { Cell::new(false) };
}

/// Initialise COM on this thread (multithreaded apartment) once.
fn com() -> Result<(), Error> {
    COM_READY.with(|ready| {
        if ready.get() {
            return Ok(());
        }
        // SAFETY: no pointers are involved; repeated initialisation is reference-counted by
        // COM and we never uninitialise, so objects created on this thread stay valid.
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        // A thread already in a single-threaded apartment works too: the device is
        // free-threaded.
        if hr.is_ok() || hr == RPC_E_CHANGED_MODE {
            ready.set(true);
            Ok(())
        } else {
            Err(error(hr))
        }
    })
}

fn error(hr: HRESULT) -> Error {
    // Win32 errors wrapped as HRESULTs (0x8007xxxx).
    match hr.0 as u32 {
        0x8007_0005 => Error::AccessDenied,
        0x8007_0002 | 0x8007_0003 | 0x8007_0490 => Error::NotFound,
        // The device is gone, or its driver restarted under us (0x80070006, invalid
        // handle: seen when the driver host crashed), or it stopped answering.
        0x8007_001F | 0x8007_0015 | 0x8007_048F | 0x8007_0651 | 0x8007_01B1 | 0x8007_0006
        | 0x8007_0016 | 0x8007_0079 => Error::Disconnected,
        0x8007_00AA | 0x8007_0020 => Error::Busy,
        0x8000_4001 | 0x8007_0032 => Error::Unsupported,
        // Cancelled, or the I/O was aborted by our cancel.
        0x8007_04C7 | 0x8007_03E3 => Error::Cancelled,
        code => Error::Other(format!("the phone reported an error (0x{code:08X})")),
    }
}

fn err(e: windows_core::Error) -> Error {
    error(e.code())
}

/// Owned, NUL-terminated UTF-16.
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Read and free a string WPD allocated. `None` when it is missing, too long or not UTF-16.
///
/// SAFETY (caller): `p` is null or a NUL-terminated string from `CoTaskMemAlloc` that nothing
/// else frees.
unsafe fn take(p: PWSTR) -> Option<String> {
    if p.is_null() {
        return None;
    }
    // SAFETY: `p` is a valid NUL-terminated string (caller); we read at most MAX_TEXT + 1
    // units, stopping at the first NUL, and free it once.
    unsafe {
        let mut len = 0usize;
        while len <= MAX_TEXT && *p.0.add(len) != 0 {
            len += 1;
        }
        let text = device_text(std::slice::from_raw_parts(p.0, len));
        CoTaskMemFree(Some(p.0 as *const c_void));
        text
    }
}

fn create<T: Interface>(class: &GUID) -> Result<T, Error> {
    com()?;
    // SAFETY: `class` is a valid CLSID constant; COM is initialised on this thread.
    unsafe { CoCreateInstance(class, None, CLSCTX_INPROC_SERVER) }.map_err(err)
}

fn keys(list: &[PROPERTYKEY]) -> Result<IPortableDeviceKeyCollection, Error> {
    let keys: IPortableDeviceKeyCollection = create(&PortableDeviceKeyCollection)?;
    for key in list {
        // SAFETY: `key` points to a live PROPERTYKEY; the collection copies it.
        unsafe { keys.Add(key) }.map_err(err)?;
    }
    Ok(keys)
}

fn string(values: &IPortableDeviceValues, key: &PROPERTYKEY) -> Option<String> {
    // SAFETY: `key` is live; on success WPD returns a CoTaskMem string we own and `take` frees.
    unsafe { values.GetStringValue(key).ok().and_then(|p| take(p)) }
}

fn number(values: &IPortableDeviceValues, key: &PROPERTYKEY) -> Option<u64> {
    // SAFETY: `key` is live; the value is returned by copy.
    unsafe { values.GetUnsignedLargeIntegerValue(key) }.ok()
}

fn guid(values: &IPortableDeviceValues, key: &PROPERTYKEY) -> Option<GUID> {
    // SAFETY: `key` is live; the value is returned by copy.
    unsafe { values.GetGuidValue(key) }.ok()
}

fn date(values: &IPortableDeviceValues, key: &PROPERTYKEY) -> Option<i64> {
    // SAFETY: `key` is live; the PROPVARIANT is ours to read by its type tag and to clear.
    unsafe {
        let mut v = values.GetValue(key).ok()?;
        let days =
            (v.Anonymous.Anonymous.vt == VT_DATE).then(|| v.Anonymous.Anonymous.Anonymous.date);
        let _ = PropVariantClear(&mut v);
        days.and_then(ole_date_to_unix)
    }
}

/// A collection of object ids (for Delete, Move and bulk listings).
fn ids<'a>(
    list: impl IntoIterator<Item = &'a str>,
) -> Result<IPortableDevicePropVariantCollection, Error> {
    let collection: IPortableDevicePropVariantCollection =
        create(&PortableDevicePropVariantCollection)?;
    for id in list {
        add_id(&collection, id)?;
    }
    Ok(collection)
}

fn add_id(collection: &IPortableDevicePropVariantCollection, id: &str) -> Result<(), Error> {
    let units = wide(id);
    let bytes = units.len() * 2;
    // SAFETY: we allocate `bytes` with CoTaskMemAlloc, copy exactly `units.len()` u16s (NUL
    // included) into it, and hand ownership to the PROPVARIANT, which PropVariantClear frees
    // after the collection has taken its own copy.
    unsafe {
        let buf = CoTaskMemAlloc(bytes) as *mut u16;
        if buf.is_null() {
            return Err(Error::Other("out of memory".into()));
        }
        std::ptr::copy_nonoverlapping(units.as_ptr(), buf, units.len());
        let mut v = PROPVARIANT::default();
        (*v.Anonymous.Anonymous).vt = VT_LPWSTR;
        (*v.Anonymous.Anonymous).Anonymous.pwszVal = PWSTR(buf);
        let added = collection.Add(&v);
        let _ = PropVariantClear(&mut v);
        added.map_err(err)?;
    }
    Ok(())
}

fn buffer_size(suggested: u32) -> usize {
    match suggested as usize {
        0 => BUFFER,
        n => n.clamp(64 << 10, MAX_BUFFER),
    }
}

/// The properties a listing reads.
const LIST_KEYS: [PROPERTYKEY; 6] = [
    WPD_OBJECT_ID,
    WPD_OBJECT_ORIGINAL_FILE_NAME,
    WPD_OBJECT_NAME,
    WPD_OBJECT_CONTENT_TYPE,
    WPD_OBJECT_SIZE,
    WPD_OBJECT_DATE_MODIFIED,
];

/// One listed object from its properties; `None` without a usable name.
fn object(v: &IPortableDeviceValues, id: String) -> Option<Object> {
    let kind = guid(v, &WPD_OBJECT_CONTENT_TYPE);
    let dir =
        kind == Some(WPD_CONTENT_TYPE_FOLDER) || kind == Some(WPD_CONTENT_TYPE_FUNCTIONAL_OBJECT);
    let name = string(v, &WPD_OBJECT_ORIGINAL_FILE_NAME)
        .filter(|n| !n.is_empty())
        .or_else(|| string(v, &WPD_OBJECT_NAME))?;
    Some(Object {
        size: if dir {
            None
        } else {
            number(v, &WPD_OBJECT_SIZE)
        },
        modified: date(v, &WPD_OBJECT_DATE_MODIFIED),
        id,
        name,
        dir,
    })
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What a bulk listing has gathered so far; filled from WPD's own thread.
#[derive(Default)]
struct BulkState {
    inner: Mutex<BulkProgress>,
    changed: Condvar,
}

#[derive(Default)]
struct BulkProgress {
    found: Vec<Object>,
    /// Progress callbacks seen.
    calls: u64,
    end: Option<HRESULT>,
}

impl BulkState {
    /// Wait for the request to end; `None` when the phone stalled for [`STALL`].
    fn wait(&self) -> Option<HRESULT> {
        let mut g = lock(&self.inner);
        let mut seen = g.calls;
        let mut quiet = Instant::now();
        loop {
            if let Some(end) = g.end {
                return Some(end);
            }
            if g.calls != seen {
                seen = g.calls;
                quiet = Instant::now();
            } else if quiet.elapsed() > STALL {
                return None;
            }
            g = self
                .changed
                .wait_timeout(g, Duration::from_secs(1))
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }
}

/// Receives bulk results. Converts them to plain data at once, so nothing COM crosses
/// threads.
#[implement(IPortableDevicePropertiesBulkCallback)]
struct BulkCallback(Arc<BulkState>, Option<Progress>);

impl IPortableDevicePropertiesBulkCallback_Impl for BulkCallback_Impl {
    fn OnStart(&self, _: *const GUID) -> windows_core::Result<()> {
        Ok(())
    }

    fn OnProgress(
        &self,
        _: *const GUID,
        results: Ref<IPortableDeviceValuesCollection>,
    ) -> windows_core::Result<()> {
        let mut batch = Vec::new();
        if let Some(results) = results.as_ref() {
            let mut count = 0u32;
            // SAFETY: `count` is a live local WPD writes the element count to. The binding
            // types the out-pointer `*const`, so it is made from a mutable place, never a
            // shared reference.
            unsafe { results.GetCount(std::ptr::addr_of_mut!(count).cast_const()) }?;
            for i in 0..count.min(MAX_CHILDREN as u32) {
                // SAFETY: `i` is below the reported count.
                let Ok(v) = (unsafe { results.GetAt(i) }) else {
                    continue;
                };
                if let Some(o) = string(&v, &WPD_OBJECT_ID).and_then(|id| object(&v, id)) {
                    batch.push(o);
                }
            }
        }
        let mut g = lock(&self.0.inner);
        if g.found.len() + batch.len() <= MAX_CHILDREN {
            g.found.append(&mut batch);
        }
        g.calls += 1;
        drop(g);
        self.0.changed.notify_all();
        if let Some(hook) = &self.1 {
            hook();
        }
        Ok(())
    }

    fn OnEnd(&self, _: *const GUID, status: HRESULT) -> windows_core::Result<()> {
        lock(&self.0.inner).end = Some(status);
        self.0.changed.notify_all();
        Ok(())
    }
}

/// Receives the phone's events. Converts them to plain data at once, so nothing COM crosses
/// threads.
#[implement(IPortableDeviceEventCallback)]
struct EventCallback(EventSink);

impl IPortableDeviceEventCallback_Impl for EventCallback_Impl {
    fn OnEvent(&self, event: Ref<IPortableDeviceValues>) -> windows_core::Result<()> {
        if let Some(v) = event.as_ref() {
            let kind = guid(v, &WPD_EVENT_PARAMETER_EVENT_ID);
            if kind == Some(WPD_EVENT_OBJECT_ADDED) || kind == Some(WPD_EVENT_OBJECT_REMOVED) {
                (self.0)(Event::Listing);
            } else if kind == Some(WPD_EVENT_OBJECT_UPDATED)
                && let Some(id) = string(v, &WPD_OBJECT_ID)
            {
                (self.0)(Event::Object(id));
            }
        }
        Ok(())
    }
}

/// Portable devices that are USB phones.
pub(crate) fn devices() -> Result<Vec<PhoneDevice>, Error> {
    let manager: IPortableDeviceManager = create(&PortableDeviceManager)?;
    let mut count = 0u32;
    // SAFETY: a null array asks only for the count.
    unsafe { manager.GetDevices(std::ptr::null_mut(), &mut count) }.map_err(err)?;
    let count = (count as usize).min(256);
    let mut raw = vec![PWSTR::null(); count];
    let mut got = count as u32;
    // SAFETY: `raw` has room for `got` entries; WPD fills at most that many and sets `got`.
    unsafe { manager.GetDevices(raw.as_mut_ptr(), &mut got) }.map_err(err)?;
    let mut out = Vec::new();
    for (i, p) in raw.into_iter().enumerate() {
        // SAFETY: entries below `got` are CoTaskMem strings we own; the rest stayed null.
        let Some(id) = (unsafe { take(p) }) else {
            continue;
        };
        if i >= got as usize {
            continue;
        }
        let Some(identity) = usb_identity(&id) else {
            continue;
        };
        let name = friendly_name(&manager, &id).unwrap_or_else(|| "Phone".into());
        out.push(PhoneDevice { id, name, identity });
    }
    Ok(out)
}

fn friendly_name(manager: &IPortableDeviceManager, id: &str) -> Option<String> {
    let w = wide(id);
    let mut len = 0u32;
    // SAFETY: `w` is NUL-terminated and outlives both calls; the first call only reports the
    // length (in UTF-16 units, NUL included), the second writes at most `len` units into
    // `buf`, which has exactly that room.
    unsafe {
        manager
            .GetDeviceFriendlyName(PCWSTR(w.as_ptr()), PWSTR::null(), &mut len)
            .ok()?;
        let len = (len as usize).min(MAX_TEXT);
        let mut buf = vec![0u16; len.max(1)];
        let mut cap = buf.len() as u32;
        manager
            .GetDeviceFriendlyName(PCWSTR(w.as_ptr()), PWSTR(buf.as_mut_ptr()), &mut cap)
            .ok()?;
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let name = device_text(buf.get(..end)?)?;
        let name = name.trim().to_owned();
        (!name.is_empty()).then_some(name)
    }
}

/// An open phone.
pub(crate) struct Device {
    device: IPortableDevice,
    content: IPortableDeviceContent,
    properties: IPortableDeviceProperties,
    resources: IPortableDeviceResources,
    progress: Option<Progress>,
    /// The event registration, to end it with (NUL-terminated).
    events: Option<Vec<u16>>,
}

/// Cancels the device's pending operation from another thread.
#[derive(Clone)]
pub(crate) struct Canceller(IPortableDevice);

// SAFETY: the interface comes from a device created through `PortableDeviceFTM`
// (free-threaded marshaler), so it may be called from any thread in the multithreaded
// apartment; `cancel` initialises COM on its thread first. `IPortableDevice::Cancel` is
// documented for exactly this: cancelling, from another thread, a call pending on the same
// device instance.
unsafe impl Send for Canceller {}
// SAFETY: as above; `Cancel` takes `&self` and WPD synchronises it internally.
unsafe impl Sync for Canceller {}

impl Canceller {
    pub(crate) fn cancel(&self) {
        if com().is_err() {
            return;
        }
        // SAFETY: a live device interface; no pointers are passed. Failure (nothing pending,
        // device gone) needs no handling.
        let _ = unsafe { self.0.Cancel() };
    }
}

// SAFETY: the device is created through `PortableDeviceFTM` (free-threaded marshaler), so its
// interfaces may be called from any thread of the multithreaded apartment; every entry point
// initialises COM on its thread first, and the owner serialises calls behind a mutex.
unsafe impl Send for Device {}

impl Drop for Device {
    fn drop(&mut self) {
        self.unlisten();
        // SAFETY: closing an open device; errors (already gone) are irrelevant.
        let _ = unsafe { self.device.Close() };
    }
}

impl Device {
    pub(crate) fn open(id: &str) -> Result<Self, Error> {
        let client: IPortableDeviceValues = create(&PortableDeviceValues)?;
        let name = wide(fm_brand::APP_NAME);
        let path = wide(id);
        // SAFETY: the keys are constants, `name` and `path` are NUL-terminated and outlive
        // the calls; COM is initialised by `create`.
        unsafe {
            client
                .SetStringValue(&WPD_CLIENT_NAME, PCWSTR(name.as_ptr()))
                .map_err(err)?;
            client
                .SetUnsignedIntegerValue(&WPD_CLIENT_MAJOR_VERSION, 1)
                .map_err(err)?;
            client
                .SetUnsignedIntegerValue(&WPD_CLIENT_MINOR_VERSION, 0)
                .map_err(err)?;
            client
                .SetUnsignedIntegerValue(&WPD_CLIENT_REVISION, 0)
                .map_err(err)?;
            client
                .SetUnsignedIntegerValue(&WPD_CLIENT_SECURITY_QUALITY_OF_SERVICE, QOS_IMPERSONATION)
                .map_err(err)?;
            let device: IPortableDevice = create(&PortableDeviceFTM)?;
            device.Open(PCWSTR(path.as_ptr()), &client).map_err(err)?;
            let content = device.Content().map_err(err)?;
            let properties = content.Properties().map_err(err)?;
            let resources = content.Transfer().map_err(err)?;
            Ok(Self {
                device,
                content,
                properties,
                resources,
                progress: None,
                events: None,
            })
        }
    }

    /// Errors are ignored: without events the regular checks still find every change.
    pub(crate) fn listen(&mut self, sink: EventSink) {
        self.unlisten();
        if com().is_err() {
            return;
        }
        let callback: IPortableDeviceEventCallback = EventCallback(sink).into();
        // SAFETY: a live device and callback; WPD keeps its own reference to the callback
        // until `Unadvise`. The cookie it returns is a CoTaskMem string we own and `take`
        // frees.
        let cookie = unsafe {
            self.device
                .Advise(0, &callback, None::<&IPortableDeviceValues>)
                .ok()
                .and_then(|p| take(p))
        };
        self.events = cookie.map(|c| wide(&c));
    }

    fn unlisten(&mut self) {
        if let Some(cookie) = self.events.take()
            && com().is_ok()
        {
            // SAFETY: `cookie` is NUL-terminated and outlives the call; an error (device
            // already gone) needs no handling.
            let _ = unsafe { self.device.Unadvise(PCWSTR(cookie.as_ptr())) };
        }
    }

    pub(crate) fn object(&self, id: &str) -> Result<Option<Object>, Error> {
        let v = self.values(id, &keys(&LIST_KEYS)?)?;
        Ok(object(&v, id.to_owned()))
    }

    fn values(
        &self,
        id: &str,
        wanted: &IPortableDeviceKeyCollection,
    ) -> Result<IPortableDeviceValues, Error> {
        let w = wide(id);
        // SAFETY: `w` is NUL-terminated and outlives the call.
        unsafe { self.properties.GetValues(PCWSTR(w.as_ptr()), wanted) }.map_err(err)
    }

    pub(crate) fn enumerate(&self, parent: &str) -> Result<Vec<String>, Error> {
        com()?;
        let w = wide(parent);
        // SAFETY: `w` is NUL-terminated and outlives the call.
        let list = unsafe { self.content.EnumObjects(0, PCWSTR(w.as_ptr()), None) }.map_err(err)?;
        let mut out = Vec::new();
        loop {
            let mut batch = [PWSTR::null(); BATCH];
            self.tick();
            let mut fetched = 0u32;
            // SAFETY: `batch` has BATCH slots; WPD fills at most that many and sets `fetched`.
            let hr = unsafe { list.Next(&mut batch, &mut fetched) };
            if hr.is_err() {
                // Free what was fetched before failing.
                for p in batch {
                    // SAFETY: each non-null slot is a CoTaskMem string we own.
                    let _ = unsafe { take(p) };
                }
                return Err(error(hr));
            }
            for p in batch.into_iter().take(fetched as usize) {
                // SAFETY: the first `fetched` slots are CoTaskMem strings we own.
                if let Some(id) = unsafe { take(p) } {
                    out.push(id);
                }
            }
            if out.len() > MAX_CHILDREN {
                return Err(Error::Other(format!(
                    "folder too large (> {MAX_CHILDREN} entries)"
                )));
            }
            if (fetched as usize) < BATCH {
                return Ok(out);
            }
        }
    }

    pub(crate) fn set_progress(&mut self, hook: Progress) {
        self.progress = Some(hook);
    }

    /// The phone answered something.
    fn tick(&self) {
        if let Some(hook) = &self.progress {
            hook();
        }
    }

    pub(crate) fn canceller(&self) -> Canceller {
        Canceller(self.device.clone())
    }

    pub(crate) fn storages(&self) -> Result<Vec<Storage>, Error> {
        let wanted = keys(&[
            WPD_OBJECT_CONTENT_TYPE,
            WPD_FUNCTIONAL_OBJECT_CATEGORY,
            WPD_OBJECT_NAME,
            WPD_STORAGE_DESCRIPTION,
            WPD_STORAGE_CAPACITY,
            WPD_STORAGE_FREE_SPACE_IN_BYTES,
            WPD_STORAGE_ACCESS_CAPABILITY,
        ])?;
        // SAFETY: WPD_DEVICE_OBJECT_ID is a static NUL-terminated string.
        let root = unsafe { WPD_DEVICE_OBJECT_ID.to_string() }.unwrap_or_else(|_| "DEVICE".into());
        let mut out = Vec::new();
        for id in self.enumerate(&root)? {
            self.tick();
            let v = self.values(&id, &wanted)?;
            if guid(&v, &WPD_FUNCTIONAL_OBJECT_CATEGORY) != Some(WPD_FUNCTIONAL_CATEGORY_STORAGE) {
                continue;
            }
            let name = string(&v, &WPD_STORAGE_DESCRIPTION)
                .filter(|n| !n.trim().is_empty())
                .or_else(|| string(&v, &WPD_OBJECT_NAME))
                .unwrap_or_default();
            // SAFETY: `key` is live; the value is returned by copy.
            let access =
                unsafe { v.GetUnsignedIntegerValue(&WPD_STORAGE_ACCESS_CAPABILITY) }.unwrap_or(0);
            out.push(Storage {
                id,
                name,
                capacity: number(&v, &WPD_STORAGE_CAPACITY).unwrap_or(0),
                free: number(&v, &WPD_STORAGE_FREE_SPACE_IN_BYTES).unwrap_or(0),
                read_only: access != 0,
            });
        }
        Ok(out)
    }

    pub(crate) fn children(&self, parent: &str) -> Result<Vec<Object>, Error> {
        self.objects(&self.enumerate(parent)?)
    }

    /// The objects with these ids; ones that are gone are left out.
    pub(crate) fn objects(&self, ids: &[String]) -> Result<Vec<Object>, Error> {
        com()?;
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        if let Some(found) = self.children_bulk(ids)? {
            return Ok(found);
        }
        let wanted = keys(&LIST_KEYS)?;
        let mut out = Vec::with_capacity(ids.len().min(4096));
        for id in ids {
            self.tick();
            let v = match self.values(id, &wanted) {
                Ok(v) => v,
                // Removed meanwhile.
                Err(Error::NotFound) => continue,
                Err(e) => return Err(e),
            };
            if let Some(o) = object(&v, id.clone()) {
                out.push(o);
            }
        }
        Ok(out)
    }

    /// All children's properties in one queued request: far fewer round trips than one
    /// `GetValues` per object. `None` when the phone does not offer bulk reads (or they
    /// failed in a way worth retrying one by one).
    fn children_bulk(&self, ids: &[String]) -> Result<Option<Vec<Object>>, Error> {
        let Ok(bulk) = self.properties.cast::<IPortableDevicePropertiesBulk>() else {
            return Ok(None);
        };
        let wanted = keys(&LIST_KEYS)?;
        let list = self::ids(ids.iter().map(String::as_str))?;
        let state = Arc::new(BulkState::default());
        let callback: IPortableDevicePropertiesBulkCallback =
            BulkCallback(Arc::clone(&state), self.progress.clone()).into();
        // SAFETY: `list`, `wanted` and `callback` are live COM objects; WPD keeps its own
        // references to them until the request ends; `context` is a live local.
        let context = match unsafe { bulk.QueueGetValuesByObjectList(&list, &wanted, &callback) } {
            Ok(c) => c,
            Err(_) => return Ok(None),
        };
        // SAFETY: `context` names the request queued above.
        if unsafe { bulk.Start(&context) }.is_err() {
            return Ok(None);
        }
        let end = state.wait();
        let Some(end) = end else {
            // SAFETY: `context` names our running request; cancelling it is always allowed.
            let _ = unsafe { bulk.Cancel(&context) };
            return Err(Error::Other("the phone stopped answering".into()));
        };
        if end.is_err() {
            return match error(end) {
                e @ (Error::Disconnected | Error::Cancelled) => Err(e),
                _ => Ok(None),
            };
        }
        let mut found = std::mem::take(&mut lock(&state.inner).found);
        // In the phone's own order, as enumerated.
        let order: HashMap<&str, usize> = ids
            .iter()
            .enumerate()
            .map(|(i, id)| (id.as_str(), i))
            .collect();
        found.sort_by_key(|o| order.get(o.id.as_str()).copied().unwrap_or(usize::MAX));
        found.dedup_by(|a, b| a.id == b.id);
        Ok(Some(found))
    }

    fn stream(&self, id: &str, resource: &PROPERTYKEY) -> Result<(IStream, usize), Error> {
        com()?;
        let w = wide(id);
        let mut optimal = 0u32;
        let mut stream: Option<IStream> = None;
        // SAFETY: `w` is NUL-terminated and outlives the call; both out-pointers are live
        // locals.
        unsafe {
            self.resources
                .GetStream(
                    PCWSTR(w.as_ptr()),
                    resource,
                    STGM_READ.0,
                    &mut optimal,
                    &mut stream,
                )
                .map_err(err)?;
        }
        let stream = stream.ok_or(Error::Other("the phone sent no data".into()))?;
        Ok((stream, buffer_size(optimal)))
    }

    pub(crate) fn read(
        &self,
        id: &str,
        skip: u64,
        max: u64,
        sink: &mut dyn Write,
        cancel: &dyn Fn() -> bool,
    ) -> Result<u64, Error> {
        let (stream, size) = self.stream(id, &WPD_RESOURCE_DEFAULT)?;
        let mut skip = skip;
        if skip > 0 {
            // SAFETY: plain seek on a live stream; the new position is not needed.
            if unsafe { stream.Seek(skip as i64, STREAM_SEEK_SET, None) }.is_ok() {
                skip = 0;
            }
        }
        let mut buf = vec![0u8; size];
        let mut total = 0u64;
        while total < max {
            if cancel() {
                return Err(Error::Cancelled);
            }
            let mut n = 0u32;
            // SAFETY: `buf` is owned and `size` bytes long, the length we pass.
            let hr =
                unsafe { stream.Read(buf.as_mut_ptr() as *mut c_void, size as u32, Some(&mut n)) };
            if hr.is_err() {
                return Err(error(hr));
            }
            let n = (n as usize).min(size);
            if n == 0 {
                return Ok(total);
            }
            let mut chunk = buf.get(..n).unwrap_or_default();
            if skip > 0 {
                // No seeking on this stream: drop the first `skip` bytes as they come.
                let drop = (skip as usize).min(chunk.len());
                chunk = chunk.get(drop..).unwrap_or_default();
                skip -= drop as u64;
            }
            let room = usize::try_from(max - total).unwrap_or(usize::MAX);
            chunk = chunk.get(..chunk.len().min(room)).unwrap_or_default();
            self.tick();
            sink.write_all(chunk)
                .map_err(|e| Error::Other(format!("cannot write: {e}")))?;
            total += chunk.len() as u64;
        }
        Ok(total)
    }

    pub(crate) fn thumbnail(&self, id: &str) -> Result<Option<Vec<u8>>, Error> {
        let (stream, size) = match self.stream(id, &WPD_RESOURCE_THUMBNAIL) {
            Ok(s) => s,
            Err(Error::NotFound | Error::Unsupported) => return Ok(None),
            Err(Error::Other(_)) => return Ok(None),
            Err(e) => return Err(e),
        };
        let mut out = Vec::new();
        let mut buf = vec![0u8; size.min(256 << 10)];
        loop {
            let mut n = 0u32;
            // SAFETY: `buf` is owned and its length is what we pass.
            let hr = unsafe {
                stream.Read(
                    buf.as_mut_ptr() as *mut c_void,
                    buf.len() as u32,
                    Some(&mut n),
                )
            };
            if hr.is_err() {
                return Ok(None);
            }
            let n = (n as usize).min(buf.len());
            if n == 0 {
                return Ok((!out.is_empty()).then_some(out));
            }
            self.tick();
            out.extend_from_slice(buf.get(..n).unwrap_or_default());
            if out.len() > MAX_THUMB {
                return Ok(None);
            }
        }
    }

    fn new_object(&self, parent: &str, name: &str) -> Result<IPortableDeviceValues, Error> {
        let v: IPortableDeviceValues = create(&PortableDeviceValues)?;
        let (p, n) = (wide(parent), wide(name));
        // SAFETY: keys are constants; `p` and `n` are NUL-terminated and outlive the calls
        // (the collection copies the strings).
        unsafe {
            v.SetStringValue(&WPD_OBJECT_PARENT_ID, PCWSTR(p.as_ptr()))
                .map_err(err)?;
            v.SetStringValue(&WPD_OBJECT_NAME, PCWSTR(n.as_ptr()))
                .map_err(err)?;
            v.SetStringValue(&WPD_OBJECT_ORIGINAL_FILE_NAME, PCWSTR(n.as_ptr()))
                .map_err(err)?;
        }
        Ok(v)
    }

    pub(crate) fn create_folder(&self, parent: &str, name: &str) -> Result<String, Error> {
        let v = self.new_object(parent, name)?;
        let mut id = PWSTR::null();
        // SAFETY: the GUID constant outlives the call; `id` receives a CoTaskMem string we own.
        unsafe {
            v.SetGuidValue(&WPD_OBJECT_CONTENT_TYPE, &WPD_CONTENT_TYPE_FOLDER)
                .map_err(err)?;
            self.content
                .CreateObjectWithPropertiesOnly(&v, &mut id)
                .map_err(err)?;
            take(id).ok_or(Error::Other("the phone gave the new folder no id".into()))
        }
    }

    pub(crate) fn upload(
        &self,
        parent: &str,
        name: &str,
        size: u64,
        src: &mut dyn Read,
        cancel: &dyn Fn() -> bool,
    ) -> Result<String, Error> {
        let v = self.new_object(parent, name)?;
        let mut stream: Option<IStream> = None;
        let mut optimal = 0u32;
        // SAFETY: constants outlive the calls; out-pointers are live locals; a null cookie
        // pointer is allowed.
        unsafe {
            v.SetUnsignedLargeIntegerValue(&WPD_OBJECT_SIZE, size)
                .map_err(err)?;
            v.SetGuidValue(&WPD_OBJECT_CONTENT_TYPE, &WPD_CONTENT_TYPE_GENERIC_FILE)
                .map_err(err)?;
            v.SetGuidValue(&WPD_OBJECT_FORMAT, &WPD_OBJECT_FORMAT_UNSPECIFIED)
                .map_err(err)?;
            self.content
                .CreateObjectWithPropertiesAndData(
                    &v,
                    &mut stream,
                    &mut optimal,
                    std::ptr::null_mut(),
                )
                .map_err(err)?;
        }
        let stream = stream.ok_or(Error::Other("the phone refused the new file".into()))?;
        let size_buf = buffer_size(optimal);
        let mut buf = vec![0u8; size_buf];
        let mut sent = 0u64;
        // Nothing is committed on the way out unless every byte was written: WPD discards an
        // uncommitted object.
        let abandon = |stream: &IStream| {
            // SAFETY: reverting a live, uncommitted stream.
            let _ = unsafe { stream.Revert() };
        };
        while sent < size {
            if cancel() {
                abandon(&stream);
                return Err(Error::Cancelled);
            }
            let want = (size - sent).min(size_buf as u64) as usize;
            let Some(dst) = buf.get_mut(..want) else {
                abandon(&stream);
                return Err(Error::Other("buffer".into()));
            };
            let n = match src.read(dst) {
                Ok(0) => {
                    abandon(&stream);
                    return Err(Error::Other(
                        "the file got shorter while it was being copied".into(),
                    ));
                }
                Ok(n) => n.min(want),
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => {
                    abandon(&stream);
                    return Err(Error::Other(format!("cannot read: {e}")));
                }
            };
            let mut at = 0usize;
            while at < n {
                let Some(part) = buf.get(at..n) else { break };
                let mut written = 0u32;
                // SAFETY: `part` is a live slice of `buf`; we pass its exact length.
                let hr = unsafe {
                    stream.Write(
                        part.as_ptr() as *const c_void,
                        part.len() as u32,
                        Some(&mut written),
                    )
                };
                if hr.is_err() || written == 0 {
                    abandon(&stream);
                    return Err(if hr.is_err() {
                        error(hr)
                    } else {
                        Error::Disconnected
                    });
                }
                at += (written as usize).min(part.len());
            }
            sent += n as u64;
            self.tick();
        }
        // SAFETY: committing a fully written stream; the data-stream cast is a QueryInterface
        // on a live object, and the id string is ours to free.
        unsafe {
            stream.Commit(STGC_DEFAULT).map_err(err)?;
            let data: IPortableDeviceDataStream = stream.cast().map_err(err)?;
            let id = data.GetObjectID().map_err(err)?;
            take(id).ok_or(Error::Other("the phone gave the new file no id".into()))
        }
    }

    /// Delete one object; `tree`: a folder with everything in it.
    pub(crate) fn delete(&self, id: &str, tree: bool) -> Result<(), Error> {
        let list = ids([id])?;
        let how = if tree {
            DELETE_WITH_RECURSION
        } else {
            DELETE_NO_RECURSION
        };
        // SAFETY: `list` is live; a null results pointer is allowed.
        unsafe {
            self.content
                .Delete(how, &list, std::ptr::null_mut())
                .map_err(err)
        }
    }

    pub(crate) fn rename(&self, id: &str, name: &str) -> Result<(), Error> {
        let v: IPortableDeviceValues = create(&PortableDeviceValues)?;
        let (w, n) = (wide(id), wide(name));
        // SAFETY: keys are constants; `w` and `n` are NUL-terminated and outlive the calls.
        unsafe {
            v.SetStringValue(&WPD_OBJECT_ORIGINAL_FILE_NAME, PCWSTR(n.as_ptr()))
                .map_err(err)?;
            self.properties
                .SetValues(PCWSTR(w.as_ptr()), &v)
                .map_err(err)?;
        }
        Ok(())
    }

    pub(crate) fn move_to(&self, id: &str, parent: &str) -> Result<(), Error> {
        let list = ids([id])?;
        let p = wide(parent);
        // SAFETY: `list` is live, `p` is NUL-terminated and outlives the call; a null results
        // pointer is allowed.
        unsafe {
            self.content
                .Move(&list, PCWSTR(p.as_ptr()), std::ptr::null_mut())
                .map_err(err)
        }
    }
}
