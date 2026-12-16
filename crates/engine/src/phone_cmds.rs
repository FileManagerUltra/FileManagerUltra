//! Phones: fast transfers over USB debugging (change `add-phone-backend`, decision D3b).
//!
//! The switch is per phone, remembered by its device key (16 hex digits, not a secret; no
//! ADB key is stored, so the phone asks to allow this computer once per app session).
//! Connecting may wait up to a minute for the user to tap "Allow USB debugging?", so it runs
//! on its own thread and reports through [`Session::poll`]. Nothing here turns USB
//! debugging on, and nothing connects over it unless the user switched fast transfers on
//! for that phone.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, sync_channel};
use std::time::Instant;

pub use fm_fs_mtp::FastPath;
use fm_fs_mtp::MtpFs;
use fm_vfs::{FmError, VfsUri};

use crate::Params;
use crate::Session;
use crate::devices::{Device, display_label};
use crate::prefs::{MAX_FAST_PHONES, is_phone_key};
use crate::registry::CommandSpec;

/// What the user sees while the phone may be asking.
pub const ALLOW_PROMPT: &str =
    "If the phone asks \"Allow USB debugging?\", unlock it and tap Allow";

/// Connects and releases in progress.
#[derive(Debug, Default)]
pub struct PhoneLinks {
    connecting: Vec<Connect>,
    releasing: Vec<Release>,
}

/// A release running on its own thread (giving a phone back to GNOME takes a moment);
/// `rx` says whether GNOME was asked to mount it again.
#[derive(Debug)]
struct Release {
    key: String,
    name: String,
    rx: Receiver<bool>,
}

#[derive(Debug)]
struct Connect {
    key: String,
    name: String,
    rx: Receiver<Result<(), FmError>>,
}

impl PhoneLinks {
    fn start(&mut self, mtp: &Arc<MtpFs>, key: String, name: String) {
        if self.connecting.iter().any(|c| c.key == key) {
            return;
        }
        let (tx, rx) = sync_channel(1);
        let (fs, k) = (Arc::clone(mtp), key.clone());
        let spawned = std::thread::Builder::new()
            .name("fm-adb-connect".into())
            .spawn(move || {
                let _ = tx.send(fs.connect_fast_path(&k));
            });
        if spawned.is_ok() {
            self.connecting.push(Connect { key, name, rx });
        }
    }

    /// Whether a release of `key` is running.
    pub fn releasing(&self, key: &str) -> bool {
        self.releasing.iter().any(|r| r.key == key)
    }

    /// Whether a connect is running for `key` (the phone may be asking the user).
    pub fn connecting(&self, key: &str) -> bool {
        self.connecting.iter().any(|c| c.key == key)
    }
}

impl Session {
    /// A Devices entry's fast-transfer state; `None` when it is not a phone.
    pub fn phone_fast_path(&self, device: &Device) -> Option<FastPath> {
        let key = device.mount.mtp_device()?;
        let on = self.prefs.phones_fast_path.iter().any(|k| k == key);
        let state = self
            .backends
            .mtp()
            .map_or(FastPath::Off, |m| m.fast_path(key));
        Some(match state {
            // Switched on, not applied yet (before the next Devices scan).
            FastPath::Off if on => FastPath::Connecting,
            other => other,
        })
    }

    /// Switch fast transfers on for listed phones that have it on, and connect those that
    /// are due (newly plugged in, or their connection was lost). Runs after every Devices
    /// scan.
    pub(crate) fn connect_phone_links(&mut self) {
        let Some(mtp) = self.backends.mtp().cloned() else {
            return;
        };
        let phones: Vec<(String, String)> = self
            .volumes
            .entries()
            .iter()
            .filter_map(|d| Some((d.mount.mtp_device()?.to_owned(), d.name.clone())))
            .filter(|(key, _)| self.prefs.phones_fast_path.contains(key))
            .collect();
        for (key, name) in phones {
            mtp.set_fast_path(&key, true);
            if mtp.fast_path_pending(&key) {
                self.phone_links.start(&mtp, key, name);
            }
        }
    }

