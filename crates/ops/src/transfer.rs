//! Copy and move pipelines (design D2–D5): execute a [`Plan`] item by item, stream
//! through a bounded buffer into a temp name, commit by rename, never leave partial
//! files, never delete a move source before the copy is verified.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::io::{Read, Write};
use std::sync::atomic::{AtomicU64, Ordering};

use fm_vfs::{AttrFailKind, AttrReport, Entry, EntryKind, FmError, Scheme, Vfs, VfsUri, WriteOpts};

use crate::ConflictPolicy;
use crate::aside::{Aside, AsideFile, AsideTop};
use crate::ctx::{Backends, Choice, Conflict, ConflictSide, ItemEvent, OpCtx, OpReport, Progress};
use crate::names::keep_both_name;
use crate::partial::Partial;
use crate::plan::{MAX_LEFT_OUT, Plan, PlanItem, PlanKind, PlanLimits, Top, plan_transfer};
use crate::symlink::retarget;
use crate::undo::{MergedDir, MergedFile};

const BUF_BYTES: usize = 1024 * 1024;
/// Why a set-aside file was not copied when the job stopped before its answer.
pub(crate) const NOT_ASKED: &str = "already exists; the job stopped before it was answered";
static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// Copy every top-level source in `plan`.
pub fn run_copy(backends: &dyn Backends, plan: &Plan, ctx: &mut OpCtx<'_>) -> OpReport {
    Runner::new(backends, plan, ctx).run(false)
}

/// Move every top-level source in `plan` (rename when possible, else copy → verify → delete).
pub fn run_move(backends: &dyn Backends, plan: &Plan, ctx: &mut OpCtx<'_>) -> OpReport {
    Runner::new(backends, plan, ctx).run(true)
}

/// Carry out `answers` (one per file of `aside`, in order; a missing one leaves the file
/// alone) for the files a copy or move set aside. Both sides are read again first: an
/// existing file that changed since is set aside once more rather than overwritten.
pub fn run_answers(
    backends: &dyn Backends,
    aside: &Aside,
    answers: &[Choice],
    ctx: &mut OpCtx<'_>,
) -> OpReport {
    let plan = Plan::default();
    let mut runner = Runner::new(backends, &plan, ctx);
    runner.progress = aside.progress.clone();
    runner.progress.set_aside = 0;
    runner.run_answers(aside, answers)
}

enum Outcome {
    /// Written; `created` is the destination when this job brought it into existence.
    Done {
        created: Option<VfsUri>,
    },
    Skipped,
    /// The destination exists: nothing written, to be asked about at the end.
    SetAside(Box<Conflict>),
    /// Deliberately not written, with the reason listed in the summary (a symbolic link
    /// the destination cannot hold). Counts as skipped; a move keeps the source.
    LeftOut(String),
    Failed(FmError),
    Cancelled,
}

struct Runner<'a, 'b> {
    backends: &'a dyn Backends,
    plan: &'a Plan,
    ctx: &'a mut OpCtx<'b>,
    report: OpReport,
    progress: Progress,
    sticky: Option<Choice>,
    direct_write: bool,
    /// `(source root, destination root)` of the top-level item being transferred.
    roots: Option<(String, String)>,
    /// The destination is full: nothing after this can be written.
    out_of_space: bool,
    /// Second pass: the answer for the current item and the existing file it was given for.
    answer: Option<(Choice, ConflictSide)>,
    aside: Aside,
}

/// What the pipeline does about an existing destination.
enum Verdict {
    Act(Choice),
    SetAside(Box<Conflict>),
}

impl<'a, 'b> Runner<'a, 'b> {
    fn new(backends: &'a dyn Backends, plan: &'a Plan, ctx: &'a mut OpCtx<'b>) -> Self {
        let mut progress = Progress::default();
        progress.items.total = plan.total_items();
        progress.bytes.total = plan.total_bytes;
        let report = OpReport {
            skipped: plan.left_out_count,
            left_out: plan.left_out.clone(),
            ..OpReport::default()
        };
        Self {
            backends,
            plan,
            ctx,
            report,
            progress,
            sticky: None,
            direct_write: false,
            roots: None,
            out_of_space: false,
            answer: None,
            aside: Aside::default(),
        }
    }

    fn emit(&mut self) {
        (self.ctx.on_progress)(&self.progress);
    }

