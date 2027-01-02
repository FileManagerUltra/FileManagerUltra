//! File-operation jobs: the bridge between `fm-ops` pipelines and the job lanes.
//!
//! A request is submitted on the lane of its destination (source for delete/rename/mkdir).
//! The worker publishes progress and parked conflicts into a per-job shared slot; the
//! UI-side [`Session::poll`] copies them into the job table without ever blocking, and on
//! completion records the undo entry and invalidates every touched directory.
//!
//! A copy, move or duplicate does not park on existing files: it sets them aside and waits
//! for answers without a worker once the rest is done (`answers`).

mod answers;

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, RecvTimeoutError, Sender, unbounded};

use fm_ops::{
    Backends, CancelFlag, Choice, Conflict, ConflictPolicy, Decision, OpCtx, OpKind, OpReport,
    Progress, UndoRecord,
};
use fm_vfs::{FmError, Vfs, VfsUri};

use crate::backends::{VfsRegistry, bulk_lane_for};
use crate::dircache::DirState;
use crate::jobs::{JobCtx, JobEvent, JobId};
use crate::server_traffic::JobHold;
use crate::session::Session;

/// Cap on the sources of one job (hostile or accidental selections).
pub const MAX_SOURCES: usize = 10_000;
/// Finished jobs kept in the table before the oldest are dropped.
const MAX_FINISHED: usize = 50;
/// Failed items kept per summary.
const MAX_FAILURES: usize = 100;
/// Progress events are throttled so a fast copy cannot flood the channel.
const PROGRESS_EVERY: Duration = Duration::from_millis(30);
/// How often a parked worker re-checks its cancel flag.
const PARK_TICK: Duration = Duration::from_millis(50);

impl Backends for VfsRegistry {
    fn vfs(&self, uri: &VfsUri) -> Result<Arc<dyn Vfs>, FmError> {
        self.require(uri)
    }
}

/// A mutating operation to run as a job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpRequest {
    Copy {
        sources: Vec<VfsUri>,
        dest: VfsUri,
        policy: ConflictPolicy,
    },
    Move {
        sources: Vec<VfsUri>,
        dest: VfsUri,
        policy: ConflictPolicy,
    },
    /// Copy that numbers items already inside `dest` (`a (2).txt`) instead of skipping them.
    Duplicate {
        sources: Vec<VfsUri>,
        dest: VfsUri,
        policy: ConflictPolicy,
    },
    Trash {
        sources: Vec<VfsUri>,
    },
    DeletePermanent {
        sources: Vec<VfsUri>,
    },
    Mkdir {
        parent: VfsUri,
        name: String,
    },
    NewFile {
        parent: VfsUri,
        name: String,
    },
    Rename {
        uri: VfsUri,
        name: String,
    },
    Undo(UndoRecord),
    /// Set the permission bits of each item, and of everything inside folders when
    /// `recursive` (not undoable). `elevate`: with administrator rights (local Unix only,
    /// one item at a time, never recursive).
    Chmod {
        sources: Vec<VfsUri>,
        mode: u32,
        recursive: bool,
        elevate: bool,
    },
    /// Change the owner and/or group of each item (recursively when asked; not undoable).
    /// `elevate`: with administrator rights (local Unix only).
    Chown {
        sources: Vec<VfsUri>,
        change: fm_vfs::OwnerChange,
        recursive: bool,
        elevate: bool,
    },
    /// Write a buffer the app produced (a filled or signed PDF) through a temp file.
    WriteBytes {
        dest: VfsUri,
        bytes: SharedBytes,
        mode: WriteMode,
    },
    /// Fetch a remote file to a private temp folder and hand it to the default application.
    OpenRemote {
        uri: VfsUri,
        name: String,
        size: Option<u64>,
    },
    /// Copy files of a phone or server to a private temporary folder for another program that
    /// they were dropped on, and tell it where they are.
    HandOver(crate::drag_out::HandOver),
    /// Copy everything in the archive mounted at `root` into a new folder `name` (or
    /// `name (N)`) in `dest_dir` (add-archive-vfs).
    Extract {
        root: VfsUri,
        /// The archive file itself (its size is the bomb check's yardstick).
        container: VfsUri,
        dest_dir: VfsUri,
        name: String,
    },
    /// Create a new archive from `sources` at `target` (numbered when taken), optionally
    /// cut into parts of `split` bytes.
    Compress {
        sources: Vec<VfsUri>,
        target: VfsUri,
        options: fm_archive::write::CompressOptions,
        split: Option<u64>,
    },
    /// Write an archive with its staged changes, over itself or as a copy.
    ArchiveSave(crate::archive_ops::SaveTarget),
    /// Concatenate the numbered parts `first` belongs to into one file.
    Join {
        first: VfsUri,
        target: Option<VfsUri>,
    },
    /// Stage `sources` in the archive folder `dest` (asking about names already there),
    /// and save the archive in the same job when `save` is set.
    Add {
        sources: Vec<VfsUri>,
        dest: VfsUri,
        policy: ConflictPolicy,
        save: Option<crate::archive_ops::SaveTarget>,
    },
}

/// Bytes shared with a job; compared by identity (they can be large).
#[derive(Clone)]
pub struct SharedBytes(pub Arc<[u8]>);

impl std::fmt::Debug for SharedBytes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "SharedBytes({} bytes)", self.0.len())
    }
}

impl PartialEq for SharedBytes {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for SharedBytes {}

/// How [`OpRequest::WriteBytes`] treats an existing target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WriteMode {
    /// Ask through the conflict prompt.
    Ask,
    /// Use the first free name (`name 2.pdf`, …).
    Numbered,
    /// Replace it, but only if it still holds exactly these bytes.
    Replace { original: SharedBytes },
}

fn items(n: usize) -> String {
    if n == 1 {
        "1 item".to_string()
    } else {
        format!("{n} items")
    }
}

fn leaf(uri: &VfsUri) -> String {
    uri.file_name().unwrap_or("/").to_string()
}

impl OpRequest {
    /// The kind recorded on the undo stack; `None` for undo itself.
    pub fn kind(&self) -> Option<OpKind> {
        Some(match self {
            Self::Copy { .. } | Self::Duplicate { .. } => OpKind::Copy,
            Self::Move { .. } => OpKind::Move,
            Self::Trash { .. } | Self::DeletePermanent { .. } => OpKind::Delete,
            Self::Mkdir { .. } => OpKind::Mkdir,
            Self::NewFile { .. } => OpKind::NewFile,
            Self::Rename { .. } => OpKind::Rename,
            Self::Undo(_)
            | Self::Chmod { .. }
            | Self::Chown { .. }
            | Self::Add { save: Some(_), .. } => {
                return None;
            }
            Self::OpenRemote { .. }
            | Self::HandOver(_)
            | Self::WriteBytes { .. }
            | Self::ArchiveSave(_) => {
                return None;
            }
            Self::Extract { .. } | Self::Compress { .. } | Self::Add { .. } | Self::Join { .. } => {
                OpKind::Copy
            }
        })
    }

