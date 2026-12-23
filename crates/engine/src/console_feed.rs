//! Turns the finished work of other modules into Console entries. Each hook is one call
//! with data the module already holds; nothing is formatted before the work is done.

use fm_ops::{Choice, Decision, ItemEvent, OpReport};
use fm_vfs::{Scheme, VfsUri};

use crate::console::{ConsoleLog, DetailBuilder, Level, Source};
use crate::fileops::OpState;
use crate::item_cmds::display_path;

/// A remote location in `uris` makes the job a transfer of that backend; else a plain job.
pub(crate) fn job_source<'a>(uris: impl IntoIterator<Item = &'a VfsUri>) -> Source {
    let mut source = Source::Job;
    for uri in uris {
        match uri.scheme() {
            Scheme::Sftp => return Source::Sftp,
            Scheme::Smb => source = Source::Smb,
            _ => {}
        }
    }
    source
}

/// A file job was submitted: the entry that shows up while it is still running and that
/// the job's items, conflicts and outcome are added to. Returns its id.
pub(crate) fn log_op_started(
    log: &mut ConsoleLog,
    source: Source,
    label: &str,
    uris: &[VfsUri],
    dest: Option<&VfsUri>,
) -> Option<u64> {
    let id = log.begin(source, &format!("{label}: started"))?;
    let mut lines: Vec<String> = uris
        .iter()
        .filter(|uri| Some(*uri) != dest)
        .take(MAX_START_LINES)
        .map(|uri| format!("from {}", display_path(uri)))
        .collect();
    if uris.len() > MAX_START_LINES + usize::from(dest.is_some()) {
        lines.push("from … more items".to_string());
    }
    if let Some(dest) = dest {
        lines.push(format!("to {}", display_path(dest)));
    }
    log.append_detail(id, &lines);
    Some(id)
}

const MAX_START_LINES: usize = 20;

/// One line of the job log for something that happened to one item. `moving` marks a move
/// job, whose copied files are the moved ones.
pub(crate) fn item_line(event: &ItemEvent<'_>, moving: bool) -> String {
    match event {
        ItemEvent::Copied(uri) if moving => format!("moved → {}", display_path(uri)),
        ItemEvent::Copied(uri) => format!("copied → {}", display_path(uri)),
        ItemEvent::FolderCreated(uri) => format!("folder created {}", display_path(uri)),
        ItemEvent::Replaced(uri) => format!("replaced existing {}", display_path(uri)),
        ItemEvent::KeptBoth(uri) => format!("kept both, wrote {}", display_path(uri)),
        ItemEvent::Skipped(uri) => format!("skipped {}: already exists", display_path(uri)),
        ItemEvent::Moved(from, to) => {
            format!("moved {} → {}", display_path(from), display_path(to))
        }
        ItemEvent::Trashed(uri) => format!("trashed {}", display_path(uri)),
        ItemEvent::Deleted(uri) => format!("deleted {}", display_path(uri)),
        ItemEvent::Failed(uri, why) => format!("failed {}: {why}", display_path(uri)),
        ItemEvent::LeftOut(uri, why) => format!("left out {}: {why}", display_path(uri)),
        ItemEvent::Note(note) => (*note).to_string(),
    }
}

/// How many items of a job ended each way; the entry's text names them
/// ("2 copied, 1 replaced, 1 skipped") instead of a bare "done" count.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Tally {
    copied: u64,
    moved: u64,
    replaced: u64,
    kept_both: u64,
    skipped: u64,
    trashed: u64,
    deleted: u64,
    failed: u64,
}

impl Tally {
    pub(crate) fn note(&mut self, event: &ItemEvent<'_>, moving: bool) {
        let slot = match event {
            ItemEvent::Copied(_) if moving => &mut self.moved,
            ItemEvent::Copied(_) => &mut self.copied,
            ItemEvent::Moved(..) => &mut self.moved,
            ItemEvent::Replaced(_) => &mut self.replaced,
            ItemEvent::KeptBoth(_) => &mut self.kept_both,
            ItemEvent::Skipped(_) => &mut self.skipped,
            ItemEvent::Trashed(_) => &mut self.trashed,
            ItemEvent::Deleted(_) => &mut self.deleted,
            ItemEvent::Failed(..) => &mut self.failed,
            ItemEvent::FolderCreated(_) | ItemEvent::LeftOut(..) | ItemEvent::Note(_) => return,
        };
        *slot += 1;
    }