    fn run(mut self, moving: bool) -> OpReport {
        self.emit();
        for top in &self.plan.tops {
            if self.ctx.cancel.is_cancelled() {
                self.report.cancelled = true;
                break;
            }
            if moving && self.try_rename(top) {
                continue;
            }
            if top.deferred {
                let expanded = top
                    .dst
                    .parent()
                    .ok_or_else(|| FmError::InvalidParams("missing move destination parent".into()))
                    .and_then(|parent| {
                        plan_transfer(
                            self.backends,
                            std::slice::from_ref(&top.src),
                            &parent,
                            PlanLimits::default(),
                        )
                    })
                    .and_then(|plan| {
                        if self.progress.items.total - 1 + plan.total_items()
                            > PlanLimits::default().max_items as u64
                        {
                            return Err(FmError::InvalidParams("selection too large".into()));
                        }
                        Ok(plan)
                    });
                match expanded {
                    Ok(plan) => {
                        self.progress.items.total += plan.total_items().saturating_sub(1);
                        self.progress.bytes.total =
                            self.progress.bytes.total.saturating_add(plan.total_bytes);
                        self.transfer_top(top, &plan.items, moving);
                    }
                    Err(err) => {
                        self.report.failed.push((top.src.clone(), err));
                        self.progress.items.done += 1;
                        self.emit();
                    }
                }
            } else if let Some(items) = self.plan.items.get(top.start..top.end) {
                self.transfer_top(top, items, moving);
            }
            if self.report.cancelled || self.out_of_space {
                break;
            }
        }
        self.aside.moving = moving;
        self.finish()
    }

    /// Hand over the set-aside files, or list them as not copied when the job stopped early:
    /// then nothing is asked.
    fn finish(mut self) -> OpReport {
        if self.aside.files.is_empty() {
            return self.report;
        }
        if self.report.cancelled || self.out_of_space {
            for file in std::mem::take(&mut self.aside.files) {
                self.leave_out(&file.item.src, NOT_ASKED);
            }
            return self.report;
        }
        self.aside.progress = self.progress.clone();
        self.report.aside = Some(Box::new(std::mem::take(&mut self.aside)));
        self.report
    }

    fn leave_out(&mut self, src: &VfsUri, reason: &str) {
        self.ctx.item(ItemEvent::LeftOut(src, reason));
        self.report.skipped += 1;
        if self.report.left_out.len() < MAX_LEFT_OUT {
            self.report.left_out.push((src.clone(), reason.to_string()));
        }
    }

    fn run_answers(mut self, aside: &Aside, answers: &[Choice]) -> OpReport {
        self.emit();
        self.aside.moving = aside.moving;
        self.aside.tops = aside.tops.clone();
        // Per top-level item: whether a file was written into it.
        let mut wrote = vec![false; aside.tops.len()];
        let mut stopped = false;
        for (n, file) in aside.files.iter().enumerate() {
            let choice = answers.get(n).copied().unwrap_or(Choice::Cancel);
            if stopped || self.ctx.cancel.is_cancelled() {
                self.report.cancelled |= !stopped;
                stopped = true;
                self.leave_out(&file.item.src, NOT_ASKED);
                self.unclean(file.top);
                continue;
            }
            let Some(top) = aside.tops.get(file.top) else {
                continue;
            };
            self.progress.current = file.item.dst.file_name().unwrap_or_default().to_string();
            let again = self.aside.files.len();
            match self.answer_file(file, top, choice, aside.moving) {
                Outcome::Done { .. } => {
                    self.report.done += 1;
                    if let Some(w) = wrote.get_mut(file.top) {
                        *w = true;
                    }
                }
                Outcome::Skipped => {
                    self.report.skipped += 1;
                    self.unclean(file.top);
                }
                Outcome::SetAside(conflict) => {
                    self.aside.files.push(AsideFile {
                        conflict: *conflict,
                        ..file.clone()
                    });
                }
                Outcome::LeftOut(reason) => {
                    self.leave_out(&file.item.src, &reason);
                    self.unclean(file.top);
                }
                Outcome::Failed(err) => {
                    self.unclean(file.top);
                    self.ctx
                        .item(ItemEvent::Failed(&file.item.src, &err.to_string()));
                    // Every later write would fail the same way.
                    self.out_of_space |= err.is_no_space();
                    stopped |= self.out_of_space;
                    self.report.failed.push((file.item.src.clone(), err));
                }
                Outcome::Cancelled => {
                    self.report.cancelled = true;
                    stopped = true;
                    self.leave_out(&file.item.src, NOT_ASKED);
                    self.unclean(file.top);
                }
            }
            if self.aside.files.len() > again {
                self.progress.set_aside += 1;
            } else {
                self.progress.items.done += 1;
            }
            self.emit();
        }
        for (n, top) in aside.tops.iter().enumerate() {
            if wrote.get(n).copied().unwrap_or(false) {
                // Deepest first, like the first pass.
                for (dst, attrs) in top.dir_attrs.iter().rev() {
                    let set = self
                        .backends
                        .vfs(dst)
                        .and_then(|v| v.set_attrs(dst, attrs, self.ctx.attrs));
                    self.note_attrs(dst, set);
                }
            }
            if aside.moving && !self.aside.files.iter().any(|f| f.top == n) {
                self.finish_moved_top(n, top);
            }
        }
        self.finish()
    }

