//! The USB transport (Linux and macOS): the phone's MTP interface claimed through `nusb`.
//! On Windows the phone's driver owns that interface; phones there go through Windows
//! Portable Devices instead.
//!
//! Speed: bulk-in keeps [`DEPTH`] transfers of [`CHUNK`] bytes queued at all times, so the
//! phone never waits for the host to ask for the next piece; bulk-out lets [`DEPTH`] transfers
//! be in flight before waiting, so reading the next chunk from disk overlaps sending the
//! previous one. Buffers are reused (zero-copy where the OS allows it).

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::{Context, Poll, Wake, Waker};
use std::thread::{JoinHandle, Thread};
use std::time::{Duration, Instant};

use nusb::descriptors::TransferType;
use nusb::transfer::{
    Buffer, Bulk, ControlIn, ControlOut, ControlType, In, Interrupt, Out, Recipient,
};
use nusb::{Endpoint, Interface, MaybeFuture};

use crate::events::{Packets, RawSink};
use crate::session::{CHUNK, Transport, TransportError};

/// Transfers kept in flight in each direction.
pub const DEPTH: usize = 4;
/// How long one transfer may take before the phone counts as unresponsive. Generous: a phone
/// may take a while to start a large file or to list a big folder.
const TIMEOUT: Duration = Duration::from_secs(30);
const CONTROL_TIMEOUT: Duration = Duration::from_secs(5);
/// How long a failed transfer waits for the system to report an unplugged phone gone.
const GONE_GRACE: Duration = Duration::from_millis(1500);
/// PTP class requests (Still Image Capture Device class, section 5).
const CANCEL_REQUEST: u8 = 0x64;
const GET_DEVICE_STATUS: u8 = 0x67;
const CANCEL_CODE: u16 = 0x4001;
const STATUS_OK: u16 = 0x2001;

/// A USB device that offers an MTP interface.
#[derive(Clone, Debug)]
pub struct Candidate {
    pub info: nusb::DeviceInfo,
    pub interface: u8,
}

impl Candidate {
    /// A stable, non-secret key: vendor, product and serial.
    pub fn key(&self) -> String {
        format!(
            "{:04x}-{:04x}-{}",
            self.info.vendor_id(),
            self.info.product_id(),
            self.info.serial_number().unwrap_or_default()
        )
    }

    pub fn name(&self) -> String {
        match (self.info.manufacturer_string(), self.info.product_string()) {
            (_, Some(p)) if !p.trim().is_empty() => p.trim().to_owned(),
            (Some(m), _) => m.trim().to_owned(),
            _ => "Phone".to_owned(),
        }
    }
}

/// Whether an interface is MTP: the PTP class (6/1/1), or Android's vendor-specific MTP
/// interface (0xFF/0xFF/0) named "MTP". ADB (0xFF/0x42/1) is not.
pub fn is_mtp_interface(class: u8, subclass: u8, protocol: u8, name: Option<&str>) -> bool {
    match (class, subclass, protocol) {
        (6, 1, 1) => true,
        (0xFF, 0xFF, 0) => name.is_some_and(|n| n.trim().eq_ignore_ascii_case("MTP")),
        _ => false,
    }
}

/// Whether an interface is ADB: vendor-specific class, subclass 0x42, protocol 1. It is there
/// only while the user has USB debugging turned on.
pub fn is_adb_interface(class: u8, subclass: u8, protocol: u8) -> bool {
    (class, subclass, protocol) == (0xFF, 0x42, 1)
}

/// Connected devices with an interface that `wanted` accepts (class, subclass, protocol, name).
fn find(
    wanted: impl Fn(u8, u8, u8, Option<&str>) -> bool,
) -> Result<Vec<Candidate>, TransportError> {
    let devices = nusb::list_devices()
        .wait()
        .map_err(|e| TransportError::Other(format!("cannot list USB devices: {e}")))?;
    Ok(devices
        .filter_map(|info| {
            let interface = info
                .interfaces()
                .find(|i| wanted(i.class(), i.subclass(), i.protocol(), i.interface_string()))?
                .interface_number();
            Some(Candidate { info, interface })
        })
        .collect())
}

/// Connected devices with an MTP interface.
pub fn candidates() -> Result<Vec<Candidate>, TransportError> {
    find(is_mtp_interface)
}

/// Connected phones with USB debugging on (their ADB interface). Its key matches the MTP
/// candidate of the same phone. On Windows the interface needs the WinUSB-based ADB driver
/// (Google's, or the phone maker's).
pub fn adb_candidates() -> Result<Vec<Candidate>, TransportError> {
    find(|c, s, p, _| is_adb_interface(c, s, p))
}