    /// The non-zero counts, in the order things usually matter; `None` when nothing
    /// was counted.
    fn summary(&self) -> Option<String> {
        let parts: Vec<String> = [
            (self.copied, "copied"),
            (self.moved, "moved"),
            (self.replaced, "replaced"),
            (self.kept_both, "kept both"),
            (self.skipped, "skipped"),
            (self.trashed, "trashed"),
            (self.deleted, "deleted"),
            (self.failed, "failed"),
        ]
        .into_iter()
        .filter(|(n, _)| *n > 0)
        .map(|(n, what)| format!("{n} {what}"))
        .collect();
        (!parts.is_empty()).then(|| parts.join(", "))
    }
}

/// A running job stopped to ask what to do with a destination that exists.
/// `changed`: asked again, because the file changed before the answer was carried out.
pub(crate) fn log_conflict_asked(
    log: &mut ConsoleLog,
    id: Option<u64>,
    existing: &VfsUri,
    changed: bool,
) {
    let what = if changed {
        "changed while waiting and was not overwritten, waiting for a new answer"
    } else {
        "already exists, waiting for an answer"
    };
    if let Some(id) = id {
        log.append_detail(id, &[format!("{} {what}", display_path(existing))]);
    }
}

/// The answer given to that question (applies to the rest of the job when `apply_to_all`).
/// `at_end`: the job had set the file aside, so Cancel stops nothing.
pub(crate) fn log_conflict_answer(
    log: &mut ConsoleLog,
    id: Option<u64>,
    existing: &VfsUri,
    decision: Decision,
    at_end: bool,
) {
    let Some(id) = id else {
        return;
    };
    let what = match decision.choice {
        Choice::Overwrite => "replace",
        Choice::KeepBoth => "keep both",
        Choice::Skip => "skip",
        Choice::Cancel if at_end => "leave it and the ones after it alone",
        Choice::Cancel => "cancel the job",
    };
    let all = if decision.apply_to_all {
        " (for all remaining conflicts)"
    } else {
        ""
    };
    log.append_detail(
        id,
        &[format!("{} — answer: {what}{all}", display_path(existing))],
    );
}

/// A file job ended: the entry started with [`log_op_started`] gets its outcome (when it
/// is gone, a new entry is added). `streamed` carries the tally of items already logged
/// one by one; otherwise the report's items are listed (capped).
pub(crate) fn log_op(
    log: &mut ConsoleLog,
    id: Option<u64>,
    streamed: Option<&Tally>,
    source: Source,
    label: &str,
    state: &OpState,
    report: Option<&OpReport>,
) {
    let counts = report.map(|r| match streamed.and_then(Tally::summary) {
        // The tally names what happened; a failure it did not see is still counted.
        Some(parts) if r.failed.is_empty() || parts.contains("failed") => parts,
        Some(parts) => format!("{parts}, {} failed", r.failed.len()),
        None => format!(
            "{} done, {} skipped, {} failed",
            r.done,
            r.skipped,
            r.failed.len()
        ),
    });
    let (level, text) = match (state, &counts) {
        (OpState::Failed(message), _) => (Level::Error, format!("{label}: failed — {message}")),
        (OpState::Cancelled, counts) => (
            Level::Warn,
            format!(
                "{label}: cancelled ({})",
                counts.as_deref().unwrap_or("nothing done")
            ),
        ),
        (_, Some(counts)) => {
            let level = if report.is_some_and(|r| !r.failed.is_empty()) {
                Level::Warn
            } else {
                Level::Info
            };
            (level, format!("{label}: {counts}"))
        }
        (_, None) => (Level::Info, format!("{label}: finished")),
    };
    let mut detail = DetailBuilder::default();
    match (report, streamed) {
        (Some(r), None) => report_lines(&mut detail, r),
        // Lines logged one by one can be dropped or cut off on a big job; the failures are
        // repeated at the end so they are always there to read.
        (Some(r), Some(_)) if !r.failed.is_empty() => {
            detail.push_failure(&format!("{} failed:", r.failed.len()));
            for (uri, err) in &r.failed {
                detail.push_failure(&format!("failed {}: {err}", display_path(uri)));
            }
        }
        _ => {}
    }
    let detail = detail.finish();
    if let Some(id) = id
        && log.finish_entry(id, level, &text, detail.clone())
    {
        return;
    }
    log.push_report(source, level, &text, detail);
}