    fn unclean(&mut self, top: usize) {
        if let Some(top) = self.aside.tops.get_mut(top) {
            top.clean = false;
        }
    }

    /// Every file of a moved folder has its answer: remove the source folders left empty.
    fn finish_moved_top(&mut self, n: usize, top: &AsideTop) {
        let mut clean = self.aside.tops.get(n).is_some_and(|t| t.clean);
        for dir in top.dirs.iter().rev() {
            match self.backends.vfs(dir).and_then(|v| v.remove(dir)) {
                Ok(()) | Err(FmError::NotFound(_)) => {}
                // Skipped files, or something new, are still in it.
                Err(FmError::NotEmpty(_)) => clean = false,
                Err(e) => {
                    clean = false;
                    self.report.failed.push((dir.clone(), e));
                }
            }
        }
        // A single file reports its own move, with the name it really got.
        if clean && !top.dirs.is_empty() {
            self.report.moved.push((top.src.clone(), top.dst.clone()));
        }
    }

    /// One set-aside file with its answer. For a move the original goes as soon as its copy
    /// is verified.
    fn answer_file(
        &mut self,
        file: &AsideFile,
        top: &AsideTop,
        choice: Choice,
        moving: bool,
    ) -> Outcome {
        let mut item = file.item.clone();
        if matches!(choice, Choice::Skip | Choice::Cancel) {
            self.report.note_resolved(&item.dst, Choice::Skip);
            self.ctx.item(ItemEvent::Skipped(&item.dst));
            self.progress.bytes.done += item.size;
            return Outcome::Skipped;
        }
        let source = match self.backends.vfs(&item.src).and_then(|v| v.stat(&item.src)) {
            Ok(entry) => entry,
            Err(e) => return Outcome::Failed(e),
        };
        if item.kind == PlanKind::File {
            if !source.is_file() {
                return Outcome::Failed(FmError::InvalidParams(
                    "source is no longer a file".to_string(),
                ));
            }
            let size = source.size.unwrap_or(item.size);
            self.progress.bytes.total = self
                .progress
                .bytes
                .total
                .saturating_sub(item.size)
                .saturating_add(size);
            item.size = size;
        }
        self.roots = Some(roots(&top.src, &top.dst));
        self.answer = Some((choice, file.conflict.existing.clone()));
        let outcome = self.transfer_item(&item);
        self.answer = None;
        let Outcome::Done { created } = outcome else {
            return outcome;
        };
        let single = item.dst == top.dst;
        let placed = created.clone().unwrap_or_else(|| item.dst.clone());
        if single {
            self.report.created.extend(created.clone());
        }
        if moving {
            // A single file under a free name is undone as a whole.
            let note = (!single || created.is_none())
                .then(|| self.merged_file(&item, &placed, created.is_none()));
            let removed = self.remove_verified(&item, &placed);
            if removed.is_ok() {
                self.report.merged.files.extend(note);
            }
            match removed {
                Ok(()) | Err(FmError::NotFound(_)) => {
                    if single {
                        self.report.moved.push((top.src.clone(), placed));
                    }
                }
                Err(e) => {
                    self.unclean(file.top);
                    self.report.failed.push((item.src.clone(), e));
                }
            }
        }
        Outcome::Done { created }
    }

    /// Same-authority, same-device, free destination → one `rename`, no bytes copied.
    fn try_rename(&mut self, top: &Top) -> bool {
        let (Ok(src_vfs), Ok(dst_vfs)) = (self.backends.vfs(&top.src), self.backends.vfs(&top.dst))
        else {
            return false;
        };
        let Some(parent) = top.dst.parent() else {
            return false;
        };
        let same_place = top.src.scheme() == top.dst.scheme()
            && top.src.authority() == top.dst.authority()
            && src_vfs.same_device(&top.src, &parent);
        if !same_place || !matches!(dst_vfs.stat(&top.dst), Err(FmError::NotFound(_))) {
            return false;
        }
        if src_vfs.rename(&top.src, &top.dst).is_err() {
            return false;
        }
        let count = (top.end - top.start) as u64;
        let bytes: u64 = self
            .plan
            .items
            .get(top.start..top.end)
            .map_or(0, |s| s.iter().map(|i| i.size).sum());
        self.progress.items.done += count;
        self.progress.bytes.done += bytes;
        self.progress.current = top.dst.file_name().unwrap_or_default().to_string();
        self.report.done += count;
        self.report.moved.push((top.src.clone(), top.dst.clone()));
        self.ctx.item(ItemEvent::Moved(&top.src, &top.dst));
        self.emit();
        true
    }

