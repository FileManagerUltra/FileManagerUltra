//! Phones through `Session`: listing, copying both ways and errors, against the in-process
//! MTP device (change `add-phone-backend`).
#![allow(clippy::expect_used, clippy::panic)]

use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::json;

use fm_engine::{FileOps, JobId, OpState, Session};
use fm_fs_mtp::fake::FakeDevice;
use fm_fs_mtp::session::Transport;
use fm_fs_mtp::{MtpFs, device_key};
use fm_testkit::MemFs;
use fm_vfs::VfsUri;

const STORE: &str = "Internal shared storage";

fn phone(path: &str) -> VfsUri {
    VfsUri::mtp_root(&device_key("18d1-4ee1-TEST"))
        .and_then(|r| r.with_path(path))
        .expect("phone uri")
}

fn session(dev: &FakeDevice, local: &MemFs) -> Session {
    let mut s = Session::new().expect("session");
    s.backends.register(Arc::new(local.clone()));
    let dev = dev.clone();
    s.backends
        .register_mtp(Arc::new(MtpFs::with_transport(Box::new(move |_| {
            Ok(Box::new(dev.transport()) as Box<dyn Transport>)
        }))));
    s
}

fn poll_until(s: &mut Session, what: &str, mut done: impl FnMut(&mut Session) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        s.poll();
        if done(s) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn finish(s: &mut Session, id: JobId) -> OpState {
    poll_until(s, "job to finish", |s| {
        s.fileops.get(id).is_some_and(|j| !j.state.is_running())
    });
    s.fileops.get(id).expect("job").state.clone()
}

fn only_job(ops: &FileOps) -> JobId {
    ops.jobs().last().expect("a job").id
}

fn names(s: &Session, at: &VfsUri) -> Vec<String> {
    let mut v: Vec<String> = s
        .dirs
        .entries(at)
        .map(|e| e.iter().map(|x| x.name.clone()).collect())
        .unwrap_or_default();
    v.sort();
    v
}

#[test]
fn a_phone_lists_its_storages_and_folders() {
    let dev = FakeDevice::new();
    let dcim = dev.add_folder(0, "DCIM");
    dev.add_file(dcim, "IMG_0001.jpg", b"jpeg");
    let mut s = session(&dev, &MemFs::new());
    let root = phone("/");
    s.ensure_read(root.clone()).expect("read");
    poll_until(&mut s, "phone root", |s| s.dirs.state(&root).is_ready());
    assert_eq!(names(&s, &root), [STORE]);
    let photos = phone(&format!("/{STORE}/DCIM"));
    s.ensure_read(photos.clone()).expect("read");
    poll_until(&mut s, "photos", |s| s.dirs.state(&photos).is_ready());
    assert_eq!(names(&s, &photos), ["IMG_0001.jpg"]);
}

#[test]
fn files_copy_to_the_phone_and_back() {
    let dev = FakeDevice::new();
    let local = MemFs::new();
    let data: Vec<u8> = (0..3_000_000u32).map(|i| (i % 251) as u8).collect();
    local.put_str("/src/video.mp4", &data).expect("put");
    local.put_str("/src/notes/a.txt", b"hello").expect("put");
    local.mkdirs_str("/back").expect("dir");
    let mut s = session(&dev, &local);
    let store = phone(&format!("/{STORE}"));

    s.dispatch(
        "file.copy",
        &json!({"sources": ["/src/video.mp4", "/src/notes"], "dest": store.to_string()}),
    )
    .expect("copy to phone");
    let id = only_job(&s.fileops);
    assert_eq!(finish(&mut s, id), OpState::Finished);
    let video = dev.find(0, "video.mp4").expect("video on the phone");
    assert_eq!(dev.data(video), Some(data.clone()));
    let notes = dev.find(0, "notes").expect("folder on the phone");
    let a = dev.find(notes, "a.txt").expect("file in the folder");
    assert_eq!(dev.data(a).as_deref(), Some(&b"hello"[..]));
    assert!(
        !dev.ops().is_empty()
            && dev.find(0, ".video.mp4.fmpart").is_none()
            && dev.find(0, "video.mp4.part").is_none(),
        "no temporary files left"
    );

    s.dispatch(
        "file.copy",
        &json!({"sources": [phone(&format!("/{STORE}/video.mp4")).to_string()], "dest": "/back"}),
    )
    .expect("copy from phone");
    let id = only_job(&s.fileops);
    assert_eq!(finish(&mut s, id), OpState::Finished);
    assert_eq!(local.get_str("/back/video.mp4").expect("copied back"), data);
}

#[test]
fn a_locked_phone_says_what_to_do() {
    let dev = FakeDevice::new();
    dev.lock_screen(true);
    let mut s = session(&dev, &MemFs::new());
    let root = phone("/");
    s.ensure_read(root.clone()).expect("read");
    poll_until(&mut s, "phone root", |s| {
        matches!(s.dirs.state(&root), fm_engine::DirState::Failed { .. })
    });
    let shown = format!("{:?}", s.dirs.state(&root));
    assert!(shown.contains("Unlock your phone"), "{shown}");
}

/// A session with one Files pane on `at`, checking phones every second.
fn showing(dev: &FakeDevice, at: &VfsUri) -> Session {
    let mut s = session(dev, &MemFs::new());
    s.prefs.remote_poll_secs = 1;
    let pane = s.layout.focused();
    s.layout.state_mut(pane).expect("pane").navigate(at.clone());
    s.ensure_read(at.clone()).expect("read");
    s
}

/// Poll for longer than two refresh intervals.
fn idle(s: &mut Session) {
    let end = Instant::now() + Duration::from_millis(2300);
    while Instant::now() < end {
        s.poll();
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn revision(s: &Session, at: &VfsUri) -> Option<u64> {
    match s.dirs.state(at) {
        fm_engine::DirState::Ready { revision, .. } => Some(revision),
        _ => None,
    }
}

#[test]
fn a_phone_pane_shows_changes_by_itself() {
    let dev = FakeDevice::new();
    let dcim = dev.add_folder(0, "DCIM");
    let a = dev.add_file(dcim, "a.jpg", b"a");
    dev.add_file(dcim, "b.jpg", b"b");
    let at = phone(&format!("/{STORE}/DCIM"));
    let mut s = showing(&dev, &at);
    poll_until(&mut s, "listing", |s| s.dirs.state(&at).is_ready());
    let pane = s.layout.focused();
    s.dispatch("edit.select_all", &json!(null)).expect("select");

    // Nothing changed: the pane is not redrawn, and no full listing was asked for.
    let before = revision(&s, &at);
    dev.clear_ops();
    idle(&mut s);
    assert_eq!(revision(&s, &at), before);
    assert!(!dev.ops().is_empty(), "the folder was checked");
    assert!(
        dev.ops()
            .iter()
            .all(|o| *o == fm_fs_mtp::ops::op::GET_OBJECT_HANDLES)
    );

    dev.add_file(dcim, "c.jpg", b"c");
    dev.remove(a);
    poll_until(&mut s, "the change", |s| {
        names(s, &at) == ["b.jpg", "c.jpg"]
    });
    let listing = &s.layout.state(pane).expect("pane").listing;
    assert!(listing.is_selected("b.jpg"), "selection kept");
    assert!(!listing.is_selected("c.jpg"));

    dev.remove(dcim);
    poll_until(&mut s, "the folder to be gone", |s| {
        matches!(s.dirs.state(&at), fm_engine::DirState::Failed { .. })
    });
}

#[test]
fn hidden_and_released_phones_are_left_alone() {
    let dev = FakeDevice::new();
    let at = phone(&format!("/{STORE}"));
    let mut s = showing(&dev, &at);
    poll_until(&mut s, "listing", |s| s.dirs.state(&at).is_ready());
    let phone_pane = s.layout.focused();
    s.dispatch("pane.split.horizontal", &json!(null))
        .expect("split");
    let other = s.layout.focused();
    assert_ne!(other, phone_pane);
    s.layout
        .state_mut(other)
        .expect("pane")
        .navigate(VfsUri::root_file());
    s.layout.maximized = Some(other);
    dev.clear_ops();
    idle(&mut s);
    assert!(dev.ops().is_empty(), "hidden: {:?}", dev.ops());

    s.layout.maximized = None;
    let key = at.mtp_device().expect("key").to_owned();
    s.backends.mtp().expect("mtp").release(&key);
    dev.clear_ops();
    idle(&mut s);
    assert!(dev.ops().is_empty(), "released: {:?}", dev.ops());
    assert!(s.backends.mtp().expect("mtp").is_released(&key));
}

#[test]
fn a_locked_phone_opens_once_unlocked() {
    let dev = FakeDevice::new();
    dev.lock_screen(true);
    let root = phone("/");
    let mut s = showing(&dev, &root);
    poll_until(&mut s, "phone root", |s| {
        matches!(s.dirs.state(&root), fm_engine::DirState::Failed { .. })
    });
    dev.lock_screen(false);
    poll_until(&mut s, "the storages", |s| names(s, &root) == [STORE]);
}

#[test]
fn a_change_the_phone_reports_shows_at_once() {
    let dev = FakeDevice::new();
    let dcim = dev.add_folder(0, "DCIM");
    let at = phone(&format!("/{STORE}/DCIM"));
    let mut s = showing(&dev, &at);
    s.prefs.remote_poll_secs = 60;
    poll_until(&mut s, "listing", |s| s.dirs.state(&at).is_ready());
    s.poll();
    let photo = dev.add_file(dcim, "new.jpg", b"jpeg");
    dev.emit(fm_fs_mtp::ops::ev::OBJECT_ADDED, photo);
    // Well within the minute between regular checks.
    poll_until(&mut s, "the photo", |s| names(s, &at) == ["new.jpg"]);
}