    /// Report finished connects and releases.
    pub(crate) fn pump_phone_links(&mut self) -> bool {
        let mut changed = self.pump_releases();
        if self.phone_links.connecting.is_empty() {
            return changed;
        }
        let mut running = Vec::new();
        for c in std::mem::take(&mut self.phone_links.connecting) {
            let name = display_label(&c.name);
            match c.rx.try_recv() {
                Err(TryRecvError::Empty) => running.push(c),
                Ok(Ok(())) => {
                    changed = true;
                    let on = self
                        .backends
                        .mtp()
                        .is_some_and(|m| m.fast_path(&c.key) == FastPath::On);
                    if on {
                        self.info =
                            Some((format!("Fast transfers are on for {name}"), Instant::now()));
                    }
                }
                Ok(Err(e)) => {
                    changed = true;
                    let why = match &e {
                        FmError::Backend { message, .. } => message.clone(),
                        other => other.to_string(),
                    };
                    self.notice = Some(format!("Fast transfers for {name} are unavailable: {why}"));
                }
                Err(TryRecvError::Disconnected) => changed = true,
            }
        }
        self.phone_links.connecting = running;
        changed
    }
}

impl Session {
    fn pump_releases(&mut self) -> bool {
        let mut changed = false;
        let mut running = Vec::new();
        for r in std::mem::take(&mut self.phone_links.releasing) {
            let name = display_label(&r.name);
            let back = match r.rx.try_recv() {
                Err(TryRecvError::Empty) => {
                    running.push(r);
                    continue;
                }
                Ok(back) => back,
                Err(TryRecvError::Disconnected) => false,
            };
            changed = true;
            let msg = if back {
                format!("{name} is released and back in GNOME Files")
            } else {
                format!("{name} is released: you can unplug it, or use it in another program")
            };
            self.info = Some((msg, Instant::now()));
        }
        self.phone_links.releasing = running;
        changed
    }
}

fn release_invalid(message: &str) -> FmError {
    FmError::InvalidParams(format!("devices.release: {message}"))
}

/// `devices.release`: close this app's connections to a listed phone.
fn release(s: &mut Session, params: &Params) -> Result<(), FmError> {
    let uri = params
        .as_object()
        .and_then(|o| o.get("uri"))
        .and_then(Params::as_str)
        .ok_or_else(|| release_invalid("expected {uri: string}"))?;
    let uri = VfsUri::parse(uri)?;
    let device = s
        .volumes
        .entries()
        .iter()
        .find(|d| d.mount == uri && d.removal == crate::devices::Removal::Release)
        .cloned()
        .ok_or_else(|| release_invalid("not a listed phone"))?;
    let key = device
        .mount
        .mtp_device()
        .filter(|k| is_phone_key(k))
        .map(str::to_owned)
        .ok_or_else(|| release_invalid("not a listed phone"))?;
    let mtp = s
        .backends
        .mtp()
        .cloned()
        .ok_or(FmError::Unsupported("phones are not available"))?;
    if s.phone_links.releasing(&key) {
        return Err(FmError::backend("devices", "This phone is being released"));
    }
    if s.fileops.uses_volume(&device.mount) {
        return Err(FmError::backend(
            "devices",
            "A copy to or from this phone is running. Wait for it to finish or cancel it first.",
        ));
    }
    // Panes leave the phone, so they do not open it again at once.
    if let Some(home) = s
        .standard_places
        .0
        .iter()
        .find(|p| p.kind == crate::places_cmds::PlaceKind::Home)
        .map(|p| p.uri.clone())
    {
        s.evacuate_volume(&device.mount, &home);
    }
    s.dirs
        .invalidate_where(|u| device.mount.is_same_or_descendant_of(u));
    s.phone_links.connecting.retain(|c| c.key != key);
    let (tx, rx) = sync_channel(1);
    let k = key.clone();
    std::thread::Builder::new()
        .name("fm-phone-release".into())
        .spawn(move || {
            let _ = tx.send(mtp.release(&k));
        })
        .map_err(FmError::Io)?;
    s.phone_links.releasing.push(Release {
        key,
        name: device.name.clone(),
        rx,
    });
    s.info = Some((
        format!("Releasing {}", display_label(&device.name)),
        Instant::now(),
    ));
    Ok(())
}