    fn transfer_top(&mut self, top: &Top, items: &[PlanItem], moving: bool) {
        self.roots = Some(roots(&top.src, &top.dst));
        let first_aside = self.aside.files.len();
        // Where an item went when not to its planned name (Keep both).
        let mut placed: HashMap<usize, VfsUri> = HashMap::new();
        // Items this job brought into existence, as opposed to merged into or overwritten.
        let mut fresh: HashSet<usize> = HashSet::new();
        let mut failed_dirs: Vec<&VfsUri> = Vec::new();
        // Directory attributes (mtime above all) are applied after their children are
        // written, or the children would bump them again.
        let mut dir_attrs: Vec<&PlanItem> = Vec::new();
        let mut done_idx: Vec<usize> = Vec::new();
        let mut clean = true;
        for (i, item) in items.iter().enumerate() {
            if self.ctx.cancel.is_cancelled() {
                self.report.cancelled = true;
                return;
            }
            self.progress.current = item.dst.file_name().unwrap_or_default().to_string();
            if failed_dirs
                .iter()
                .any(|d| d.is_same_or_descendant_of(&item.dst))
            {
                self.progress.items.done += 1;
                clean = false;
                continue;
            }
            match self.transfer_item(item) {
                Outcome::Done { created } => {
                    self.report.done += 1;
                    done_idx.push(i);
                    if item.kind == PlanKind::Dir {
                        dir_attrs.push(item);
                    }
                    if created.is_some() {
                        fresh.insert(i);
                    }
                    if let Some(at) = created.as_ref().filter(|at| **at != item.dst) {
                        placed.insert(i, at.clone());
                    }
                    if i == 0 {
                        self.report.created.extend(created);
                    }
                }
                Outcome::Skipped => {
                    self.report.skipped += 1;
                    clean = false;
                }
                Outcome::SetAside(conflict) => {
                    self.aside.files.push(AsideFile {
                        top: self.aside.tops.len(),
                        item: item.clone(),
                        conflict: *conflict,
                    });
                    // Not done yet, so not counted as such.
                    self.progress.set_aside += 1;
                    self.emit();
                    continue;
                }
                Outcome::LeftOut(reason) => {
                    self.leave_out(&item.src, &reason);
                    clean = false;
                }
                Outcome::Failed(err) => {
                    if item.kind == PlanKind::Dir {
                        failed_dirs.push(&item.dst);
                    }
                    let full = err.is_no_space();
                    self.ctx
                        .item(ItemEvent::Failed(&item.src, &err.to_string()));
                    self.report.failed.push((item.src.clone(), err));
                    clean = false;
                    if full {
                        // Every later write would fail the same way: stop here.
                        self.out_of_space = true;
                        self.progress.items.done += 1;
                        self.emit();
                        return;
                    }
                }
                Outcome::Cancelled => {
                    self.report.cancelled = true;
                    return;
                }
            }
            self.progress.items.done += 1;
            self.emit();
        }
        let waiting = self.aside.files.len() > first_aside;
        if waiting {
            // Read before the sources change: the second pass writes into these folders and
            // sets their times again.
            let kept = self.aside_top(top, &dir_attrs, first_aside);
            self.aside.tops.push(kept);
        }
        for item in dir_attrs.into_iter().rev() {
            self.copy_attrs(&item.src, &item.dst);
        }
        if moving {
            // Moved into or over something that was there: undo needs every item.
            let merging = done_idx.first() == Some(&0) && !fresh.contains(&0);
            if merging {
                for (i, item) in done_idx.iter().filter_map(|&i| Some((i, items.get(i)?))) {
                    if item.kind == PlanKind::Dir {
                        self.report.merged.dirs.push(MergedDir {
                            from: item.src.clone(),
                            to: item.dst.clone(),
                            made: fresh.contains(&i),
                        });
                    }
                }
            }
            let fresh = merging.then_some(&fresh);
            let removed = self.delete_sources(items, &done_idx, &placed, fresh);
            if waiting {
                if let Some(kept) = self.aside.tops.last_mut() {
                    kept.clean = clean && removed;
                }
            } else if clean && removed {
                let to = placed.remove(&0).unwrap_or_else(|| top.dst.clone());
                self.report.moved.push((top.src.clone(), to));
            }
        }
    }

