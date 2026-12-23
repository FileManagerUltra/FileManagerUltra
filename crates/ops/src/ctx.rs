//! Execution context shared by every pipeline: cancellation, progress, conflict
//! decisions and the backend resolver. `ops` stays synchronous and runtime-free — the
//! engine's job worker supplies the callbacks (see design D1/D3).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::SystemTime;

use fm_vfs::{AttrReport, AttrSet, FmError, Vfs, VfsUri};

use crate::{ConflictPolicy, TransferProgress};

/// Maps a location to the backend that serves it. Closures work too.
pub trait Backends {
    fn vfs(&self, uri: &VfsUri) -> Result<Arc<dyn Vfs>, FmError>;
}

impl<F> Backends for F
where
    F: Fn(&VfsUri) -> Result<Arc<dyn Vfs>, FmError>,
{
    fn vfs(&self, uri: &VfsUri) -> Result<Arc<dyn Vfs>, FmError> {
        self(uri)
    }
}

/// One backend serving every uri (tests, single-backend sessions).
pub struct SingleBackend(pub Arc<dyn Vfs>);

impl Backends for SingleBackend {
    fn vfs(&self, _uri: &VfsUri) -> Result<Arc<dyn Vfs>, FmError> {
        Ok(self.0.clone())
    }
}

/// Snapshot of a running transfer, published after every buffer and every item.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Progress {
    pub bytes: TransferProgress,
    pub items: TransferProgress,
    /// Display name of the item being processed.
    pub current: String,
    /// Existing files set aside so far, to be asked about at the end.
    pub set_aside: u64,
}

/// One side of a conflict, shown in the dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConflictSide {
    pub uri: VfsUri,
    pub size: Option<u64>,
    pub modified: Option<SystemTime>,
}

/// A destination that already exists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conflict {
    pub incoming: ConflictSide,
    pub existing: ConflictSide,
    /// Asked again, because the existing file changed before the answer was carried out: how
    /// it was when the user was asked first.
    pub changed_from: Option<Box<ConflictSide>>,
}

/// The user's answer to a conflict.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    Overwrite,
    KeepBoth,
    Skip,
    Cancel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Decision {
    pub choice: Choice,
    /// Reuse this choice for every remaining conflict of the job.
    pub apply_to_all: bool,
}

