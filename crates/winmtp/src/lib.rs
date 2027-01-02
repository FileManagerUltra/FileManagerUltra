//! Phones on Windows (change `add-phone-backend`, decision D1).
//!
//! Windows binds a phone's MTP interface to its own driver, which only Windows Portable
//! Devices (WPD, a COM API) can reach. This crate wraps the few WPD calls a file manager
//! needs behind safe functions. All `unsafe` lives in `com.rs`; this file holds the types,
//! the checks applied to everything the device reports, and the stubs used off Windows.
//!
//! Everything WPD returns is device data and untrusted: names and ids are length-capped and
//! must be valid UTF-16, listings are capped, and reported sizes are never used to allocate.

use std::io::{Read, Write};
use std::sync::Arc;

#[cfg(windows)]
mod com;

/// Most objects accepted in one folder listing.
pub const MAX_CHILDREN: usize = 200_000;
/// Longest object id or name accepted from a device, in UTF-16 units.
pub const MAX_TEXT: usize = 4096;
/// Largest thumbnail accepted from a device.
pub const MAX_THUMB: usize = 4 << 20;

/// What a WPD call can fail with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// The phone is gone (unplugged, or its connection reset).
    Disconnected,
    NotFound,
    AccessDenied,
    /// Another program is using the phone, or the phone is busy.
    Busy,
    Unsupported,
    Cancelled,
    /// Anything else, already worded for the user.
    Other(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Disconnected => f.write_str("the phone was disconnected"),
            Self::NotFound => f.write_str("the file is no longer on the phone"),
            Self::AccessDenied => f.write_str("the phone refused access"),
            Self::Busy => f.write_str("the phone is busy"),
            Self::Unsupported => f.write_str("the phone does not support this"),
            Self::Cancelled => f.write_str("cancelled"),
            Self::Other(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for Error {}

/// A connected portable device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PhoneDevice {
    /// The Windows device path used to open it (not shown to the user).
    pub id: String,
    pub name: String,
    /// `vid-pid-serial` from the device path, lowercase: the same identity on every plug-in.
    pub identity: String,
}

/// A storage on the phone ("Internal shared storage", an SD card).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Storage {
    pub id: String,
    pub name: String,
    pub capacity: u64,
    pub free: u64,
    pub read_only: bool,
}

/// One object in a folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Object {
    pub id: String,
    pub name: String,
    pub dir: bool,
    pub size: Option<u64>,
    /// Unix seconds.
    pub modified: Option<i64>,
}

/// The `vid-pid-serial` identity in a USB device path such as
/// `\\?\usb#vid_18d1&pid_4ee1#2c191fdh2007ac#{6ac27878-…}`. `None` for anything that is not a
/// USB device (Windows also lists drives and volumes as portable devices).
pub fn usb_identity(device_path: &str) -> Option<String> {
    let lower = device_path.to_ascii_lowercase();
    let rest = lower.strip_prefix(r"\\?\usb#")?;
    let mut parts = rest.split('#');
    let ids = parts.next()?;
    let serial = parts.next().filter(|s| !s.is_empty())?;
    let mut vid = None;
    let mut pid = None;
    for part in ids.split('&') {
        if let Some(v) = part.strip_prefix("vid_") {
            vid = Some(v);
        } else if let Some(p) = part.strip_prefix("pid_") {
            pid = Some(p);
        }
    }
    let (vid, pid) = (vid?, pid?);
    let hex = |s: &str| s.len() == 4 && s.bytes().all(|b| b.is_ascii_hexdigit());
    if !hex(vid) || !hex(pid) || serial.chars().any(char::is_control) || serial.len() > 128 {
        return None;
    }
    Some(format!("{vid}-{pid}-{serial}"))
}

/// An OLE automation date (days since 1899-12-30, UTC as phones report it) as Unix seconds.
pub fn ole_date_to_unix(days: f64) -> Option<i64> {
    if !days.is_finite() || !(0.0..=2_958_465.0).contains(&days) {
        return None;
    }
    let secs = ((days - 25_569.0) * 86_400.0).round();
    // In range by the check above (years 1899..=9999).
    Some(secs as i64)
}

/// Text from the device: valid UTF-16, no NUL, at most [`MAX_TEXT`] units.
pub fn device_text(units: &[u16]) -> Option<String> {
    if units.len() > MAX_TEXT || units.contains(&0) {
        return None;
    }
    String::from_utf16(units).ok()
}

/// A name we send to the device: non-empty, no NUL, separators or control characters.
pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.encode_utf16().count() <= 255
        && !name.contains(['/', '\\'])
        && !name.chars().any(char::is_control)
        && name != "."
        && name != ".."
}

/// Portable devices that are phones on USB (drives and volumes are left out).
pub fn devices() -> Result<Vec<PhoneDevice>, Error> {
    #[cfg(windows)]
    {
        com::devices()
    }
    #[cfg(not(windows))]
    {
        Err(Error::Unsupported)
    }
}