    /// What the second pass needs about `top`: only the folders that hold a set-aside file.
    fn aside_top(&self, top: &Top, dirs: &[&PlanItem], first_aside: usize) -> AsideTop {
        let mut holding: BTreeSet<VfsUri> = BTreeSet::new();
        for file in self.aside.files.iter().skip(first_aside) {
            let mut at = file.item.src.parent();
            while let Some(dir) = at.filter(|d| top.src.is_same_or_descendant_of(d)) {
                at = dir.parent();
                if !holding.insert(dir) {
                    break;
                }
            }
        }
        let mut kept = AsideTop {
            src: top.src.clone(),
            dst: top.dst.clone(),
            clean: true,
            dirs: Vec::new(),
            dir_attrs: Vec::new(),
        };
        for dir in dirs.iter().filter(|d| holding.contains(&d.src)) {
            kept.dirs.push(dir.src.clone());
            if !self.ctx.attrs.is_empty()
                && let Ok(attrs) = self
                    .backends
                    .vfs(&dir.src)
                    .and_then(|v| v.stat_full(&dir.src))
            {
                kept.dir_attrs.push((dir.dst.clone(), attrs));
            }
        }
        kept
    }

    fn transfer_item(&mut self, item: &PlanItem) -> Outcome {
        match item.kind {
            PlanKind::Dir => self.ensure_dir(item),
            PlanKind::File => self.copy_file(item),
            PlanKind::Symlink => self.copy_symlink(item),
        }
    }

    fn ensure_dir(&mut self, item: &PlanItem) -> Outcome {
        let vfs = match self.backends.vfs(&item.dst) {
            Ok(v) => v,
            Err(e) => return Outcome::Failed(e),
        };
        match vfs.stat(&item.dst) {
            Ok(existing) if existing.is_dir() => Outcome::Done { created: None },
            Ok(_) => Outcome::Failed(FmError::AlreadyExists(item.dst.to_string())),
            Err(FmError::NotFound(_)) => match vfs.create_dir(&item.dst) {
                Ok(()) => {
                    self.ctx.item(ItemEvent::FolderCreated(&item.dst));
                    Outcome::Done {
                        created: Some(item.dst.clone()),
                    }
                }
                Err(e) => Outcome::Failed(e),
            },
            Err(e) => Outcome::Failed(e),
        }
    }

    /// Recreate a source symlink as a link (never followed). The target text is copied
    /// verbatim unless retargeting is on and it points inside the copied tree.
    fn copy_symlink(&mut self, item: &PlanItem) -> Outcome {
        let (src_vfs, dst_vfs) = match (self.backends.vfs(&item.src), self.backends.vfs(&item.dst))
        {
            (Ok(s), Ok(d)) => (s, d),
            (Err(e), _) | (_, Err(e)) => return Outcome::Failed(e),
        };
        let src_entry = match src_vfs.stat(&item.src) {
            Ok(e) => e,
            Err(e) => return Outcome::Failed(e),
        };
        let EntryKind::Symlink { target } = &src_entry.kind else {
            return Outcome::Failed(FmError::InvalidParams(
                "source is no longer a symbolic link".to_string(),
            ));
        };
        let mut target = target.clone();
        let both_local = item.src.scheme() == Scheme::File && item.dst.scheme() == Scheme::File;
        if self.ctx.retarget_links
            && both_local
            && let Some((from, to)) = &self.roots
            && let Some(moved) = retarget(&target, from, to)
        {
            target = moved;
        }
        let mut dst = item.dst.clone();
        let mut overwrite = false;
        match dst_vfs.stat(&dst) {
            Ok(existing) => match self.decide(item, &existing, &src_entry) {
                Verdict::SetAside(conflict) => return Outcome::SetAside(conflict),
                Verdict::Act(Choice::Skip) => {
                    self.ctx.item(ItemEvent::Skipped(&dst));
                    return Outcome::Skipped;
                }
                Verdict::Act(Choice::Cancel) => return Outcome::Cancelled,
                Verdict::Act(Choice::Overwrite) if existing.is_dir() => {
                    return Outcome::Failed(FmError::AlreadyExists(dst.to_string()));
                }
                Verdict::Act(Choice::Overwrite) => overwrite = true,
                Verdict::Act(Choice::KeepBoth) => {
                    let Some(parent) = dst.parent() else {
                        return Outcome::Failed(FmError::NotADirectory(dst.to_string()));
                    };
                    let name = dst.file_name().unwrap_or_default().to_string();
                    dst = match keep_both_name(&*dst_vfs, &parent, &name) {
                        Ok(d) => d,
                        Err(e) => return Outcome::Failed(e),
                    };
                }
            },
            Err(FmError::NotFound(_)) => {}
            Err(e) => return Outcome::Failed(e),
        }
        if overwrite && let Err(e) = dst_vfs.remove(&dst) {
            return Outcome::Failed(e);
        }
        match dst_vfs.create_symlink(&target, &dst) {
            Ok(()) => {
                self.ctx.item(if overwrite {
                    ItemEvent::Replaced(&dst)
                } else {
                    ItemEvent::Copied(&dst)
                });
                Outcome::Done {
                    created: (!overwrite).then_some(dst),
                }
            }
            // The destination cannot hold links (an SMB share, Windows without Developer
            // Mode): listed as left out with the reason, like special files.
            Err(FmError::Unsupported(why)) => {
                Outcome::LeftOut(format!("symbolic link not created: {why}"))
            }
            Err(e) => Outcome::Failed(e),
        }
    }