/// One thing a job did to one item, reported live through [`OpCtx::with_item_log`] so the
/// Console can list every file as it is written (the report only keeps top-level items).
#[derive(Debug, Clone, Copy)]
pub enum ItemEvent<'a> {
    /// A file or link now exists at the destination.
    Copied(&'a VfsUri),
    FolderCreated(&'a VfsUri),
    /// An existing destination was overwritten.
    Replaced(&'a VfsUri),
    /// The existing destination stayed; the new item has this name.
    KeptBoth(&'a VfsUri),
    /// The destination exists and was left as it was.
    Skipped(&'a VfsUri),
    Moved(&'a VfsUri, &'a VfsUri),
    Trashed(&'a VfsUri),
    Deleted(&'a VfsUri),
    Failed(&'a VfsUri, &'a str),
    LeftOut(&'a VfsUri, &'a str),
    /// A free-form remark (a listing that was cut short).
    Note(&'a str),
}

/// What a job did. Item errors never abort the job; only cancel and a full destination
/// do.
#[derive(Debug, Default)]
pub struct OpReport {
    /// Items written (files and directories created or merged).
    pub done: u64,
    pub skipped: u64,
    pub failed: Vec<(VfsUri, FmError)>,
    pub cancelled: bool,
    /// Top-level destinations that now exist because of this job (undo input).
    pub created: Vec<VfsUri>,
    /// Top-level `(from, to)` pairs completed by a move (undo input).
    pub moved: Vec<(VfsUri, VfsUri)>,
    /// What a move put into folders, or over files, that existed already (undo input).
    pub merged: crate::undo::Merged,
    /// Originals now in the platform trash (undo input).
    pub trashed: Vec<VfsUri>,
    /// Destinations where a requested attribute could not be applied. The content is
    /// intact; only the groups listed in each report are missing.
    pub attr_incomplete: Vec<(VfsUri, AttrReport)>,
    /// Items deliberately not written, with the reason (special files, unusable names,
    /// hard links out of an archive); counted in `skipped`, listed up to
    /// [`crate::plan::MAX_LEFT_OUT`].
    pub left_out: Vec<(VfsUri, String)>,
    /// How each file that already existed at the destination was handled (by the user's
    /// answer or the job's policy): the destination written, or kept as it was for Skip.
    /// At most [`crate::plan::MAX_LEFT_OUT`] entries.
    pub resolved: Vec<(VfsUri, Choice)>,
    /// Existing files nothing was written for yet: the caller asks about them and then runs
    /// [`crate::transfer::run_answers`]. Only with [`OpCtx::set_aside`].
    pub aside: Option<Box<crate::Aside>>,
}

impl OpReport {
    /// Remember a conflict resolution for the job log (bounded).
    pub fn note_resolved(&mut self, uri: &VfsUri, choice: Choice) {
        if choice != Choice::Cancel && self.resolved.len() < crate::plan::MAX_LEFT_OUT {
            self.resolved.push((uri.clone(), choice));
        }
    }

    /// Add what a second pass did, so both passes read as one job.
    pub fn absorb(&mut self, later: OpReport) {
        self.done += later.done;
        self.skipped += later.skipped;
        self.failed.extend(later.failed);
        self.cancelled |= later.cancelled;
        self.created.extend(later.created);
        self.moved.extend(later.moved);
        self.merged.files.extend(later.merged.files);
        self.merged.dirs.extend(later.merged.dirs);
        self.trashed.extend(later.trashed);
        self.attr_incomplete.extend(later.attr_incomplete);
        self.left_out.extend(later.left_out);
        self.left_out.truncate(crate::plan::MAX_LEFT_OUT);
        self.resolved.extend(later.resolved);
        self.resolved.truncate(crate::plan::MAX_LEFT_OUT);
        self.aside = later.aside;
    }

    pub fn is_clean(&self) -> bool {
        self.failed.is_empty() && !self.cancelled
    }
}

/// Cooperative cancel flag shared with the engine.
#[derive(Debug, Clone, Default)]
pub struct CancelFlag(Arc<AtomicBool>);

impl CancelFlag {
    pub fn new() -> Self {
        Self::default()
    }

    /// Share an existing flag (the engine's job handle owns the other end).
    pub fn from_shared(flag: Arc<AtomicBool>) -> Self {
        Self(flag)
    }

    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

/// Callbacks and state for one job.
pub struct OpCtx<'a> {
    pub cancel: CancelFlag,
    pub policy: ConflictPolicy,
    pub on_progress: &'a mut dyn FnMut(&Progress),
    pub on_conflict: &'a mut dyn FnMut(&Conflict) -> Decision,
    /// Point copied absolute symlinks that lie inside the copied tree at the copy.
    pub retarget_links: bool,
    /// Attribute groups carried from source to destination once the content is in
    /// place (default: none, a plain copy).
    pub attrs: AttrSet,
    /// Live per-item events (none: not reported).
    pub on_item: Option<&'a mut dyn FnMut(&ItemEvent<'_>)>,
    /// Under [`ConflictPolicy::Ask`]: set existing files aside ([`OpReport::aside`]) and go
    /// on, instead of calling `on_conflict` for each.
    pub set_aside: bool,
}

impl<'a> OpCtx<'a> {
    /// Report every item as it is handled.
    pub fn with_item_log(mut self, on_item: &'a mut dyn FnMut(&ItemEvent<'_>)) -> Self {
        self.on_item = Some(on_item);
        self
    }

    /// Report one item event, when anyone listens.
    pub fn item(&mut self, event: ItemEvent<'_>) {
        if let Some(f) = self.on_item.as_mut() {
            f(&event);
        }
    }

    pub fn new(
        policy: ConflictPolicy,
        on_progress: &'a mut dyn FnMut(&Progress),
        on_conflict: &'a mut dyn FnMut(&Conflict) -> Decision,
    ) -> Self {
        Self {
            cancel: CancelFlag::new(),
            policy,
            on_progress,
            on_conflict,
            retarget_links: true,
            attrs: AttrSet::NONE,
            on_item: None,
            set_aside: false,
        }
    }

    /// Ask about existing files at the end; see [`Self::set_aside`].
    pub fn with_set_aside(mut self, set_aside: bool) -> Self {
        self.set_aside = set_aside;
        self
    }

    pub fn with_attrs(mut self, attrs: AttrSet) -> Self {
        self.attrs = attrs;
        self
    }

    pub fn with_retarget_links(mut self, retarget: bool) -> Self {
        self.retarget_links = retarget;
        self
    }

    pub fn with_cancel(mut self, cancel: CancelFlag) -> Self {
        self.cancel = cancel;
        self
    }
}