fn invalid(message: &str) -> FmError {
    FmError::InvalidParams(format!("devices.phone_fast_path: {message}"))
}

fn set_fast_path(s: &mut Session, params: &Params) -> Result<(), FmError> {
    let obj = params
        .as_object()
        .ok_or_else(|| invalid("expected {uri: string, on: bool}"))?;
    let uri = obj
        .get("uri")
        .and_then(Params::as_str)
        .ok_or_else(|| invalid("uri must be a string"))?;
    let on = obj
        .get("on")
        .and_then(Params::as_bool)
        .ok_or_else(|| invalid("on must be true or false"))?;
    let uri = VfsUri::parse(uri)?;
    let device = s
        .volumes
        .entries()
        .iter()
        .find(|d| d.mount == uri && d.mount.mtp_device().is_some())
        .cloned()
        .ok_or_else(|| invalid("not a listed phone"))?;
    let key = device
        .mount
        .mtp_device()
        .filter(|k| is_phone_key(k))
        .map(str::to_owned)
        .ok_or_else(|| invalid("not a listed phone"))?;
    let mtp = s
        .backends
        .mtp()
        .cloned()
        .ok_or(FmError::Unsupported("phones are not available"))?;
    let name = display_label(&device.name);
    // Off and on again starts over, so "on" also retries a phone that refused.
    s.prefs.phones_fast_path.retain(|k| *k != key);
    s.phone_links.connecting.retain(|c| c.key != key);
    mtp.set_fast_path(&key, false);
    if !on {
        s.info = Some((format!("Fast transfers are off for {name}"), Instant::now()));
        return Ok(());
    }
    if s.prefs.phones_fast_path.len() >= MAX_FAST_PHONES {
        s.prefs.phones_fast_path.remove(0);
    }
    s.prefs.phones_fast_path.push(key.clone());
    mtp.set_fast_path(&key, true);
    s.phone_links.start(&mtp, key, device.name);
    s.info = Some((ALLOW_PROMPT.to_owned(), Instant::now()));
    Ok(())
}

fn has_phone(s: &Session) -> bool {
    s.backends.mtp().is_some()
        && s.volumes
            .entries()
            .iter()
            .any(|d| d.mount.mtp_device().is_some())
}