fn report_lines(detail: &mut DetailBuilder, r: &OpReport) {
    // Failures first and all of them: the other lines are capped, failures never.
    for (uri, err) in &r.failed {
        detail.push_failure(&format!("failed {}: {err}", display_path(uri)));
    }
    for (uri, reason) in &r.left_out {
        detail.push_line(&format!("left out {}: {reason}", display_path(uri)));
    }
    for uri in &r.created {
        detail.push_line(&format!("created {}", display_path(uri)));
    }
    for (from, to) in &r.moved {
        detail.push_line(&format!(
            "moved {} → {}",
            display_path(from),
            display_path(to)
        ));
    }
    for uri in &r.trashed {
        detail.push_line(&format!("trashed {}", display_path(uri)));
    }
    for (uri, choice) in &r.resolved {
        let path = display_path(uri);
        detail.push_line(&match choice {
            Choice::Overwrite => format!("replaced existing {path}"),
            Choice::KeepBoth => format!("kept both, wrote {path}"),
            _ => format!("skipped {path}: already exists"),
        });
    }
}

/// A sync run ended (also each run of "Keep in sync"): counts in the text, what was done
/// and every failure in the detail (capped).
pub(crate) fn log_sync_run(log: &mut ConsoleLog, name: &str, report: &fm_sync::RunReport) {
    let level = if !report.failed.is_empty() {
        Level::Error
    } else if report.cancelled || !report.warnings.is_empty() || !report.attr_warnings.is_empty() {
        Level::Warn
    } else {
        Level::Info
    };
    let mut text = format!(
        "Sync \"{name}\": {} copied, {} deleted, {} skipped, {} failed",
        report.copied,
        report.deleted,
        report.skipped,
        report.failed.len()
    );
    if report.cancelled {
        text.push_str(" (stopped)");
    }
    // What went wrong comes first: the detail is capped, and the copied files that follow
    // matter least.
    let mut detail = DetailBuilder::default();
    for (rel, err) in &report.failed {
        detail.push_failure(&format!("failed {rel}: {err}"));
    }
    for warning in &report.warnings {
        detail.push_line(&format!("warning: {warning}"));
    }
    for (rel, err) in &report.attr_warnings {
        detail.push_line(&format!("attributes not applied {rel}: {err}"));
    }
    for line in &report.done {
        detail.push_line(line);
    }
    log.push_report(Source::Sync, level, &text, detail.finish());
}

#[cfg(test)]
mod tests {
    use super::*;
    use fm_vfs::FmError;

    fn uri(path: &str) -> VfsUri {
        VfsUri::parse(&format!("file://{path}")).expect("uri")
    }

    #[test]
    fn a_partly_failed_copy_lists_its_items() {
        let mut log = ConsoleLog::default();
        let report = OpReport {
            done: 2,
            skipped: 1,
            failed: vec![(uri("/tmp/a.txt"), FmError::PermissionDenied("a.txt".into()))],
            created: vec![uri("/tmp/out/b.txt")],
            ..Default::default()
        };
        log_op(
            &mut log,
            None,
            None,
            Source::Job,
            "Copy 3 items to out",
            &OpState::Finished,
            Some(&report),
        );
        let e = log.entries().next().expect("entry");
        assert_eq!(e.level, Level::Warn);
        assert!(e.text.contains("2 done, 1 skipped, 1 failed"), "{}", e.text);
        let detail = e.detail.as_deref().expect("detail");
        assert!(detail.contains("created ") && detail.contains("b.txt"));
        assert!(detail.contains("failed ") && detail.contains("a.txt"));
    }

