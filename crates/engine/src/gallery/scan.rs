//! Finds the files below a gallery's folder on a thread of its own. Results go out in small
//! batches over a bounded channel, so a fast disk waits for the UI instead of filling memory;
//! a cancelled scan ends at the next folder or file. Symlinked folders and other mounted
//! filesystems are never entered.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender, TrySendError, bounded};
use fm_layout::PaneId;
use fm_vfs::{Entry, FmError, Vfs, VfsUri};

use super::arrange::{Folder, Tile};

/// Batches waiting for the UI at most.
const QUEUE: usize = 8;
/// Files (and folders) in one batch.
const BATCH: usize = 256;
/// A batch goes out at least this often, however few files it has.
const FLUSH_EVERY: Duration = Duration::from_millis(100);
/// Folders deeper than this are left out.
const MAX_DEPTH: usize = 512;

/// What a scan was started for. A batch counts only while all of this still holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Tag {
    pub workspace: u64,
    pub pane: PaneId,
    pub root: VfsUri,
    pub hidden: bool,
    pub generation: u64,
}

/// A folder to read; `entries` when its listing is known already.
pub(super) struct Start {
    pub folder: Arc<Folder>,
    pub entries: Option<Arc<[Entry]>>,
}

/// What one folder holds.
#[derive(Debug)]
pub(super) struct Read {
    pub folder: Arc<Folder>,
    pub files: Vec<Arc<Tile>>,
    /// The folders directly inside that a scan enters.
    pub subfolders: Vec<Arc<Folder>>,
}

#[derive(Debug, Default)]
pub(super) struct Batch {
    pub reads: Vec<Read>,
    /// Folders that could not be read, with the first reason.
    pub unreadable: usize,
    pub error: Option<String>,
    /// Folders left out: another filesystem, or too deep.
    pub skipped: usize,
    /// The scan is complete.
    pub done: bool,
}

pub(super) struct Scan {
    pub tag: Arc<Tag>,
    pub results: Receiver<(Arc<Tag>, Batch)>,
    cancel: Arc<AtomicBool>,
}

impl Drop for Scan {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl Scan {
    /// Read `starts` and, with `deep`, everything below them.
    pub fn start(
        vfs: Arc<dyn Vfs>,
        tag: Tag,
        starts: Vec<Start>,
        deep: bool,
    ) -> Result<Self, FmError> {
        let (tx, results) = bounded(QUEUE);
        let cancel = Arc::new(AtomicBool::new(false));
        let tag = Arc::new(tag);
        let walk = Walk {
            vfs,
            tag: tag.clone(),
            tx,
            cancel: cancel.clone(),
            batch: Batch::default(),
            held: 0,
            flushed: Instant::now(),
        };
        std::thread::Builder::new()
            .name("fm-gallery".into())
            .spawn(move || walk.run(starts, deep))
            .map_err(|e| FmError::backend("gallery", e.to_string()))?;
        Ok(Self {
            tag,
            results,
            cancel,
        })
    }
}

/// The scan was cancelled or nobody listens any more.
struct Ended;

struct Walk {
    vfs: Arc<dyn Vfs>,
    tag: Arc<Tag>,
    tx: Sender<(Arc<Tag>, Batch)>,
    cancel: Arc<AtomicBool>,
    batch: Batch,
    /// Files and folders in `batch`.
    held: usize,
    flushed: Instant,
}

impl Walk {
    fn run(mut self, starts: Vec<Start>, deep: bool) {
        // Ending early needs no report: the pane dropped the scan itself.
        let _ = self.walk(starts, deep);
    }

    fn walk(&mut self, starts: Vec<Start>, deep: bool) -> Result<(), Ended> {
        let device = self
            .vfs
            .stat(&self.tag.root)
            .ok()
            .and_then(|e| e.meta.device);
        let mut stack: Vec<Start> = starts;
        stack.reverse();
        while let Some(start) = stack.pop() {
            self.check()?;
            let entries = match start.entries {
                Some(entries) => entries,
                None => match self.vfs.read_dir(&start.folder.uri) {
                    Ok(list) => list.into(),
                    // Removed since its parent was read: nothing is in it any more.
                    Err(FmError::NotFound(_)) => Arc::from(Vec::new()),
                    Err(err) => {
                        self.batch.unreadable += 1;
                        self.batch.error.get_or_insert_with(|| err.to_string());
                        continue;
                    }
                },
            };
            let below = self.read(&start.folder, &entries, device)?;
            if deep {
                stack.extend(below.into_iter().rev().map(|folder| Start {
                    folder,
                    entries: None,
                }));
            }
        }
        self.batch.done = true;
        self.flush()
    }

    /// Add one folder's files to the batch; returns the folders inside it to enter.
    fn read(
        &mut self,
        folder: &Arc<Folder>,
        entries: &[Entry],
        device: Option<u64>,
    ) -> Result<Vec<Arc<Folder>>, Ended> {
        let mut read = Read {
            folder: folder.clone(),
            files: Vec::new(),
            subfolders: Vec::new(),
        };
        for entry in entries {
            if !self.tag.hidden && crate::is_hidden(entry) {
                continue;
            }
            if entry.is_dir() {
                let elsewhere = matches!((device, entry.meta.device), (Some(a), Some(b)) if a != b);
                if elsewhere || folder.depth >= MAX_DEPTH || entry.meta.unusable.is_some() {
                    self.batch.skipped += 1;
                } else {
                    read.subfolders.push(folder.child(entry));
                }
            } else if !entry.is_dir_like() {
                read.files.push(Tile::new(entry.clone(), folder));
            }
        }
        read.subfolders.sort_by(|a, b| a.compare(b));
        let below = read.subfolders.clone();
        self.held += read.files.len() + 1;
        self.batch.reads.push(read);
        if self.held >= BATCH || self.flushed.elapsed() >= FLUSH_EVERY {
            self.flush()?;
        }
        Ok(below)
    }

    fn check(&self) -> Result<(), Ended> {
        if self.cancel.load(Ordering::Relaxed) {
            Err(Ended)
        } else {
            Ok(())
        }
    }

    /// Hand the batch over, waiting while the queue is full.
    fn flush(&mut self) -> Result<(), Ended> {
        self.held = 0;
        self.flushed = Instant::now();
        let mut message = (self.tag.clone(), std::mem::take(&mut self.batch));
        loop {
            self.check()?;
            match self.tx.try_send(message) {
                Ok(()) => return Ok(()),
                Err(TrySendError::Disconnected(_)) => return Err(Ended),
                Err(TrySendError::Full(back)) => {
                    message = back;
                    std::thread::sleep(Duration::from_millis(4));
                }
            }
        }
    }
}
