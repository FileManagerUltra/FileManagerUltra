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

/// A Content pane beside the Files pane of `showing`, following it.
fn with_content(s: &mut Session) -> fm_layout::PaneId {
    let files = s.layout.focused();
    let pane = s
        .layout
        .split(files, fm_layout::Axis::Horizontal, 0.5)
        .expect("split");
    s.layout.state_mut(pane).expect("pane").kind = fm_layout::PaneKind::Content;
    s.layout.focus_pane(files).expect("focus");
    pane
}

fn shows(
    s: &Session,
    pane: fm_layout::PaneId,
    what: impl Fn(&fm_content::Content) -> bool,
) -> bool {
    s.contents.slot(pane).is_some_and(
        |slot| matches!(slot.body(), fm_engine::content_cmds::Body::Static(c) if what(c)),
    )
}

/// Poll for `ms`, longer than a selection takes to settle.
fn settle(s: &mut Session, ms: u64) {
    let end = Instant::now() + Duration::from_millis(ms);
    while Instant::now() < end {
        s.poll();
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The one worker of the phone's lane waits until the returned sender is dropped.
fn hold_the_phone(s: &Session) -> std::sync::mpsc::Sender<()> {
    let (release, held) = std::sync::mpsc::channel::<()>();
    s.jobs.submit(fm_engine::JobLane::Mtp, move |_| {
        let _ = held.recv();
        Ok(())
    });
    release
}

#[test]
fn content_shows_an_opened_phone_folder_without_listing_it_again() {
    // Settling before and after the listing arrives: both must cost one listing.
    for slow in [false, true] {
        let dev = FakeDevice::new();
        let dcim = dev.add_folder(0, "DCIM");
        for n in 0..5 {
            dev.add_file(dcim, &format!("{n}.jpg"), b"jpeg");
        }
        let at = phone(&format!("/{STORE}/DCIM"));
        let mut s = session(&dev, &MemFs::new());
        s.prefs.remote_poll_secs = 60;
        let store = phone(&format!("/{STORE}"));
        s.ensure_read(store.clone()).expect("read");
        poll_until(&mut s, "storage", |s| s.dirs.state(&store).is_ready());
        let content = with_content(&mut s);
        let files = s.layout.focused();
        dev.clear_ops();

        let held = slow.then(|| hold_the_phone(&s));
        let state = s.layout.state_mut(files).expect("pane");
        state.navigate(at.clone());
        state.listing.on_current = true;
        s.ensure_read(at.clone()).expect("read");
        if slow {
            settle(&mut s, 300);
        }
        drop(held);
        poll_until(&mut s, "the folder in Content", |s| {
            shows(
                s,
                content,
                |c| matches!(c, fm_content::Content::Dir(d) if d.files == 5),
            )
        });
        assert!(s.dirs.state(&at).is_ready());
        let asked = dev.ops();
        // What one listing takes.
        dev.clear_ops();
        let vfs = s.backends.require(&at).expect("phone");
        vfs.read_dir(&at).expect("listing");
        assert_eq!(asked, dev.ops(), "slow {slow}");
    }
}

#[test]
fn photos_the_user_passed_are_not_read_from_the_phone() {
    use fm_fs_mtp::ops::op;
    let dev = FakeDevice::new();
    let dcim = dev.add_folder(0, "DCIM");
    for n in 0..4 {
        dev.add_file(dcim, &format!("{n}.txt"), format!("photo {n}").as_bytes());
    }
    let at = phone(&format!("/{STORE}/DCIM"));
    let mut s = showing(&dev, &at);
    s.prefs.remote_poll_secs = 60;
    poll_until(&mut s, "listing", |s| s.dirs.state(&at).is_ready());
    let content = with_content(&mut s);
    let files = s.layout.focused();
    settle(&mut s, 300);
    dev.clear_ops();

    let held = hold_the_phone(&s);
    for row in 0..4 {
        let listing = &mut s.layout.state_mut(files).expect("pane").listing;
        listing.on_current = false;
        listing.select_only(Some(&format!("{row}.txt")), row);
        settle(&mut s, 200);
    }
    drop(held);
    poll_until(&mut s, "the last one", |s| {
        shows(
            s,
            content,
            |c| matches!(c, fm_content::Content::Text(t) if t.text().contains("photo 3")),
        )
    });
    settle(&mut s, 300);
    let reads = dev.ops().iter().filter(|o| **o == op::GET_OBJECT).count();
    assert_eq!(reads, 1, "only the file on show, once: {:x?}", dev.ops());
}

#[test]
fn a_phone_set_to_charge_only_opens_once_file_transfer_is_chosen() {
    use fm_fs_mtp::session::TransportError;
    use std::sync::Mutex;

    let dev = FakeDevice::new();
    let root = phone("/");
    let mut s = Session::new().expect("session");
    // Waiting for the phone does not take the refresh interval.
    s.prefs.remote_poll_secs = 60;
    // Why the phone cannot be opened now; `None` once it can.
    let why = Arc::new(Mutex::new(Some(TransportError::Other(
        fm_fs_mtp::CHARGING_ONLY.into(),
    ))));
    let (fake, now) = (dev.clone(), Arc::clone(&why));
    s.backends
        .register_mtp(Arc::new(MtpFs::with_transport(Box::new(
            move |_| match now.lock().expect("state").clone() {
                Some(e) => Err(e),
                None => Ok(Box::new(fake.transport()) as Box<dyn Transport>),
            },
        ))));
    let pane = s.layout.focused();
    s.layout
        .state_mut(pane)
        .expect("pane")
        .navigate(root.clone());
    s.ensure_read(root.clone()).expect("read");
    let says = |s: &Session, text: &str| {
        matches!(s.dirs.state(&root), fm_engine::DirState::Failed { message, .. }
            if message.contains(text))
    };
    poll_until(&mut s, "charge only", |s| says(s, "charge only"));

    // The phone drops off USB while its mode changes: the message stays.
    *why.lock().expect("state") = Some(TransportError::Disconnected);
    idle(&mut s);
    assert!(says(&s, "charge only"), "{:?}", s.dirs.state(&root));

    // It waits for something else now: the pane says what.
    *why.lock().expect("state") = None;
    dev.lock_screen(true);
    poll_until(&mut s, "locked", |s| says(s, "Unlock your phone"));

    dev.lock_screen(false);
    poll_until(&mut s, "the storages", |s| names(s, &root) == [STORE]);
}

/// A phone that takes a moment for every request.
struct Slow(Box<dyn Transport>, Duration);

impl Transport for Slow {
    fn send(&mut self, bytes: &[u8], end: bool) -> Result<(), fm_fs_mtp::session::TransportError> {
        std::thread::sleep(self.1);
        self.0.send(bytes, end)
    }
    fn receive(&mut self, buf: &mut [u8]) -> Result<usize, fm_fs_mtp::session::TransportError> {
        self.0.receive(buf)
    }
    fn cancel(&mut self, transaction: u32) -> Result<(), fm_fs_mtp::session::TransportError> {
        self.0.cancel(transaction)
    }
    fn discard_stale(&mut self, quiet: Duration) {
        self.0.discard_stale(quiet);
    }
    fn listen(&mut self, sink: fm_fs_mtp::events::RawSink) {
        self.0.listen(sink);
    }
}

#[test]
fn a_folder_opens_at_once_while_content_counts_a_large_one() {
    use fm_fs_mtp::ops::op;
    const FILES: usize = 400;
    let dev = FakeDevice::new();
    let dcim = dev.add_folder(0, "DCIM");
    let camera = dev.add_folder(dcim, "Camera");
    for n in 0..FILES {
        dev.add_file(camera, &format!("{n}.jpg"), b"jpeg");
    }
    let music = dev.add_folder(0, "Music");
    dev.add_file(music, "a.mp3", b"mp3");
    let mut s = Session::new().expect("session");
    let fake = dev.clone();
    s.backends
        .register_mtp(Arc::new(MtpFs::with_transport(Box::new(move |_| {
            let slow = Slow(Box::new(fake.transport()), Duration::from_millis(5));
            Ok(Box::new(slow) as Box<dyn Transport>)
        }))));
    s.prefs.remote_poll_secs = 60;
    s.prefs.recursive_content = true;
    let store = phone(&format!("/{STORE}"));
    s.ensure_read(store.clone()).expect("read");
    poll_until(&mut s, "storage", |s| s.dirs.state(&store).is_ready());
    let content = with_content(&mut s);
    let files = s.layout.focused();
    let go = |s: &mut Session, name: &str| {
        let at = phone(&format!("/{STORE}/{name}"));
        let state = s.layout.state_mut(files).expect("pane");
        state.navigate(at.clone());
        state.listing.on_current = true;
        s.ensure_read(at.clone()).expect("read");
        let asked = Instant::now();
        poll_until(s, name, |s| s.dirs.state(&at).is_ready());
        asked.elapsed()
    };
    let infos = |dev: &FakeDevice| {
        dev.ops()
            .iter()
            .filter(|o| **o == op::GET_OBJECT_INFO)
            .count()
    };
    go(&mut s, "DCIM");
    dev.clear_ops();
    // The count takes over two seconds; it is well inside Camera.
    poll_until(&mut s, "counting", |_| infos(&dev) > 40);
    let waited = go(&mut s, "Music");
    assert!(infos(&dev) < FILES / 2, "the count was under way");
    assert!(waited < Duration::from_millis(600), "waited {waited:?}");

    // Back: the folder's own contents show at once, before Camera is counted.
    go(&mut s, "DCIM");
    let back = Instant::now();
    poll_until(&mut s, "a first count", |s| {
        shows(
            s,
            content,
            |c| matches!(c, fm_content::Content::Dir(d) if d.scanning && d.dirs == 1),
        )
    });
    let first = back.elapsed();
    assert!(first < Duration::from_millis(900), "nothing for {first:?}");
    // The count goes on where it was, and is complete.
    poll_until(&mut s, "the count", |s| {
        shows(
            s,
            content,
            |c| matches!(c, fm_content::Content::Dir(d) if !d.scanning && !d.truncated && d.files == FILES),
        )
    });
    assert!(infos(&dev) < FILES + 60, "asked again: {}", infos(&dev));
}

#[test]
fn leaving_a_large_folder_while_it_loads_does_not_hold_up_the_next() {
    use fm_fs_mtp::ops::op;
    const FILES: usize = 400;
    let dev = FakeDevice::new();
    let big = dev.add_folder(0, "Big");
    for n in 0..FILES {
        dev.add_file(big, &format!("{n}.jpg"), b"jpeg");
    }
    let music = dev.add_folder(0, "Music");
    dev.add_file(music, "a.mp3", b"mp3");
    let mut s = Session::new().expect("session");
    let fake = dev.clone();
    let mtp = MtpFs::with_transport(Box::new(move |_| {
        let slow = Slow(Box::new(fake.transport()), Duration::from_millis(5));
        Ok(Box::new(slow) as Box<dyn Transport>)
    }));
    s.backends.register_mtp(Arc::new(mtp.list_in_parts()));
    s.prefs.remote_poll_secs = 60;
    let store = phone(&format!("/{STORE}"));
    s.ensure_read(store.clone()).expect("read");
    poll_until(&mut s, "storage", |s| s.dirs.state(&store).is_ready());
    let pane = s.layout.focused();
    let (big, music) = (
        store.join("Big").expect("uri"),
        store.join("Music").expect("uri"),
    );
    let infos = || {
        let asked = dev.ops();
        asked.iter().filter(|o| **o == op::GET_OBJECT_INFO).count()
    };
    dev.clear_ops();
    s.dispatch("nav.open", &json!(big.to_string()))
        .expect("open");
    poll_until(&mut s, "loading", |_| infos() > 40);
    s.dispatch("nav.open", &json!(music.to_string()))
        .expect("open");
    let asked = Instant::now();
    // The tree, which has Big expanded, asks for it again on every frame.
    poll_until(&mut s, "Music", |s| {
        let _ = s.ensure_read(big.clone());
        s.dirs.state(&music).is_ready()
    });
    let waited = asked.elapsed();
    assert!(waited < Duration::from_millis(600), "waited {waited:?}");
    assert!(infos() < FILES / 2);
    assert_eq!(names(&s, &music), ["a.mp3"]);
    s.dispatch("nav.back", &json!({"pane": pane}))
        .expect("back");
    poll_until(&mut s, "Big", |s| s.dirs.state(&big).is_ready());
    assert_eq!(names(&s, &big).len(), FILES);
    assert!(infos() < FILES + 60, "asked again: {}", infos());
}
