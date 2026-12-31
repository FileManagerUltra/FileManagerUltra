//! Files a copy or move set aside because they exist already: once the rest is done the job
//! waits here, without a worker, until every file has its answer; those run as a second pass
//! (`fm_ops::transfer::run_answers`). To the user it stays one job.

use std::sync::{Arc, Mutex};
use std::time::Instant;

use fm_ops::{Aside, CancelFlag, Choice, Decision, ItemEvent, OpCtx, OpReport, Progress};
use fm_vfs::{FmError, Scheme};

use super::{MAX_PENDING_ITEM_LINES, OpJob, OpRequest, OpState, PROGRESS_EVERY, Shared, lock};
use crate::backends::VfsRegistry;
use crate::jobs::{JobCtx, JobId};
use crate::session::Session;

/// What a job with set-aside files keeps between its passes.
#[derive(Debug)]
pub(super) struct Open {
    aside: Arc<Aside>,
    /// Answers for the first files, in order.
    answers: Vec<Choice>,
    /// What the passes so far did.
    report: OpReport,
}

/// Archives are saved as a whole, so writing into one needs every answer first.
pub(super) fn asks_at_end(request: &OpRequest) -> bool {
    match request {
        OpRequest::Copy { dest, .. }
        | OpRequest::Move { dest, .. }
        | OpRequest::Duplicate { dest, .. } => dest.scheme() != Scheme::Archive,
        _ => false,
    }
}

impl OpJob {
    /// Files that exist already and still need an answer, also while the rest is copied.
    pub fn files_to_answer(&self) -> usize {
        match (&self.state, &self.open) {
            (OpState::Waiting, Some(open)) => open.aside.len().saturating_sub(open.answers.len()),
            (OpState::Running, _) => usize::try_from(self.progress.set_aside).unwrap_or(usize::MAX),
            _ => 0,
        }
    }

    /// Which set-aside file is being asked about, from 1, and how many there are. `None` for
    /// a job that asks on the spot.
    pub fn question_position(&self) -> Option<(usize, usize)> {
        let open = self
            .open
            .as_ref()
            .filter(|_| self.state == OpState::Waiting)?;
        Some((open.answers.len() + 1, open.aside.len()))
    }

    /// Join the `report` of a worker run that ended in `state` with what came before. True:
    /// files were set aside and need answers.
    pub(super) fn take_pass(
        &mut self,
        report: Option<OpReport>,
        state: &OpState,
    ) -> (Option<OpReport>, bool) {
        let mut whole = match (self.open.take(), report) {
            (None, report) => match report {
                Some(report) => report,
                None => return (None, false),
            },
            (Some(open), Some(report)) => {
                let mut whole = open.report;
                whole.absorb(report);
                whole
            }
            // Cancelled before it started: nothing was done about the files.
            (Some(mut open), None) => {
                self.leave(&open.aside, &mut open.report, true);
                open.report
            }
        };
        match whole.aside.take() {
            Some(aside) if *state == OpState::Finished && !aside.is_empty() => {
                self.open = Some(Open {
                    aside: Arc::new(*aside),
                    answers: Vec::new(),
                    report: whole,
                });
                (None, true)
            }
            _ => (Some(whole), false),
        }
    }

    /// Count and list `aside` as left alone, in the report and in the Console.
    fn leave(&mut self, aside: &Aside, report: &mut OpReport, cancelled: bool) {
        let mut guard = lock(&self.shared);
        let guard = &mut *guard;
        aside.leave_all(report, cancelled, &mut |event| {
            note_item(guard, event, false);
        });
    }
}

fn note_item(shared: &mut Shared, event: &ItemEvent<'_>, moving: bool) {
    shared.tally.note(event, moving);
    if shared.items.len() < MAX_PENDING_ITEM_LINES {
        shared
            .items
            .push(crate::console_feed::item_line(event, moving));
    } else {
        shared.items_dropped += 1;
    }
}

/// The worker side of the second pass.
fn run(
    aside: &Aside,
    answers: &[Choice],
    backends: &VfsRegistry,
    ctx: &JobCtx,
    shared: &Mutex<Shared>,
    (retarget_links, moving): (bool, bool),
) -> Result<(), FmError> {
    let mut last_sent: Option<Instant> = None;
    let mut on_progress = |p: &Progress| {
        lock(shared).progress = p.clone();
        let finished = p.items.total > 0 && p.items.done >= p.items.total;
        if finished || last_sent.is_none_or(|t| t.elapsed() >= PROGRESS_EVERY) {
            last_sent = Some(Instant::now());
            ctx.report(p.items.done, p.items.total);
        }
    };
    let mut on_item = |event: &ItemEvent<'_>| note_item(&mut lock(shared), event, moving);
    // Never called: an answer that no longer fits is set aside again.
    let mut on_conflict = |_: &fm_ops::Conflict| Decision {
        choice: Choice::Skip,
        apply_to_all: false,
    };
    let mut octx = OpCtx::new(
        fm_ops::ConflictPolicy::Ask,
        &mut on_progress,
        &mut on_conflict,
    )
    .with_cancel(CancelFlag::from_shared(ctx.cancel_shared()))
    .with_retarget_links(retarget_links)
    .with_set_aside(true)
    .with_item_log(&mut on_item);
    let report = fm_ops::transfer::run_answers(backends, aside, answers, &mut octx);
    super::finish_report(report, shared)
}