    #[test]
    fn a_job_entry_grows_while_running_and_ends_with_the_outcome() {
        let mut log = ConsoleLog::default();
        let (from, dest) = (uri("/a/x"), uri("/tmp/out"));
        let id = log_op_started(
            &mut log,
            Source::Sftp,
            "Copy 1 item to out",
            &[from, dest.clone()],
            Some(&dest),
        );
        log_conflict_asked(&mut log, id, &uri("/tmp/out/x"), false);
        log_conflict_answer(
            &mut log,
            id,
            &uri("/tmp/out/x"),
            Decision {
                choice: Choice::Overwrite,
                apply_to_all: true,
            },
            false,
        );
        let lines = [
            item_line(&ItemEvent::Copied(&uri("/tmp/out/x/1.txt")), false),
            item_line(&ItemEvent::Trashed(&uri("/tmp/old")), false),
        ];
        log.append_detail(id.expect("id"), &lines);
        let mut tally = Tally::default();
        for event in [
            ItemEvent::Copied(&uri("/tmp/out/x/1.txt")),
            ItemEvent::Replaced(&uri("/tmp/out/x/2.txt")),
            ItemEvent::Replaced(&uri("/tmp/out/x/3.txt")),
            ItemEvent::Skipped(&uri("/tmp/out/x/4.txt")),
            ItemEvent::FolderCreated(&uri("/tmp/out/x")),
        ] {
            tally.note(&event, false);
        }
        log_op(
            &mut log,
            id,
            Some(&tally),
            Source::Sftp,
            "Copy 1 item to out",
            &OpState::Finished,
            Some(&OpReport {
                done: 1,
                created: vec![uri("/tmp/ignored")],
                ..Default::default()
            }),
        );
        assert_eq!(log.len(), 1);
        let e = log.entries().next().expect("entry");
        assert!(
            e.text.ends_with("1 copied, 2 replaced, 1 skipped"),
            "{}",
            e.text
        );
        let detail = e.detail.as_deref().expect("detail");
        // Paths read as the platform shows them (`\a\x` on Windows).
        let shown = |p: &str| display_path(&uri(p));
        assert!(
            detail.contains(&format!("from {}", shown("/a/x")))
                && detail.contains(&format!("to {}", shown("/tmp/out"))),
            "{detail}"
        );
        assert!(
            !detail.contains(&format!("from {}", shown("/tmp/out"))),
            "{detail}"
        );
        assert!(detail.contains("already exists, waiting"));
        assert!(detail.contains("answer: replace") && detail.contains("all remaining"));
        assert!(detail.contains("copied → ") && detail.contains("1.txt"));
        assert!(detail.contains("trashed "));
        assert!(
            !detail.contains("ignored"),
            "streamed jobs skip report lines"
        );
    }

    #[test]
    fn an_entry_that_was_cleared_gets_a_fresh_outcome() {
        let mut log = ConsoleLog::default();
        let id = log_op_started(&mut log, Source::Job, "Copy", &[uri("/a")], None);
        log.clear();
        log_op(
            &mut log,
            id,
            Some(&Tally::default()),
            Source::Job,
            "Copy",
            &OpState::Finished,
            None,
        );
        assert_eq!(log.len(), 1);
    }

    #[test]
    fn conflict_answers_are_listed() {
        let mut log = ConsoleLog::default();
        let report = OpReport {
            done: 2,
            resolved: vec![
                (uri("/tmp/a.txt"), Choice::Overwrite),
                (uri("/tmp/b (2).txt"), Choice::KeepBoth),
                (uri("/tmp/c.txt"), Choice::Skip),
            ],
            ..Default::default()
        };
        log_op(
            &mut log,
            None,
            None,
            Source::Sftp,
            "Copy 3 items",
            &OpState::Finished,
            Some(&report),
        );
        let detail = log
            .entries()
            .next()
            .and_then(|e| e.detail.clone())
            .expect("detail");
        assert!(detail.contains("replaced existing ") && detail.contains("a.txt"));
        assert!(detail.contains("kept both, wrote ") && detail.contains("b (2).txt"));
        assert!(detail.contains("skipped ") && detail.contains("already exists"));
    }

    #[test]
    fn cancelled_and_failed_jobs_are_reported() {
        let mut log = ConsoleLog::default();
        let report = OpReport {
            done: 2,
            cancelled: true,
            ..Default::default()
        };
        log_op(
            &mut log,
            None,
            None,
            Source::Job,
            "Copy",
            &OpState::Cancelled,
            Some(&report),
        );
        log_op(
            &mut log,
            None,
            None,
            Source::Sftp,
            "Upload",
            &OpState::Failed("disk full".into()),
            None,
        );
        let all: Vec<_> = log.entries().collect();
        assert!(all[0].text.contains("cancelled (2 done"));
        assert_eq!((all[1].level, all[1].source), (Level::Error, Source::Sftp));
        assert!(all[1].text.contains("disk full"));
    }

    #[test]
    fn a_huge_run_stays_bounded() {
        let mut log = ConsoleLog::default();
        let report = OpReport {
            done: 50_000,
            created: (0..50_000).map(|i| uri(&format!("/tmp/f{i}"))).collect(),
            ..Default::default()
        };
        log_op(
            &mut log,
            None,
            None,
            Source::Job,
            "Copy",
            &OpState::Finished,
            Some(&report),
        );
        assert_eq!(log.len(), 1);
        let detail = log
            .entries()
            .next()
            .and_then(|e| e.detail.as_deref())
            .expect("detail");
        assert!(detail.len() < crate::console::MAX_DETAIL_BYTES);
        assert!(detail.ends_with("… and 49800 more"));
    }

