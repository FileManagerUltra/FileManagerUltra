//! Finished recursive folder scans kept for reuse (capability `content-pane`): a slow scan
//! (`/`, a home folder) shows again at once instead of walking the disk again. Kept in
//! memory only, for this run of the app, looked up by folder path.
//!
//! Only the summary is kept (counts, total size, largest/newest/oldest, subfolder sizes:
//! a few KB), never the entry list of the thumbnail grid (up to `Limits::dir_items`
//! entries, about 2 MB); the grid scans again.
//!
//! A kept scan is never dropped because something changed: scanning a whole disk again for
//! one new file in a busy folder would keep the disk busy all the time. A change below the
//! folder (a file job, a watcher event, a new modification time of the folder itself) marks
//! the scan outdated instead, and the summary says so next to its Scan again button.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use fm_content::{Content, DirDoc};
use fm_vfs::{Entry, VfsUri};

/// Most scans kept; the quickest one to redo goes first.
pub const KEEP: usize = 1024;
/// Scans quicker than this are not kept: running them again keeps them exact at little cost.
pub const SLOW_SCAN: Duration = Duration::from_millis(250);

/// The scanned folder and whether hidden files were included.
type ScanKey = (VfsUri, bool);

#[derive(Debug)]
struct Kept {
    /// The summary, without its entry list.
    content: Arc<Content>,
    /// The folder's modification time when it was scanned.
    modified: Option<SystemTime>,
    /// How long the scan took: the slowest scans are the ones worth keeping.
    took: Duration,
}

#[derive(Debug, Default)]
pub struct ScanCache {
    kept: HashMap<ScanKey, Kept>,
}

impl ScanCache {
    /// The kept summary of `folder` (no entry list), marked outdated when the folder's own
    /// modification time moved on since.
    pub fn get(&mut self, folder: &Entry, show_hidden: bool) -> Option<Arc<Content>> {
        let kept = self.kept.get_mut(&(folder.uri.clone(), show_hidden))?;
        if folder.modified != kept.modified {
            kept.modified = folder.modified;
            mark_outdated(kept);
        }
        Some(kept.content.clone())
    }

    /// Keep the summary of a finished scan of `folder` that took `took`. Stamps `doc` with
    /// its scan time, so the shown copy says it too.
    pub fn put(
        &mut self,
        folder: &Entry,
        show_hidden: bool,
        doc: &mut DirDoc,
        scanned: SystemTime,
        took: Duration,
    ) {
        doc.scanned_at = Some(scanned);
        doc.outdated = false;
        // Copy everything but the entry list, without copying the list.
        let items = std::mem::take(&mut doc.items);
        let summary = doc.clone();
        doc.items = items;
        let key = (folder.uri.clone(), show_hidden);
        self.kept.insert(
            key.clone(),
            Kept {
                content: Arc::new(Content::Dir(summary)),
                modified: folder.modified,
                took,
            },
        );
        if self.kept.len() > KEEP {
            // The scan just made always stays, even when it was the quickest.
            let quickest = self
                .kept
                .iter()
                .filter(|(k, _)| **k != key)
                .min_by_key(|(_, kept)| kept.took)
                .map(|(k, _)| k.clone());
            if let Some(quickest) = quickest {
                self.kept.remove(&quickest);
            }
        }
    }

    /// Something changed in `dir`: every kept scan of `dir` or a folder above it is outdated.
    pub fn changed(&mut self, dir: &VfsUri) {
        if self.kept.is_empty() {
            return;
        }
        // By lookup: this runs on the UI thread for every change on disk, so its cost must
        // not grow with the number of kept scans.
        let mut at = Some(dir.clone());
        while let Some(folder) = at {
            at = folder.parent();
            let mut key = (folder, false);
            for show_hidden in [false, true] {
                key.1 = show_hidden;
                if let Some(kept) = self.kept.get_mut(&key) {
                    mark_outdated(kept);
                }
            }
        }
    }

    /// Drop the kept scans of `folder` (both hidden-file variants), so it is scanned again.
    pub fn forget(&mut self, folder: &VfsUri) {
        self.kept.retain(|(uri, _), _| uri != folder);
    }

    pub fn len(&self) -> usize {
        self.kept.len()
    }

    pub fn is_empty(&self) -> bool {
        self.kept.is_empty()
    }
}