    fn decide(&mut self, item: &PlanItem, existing: &Entry, src: &Entry) -> Verdict {
        let conflict = || Conflict {
            incoming: ConflictSide {
                uri: item.src.clone(),
                size: src.size,
                modified: src.modified,
            },
            existing: ConflictSide {
                uri: existing.uri.clone(),
                size: existing.size,
                modified: existing.modified,
            },
            changed_from: None,
        };
        if let Some((choice, seen)) = &self.answer {
            let changed = (existing.size, existing.modified) != (seen.size, seen.modified);
            // Keep both does not touch the existing file, changed or not.
            return if *choice == Choice::Overwrite && changed {
                Verdict::SetAside(Box::new(Conflict {
                    changed_from: Some(Box::new(seen.clone())),
                    ..conflict()
                }))
            } else {
                Verdict::Act(*choice)
            };
        }
        if let Some(choice) = self.sticky {
            return Verdict::Act(choice);
        }
        Verdict::Act(match self.ctx.policy {
            ConflictPolicy::Overwrite => Choice::Overwrite,
            ConflictPolicy::KeepBoth => Choice::KeepBoth,
            ConflictPolicy::Skip => Choice::Skip,
            ConflictPolicy::Ask if self.ctx.set_aside => {
                return Verdict::SetAside(Box::new(conflict()));
            }
            ConflictPolicy::Ask => {
                let decision = (self.ctx.on_conflict)(&conflict());
                if decision.apply_to_all {
                    self.sticky = Some(decision.choice);
                }
                decision.choice
            }
        })
    }

    fn copy_file(&mut self, item: &PlanItem) -> Outcome {
        let (src_vfs, dst_vfs) = match (self.backends.vfs(&item.src), self.backends.vfs(&item.dst))
        {
            (Ok(s), Ok(d)) => (s, d),
            (Err(e), _) | (_, Err(e)) => return Outcome::Failed(e),
        };
        let mut dst = item.dst.clone();
        let mut overwrite = false;
        match dst_vfs.stat(&dst) {
            Ok(existing) if existing.is_file() => {
                let src_entry = match src_vfs.stat(&item.src) {
                    Ok(e) => e,
                    Err(e) => return Outcome::Failed(e),
                };
                let choice = match self.decide(item, &existing, &src_entry) {
                    Verdict::Act(choice) => choice,
                    Verdict::SetAside(conflict) => return Outcome::SetAside(conflict),
                };
                match choice {
                    Choice::Skip => {
                        self.report.note_resolved(&dst, choice);
                        self.ctx.item(ItemEvent::Skipped(&dst));
                        self.progress.bytes.done += item.size;
                        return Outcome::Skipped;
                    }
                    Choice::Cancel => return Outcome::Cancelled,
                    Choice::Overwrite => {
                        self.report.note_resolved(&dst, choice);
                        overwrite = true;
                    }
                    Choice::KeepBoth => {
                        let Some(parent) = dst.parent() else {
                            return Outcome::Failed(FmError::NotADirectory(dst.to_string()));
                        };
                        let name = dst.file_name().unwrap_or_default().to_string();
                        dst = match keep_both_name(&*dst_vfs, &parent, &name) {
                            Ok(d) => d,
                            Err(e) => return Outcome::Failed(e),
                        };
                        self.report.note_resolved(&dst, choice);
                    }
                }
            }
            // Directories, symlinks and special files are never written through.
            Ok(_) => return Outcome::Failed(FmError::AlreadyExists(dst.to_string())),
            Err(FmError::NotFound(_)) => {}
            Err(e) => return Outcome::Failed(e),
        }
        match self.write_file(&*src_vfs, &*dst_vfs, &item.src, &dst, overwrite, item.size) {
            Ok(()) => {
                self.copy_attrs(&item.src, &dst);
                self.ctx.item(if overwrite {
                    ItemEvent::Replaced(&dst)
                } else if dst != item.dst {
                    ItemEvent::KeptBoth(&dst)
                } else {
                    ItemEvent::Copied(&dst)
                });
                Outcome::Done {
                    created: (!overwrite).then_some(dst),
                }
            }
            Err(FmError::Cancelled) => Outcome::Cancelled,
            Err(e) => Outcome::Failed(e),
        }
    }