    pub fn label(&self) -> String {
        match self {
            Self::Copy { sources, dest, .. } | Self::Duplicate { sources, dest, .. } => {
                format!("Copy {} to {}", items(sources.len()), leaf(dest))
            }
            Self::Move { sources, dest, .. } => {
                format!("Move {} to {}", items(sources.len()), leaf(dest))
            }
            Self::Trash { sources } => format!("Trash {}", items(sources.len())),
            Self::DeletePermanent { sources } => format!("Delete {}", items(sources.len())),
            Self::Mkdir { name, .. } => format!("Create folder {name}"),
            Self::NewFile { name, .. } => format!("Create file {name}"),
            Self::Rename { uri, name } => format!("Rename {} to {name}", leaf(uri)),
            Self::Undo(_) => "Undo".to_string(),
            Self::Chmod { sources, mode, .. } => {
                format!("Set permissions {mode:o} on {}", items(sources.len()))
            }
            Self::Chown { sources, .. } => format!("Change owner of {}", items(sources.len())),
            Self::OpenRemote { name, .. } => format!("Open {name}"),
            Self::HandOver(order) => {
                format!("Copy {} for another application", items(order.len()))
            }
            Self::WriteBytes { dest, .. } => format!("Save {}", leaf(dest)),
            Self::Extract { name, .. } => format!("Extract to {name}"),
            Self::Compress {
                sources, target, ..
            } => format!("Compress {} to {}", items(sources.len()), leaf(target)),
            Self::Join { first, .. } => format!("Join parts of {}", leaf(first)),
            Self::Add { sources, dest, .. } => {
                format!("Add {} to {}", items(sources.len()), leaf(&dest.root()))
            }
            Self::ArchiveSave(t) => match (&t.backup, &t.copy_to) {
                (Some(crate::archive_parts::BackupAction::Restore), _) => {
                    format!("Restore {}", leaf(t.mount.container()))
                }
                (Some(crate::archive_parts::BackupAction::Discard), _) => {
                    format!("Delete backup parts of {}", leaf(t.mount.container()))
                }
                (None, None) => format!("Save {}", leaf(t.mount.container())),
                (None, Some(to)) => {
                    format!("Save {} as {}", leaf(t.mount.container()), leaf(to))
                }
            },
        }
    }

    fn lane_uri(&self) -> Option<VfsUri> {
        match self {
            Self::Copy { dest, .. }
            | Self::Move { dest, .. }
            | Self::Duplicate { dest, .. }
            | Self::Add { dest, .. } => Some(dest.clone()),
            Self::Trash { sources }
            | Self::DeletePermanent { sources }
            | Self::Chmod { sources, .. }
            | Self::Chown { sources, .. } => sources.first().cloned(),
            Self::Mkdir { parent, .. } | Self::NewFile { parent, .. } => Some(parent.clone()),
            Self::Rename { uri, .. } => Some(uri.clone()),
            Self::Undo(record) => undo_uris(record).into_iter().next(),
            Self::OpenRemote { uri, .. } => Some(uri.clone()),
            Self::HandOver(order) => order.lane_uri(),
            Self::WriteBytes { dest, .. } => Some(dest.clone()),
            Self::Extract { root, .. } => Some(root.clone()),
            Self::Compress { target, .. } => Some(target.clone()),
            Self::Join { first, target } => Some(target.clone().unwrap_or_else(|| first.clone())),
            Self::ArchiveSave(t) => t.dest_dir(),
        }
    }

    pub(crate) fn uris(&self) -> Vec<VfsUri> {
        match self {
            Self::Copy { sources, dest, .. }
            | Self::Move { sources, dest, .. }
            | Self::Duplicate { sources, dest, .. }
            | Self::Add { sources, dest, .. } => {
                let mut all = sources.clone();
                all.push(dest.clone());
                all
            }
            Self::Trash { sources }
            | Self::DeletePermanent { sources }
            | Self::Chmod { sources, .. }
            | Self::Chown { sources, .. } => sources.clone(),
            Self::Mkdir { parent, .. } | Self::NewFile { parent, .. } => vec![parent.clone()],
            Self::Rename { uri, .. } => vec![uri.clone()],
            Self::Undo(record) => undo_uris(record),
            Self::OpenRemote { uri, .. } => vec![uri.clone()],
            Self::HandOver(order) => order.uris(),
            Self::WriteBytes { dest, .. } => vec![dest.clone()],
            Self::Extract { root, dest_dir, .. } => vec![root.clone(), dest_dir.clone()],
            Self::Compress {
                sources, target, ..
            } => {
                let mut all = sources.clone();
                if let Some(dir) = target.parent() {
                    all.push(dir);
                }
                all
            }
            Self::Join { first, target } => {
                let mut all = vec![first.clone()];
                all.extend(target.clone());
                all
            }
            Self::ArchiveSave(t) => {
                let mut all = vec![t.root()];
                all.extend(t.dest_dir());
                all
            }
        }
    }

    /// Directories whose listing changes when this job completes.
    pub fn touched_dirs(&self) -> Vec<VfsUri> {
        let mut dirs: Vec<VfsUri> = Vec::new();
        let mut add = |uri: Option<VfsUri>| {
            if let Some(uri) = uri
                && !dirs.contains(&uri)
            {
                dirs.push(uri);
            }
        };
        match self {
            Self::Copy { dest, .. } | Self::Duplicate { dest, .. } | Self::Add { dest, .. } => {
                add(Some(dest.clone()))
            }
            Self::Move { sources, dest, .. } => {
                add(Some(dest.clone()));
                sources.iter().for_each(|s| add(s.parent()));
            }
            Self::Trash { sources }
            | Self::DeletePermanent { sources }
            | Self::Chmod { sources, .. }
            | Self::Chown { sources, .. } => {
                sources.iter().for_each(|s| add(s.parent()));
            }
            Self::Mkdir { parent, .. } | Self::NewFile { parent, .. } => add(Some(parent.clone())),
            Self::Rename { uri, .. } => add(uri.parent()),
            Self::OpenRemote { .. } | Self::HandOver(_) => {}
            Self::WriteBytes { dest, .. } => add(dest.parent()),
            Self::Extract { dest_dir, .. } => add(Some(dest_dir.clone())),
            Self::Compress { target, .. } => add(target.parent()),
            Self::Join { first, target } => add(target.as_ref().unwrap_or(first).parent()),
            Self::ArchiveSave(t) => add(t.dest_dir()),
            Self::Undo(record) => {
                undo_uris(record).iter().for_each(|u| add(u.parent()));
                if let UndoRecord::Moved { merged, .. } = record {
                    let folders = merged.dirs.iter().flat_map(|d| [&d.from, &d.to]);
                    dirs.extend(folders.cloned());
                }
            }
        }
        dirs
    }
}