/// Called whenever the phone answers part of a call (an enumeration batch, an object's
/// properties, a buffer of data), from whichever thread received it; lets a watchdog tell a
/// long call from a silent phone.
pub type Progress = Arc<dyn Fn() + Send + Sync>;

/// Something changed on the phone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// An object or storage came or went.
    Listing,
    /// The object with this id changed.
    Object(String),
}

/// Receives the phone's events, on a thread of Windows. Must not block.
pub type EventSink = Arc<dyn Fn(Event) + Send + Sync>;

/// Stops what an open phone is doing, from any thread: the call in progress (a stream read
/// or write blocked on the phone) fails with [`Error::Cancelled`]. Calling it while nothing
/// runs does nothing; the phone stays usable afterwards.
#[derive(Clone)]
pub struct Canceller {
    #[cfg(windows)]
    inner: com::Canceller,
}

impl Canceller {
    pub fn cancel(&self) {
        #[cfg(windows)]
        self.inner.cancel();
    }
}

/// An open phone. Calls are made one at a time (the owner holds it behind a mutex); it may
/// move between threads.
pub struct Device {
    #[cfg(windows)]
    inner: com::Device,
}

impl Device {
    /// Open the phone with device path `id` (from [`devices`]).
    pub fn open(id: &str) -> Result<Self, Error> {
        #[cfg(windows)]
        {
            Ok(Self {
                inner: com::Device::open(id)?,
            })
        }
        #[cfg(not(windows))]
        {
            let _ = id;
            Err(Error::Unsupported)
        }
    }

    /// Report progress of every later call to `hook`.
    pub fn set_progress(&mut self, hook: Progress) {
        #[cfg(windows)]
        self.inner.set_progress(hook);
        #[cfg(not(windows))]
        let _ = hook;
    }

    /// Report what changes on the phone to `sink` from now on. A phone that offers no
    /// events stays quiet.
    pub fn listen(&mut self, sink: EventSink) {
        #[cfg(windows)]
        self.inner.listen(sink);
        #[cfg(not(windows))]
        let _ = sink;
    }

    /// Object `id` as [`children`](Self::children) gives it; `None` without a usable name.
    pub fn object(&self, id: &str) -> Result<Option<Object>, Error> {
        #[cfg(windows)]
        {
            self.inner.object(id)
        }
        #[cfg(not(windows))]
        {
            let _ = id;
            Err(Error::Unsupported)
        }
    }

    /// A handle that cancels this phone's operation in progress from another thread.
    pub fn canceller(&self) -> Canceller {
        Canceller {
            #[cfg(windows)]
            inner: self.inner.canceller(),
        }
    }

    pub fn storages(&self) -> Result<Vec<Storage>, Error> {
        #[cfg(windows)]
        {
            self.inner.storages()
        }
        #[cfg(not(windows))]
        {
            Err(Error::Unsupported)
        }
    }

    /// The objects in folder (or storage) `parent`.
    pub fn children(&self, parent: &str) -> Result<Vec<Object>, Error> {
        #[cfg(windows)]
        {
            self.inner.children(parent)
        }
        #[cfg(not(windows))]
        {
            let _ = parent;
            Err(Error::Unsupported)
        }
    }

    /// The objects with these ids as [`children`](Self::children) gives them; ones that are
    /// gone are left out.
    pub fn objects(&self, ids: &[String]) -> Result<Vec<Object>, Error> {
        #[cfg(windows)]
        {
            self.inner.objects(ids)
        }
        #[cfg(not(windows))]
        {
            let _ = ids;
            Err(Error::Unsupported)
        }
    }

    /// The ids of the objects in folder (or storage) `parent`, without their properties.
    pub fn child_ids(&self, parent: &str) -> Result<Vec<String>, Error> {
        #[cfg(windows)]
        {
            self.inner.enumerate(parent)
        }
        #[cfg(not(windows))]
        {
            let _ = parent;
            Err(Error::Unsupported)
        }
    }

    /// Stream at most `max` bytes of object `id` into `sink`, skipping the first `skip`;
    /// returns the bytes written. `cancel` is checked between buffers.
    pub fn read(
        &self,
        id: &str,
        skip: u64,
        max: u64,
        sink: &mut dyn Write,
        cancel: &dyn Fn() -> bool,
    ) -> Result<u64, Error> {
        #[cfg(windows)]
        {
            self.inner.read(id, skip, max, sink, cancel)
        }
        #[cfg(not(windows))]
        {
            let _ = (id, skip, max, sink, cancel);
            Err(Error::Unsupported)
        }
    }

    /// The device's thumbnail of object `id`, when it has one.
    pub fn thumbnail(&self, id: &str) -> Result<Option<Vec<u8>>, Error> {
        #[cfg(windows)]
        {
            self.inner.thumbnail(id)
        }
        #[cfg(not(windows))]
        {
            let _ = id;
            Err(Error::Unsupported)
        }
    }