    /// Carry the requested attribute groups over. Never fails the item: whatever could
    /// not be applied is recorded in the report and the content stays as written.
    fn copy_attrs(&mut self, src: &VfsUri, dst: &VfsUri) {
        let which = self.ctx.attrs;
        if which.is_empty() {
            return;
        }
        let applied = match (self.backends.vfs(src), self.backends.vfs(dst)) {
            (Ok(s), Ok(d)) => s.stat_full(src).and_then(|a| d.set_attrs(dst, &a, which)),
            (Err(e), _) | (_, Err(e)) => Err(e),
        };
        self.note_attrs(dst, applied);
    }

    fn note_attrs(&mut self, dst: &VfsUri, applied: Result<AttrReport, FmError>) {
        match applied {
            Ok(r) if r.is_complete() => {}
            Ok(r) => self.report.attr_incomplete.push((dst.clone(), r)),
            Err(e) => {
                let mut r = AttrReport::default();
                for g in self.ctx.attrs.iter() {
                    r.fail(g, AttrFailKind::Other(e.to_string()));
                }
                self.report.attr_incomplete.push((dst.clone(), r));
            }
        }
    }

    fn write_file(
        &mut self,
        src_vfs: &dyn Vfs,
        dst_vfs: &dyn Vfs,
        src: &VfsUri,
        dst: &VfsUri,
        overwrite: bool,
        size: u64,
    ) -> Result<(), FmError> {
        let parent = dst
            .parent()
            .ok_or_else(|| FmError::NotADirectory(dst.to_string()))?;
        if !self.direct_write {
            let partial = Partial::reserve(dst_vfs, &parent, dst)?;
            let tmp = partial.uri();
            let before = self.progress.bytes.done;
            let streamed = self.stream(src_vfs, dst_vfs, src, tmp, size);
            let committed = streamed.and_then(|()| commit(dst_vfs, tmp, dst, &parent, overwrite));
            match committed {
                Ok(()) => return Ok(()),
                Err(FmError::Unsupported(_)) => {
                    // No rename on this backend: discard the temp and write in place.
                    let _ = dst_vfs.remove(tmp);
                    self.progress.bytes.done = before;
                    self.direct_write = true;
                }
                Err(e) => {
                    let _ = dst_vfs.remove(tmp);
                    return Err(e);
                }
            }
        }
        let result = self.stream(src_vfs, dst_vfs, src, dst, size);
        if result.is_err() {
            let _ = dst_vfs.remove(dst);
        }
        result
    }

    fn stream(
        &mut self,
        src_vfs: &dyn Vfs,
        dst_vfs: &dyn Vfs,
        src: &VfsUri,
        to: &VfsUri,
        size: u64,
    ) -> Result<(), FmError> {
        let mut reader = src_vfs.open_read(src)?;
        let opts = WriteOpts {
            size: Some(size),
            ..WriteOpts::default()
        };
        let mut writer = dst_vfs.open_write(to, opts)?;
        let mut buf = vec![0u8; BUF_BYTES];
        // A full disk names the folder, not the temporary file.
        let place = || {
            to.parent()
                .map_or_else(|| to.to_string(), |p| p.to_string())
        };
        loop {
            if self.ctx.cancel.is_cancelled() {
                return Err(FmError::Cancelled);
            }
            let n = reader.read(&mut buf)?;
            if n == 0 {
                break;
            }
            let chunk = buf.get(..n).ok_or(FmError::Unsupported("short buffer"))?;
            writer
                .write_all(chunk)
                .map_err(|e| FmError::writing(e, &place()))?;
            self.progress.bytes.done += n as u64;
            self.emit();
        }
        writer.flush().map_err(|e| FmError::writing(e, &place()))?;
        Ok(())
    }