/// The `vid-pid-serial` identities of connected USB devices that report a serial (any
/// device: on Windows this finds the serial of a phone whose MTP path carries none).
pub fn serial_identities() -> Vec<String> {
    let Ok(devices) = nusb::list_devices().wait() else {
        return Vec::new();
    };
    devices
        .filter_map(|info| {
            let serial = info.serial_number().filter(|s| !s.is_empty())?;
            Some(format!(
                "{:04x}-{:04x}-{serial}",
                info.vendor_id(),
                info.product_id()
            ))
        })
        .take(256)
        .collect()
}

fn transport_error(e: nusb::transfer::TransferError) -> TransportError {
    match e {
        nusb::transfer::TransferError::Disconnected => TransportError::Disconnected,
        other => TransportError::Other(format!("USB transfer failed: {other}")),
    }
}

/// Opening `info` failed: who holds it, when that can be told.
fn opened(e: nusb::Error, info: &nusb::DeviceInfo) -> TransportError {
    match e.kind() {
        nusb::ErrorKind::Busy => {
            TransportError::Busy(holder(info).map(|(_, c)| who(&c)).unwrap_or_default())
        }
        _ => open_error(e),
    }
}

/// The program that has `info` open (Linux: the process holding its `/dev/bus/usb` node).
#[cfg(target_os = "linux")]
fn holder(info: &nusb::DeviceInfo) -> Option<(u32, String)> {
    let node = format!(
        "/dev/bus/usb/{:03}/{:03}",
        info.busnum(),
        info.device_address()
    );
    holder_of(std::path::Path::new(&node), std::process::id())
}

#[cfg(not(target_os = "linux"))]
fn holder(_: &nusb::DeviceInfo) -> Option<(u32, String)> {
    None
}

/// The process id and name of a process other than `skip` with `node` open. Bounded: only on a busy phone,
/// at most [`PROCS`] processes and [`FDS`] files each; unreadable processes are skipped.
#[cfg(target_os = "linux")]
fn holder_of(node: &std::path::Path, skip: u32) -> Option<(u32, String)> {
    const PROCS: usize = 65_536;
    const FDS: usize = 4_096;
    for p in std::fs::read_dir("/proc").ok()?.flatten().take(PROCS) {
        let name = p.file_name();
        let Some(pid) = name.to_str().and_then(|n| n.parse::<u32>().ok()) else {
            continue;
        };
        if pid == skip {
            continue;
        }
        let Ok(fds) = std::fs::read_dir(p.path().join("fd")) else {
            continue;
        };
        let open = fds
            .flatten()
            .take(FDS)
            .any(|fd| std::fs::read_link(fd.path()).is_ok_and(|t| t == node));
        if open {
            let comm = std::fs::read_to_string(p.path().join("comm")).unwrap_or_default();
            let comm: String = comm
                .trim()
                .chars()
                .filter(|c| !c.is_control())
                .take(32)
                .collect();
            return (!comm.is_empty()).then_some((pid, comm));
        }
    }
    None
}