fn mark_outdated(kept: &mut Kept) {
    if let Content::Dir(doc) = kept.content.as_ref()
        && !doc.outdated
    {
        kept.content = Arc::new(Content::Dir(DirDoc {
            outdated: true,
            ..doc.clone()
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::{KEEP, ScanCache};
    use fm_content::{Content, DirDoc};
    use fm_vfs::{Entry, EntryKind, VfsUri};
    use std::time::{Duration, SystemTime};

    fn folder(path: &str, modified: u64) -> Entry {
        let mut e = Entry::new(VfsUri::parse(path).expect("uri"), EntryKind::Dir);
        e.modified = Some(SystemTime::UNIX_EPOCH + Duration::from_secs(modified));
        e
    }

    fn doc(bytes: u64) -> DirDoc {
        let fs = fm_testkit::MemFs::new();
        fs.mkdirs_str("/d/sub").expect("dir");
        let root = fm_vfs::Vfs::stat(&fs, &VfsUri::parse("/d").expect("uri")).expect("stat");
        let mut doc = fm_content::dir::summarize(&fs, &root, &fm_content::Limits::default(), true)
            .expect("summary");
        doc.bytes = bytes;
        doc
    }

    fn shown(content: &Content) -> (u64, bool, bool) {
        match content {
            Content::Dir(d) => (d.bytes, d.outdated, d.scanned_at.is_some()),
            _ => (0, false, false),
        }
    }

    fn keep(cache: &mut ScanCache, path: &str, bytes: u64, took: u64) {
        let mut d = doc(bytes);
        let at = SystemTime::now();
        cache.put(
            &folder(path, 10),
            false,
            &mut d,
            at,
            Duration::from_secs(took),
        );
    }

    fn has(cache: &mut ScanCache, path: &str) -> bool {
        cache.get(&folder(path, 10), false).is_some()
    }

    #[test]
    fn a_kept_summary_comes_back_by_path_without_its_entry_list() {
        let mut cache = ScanCache::default();
        let root = folder("/", 10);
        let mut shown_doc = doc(42);
        cache.put(
            &root,
            false,
            &mut shown_doc,
            SystemTime::now(),
            Duration::from_secs(5),
        );
        assert!(shown_doc.scanned_at.is_some() && !shown_doc.items.is_empty());
        let got = cache.get(&root, false).expect("kept");
        assert_eq!(shown(&got), (42, false, true));
        match got.as_ref() {
            Content::Dir(d) => {
                assert!(d.items.is_empty(), "no entry list is kept");
                assert!(!d.subdirs.is_empty(), "subfolder sizes are");
            }
            _ => panic!("a folder summary"),
        }
        assert!(
            cache.get(&root, true).is_none(),
            "hidden files are a separate scan"
        );
        cache.forget(&root.uri);
        assert!(cache.get(&root, false).is_none());
    }

    #[test]
    fn changes_below_mark_the_scan_outdated_but_keep_it() {
        let mut cache = ScanCache::default();
        keep(&mut cache, "/", 1, 5);
        keep(&mut cache, "/home", 2, 5);
        cache.changed(&VfsUri::parse("/home/me/.cache").expect("uri"));
        let root_now = cache.get(&folder("/", 10), false).expect("kept");
        assert_eq!(shown(&root_now), (1, true, true));
        let home_now = cache.get(&folder("/home", 10), false).expect("kept");
        assert_eq!(shown(&home_now), (2, true, true));
        let mut hidden = doc(3);
        let at = SystemTime::now();
        cache.put(
            &folder("/srv", 10),
            true,
            &mut hidden,
            at,
            Duration::from_secs(5),
        );
        cache.changed(&VfsUri::parse("/srv").expect("uri"));
        let srv_now = cache.get(&folder("/srv", 10), true).expect("kept");
        assert!(
            shown(&srv_now).1,
            "the folder itself, hidden files included"
        );
        let mut cache = ScanCache::default();
        keep(&mut cache, "/home", 2, 5);
        cache.changed(&VfsUri::parse("/etc").expect("uri"));
        let home_now = cache.get(&folder("/home", 10), false).expect("kept");
        assert!(!shown(&home_now).1, "a sibling is no change");
    }

    #[test]
    fn a_new_modification_time_of_the_folder_marks_it_outdated() {
        let mut cache = ScanCache::default();
        keep(&mut cache, "/data", 1, 5);
        let got = cache.get(&folder("/data", 11), false).expect("kept");
        assert!(shown(&got).1);
        let got = cache.get(&folder("/data", 11), false).expect("kept");
        assert!(shown(&got).1, "stays outdated until scanned again");
    }

    #[test]
    fn the_slowest_scans_stay_and_the_newest_always_does() {
        let mut cache = ScanCache::default();
        // Scan i took i+2 seconds; /f0 is the quickest.
        for i in 0..KEEP as u64 {
            keep(&mut cache, &format!("/f{i}"), i, i + 2);
        }
        keep(&mut cache, "/slow", 0, 999);
        assert_eq!(cache.len(), KEEP);
        assert!(!has(&mut cache, "/f0"), "the quickest went");
        assert!(has(&mut cache, "/f1"));
        keep(&mut cache, "/quick", 0, 1);
        assert_eq!(cache.len(), KEEP);
        assert!(has(&mut cache, "/quick"), "the scan just made stays");
        assert!(!has(&mut cache, "/f1"));
    }
}