    /// Remove verified sources: files first, then directories bottom-up.
    /// Returns true when the whole top-level source is gone. `merging`: the top-level item
    /// existed already; each file is noted for undo, with the items that are new.
    fn delete_sources(
        &mut self,
        items: &[PlanItem],
        done_idx: &[usize],
        placed: &HashMap<usize, VfsUri>,
        merging: Option<&HashSet<usize>>,
    ) -> bool {
        // Set-aside items are judged by the second pass.
        let mut all_gone = done_idx.len() == items.len() || !self.aside.files.is_empty();
        let mut ordered: Vec<(usize, &PlanItem)> = done_idx
            .iter()
            .filter_map(|&i| Some((i, items.get(i)?)))
            .collect();
        ordered.reverse();
        let (dirs, files): (Vec<_>, Vec<_>) = ordered
            .into_iter()
            .partition(|(_, i)| i.kind == PlanKind::Dir);
        for (i, item) in files.into_iter().chain(dirs) {
            if self.ctx.cancel.is_cancelled() {
                return false;
            }
            let at = placed.get(&i).unwrap_or(&item.dst);
            let note = merging
                .filter(|_| item.kind != PlanKind::Dir)
                .map(|fresh| self.merged_file(item, at, !fresh.contains(&i)));
            match self.remove_verified(item, at) {
                Ok(()) => self.report.merged.files.extend(note),
                Err(FmError::NotEmpty(_)) | Err(FmError::NotFound(_)) => {}
                Err(e) => {
                    all_gone = false;
                    self.report.failed.push((item.src.clone(), e));
                }
            }
        }
        all_gone
    }

    /// What undo needs to return `item`, read while its original is still there.
    fn merged_file(&self, item: &PlanItem, at: &VfsUri, replaced: bool) -> MergedFile {
        let link = if item.kind == PlanKind::Symlink {
            let entry = self.backends.vfs(&item.src).and_then(|v| v.stat(&item.src));
            entry.ok().and_then(|e| match e.kind {
                EntryKind::Symlink { target } => Some(target),
                _ => None,
            })
        } else {
            None
        };
        MergedFile {
            from: item.src.clone(),
            to: at.clone(),
            replaced,
            link,
        }
    }

    /// Remove the original of `item` once the copy at `placed` is as long as it.
    fn remove_verified(&self, item: &PlanItem, placed: &VfsUri) -> Result<(), FmError> {
        let src_vfs = self.backends.vfs(&item.src)?;
        if item.kind == PlanKind::File {
            let dst_vfs = self.backends.vfs(placed)?;
            let copied = dst_vfs.stat(placed)?;
            let original = src_vfs.stat(&item.src)?;
            if !copied.is_file() || copied.size.is_none() || copied.size != original.size {
                return Err(FmError::backend(
                    "ops",
                    format!("verification failed for {}; source kept", item.src),
                ));
            }
        }
        src_vfs.remove(&item.src)
    }
}

/// Move one file to exactly `to`, where nothing may be: copy, verify, remove.
pub(crate) fn move_file(
    backends: &dyn Backends,
    from: &VfsUri,
    to: &VfsUri,
    ctx: &mut OpCtx<'_>,
) -> Result<(), FmError> {
    let entry = backends.vfs(from)?.stat(from)?;
    if !entry.is_file() {
        return Err(FmError::InvalidParams(format!(
            "{from} is no longer a file"
        )));
    }
    let plan = Plan::default();
    let mut runner = Runner::new(backends, &plan, ctx);
    let item = PlanItem {
        src: from.clone(),
        dst: to.clone(),
        kind: PlanKind::File,
        size: entry.size.unwrap_or(0),
    };
    match runner.transfer_item(&item) {
        Outcome::Done { .. } => runner.remove_verified(&item, to),
        Outcome::Failed(e) => Err(e),
        Outcome::Cancelled => Err(FmError::Cancelled),
        // The caller's policy is Skip.
        Outcome::Skipped | Outcome::SetAside(_) | Outcome::LeftOut(_) => {
            Err(FmError::AlreadyExists(to.to_string()))
        }
    }
}

fn roots(src: &VfsUri, dst: &VfsUri) -> (String, String) {
    let path = |uri: &VfsUri| {
        uri.local_path_string()
            .unwrap_or_else(|| uri.path_str().to_string())
    };
    (path(src), path(dst))
}

pub(crate) fn temp_name(prefix: &str) -> String {
    let n = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    format!("{prefix}-{}-{n}", std::process::id())
}

/// Move the finished temp into place. Overwrites keep the old file as a backup until the
/// new one is in position, so a failed commit never loses the destination.
pub(crate) fn commit(
    vfs: &dyn Vfs,
    tmp: &VfsUri,
    dst: &VfsUri,
    parent: &VfsUri,
    overwrite: bool,
) -> Result<(), FmError> {
    if !overwrite {
        return vfs.rename(tmp, dst);
    }
    let backup = parent.join(&temp_name(".fmbak"))?;
    vfs.rename(dst, &backup)?;
    if let Err(e) = vfs.rename(tmp, dst) {
        let _ = vfs.rename(&backup, dst);
        return Err(e);
    }
    let _ = vfs.remove(&backup);
    Ok(())
}
