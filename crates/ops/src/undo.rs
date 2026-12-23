//! Bounded undo stack of inverse records (design D7). Best-effort: a record whose
//! target changed fails with an actionable error and is dropped by the caller.

use std::collections::{HashSet, VecDeque};
use std::sync::Arc;

use fm_vfs::{AttrSet, Attrs, FmError, Vfs, VfsUri};

use crate::ConflictPolicy;
use crate::OpKind;
use crate::ctx::{Backends, ItemEvent, OpCtx, OpReport};
use crate::plan::MAX_LEFT_OUT;
use crate::trash::{restore_local, trash_local};

pub const UNDO_CAP: usize = 100;
/// Merged items kept over all records; the oldest records go first.
const MERGED_CAP: usize = 200_000;
/// Listed for a returned file that had overwritten another.
pub const REPLACED: &str = "the file that was here before was overwritten and cannot be restored";

/// What a move put into folders, or over files, that existed already. The rest of such a
/// folder is not the move's to take back.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Merged {
    /// Files whose original is gone.
    pub files: Vec<MergedFile>,
    /// Folders written into, parents first.
    pub dirs: Vec<MergedDir>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergedFile {
    pub from: VfsUri,
    pub to: VfsUri,
    /// It overwrote another file.
    pub replaced: bool,
    /// The original target of a symbolic link; the moved one may point elsewhere.
    pub link: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergedDir {
    pub from: VfsUri,
    pub to: VfsUri,
    /// The move created `to`.
    pub made: bool,
}

impl Merged {
    fn len(&self) -> usize {
        self.files.len() + self.dirs.len()
    }

    /// The top-level items, as `(from, to)`.
    pub fn roots(&self) -> Vec<(VfsUri, VfsUri)> {
        let dirs: HashSet<&VfsUri> = self.dirs.iter().map(|d| &d.from).collect();
        let inside = |uri: &VfsUri| uri.parent().is_some_and(|p| dirs.contains(&p));
        let folders = self.dirs.iter().map(|d| (&d.from, &d.to));
        let files = self.files.iter().map(|f| (&f.from, &f.to));
        folders
            .chain(files)
            .filter(|(from, _)| !inside(from))
            .map(|(from, to)| (from.clone(), to.clone()))
            .collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UndoRecord {
    /// Items put in the platform trash; undo restores them.
    Trashed { originals: Vec<VfsUri> },
    /// Items moved `from → to`; undo moves them back. `pairs` went to a free place and go
    /// back whole; of `merged` only what the move brought.
    Moved {
        pairs: Vec<(VfsUri, VfsUri)>,
        merged: Merged,
    },
    /// One item renamed `from → to`.
    Renamed { from: VfsUri, to: VfsUri },
    /// Items a copy or mkdir brought into existence; undo trashes them.
    Created { uris: Vec<VfsUri> },
}

#[derive(Debug, Default)]
pub struct UndoStack {
    records: VecDeque<UndoRecord>,
}

impl UndoStack {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.records.len()
    }

    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    pub fn push(&mut self, record: UndoRecord) {
        if self.records.len() >= UNDO_CAP {
            self.records.pop_front();
        }
        self.records.push_back(record);
        let merged = |r: &UndoRecord| match r {
            UndoRecord::Moved { merged, .. } => merged.len(),
            _ => 0,
        };
        let mut total: usize = self.records.iter().map(merged).sum();
        while total > MERGED_CAP && self.records.len() > 1 {
            total -= self.records.pop_front().as_ref().map_or(0, merged);
        }
    }

    pub fn pop(&mut self) -> Option<UndoRecord> {
        self.records.pop_back()
    }

    pub fn peek(&self) -> Option<&UndoRecord> {
        self.records.back()
    }

    /// Record the inverse of a finished job. Permanent deletes (no `trashed` items) and
    /// jobs that did nothing push nothing.
    pub fn push_report(&mut self, kind: OpKind, report: &OpReport) {
        match kind {
            OpKind::Copy | OpKind::Mkdir | OpKind::NewFile if !report.created.is_empty() => {
                self.push(UndoRecord::Created {
                    uris: report.created.clone(),
                });
            }
            OpKind::Move => {
                let merged = &report.merged;
                let within: HashSet<&VfsUri> = merged
                    .dirs
                    .iter()
                    .map(|d| &d.from)
                    .chain(merged.files.iter().map(|f| &f.from))
                    .collect();
                let (inside, pairs): (Vec<_>, Vec<_>) = report
                    .moved
                    .iter()
                    .cloned()
                    .partition(|(from, _)| within.contains(from));
                // A merge in which every file was skipped changed nothing.
                let changed = !inside.is_empty()
                    || !merged.files.is_empty()
                    || merged.dirs.iter().any(|d| d.made);
                if changed || !pairs.is_empty() {
                    let merged = if changed {
                        merged.clone()
                    } else {
                        Merged::default()
                    };
                    self.push(UndoRecord::Moved { pairs, merged });
                }
            }
            OpKind::Rename if !report.moved.is_empty() => {
                for (from, to) in &report.moved {
                    self.push(UndoRecord::Renamed {
                        from: from.clone(),
                        to: to.clone(),
                    });
                }
            }
            OpKind::Delete if !report.trashed.is_empty() => {
                self.push(UndoRecord::Trashed {
                    originals: report.trashed.clone(),
                });
            }
            _ => {}
        }
    }
}

fn require_present(backends: &dyn Backends, uri: &VfsUri) -> Result<(), FmError> {
    backends.vfs(uri)?.stat(uri).map(|_| ())
}

fn require_absent(backends: &dyn Backends, uri: &VfsUri) -> Result<(), FmError> {
    match backends.vfs(uri)?.stat(uri) {
        Ok(_) => Err(FmError::AlreadyExists(uri.to_string())),
        Err(FmError::NotFound(_)) => Ok(()),
        Err(e) => Err(e),
    }
}

fn move_back(
    backends: &dyn Backends,
    from: &VfsUri,
    to: &VfsUri,
    attrs: AttrSet,
) -> Result<(), FmError> {
    if backends.vfs(to)?.rename(to, from).is_ok() {
        return Ok(());
    }
    let parent = from
        .parent()
        .ok_or_else(|| FmError::InvalidParams("cannot undo a move into a root".into()))?;
    if to.file_name() != from.file_name() {
        return Err(FmError::Unsupported("undoing a renamed cross-device move"));
    }
    let mut progress = |_: &crate::ctx::Progress| {};
    let mut conflict = |_: &crate::ctx::Conflict| crate::ctx::Decision {
        choice: crate::ctx::Choice::Skip,
        apply_to_all: true,
    };
    let mut ctx = OpCtx::new(ConflictPolicy::Skip, &mut progress, &mut conflict).with_attrs(attrs);
    let report = crate::move_(backends, std::slice::from_ref(to), &parent, &mut ctx)?;
    if report.is_clean() && !report.moved.is_empty() {
        Ok(())
    } else {
        Err(FmError::backend("ops", format!("could not move {to} back")))
    }
}

fn check_merged(backends: &dyn Backends, merged: &Merged) -> Result<(), FmError> {
    for file in &merged.files {
        require_present(backends, &file.to)?;
        require_absent(backends, &file.from)?;
    }
    for dir in &merged.dirs {
        match backends.vfs(&dir.from)?.stat(&dir.from) {
            Ok(entry) if entry.is_dir() => {}
            Ok(_) => return Err(FmError::AlreadyExists(dir.from.to_string())),
            Err(FmError::NotFound(_)) => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

fn return_file(
    backends: &dyn Backends,
    file: &MergedFile,
    ctx: &mut OpCtx<'_>,
) -> Result<(), FmError> {
    if let Some(target) = &file.link {
        backends
            .vfs(&file.from)?
            .create_symlink(target, &file.from)?;
        return backends.vfs(&file.to)?.remove(&file.to);
    }
    let same_place =
        file.from.scheme() == file.to.scheme() && file.from.authority() == file.to.authority();
    if same_place && backends.vfs(&file.to)?.rename(&file.to, &file.from).is_ok() {
        return Ok(());
    }
    crate::transfer::move_file(backends, &file.to, &file.from, ctx)
}

/// Return what a merged move brought; everything else in those folders stays.
fn return_merged(
    backends: &dyn Backends,
    merged: &Merged,
    ctx: &mut OpCtx<'_>,
    report: &mut OpReport,
) {
    let mut remade: Vec<(&MergedDir, Attrs)> = Vec::new();
    for dir in &merged.dirs {
        let made = backends
            .vfs(&dir.from)
            .and_then(|v| match v.stat(&dir.from) {
                Ok(_) => Ok(false),
                Err(_) => v.create_dir(&dir.from).map(|()| true),
            });
        match made {
            Ok(true) if !ctx.attrs.is_empty() => {
                // Read now: taking the files out changes the folder's time.
                let attrs = backends.vfs(&dir.to).and_then(|v| v.stat_full(&dir.to));
                remade.extend(attrs.ok().map(|a| (dir, a)));
            }
            Ok(_) => {}
            Err(e) => report.failed.push((dir.from.clone(), e)),
        }
    }
    for file in &merged.files {
        if ctx.cancel.is_cancelled() {
            report.cancelled = true;
            return;
        }
        match return_file(backends, file, ctx) {
            Ok(()) => {
                report.done += 1;
                ctx.item(ItemEvent::Moved(&file.to, &file.from));
                if file.replaced {
                    ctx.item(ItemEvent::LeftOut(&file.to, REPLACED));
                    if report.left_out.len() < MAX_LEFT_OUT {
                        report
                            .left_out
                            .push((file.to.clone(), REPLACED.to_string()));
                    }
                }
            }
            Err(FmError::Cancelled) => {
                report.cancelled = true;
                return;
            }
            Err(e) => {
                ctx.item(ItemEvent::Failed(&file.to, &e.to_string()));
                report.failed.push((file.to.clone(), e));
            }
        }
    }
    // After their files, deepest first, or the times would change again.
    for (dir, attrs) in remade.into_iter().rev() {
        let set = |v: Arc<dyn Vfs>| v.set_attrs(&dir.from, &attrs, ctx.attrs);
        if let Ok(applied) = backends.vfs(&dir.from).and_then(set)
            && !applied.is_complete()
        {
            report.attr_incomplete.push((dir.from.clone(), applied));
        }
    }
    for dir in merged.dirs.iter().rev().filter(|d| d.made) {
        match backends.vfs(&dir.to).and_then(|v| v.remove(&dir.to)) {
            // Something was added to it since: it stays.
            Ok(()) | Err(FmError::NotEmpty(_) | FmError::NotFound(_)) => {}
            Err(e) => report.failed.push((dir.to.clone(), e)),
        }
    }
}

/// Replay one inverse record. Validates every target first so a stale record changes nothing.
/// The report lists what could not go back once it had started.
pub fn apply(
    backends: &dyn Backends,
    record: &UndoRecord,
    ctx: &mut OpCtx<'_>,
) -> Result<OpReport, FmError> {
    let mut report = OpReport::default();
    if let UndoRecord::Moved { pairs, merged } = record {
        for (from, to) in pairs {
            require_present(backends, to)?;
            require_absent(backends, from)?;
        }
        check_merged(backends, merged)?;
        for (from, to) in pairs {
            move_back(backends, from, to, ctx.attrs)?;
            report.done += 1;
        }
        // Never write over anything, nor ask: the way was free a moment ago.
        let (policy, set_aside) = (ctx.policy, ctx.set_aside);
        ctx.policy = ConflictPolicy::Skip;
        ctx.set_aside = false;
        return_merged(backends, merged, ctx, &mut report);
        ctx.policy = policy;
        ctx.set_aside = set_aside;
        return Ok(report);
    }
    replay(backends, record)?;
    report.done = 1;
    Ok(report)
}

fn replay(backends: &dyn Backends, record: &UndoRecord) -> Result<(), FmError> {
    match record {
        UndoRecord::Renamed { from, to } => {
            require_present(backends, to)?;
            require_absent(backends, from)?;
            backends.vfs(to)?.rename(to, from)
        }
        UndoRecord::Moved { .. } => Ok(()),
        UndoRecord::Created { uris } => {
            for uri in uris {
                require_present(backends, uri)?;
            }
            for uri in uris {
                trash_local(uri)?;
            }
            Ok(())
        }
        UndoRecord::Trashed { originals } => {
            for original in originals {
                restore_local(original)?;
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ctx::{Choice, Decision, Progress, SingleBackend};
    use fm_testkit::{FaultFs, MemFs};

    fn uri(s: &str) -> VfsUri {
        VfsUri::parse(s).expect("uri")
    }

    fn apply(b: &dyn Backends, record: &UndoRecord) -> Result<OpReport, FmError> {
        let mut progress = |_: &Progress| {};
        let mut conflict = |_: &crate::ctx::Conflict| Decision {
            choice: Choice::Overwrite,
            apply_to_all: true,
        };
        let mut ctx = OpCtx::new(ConflictPolicy::Ask, &mut progress, &mut conflict);
        super::apply(b, record, &mut ctx)
    }

    #[test]
    fn merged_files_bound_the_stack_but_the_newest_record_stays() {
        let moved = |n: usize| {
            let file = MergedFile {
                from: uri("/s/a"),
                to: uri("/d/a"),
                replaced: false,
                link: None,
            };
            UndoRecord::Moved {
                pairs: Vec::new(),
                merged: Merged {
                    files: vec![file; n],
                    dirs: Vec::new(),
                },
            }
        };
        let mut stack = UndoStack::new();
        stack.push(moved(MERGED_CAP / 2));
        stack.push(moved(MERGED_CAP / 2));
        assert_eq!(stack.len(), 2);
        stack.push(moved(1));
        assert_eq!(stack.len(), 2, "the oldest went");
        stack.push(moved(MERGED_CAP + 1));
        assert_eq!(stack.len(), 1);
    }

    #[test]
    fn stack_is_bounded_and_lifo() {
        let mut stack = UndoStack::new();
        for i in 0..(UNDO_CAP + 10) {
            stack.push(UndoRecord::Created {
                uris: vec![uri(&format!("/f{i}"))],
            });
        }
        assert_eq!(stack.len(), UNDO_CAP);
        let top = stack.pop().expect("top");
        assert_eq!(
            top,
            UndoRecord::Created {
                uris: vec![uri(&format!("/f{}", UNDO_CAP + 9))]
            }
        );
    }

    #[test]
    fn permanent_delete_and_noops_push_nothing() {
        let mut stack = UndoStack::new();
        stack.push_report(OpKind::Delete, &OpReport::default());
        stack.push_report(OpKind::Copy, &OpReport::default());
        assert!(stack.is_empty());
        let trashed = OpReport {
            trashed: vec![uri("/a")],
            ..OpReport::default()
        };
        stack.push_report(OpKind::Delete, &trashed);
        assert_eq!(stack.len(), 1);
    }

    #[test]
    fn undo_rename_restores_the_name() {
        let fs = MemFs::new();
        fs.put_str("/d/new.txt", b"x").expect("put");
        let b = SingleBackend(Arc::new(fs.clone()));
        let record = UndoRecord::Renamed {
            from: uri("/d/old.txt"),
            to: uri("/d/new.txt"),
        };
        apply(&b, &record).expect("undo");
        assert!(fs.exists(&uri("/d/old.txt")));
        assert!(!fs.exists(&uri("/d/new.txt")));
    }

    #[test]
    fn undo_move_goes_back_even_without_rename() {
        let fs = FaultFs::new(MemFs::new());
        fs.inner().put_str("/dst/a/f.txt", b"1").expect("put");
        fs.inner().mkdirs_str("/src").expect("src");
        fs.faults().rename_unsupported = true;
        let b = SingleBackend(Arc::new(fs.clone()));
        let record = UndoRecord::Moved {
            pairs: vec![(uri("/src/a"), uri("/dst/a"))],
            merged: Merged::default(),
        };
        apply(&b, &record).expect("undo");
        assert_eq!(fs.inner().get_str("/src/a/f.txt").expect("get"), b"1");
        assert!(!fs.inner().exists(&uri("/dst/a")));
    }

    #[test]
    fn stale_records_error_and_change_nothing() {
        let fs = MemFs::new();
        fs.put_str("/d/a.txt", b"x").expect("put");
        fs.put_str("/d/b.txt", b"y").expect("put");
        let b = SingleBackend(Arc::new(fs.clone()));
        let vanished = UndoRecord::Renamed {
            from: uri("/d/old.txt"),
            to: uri("/d/gone.txt"),
        };
        assert!(matches!(apply(&b, &vanished), Err(FmError::NotFound(_))));
        let occupied = UndoRecord::Renamed {
            from: uri("/d/a.txt"),
            to: uri("/d/b.txt"),
        };
        assert!(matches!(
            apply(&b, &occupied),
            Err(FmError::AlreadyExists(_))
        ));
        let partial = UndoRecord::Created {
            uris: vec![uri("/d/a.txt"), uri("/d/missing.txt")],
        };
        assert!(apply(&b, &partial).is_err());
        assert!(fs.exists(&uri("/d/a.txt")));
        assert_eq!(fs.get_str("/d/b.txt").expect("get"), b"y");
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn undo_created_trashes_and_undo_trash_restores() {
        let Ok(home) = std::env::var("HOME") else {
            return;
        };
        let Ok(dir) = tempfile::tempdir_in(home) else {
            return;
        };
        let file = dir.path().join("fm-undo-probe.txt");
        std::fs::write(&file, b"probe").expect("write");
        let u = uri(&file.to_string_lossy());
        let b = SingleBackend(Arc::new(fm_fs_local::LocalFs::new()));
        if apply(
            &b,
            &UndoRecord::Created {
                uris: vec![u.clone()],
            },
        )
        .is_err()
        {
            return;
        }
        assert!(!file.exists());
        apply(&b, &UndoRecord::Trashed { originals: vec![u] }).expect("restore");
        assert!(file.exists());
    }
}
