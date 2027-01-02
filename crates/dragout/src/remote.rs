//! Items without a path on this computer (on a phone or server): what a drag says about them
//! and how the receiver gets their contents. Nothing is read before the receiver asks.

use std::collections::HashSet;
use std::fmt;
use std::io::{self, Read};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::SystemTime;

use crate::{DragError, MAX_PATHS};

/// Longest name offered, in UTF-16 units (Windows' limit for one name).
const MAX_NAME: usize = 255;
/// Failures kept for the notice; the rest is only counted.
const MAX_FAILURES: usize = 20;

/// Opens the contents from a byte offset. Called off the window's thread.
pub type Open = Arc<dyn Fn(u64) -> io::Result<Box<dyn Read + Send>> + Send + Sync>;

/// Most files and folders in one drag, with everything inside the folders.
pub const MAX_TREE: usize = 100_000;
/// Longest path below the folder of the drop, in UTF-16 units: Windows' descriptor holds 260
/// with the final NUL.
const MAX_RELATIVE: usize = 259;

/// Everything in the dragged folders: first the dragged items in their own order, then what
/// is inside, every folder before its contents. Called once, after the drop, off the window's
/// thread.
pub type List = Arc<dyn Fn() -> io::Result<Vec<RemoteItem>> + Send + Sync>;

/// One file or folder on a phone or server.
#[derive(Clone)]
pub struct RemoteItem {
    /// Its name; inside a dragged folder the path from that folder, with `\`.
    pub name: String,
    pub folder: bool,
    pub size: Option<u64>,
    pub modified: Option<SystemTime>,
    pub open: Open,
}

impl fmt::Debug for RemoteItem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RemoteItem")
            .field("name", &self.name)
            .field("size", &self.size)
            .finish_non_exhaustive()
    }
}

/// Check what is dragged and make every name one that any system takes, each only once.
pub fn checked(mut items: Vec<RemoteItem>) -> Result<Vec<RemoteItem>, DragError> {
    if items.is_empty() {
        return Err(DragError::BadPayload("nothing to drag".into()));
    }
    if items.len() > MAX_PATHS {
        return Err(DragError::BadPayload(format!(
            "at most {MAX_PATHS} items can be dragged out at once"
        )));
    }
    let names = unique_names(items.iter().map(|i| i.name.as_str()));
    for (item, name) in items.iter_mut().zip(names) {
        item.name = name;
    }
    Ok(items)
}

/// Check what [`List`] gave for the dragged items `top`: the same items first, every name safe,
/// and every folder before its contents.
pub fn checked_tree(
    top: &[RemoteItem],
    all: Vec<RemoteItem>,
) -> Result<Vec<RemoteItem>, DragError> {
    let bad = |why: String| Err(DragError::BadPayload(why));
    if all.len() > MAX_TREE {
        return bad(format!("more than {MAX_TREE} files"));
    }
    let same = |(a, b): (&RemoteItem, &RemoteItem)| a.name == b.name && a.folder == b.folder;
    if all.len() < top.len() || !top.iter().zip(&all).all(same) {
        return bad("the dragged items changed".into());
    }
    let mut folders = HashSet::new();
    for (nth, item) in all.iter().enumerate() {
        let name = item.name.as_str();
        if name.encode_utf16().count() > MAX_RELATIVE {
            return bad(format!("the path is too long for Windows: {name}"));
        }
        let placed = match name.rsplit_once('\\') {
            Some((parent, _)) => folders.contains(parent),
            None => nth < top.len(),
        };
        if !placed || name.split('\\').any(|part| safe_name(part) != part) {
            return bad(format!("unusable name: {}", safe_name(name)));
        }
        if item.folder {
            folders.insert(name);
        }
    }
    Ok(all)
}

/// [`safe_name`] of each, numbered where two would be the same in any case.
pub fn unique_names<'a>(names: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut taken = HashSet::new();
    names
        .map(|name| {
            let plain = safe_name(name);
            let mut name = plain.clone();
            let mut n = 2;
            while !taken.insert(name.to_lowercase()) {
                name = numbered(&plain, n);
                n += 1;
            }
            name
        })
        .collect()
}

fn split(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(at) if at > 0 => name.split_at(at),
        _ => (name, ""),
    }
}

/// `stem` cut so that it fits with `rest` behind it.
fn fitted(stem: &str, rest: &str) -> String {
    let room = MAX_NAME.saturating_sub(rest.encode_utf16().count());
    let mut used = 0;
    let stem: String = stem
        .chars()
        .take_while(|c| {
            used += c.len_utf16();
            used <= room
        })
        .collect();
    format!("{stem}{rest}")
}

fn numbered(name: &str, n: usize) -> String {
    let (stem, ext) = split(name);
    fitted(stem, &format!(" ({n}){ext}"))
}

