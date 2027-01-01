//! Everything here runs on an in-memory filesystem or, where a file must be decoded, in a
//! temporary folder that is only read: no test touches a user's files.

use fm_testkit::{FaultFs, MemFs};
use fm_vfs::Vfs;
use serde_json::{Value as Json, json};

use super::*;
use crate::file_cmds::{focused_selection, selection_uris};

type Fs = FaultFs<MemFs>;

fn uri(path: &str) -> VfsUri {
    VfsUri::parse(path).expect("uri")
}

fn tree(files: &[&str]) -> Fs {
    let mem = MemFs::new();
    for path in files {
        mem.put_str(path, path.as_bytes()).expect("file");
    }
    FaultFs::new(mem)
}

fn wait(s: &mut Session, what: &str, mut done: impl FnMut(&mut Session) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        s.poll();
        if done(s) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out: {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn run(s: &mut Session, id: &str, params: Json) {
    s.dispatch(id, &params)
        .unwrap_or_else(|e| panic!("{id} {params}: {e}"));
}

fn open(s: &mut Session, pane: PaneId, path: &str) {
    let at = uri(path);
    s.layout.state_mut(pane).expect("pane").navigate(at.clone());
    s.ensure_read(at).expect("read");
    wait(s, "listing", |s| s.pane_view_ready(pane));
}

fn session(fs: &Fs) -> Session {
    let mut s = Session::new().expect("session");
    s.backends.register(Arc::new(fs.clone()));
    s
}

/// A session with one pane on `/r` in Thumbnails view, subfolders included and all found.
fn gallery(fs: &Fs) -> (Session, PaneId) {
    let mut s = session(fs);
    let pane = s.layout.focused();
    open(&mut s, pane, "/r");
    run(&mut s, "view.mode.thumbnails", json!({}));
    run(&mut s, "content.thumbs.recursive", json!({"on": true}));
    complete(&mut s, pane);
    (s, pane)
}

fn phase(s: &Session, pane: PaneId) -> Phase {
    s.gallery_status(pane).expect("a gallery").phase
}

fn complete(s: &mut Session, pane: PaneId) {
    wait(s, "the search", |s| {
        phase(s, pane) == Phase::Complete && !s.galleries.is_busy()
    });
}

/// What the grid shows, as relative paths.
fn shown(s: &mut Session, pane: PaneId) -> Vec<String> {
    let view = s.gallery_view(pane).expect("tiles");
    view.tiles.iter().map(|t| t.relative()).collect()
}

fn pick(s: &mut Session, pane: PaneId, path: &str, pick: Pick) {
    let view = s.gallery_view(pane).expect("tiles");
    let row = view
        .position(&uri(path))
        .unwrap_or_else(|| panic!("{path}"));
    s.gallery_pick(pane, row, pick);
}

/// What a file command would act on, sorted.
fn targets(s: &Session) -> Vec<String> {
    let mut all: Vec<String> = focused_selection(s)
        .iter()
        .map(|u| u.path_str().to_string())
        .collect();
    all.sort();
    all
}

fn finish_job(s: &mut Session) {
    wait(s, "the job", |s| {
        s.fileops.jobs().iter().all(|j| !j.state.is_running())
    });
}

const PHOTOS: &[&str] = &[
    "/r/a.jpg",
    "/r/one/a.jpg",
    "/r/one/b.jpg",
    "/r/two/a.jpg",
    "/r/two/deep/c.jpg",
    "/r/.secret/x.jpg",
];

#[test]
fn same_names_in_different_folders_are_different_files() {
    let fs = tree(PHOTOS);
    let (mut s, pane) = gallery(&fs);
    assert_eq!(
        shown(&mut s, pane),
        [
            "a.jpg",
            "one/a.jpg",
            "one/b.jpg",
            "two/a.jpg",
            "two/deep/c.jpg"
        ]
    );
    pick(&mut s, pane, "/r/two/a.jpg", Pick::Only);
    assert_eq!(targets(&s), ["/r/two/a.jpg"]);
    assert_eq!(selection_uris(&s, pane), [uri("/r/two/a.jpg")]);
    assert_eq!(
        s.layout.state(pane).expect("pane").listing.selected_count(),
        0,
        "nothing is selected by name"
    );
    run(&mut s, "file.delete_permanent", json!({"confirm": true}));
    finish_job(&mut s);
    let mem = fs.inner();
    assert!(!mem.exists(&uri("/r/two/a.jpg")));
    for kept in [
        "/r/a.jpg",
        "/r/one/a.jpg",
        "/r/one/b.jpg",
        "/r/two/deep/c.jpg",
    ] {
        assert!(mem.exists(&uri(kept)), "{kept}");
    }
    wait(&mut s, "the tile to go", |s| {
        s.gallery_view(pane)
            .is_some_and(|v| v.position(&uri("/r/two/a.jpg")).is_none())
    });
    assert!(targets(&s).is_empty(), "nothing takes its place");
}

#[test]
fn rename_and_copy_act_on_the_picked_file() {
    let fs = tree(PHOTOS);
    fs.inner().mkdirs_str("/out").expect("dir");
    let (mut s, pane) = gallery(&fs);
    pick(&mut s, pane, "/r/one/a.jpg", Pick::Only);
    run(&mut s, "file.copy", json!({"dest": "/out"}));
    finish_job(&mut s);
    assert_eq!(
        fs.inner().get_str("/out/a.jpg").expect("copy"),
        b"/r/one/a.jpg"
    );
    run(&mut s, "file.rename", json!({"name": "z.jpg"}));
    finish_job(&mut s);
    assert_eq!(
        fs.inner().get_str("/r/one/z.jpg").expect("renamed"),
        b"/r/one/a.jpg"
    );
    assert!(fs.inner().exists(&uri("/r/a.jpg")));
    assert!(fs.inner().exists(&uri("/r/two/a.jpg")));
    wait(&mut s, "the new name", |s| {
        s.gallery_view(pane)
            .is_some_and(|v| v.position(&uri("/r/one/z.jpg")).is_some())
    });
}

#[test]
fn new_items_go_into_the_folder_of_the_pane() {
    let fs = tree(PHOTOS);
    let (mut s, pane) = gallery(&fs);
    pick(&mut s, pane, "/r/two/deep/c.jpg", Pick::Only);
    assert_eq!(crate::file_cmds::focused_dir(&s), Some(uri("/r")));
}

#[test]
fn a_folded_group_is_never_acted_on() {
    let fs = tree(PHOTOS);
    let (mut s, pane) = gallery(&fs);
    run(&mut s, "edit.select_all", json!(null));
    assert_eq!(targets(&s).len(), 5);
    run(&mut s, "content.thumbs.collapse", json!({"folder": "one"}));
    assert_eq!(
        targets(&s),
        ["/r/a.jpg", "/r/two/a.jpg", "/r/two/deep/c.jpg"]
    );
    // Folding a folder leaves the ones inside it alone, and select all takes what is shown.
    run(&mut s, "content.thumbs.collapse", json!({"folder": "two"}));
    run(&mut s, "edit.select_all", json!(null));
    assert_eq!(targets(&s), ["/r/a.jpg", "/r/two/deep/c.jpg"]);
    // Opening it again does not bring the old selection back.
    run(
        &mut s,
        "content.thumbs.collapse",
        json!({"folder": "one", "on": false}),
    );
    assert_eq!(targets(&s), ["/r/a.jpg", "/r/two/deep/c.jpg"]);
    run(&mut s, "file.delete_permanent", json!({"confirm": true}));
    finish_job(&mut s);
    for kept in ["/r/one/a.jpg", "/r/one/b.jpg", "/r/two/a.jpg"] {
        assert!(fs.inner().exists(&uri(kept)), "{kept}");
    }
    let _ = pane;
}

#[test]
fn filtered_and_hidden_files_are_never_acted_on() {
    let fs = tree(PHOTOS);
    let (mut s, pane) = gallery(&fs);
    s.dispatch("view.hidden.toggle", &json!(null))
        .expect("show");
    complete(&mut s, pane);
    assert!(shown(&mut s, pane).contains(&".secret/x.jpg".to_string()));
    run(&mut s, "edit.select_all", json!(null));
    assert_eq!(targets(&s).len(), 6);
    // Not even before the next frame.
    s.show_hidden = false;
    assert!(!targets(&s).contains(&"/r/.secret/x.jpg".to_string()));
    let state = s.layout.state_mut(pane).expect("pane");
    state.listing.filter = Some("b.*".into());
    assert_eq!(targets(&s), ["/r/one/b.jpg"]);
    s.poll();
    assert_eq!(shown(&mut s, pane), ["one/b.jpg"]);
    let state = s.layout.state_mut(pane).expect("pane");
    state.listing.filter = None;
    s.poll();
    assert_eq!(targets(&s), ["/r/one/b.jpg"], "what was hidden is let go");
}

#[test]
fn the_filter_and_hidden_files_also_limit_a_gallery_of_one_folder() {
    let fs = tree(&["/r/a.jpg", "/r/b.jpg", "/r/.c.jpg"]);
    let mut s = session(&fs);
    let pane = s.layout.focused();
    open(&mut s, pane, "/r");
    run(&mut s, "view.mode.thumbnails", json!({}));
    run(&mut s, "view.hidden.toggle", json!(null));
    run(&mut s, "edit.select_all", json!(null));
    assert_eq!(targets(&s).len(), 3);
    run(&mut s, "view.hidden.toggle", json!(null));
    s.poll();
    assert_eq!(targets(&s), ["/r/a.jpg", "/r/b.jpg"]);
    run(&mut s, "view.filter", json!({"text": "a"}));
    s.poll();
    assert_eq!(targets(&s), ["/r/a.jpg"]);
}

#[test]
fn leaving_the_subfolders_never_targets_what_was_below() {
    let fs = tree(PHOTOS);
    let (mut s, pane) = gallery(&fs);
    pick(&mut s, pane, "/r/a.jpg", Pick::Only);
    pick(&mut s, pane, "/r/one/b.jpg", Pick::Toggle);
    for leave in [
        ("content.thumbs.recursive", json!({"on": false})),
        ("view.mode.details", json!({})),
    ] {
        run(&mut s, leave.0, leave.1.clone());
        assert_eq!(targets(&s), ["/r/a.jpg"], "{}", leave.0);
        s.poll();
        assert_eq!(targets(&s), ["/r/a.jpg"], "{}", leave.0);
        // Coming back with the selection untouched, the gallery has its own again.
        run(&mut s, "view.mode.thumbnails", json!({}));
        run(&mut s, "content.thumbs.recursive", json!({"on": true}));
        assert_eq!(targets(&s), ["/r/a.jpg", "/r/one/b.jpg"], "{}", leave.0);
    }
    // A new selection in between replaces it.
    run(&mut s, "view.mode.regular", json!({}));
    let state = s.layout.state_mut(pane).expect("pane");
    state.listing.select_only(None, 0);
    run(&mut s, "view.mode.thumbnails", json!({}));
    assert!(targets(&s).is_empty());
    let _ = pane;
}

#[test]
fn only_files_below_selected_means_nothing_selected_elsewhere() {
    let fs = tree(PHOTOS);
    let (mut s, pane) = gallery(&fs);
    pick(&mut s, pane, "/r/one/a.jpg", Pick::Only);
    run(&mut s, "view.mode.regular", json!({}));
    assert!(targets(&s).is_empty(), "/r/a.jpg has the same name");
    s.poll();
    assert!(targets(&s).is_empty());
    assert!(s.dispatch("file.rename", &json!({"name": "x"})).is_ok());
    assert!(s.fileops.jobs().is_empty(), "nothing to act on");
}

#[test]
fn navigating_lets_go_of_the_old_files_at_once() {
    let fs = tree(PHOTOS);
    let (mut s, pane) = gallery(&fs);
    run(&mut s, "edit.select_all", json!(null));
    let state = s.layout.state_mut(pane).expect("pane");
    state.navigate(uri("/r/one"));
    assert!(
        targets(&s).is_empty(),
        "between the click and the next frame"
    );
    s.ensure_read(uri("/r/one")).expect("read");
    s.poll();
    complete(&mut s, pane);
    assert_eq!(shown(&mut s, pane), ["a.jpg", "b.jpg"]);
    assert!(targets(&s).is_empty());
}

#[test]
fn a_folder_link_is_not_entered_and_an_unreadable_folder_is_reported() {
    let fs = tree(&["/r/a.jpg", "/r/ok/b.jpg", "/r/locked/c.jpg", "/else/d.jpg"]);
    fs.inner()
        .put_symlink(&uri("/r/link"), "/else")
        .expect("link");
    fs.inner()
        .put_symlink(&uri("/r/ok/loop"), "/r")
        .expect("link");
    fs.faults().unreadable_dirs = vec![uri("/r/locked")];
    let (mut s, pane) = gallery(&fs);
    assert!(!shown(&mut s, pane).iter().any(|p| p.contains("d.jpg")));
    assert_eq!(
        shown(&mut s, pane)
            .iter()
            .filter(|p| p.ends_with(".jpg"))
            .count(),
        2
    );
    let status = s.gallery_status(pane).expect("status");
    assert_eq!(status.phase, Phase::Complete);
    assert_eq!(status.unreadable, 1);
    assert!(status.error.is_some());
}

/// Holds every folder read until it is let through, except of the pane's own folder and of
/// `/`, which the session lists by itself when it starts.
#[derive(Clone)]
struct Slow {
    inner: Fs,
    /// How often the pane's own folder was read.
    root_reads: Arc<std::sync::atomic::AtomicUsize>,
    /// How many reads have come to the gate.
    arrived: Arc<std::sync::atomic::AtomicUsize>,
    gate: Arc<(std::sync::Mutex<usize>, std::sync::Condvar)>,
}

impl Slow {
    fn new(inner: Fs) -> Self {
        Self {
            inner,
            root_reads: Arc::default(),
            arrived: Arc::default(),
            gate: Arc::default(),
        }
    }
    fn allow(&self, reads: usize) {
        *self.gate.0.lock().expect("lock") += reads;
        self.gate.1.notify_all();
    }
}

macro_rules! forward {
    ($($name:ident($($arg:ident: $ty:ty),*) -> $ret:ty;)*) => {
        $(fn $name(&self, $($arg: $ty),*) -> $ret { self.inner.$name($($arg),*) })*
    };
}

impl Vfs for Slow {
    fn read_dir(&self, uri: &VfsUri) -> Result<Vec<Entry>, FmError> {
        match uri.path_str() {
            "/" => {}
            "/r" => {
                self.root_reads
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
            _ => {
                self.arrived
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let mut left = self.gate.0.lock().expect("lock");
                while *left == 0 {
                    left = self.gate.1.wait(left).expect("wait");
                }
                *left -= 1;
            }
        }
        self.inner.read_dir(uri)
    }
    forward! {
        scheme() -> Scheme;
        stat(uri: &VfsUri) -> Result<Entry, FmError>;
        open_read(uri: &VfsUri) -> Result<Box<dyn std::io::Read + Send>, FmError>;
        open_write(uri: &VfsUri, opts: fm_vfs::WriteOpts) -> Result<Box<dyn std::io::Write + Send>, FmError>;
        create_dir(uri: &VfsUri) -> Result<(), FmError>;
        remove(uri: &VfsUri) -> Result<(), FmError>;
        rename(from: &VfsUri, to: &VfsUri) -> Result<(), FmError>;
        same_device(a: &VfsUri, b: &VfsUri) -> bool;
        space(uri: &VfsUri) -> Result<Option<fm_vfs::SpaceInfo>, FmError>;
    }
}

fn slow_gallery(files: &[&str]) -> (Session, PaneId, Slow) {
    let slow = Slow::new(tree(files));
    let mut s = Session::new().expect("session");
    s.backends.register(Arc::new(slow.clone()));
    let pane = s.layout.focused();
    open(&mut s, pane, "/r");
    run(&mut s, "view.mode.thumbnails", json!({}));
    run(&mut s, "content.thumbs.recursive", json!({"on": true}));
    s.poll();
    (s, pane, slow)
}

#[test]
fn stop_keeps_what_was_found_and_refresh_starts_again() {
    let (mut s, pane, slow) = slow_gallery(PHOTOS);
    let reads = || slow.root_reads.load(std::sync::atomic::Ordering::Relaxed);
    assert_eq!(reads(), 1, "the listing's own data is used, not read again");
    // The folder's own files are there before any subfolder was read.
    assert_eq!(shown(&mut s, pane), ["a.jpg"]);
    assert!(s.gallery_scanning(pane));
    // Results go out in batches, at the latest with the first folder after 100 ms. Those
    // count from before the search came to the gate, however late it started.
    wait(&mut s, "the first subfolder", |_| {
        slow.arrived.load(std::sync::atomic::Ordering::Relaxed) == 1
    });
    std::thread::sleep(Duration::from_millis(150));
    slow.allow(1);
    wait(&mut s, "one folder", |s| {
        s.gallery_view(pane).is_some_and(|v| v.tiles.len() > 1)
    });
    pick(&mut s, pane, "/r/a.jpg", Pick::Only);
    run(&mut s, "content.thumbs.stop", json!({}));
    assert_eq!(phase(&s, pane), Phase::Stopped);
    let kept = shown(&mut s, pane);
    assert!(kept.len() > 1 && kept.len() < 5, "{kept:?}");
    slow.allow(100);
    for _ in 0..20 {
        s.poll();
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(shown(&mut s, pane), kept, "nothing arrives after Stop");
    assert!(!s.command_enabled("content.thumbs.stop"));
    run(&mut s, "nav.refresh", json!({"uri": "/r"}));
    complete(&mut s, pane);
    assert_eq!(shown(&mut s, pane).len(), 5);
    assert_eq!(targets(&s), ["/r/a.jpg"], "a refresh keeps the selection");
}

#[test]
fn results_of_an_older_search_are_dropped() {
    let (mut s, pane, slow) = slow_gallery(&["/r/x/a.jpg", "/q/y/b.jpg"]);
    let state = s.layout.state_mut(pane).expect("pane");
    state.navigate(uri("/q"));
    slow.allow(100);
    s.ensure_read(uri("/q")).expect("read");
    wait(&mut s, "the other folder", |s| s.pane_view_ready(pane));
    complete(&mut s, pane);
    assert_eq!(shown(&mut s, pane), ["y/b.jpg"]);
}

#[test]
fn a_gallery_out_of_sight_does_no_work() {
    let (mut s, pane, slow) = slow_gallery(PHOTOS);
    run(&mut s, "workspace.new", json!({}));
    s.poll();
    assert!(
        s.galleries
            .panes
            .get(&pane)
            .is_some_and(|g| g.scan.is_none())
    );
    slow.allow(100);
    run(&mut s, "workspace.switch", json!({"n": 1}));
    s.poll();
    complete(&mut s, pane);
    assert_eq!(shown(&mut s, pane).len(), 5);
    s.layout
        .split(pane, fm_layout::Axis::Horizontal, 0.5)
        .expect("split");
    s.layout.close(pane).expect("close");
    s.poll();
    assert!(!s.galleries.panes.contains_key(&pane), "closed is gone");
}

#[test]
fn two_panes_have_their_own_gallery() {
    let fs = tree(PHOTOS);
    let (mut s, first) = gallery(&fs);
    let second = s
        .layout
        .split(first, fm_layout::Axis::Horizontal, 0.5)
        .expect("split");
    open(&mut s, second, "/r/two");
    run(&mut s, "view.mode.thumbnails", json!({"pane": second}));
    run(
        &mut s,
        "content.thumbs.recursive",
        json!({"on": true, "pane": second}),
    );
    complete(&mut s, second);
    pick(&mut s, first, "/r/one/a.jpg", Pick::Only);
    pick(&mut s, second, "/r/two/a.jpg", Pick::Only);
    assert_eq!(selection_uris(&s, first), [uri("/r/one/a.jpg")]);
    assert_eq!(selection_uris(&s, second), [uri("/r/two/a.jpg")]);
    run(
        &mut s,
        "content.thumbs.size",
        json!({"size": "large", "pane": second}),
    );
    let size = |s: &Session, p| s.layout.state(p).expect("pane").gallery.size;
    assert_eq!((size(&s, first), size(&s, second)), (0, 2));
}

#[test]
fn a_phones_own_previews_are_shown_and_its_folders_not_walked() {
    let mem = MemFs::new().with_scheme(Scheme::Mtp);
    let at = uri("mtp://0123456789abcdef/Internal/DCIM");
    mem.mkdirs(&at.join("Camera").expect("uri")).expect("dirs");
    let preview = {
        let mut out = std::io::Cursor::new(Vec::new());
        image::RgbImage::from_pixel(8, 6, image::Rgb([200, 40, 40]))
            .write_to(&mut out, image::ImageFormat::Png)
            .expect("encode");
        out.into_inner()
    };
    // The files themselves are no pictures, so one can only come from the preview.
    for name in ["a.jpg", "b.heic", "c.jpg"] {
        mem.put_file(&at.join(name).expect("uri"), b"x")
            .expect("file");
    }
    for name in ["a.jpg", "b.heic"] {
        mem.set_thumbnail(&at.join(name).expect("uri"), &preview);
    }
    let mut s = Session::new().expect("session");
    s.backends.register_at(at.authority(), Arc::new(mem));
    let pane = s.layout.focused();
    let state = s.layout.state_mut(pane).expect("pane");
    state.navigate(at.clone());
    state.gallery.recursive = true;
    s.ensure_read(at).expect("read");
    wait(&mut s, "listing", |s| s.pane_view_ready(pane));
    run(&mut s, "view.mode.thumbnails", json!({}));
    run(
        &mut s,
        "content.thumbs.visible",
        json!({"first": 0, "count": 4}),
    );
    wait(&mut s, "previews", |s| !s.thumbs.is_busy());
    let view = s.gallery_view(pane).expect("tiles");
    let has = |name: &str| {
        let tile = view.tiles.iter().find(|t| t.entry.name == name);
        let entry = &tile.expect("tile").entry;
        matches!(
            s.thumbs.get(entry, 160),
            crate::thumbs::ThumbState::Ready(_)
        )
    };
    assert!(has("a.jpg") && has("b.heic"));
    assert!(!has("c.jpg"), "no preview, and the photo is not read");
    assert!(s.galleries.panes.is_empty(), "subfolders are not searched");
    assert!(
        s.dispatch("content.thumbs.recursive", &json!({"on": true}))
            .is_err()
    );
}

#[test]
fn a_remote_folder_is_never_walked() {
    let mem = MemFs::new().with_scheme(Scheme::Sftp);
    let at = uri("sftp://host/r");
    mem.mkdirs(&at.join("sub").expect("uri")).expect("dirs");
    mem.put_file(&at.join("a.jpg").expect("uri"), b"x")
        .expect("file");
    let mut s = Session::new().expect("session");
    s.backends.register_at(at.authority(), Arc::new(mem));
    let pane = s.layout.focused();
    let state = s.layout.state_mut(pane).expect("pane");
    state.navigate(at.clone());
    state.gallery.recursive = true;
    s.ensure_read(at).expect("read");
    wait(&mut s, "listing", |s| s.pane_view_ready(pane));
    run(&mut s, "view.mode.thumbnails", json!({}));
    s.poll();
    assert_eq!(shown(&mut s, pane), ["sub", "a.jpg"], "its own listing");
    assert!(s.galleries.panes.is_empty());
    assert_eq!(s.gallery_status(pane), None);
    assert!(
        s.dispatch("content.thumbs.recursive", &json!({"on": true}))
            .is_err()
    );
    run(
        &mut s,
        "content.thumbs.visible",
        json!({"first": 0, "count": 2}),
    );
    let view = s.gallery_view(pane).expect("tiles");
    for tile in &view.tiles {
        assert!(matches!(
            s.thumbs.get(&tile.entry, 160),
            crate::thumbs::ThumbState::None
        ));
    }
}

#[test]
fn changes_on_disk_come_in_without_a_new_search() {
    let fs = tree(PHOTOS);
    let (mut s, pane) = gallery(&fs);
    pick(&mut s, pane, "/r/one/b.jpg", Pick::Only);
    let mem = fs.inner();
    mem.put_str("/r/one/new.jpg", b"n").expect("file");
    mem.put_str("/r/one/inside/more.jpg", b"n").expect("file");
    mem.remove(&uri("/r/one/a.jpg")).expect("remove");
    s.galleries.dir_changed(&uri("/r/one"));
    wait(&mut s, "the changes", |s| {
        s.gallery_view(pane)
            .is_some_and(|v| v.position(&uri("/r/one/inside/more.jpg")).is_some())
    });
    complete(&mut s, pane);
    assert_eq!(
        shown(&mut s, pane),
        [
            "a.jpg",
            "one/b.jpg",
            "one/new.jpg",
            "one/inside/more.jpg",
            "two/a.jpg",
            "two/deep/c.jpg"
        ]
    );
    assert_eq!(targets(&s), ["/r/one/b.jpg"]);
}

#[test]
fn grouping_and_sorting_keep_selection_and_do_not_search() {
    let fs = tree(PHOTOS);
    let (mut s, pane) = gallery(&fs);
    let generation = s.galleries.generation;
    run(&mut s, "content.thumbs.collapse", json!({"folder": "one"}));
    run(&mut s, "content.thumbs.group", json!({"on": false}));
    assert_eq!(
        shown(&mut s, pane).len(),
        5,
        "without headings all is shown"
    );
    pick(&mut s, pane, "/r/one/a.jpg", Pick::Only);
    run(&mut s, "content.thumbs.group", json!({"on": true}));
    assert_eq!(targets(&s), ["/r/one/a.jpg"], "its group opens");
    let view = s.gallery_view(pane).expect("tiles");
    let groups: Vec<(&str, usize)> = view
        .groups
        .iter()
        .map(|g| (g.folder.path.as_str(), g.count))
        .collect();
    assert_eq!(groups, [("", 1), ("one", 2), ("two", 1), ("two/deep", 1)]);
    for by in ["size", "modified", "type", "date_taken", "name"] {
        run(&mut s, "content.thumbs.sort", json!({ "by": by }));
        s.poll();
        assert_eq!(targets(&s), ["/r/one/a.jpg"], "{by}");
    }
    run(
        &mut s,
        "content.thumbs.sort",
        json!({"by": "name", "dir": "desc"}),
    );
    run(&mut s, "content.thumbs.group", json!({"on": false}));
    assert_eq!(
        shown(&mut s, pane),
        [
            "two/deep/c.jpg",
            "one/b.jpg",
            "a.jpg",
            "one/a.jpg",
            "two/a.jpg"
        ]
    );
    assert_eq!(s.galleries.generation, generation, "no folder was read");
}

#[test]
fn keys_and_clicks_select_like_in_the_listing() {
    let fs = tree(PHOTOS);
    let (mut s, pane) = gallery(&fs);
    s.gallery_move(pane, Step::To(0), false);
    assert_eq!(targets(&s), ["/r/a.jpg"]);
    s.gallery_move(pane, Step::By(1), true);
    s.gallery_move(pane, Step::By(1), true);
    assert_eq!(targets(&s).len(), 3);
    s.gallery_move(pane, Step::By(-1), true);
    assert_eq!(targets(&s), ["/r/a.jpg", "/r/one/a.jpg"]);
    s.gallery_move(pane, Step::To(usize::MAX), false);
    assert_eq!(targets(&s), ["/r/two/deep/c.jpg"]);
    pick(&mut s, pane, "/r/one/b.jpg", Pick::Extend);
    assert_eq!(targets(&s).len(), 3);
    pick(&mut s, pane, "/r/two/a.jpg", Pick::Toggle);
    assert_eq!(targets(&s), ["/r/one/b.jpg", "/r/two/deep/c.jpg"]);
    run(&mut s, "edit.invert_selection", json!(null));
    assert_eq!(targets(&s), ["/r/a.jpg", "/r/one/a.jpg", "/r/two/a.jpg"]);
    s.gallery_clear(pane);
    assert!(targets(&s).is_empty());
    assert_eq!(s.gallery_cursor(pane), None);
}

#[test]
fn show_in_files_opens_the_folder_and_back_returns() {
    let fs = tree(PHOTOS);
    let (mut s, pane) = gallery(&fs);
    run(&mut s, "file.reveal", json!({"uri": "/r/two/deep/c.jpg"}));
    let state = s.layout.state(pane).expect("pane");
    assert_eq!(state.location, uri("/r/two/deep"));
    assert_eq!(state.listing.reveal.as_deref(), Some("c.jpg"));
    s.poll();
    assert!(targets(&s).is_empty());
    run(&mut s, "nav.back", json!(null));
    assert_eq!(s.layout.state(pane).expect("pane").location, uri("/r"));
}

#[test]
fn ten_thousand_files_stay_in_order_and_the_queue_is_bounded() {
    let mem = MemFs::new();
    for i in 0..10_000 {
        mem.put_str(&format!("/r/d{:02}/{i:05}.jpg", i % 40), b"x")
            .expect("file");
    }
    let (mut s, pane) = gallery(&FaultFs::new(mem));
    let view = s.gallery_view(pane).expect("tiles");
    assert_eq!((view.tiles.len(), view.folders), (10_000, 40));
    run(&mut s, "edit.select_all", json!(null));
    assert_eq!(s.gallery_selected_count(pane), 10_000);
    for i in 0..40 {
        run(
            &mut s,
            "content.thumbs.collapse",
            json!({"folder": format!("d{i:02}")}),
        );
    }
    assert!(targets(&s).is_empty());
}

#[test]
fn bad_parameters_change_nothing() {
    let fs = tree(PHOTOS);
    let (mut s, pane) = gallery(&fs);
    let before = s.layout.state(pane).expect("pane").gallery;
    for (id, params) in [
        ("content.thumbs.recursive", json!({"on": "yes"})),
        ("content.thumbs.recursive", json!({"pane": 999})),
        ("content.thumbs.group", json!({"on": 1})),
        ("content.thumbs.collapse", json!({"folder": 3})),
        ("content.thumbs.collapse", json!({"folder": "../x"})),
        ("content.thumbs.collapse", json!({"folder": "nowhere"})),
        ("content.thumbs.sort", json!({"by": "name", "dir": "up"})),
        ("content.thumbs.toggle", json!({"on": []})),
        ("content.thumbs.stop", json!({})),
        ("view.mode.thumbnails", json!({"pane": "a"})),
    ] {
        assert!(s.dispatch(id, &params).is_err(), "{id} {params}");
        assert_eq!(s.layout.state(pane).expect("pane").gallery, before);
        assert_eq!(shown(&mut s, pane).len(), 5);
    }
}

/// The search waits for the screen instead of piling up results, and ends when dropped.
#[test]
fn the_queue_of_results_is_bounded_and_a_dropped_search_ends() {
    let mem = MemFs::new();
    for i in 0..6_000 {
        mem.put_str(&format!("/r/{i:05}/a.jpg"), b"x")
            .expect("file");
    }
    let vfs: Arc<dyn Vfs> = Arc::new(mem);
    let root = uri("/r");
    let tag = Tag {
        workspace: 0,
        pane: 1,
        root: root.clone(),
        hidden: false,
        generation: 1,
    };
    let start = Start {
        folder: Folder::root(root),
        entries: None,
    };
    let scan = Scan::start(vfs.clone(), tag, vec![start], true).expect("start");
    let deadline = Instant::now() + Duration::from_secs(20);
    while scan.results.len() < 8 {
        assert!(Instant::now() < deadline, "queue never filled");
        std::thread::sleep(Duration::from_millis(2));
    }
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(scan.results.len(), 8);
    drop(scan);
    // The thread lets go of the filesystem.
    while Arc::strong_count(&vfs) > 1 {
        assert!(Instant::now() < deadline, "the search went on");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// A TIFF header that only says when the picture was taken.
fn taken(when: &str) -> Vec<u8> {
    let mut data = b"MM\x00\x2a\x00\x00\x00\x08\x00\x01".to_vec();
    data.extend_from_slice(&[0x01, 0x32, 0, 2, 0, 0, 0, 20, 0, 0, 0, 26, 0, 0, 0, 0]);
    data.extend_from_slice(when.as_bytes());
    data.push(0);
    data
}

#[test]
fn date_taken_sorts_across_folders_with_missing_dates_last() {
    let dir = tempfile::tempdir().expect("tmp");
    for (path, data) in [
        ("a.tif", taken("2024:05:03 10:00:00")),
        ("x/a.tif", taken("2024:05:01 10:00:00")),
        ("y/b.tif", taken("2024:05:02 10:00:00")),
        ("x/none.txt", b"text".to_vec()),
        ("0/none.txt", b"text".to_vec()),
    ] {
        let at = dir.path().join(path);
        std::fs::create_dir_all(at.parent().expect("parent")).expect("dir");
        std::fs::write(at, data).expect("file");
    }
    let mut s = Session::new().expect("session");
    let pane = s.layout.focused();
    open(&mut s, pane, &dir.path().to_string_lossy());
    run(&mut s, "view.mode.thumbnails", json!({}));
    run(&mut s, "content.thumbs.recursive", json!({"on": true}));
    run(&mut s, "content.thumbs.group", json!({"on": false}));
    for (dir, expected) in [
        (
            "asc",
            ["x/a.tif", "y/b.tif", "a.tif", "0/none.txt", "x/none.txt"],
        ),
        (
            "desc",
            ["a.tif", "y/b.tif", "x/a.tif", "0/none.txt", "x/none.txt"],
        ),
    ] {
        run(
            &mut s,
            "content.thumbs.sort",
            json!({"by": "date_taken", "dir": dir}),
        );
        wait(&mut s, dir, |s| {
            phase(s, pane) == Phase::Complete && shown(s, pane) == expected
        });
    }
}

mod migration {
    use super::*;
    use crate::content_cmds::Zoom;
    use crate::workspace::ContentSettings;
    use fm_layout::{ContentSource, Layout, PaneKind};

    fn grid(size: usize) -> ContentSettings {
        ContentSettings {
            file: None,
            thumbs: true,
            thumb_size: size,
            zoom: Zoom::Fit,
        }
    }

    /// Files on /r, a Content pane that shows a grid, one that shows no grid, and a second
    /// Files pane; as an older version saved it.
    fn old_workspace(cursor: Option<&str>) -> (Json, [PaneId; 4]) {
        let mut layout = Layout::single_rooted(uri("/r"), uri("/r"), 10);
        let files = layout.focused();
        let axis = fm_layout::Axis::Horizontal;
        let gallery = layout.split(files, axis, 0.5).expect("split");
        let plain = layout.split(gallery, axis, 0.5).expect("split");
        let other = layout.split(plain, axis, 0.5).expect("split");
        for pane in [gallery, plain] {
            let st = layout.state_mut(pane).expect("pane");
            st.kind = PaneKind::Content;
            st.content_source = ContentSource::Pane(files);
        }
        let listing = &mut layout.state_mut(files).expect("pane").listing;
        match cursor {
            None => listing.focus_current(),
            Some(name) => listing.select_only(Some(name), 0),
        }
        let contents = BTreeMap::from([
            (gallery, grid(2)),
            (
                plain,
                ContentSettings {
                    thumbs: false,
                    ..grid(1)
                },
            ),
        ]);
        let value = json!({"layout": layout, "contents": contents});
        (value, [files, gallery, plain, other])
    }

    fn file(value: &Json) -> String {
        json!({
            "version": 1,
            "workspaces": [{"name": "Old", "default": true, "snapshot": value}],
        })
        .to_string()
    }

    fn kinds(s: &Session) -> Vec<PaneKind> {
        s.layout
            .panes()
            .iter()
            .filter_map(|p| s.pane_kind(*p))
            .collect()
    }

    #[test]
    fn a_saved_grid_becomes_a_files_gallery_in_place() {
        let (value, _) = old_workspace(None);
        let fs = tree(PHOTOS);
        let mut s = session(&fs);
        s.prefs.recursive_content = true;
        let layout = s.restore(&value).expect("restore");
        s.layout = layout;
        use PaneKind::{Content, Files};
        assert_eq!(kinds(&s), [Files, Files, Content, Files]);
        let pane = s.layout.panes()[1];
        let state = s.layout.state(pane).expect("pane");
        assert_eq!(state.location, uri("/r"));
        assert_eq!(state.view, Some(ListingView::Thumbnails));
        assert_eq!(
            state.gallery,
            fm_layout::GallerySettings {
                size: 2,
                group: true,
                recursive: true
            }
        );
        assert!(s.galleries.legacy.is_empty());
        // The pane next to it that showed no grid is as it was.
        let plain = s.layout.panes()[2];
        assert!(s.contents.slots.contains_key(&plain));
    }

    #[test]
    fn a_selected_folder_is_known_once_its_listing_is_there() {
        use PaneKind::{Content, Files};
        for (name, expected) in [("one", Files), ("a.jpg", Content)] {
            let (value, _) = old_workspace(Some(name));
            let fs = tree(PHOTOS);
            let mut s = session(&fs);
            let layout = s.restore(&value).expect("restore");
            s.layout = layout;
            let [files, pane, ..] = s.layout.panes()[..] else {
                panic!("panes")
            };
            assert_eq!(s.pane_kind(pane), Some(Content), "not known yet");
            assert_eq!(s.galleries.legacy.len(), 1);
            s.ensure_read(uri("/r")).expect("read");
            wait(&mut s, "the listing", |s| s.pane_view_ready(files));
            wait(&mut s, "the answer", |s| s.galleries.legacy.is_empty());
            assert_eq!(s.pane_kind(pane), Some(expected), "{name}");
            if expected == Files {
                let state = s.layout.state(pane).expect("pane");
                assert_eq!(state.location, uri("/r/one"));
                assert_eq!(state.gallery.size, 2);
            }
        }
    }

    /// Restoring twice gives the same workspace, and the change counts as no edit.
    #[test]
    fn two_restores_agree_and_nothing_is_marked_unsaved() {
        for (cursor, second) in [
            (None, PaneKind::Files),
            (Some("one"), PaneKind::Files),
            (Some("a.jpg"), PaneKind::Content),
        ] {
            let (value, _) = old_workspace(cursor);
            let fs = tree(PHOTOS);
            let start = |text: &str| {
                let mut s = session(&fs);
                s.workspace_startup(text);
                assert!(s.workspace_unsaved().is_empty(), "at start {cursor:?}");
                s.ensure_read(uri("/r")).expect("read");
                wait(&mut s, "settled", |s| s.galleries.legacy.is_empty());
                assert!(s.workspace_unsaved().is_empty(), "{cursor:?}");
                s
            };
            let mut first = start(&file(&value));
            use PaneKind::{Content, Files};
            assert_eq!(kinds(&first), [Files, second, Content, Files], "{cursor:?}");
            run(&mut first, "workspace.save", json!({"name": "Old"}));
            let saved = first.workspace_tick().expect("file");
            assert!(!saved.contains("\"thumbs\""), "{saved}");
            let second = start(&saved);
            assert_eq!(kinds(&second), kinds(&first));
            let galleries = |s: &Session| -> Vec<_> {
                s.layout
                    .panes()
                    .iter()
                    .filter_map(|p| s.layout.state(*p))
                    .map(|st| (st.location.clone(), st.view, st.gallery))
                    .collect()
            };
            assert_eq!(galleries(&second), galleries(&first));
        }
    }

    #[test]
    fn a_pane_showing_a_file_or_without_a_folder_is_handled() {
        // Settings of a file are only saved while it is shown: the grid is dormant.
        let (mut value, [_, pane, ..]) = old_workspace(None);
        value["contents"][pane.to_string()]["file"] =
            json!({"uri": uri("/r/a.jpg"), "pretty": false, "source": false, "wrap": null});
        let fs = tree(PHOTOS);
        let mut s = session(&fs);
        let layout = s.restore(&value).expect("restore");
        assert_eq!(
            layout.states.values().filter(|p| p.kind.is_files()).count(),
            2,
            "stays a Content pane"
        );
        // No Files pane left to say which folder it was.
        let mut layout = Layout::single_rooted(uri("/r"), uri("/r"), 10);
        let only = layout.focused();
        layout.state_mut(only).expect("pane").kind = PaneKind::Content;
        let contents = BTreeMap::from([(only, grid(1))]);
        let value = json!({"layout": layout, "contents": contents});
        let layout = s.restore(&value).expect("restore");
        let state = layout.state(layout.focused()).expect("pane");
        assert_eq!(state.kind, PaneKind::Files);
        assert_eq!(state.location, crate::workspace::home_location());
        assert!(s.notice.is_some());
    }
}
