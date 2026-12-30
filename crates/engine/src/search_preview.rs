//! The file view of Find Files (capability `file-search`): the file selected in a search for
//! text, coloured, with where the text is in it. It is read on a thread of its own, one at a
//! time, so a server that hangs holds up nothing but this; only the latest selection is shown.

use std::io::Read;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, TryRecvError};
use fm_content::{Limits, TextDoc, sniff};
use fm_vfs::{Entry, FmError, Vfs, VfsUri};
use serde_json::Value;

use crate::backends::VfsRegistry;
use crate::content_find_cmds::{Coming, Matches, text_hits};
use crate::file_cmds::{object, parse_uri};
use crate::find::Options;
use crate::registry::{CommandSpec, Params};
use crate::search_cmds::{MAX_CONTENT_BYTES, Search};
use crate::session::Session;

/// How long a file stays selected before it is read: moving through the list reads nothing.
const SETTLE: Duration = Duration::from_millis(80);
const CHUNK: usize = 256 * 1024;

/// Heights the file view can be given, in points.
pub const MIN_HEIGHT: u16 = 100;
pub const MAX_HEIGHT: u16 = 2000;

/// A file as shown.
#[derive(Debug)]
pub struct Page {
    pub doc: TextDoc,
    pub matches: Arc<Matches>,
    /// Only the first part of the file is here.
    pub cut: bool,
}

#[derive(Debug)]
struct Loading {
    uri: VfsUri,
    rx: Receiver<Result<Page, String>>,
    stop: Arc<AtomicBool>,
}

