use super::*;
use fm_testkit::{FaultFs, MemFs};
use serde_json::json;

fn uri(p: &str) -> VfsUri {
    VfsUri::parse(p).expect("uri")
}

fn uris(list: &[&str]) -> Vec<VfsUri> {
    list.iter().map(|p| uri(p)).collect()
}

/// `/w/a` (30 bytes in 2 files, one folder), `/w/b` (5), `/w/c.txt` (7).
fn disk() -> MemFs {
    let fs = MemFs::new();
    fs.mkdirs_str("/w/a/sub").expect("dirs");
    fs.mkdirs_str("/w/b").expect("dirs");
    fs.put_str("/w/a/x.txt", &[0; 10]).expect("file");
    fs.put_str("/w/a/sub/y.bin", &[0; 20]).expect("file");
    fs.put_str("/w/b/z.txt", &[0; 5]).expect("file");
    fs.put_str("/w/c.txt", &[0; 7]).expect("file");
    fs
}

fn session(vfs: Arc<dyn Vfs>) -> Session {
    let mut s = Session::new().expect("session");
    s.backends.register(vfs);
    s
}

fn wait(i: &Inspection, what: &str, done: impl Fn(&PropsInfo) -> bool) -> PropsInfo {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let info = i.info();
        if done(&info) {
            return info;
        }
        assert!(Instant::now() < deadline, "{what}: {info:?}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn a_selected_item_inside_a_selected_folder_is_counted_once() {
    let s = session(Arc::new(disk()));
    let i = s.inspect(
        uris(&["/w/a", "/w/a/x.txt", "/w/a/sub", "/w/c.txt", "/w/c.txt"]),
        true,
    );
    let info = wait(&i, "count", |i| i.done);
    assert_eq!((info.files, info.dirs, info.bytes), (3, 2, 37));
    assert_eq!(i.nested, 3);
    assert_eq!(i.items.len(), 5, "the selection itself stays whole");
}

#[test]
fn a_selection_sums_up_its_folders_and_finds_their_files() {
    let s = session(Arc::new(disk()));
    let i = s.inspect(uris(&["/w/a", "/w/b", "/w/c.txt"]), true);
    let info = wait(&i, "count", |i| i.done);
    let summary = i.summary().expect("summary");
    let doc = &summary.doc;
    assert_eq!(
        (doc.files as u64, doc.dirs as u64, doc.bytes),
        (info.files, info.dirs, info.bytes)
    );
    assert_eq!((doc.files, doc.dirs, doc.bytes), (4, 3, 42));
    assert_eq!(doc.subdirs.get("a"), Some(&(2, 30)));
    assert_eq!(doc.types.get("txt"), Some(&(3, 22)));
    let (largest, _) = doc.largest.as_ref().expect("largest");
    assert_eq!(largest, "a/sub/y.bin");
    assert_eq!(summary.locate(largest), Some(uri("/w/a/sub/y.bin")));
    assert_eq!(summary.locate("c.txt"), Some(uri("/w/c.txt")));
    assert_eq!(summary.locate("nowhere/x"), None);
}

#[test]
fn equal_names_in_different_folders_stay_apart() {
    let fs = MemFs::new();
    for dir in ["/w/p/one", "/w/q/one"] {
        fs.mkdirs_str(dir).expect("dirs");
        fs.put_str(&format!("{dir}/f"), b"123").expect("file");
    }
    let s = session(Arc::new(fs));
    let i = s.inspect(uris(&["/w/p/one", "/w/q/one"]), true);
    wait(&i, "count", |i| i.done);
    let summary = i.summary().expect("summary");
    let names: Vec<&String> = summary.doc.subdirs.keys().collect();
    assert_eq!(names, ["p/one", "q/one"]);
    assert_eq!(summary.locate("q/one/f"), Some(uri("/w/q/one/f")));
}

#[test]
fn links_in_a_selection_add_no_bytes() {
    let fs = disk();
    fs.put_symlink(&uri("/w/link"), "/w/c.txt").expect("link");
    let s = session(Arc::new(fs));
    let i = s.inspect(uris(&["/w/link", "/w/c.txt"]), true);
    let info = wait(&i, "count", |i| i.done);
    assert_eq!((info.files, info.bytes), (2, 7));
}

#[test]
fn an_unreadable_folder_says_so_and_refresh_tries_again() {
    let fs = Arc::new(FaultFs::new(disk()));
    fs.faults().unreadable_dirs.push(uri("/w/a"));
    let s = session(fs.clone());
    let mut i = s.inspect(uris(&["/w/a"]), true);
    let info = wait(&i, "failure", |i| i.done);
    assert!(info.failed.is_some(), "not an empty folder");
    assert!(i.summary().is_none());
    fs.faults().unreadable_dirs.clear();
    i.refresh();
    let info = wait(&i, "retry", |i| i.done && i.failed.is_none());
    assert_eq!((info.files, info.bytes), (2, 30));

    fs.faults().unreadable_dirs.push(uri("/w/a/sub"));
    i.refresh();
    let info = wait(&i, "partly", |i| i.done && i.unreadable > 0);
    assert_eq!((info.files, info.unreadable, info.failed), (1, 1, None));
}

#[test]
fn stopping_keeps_what_was_counted_and_other_subscribers() {
    let gate = crate::summary::tests::Gated::new(false);
    let s = session(gate.clone());
    let mut first = s.inspect(uris(&["/r"]), true);
    let second = s.inspect(uris(&["/r"]), true);
    let deadline = Instant::now() + Duration::from_secs(10);
    while s.contents.summaries.scans_started() == 0 {
        assert!(Instant::now() < deadline, "no scan");
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(first.stop());
    let info = first.info();
    assert!(info.stopped && info.counted);
    assert!(!first.stop(), "already");
    gate.release();
    assert_eq!(wait(&second, "second", |i| i.done).bytes, 15);
    assert!(first.info().stopped, "no late totals");
    assert_eq!(first.info().bytes, 0);
    first.refresh();
    let info = wait(&first, "again", |i| i.done && !i.stopped);
    assert_eq!(info.bytes, 15);
}

#[test]
fn a_change_on_disk_renews_quick_totals() {
    let fs = Arc::new(disk());
    let mut s = session(fs.clone());
    s.dispatch("file.properties", &json!({"sources": ["/w/a"]}))
        .expect("open");
    let settle = |s: &mut Session, what: &str, done: &dyn Fn(&PropsInfo) -> bool| {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            s.poll();
            let info = s.properties.as_ref().expect("open").info();
            if done(&info) {
                return;
            }
            assert!(Instant::now() < deadline, "{what}: {info:?}");
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    settle(&mut s, "first", &|i| i.done && i.bytes == 30);
    fs.put_str("/w/a/sub/new.bin", &[0; 100]).expect("file");
    s.dir_changed(&uri("/w/a/sub"));
    settle(&mut s, "renewed", &|i| i.done && i.bytes == 130);
}

#[test]
fn a_drive_is_not_counted_and_has_no_summary() {
    let mut s = session(Arc::new(disk()));
    s.volumes.set_local_volumes(vec![crate::devices::Volume {
        name: "Data".into(),
        mount: uri("/w"),
        filesystem: "ext4".into(),
        total: Some(100),
        free: Some(40),
    }]);
    let i = s.inspect(uris(&["/w"]), true);
    let info = i.info();
    assert!(info.counted);
    assert_eq!((info.files, info.bytes), (0, 60));
    assert!(i.summary().is_none());
    assert_eq!(s.contents.summaries.scans_started(), 0);
}

#[test]
fn an_empty_folder_is_counted_as_zero() {
    let fs = MemFs::new();
    fs.mkdirs_str("/w/empty").expect("dirs");
    let s = session(Arc::new(fs));
    let i = s.inspect(uris(&["/w/empty"]), true);
    let info = wait(&i, "count", |i| i.done);
    assert_eq!((info.files, info.dirs, info.bytes), (0, 0, 0));
    assert_eq!(i.summary().expect("summary").doc.bytes, 0);
}