fn undo_uris(record: &UndoRecord) -> Vec<VfsUri> {
    match record {
        UndoRecord::Trashed { originals } => originals.clone(),
        UndoRecord::Moved { pairs, merged } => pairs
            .iter()
            .cloned()
            .chain(merged.roots())
            .flat_map(|(a, b)| [a, b])
            .collect(),
        UndoRecord::Renamed { from, to } => vec![from.clone(), to.clone()],
        UndoRecord::Created { uris } => uris.clone(),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpState {
    Running,
    /// Everything else is done; files that exist already need an answer. Holds no worker.
    Waiting,
    Finished,
    Cancelled,
    Failed(String),
}

impl OpState {
    pub fn is_running(&self) -> bool {
        matches!(self, Self::Running)
    }

    /// Over: it neither runs nor waits for answers.
    pub fn is_finished(&self) -> bool {
        !matches!(self, Self::Running | Self::Waiting)
    }
}

/// What a finished job did, with per-item errors for the Activity panel.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OpSummary {
    pub done: u64,
    pub skipped: u64,
    pub failed_count: usize,
    /// `(item, error)`, capped at [`MAX_FAILURES`].
    pub failed: Vec<(String, String)>,
    /// `(item, reason)` for items deliberately not written (special files, unusable
    /// names), capped at [`MAX_FAILURES`].
    pub left_out: Vec<(String, String)>,
}

impl From<&OpReport> for OpSummary {
    fn from(report: &OpReport) -> Self {
        Self {
            done: report.done,
            skipped: report.skipped,
            failed_count: report.failed.len(),
            failed: report
                .failed
                .iter()
                .take(MAX_FAILURES)
                .map(|(uri, err)| (uri.to_string(), err.to_string()))
                .collect(),
            left_out: report
                .left_out
                .iter()
                .take(MAX_FAILURES)
                .map(|(uri, why)| (crate::item_cmds::display_path(uri), why.clone()))
                .collect(),
        }
    }
}

#[derive(Debug, Default)]
struct Shared {
    progress: Progress,
    conflict: Option<Conflict>,
    question: Option<String>,
    report: Option<OpReport>,
    /// Console lines for the items handled since the last poll.
    items: Vec<String>,
    /// Lines that did not fit in `items` before a poll took them.
    items_dropped: u64,
    /// What happened to the items so far, for the entry's summary.
    tally: crate::console_feed::Tally,
}

/// Console lines buffered between two polls; a faster job counts the rest.
const MAX_PENDING_ITEM_LINES: usize = 20_000;

fn lock(shared: &Mutex<Shared>) -> std::sync::MutexGuard<'_, Shared> {
    shared.lock().unwrap_or_else(|p| p.into_inner())
}

/// Smoothed transfer rate of a running job, sampled from its byte progress.
#[derive(Debug, Clone, Default)]
pub struct SpeedMeter {
    last: Option<(Instant, u64)>,
    bytes_per_sec: Option<f64>,
}

impl SpeedMeter {
    const MIN_WINDOW: Duration = Duration::from_millis(500);
    const SMOOTHING: f64 = 0.3;

    /// Feed the bytes done so far at `now`; cheap enough to call every frame.
    pub fn sample(&mut self, now: Instant, done: u64) {
        let Some((at, was)) = self.last else {
            self.last = Some((now, done));
            return;
        };
        let dt = now.saturating_duration_since(at);
        if dt < Self::MIN_WINDOW {
            return;
        }
        let rate = done.saturating_sub(was) as f64 / dt.as_secs_f64();
        self.bytes_per_sec = Some(match self.bytes_per_sec {
            Some(old) => old + Self::SMOOTHING * (rate - old),
            None => rate,
        });
        self.last = Some((now, done));
    }

    /// Bytes per second, once a first window has elapsed.
    pub fn bytes_per_sec(&self) -> Option<f64> {
        self.bytes_per_sec
    }

    /// Seconds left for `remaining` bytes at the current rate.
    pub fn eta_secs(&self, remaining: u64) -> Option<u64> {
        let rate = self.bytes_per_sec.filter(|r| *r >= 1.0)?;
        Some((remaining as f64 / rate).ceil() as u64)
    }
}
/// One row of the jobs table.
#[derive(Debug)]
pub struct OpJob {
    pub id: JobId,
    pub label: String,
    pub state: OpState,
    pub progress: Progress,
    pub speed: SpeedMeter,
    /// Set while the worker is parked waiting for `job.resolve_conflict`.
    pub conflict: Option<Conflict>,
    /// A yes/no question the worker is parked on (`job.answer`), such as extracting an
    /// archive with a bomb-like ratio.
    pub question: Option<String>,
    pub summary: Option<OpSummary>,
    kind: Option<OpKind>,
    touched: Vec<VfsUri>,
    /// When the touched directories were last re-read while the job runs.
    last_refresh: Option<Instant>,
    /// Sources and destinations, including read-only sources, for safe device removal.
    uris: Vec<VfsUri>,
    /// What a trash or permanent delete removes; panes showing it move away when done.
    removes: Vec<VfsUri>,
    shared: Arc<Mutex<Shared>>,
    resolver: Sender<Decision>,
    /// Extract and Open jobs on an archive: run again once a missing password is given.
    retry: Option<OpRequest>,
    /// An archive save: the archive whose listings change when it finishes.
    request_root: Option<VfsUri>,
    /// The request of a copy, move or delete, kept so a failed run can be retried.
    rerun: Option<OpRequest>,
    /// Every item that failed in the finished run (not capped like the summary).
    failed_uris: Vec<VfsUri>,
    /// The job's entry in the Console, which grows with every item handled.
    console_id: Option<u64>,
    /// Items were logged one by one, so the finished report adds nothing.
    streamed: bool,
    /// The worker run this entry follows: the second pass gets an id of its own.
    pass: JobId,
    lane: crate::jobs::JobLane,
    /// Files set aside until the end, and the answers so far.
    open: Option<answers::Open>,
    /// The user chose to answer later: the question stays away until asked for.
    put_off: bool,
}

impl OpJob {
    /// A finished copy, move or delete that failed (wholly or for some items) can run again.
    pub fn can_retry(&self) -> bool {
        self.rerun.is_some()
            && match &self.state {
                OpState::Failed(_) => true,
                OpState::Finished => !self.failed_uris.is_empty(),
                _ => false,
            }
    }