pub fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec {
            id: "devices.release",
            label: "Release Phone",
            menu: &["Go", "Devices", "Release Phone"],
            shortcut: None,
            params: "{uri: string} - a listed phone; closes this app's connections to it",
            enabled: has_phone,
            run: release,
        },
        CommandSpec {
            id: "devices.phone_fast_path",
            label: "Fast Phone Transfers",
            menu: &["Go", "Devices", "Fast Phone Transfers"],
            shortcut: None,
            params: "{uri: string, on: bool} - a listed phone; on copies to and from its main storage over USB debugging",
            enabled: has_phone,
            run: set_fast_path,
        },
    ]
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use fm_fs_mtp::adb::fake::FakeAdb;
    use fm_fs_mtp::fake::FakeDevice;
    use fm_fs_mtp::session::Transport;
    use fm_vfs::Vfs;
    use serde_json::json;

    use super::*;
    use crate::devices::Removal;

    fn phone_key() -> String {
        fm_fs_mtp::device_key("18d1-4ee2-TEST")
    }

    fn phone_device() -> Device {
        Device {
            name: "Pixel 7".into(),
            mount: VfsUri::mtp_root(&phone_key()).expect("uri"),
            filesystem: "MTP".into(),
            total: None,
            free: None,
            identity: phone_key(),
            removal: Removal::Release,
            image: None,
        }
    }

    /// A session with a phone listed in Devices, its MTP and ADB sides faked.
    fn session(adb: &FakeAdb) -> (Session, Arc<MtpFs>) {
        let mtp = FakeDevice::new();
        mtp.add_file(0, "over-mtp.txt", b"m");
        let a = adb.clone();
        let fs = Arc::new(
            MtpFs::with_transport(Box::new(move |_| {
                Ok(Box::new(mtp.transport()) as Box<dyn Transport>)
            }))
            .with_adb(Box::new(move |_| {
                Ok(Box::new(a.transport()) as Box<dyn Transport>)
            })),
        );
        let mut s = Session::new().expect("session");
        s.backends.register_mtp(Arc::clone(&fs));
        s.volumes.replace(vec![phone_device()]);
        (s, fs)
    }

    fn settle(s: &mut Session) {
        for _ in 0..500 {
            s.pump_phone_links();
            if !s.phone_links.connecting(&phone_key()) {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn names(fs: &MtpFs) -> Vec<String> {
        let at = VfsUri::mtp_root(&phone_key())
            .and_then(|r| r.join("Internal shared storage"))
            .expect("uri");
        let mut v: Vec<String> = fs
            .read_dir(&at)
            .unwrap_or_default()
            .into_iter()
            .map(|e| e.name)
            .collect();
        v.sort();
        v
    }

    #[test]
    fn malformed_params_and_unlisted_targets_change_nothing() {
        let adb = FakeAdb::new();
        let (mut s, fs) = session(&adb);
        let phone = phone_device().mount.to_string();
        for params in [
            Params::Null,
            json!({}),
            json!({"uri": phone}),
            json!({"uri": phone, "on": "yes"}),
            json!({"uri": 4, "on": true}),
            json!({"uri": "/", "on": true}),
            json!({"uri": format!("{phone}Internal shared storage"), "on": true}),
            json!({"uri": "mtp://0123456789abcdef/", "on": true}),
            json!({"uri": "x".repeat(100_000), "on": true}),
        ] {
            assert!(
                s.dispatch("devices.phone_fast_path", &params).is_err(),
                "{params}"
            );
        }
        assert!(s.prefs.phones_fast_path.is_empty());
        assert_eq!(fs.fast_path(&phone_key()), FastPath::Off);
        assert_eq!(adb.prompts() + adb.sync_requests(), 0, "never touched ADB");
    }

    #[test]
    fn releasing_closes_the_phone_until_it_is_used_again() {
        let adb = FakeAdb::new();
        adb.add_dir("/sdcard/Over ADB");
        let (mut s, fs) = session(&adb);
        let device = phone_device();
        let target = json!({"uri": device.mount.to_string()});
        s.dispatch(
            "devices.phone_fast_path",
            &json!({"uri": device.mount.to_string(), "on": true}),
        )
        .expect("on");
        settle(&mut s);
        assert_eq!(names(&fs), ["Download", "Over ADB"]);
        for bad in [
            Params::Null,
            json!({}),
            json!({"uri": 4}),
            json!({"uri": "/"}),
            json!({"uri": "mtp://0123456789abcdef/"}),
            json!({"uri": "x".repeat(100_000)}),
        ] {
            assert!(s.dispatch("devices.release", &bad).is_err(), "{bad}");
        }
        s.dispatch("devices.release", &target).expect("release");
        for _ in 0..500 {
            s.pump_phone_links();
            if !s.phone_links.releasing(&phone_key()) {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(
            s.info.as_ref().is_some_and(|i| i.0.contains("is released")),
            "{:?}",
            s.info
        );
        assert_eq!(s.phone_fast_path(&device), Some(FastPath::Released));
        // A Devices scan, thumbnails and the tree leave it closed.
        s.connect_phone_links();
        assert!(!s.phone_links.connecting(&phone_key()));
        assert!(names(&fs).is_empty());
        let storage = device
            .mount
            .join("Internal shared storage")
            .expect("storage");
        s.ensure_read(storage.clone()).expect("tree read");
        for _ in 0..500 {
            s.poll();
            if !matches!(s.dirs.state(&storage), crate::DirState::Loading { .. }) {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(fs.is_released(&phone_key()));
        // Going to it in a pane opens it again.
        s.dirs.invalidate(&storage);
        s.dispatch("nav.open", &json!({"uri": storage.to_string()}))
            .expect("open");
        let _ = s.ensure_read(storage);
        assert!(!fs.is_released(&phone_key()));
        assert_eq!(names(&fs), ["over-mtp.txt"]);
        s.connect_phone_links();
        settle(&mut s);
        assert_eq!(s.phone_fast_path(&device), Some(FastPath::On));
        // Removal commands for drives refuse a phone.
        assert!(s.dispatch("devices.dismount", &target).is_err());
        assert!(s.dispatch("devices.eject", &target).is_err());
    }

    #[test]
    fn switching_on_connects_in_the_background_and_is_remembered() {
        let adb = FakeAdb::new();
        adb.add_dir("/sdcard/Over ADB");
        let (mut s, fs) = session(&adb);
        let device = phone_device();
        assert_eq!(s.phone_fast_path(&device), Some(FastPath::Off));
        s.dispatch(
            "devices.phone_fast_path",
            &json!({"uri": device.mount.to_string(), "on": true}),
        )
        .expect("on");
        assert_eq!(s.prefs.phones_fast_path, [phone_key()]);
        assert_eq!(s.info.as_ref().map(|i| i.0.as_str()), Some(ALLOW_PROMPT));
        settle(&mut s);
        assert_eq!(s.phone_fast_path(&device), Some(FastPath::On));
        assert!(
            s.info
                .as_ref()
                .is_some_and(|i| i.0 == "Fast transfers are on for Pixel 7")
        );
        assert_eq!(names(&fs), ["Download", "Over ADB"]);
        s.dispatch(
            "devices.phone_fast_path",
            &json!({"uri": device.mount.to_string(), "on": false}),
        )
        .expect("off");
        assert!(s.prefs.phones_fast_path.is_empty());
        assert_eq!(s.phone_fast_path(&device), Some(FastPath::Off));
        assert_eq!(names(&fs), ["over-mtp.txt"]);
    }

    #[test]
    fn a_remembered_phone_connects_when_devices_lists_it() {
        let adb = FakeAdb::new();
        let (mut s, fs) = session(&adb);
        s.prefs.phones_fast_path = vec![phone_key()];
        assert_eq!(
            s.phone_fast_path(&phone_device()),
            Some(FastPath::Connecting)
        );
        s.connect_phone_links();
        settle(&mut s);
        assert_eq!(fs.fast_path(&phone_key()), FastPath::On);
        // Later scans do not connect again.
        s.connect_phone_links();
        assert!(!s.phone_links.connecting(&phone_key()));
        assert_eq!(adb.prompts(), 1);
    }

    #[test]
    fn an_unavailable_phone_says_why_and_is_not_retried_by_scans() {
        let mtp = FakeDevice::new();
        let fs = Arc::new(
            MtpFs::with_transport(Box::new(move |_| {
                Ok(Box::new(mtp.transport()) as Box<dyn Transport>)
            }))
            .with_adb(Box::new(|_| {
                Err(fm_fs_mtp::session::TransportError::Disconnected)
            })),
        );
        let mut s = Session::new().expect("session");
        s.backends.register_mtp(Arc::clone(&fs));
        s.volumes.replace(vec![phone_device()]);
        s.dispatch(
            "devices.phone_fast_path",
            &json!({"uri": phone_device().mount.to_string(), "on": true}),
        )
        .expect("on");
        settle(&mut s);
        let notice = s.notice.clone().unwrap_or_default();
        assert!(
            notice.starts_with("Fast transfers for Pixel 7 are unavailable: USB debugging is off"),
            "{notice}"
        );
        assert!(matches!(
            s.phone_fast_path(&phone_device()),
            Some(FastPath::Unavailable(_))
        ));
        s.connect_phone_links();
        assert!(!s.phone_links.connecting(&phone_key()), "no retry loop");
    }
}