    #[test]
    fn a_sync_run_lists_what_it_did_and_what_failed() {
        let mut log = ConsoleLog::default();
        let report = fm_sync::RunReport {
            copied: 2,
            failed: vec![("c.txt".into(), "permission denied".into())],
            done: vec![
                "copied to right: a.txt".into(),
                "copied to right: b.txt".into(),
            ],
            ..Default::default()
        };
        log_sync_run(&mut log, "Photos", &report);
        let e = log.entries().next().expect("entry");
        assert_eq!((e.source, e.level), (Source::Sync, Level::Error));
        assert!(e.text.contains("\"Photos\": 2 copied"));
        let detail = e.detail.as_deref().expect("detail");
        assert!(detail.contains("copied to right: b.txt") && detail.contains("failed c.txt"));
    }

    #[test]
    fn failures_are_listed_before_the_capped_list_of_done_items() {
        let mut log = ConsoleLog::default();
        let report = fm_sync::RunReport {
            copied: 1800,
            failed: vec![("photos/2026-01-01.sql".into(), "permission denied".into())],
            done: (0..1800)
                .map(|n| format!("copied to right: {n}.jpg"))
                .collect(),
            ..Default::default()
        };
        log_sync_run(&mut log, "Photos", &report);
        let e = log.entries().next().expect("entry");
        let detail = e.detail.as_deref().expect("detail");
        assert!(
            detail.starts_with("failed photos/2026-01-01.sql: permission denied"),
            "{detail}"
        );
        assert!(detail.ends_with("more"), "the done list is what gets cut");

        let mut log = ConsoleLog::default();
        let report = OpReport {
            created: (0..500).map(|n| uri(&format!("/out/{n}"))).collect(),
            failed: vec![(uri("/out/bad"), FmError::PermissionDenied("bad".into()))],
            ..Default::default()
        };
        let state = OpState::Finished;
        log_op(
            &mut log,
            None,
            None,
            Source::Job,
            "Copy",
            &state,
            Some(&report),
        );
        let e = log.entries().next().expect("entry");
        let detail = e.detail.as_deref().expect("detail");
        assert!(detail.starts_with("failed "), "{detail}");
        // A job whose items were logged one by one repeats its failures at the end.
        let mut log = ConsoleLog::default();
        let tally = Tally::default();
        log_op(
            &mut log,
            None,
            Some(&tally),
            Source::Job,
            "Copy",
            &state,
            Some(&report),
        );
        let e = log.entries().next().expect("entry");
        let detail = e.detail.as_deref().expect("detail");
        assert!(
            detail.contains("1 failed:\nfailed ") && detail.contains("bad"),
            "{detail}"
        );
    }

    #[test]
    fn every_failure_is_kept_however_many_there_are() {
        let mut log = ConsoleLog::default();
        let report = fm_sync::RunReport {
            failed: (0..5_000)
                .map(|n| {
                    (
                        format!("dir/{n:05}-with-a-longer-name.jpg"),
                        "permission denied".into(),
                    )
                })
                .collect(),
            done: (0..300)
                .map(|n| format!("copied to right: {n}.jpg"))
                .collect(),
            ..Default::default()
        };
        log_sync_run(&mut log, "Photos", &report);
        let e = log.entries().next().expect("entry");
        let detail = e.detail.as_deref().expect("detail");
        assert!(
            detail.len() > crate::console::MAX_DETAIL_BYTES,
            "past the usual cap"
        );
        for n in [0, 2_500, 4_999] {
            assert!(
                detail.contains(&format!("failed dir/{n:05}-")),
                "failure {n}"
            );
        }
        assert!(!detail.contains("[truncated]"));
        assert!(
            detail.ends_with("\n… and 100 more"),
            "the done list is capped instead"
        );
    }

    #[test]
    fn remote_jobs_are_attributed_to_their_backend() {
        let local = uri("/tmp/a");
        let smb = VfsUri::parse("smb://nas/share/").expect("uri");
        let sftp = VfsUri::parse("sftp://me@host/home/").expect("uri");
        assert_eq!(job_source([&local]), Source::Job);
        assert_eq!(job_source([&local, &smb]), Source::Smb);
        assert_eq!(job_source([&smb, &sftp]), Source::Sftp);
    }
}