    /// The request that redoes only what did not work: sources that failed or contain a
    /// failed item; a copy or move skips what already arrived.
    fn retry_request(&self) -> Option<OpRequest> {
        if !self.can_retry() {
            return None;
        }
        let failed = |source: &VfsUri| {
            self.failed_uris.is_empty()
                || self
                    .failed_uris
                    .iter()
                    .any(|f| f.is_same_or_descendant_of(source))
        };
        let pick = |sources: &[VfsUri]| -> Vec<VfsUri> {
            sources.iter().filter(|s| failed(s)).cloned().collect()
        };
        let (OpRequest::Copy { sources, .. }
        | OpRequest::Move { sources, .. }
        | OpRequest::Trash { sources }
        | OpRequest::DeletePermanent { sources }) = self.rerun.as_ref()?
        else {
            return None;
        };
        let sources = pick(sources);
        if sources.is_empty() {
            return None;
        }
        Some(match self.rerun.clone()? {
            OpRequest::Copy { dest, .. } => OpRequest::Copy {
                sources,
                dest,
                policy: ConflictPolicy::Skip,
            },
            OpRequest::Move { dest, .. } => OpRequest::Move {
                sources,
                dest,
                policy: ConflictPolicy::Skip,
            },
            OpRequest::Trash { .. } => OpRequest::Trash { sources },
            _ => OpRequest::DeletePermanent { sources },
        })
    }
}

impl OpJob {
    /// Sources and destinations of the job (for "is this archive in use").
    pub(crate) fn touched_uris(&self) -> impl Iterator<Item = VfsUri> + '_ {
        self.uris.iter().cloned()
    }
}

/// The jobs table (insertion order).
#[derive(Debug, Default)]
pub struct FileOps {
    jobs: Vec<OpJob>,
}

impl FileOps {
    pub(crate) fn uses_volume(&self, mount: &VfsUri) -> bool {
        self.jobs.iter().any(|job| {
            !job.state.is_finished()
                && job.uris.iter().any(|uri| {
                    mount.is_same_or_descendant_of(uri) || uri.is_same_or_descendant_of(mount)
                })
        })
    }
    pub fn jobs(&self) -> &[OpJob] {
        &self.jobs
    }

    pub fn get(&self, id: JobId) -> Option<&OpJob> {
        self.jobs.iter().find(|j| j.id == id)
    }

    fn get_mut(&mut self, id: JobId) -> Option<&mut OpJob> {
        self.jobs.iter_mut().find(|j| j.id == id)
    }

    pub fn running(&self) -> usize {
        self.jobs.iter().filter(|j| j.state.is_running()).count()
    }

    /// The first job waiting on a conflict decision, if any.
    pub fn pending_conflict(&self) -> Option<&OpJob> {
        self.jobs
            .iter()
            .find(|j| !j.state.is_finished() && j.conflict.is_some())
    }

    /// The first job whose conflict should be on screen: not one the user put off.
    pub fn conflict_to_show(&self) -> Option<&OpJob> {
        self.jobs
            .iter()
            .find(|j| !j.state.is_finished() && j.conflict.is_some() && !j.put_off)
    }

    /// The first job waiting on a yes/no question, if any.
    pub fn pending_question(&self) -> Option<&OpJob> {
        self.jobs
            .iter()
            .find(|j| j.state.is_running() && j.question.is_some())
    }

    /// Remove a finished job (dismissing its report). Running and waiting jobs stay.
    pub fn dismiss(&mut self, id: JobId) -> bool {
        let before = self.jobs.len();
        self.jobs.retain(|j| j.id != id || !j.state.is_finished());
        self.jobs.len() != before
    }

    fn trim(&mut self) {
        let mut finished = self.jobs.iter().filter(|j| j.state.is_finished()).count();
        while finished > MAX_FINISHED {
            let Some(pos) = self.jobs.iter().position(|j| j.state.is_finished()) else {
                break;
            };
            self.jobs.remove(pos);
            finished -= 1;
        }
    }
}

