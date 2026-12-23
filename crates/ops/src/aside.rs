//! Files a copy or move set aside because their destination exists (copy-asks-at-end). The
//! first pass goes on without them; [`crate::transfer::run_answers`] is the second.

use fm_vfs::{Attrs, VfsUri};

use crate::ctx::{Choice, Conflict, ItemEvent, OpReport, Progress};
use crate::plan::{MAX_LEFT_OUT, PlanItem};

/// The set-aside files of one job and what the second pass needs to finish it.
#[derive(Debug, Clone, Default)]
pub struct Aside {
    pub(crate) moving: bool,
    pub(crate) tops: Vec<AsideTop>,
    pub(crate) files: Vec<AsideFile>,
    /// Where the first pass stopped counting.
    pub(crate) progress: Progress,
}

#[derive(Debug, Clone)]
pub(crate) struct AsideFile {
    /// Index into [`Aside::tops`].
    pub(crate) top: usize,
    pub(crate) item: PlanItem,
    /// Both sides as they were when the file was set aside.
    pub(crate) conflict: Conflict,
}

/// A selected item with set-aside files in it (or that is one itself).
#[derive(Debug, Clone)]
pub(crate) struct AsideTop {
    pub(crate) src: VfsUri,
    pub(crate) dst: VfsUri,
    /// Everything else in it was moved.
    pub(crate) clean: bool,
    /// Source folders holding set-aside files, parents first.
    pub(crate) dirs: Vec<VfsUri>,
    /// Destination folders with the attributes they get back after the second pass.
    pub(crate) dir_attrs: Vec<(VfsUri, Attrs)>,
}

impl Aside {
    /// How many files wait for an answer.
    pub fn len(&self) -> usize {
        self.files.len()
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// The question about file `n`.
    pub fn conflict(&self, n: usize) -> Option<&Conflict> {
        self.files.get(n).map(|f| &f.conflict)
    }

    /// Leave every file alone, without touching a disk: the job ends here. `cancelled`: the
    /// user stopped the job rather than answering. Each file is reported to `on_item`.
    pub fn leave_all(
        &self,
        report: &mut OpReport,
        cancelled: bool,
        on_item: &mut dyn FnMut(&ItemEvent<'_>),
    ) {
        report.cancelled |= cancelled;
        for file in &self.files {
            report.skipped += 1;
            if cancelled {
                on_item(&ItemEvent::LeftOut(
                    &file.item.src,
                    crate::transfer::NOT_ASKED,
                ));
                if report.left_out.len() < MAX_LEFT_OUT {
                    report.left_out.push((
                        file.item.src.clone(),
                        crate::transfer::NOT_ASKED.to_string(),
                    ));
                }
            } else {
                on_item(&ItemEvent::Skipped(&file.item.dst));
                report.note_resolved(&file.item.dst, Choice::Skip);
            }
        }
    }
}