impl Session {
    /// The rest of job `id` is done: show it, free the job from the worker and ask about the
    /// first set-aside file.
    pub(super) fn wait_for_answers(&mut self, id: JobId) {
        let Some(job) = self.fileops.get_mut(id) else {
            return;
        };
        job.state = OpState::Waiting;
        job.put_off = false;
        let touched = job.touched.clone();
        self.ask_next(id);
        for dir in touched {
            self.dir_changed(&dir);
            if !matches!(self.dirs.state(&dir), crate::dircache::DirState::Absent) {
                let _ = self.refresh_read(dir);
            }
        }
    }

    /// Put the next unanswered file on the dialog; false when all have an answer.
    fn ask_next(&mut self, id: JobId) -> bool {
        let Some(job) = self.fileops.get_mut(id) else {
            return false;
        };
        job.conflict = job
            .open
            .as_ref()
            .and_then(|open| open.aside.conflict(open.answers.len()))
            .cloned();
        if let Some(conflict) = &job.conflict {
            crate::console_feed::log_conflict_asked(
                &mut self.console,
                job.console_id,
                &conflict.existing.uri,
                conflict.changed_from.is_some(),
            );
        }
        job.conflict.is_some()
    }

    /// Take the question of waiting job `id` off the screen; its answers so far are kept.
    pub(crate) fn put_off_question(&mut self, id: JobId) -> Result<(), FmError> {
        let job = self
            .fileops
            .get_mut(id)
            .filter(|j| j.state == OpState::Waiting && j.conflict.is_some())
            .ok_or_else(|| FmError::NotFound(format!("job {id} with files to answer")))?;
        job.put_off = true;
        self.question_wanted = false;
        Ok(())
    }

    /// Show the question of job `id`, or of the first job that has one, over any dialog.
    pub(crate) fn show_question(&mut self, id: Option<JobId>) -> Result<(), FmError> {
        let id = match id {
            Some(id) => {
                let asks = |j: &&OpJob| {
                    !j.state.is_finished() && (j.conflict.is_some() || j.question.is_some())
                };
                if self.fileops.get(id).filter(asks).is_none() {
                    return Err(FmError::NotFound(format!("job {id} with a question")));
                }
                Some(id)
            }
            None if self.question_to_show() => None,
            None => match self.fileops.pending_conflict() {
                Some(job) => Some(job.id),
                None => return Err(FmError::Unsupported("no job is waiting for an answer")),
            },
        };
        if let Some(job) = id.and_then(|id| self.fileops.get_mut(id)) {
            job.put_off = false;
        }
        self.question_wanted = true;
        Ok(())
    }

    /// Take the answer for the file job `id` asks about; the last one starts the second pass.
    pub(super) fn answer_set_aside(&mut self, id: JobId, decision: Decision) {
        let Some(job) = self.fileops.get_mut(id) else {
            return;
        };
        let (Some(open), Some(conflict)) = (job.open.as_mut(), job.conflict.take()) else {
            return;
        };
        crate::console_feed::log_conflict_answer(
            &mut self.console,
            job.console_id,
            &conflict.existing.uri,
            decision,
            true,
        );
        let total = open.aside.len();
        if decision.apply_to_all || decision.choice == Choice::Cancel {
            open.answers.resize(total, decision.choice);
        } else {
            open.answers.push(decision.choice);
        }
        if open.answers.len() < total && self.ask_next(id) {
            return;
        }
        let writes = |c: &Choice| matches!(c, Choice::Overwrite | Choice::KeepBoth);
        let any = self
            .fileops
            .get(id)
            .and_then(|j| j.open.as_ref())
            .is_some_and(|open| open.answers.iter().any(writes));
        if any {
            self.carry_out_answers(id);
        } else {
            self.leave_files_alone(id, false);
        }
    }

    /// Queue the second pass of job `id` on the lane its first pass used.
    fn carry_out_answers(&mut self, id: JobId) {
        let backends = self.backends.clone();
        let retarget_links = self.prefs.retarget_links;
        let Some(job) = self.fileops.get_mut(id) else {
            return;
        };
        let Some(open) = &job.open else {
            return;
        };
        let (aside, answers) = (open.aside.clone(), open.answers.clone());
        let shared = job.shared.clone();
        let moving = job.kind == Some(fm_ops::OpKind::Move);
        let (traffic, uris) = (self.contents.summaries.traffic().clone(), job.uris.clone());
        let pass = self.jobs.submit(job.lane, move |ctx| {
            let _hold = traffic.job(&uris);
            let how = (retarget_links, moving);
            run(&aside, &answers, &backends, ctx, &shared, how)
        });
        job.pass = pass;
        job.state = OpState::Running;
        job.progress.set_aside = 0;
        job.speed = super::SpeedMeter::default();
    }

    /// End waiting job `id` without touching a disk; `cancelled`: stopped, not answered.
    pub(super) fn leave_files_alone(&mut self, id: JobId, cancelled: bool) {
        let Some(job) = self.fileops.get_mut(id) else {
            return;
        };
        let Some(mut open) = job.open.take() else {
            return;
        };
        job.leave(&open.aside, &mut open.report, cancelled);
        let tally = {
            let mut guard = lock(&job.shared);
            let lines = std::mem::take(&mut guard.items);
            if let Some(entry) = job.console_id {
                job.streamed |= !lines.is_empty();
                self.console.append_detail(entry, &lines);
            }
            guard.tally.clone()
        };
        let state = if cancelled {
            OpState::Cancelled
        } else {
            OpState::Finished
        };
        self.settle(id, state, Some(open.report), &tally);
    }
}