fn run(
    request: &OpRequest,
    backends: &VfsRegistry,
    ctx: &JobCtx,
    shared: &Mutex<Shared>,
    decisions: &Receiver<Decision>,
    retarget_links: bool,
    hold: &JobHold,
) -> Result<(), FmError> {
    let cancel = CancelFlag::from_shared(ctx.cancel_shared());
    if let OpRequest::OpenRemote { uri, name, size } = request {
        let vfs = backends.require(uri)?;
        let mut last_sent: Option<Instant> = None;
        let path = crate::open_cmds::download_to_temp(
            vfs.as_ref(),
            uri,
            name,
            *size,
            &|| ctx.is_cancelled(),
            &mut |done, total| {
                {
                    let mut guard = lock(shared);
                    guard.progress.bytes = fm_ops::TransferProgress { done, total };
                    guard.progress.current = name.clone();
                }
                if last_sent.is_none_or(|t| t.elapsed() >= PROGRESS_EVERY) {
                    last_sent = Some(Instant::now());
                    ctx.report(done, total);
                }
            },
        )?;
        return crate::open_cmds::launch_default(&path);
    }
    if let OpRequest::HandOver(order) = request {
        let mut last_sent: Option<Instant> = None;
        let mut on_progress = |p: Progress| {
            let (done, total) = (p.bytes.done, p.bytes.total);
            lock(shared).progress = p;
            if last_sent.is_none_or(|t| t.elapsed() >= PROGRESS_EVERY) {
                last_sent = Some(Instant::now());
                ctx.report(done, total);
            }
        };
        let report = order.run(backends, &|| ctx.is_cancelled(), &mut on_progress)?;
        return finish_report(report, shared);
    }
    if let OpRequest::Compress {
        sources,
        target,
        options,
        split,
    } = request
    {
        let mut last_sent: Option<Instant> = None;
        let mut on_progress = |p: &Progress| {
            lock(shared).progress = p.clone();
            if last_sent.is_none_or(|t| t.elapsed() >= PROGRESS_EVERY) {
                last_sent = Some(Instant::now());
                ctx.report(p.bytes.done, p.bytes.total);
            }
        };
        let cancelled = || ctx.is_cancelled();
        let report = crate::archive_ops::compress(
            backends,
            sources,
            target,
            options,
            *split,
            &cancelled,
            &mut on_progress,
        )?;
        lock(shared).report = Some(report);
        return Ok(());
    }
    if let OpRequest::ArchiveSave(target) = request {
        let mut last_sent: Option<Instant> = None;
        let mut on_progress = |p: &Progress| {
            lock(shared).progress = p.clone();
            if last_sent.is_none_or(|t| t.elapsed() >= PROGRESS_EVERY) {
                last_sent = Some(Instant::now());
                ctx.report(p.bytes.done, p.bytes.total);
            }
        };
        let cancelled = || ctx.is_cancelled();
        let report = crate::archive_ops::save(backends, target, &cancelled, &mut on_progress)?;
        lock(shared).report = Some(report);
        return Ok(());
    }
    let mut last_sent: Option<Instant> = None;
    let mut on_progress = |p: &Progress| {
        lock(shared).progress = p.clone();
        let finished = p.items.total > 0 && p.items.done >= p.items.total;
        let due = last_sent.is_none_or(|t| t.elapsed() >= PROGRESS_EVERY);
        if finished || due {
            last_sent = Some(Instant::now());
            ctx.report(p.items.done, p.items.total);
        }
    };
    let park_cancel = cancel.clone();
    // Wait for the UI's answer; a cancel or a dropped job table answers Cancel.
    let answer = || loop {
        if park_cancel.is_cancelled() {
            break Decision {
                choice: Choice::Cancel,
                apply_to_all: false,
            };
        }
        match decisions.recv_timeout(PARK_TICK) {
            Ok(decision) => break decision,
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                break Decision {
                    choice: Choice::Cancel,
                    apply_to_all: false,
                };
            }
        }
    };
    // Its servers are free for background scans meanwhile.
    let park = || hold.aside(answer);
    let mut on_conflict = |conflict: &Conflict| {
        lock(shared).conflict = Some(conflict.clone());
        ctx.notify_conflict();
        let decision = park();
        lock(shared).conflict = None;
        decision
    };
    let mut ask = |question: &str| {
        lock(shared).question = Some(question.to_string());
        ctx.notify_conflict();
        let decision = park();
        lock(shared).question = None;
        decision.choice == Choice::Overwrite
    };
    let policy = match request {
        OpRequest::Copy { policy, .. }
        | OpRequest::Move { policy, .. }
        | OpRequest::Duplicate { policy, .. }
        | OpRequest::Add { policy, .. } => *policy,
        _ => ConflictPolicy::Ask,
    };
    let moving = matches!(request, OpRequest::Move { .. });
    let mut on_item = |event: &fm_ops::ItemEvent<'_>| {
        let line = crate::console_feed::item_line(event, moving);
        let mut guard = lock(shared);
        guard.tally.note(event, moving);
        if guard.items.len() < MAX_PENDING_ITEM_LINES {
            guard.items.push(line);
        } else {
            guard.items_dropped += 1;
        }
    };
    let mut octx = OpCtx::new(policy, &mut on_progress, &mut on_conflict)
        .with_cancel(cancel)
        .with_retarget_links(retarget_links)
        .with_set_aside(answers::asks_at_end(request))
        .with_item_log(&mut on_item);

    let report = match request {
        OpRequest::Copy { sources, dest, .. } => fm_ops::copy(backends, sources, dest, &mut octx)?,
        OpRequest::Duplicate { sources, dest, .. } => {
            fm_ops::duplicate(backends, sources, dest, &mut octx)?
        }
        OpRequest::Add {
            sources,
            dest,
            save,
            ..
        } => {
            // `save` is only set when nothing was staged before: the archive is then
            // saved when every item was staged, and left as it was when the job is
            // cancelled or fails.
            let discard = || {
                if let Some(fs) = save.as_ref().and_then(|t| t.mount.opened()) {
                    fs.discard();
                }
            };
            let report = match fm_ops::copy(backends, sources, dest, &mut octx) {
                Ok(report) => report,
                Err(e) => {
                    discard();
                    return Err(e);
                }
            };
            if report.cancelled {
                discard();
            }
            if let Some(target) = save
                && !report.cancelled
                && report.failed.is_empty()
                && report.done > 0
            {
                let mut last_sent: Option<Instant> = None;
                let mut save_progress = |p: &Progress| {
                    lock(shared).progress = p.clone();
                    if last_sent.is_none_or(|t| t.elapsed() >= PROGRESS_EVERY) {
                        last_sent = Some(Instant::now());
                        ctx.report(p.bytes.done, p.bytes.total);
                    }
                };
                let cancelled = || ctx.is_cancelled();
                if let Err(e) =
                    crate::archive_ops::save(backends, target, &cancelled, &mut save_progress)
                {
                    discard();
                    lock(shared).report = Some(report);
                    return Err(e);
                }
            }
            report
        }
        OpRequest::Join { first, target } => {
            let mut last_sent: Option<Instant> = None;
            let mut join_progress = |p: &Progress| {
                lock(shared).progress = p.clone();
                if last_sent.is_none_or(|t| t.elapsed() >= PROGRESS_EVERY) {
                    last_sent = Some(Instant::now());
                    ctx.report(p.bytes.done, p.bytes.total);
                }
            };
            let cancelled = || ctx.is_cancelled();
            crate::archive_ops::join(
                backends,
                first,
                target.as_ref(),
                &mut ask,
                &cancelled,
                &mut join_progress,
            )?
        }
        OpRequest::Move { sources, dest, .. } => fm_ops::move_(backends, sources, dest, &mut octx)?,
        OpRequest::Trash { sources } => fm_ops::trash_items(sources, &mut octx),
        OpRequest::DeletePermanent { sources } => {
            fm_ops::delete_permanent(backends, sources, &mut octx)?
        }
        OpRequest::Mkdir { parent, name } => {
            let created = fm_ops::mkdir(backends, parent, name)?;
            OpReport {
                done: 1,
                created: vec![created],
                ..OpReport::default()
            }
        }
        OpRequest::NewFile { parent, name } => {
            let created = fm_ops::create_file(backends, parent, name)?;
            OpReport {
                done: 1,
                created: vec![created],
                ..OpReport::default()
            }
        }
        OpRequest::Rename { uri, name } => {
            let to = fm_ops::rename(backends, uri, name)?;
            OpReport {
                done: 1,
                moved: vec![(uri.clone(), to)],
                ..OpReport::default()
            }
        }
        OpRequest::Undo(record) => fm_ops::undo::apply(backends, record, &mut octx)?,
        OpRequest::Chmod {
            sources,
            mode,
            recursive,
            elevate,
        } => {
            if *elevate {
                elevated(sources, Elevation::Chmod(*mode))
            } else {
                fm_ops::set_permissions(backends, sources, *mode, *recursive, &mut octx)
            }
        }
        OpRequest::Chown {
            sources,
            change,
            recursive,
            elevate,
        } => {
            if *elevate {
                let (uid, gid) = change.ids()?;
                elevated(sources, Elevation::Chown(uid, gid, *recursive))
            } else {
                fm_ops::set_owner(backends, sources, change, *recursive, &mut octx)
            }
        }
        OpRequest::WriteBytes { dest, bytes, mode } => {
            let (target, replace) = match mode {
                WriteMode::Ask => (dest.clone(), false),
                WriteMode::Numbered => (fm_ops::free_name(backends, dest)?, false),
                WriteMode::Replace { original } => {
                    fm_ops::verify_unchanged(backends, dest, &original.0)?;
                    (dest.clone(), true)
                }
            };
            let report = fm_ops::write_bytes(backends, &target, &bytes.0, replace, &mut octx);
            if let Some((_, e)) = report.failed.first() {
                // A single write: its failure is the job's failure.
                let message = e.to_string();
                lock(shared).report = Some(report);
                return Err(FmError::backend("save", message));
            }
            report
        }
        OpRequest::Extract {
            root,
            container,
            dest_dir,
            name,
        } => crate::archive_ops::extract(
            backends, root, container, dest_dir, name, &mut octx, &mut ask,
        )?,
        OpRequest::OpenRemote { .. }
        | OpRequest::HandOver(_)
        | OpRequest::Compress { .. }
        | OpRequest::ArchiveSave(_) => {
            return Ok(());
        }
    };
    finish_report(report, shared)
}