/// Reset the first phone `wanted` picks (as unplugging it would), and wait up to
/// [`RESET_WAIT`] for it to come back. A phone that stopped responding needs it: it answers
/// nothing until it is reconnected. Not on Windows (nusb cannot reset there).
pub fn reset(wanted: impl Fn(&Candidate) -> bool) {
    let all = || {
        let mut c = candidates().unwrap_or_default();
        c.extend(adb_candidates().unwrap_or_default());
        c
    };
    let Some(c) = all().into_iter().find(&wanted) else {
        return;
    };
    if let Ok(device) = c.info.open().wait() {
        // Fails with "disconnected" as the phone drops off the bus: that is the reset.
        let _ = device.reset().wait();
    }
    let started = Instant::now();
    // Give it time to leave the bus before looking for it again.
    std::thread::sleep(Duration::from_millis(300));
    while started.elapsed() < RESET_WAIT {
        if all().iter().any(&wanted) {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// How long a reset phone takes at most to come back.
const RESET_WAIT: Duration = Duration::from_secs(6);

/// The process id of GNOME's phone mount (`gvfsd-mtp`) when it holds `info`.
fn held_by_gnome(info: &nusb::DeviceInfo) -> Option<u32> {
    holder(info).and_then(|(pid, comm)| (comm == "gvfsd-mtp").then_some(pid))
}

/// How long GNOME's phone mount is watched for a copy in progress.
#[cfg(target_os = "linux")]
const COPY_WATCH: Duration = Duration::from_millis(400);
/// More data than this moved by GNOME's phone mount while watched means a copy is running
/// (browsing and thumbnails move far less).
#[cfg(target_os = "linux")]
const COPY_BYTES: u64 = 1 << 20;

/// What a phone GNOME Files is copying with says: it is not taken away mid-copy.
pub(crate) const GNOME_COPYING: &str =
    "the desktop's file manager (GNOME Files), which is copying files with it,";

/// Whether process `pid` is moving file data (a copy to or from the phone in GNOME Files):
/// its bytes read and written, from `/proc/<pid>/io`, grow by more than [`COPY_BYTES`]
/// within [`COPY_WATCH`]. Unknown counts as not copying.
#[cfg(target_os = "linux")]
fn copying(pid: u32) -> bool {
    let moved = || -> Option<u64> {
        let io = std::fs::read_to_string(format!("/proc/{pid}/io")).ok()?;
        let field = |name: &str| {
            io.lines()
                .find_map(|l| l.strip_prefix(name))
                .and_then(|v| v.trim().parse::<u64>().ok())
        };
        Some(field("rchar:")?.saturating_add(field("wchar:")?))
    };
    let Some(before) = moved() else {
        return false;
    };
    std::thread::sleep(COPY_WATCH);
    moved().is_some_and(|after| after.saturating_sub(before) > COPY_BYTES)
}

#[cfg(not(target_os = "linux"))]
fn copying(_: u32) -> bool {
    false
}

/// Ask GNOME to unmount its File transfer mount of `info` (`gio mount -u`, as Files' Eject
/// does). A mount in use stays: the claim then still finds the phone busy.
#[cfg(target_os = "linux")]
fn release_from_gnome(info: &nusb::DeviceInfo) {
    let Some(serial) = info.serial_number().filter(|s| !s.is_empty()) else {
        return;
    };
    let Some(listed) = run_gio(&["mount", "-l"]) else {
        return;
    };
    if let Some(uri) = gnome_mount(&listed, serial) {
        let key = crate::fs::device_key(&candidate_key(info));
        crate::log::info(&key, || {
            "GNOME Files holds it; asking GNOME to let go".into()
        });
        if run_gio(&["mount", "-u", &uri]).is_none() {
            crate::log::warn(&key, || {
                "GNOME Files did not let go (a file of it may be in use there)".into()
            });
        }
        // Given back on release.
        if let Ok(mut taken) = TAKEN.lock() {
            taken.insert(key, uri);
        }
    }
}

/// Phones taken from GNOME (device key → its `mtp://` mount), to give back on release.
#[cfg(target_os = "linux")]
static TAKEN: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<String, String>>> =
    std::sync::LazyLock::new(Default::default);

#[cfg(target_os = "linux")]
fn candidate_key(info: &nusb::DeviceInfo) -> String {
    format!(
        "{:04x}-{:04x}-{}",
        info.vendor_id(),
        info.product_id(),
        info.serial_number().unwrap_or_default()
    )
}

/// Ask GNOME to mount phone `key` again if this app took it from GNOME; whether it did.
#[cfg(target_os = "linux")]
pub fn give_back(key: &str) -> bool {
    let uri = TAKEN.lock().ok().and_then(|mut t| t.remove(key));
    let Some(uri) = uri else {
        return false;
    };
    // The phone may still be closing: a mount that fails at once is tried again shortly.
    for _ in 0..3 {
        std::thread::sleep(Duration::from_millis(500));
        if run_gio(&["mount", &uri]).is_some() {
            return true;
        }
    }
    crate::log::warn(key, || "GNOME Files did not mount it again".into());
    false
}

#[cfg(not(target_os = "linux"))]
pub fn give_back(_: &str) -> bool {
    false
}

#[cfg(not(target_os = "linux"))]
fn release_from_gnome(_: &nusb::DeviceInfo) {}

/// Run `gio` with `args` (no shell), for at most [`GIO_LIMIT`]; its output (capped) when
/// it succeeded.
#[cfg(target_os = "linux")]
fn run_gio(args: &[&str]) -> Option<String> {
    use std::process::{Command, Stdio};
    let mut child = Command::new("gio")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut out = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ =
            std::io::Read::read_to_end(&mut std::io::Read::take(&mut out, GIO_OUTPUT), &mut buf);
        buf
    });
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => break,
            Ok(Some(_)) => {
                let _ = reader.join();
                return None;
            }
            Ok(None) if started.elapsed() < GIO_LIMIT => {
                std::thread::sleep(Duration::from_millis(20));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    let bytes = reader.join().ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// How long `gio` may take (an unmount waits for the phone).
#[cfg(target_os = "linux")]
const GIO_LIMIT: Duration = Duration::from_secs(10);
/// Most bytes read from `gio mount -l`.
#[cfg(target_os = "linux")]
const GIO_OUTPUT: u64 = 256 * 1024;

/// The `mtp://` mount of the phone with `serial` in `gio mount -l` output: GNOME names it
/// `mtp://<maker>_<model>_<serial>/`.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn gnome_mount(listed: &str, serial: &str) -> Option<String> {
    listed
        .lines()
        .filter_map(|l| l.split_once("-> ").map(|(_, uri)| uri.trim()))
        .filter(|uri| uri.starts_with("mtp://") && uri.len() <= 512)
        .filter(|uri| !uri.chars().any(char::is_control))
        .find(|uri| {
            let host = uri.trim_start_matches("mtp://").trim_end_matches('/');
            host == serial || host.ends_with(&format!("_{serial}"))
        })
        .map(str::to_owned)
}

/// Open and claim the phone of `was` as soon as it is back: letting go resets it, so it
/// comes back as a new USB device, which GNOME would mount again if it saw it first. Tries
/// every [`RELEASE_POLL`] for [`RELEASE_WAIT`].
fn take_after_release(was: &Candidate) -> Result<(Interface, nusb::DeviceId), TransportError> {
    let key = was.key();
    let started = Instant::now();
    loop {
        let found = candidates()
            .ok()
            .and_then(|c| c.into_iter().find(|c| c.key() == key));
        let tried = match found {
            Some(c) => c
                .info
                .open()
                .wait()
                .and_then(|d| d.claim_interface(c.interface).wait())
                .map(|i| (i, c.info.id()))
                .map_err(|e| opened(e, &c.info)),
            None => Err(TransportError::Disconnected),
        };
        match tried {
            Ok(done) => return Ok(done),
            Err(e) if started.elapsed() >= RELEASE_WAIT => return Err(e),
            Err(_) => std::thread::sleep(RELEASE_POLL),
        }
    }
}

/// How often to look for a phone GNOME let go of.
const RELEASE_POLL: Duration = Duration::from_millis(25);

/// How long a phone just released by GNOME may still show as busy.
const RELEASE_WAIT: Duration = Duration::from_secs(5);

/// A process name, for the user: the desktop's own phone mounts by what they are.
fn who(comm: &str) -> String {
    match comm {
        "gvfsd-mtp" | "gvfsd-gphoto2" => "the desktop's file manager (GNOME Files)".to_owned(),
        c if c.starts_with("kiod") => "the desktop's file manager (KDE)".to_owned(),
        "adb" => "adb (Android Studio or another Android tool)".to_owned(),
        c => format!("another program ({c})"),
    }
}

fn open_error(e: nusb::Error) -> TransportError {
    match e.kind() {
        nusb::ErrorKind::Disconnected | nusb::ErrorKind::NotFound => TransportError::Disconnected,
        nusb::ErrorKind::Busy => TransportError::Busy(String::new()),
        nusb::ErrorKind::PermissionDenied => TransportError::Other(
            "no permission to open the phone; on Linux, allow access with a udev rule".into(),
        ),
        _ => TransportError::Other(format!("cannot open the phone: {e}")),
    }
}

/// Whether a container of `len` bytes needs a zero-length packet to end it.
pub fn needs_zlp(len: u64, packet: usize) -> bool {
    packet > 0 && len > 0 && len.is_multiple_of(packet as u64)
}

/// How much an exact read of `len` bytes asks for: whole packets of `packet` bytes, so the
/// read ends exactly where a message that fills its last packet ends; at most [`CHUNK`].
fn exact_len(len: usize, packet: usize) -> usize {
    let packet = packet.clamp(1, CHUNK);
    (len.clamp(1, CHUNK).div_ceil(packet) * packet).min(CHUNK)
}

/// The open MTP interface of one phone.
pub struct UsbTransport {
    interface: Interface,
    bulk_in: Endpoint<Bulk, In>,
    bulk_out: Endpoint<Bulk, Out>,
    /// Emptied out-buffers, reused for the next sends.
    spare: Vec<Buffer>,
    /// Bytes of the container being sent so far (for the zero-length packet rule).
    sent: u64,
    /// A received transfer not yet handed out completely (when the caller's buffer was
    /// smaller than the transfer).
    partial: VecDeque<u8>,
    /// Reads ask for exactly what the caller wants (rounded up to whole packets) instead of
    /// keeping [`DEPTH`] big reads queued. ADB needs it: a phone does not end a message
    /// that fills its last packet with a zero-length packet, so a bigger read would wait
    /// for the next message while the phone waits for us to acknowledge this one.
    exact: bool,
    /// The buffer of the last exact read, reused for the next.
    in_spare: Option<Buffer>,
    /// Which device this is, to tell an unplugged phone from a failed transfer.
    id: nusb::DeviceId,
    /// Reads the phone's events, once asked to.
    listener: Option<Listener>,
}

/// The thread that reads the interrupt endpoint. It sleeps until an event arrives or it is
/// told to stop, and it is gone (with its hold on the interface) when this is dropped.
struct Listener {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

struct Unpark(Thread);

impl Wake for Unpark {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
}

impl Listener {
    fn start(mut events: Endpoint<Interrupt, In>, sink: RawSink) -> Option<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        let thread = std::thread::Builder::new()
            .name("fm-mtp-events".into())
            .spawn(move || {
                // One packet per read: a read of several would wait for a short packet.
                let packet = events.max_packet_size();
                let mut packets = Packets::default();
                let waker = Waker::from(Arc::new(Unpark(std::thread::current())));
                let mut cx = Context::from_waker(&waker);
                let buf = events.allocate(packet);
                events.submit(buf);
                while !stopped.load(Ordering::Acquire) {
                    let Poll::Ready(done) = events.poll_next_complete(&mut cx) else {
                        std::thread::park();
                        continue;
                    };
                    if done.status.is_err() {
                        // Unplugged, or events are not usable: the regular checks remain.
                        return;
                    }
                    let data = done.buffer.get(..done.actual_len).unwrap_or_default();
                    if let Some(event) = packets.push(data) {
                        sink(&event);
                    }
                    let mut again = done.buffer;
                    again.clear();
                    again.set_requested_len(packet);
                    events.submit(again);
                }
                events.cancel_all();
                let _ = events.wait_next_complete(Duration::from_secs(1));
            })
            .ok()?;
        Some(Self {
            stop,
            thread: Some(thread),
        })
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(t) = self.thread.take() {
            t.thread().unpark();
            let _ = t.join();
        }
    }
}

impl UsbTransport {
    /// Claim the phone's MTP interface. Fails with [`TransportError::Busy`] while another
    /// program (GVFS, a camera importer) holds it.
    pub fn open(candidate: &Candidate) -> Result<Self, TransportError> {
        Self::open_with(candidate, false)
    }

    /// Claim the phone's ADB interface: reads of exactly the length asked for.
    pub fn open_adb(candidate: &Candidate) -> Result<Self, TransportError> {
        Self::open_with(candidate, true)
    }

    fn open_with(candidate: &Candidate, exact: bool) -> Result<Self, TransportError> {
        let device = candidate
            .info
            .open()
            .wait()
            .map_err(|e| opened(e, &candidate.info))?;
        let (interface, id) = match device.claim_interface(candidate.interface).wait() {
            Ok(i) => (i, candidate.info.id()),
            // GNOME mounts a phone's File transfer as soon as it is plugged in, and would
            // keep it from this app for good: ask it to let go, then take the phone.
            Err(e) if !exact && e.kind() == nusb::ErrorKind::Busy => {
                let Some(gnome) = held_by_gnome(&candidate.info) else {
                    return Err(opened(e, &candidate.info));
                };
                // Never in the middle of a copy there: that copy would fail.
                if copying(gnome) {
                    return Err(TransportError::Busy(GNOME_COPYING.to_owned()));
                }
                drop(device);
                release_from_gnome(&candidate.info);
                take_after_release(candidate)?
            }
            Err(e) => return Err(opened(e, &candidate.info)),
        };
        let (mut bulk_in_addr, mut bulk_out_addr) = (None, None);
        if let Some(desc) = interface.descriptor() {
            for ep in desc.endpoints() {
                if ep.transfer_type() != TransferType::Bulk {
                    continue;
                }
                if ep.address() & 0x80 != 0 {
                    bulk_in_addr.get_or_insert(ep.address());
                } else {
                    bulk_out_addr.get_or_insert(ep.address());
                }
            }
        }
        let (Some(i), Some(o)) = (bulk_in_addr, bulk_out_addr) else {
            return Err(TransportError::Other(
                "the phone's MTP interface has no data endpoints".into(),
            ));
        };
        let bulk_in = interface.endpoint::<Bulk, In>(i).map_err(open_error)?;
        let bulk_out = interface.endpoint::<Bulk, Out>(o).map_err(open_error)?;
        let mut t = Self {
            interface,
            bulk_in,
            bulk_out,
            spare: Vec::new(),
            sent: 0,
            partial: VecDeque::new(),
            exact,
            in_spare: None,
            id,
            listener: None,
        };
        t.prime();
        Ok(t)
    }

    /// Keep [`DEPTH`] reads queued.
    fn prime(&mut self) {
        if self.exact {
            return;
        }
        while self.bulk_in.pending() < DEPTH {
            let buf = self.bulk_in.allocate(CHUNK);
            self.bulk_in.submit(buf);
        }
    }

    fn reap_out(&mut self, keep: usize) -> Result<(), TransportError> {
        while self.bulk_out.pending() > keep {
            let Some(done) = self.bulk_out.wait_next_complete(TIMEOUT) else {
                return Err(TransportError::Timeout);
            };
            done.status.map_err(|e| self.failed(e))?;
            let mut buf = done.buffer;
            buf.clear();
            self.spare.push(buf);
        }
        Ok(())
    }

    fn out_buffer(&mut self) -> Buffer {
        self.spare
            .pop()
            .unwrap_or_else(|| self.bulk_out.allocate(CHUNK))
    }

    /// What a failed transfer means. Unplugging shows on some systems as a stalled or
    /// failed transfer (Windows: "endpoint stalled") before the device is gone from the
    /// list: if it goes within a moment, the phone was disconnected.
    fn failed(&self, e: nusb::transfer::TransferError) -> TransportError {
        let err = transport_error(e);
        if !matches!(err, TransportError::Other(_)) {
            return err;
        }
        let deadline = Instant::now() + GONE_GRACE;
        loop {
            if !self.present() {
                return TransportError::Disconnected;
            }
            if Instant::now() >= deadline {
                return err;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// Whether the device is still plugged in (true when the list cannot be read).
    fn present(&self) -> bool {
        nusb::list_devices()
            .wait()
            .map(|mut all| all.any(|d| d.id() == self.id))
            .unwrap_or(true)
    }

    /// One read of `buf.len()` bytes rounded up to whole packets (at most [`CHUNK`]).
    fn receive_exact(&mut self, buf: &mut [u8]) -> Result<usize, TransportError> {
        // A read that timed out earlier is still queued: its data comes first.
        if self.bulk_in.pending() == 0 {
            let want = exact_len(buf.len(), self.bulk_in.max_packet_size());
            let mut b = self
                .in_spare
                .take()
                .unwrap_or_else(|| self.bulk_in.allocate(CHUNK));
            b.clear();
            b.set_requested_len(want);
            self.bulk_in.submit(b);
        }
        let Some(done) = self.bulk_in.wait_next_complete(TIMEOUT) else {
            return Err(TransportError::Timeout);
        };
        if let Err(e) = done.status {
            self.in_spare = Some(done.buffer);
            return Err(self.failed(e));
        }
        let data = done.buffer.get(..done.actual_len).unwrap_or_default();
        let n = buf.len().min(data.len());
        if let (Some(dst), Some(src)) = (buf.get_mut(..n), data.get(..n)) {
            dst.copy_from_slice(src);
        }
        self.partial
            .extend(data.get(n..).unwrap_or_default().iter().copied());
        self.in_spare = Some(done.buffer);
        Ok(n)
    }

    fn drain(&mut self) {
        self.bulk_in.cancel_all();
        self.bulk_out.cancel_all();
        while self.bulk_in.pending() > 0 {
            if self
                .bulk_in
                .wait_next_complete(Duration::from_secs(1))
                .is_none()
            {
                break;
            }
        }
        while self.bulk_out.pending() > 0 {
            match self.bulk_out.wait_next_complete(Duration::from_secs(1)) {
                Some(done) => {
                    let mut buf = done.buffer;
                    buf.clear();
                    self.spare.push(buf);
                }
                None => break,
            }
        }
        self.partial.clear();
        self.sent = 0;
    }
}

impl Transport for UsbTransport {
    fn send(&mut self, bytes: &[u8], end_of_container: bool) -> Result<(), TransportError> {
        for piece in bytes.chunks(CHUNK) {
            self.reap_out(DEPTH - 1)?;
            let mut buf = self.out_buffer();
            buf.extend_from_slice(piece);
            self.bulk_out.submit(buf);
            self.sent += piece.len() as u64;
        }
        if end_of_container {
            if needs_zlp(self.sent, self.bulk_out.max_packet_size()) {
                self.reap_out(DEPTH - 1)?;
                let buf = self.out_buffer();
                self.bulk_out.submit(buf);
            }
            self.sent = 0;
            // Wait for the whole container so a failure shows up here, not as a timeout
            // on the answer.
            self.reap_out(0)?;
        }
        Ok(())
    }

    fn receive(&mut self, buf: &mut [u8]) -> Result<usize, TransportError> {
        if !self.partial.is_empty() {
            let n = buf.len().min(self.partial.len());
            for (dst, src) in buf.iter_mut().zip(self.partial.drain(..n)) {
                *dst = src;
            }
            return Ok(n);
        }
        if self.exact {
            return self.receive_exact(buf);
        }
        self.prime();
        let Some(done) = self.bulk_in.wait_next_complete(TIMEOUT) else {
            return Err(TransportError::Timeout);
        };
        if let Err(e) = done.status {
            // Re-queue so the endpoint stays usable after a stall is cleared.
            self.bulk_in.submit(done.buffer);
            return Err(self.failed(e));
        }
        let data = done.buffer.get(..done.actual_len).unwrap_or_default();
        let n = buf.len().min(data.len());
        if let (Some(dst), Some(src)) = (buf.get_mut(..n), data.get(..n)) {
            dst.copy_from_slice(src);
        }
        self.partial
            .extend(data.get(n..).unwrap_or_default().iter().copied());
        let mut again = done.buffer;
        again.clear();
        again.set_requested_len(CHUNK);
        self.bulk_in.submit(again);
        Ok(n)
    }

    fn discard_stale(&mut self, quiet: Duration) {
        if self.exact && self.bulk_in.pending() == 0 {
            let buf = self.bulk_in.allocate(CHUNK);
            self.bulk_in.submit(buf);
        }
        self.prime();
        // Bounded: a device that keeps talking is not stale, and the handshake copes.
        for _ in 0..64 {
            let Some(done) = self.bulk_in.wait_next_complete(quiet) else {
                break;
            };
            let mut again = done.buffer;
            again.clear();
            again.set_requested_len(CHUNK);
            self.bulk_in.submit(again);
        }
        if self.exact {
            // A big read left queued would bring back the wait exact reads avoid.
            self.bulk_in.cancel_all();
            while self.bulk_in.pending() > 0 {
                if self.bulk_in.wait_next_complete(quiet).is_none() {
                    break;
                }
            }
        }
        self.partial.clear();
    }

    fn listen(&mut self, sink: RawSink) {
        let address = self.interface.descriptor().and_then(|d| {
            d.endpoints()
                .find(|e| e.transfer_type() == TransferType::Interrupt && e.address() & 0x80 != 0)
                .map(|e| e.address())
        });
        // The old one first: an endpoint has one owner.
        self.listener = None;
        self.listener = address
            .and_then(|a| self.interface.endpoint::<Interrupt, In>(a).ok())
            .filter(|e| e.max_packet_size() > 0)
            .and_then(|e| Listener::start(e, sink));
    }

    fn cancel(&mut self, transaction: u32) -> Result<(), TransportError> {
        self.drain();
        let mut data = Vec::with_capacity(6);
        data.extend_from_slice(&CANCEL_CODE.to_le_bytes());
        data.extend_from_slice(&transaction.to_le_bytes());
        let index = u16::from(self.interface.interface_number());
        self.interface
            .control_out(
                ControlOut {
                    control_type: ControlType::Class,
                    recipient: Recipient::Interface,
                    request: CANCEL_REQUEST,
                    value: 0,
                    index,
                    data: &data,
                },
                CONTROL_TIMEOUT,
            )
            .wait()
            .map_err(|e| self.failed(e))?;
        // Wait until the phone says it is ready again.
        let deadline = Instant::now() + TIMEOUT;
        loop {
            let status = self
                .interface
                .control_in(
                    ControlIn {
                        control_type: ControlType::Class,
                        recipient: Recipient::Interface,
                        request: GET_DEVICE_STATUS,
                        value: 0,
                        index,
                        length: 20,
                    },
                    CONTROL_TIMEOUT,
                )
                .wait()
                .map_err(|e| self.failed(e))?;
            let code = status
                .get(2..4)
                .and_then(|c| <[u8; 2]>::try_from(c).ok())
                .map(u16::from_le_bytes)
                .unwrap_or(STATUS_OK);
            if code == STATUS_OK {
                break;
            }
            if Instant::now() > deadline {
                return Err(TransportError::Timeout);
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = self.bulk_in.clear_halt().wait();
        let _ = self.bulk_out.clear_halt().wait();
        self.prime();
        Ok(())
    }
}

impl Drop for UsbTransport {
    fn drop(&mut self) {
        self.drain();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gnomes_mount_of_this_phone_is_found_by_serial() {
        let listed = "Volume(0): Pixel 7\n  Type: GProxyVolume (GProxyVolumeMonitorMTP)\n  \
            Mount(0): Pixel 7 -> mtp://Google_Pixel_7_2C191FDH2007AC/\n\
            Mount(1): other -> mtp://Google_Pixel_8_OTHER123/\n\
            Mount(2): disk -> file:///media/usb\n";
        assert_eq!(
            gnome_mount(listed, "2C191FDH2007AC").as_deref(),
            Some("mtp://Google_Pixel_7_2C191FDH2007AC/")
        );
        assert_eq!(gnome_mount(listed, "007AC"), None, "a whole serial only");
        assert_eq!(gnome_mount(listed, "missing"), None);
    }

    #[test]
    fn programs_holding_a_phone_are_named_for_the_user() {
        assert_eq!(who("gvfsd-mtp"), "the desktop's file manager (GNOME Files)");
        assert_eq!(who("kiod6"), "the desktop's file manager (KDE)");
        assert_eq!(who("jmtpfs"), "another program (jmtpfs)");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_process_moving_data_is_copying_and_an_idle_one_is_not() {
        use std::io::Write as _;
        let mut child = std::process::Command::new("sleep")
            .arg("5")
            .spawn()
            .expect("sleep");
        assert!(!copying(child.id()), "an idle process");
        let _ = child.kill();
        let _ = child.wait();
        assert!(!copying(u32::MAX), "no such process");
        // This test's own process writes 8 MB while it is watched.
        let path = std::env::temp_dir().join(format!("fm-copying-{}", std::process::id()));
        let writer = std::thread::spawn({
            let path = path.clone();
            move || {
                let mut f = std::fs::File::create(&path).expect("create");
                let block = vec![0u8; 64 << 10];
                for _ in 0..128 {
                    f.write_all(&block).expect("write");
                    std::thread::sleep(Duration::from_millis(2));
                }
            }
        });
        let busy = copying(std::process::id());
        writer.join().expect("writer");
        let _ = std::fs::remove_file(&path);
        assert!(busy);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_process_holding_a_file_is_found() {
        let dir = std::env::temp_dir().join(format!("fm-holder-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("node");
        let held = std::fs::File::create(&path).expect("create");
        let found = holder_of(&path, 0);
        assert!(found.is_some_and(|(pid, c)| pid == std::process::id() && !c.is_empty()));
        assert_eq!(
            holder_of(&path, std::process::id()),
            None,
            "ourselves skipped"
        );
        drop(held);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn exact_reads_ask_for_whole_packets_and_no_more() {
        assert_eq!(exact_len(24, 512), 512, "an ADB header");
        assert_eq!(
            exact_len(512, 512),
            512,
            "a message filling its packet ends the read"
        );
        assert_eq!(exact_len(513, 512), 1024);
        assert_eq!(exact_len(0, 512), 512);
        assert_eq!(exact_len(CHUNK + 1, 512), CHUNK);
        assert_eq!(exact_len(100, 0), 100, "a broken descriptor");
    }

    #[test]
    fn recognises_mtp_interfaces() {
        assert!(is_mtp_interface(6, 1, 1, None), "PTP class");
        assert!(is_mtp_interface(0xFF, 0xFF, 0, Some("MTP")), "Android MTP");
        assert!(
            !is_mtp_interface(0xFF, 0xFF, 0, None),
            "unnamed vendor interface"
        );
        assert!(
            !is_mtp_interface(0xFF, 0x42, 1, Some("ADB Interface")),
            "ADB"
        );
        assert!(!is_mtp_interface(8, 6, 0x50, None), "mass storage");
    }

    #[test]
    fn zero_length_packets_end_exact_multiples() {
        assert!(needs_zlp(512, 512));
        assert!(needs_zlp(CHUNK as u64 * 3, 512));
        assert!(!needs_zlp(12, 512));
        assert!(!needs_zlp(0, 512));
        assert!(!needs_zlp(1024, 0));
    }

    /// Manual: with a phone in File transfer mode plugged into this computer,
    /// `cargo test -p fm-fs-mtp --lib usb::tests::real_phone -- --ignored --nocapture`.
    #[test]
    #[ignore = "needs a phone on USB"]
    fn real_phone() {
        let found = candidates().unwrap_or_default();
        let Some(c) = found.first() else {
            println!("no MTP device found");
            return;
        };
        println!("{} ({})", c.name(), c.key());
        let t = match UsbTransport::open(c) {
            Ok(t) => t,
            Err(e) => panic!("open: {e}"),
        };
        let mut s = match crate::session::Session::open(t) {
            Ok(s) => s,
            Err(e) => panic!("session: {e}"),
        };
        println!("{:?}", s.device().model);
        for (id, info) in s.storages().unwrap_or_default() {
            let started = Instant::now();
            let root = s.list(id, crate::ops::special::ROOT).unwrap_or_default();
            println!(
                "{} — {} entries in {:?}",
                info.description,
                root.len(),
                started.elapsed()
            );
        }
        s.close();
    }

    #[test]
    fn adb_interfaces_are_recognised_and_only_them() {
        assert!(is_adb_interface(0xFF, 0x42, 1));
        assert!(!is_adb_interface(0xFF, 0x42, 3), "fastboot");
        assert!(!is_adb_interface(0xFF, 0xFF, 0), "Android's MTP interface");
        assert!(!is_adb_interface(6, 1, 1), "PTP");
    }

    /// With USB debugging on: authenticates (tap Allow on the phone), lists and times a
    /// folder over ADB sync.
    /// `cargo test -p fm-fs-mtp --lib usb::tests::real_phone_adb -- --ignored --nocapture`.
    #[test]
    #[ignore = "needs a phone with USB debugging on"]
    fn real_phone_adb() {
        use crate::adb::{AdbKey, Connection, PROMPT, Sync};
        let found = adb_candidates().unwrap_or_default();
        let Some(c) = found.first() else {
            println!("no phone with USB debugging found");
            return;
        };
        println!("{} ({})", c.name(), c.key());
        let t = UsbTransport::open_adb(c).unwrap_or_else(|e| panic!("open: {e}"));
        let key = AdbKey::session().unwrap_or_else(|e| panic!("key: {e}"));
        println!("tap Allow on the phone if it asks");
        let mut conn = Connection::connect(t, &key, PROMPT).unwrap_or_else(|e| panic!("{e}"));
        println!("{:?}", conn.banner().property("ro.product.model"));
        let mut s = Sync::open(&mut conn).unwrap_or_else(|e| panic!("sync: {e}"));
        let started = Instant::now();
        let list = s.list("/sdcard/DCIM/Camera").unwrap_or_default();
        println!(
            "DCIM/Camera: {} entries in {:?}",
            list.len(),
            started.elapsed()
        );
        if let Some(big) = list
            .iter()
            .filter(|d| d.stat.is_file())
            .max_by_key(|d| d.stat.size)
        {
            let started = Instant::now();
            let path = format!("/sdcard/DCIM/Camera/{}", big.name);
            let n = s
                .recv(&path, &mut std::io::sink(), &crate::session::never)
                .unwrap_or_else(|e| panic!("recv: {e}"));
            let secs = started.elapsed().as_secs_f64();
            println!("{}: {n} bytes, {:.1} MB/s", big.name, n as f64 / secs / 1e6);
        }
    }
}