impl Drop for Loading {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// What the view shows.
#[derive(Debug)]
pub enum View<'a> {
    /// No file is selected.
    Nothing,
    Loading,
    Page(&'a Page),
    Failed(&'a str),
}

#[derive(Debug, Default)]
pub struct Preview {
    selected: Option<VfsUri>,
    wanted: Option<(Entry, Instant)>,
    loading: Option<Loading>,
    shown: Option<(VfsUri, Result<Page, String>)>,
    current: usize,
    /// Goes up whenever the current match should be scrolled to.
    reveal: u64,
}

impl Preview {
    pub fn view(&self) -> View<'_> {
        let Some(selected) = &self.selected else {
            return View::Nothing;
        };
        match &self.shown {
            Some((uri, page)) if uri == selected => match page {
                Ok(page) => View::Page(page),
                Err(why) => View::Failed(why),
            },
            _ => View::Loading,
        }
    }

    pub fn selected(&self) -> Option<&VfsUri> {
        self.selected.as_ref()
    }

    /// Index of the current match.
    pub fn current(&self) -> usize {
        self.current
    }

    pub fn reveal(&self) -> u64 {
        self.reveal
    }

    fn page(&self) -> Option<&Page> {
        match self.view() {
            View::Page(page) => Some(page),
            _ => None,
        }
    }

    fn select(&mut self, entry: Option<Entry>, now: Instant) {
        if self.selected.as_ref() == entry.as_ref().map(|e| &e.uri) {
            return;
        }
        if let Some(old) = &self.loading {
            old.stop.store(true, Ordering::Relaxed);
        }
        self.selected = entry.as_ref().map(|e| e.uri.clone());
        self.wanted = entry.map(|e| (e, now + SETTLE));
        self.shown = None;
        self.current = 0;
    }

    /// The match `by` further on, round from the last to the first.
    fn step(&mut self, forward: bool) {
        let count = self.page().map_or(0, |p| p.matches.hits.len());
        if count == 0 {
            return;
        }
        self.current = if forward {
            (self.current + 1) % count
        } else {
            (self.current + count - 1) % count
        };
        self.reveal += 1;
    }

    /// Take in what was read and start on what is wanted. Returns whether anything changed.
    pub(crate) fn poll(&mut self, backends: &VfsRegistry, text: &str, now: Instant) -> bool {
        let mut changed = false;
        if let Some(loading) = &self.loading {
            let done = match loading.rx.try_recv() {
                Ok(page) => Some(page),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => Some(Err("The file could not be read".into())),
            };
            let Some(page) = done else {
                return false;
            };
            // An older selection's file, or one selected again after it was given up.
            let current = self.selected.as_ref() == Some(&loading.uri) && self.wanted.is_none();
            if current {
                self.shown = Some((loading.uri.clone(), page));
                self.reveal += 1;
                changed = true;
            }
            self.loading = None;
        }
        if self.wanted.as_ref().is_some_and(|(_, due)| *due <= now)
            && let Some((entry, _)) = self.wanted.take()
        {
            let uri = entry.uri.clone();
            match start(backends, entry, text) {
                Ok(loading) => self.loading = Some(loading),
                Err(why) => self.shown = Some((uri, Err(why.to_string()))),
            }
            changed = true;
        }
        changed
    }
}

fn start(backends: &VfsRegistry, entry: Entry, text: &str) -> Result<Loading, FmError> {
    let vfs = backends.require(&entry.uri)?;
    let stop = Arc::new(AtomicBool::new(false));
    let (tx, rx) = crossbeam_channel::bounded(1);
    let (uri, options, flag) = (entry.uri.clone(), as_searched(text), stop.clone());
    std::thread::Builder::new()
        .name("fm-search-view".into())
        .spawn(move || {
            let _ = tx.send(load(vfs.as_ref(), &entry, &options, flag));
        })
        .map_err(FmError::Io)?;
    Ok(Loading { uri, rx, stop })
}

/// The query that finds what the search finds: upper and lower case are the same for ASCII
/// letters only.
fn as_searched(text: &str) -> Options {
    let mut query = String::new();
    let mut utf8 = [0; 4];
    for c in text.chars() {
        if c.is_ascii_alphabetic() {
            let (low, high) = (c.to_ascii_lowercase(), c.to_ascii_uppercase());
            query.extend(['[', low, high, ']']);
        } else {
            query.push_str(&regex::escape(c.encode_utf8(&mut utf8)));
        }
    }
    Options {
        query,
        case_sensitive: true,
        whole_word: false,
        regex: true,
    }
}

fn load(
    vfs: &dyn Vfs,
    entry: &Entry,
    options: &Options,
    stop: Arc<AtomicBool>,
) -> Result<Page, String> {
    let stopped = || "Stopped".to_string();
    let mut reader = vfs.open_read(&entry.uri).map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    // As far as the search read.
    let cap = MAX_CONTENT_BYTES as usize;
    while bytes.len() <= cap {
        if stop.load(Ordering::Relaxed) {
            return Err(stopped());
        }
        let n = reader
            .by_ref()
            .take(CHUNK as u64)
            .read_to_end(&mut bytes)
            .map_err(|e| FmError::Io(e).to_string())?;
        if n == 0 {
            break;
        }
    }
    let cut = bytes.len() > cap;
    bytes.truncate(cap);
    if bytes.iter().take(8192).any(|b| *b == 0) {
        return Err("This is not a text file".to_string());
    }
    let head = bytes.get(..bytes.len().min(8192)).unwrap_or_default();
    let lang = match sniff::sniff(&entry.name, head) {
        sniff::Kind::Text(lang) => lang,
        _ => entry
            .name
            .rsplit_once('.')
            .map(|(_, ext)| ext.to_ascii_lowercase())
            .unwrap_or_default(),
    };
    let held = bytes.len() as u64;
    let text = fm_content::text::decode_owned(bytes);
    // `cut` is told apart: the text view's own words are about a Content pane.
    let doc = fm_content::text::make_doc_owned(text, &lang, &Limits::default(), false, held);
    if stop.load(Ordering::Relaxed) {
        return Err(stopped());
    }
    let matches = Arc::new(text_hits(&doc, options, stop)?);
    Ok(Page { doc, matches, cut })
}

fn search(s: &mut Session) -> Result<&mut Search, FmError> {
    s.search
        .as_mut()
        .filter(|x| x.for_text())
        .ok_or(FmError::Unsupported("no search for text is open"))
}

fn no_params(params: &Params) -> Result<(), FmError> {
    match object(params)? {
        Some(map) if !map.is_empty() => {
            Err(FmError::InvalidParams("takes no parameters".to_string()))
        }
        _ => Ok(()),
    }
}

fn run_select(s: &mut Session, params: &Params) -> Result<(), FmError> {
    let uri = match object(params)?.and_then(|m| m.get("uri")) {
        None | Some(Value::Null) => None,
        Some(v) => Some(parse_uri(v)?),
    };
    let search = search(s)?;
    let entry = match uri {
        None => None,
        // Only what the search found: this is no way to read any other file.
        Some(uri) => Some(
            search
                .found(&uri)
                .ok_or_else(|| FmError::InvalidParams("not one of the results".to_string()))?,
        ),
    };
    search.preview.select(entry, Instant::now());
    Ok(())
}

/// Shows a result in a Content pane, at the match the file view is on.
fn run_open(s: &mut Session, params: &Params) -> Result<(), FmError> {
    let uri = object(params)?
        .and_then(|m| m.get("uri"))
        .ok_or_else(|| FmError::InvalidParams("uri is required".to_string()))
        .and_then(parse_uri)?;
    let search = s
        .search
        .as_ref()
        .ok_or(FmError::Unsupported("no search is open"))?;
    let entry = search
        .found(&uri)
        .ok_or_else(|| FmError::InvalidParams("not one of the results".to_string()))?;
    if entry.kind != fm_vfs::EntryKind::File {
        return Err(FmError::InvalidParams("not a file".to_string()));
    }
    let text = search.query.content.clone();
    let preview = &search.preview;
    let page = preview.page().filter(|_| preview.selected() == Some(&uri));
    let index = page.map_or(0, |_| preview.current);
    let hit = page.and_then(|p| p.matches.hits.get(index)).cloned();
    let parent = uri
        .parent()
        .ok_or(FmError::Unsupported("cannot preview this location"))?;
    let name = uri.file_name().map(str::to_string);
    crate::search_cmds::show_in_files(s, parent, name)?;
    let files = s.layout.focused();
    let pane = crate::content_open_cmds::content_pane_for(s, files)?;
    s.layout.note_files_focus(files);
    s.layout.focus_pane(files)?;
    s.layout.maximized = None;
    s.layout.touch_files_focus();
    s.coming_match = (!text.is_empty()).then(|| Coming {
        pane,
        uri,
        query: text,
        index,
        hit,
        // A slow server has some time; after it the file opens without its match.
        until: Instant::now() + Duration::from_secs(60),
        searching: false,
    });
    Ok(())
}

pub fn specs() -> Vec<CommandSpec> {
    let for_text = |s: &Session| s.search.as_ref().is_some_and(Search::for_text);
    vec![
        CommandSpec {
            id: "search.preview.select",
            label: "Show Search Result in the File View",
            menu: &["File", "Find Files…", "Show in File View"],
            shortcut: None,
            params: "{uri?: uri of a result (none: empties the view)}",
            enabled: for_text,
            run: run_select,
        },
        CommandSpec {
            id: "search.preview.open",
            label: "Open Search Result in Content Pane",
            menu: &["File", "Find Files…", "Open in Content"],
            shortcut: None,
            params: "{uri: uri of a result}",
            enabled: |s| s.search.is_some(),
            run: run_open,
        },
        CommandSpec {
            id: "search.preview.next",
            label: "Next Match in the File View",
            menu: &["File", "Find Files…", "Next Match"],
            shortcut: None,
            params: "none",
            enabled: for_text,
            run: |s, p| {
                no_params(p)?;
                search(s)?.preview.step(true);
                Ok(())
            },
        },
        CommandSpec {
            id: "search.preview.previous",
            label: "Previous Match in the File View",
            menu: &["File", "Find Files…", "Previous Match"],
            shortcut: None,
            params: "none",
            enabled: for_text,
            run: |s, p| {
                no_params(p)?;
                search(s)?.preview.step(false);
                Ok(())
            },
        },
        CommandSpec {
            id: "search.preview.show",
            label: "Show or Hide the File View in Find Files",
            menu: &["File", "Find Files…", "File View"],
            shortcut: None,
            params: "{on?: bool (default: toggle)}",
            enabled: |s| s.search.is_some(),
            run: |s, p| {
                s.prefs.search_view = match object(p)?.and_then(|m| m.get("on")) {
                    None => !s.prefs.search_view,
                    Some(on) => on
                        .as_bool()
                        .ok_or_else(|| FmError::InvalidParams("on: true or false".to_string()))?,
                };
                Ok(())
            },
        },
        CommandSpec {
            id: "search.preview.resize",
            label: "Resize the File View in Find Files",
            menu: &["File", "Find Files…", "Resize File View"],
            shortcut: None,
            params: "{height: whole number (100-2000 points)}",
            enabled: |s| s.search.is_some(),
            run: |s, p| {
                s.prefs.search_view_height = object(p)?
                    .and_then(|m| m.get("height"))
                    .and_then(Value::as_u64)
                    .and_then(|h| u16::try_from(h).ok())
                    .filter(|h| (MIN_HEIGHT..=MAX_HEIGHT).contains(h))
                    .ok_or_else(|| {
                        FmError::InvalidParams(format!("height: {MIN_HEIGHT} to {MAX_HEIGHT}"))
                    })?;
                Ok(())
            },
        },
    ]
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use serde_json::json;

    fn wait(s: &mut Session, until: impl Fn(&Session) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while !until(s) {
            assert!(Instant::now() < deadline, "timed out");
            s.poll();
            std::thread::sleep(Duration::from_millis(3));
        }
    }

    fn searched(root: &str, text: &str) -> Session {
        let mut s = Session::new().expect("session");
        s.dispatch("search.start", &json!({"root": root, "content": text}))
            .expect("start");
        wait(&mut s, |s| {
            s.search.as_ref().is_some_and(|x| !x.status().running)
        });
        s.poll();
        s
    }

    fn preview(s: &Session) -> &Preview {
        &s.search.as_ref().expect("search").preview
    }

    fn select(s: &mut Session, path: &std::path::Path) {
        s.dispatch(
            "search.preview.select",
            &json!({"uri": path.to_string_lossy()}),
        )
        .expect("select");
    }

    fn settled(s: &Session) -> bool {
        !matches!(preview(s).view(), View::Loading)
    }

    #[test]
    fn a_selected_file_shows_its_matches_and_steps_round() {
        let tmp = tempfile::tempdir().expect("tmp");
        let file = tmp.path().join("notes.rs");
        std::fs::write(&file, "// Code\nfn a() {}\nlet code = \"CODE\";\n").expect("write");
        let mut s = searched(&tmp.path().to_string_lossy(), "code");
        assert!(matches!(preview(&s).view(), View::Nothing));
        select(&mut s, &file);
        assert!(matches!(preview(&s).view(), View::Loading));
        wait(&mut s, settled);
        let View::Page(page) = preview(&s).view() else {
            panic!("{:?}", preview(&s).view());
        };
        let rows: Vec<usize> = page.matches.hits.iter().map(|h| h.segment).collect();
        assert_eq!(rows, [0, 2, 2]);
        assert!(!page.cut);
        let counted = s.search.as_ref().and_then(|x| x.row(0)).expect("row").1;
        assert_eq!(counted.map(|h| h.count), Some(3), "the list says the same");
        let mut seen = Vec::new();
        for id in ["next", "next", "next", "previous"] {
            s.dispatch(&format!("search.preview.{id}"), &Params::Null)
                .expect(id);
            seen.push(preview(&s).current());
        }
        assert_eq!(seen, [1, 2, 0, 2]);
        s.dispatch("search.preview.select", &json!({"uri": null}))
            .expect("none");
        assert!(matches!(preview(&s).view(), View::Nothing));
    }

    /// The search's rule: ASCII letters in either case, everything else as typed.
    #[test]
    fn the_view_marks_exactly_what_the_search_counts() {
        let tmp = tempfile::tempdir().expect("tmp");
        let file = tmp.path().join("a.txt");
        std::fs::write(&file, "É.é [x] é.É\naaa É.É K \u{212a}\n").expect("write");
        for text in ["É.", "[X]", "aa", "k", "\\", "é"] {
            let mut s = searched(&tmp.path().to_string_lossy(), text);
            let counted = s
                .search
                .as_ref()
                .and_then(|x| x.row(0))
                .and_then(|r| r.1)
                .map_or(0, |h| h.count as usize);
            if counted == 0 {
                assert_eq!(text, "\\");
                continue;
            }
            select(&mut s, &file);
            wait(&mut s, settled);
            let View::Page(page) = preview(&s).view() else {
                panic!("{text}");
            };
            assert_eq!(page.matches.hits.len(), counted, "{text}");
        }
    }

    #[test]
    fn a_match_opens_in_a_content_pane_as_the_current_one() {
        let tmp = tempfile::tempdir().expect("tmp");
        let sub = tmp.path().join("sub");
        std::fs::create_dir(&sub).expect("dir");
        let file = sub.join("notes.txt");
        std::fs::write(&file, "a code\nb\nCODE code\nlast code\n").expect("write");
        let mut s = searched(&tmp.path().to_string_lossy(), "code");
        let uri = VfsUri::parse(&file.to_string_lossy()).expect("uri");
        select(&mut s, &file);
        wait(&mut s, settled);
        for _ in 0..2 {
            s.dispatch("search.preview.next", &Params::Null)
                .expect("next");
        }
        let open = json!({"uri": uri.as_str()});
        s.dispatch("search.preview.open", &open).expect("open");
        let pane = s
            .layout
            .panes()
            .into_iter()
            .find(|id| s.pane_kind(*id) == Some(fm_layout::PaneKind::Content))
            .expect("content pane");
        let current = |s: &Session| {
            let find = s.contents.slots.get(&pane)?.find();
            let matches = find.matches.as_ref()?;
            (find.open && s.coming_match.is_none()).then(|| (find.current_index(), matches.total))
        };
        let settle = |s: &mut Session| {
            let deadline = Instant::now() + Duration::from_secs(20);
            while current(s).is_none() {
                assert!(Instant::now() < deadline, "timed out");
                // As the window does each frame.
                let files = s.layout.focused();
                if let Some(name) = s
                    .layout
                    .state_mut(files)
                    .and_then(|p| p.listing.reveal.take())
                    && let Some(state) = s.layout.state_mut(files)
                {
                    state.listing.select_only(Some(&name), 0);
                }
                s.poll();
                crate::content_find_cmds::prepare(s, pane);
                std::thread::sleep(Duration::from_millis(3));
            }
        };
        settle(&mut s);
        assert_eq!(current(&s), Some((2, 4)));
        assert_eq!(
            s.shown_file(pane).map(|f| f.entry.uri).ok().as_ref(),
            Some(&uri)
        );
        // Again, from another match: the same pane.
        let panes = s.layout.panes().len();
        s.dispatch("search.preview.next", &Params::Null)
            .expect("next");
        s.dispatch("search.preview.open", &open).expect("open");
        settle(&mut s);
        assert_eq!(current(&s), Some((3, 4)));
        assert_eq!(s.layout.panes().len(), panes);
        for bad in [
            json!({}),
            json!({"uri": 1}),
            json!({"uri": tmp.path().join("other").to_string_lossy()}),
        ] {
            assert!(s.dispatch("search.preview.open", &bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn only_the_last_of_quick_selections_is_shown() {
        let tmp = tempfile::tempdir().expect("tmp");
        let files: Vec<_> = (0..6)
            .map(|n| {
                let path = tmp.path().join(format!("f{n}.txt"));
                std::fs::write(&path, format!("needle {n}\n").repeat(2000)).expect("write");
                path
            })
            .collect();
        let mut s = searched(&tmp.path().to_string_lossy(), "needle");
        let last = VfsUri::parse(&files[5].to_string_lossy()).expect("uri");
        for (n, file) in files.iter().enumerate() {
            select(&mut s, file);
            if n % 2 == 0 {
                // Long enough for this one to start loading.
                std::thread::sleep(SETTLE + Duration::from_millis(5));
                s.poll();
            }
        }
        for _ in 0..80 {
            s.poll();
            if let View::Page(page) = preview(&s).view() {
                assert!(page.doc.text().starts_with("needle 5"));
            }
            assert_eq!(preview(&s).selected(), Some(&last));
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(matches!(preview(&s).view(), View::Page(_)));
    }

    #[test]
    fn a_file_that_is_gone_or_no_text_any_more_says_so() {
        let tmp = tempfile::tempdir().expect("tmp");
        let (gone, binary) = (tmp.path().join("gone.txt"), tmp.path().join("binary.txt"));
        std::fs::write(&gone, "needle").expect("write");
        std::fs::write(&binary, "needle").expect("write");
        let mut s = searched(&tmp.path().to_string_lossy(), "needle");
        std::fs::remove_file(&gone).expect("remove");
        std::fs::write(&binary, b"needle\0").expect("write");
        for file in [&gone, &binary] {
            select(&mut s, file);
            wait(&mut s, settled);
            let View::Failed(why) = preview(&s).view() else {
                panic!("{file:?}");
            };
            assert!(!why.is_empty());
        }
    }

    /// A server whose files can stop answering.
    struct Hanging {
        inner: fm_testkit::MemFs,
        hang: Arc<AtomicBool>,
    }

    impl Vfs for Hanging {
        fn scheme(&self) -> fm_vfs::Scheme {
            self.inner.scheme()
        }
        fn read_dir(&self, uri: &VfsUri) -> Result<Vec<Entry>, FmError> {
            self.inner.read_dir(uri)
        }
        fn stat(&self, uri: &VfsUri) -> Result<Entry, FmError> {
            self.inner.stat(uri)
        }
        fn open_read(&self, uri: &VfsUri) -> Result<Box<dyn Read + Send>, FmError> {
            while self.hang.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(2));
            }
            self.inner.open_read(uri)
        }
        fn open_write(
            &self,
            uri: &VfsUri,
            opts: fm_vfs::WriteOpts,
        ) -> Result<Box<dyn std::io::Write + Send>, FmError> {
            self.inner.open_write(uri, opts)
        }
        fn create_dir(&self, uri: &VfsUri) -> Result<(), FmError> {
            self.inner.create_dir(uri)
        }
        fn remove(&self, uri: &VfsUri) -> Result<(), FmError> {
            self.inner.remove(uri)
        }
        fn rename(&self, from: &VfsUri, to: &VfsUri) -> Result<(), FmError> {
            self.inner.rename(from, to)
        }
        fn same_device(&self, a: &VfsUri, b: &VfsUri) -> bool {
            self.inner.same_device(a, b)
        }
        fn space(&self, uri: &VfsUri) -> Result<Option<fm_vfs::SpaceInfo>, FmError> {
            self.inner.space(uri)
        }
    }

    #[test]
    fn a_server_that_hangs_holds_up_only_the_view() {
        let inner = fm_testkit::MemFs::new().with_scheme(fm_vfs::Scheme::Sftp);
        let uri = |path: &str| VfsUri::parse(&format!("sftp://me@host{path}")).expect("uri");
        inner.mkdirs(&uri("/d")).expect("dir");
        for name in ["a.txt", "b.txt"] {
            inner
                .put_file(
                    &uri(&format!("/d/{name}")),
                    format!("needle {name}").as_bytes(),
                )
                .expect("file");
        }
        let hang = Arc::new(AtomicBool::new(false));
        let mut s = Session::new().expect("session");
        s.backends.register(Arc::new(Hanging {
            inner,
            hang: hang.clone(),
        }));
        s.dispatch(
            "search.start",
            &json!({"root": uri("/d").as_str(), "content": "needle"}),
        )
        .expect("start");
        wait(&mut s, |s| {
            s.search.as_ref().is_some_and(|x| !x.status().running)
        });
        s.poll();
        hang.store(true, Ordering::Relaxed);
        for name in ["/d/a.txt", "/d/b.txt"] {
            s.dispatch("search.preview.select", &json!({"uri": uri(name).as_str()}))
                .expect("select");
            std::thread::sleep(SETTLE + Duration::from_millis(5));
            let began = Instant::now();
            s.poll();
            assert!(began.elapsed() < Duration::from_millis(500), "poll waited");
            assert!(matches!(preview(&s).view(), View::Loading));
        }
        // The list still sorts and filters.
        s.dispatch("search.filter", &json!({"text": "b"}))
            .expect("filter");
        assert_eq!(s.search.as_ref().map(Search::shown), Some(1));
        hang.store(false, Ordering::Relaxed);
        wait(&mut s, settled);
        let View::Page(page) = preview(&s).view() else {
            panic!("{:?}", preview(&s).view());
        };
        assert!(page.doc.text().starts_with("needle b"));
    }

    #[test]
    fn a_very_large_file_is_shown_in_part() {
        let mem = fm_testkit::MemFs::new();
        let uri = VfsUri::parse("/big.txt").expect("uri");
        let line = "a line without it\n";
        let mut body = String::from("needle\n");
        body.push_str(&line.repeat(MAX_CONTENT_BYTES as usize / line.len() + 1));
        body.push_str("needle\n");
        mem.put_file(&uri, body.as_bytes()).expect("put");
        let entry = mem.stat(&uri).expect("stat");
        let stop = Arc::new(AtomicBool::new(false));
        let page = load(&mem, &entry, &as_searched("needle"), stop.clone()).expect("page");
        assert!(page.cut);
        assert_eq!(page.matches.hits.len(), 1);
        stop.store(true, Ordering::Relaxed);
        assert!(load(&mem, &entry, &as_searched("needle"), stop).is_err());
    }

    #[test]
    fn it_reads_only_what_the_search_found() {
        let tmp = tempfile::tempdir().expect("tmp");
        std::fs::write(tmp.path().join("in.txt"), "needle").expect("write");
        let other = tmp.path().join("other.txt");
        std::fs::write(&other, "secret").expect("write");
        let mut s = searched(&tmp.path().to_string_lossy(), "needle");
        for bad in [
            json!({"uri": other.to_string_lossy()}),
            json!({"uri": 3}),
            json!([]),
        ] {
            assert!(s.dispatch("search.preview.select", &bad).is_err(), "{bad}");
        }
        for bad in [json!({"height": 5}), json!({"height": -1}), json!({})] {
            assert!(s.dispatch("search.preview.resize", &bad).is_err(), "{bad}");
        }
        assert!(
            s.dispatch("search.preview.show", &json!({"on": "yes"}))
                .is_err()
        );
        s.dispatch("search.preview.show", &Params::Null)
            .expect("hide");
        assert!(!s.prefs.search_view);
        // A search by name has no file view.
        s.dispatch(
            "search.start",
            &json!({"root": tmp.path().to_string_lossy(), "name": "*.txt"}),
        )
        .expect("start");
        assert!(!s.command_enabled("search.preview.next"));
        assert!(
            s.dispatch("search.preview.next", &Params::Null).is_err(),
            "nothing to step through"
        );
    }
}