/// Hand `report` to the UI side; the result says how the worker run ended.
fn finish_report(report: OpReport, shared: &Mutex<Shared>) -> Result<(), FmError> {
    let cancelled = report.cancelled;
    // A full destination stopped the job: say so as the job's own failure.
    let full = report.failed.iter().find_map(|(item, e)| match e {
        FmError::NoSpace(place) => Some(place.clone()),
        e if e.is_no_space() => Some(item.to_string()),
        _ => None,
    });
    lock(shared).report = Some(report);
    if cancelled {
        Err(FmError::Cancelled)
    } else if let Some(place) = full {
        Err(FmError::NoSpace(place))
    } else {
        Ok(())
    }
}

/// What an elevated job changes (read only where elevation exists: Linux/macOS).
#[derive(Clone, Copy)]
#[cfg_attr(not(unix), allow(dead_code))]
enum Elevation {
    Chmod(u32),
    Chown(Option<u32>, Option<u32>, bool),
}

/// Apply `what` to local `sources` with administrator rights, one item at a time (the
/// system asks for the password each time it needs it). A dismissed dialog cancels the rest.
fn elevated(sources: &[VfsUri], what: Elevation) -> OpReport {
    let mut report = OpReport::default();
    for uri in sources {
        match elevate_one(uri, what) {
            Ok(()) => report.done += 1,
            Err(FmError::Cancelled) => {
                report.cancelled = true;
                break;
            }
            Err(e) => report.failed.push((uri.clone(), e)),
        }
    }
    report
}

#[cfg(unix)]
fn elevate_one(uri: &VfsUri, what: Elevation) -> Result<(), FmError> {
    use fm_fs_local::elevate::{Elevated, run};
    if uri.scheme() != fm_vfs::Scheme::File {
        return Err(FmError::Unsupported(
            "administrator rights apply to items on this computer only",
        ));
    }
    let path = std::path::PathBuf::from(uri.path_str());
    let op = match what {
        Elevation::Chmod(mode) => Elevated::Chmod { mode },
        Elevation::Chown(uid, gid, recursive) => Elevated::Chown {
            uid,
            gid,
            recursive,
        },
    };
    run(op, &path)
}

#[cfg(not(unix))]
fn elevate_one(_: &VfsUri, _: Elevation) -> Result<(), FmError> {
    Err(FmError::Unsupported(
        "on Windows, run the app as administrator instead",
    ))
}

impl OpRequest {
    /// The archive location an Extract or Open job reads from.
    fn archive_uri(&self) -> Option<VfsUri> {
        match self {
            Self::Extract { root, .. } => Some(root.clone()),
            Self::ArchiveSave(t) => Some(t.root()),
            Self::Add { dest, .. } => dest.archive_handle().map(|_| dest.root()),
            Self::OpenRemote { uri, .. } => uri.archive_handle().map(|_| uri.root()),
            _ => None,
        }
    }
}

impl Session {
    /// Validate and enqueue a mutating job. Returns immediately; the work runs on the
    /// lane of the destination (or source) and reports through [`Session::poll`].
    pub fn submit_op(&mut self, request: OpRequest) -> Result<JobId, FmError> {
        let uris = request.uris();
        if uris.iter().any(|uri| self.volumes.blocks(uri)) {
            return Err(FmError::backend(
                "devices",
                "This volume is disconnected or being removed. Reconnect it or wait for removal to finish.",
            ));
        }
        if uris.len() > MAX_SOURCES + 1 {
            return Err(FmError::InvalidParams(format!(
                "too many items (limit {MAX_SOURCES})"
            )));
        }
        if let OpRequest::Move { sources, .. } = &request
            && let Some(why) = sources.iter().find_map(|u| self.archives.move_blocked(u))
        {
            return Err(FmError::backend(
                "archive",
                format!("Cannot move out of this archive: {why}. Copy the items instead."),
            ));
        }
        let lane_uri = request
            .lane_uri()
            .ok_or_else(|| FmError::InvalidParams("nothing to do".to_string()))?;
        let lane = bulk_lane_for(lane_uri.scheme());
        for uri in &uris {
            self.backends.require(uri)?;
        }
        let backends = self.backends.clone();
        let shared = Arc::new(Mutex::new(Shared::default()));
        let (resolver, decisions) = unbounded::<Decision>();
        let label = request.label();
        let kind = request.kind();
        let touched = request.touched_dirs();
        let removes = match &request {
            OpRequest::Trash { sources } | OpRequest::DeletePermanent { sources } => {
                sources.clone()
            }
            _ => Vec::new(),
        };
        let retry = match &request {
            OpRequest::Extract { .. } | OpRequest::ArchiveSave(_) | OpRequest::Add { .. } => {
                Some(request.clone())
            }
            OpRequest::OpenRemote { uri, .. } if uri.archive_handle().is_some() => {
                Some(request.clone())
            }
            _ => None,
        };
        let rerun = matches!(
            request,
            OpRequest::Copy { .. }
                | OpRequest::Move { .. }
                | OpRequest::Trash { .. }
                | OpRequest::DeletePermanent { .. }
        )
        .then(|| request.clone());
        let request_root = match &request {
            OpRequest::ArchiveSave(t) => Some(t.root()),
            OpRequest::Add { save: Some(t), .. } => Some(t.root()),
            _ => None,
        };
        let worker_shared = shared.clone();
        let retarget_links = self.prefs.retarget_links;
        let request_for_log = request.clone();
        let playing = self.release_for(&request);
        let traffic = self.contents.summaries.traffic().clone();
        let id = self.jobs.submit(lane, move |ctx| {
            let hold = traffic.job(&request.uris());
            crate::media_release::wait_released(&playing, &|| ctx.is_cancelled());
            run(
                &request,
                &backends,
                ctx,
                &worker_shared,
                &decisions,
                retarget_links,
                &hold,
            )
        });
        let dest = match &request_for_log {
            OpRequest::Copy { dest, .. }
            | OpRequest::Move { dest, .. }
            | OpRequest::Duplicate { dest, .. }
            | OpRequest::Add { dest, .. } => Some(dest.clone()),
            _ => None,
        };
        let console_id = crate::console_feed::log_op_started(
            &mut self.console,
            crate::console_feed::job_source(&uris),
            &label,
            &uris,
            dest.as_ref(),
        );
        self.fileops.jobs.push(OpJob {
            id,
            label,
            state: OpState::Running,
            progress: Progress::default(),
            speed: SpeedMeter::default(),
            conflict: None,
            question: None,
            summary: None,
            kind,
            touched,
            last_refresh: None,
            uris,
            removes,
            shared,
            resolver,
            retry,
            request_root,
            rerun,
            failed_uris: Vec::new(),
            console_id,
            streamed: false,
            pass: id,
            lane,
            open: None,
            put_off: false,
        });
        Ok(id)
    }