    pub fn create_folder(&self, parent: &str, name: &str) -> Result<String, Error> {
        if !valid_name(name) {
            return Err(Error::Other("this name cannot be used on the phone".into()));
        }
        #[cfg(windows)]
        {
            self.inner.create_folder(parent, name)
        }
        #[cfg(not(windows))]
        {
            let _ = parent;
            Err(Error::Unsupported)
        }
    }

    /// Upload exactly `size` bytes from `src` as a new file; returns its id. Nothing is left
    /// on the phone unless every byte arrived.
    pub fn upload(
        &self,
        parent: &str,
        name: &str,
        size: u64,
        src: &mut dyn Read,
        cancel: &dyn Fn() -> bool,
    ) -> Result<String, Error> {
        if !valid_name(name) {
            return Err(Error::Other("this name cannot be used on the phone".into()));
        }
        #[cfg(windows)]
        {
            self.inner.upload(parent, name, size, src, cancel)
        }
        #[cfg(not(windows))]
        {
            let _ = (parent, size, src, cancel);
            Err(Error::Unsupported)
        }
    }

    /// Delete an object; a folder must be empty.
    pub fn delete(&self, id: &str) -> Result<(), Error> {
        #[cfg(windows)]
        {
            self.inner.delete(id, false)
        }
        #[cfg(not(windows))]
        {
            let _ = id;
            Err(Error::Unsupported)
        }
    }

    /// Delete a folder with everything in it, in one request.
    pub fn delete_tree(&self, id: &str) -> Result<(), Error> {
        #[cfg(windows)]
        {
            self.inner.delete(id, true)
        }
        #[cfg(not(windows))]
        {
            let _ = id;
            Err(Error::Unsupported)
        }
    }

    pub fn rename(&self, id: &str, name: &str) -> Result<(), Error> {
        if !valid_name(name) {
            return Err(Error::Other("this name cannot be used on the phone".into()));
        }
        #[cfg(windows)]
        {
            self.inner.rename(id, name)
        }
        #[cfg(not(windows))]
        {
            let _ = id;
            Err(Error::Unsupported)
        }
    }

    pub fn move_to(&self, id: &str, parent: &str) -> Result<(), Error> {
        #[cfg(windows)]
        {
            self.inner.move_to(id, parent)
        }
        #[cfg(not(windows))]
        {
            let _ = (id, parent);
            Err(Error::Unsupported)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usb_device_paths_give_a_stable_identity() {
        let pixel =
            r"\\?\usb#vid_18d1&pid_4ee1#2c191fdh2007ac#{6ac27878-a6fa-4155-ba85-f98f491d4f33}";
        assert_eq!(
            usb_identity(pixel).as_deref(),
            Some("18d1-4ee1-2c191fdh2007ac")
        );
        assert_eq!(
            usb_identity(&pixel.to_uppercase()).as_deref(),
            Some("18d1-4ee1-2c191fdh2007ac")
        );
        for not_a_phone in [
            r"\\?\swd#wpdbusenum#_??_usbstor#disk&ven_x#{...}",
            r"\\?\usb#vid_18d1#serial#{x}",
            r"\\?\usb#vid_zzzz&pid_4ee1#s#{x}",
            r"\\?\usb#vid_18d1&pid_4ee1##{x}",
            "",
        ] {
            assert_eq!(usb_identity(not_a_phone), None, "{not_a_phone}");
        }
    }

    #[test]
    fn ole_dates_convert_and_hostile_ones_are_dropped() {
        assert_eq!(ole_date_to_unix(25_569.0), Some(0));
        assert_eq!(ole_date_to_unix(45_658.5), Some(1_735_732_800));
        for bad in [f64::NAN, f64::INFINITY, -1.0, 1e300] {
            assert_eq!(ole_date_to_unix(bad), None);
        }
    }

    #[test]
    fn device_text_is_checked() {
        let w: Vec<u16> = "DCIM".encode_utf16().collect();
        assert_eq!(device_text(&w).as_deref(), Some("DCIM"));
        assert_eq!(device_text(&[0x44, 0, 0x45]), None, "embedded NUL");
        assert_eq!(device_text(&[0xD800]), None, "unpaired surrogate");
        assert_eq!(device_text(&vec![0x41; MAX_TEXT + 1]), None, "too long");
    }

    #[test]
    fn names_sent_to_the_phone_are_checked() {
        assert!(valid_name("IMG_0001.jpg"));
        for bad in [
            "",
            ".",
            "..",
            "a/b",
            "a\\b",
            "a\u{0}b",
            "a\nb",
            &"x".repeat(256),
        ] {
            assert!(!valid_name(bad), "{bad:?}");
        }
    }

    #[cfg(not(windows))]
    #[test]
    fn off_windows_everything_is_unsupported() {
        assert_eq!(devices(), Err(Error::Unsupported));
        assert!(matches!(Device::open("x"), Err(Error::Unsupported)));
        // Cancelling without a phone is harmless.
        Canceller {}.cancel();
    }
}