/// A single file name: no separators, control characters or characters Windows refuses, no
/// trailing dots or spaces, and no device name such as `CON`.
pub fn safe_name(name: &str) -> String {
    let clean: String = name
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    let clean = clean.trim_end_matches(['.', ' ']).trim_start_matches(' ');
    let (stem, ext) = split(clean);
    // An endless "extension" is part of the name.
    let clean = if ext.encode_utf16().count() > 32 {
        fitted(clean, "")
    } else {
        fitted(stem, ext)
    };
    let clean = clean.trim_end_matches(['.', ' ']);
    let base = clean
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_uppercase();
    let port = base
        .strip_prefix("COM")
        .or_else(|| base.strip_prefix("LPT"))
        .is_some_and(|n| n.chars().count() == 1 && n.chars().all(|c| "123456789¹²³".contains(c)));
    if clean.is_empty() {
        "file".to_owned()
    } else if port || matches!(base.as_str(), "CON" | "PRN" | "AUX" | "NUL") {
        format!("_{clean}")
    } else {
        clean.to_owned()
    }
}

/// How the receiver is getting on; clones are the same record.
#[derive(Clone)]
pub struct Progress(Arc<Shared>);

struct Shared {
    over: AtomicBool,
    left_out: AtomicUsize,
    failures: Mutex<Vec<String>>,
    wake: Box<dyn Fn() + Send + Sync>,
}

impl Progress {
    /// `wake` is called, from any thread, when there is something new.
    pub fn new(wake: impl Fn() + Send + Sync + 'static) -> Self {
        Self(Arc::new(Shared {
            over: AtomicBool::new(false),
            left_out: AtomicUsize::new(0),
            failures: Mutex::new(Vec::new()),
            wake: Box::new(wake),
        }))
    }

    /// The receiver is done with the files, or gave up.
    pub fn is_over(&self) -> bool {
        self.0.over.load(Ordering::Acquire)
    }

    pub fn finish(&self) {
        if !self.0.over.swap(true, Ordering::AcqRel) {
            (self.0.wake)();
        }
    }

    pub fn failed(&self, name: &str, why: &dyn fmt::Display) {
        let mut all = self
            .0
            .failures
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let line = format!("{name}: {why}");
        if all.len() < MAX_FAILURES && !all.contains(&line) {
            all.push(line);
        }
        drop(all);
        (self.0.wake)();
    }

    /// Links and special files in the folders that the receiver does not get.
    pub fn set_left_out(&self, items: usize) {
        self.0.left_out.store(items, Ordering::Release);
    }

    pub fn left_out(&self) -> usize {
        self.0.left_out.load(Ordering::Acquire)
    }

    /// The failures since the last call.
    pub fn take_failures(&self) -> Vec<String> {
        std::mem::take(
            &mut *self
                .0
                .failures
                .lock()
                .unwrap_or_else(PoisonError::into_inner),
        )
    }
}

/// Reads one item for a receiver, which may also jump around in it. A file that ends before
/// its size is a failure: the receiver would keep half a photo.
pub struct Contents {
    item: RemoteItem,
    progress: Progress,
    reader: Option<Box<dyn Read + Send>>,
    /// Where `reader` is.
    at: u64,
    /// Where the receiver wants to read next.
    wanted: u64,
}

impl Contents {
    pub fn new(item: RemoteItem, progress: Progress) -> Self {
        Self {
            item,
            progress,
            reader: None,
            at: 0,
            wanted: 0,
        }
    }

    /// The same item at the same place, with a reader of its own.
    pub fn another(&self) -> Self {
        let mut other = Self::new(self.item.clone(), self.progress.clone());
        other.wanted = self.wanted;
        other
    }

    pub fn size(&self) -> Option<u64> {
        self.item.size
    }

    pub fn position(&self) -> u64 {
        self.wanted
    }

    pub fn seek(&mut self, to: u64) {
        self.wanted = to;
    }