    /// Run a failed copy, move or delete again for the items that failed, and drop the
    /// old entry from the Activity panel.
    pub fn retry_op(&mut self, id: JobId) -> Result<JobId, FmError> {
        let request = self
            .fileops
            .get(id)
            .ok_or_else(|| FmError::NotFound(format!("job {id}")))?
            .retry_request()
            .ok_or_else(|| FmError::InvalidParams(format!("job {id} cannot be retried")))?;
        let new = self.submit_op(request)?;
        self.fileops.dismiss(id);
        Ok(new)
    }

    /// Request cooperative cancellation of a file job (also frees a parked worker).
    pub fn cancel_op(&mut self, id: JobId) -> Result<(), FmError> {
        let job = self
            .fileops
            .get(id)
            .ok_or_else(|| FmError::NotFound(format!("job {id}")))?;
        if job.state == OpState::Waiting {
            self.leave_files_alone(id, true);
        } else {
            self.jobs.cancel(job.pass);
        }
        Ok(())
    }

    /// Answer the conflict a job is waiting on.
    pub fn resolve_conflict(&mut self, id: JobId, decision: Decision) -> Result<(), FmError> {
        let job = self
            .fileops
            .get_mut(id)
            .ok_or_else(|| FmError::NotFound(format!("job {id}")))?;
        if job.state == OpState::Waiting && job.conflict.is_some() {
            self.answer_set_aside(id, decision);
            return Ok(());
        }
        if !job.state.is_running() || job.conflict.is_none() {
            return Err(FmError::InvalidParams(format!(
                "job {id} is not waiting for a decision"
            )));
        }
        job.resolver
            .send(decision)
            .map_err(|_| FmError::Cancelled)?;
        let existing = job.conflict.take().map(|c| c.existing.uri);
        if let Some(existing) = existing {
            crate::console_feed::log_conflict_answer(
                &mut self.console,
                job.console_id,
                &existing,
                decision,
                false,
            );
        }
        Ok(())
    }

    /// Answer the yes/no question a parked job is waiting on (`go` continues).
    pub fn answer_question(&mut self, id: JobId, go: bool) -> Result<(), FmError> {
        let job = self
            .fileops
            .get_mut(id)
            .ok_or_else(|| FmError::NotFound(format!("job {id}")))?;
        if !job.state.is_running() || job.question.is_none() {
            return Err(FmError::InvalidParams(format!(
                "job {id} is not waiting for an answer"
            )));
        }
        let choice = if go {
            Choice::Overwrite
        } else {
            Choice::Cancel
        };
        job.resolver
            .send(Decision {
                choice,
                apply_to_all: false,
            })
            .map_err(|_| FmError::Cancelled)?;
        job.question = None;
        Ok(())
    }

    /// Copy the latest worker-side progress and conflicts into the job table.
    /// Returns `true` when anything observable changed.
    pub(crate) fn sync_ops(&mut self) -> bool {
        let mut changed = false;
        for job in self
            .fileops
            .jobs
            .iter_mut()
            .filter(|j| j.state.is_running())
        {
            let mut guard = lock(&job.shared);
            let lines = std::mem::take(&mut guard.items);
            let dropped = std::mem::take(&mut guard.items_dropped);
            if let Some(id) = job.console_id
                && (!lines.is_empty() || dropped > 0)
            {
                job.streamed = true;
                self.console.append_detail(id, &lines);
                if dropped > 0 {
                    self.console
                        .append_detail(id, &[format!("… {dropped} more items not listed")]);
                }
            }
            job.speed.sample(Instant::now(), guard.progress.bytes.done);
            if guard.progress != job.progress {
                job.progress = guard.progress.clone();
                changed = true;
            }
            if guard.conflict != job.conflict {
                job.conflict = guard.conflict.clone();
                changed = true;
                if let Some(conflict) = &job.conflict {
                    crate::console_feed::log_conflict_asked(
                        &mut self.console,
                        job.console_id,
                        &conflict.existing.uri,
                        false,
                    );
                }
            }
            if guard.question != job.question {
                job.question = guard.question.clone();
                changed = true;
            }
        }
        changed |= self.refresh_while_running();
        changed
    }

    /// Re-read the directories a running job writes into (and any pane inside them) about
    /// once a second, so new items show up while the job runs rather than only at its end.
    fn refresh_while_running(&mut self) -> bool {
        const EVERY: Duration = Duration::from_secs(1);
        let now = Instant::now();
        let mut roots: Vec<VfsUri> = Vec::new();
        for job in self
            .fileops
            .jobs
            .iter_mut()
            .filter(|j| j.state.is_running())
        {
            if job
                .last_refresh
                .is_some_and(|at| now.duration_since(at) < EVERY)
            {
                continue;
            }
            job.last_refresh = Some(now);
            roots.extend(job.touched.iter().cloned());
        }
        if roots.is_empty() {
            return false;
        }
        let mut dirs = roots.clone();
        dirs.extend(
            self.layout
                .states
                .values()
                .map(|state| state.location.clone())
                .filter(|loc| roots.iter().any(|root| loc.is_same_or_descendant_of(root))),
        );
        dirs.dedup();
        for dir in dirs {
            if matches!(self.dirs.state(&dir), DirState::Ready { .. }) {
                self.poll_location(dir);
            }
        }
        false
    }

    /// Handle a terminal event of a file job: record the summary and the undo entry,
    /// then invalidate the touched directories so their panes re-read once.
    /// Returns `false` when `ev` does not belong to a file job.
    pub(crate) fn finish_op(&mut self, ev: &JobEvent) -> bool {
        let Some(job) = self.fileops.jobs.iter_mut().find(|j| j.pass == ev.job_id()) else {
            return false;
        };
        let id = job.id;
        let state = match ev {
            JobEvent::Done(_) => OpState::Finished,
            JobEvent::Cancelled(_) => OpState::Cancelled,
            JobEvent::Failed { message, .. } => OpState::Failed(message.clone()),
            _ => return true,
        };
        let (report, progress, lines, dropped, tally) = {
            let mut guard = lock(&job.shared);
            (
                guard.report.take(),
                guard.progress.clone(),
                std::mem::take(&mut guard.items),
                std::mem::take(&mut guard.items_dropped),
                guard.tally.clone(),
            )
        };
        if let Some(id) = job.console_id
            && (!lines.is_empty() || dropped > 0)
        {
            job.streamed = true;
            self.console.append_detail(id, &lines);
            if dropped > 0 {
                self.console
                    .append_detail(id, &[format!("… {dropped} more items not listed")]);
            }
        }
        job.progress = progress;
        let (report, waits) = job.take_pass(report, &state);
        if waits {
            self.wait_for_answers(id);
            return true;
        }
        self.settle(id, state, report, &tally);
        true
    }