    /// Fill `buf` as far as the file goes; less than that is the end.
    pub fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let got = self.fill(buf);
        if let Err(e) = &got {
            self.reader = None;
            self.progress.failed(&self.item.name, e);
        }
        got
    }

    fn fill(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() || self.item.size.is_some_and(|size| self.wanted >= size) {
            return Ok(0);
        }
        if self.at != self.wanted {
            self.reader = None;
        }
        let mut reader = match self.reader.take() {
            Some(r) => r,
            None => (self.item.open)(self.wanted)?,
        };
        self.at = self.wanted;
        let mut done = 0;
        while let Some(rest) = buf.get_mut(done..).filter(|r| !r.is_empty()) {
            match reader.read(rest) {
                Ok(0) => break,
                Ok(n) => done += n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
        self.at += done as u64;
        self.wanted = self.at;
        if done < buf.len() && self.item.size.is_some_and(|size| self.at < size) {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "the file ended before its full size",
            ));
        }
        self.reader = Some(reader);
        Ok(done)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(name: &str, data: &'static [u8], size: Option<u64>) -> RemoteItem {
        RemoteItem {
            name: name.into(),
            folder: false,
            size,
            modified: None,
            open: Arc::new(move |from| {
                let rest = data.get(from as usize..).unwrap_or_default();
                Ok(Box::new(rest) as Box<dyn Read + Send>)
            }),
        }
    }

    #[test]
    fn names_cannot_leave_the_folder_or_name_a_device() {
        assert_eq!(safe_name("../../etc/passwd"), ".._.._etc_passwd");
        assert_eq!(
            safe_name("..\\..\\Startup\\run.bat"),
            ".._.._Startup_run.bat"
        );
        assert_eq!(safe_name("a\u{1}b:c?.txt"), "a_b_c_.txt");
        for (given, safe) in [
            ("..", "file"),
            ("", "file"),
            ("photo. . ", "photo"),
            ("con", "_con"),
            ("NUL.txt", "_NUL.txt"),
            ("com1.log", "_com1.log"),
            ("com10.log", "com10.log"),
            ("console.log", "console.log"),
            (".hidden", ".hidden"),
        ] {
            assert_eq!(safe_name(given), safe, "{given:?}");
        }
        let long = safe_name(&format!("{}.jpg", "é".repeat(400)));
        assert!(long.ends_with("é.jpg") && long.encode_utf16().count() == MAX_NAME);
        let odd = safe_name(&format!("a.{}", "😀".repeat(400)));
        assert!(odd.encode_utf16().count() <= MAX_NAME);
    }

    #[test]
    fn names_are_unique_whatever_their_case() {
        let items = ["a.jpg", "A.JPG", "a.jpg", "a:b", "a?b"];
        let items = items.map(|n| item(n, b"", None)).to_vec();
        let names: Vec<String> = checked(items)
            .expect("items")
            .into_iter()
            .map(|i| i.name)
            .collect();
        assert_eq!(names, ["a.jpg", "A (2).JPG", "a (3).jpg", "a_b", "a_b (2)"]);
        assert!(checked(Vec::new()).is_err());
        assert!(checked(vec![item("a", b"", None); MAX_PATHS + 1]).is_err());
    }

    #[test]
    fn a_tree_keeps_the_dragged_items_first_and_cannot_leave_the_folder() {
        let folder = |name: &str| RemoteItem {
            folder: true,
            ..item(name, b"", None)
        };
        let file = |name: &str| item(name, b"", None);
        let top = [folder("trip"), file("b.jpg")];
        let tree = |rest: &[RemoteItem]| {
            checked_tree(&top, [&top[..], rest].concat()).map(|all| all.len())
        };
        let day = folder("trip\\day");
        assert_eq!(tree(&[day.clone(), file("trip\\day\\a.jpg")]), Ok(4));
        assert!(
            tree(&[file("trip\\day\\a.jpg"), day]).is_err(),
            "folder first"
        );
        for bad in [
            "trip\\..\\x",
            "\\x",
            "trip\\",
            "trip\\a/b",
            "other",
            "b.jpg\\x",
        ] {
            assert!(tree(&[file(bad)]).is_err(), "{bad}");
        }
        let long = format!("trip\\{}\\{}", "a".repeat(200), "b".repeat(100));
        let parent = folder(&format!("trip\\{}", "a".repeat(200)));
        assert!(tree(&[parent, file(&long)]).is_err());
        assert!(checked_tree(&top, vec![file("b.jpg"), folder("trip")]).is_err());
        assert!(checked_tree(&top, Vec::new()).is_err());
    }

    #[test]
    fn contents_are_read_in_order_and_from_anywhere() {
        let progress = Progress::new(|| {});
        let mut c = Contents::new(item("a", b"0123456789", Some(10)), progress.clone());
        let mut buf = [0u8; 4];
        assert_eq!((c.read(&mut buf).ok(), &buf), (Some(4), b"0123"));
        assert_eq!((c.read(&mut buf).ok(), &buf), (Some(4), b"4567"));
        assert_eq!(c.another().position(), 8);
        c.seek(2);
        assert_eq!((c.read(&mut buf).ok(), &buf), (Some(4), b"2345"));
        c.seek(8);
        assert_eq!(c.read(&mut buf).ok(), Some(2));
        assert_eq!(c.read(&mut buf).ok(), Some(0));
        c.seek(u64::MAX);
        assert_eq!(c.read(&mut buf).ok(), Some(0));
        assert!(progress.take_failures().is_empty());
    }

    #[test]
    fn a_file_that_ends_early_is_a_failure_that_names_it() {
        let woken = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&woken);
        let progress = Progress::new(move || {
            count.fetch_add(1, Ordering::SeqCst);
        });
        let mut c = Contents::new(item("a.jpg", b"0123", Some(10)), progress.clone());
        assert!(c.read(&mut [0u8; 8]).is_err());
        let said = progress.take_failures();
        assert!(said.len() == 1 && said.iter().all(|s| s.starts_with("a.jpg: ")));
        assert!(progress.take_failures().is_empty() && !progress.is_over());
        progress.finish();
        progress.finish();
        assert!(progress.is_over());
        assert_eq!(woken.load(Ordering::SeqCst), 2);
        // Without a known size the end is the end.
        let mut c = Contents::new(item("b", b"0123", None), progress);
        assert_eq!(c.read(&mut [0u8; 8]).ok(), Some(4));
    }
}