    /// A job is over: record the outcome and the undo entry, and re-read what it touched.
    fn settle(
        &mut self,
        id: JobId,
        state: OpState,
        report: Option<OpReport>,
        tally: &crate::console_feed::Tally,
    ) {
        let Some(job) = self.fileops.get_mut(id) else {
            return;
        };
        job.state = state;
        job.conflict = None;
        job.question = None;
        job.summary = report.as_ref().map(OpSummary::from);
        job.failed_uris = report
            .as_ref()
            .map(|r| r.failed.iter().map(|(uri, _)| uri.clone()).collect())
            .unwrap_or_default();
        // Stopped because the archive needs a password: ask, and run it again after.
        let ask = match (&job.state, job.retry.take()) {
            (OpState::Failed(message), Some(retry))
                if crate::archive_cmds::is_password_message(message) =>
            {
                retry.archive_uri().map(|uri| {
                    let wrong = message.starts_with("wrong password for ");
                    crate::archive_cmds::PasswordAsk::new(uri, wrong, retry)
                })
            }
            _ => None,
        };
        let pdf_outcome = (
            job.state.clone(),
            report
                .as_ref()
                .map(|r| r.created.clone())
                .unwrap_or_default(),
        );
        let archive_save_state = job.request_root.as_ref().map(|_| job.state.clone());
        // A failed or cancelled add drops what it staged: panes read the archive again.
        let saved = match (&job.state, &job.request_root) {
            (OpState::Finished | OpState::Failed(_) | OpState::Cancelled, Some(root)) => {
                Some(root.clone())
            }
            _ => None,
        };
        let kind = job.kind;
        crate::console_feed::log_op(
            &mut self.console,
            job.console_id,
            job.streamed.then_some(tally),
            crate::console_feed::job_source(&job.uris),
            &job.label,
            &job.state,
            report.as_ref(),
        );
        let touched = std::mem::take(&mut job.touched);
        let job_uris = job.uris.clone();
        // Only a delete that finished whole is known to have removed every source.
        let removed = if matches!(job.state, OpState::Finished) {
            std::mem::take(&mut job.removes)
        } else {
            Vec::new()
        };
        let moved = match (kind, report.as_ref()) {
            (Some(OpKind::Rename | OpKind::Move), Some(report)) => report.moved.clone(),
            _ => Vec::new(),
        };
        if let (Some(kind), Some(report)) = (kind, report.as_ref()) {
            self.undo.push_report(kind, report);
        }
        let lost = report.as_ref().map_or(0, |r| {
            let replaced = |(_, why): &&(VfsUri, String)| why == fm_ops::undo::REPLACED;
            r.left_out.iter().filter(replaced).count()
        });
        if lost > 0 {
            let what = match lost {
                1 => "1 file it had overwritten".to_string(),
                n => format!("{n} files it had overwritten"),
            };
            self.notice = Some(format!(
                "The move was undone, but {what} cannot be restored"
            ));
        }
        for dir in touched {
            self.dir_changed(&dir);
            if !matches!(self.dirs.state(&dir), DirState::Absent) {
                let _ = self.refresh_read(dir);
            }
        }
        self.leave_removed_folders(&removed);
        self.follow_moved_folders(&moved);
        crate::props_cmds::items_changed(self, &job_uris);
        self.pdf_save_finished(id, &pdf_outcome.0, &pdf_outcome.1);
        if ask.is_some() {
            self.archives.password_ask = ask;
        }
        if let Some(root) = saved {
            crate::archive_cmds::after_save(self, &root);
        }
        if let Some(state) = archive_save_state {
            self.close_save_finished(&state);
        }
        self.fileops.trim();
    }

    /// Files panes showing a folder that was just renamed or moved (or a folder inside
    /// it) follow it to its new path instead of showing "not found".
    fn follow_moved_folders(&mut self, moved: &[(VfsUri, VfsUri)]) {
        if moved.is_empty() {
            return;
        }
        let mut reads = Vec::new();
        for state in self.layout.states.values_mut() {
            if !state.kind.is_files() {
                continue;
            }
            let next = moved.iter().find_map(|(from, to)| {
                let rest = state.location.path_str().strip_prefix(from.path_str())?;
                (from.is_same_or_descendant_of(&state.location)
                    && (rest.is_empty() || rest.starts_with('/')))
                .then(|| to.with_path(&format!("{}{rest}", to.path_str())).ok())
                .flatten()
            });
            if let Some(next) = next {
                state.navigate(next.clone());
                reads.push(next);
            }
        }
        for uri in reads {
            if let Err(err) = self.ensure_read(uri.clone()) {
                self.dirs.set_failed(&uri, err.to_string());
            }
        }
    }

    /// Files panes showing a folder that was just deleted (or a folder inside it) move to
    /// the folder their tree now highlights, or else to the nearest surviving parent,
    /// instead of showing "not found".
    fn leave_removed_folders(&mut self, removed: &[VfsUri]) {
        if removed.is_empty() {
            return;
        }
        let gone = |uri: &VfsUri| removed.iter().any(|r| r == uri || r.is_ancestor_of(uri));
        let mut reads = Vec::new();
        for state in self.layout.states.values_mut() {
            if !state.kind.is_files() || !gone(&state.location) {
                continue;
            }
            let highlighted = state
                .tree
                .focused
                .clone()
                .filter(|f| !gone(f) && f.scheme() == state.location.scheme());
            let mut parent = state.location.parent();
            while let Some(p) = parent.as_ref().filter(|p| gone(p)) {
                parent = p.parent();
            }
            if let Some(next) = highlighted.or(parent) {
                state.navigate(next.clone());
                reads.push(next);
            }
        }
        for uri in reads {
            if let Err(err) = self.ensure_read(uri.clone()) {
                self.dirs.set_failed(&uri, err.to_string());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speed_meter_smooths_and_estimates_eta() {
        let t0 = Instant::now();
        let mut m = SpeedMeter::default();
        m.sample(t0, 0);
        assert_eq!(m.bytes_per_sec(), None);
        m.sample(t0 + Duration::from_millis(100), 999);
        assert_eq!(m.bytes_per_sec(), None, "window too short");
        m.sample(t0 + Duration::from_secs(1), 1_000_000);
        assert_eq!(m.bytes_per_sec().map(|r| r.round()), Some(1_000_000.0));
        assert_eq!(m.eta_secs(3_000_000), Some(3));
        // A stall pulls the rate down without jumping straight to zero.
        m.sample(t0 + Duration::from_secs(2), 1_000_000);
        let slowed = m.bytes_per_sec().unwrap_or_default();
        assert!(slowed > 0.0 && slowed < 1_000_000.0);
        // Progress going backwards (a new item) never underflows.
        m.sample(t0 + Duration::from_secs(3), 10);
    }
}
