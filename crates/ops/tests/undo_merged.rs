//! Undoing a move that merged into folders, or over files, that existed already: what the move
//! brought goes back, what was there stays.
#![allow(clippy::expect_used)]

use std::sync::Arc;

use fm_ops::transfer::run_answers;
use fm_ops::{
    Backends, CancelFlag, Choice, Conflict, ConflictPolicy, Decision, OpCtx, OpKind, OpReport,
    Progress, SingleBackend, UndoStack,
};
use fm_testkit::{FaultFs, MemFs};
use fm_vfs::{AttrSet, FmError, Vfs, VfsUri};

fn uri(s: &str) -> VfsUri {
    VfsUri::parse(s).expect("uri")
}

fn with<R>(attrs: AttrSet, cancel: &CancelFlag, f: impl FnOnce(&mut OpCtx<'_>) -> R) -> R {
    let mut progress = |_: &Progress| {};
    // An undo must never ask, and never take this answer.
    let mut conflict = |_: &Conflict| Decision {
        choice: Choice::Overwrite,
        apply_to_all: true,
    };
    let mut ctx = OpCtx::new(ConflictPolicy::Ask, &mut progress, &mut conflict)
        .with_attrs(attrs)
        .with_cancel(cancel.clone())
        .with_set_aside(true);
    f(&mut ctx)
}

/// Move `sources` into `/dst`; every existing file gets `choice`.
fn moved(b: &dyn Backends, sources: &[&str], choice: Choice) -> OpReport {
    let sources: Vec<VfsUri> = sources.iter().map(|s| uri(s)).collect();
    with(AttrSet::NONE, &CancelFlag::new(), |ctx| {
        let mut report = fm_ops::move_(b, &sources, &uri("/dst"), ctx).expect("move");
        if let Some(aside) = report.aside.take() {
            let answers = vec![choice; aside.len()];
            report.absorb(run_answers(b, &aside, &answers, ctx));
        }
        assert!(report.failed.is_empty(), "{:?}", report.failed);
        report
    })
}

fn undo(b: &dyn Backends, report: &OpReport) -> Result<OpReport, FmError> {
    let mut stack = UndoStack::new();
    stack.push_report(OpKind::Move, report);
    assert_eq!(stack.len(), 1, "one step");
    let record = stack.pop().expect("record");
    with(AttrSet::NONE, &CancelFlag::new(), |ctx| {
        fm_ops::undo::apply(b, &record, ctx)
    })
}

/// Every file with its content, and every folder, below `/src` and `/dst`.
fn all(fs: &MemFs) -> Vec<String> {
    fn walk(fs: &MemFs, dir: &VfsUri, found: &mut Vec<String>) {
        for e in fs.read_dir(dir).expect("listing") {
            if e.is_dir() {
                found.push(format!("{}/", e.uri.path_str()));
                walk(fs, &e.uri, found);
            } else {
                let text = fs.get_str(e.uri.path_str()).expect("content");
                let text = String::from_utf8(text).expect("text");
                found.push(format!("{}={text}", e.uri.path_str()));
            }
        }
    }
    let mut found = Vec::new();
    for top in ["/src", "/dst"] {
        walk(fs, &uri(top), &mut found);
    }
    found.sort();
    found
}

/// Folders on both sides, one only at the source, one empty.
fn trees() -> MemFs {
    let fs = MemFs::new();
    fs.put_str("/src/t/a", b"a").expect("put");
    fs.put_str("/src/t/both/b", b"b").expect("put");
    fs.put_str("/src/t/only/deep/c", b"c").expect("put");
    fs.mkdirs_str("/src/t/empty").expect("dir");
    fs.put_str("/dst/t/mine", b"mine").expect("put");
    fs.put_str("/dst/t/both/mine", b"mine").expect("put");
    fs
}

/// On one disk, and where nothing can be renamed (another disk).
fn on_both(make: impl Fn() -> MemFs, test: impl Fn(&MemFs, &dyn Backends)) {
    for other_disk in [false, true] {
        let fs = make();
        let fault = FaultFs::new(fs.clone());
        fault.faults().same_device = Some(!other_disk);
        fault.faults().rename_unsupported = other_disk;
        test(&fs, &SingleBackend(Arc::new(fault)));
    }
}

#[test]
fn nested_folders_come_apart_again() {
    on_both(trees, |fs, b| {
        let before = all(fs);
        let report = moved(b, &["/src/t"], Choice::Skip);
        assert!(!fs.exists(&uri("/src/t")));
        assert!(fs.exists(&uri("/dst/t/only/deep/c")));
        let undone = undo(b, &report).expect("undo");
        assert!(undone.is_clean(), "{:?}", undone.failed);
        assert_eq!(undone.done, 3);
        assert_eq!(all(fs), before);
    });
}

#[test]
fn files_added_since_stay_with_their_folder() {
    on_both(trees, |fs, b| {
        let report = moved(b, &["/src/t"], Choice::Skip);
        fs.put_str("/dst/t/only/later", b"later").expect("put");
        let undone = undo(b, &report).expect("undo");
        assert!(undone.is_clean(), "{:?}", undone.failed);
        assert_eq!(fs.get_str("/dst/t/only/later").expect("stays"), b"later");
        assert!(!fs.exists(&uri("/dst/t/only/deep")), "empty, so removed");
        assert!(!fs.exists(&uri("/src/t/only/later")));
        assert_eq!(fs.get_str("/src/t/only/deep/c").expect("back"), b"c");
    });
}

#[test]
fn each_answer_is_undone() {
    for choice in [Choice::Overwrite, Choice::KeepBoth, Choice::Skip] {
        let make = || {
            let fs = trees();
            fs.put_str("/dst/t/both/b", b"old b").expect("put");
            fs
        };
        on_both(make, |fs, b| {
            let mut before = all(fs);
            let report = moved(b, &["/src/t"], choice);
            let undone = undo(b, &report).expect("undo");
            assert!(undone.is_clean(), "{choice:?}: {:?}", undone.failed);
            let lost = usize::from(choice == Choice::Overwrite);
            assert_eq!(undone.left_out.len(), lost, "{choice:?}");
            if lost > 0 {
                before.retain(|l| l != "/dst/t/both/b=old b");
            }
            assert_eq!(all(fs), before, "{choice:?}");
        });
    }
}

#[test]
fn a_single_file_that_overwrote_another_says_so() {
    let make = || {
        let fs = MemFs::new();
        fs.put_str("/src/f", b"new").expect("put");
        fs.put_str("/dst/f", b"old").expect("put");
        fs
    };
    on_both(make, |fs, b| {
        let report = moved(b, &["/src/f"], Choice::Overwrite);
        let undone = undo(b, &report).expect("undo");
        assert_eq!(all(fs), ["/src/f=new"]);
        assert_eq!(undone.left_out.len(), 1);
    });
}

#[test]
fn merged_and_whole_items_are_one_step() {
    let make = || {
        let fs = trees();
        fs.put_str("/src/whole/w", b"w").expect("put");
        fs.put_str("/src/file", b"f").expect("put");
        fs
    };
    on_both(make, |fs, b| {
        let before = all(fs);
        let report = moved(b, &["/src/t", "/src/whole", "/src/file"], Choice::Skip);
        let undone = undo(b, &report).expect("undo");
        assert!(undone.is_clean(), "{:?}", undone.failed);
        assert_eq!(all(fs), before);
    });
}

#[test]
fn a_stale_record_changes_nothing() {
    on_both(trees, |fs, b| {
        let report = moved(b, &["/src/t"], Choice::Skip);
        fs.put_str("/src/t/a", b"new here").expect("put");
        let now = all(fs);
        let taken = undo(b, &report);
        assert!(matches!(taken, Err(FmError::AlreadyExists(_))));
        assert_eq!(all(fs), now);
        fs.remove(&uri("/src/t/a")).expect("remove");
        fs.remove(&uri("/dst/t/both/b")).expect("remove");
        let now = all(fs);
        assert!(matches!(undo(b, &report), Err(FmError::NotFound(_))));
        assert_eq!(all(fs), now);
    });
}

#[test]
fn a_merge_that_moved_nothing_leaves_no_undo_step() {
    let fs = MemFs::new();
    fs.put_str("/src/t/a", b"new").expect("put");
    fs.put_str("/dst/t/a", b"old").expect("put");
    let b = SingleBackend(Arc::new(fs));
    let report = moved(&b, &["/src/t"], Choice::Skip);
    let mut stack = UndoStack::new();
    stack.push_report(OpKind::Move, &report);
    assert!(stack.is_empty(), "or Undo would do nothing");
}

/// A stopped undo loses nothing: each file is in one of the two places.
#[test]
fn a_cancelled_undo_keeps_every_file() {
    let fs = trees();
    let b = SingleBackend(Arc::new(fs.clone()));
    let report = moved(&b, &["/src/t"], Choice::Skip);
    let mut stack = UndoStack::new();
    stack.push_report(OpKind::Move, &report);
    let record = stack.pop().expect("record");
    let cancel = CancelFlag::new();
    cancel.cancel();
    let undone = with(AttrSet::NONE, &cancel, |ctx| {
        fm_ops::undo::apply(&b, &record, ctx)
    });
    assert!(undone.expect("report").cancelled);
    assert_eq!(fs.get_str("/dst/t/a").expect("a"), b"a");
}

/// Links get their own target back, and remade folders their times.
#[cfg(unix)]
#[test]
fn links_and_folder_times_on_a_real_disk() -> Result<(), Box<dyn std::error::Error>> {
    use std::fs;
    let tmp = tempfile::tempdir()?;
    let at = |p: &str| tmp.path().join(p);
    fs::create_dir_all(at("src/t/sub"))?;
    fs::create_dir_all(at("dst/t"))?;
    fs::write(at("src/t/sub/f"), "f")?;
    fs::write(at("dst/t/mine"), "mine")?;
    let target = at("src/t/sub/f");
    std::os::unix::fs::symlink(&target, at("src/t/link"))?;
    let old = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_600_000_000);
    fs::File::open(at("src/t/sub"))?.set_modified(old)?;
    let u = |p: &str| uri(&at(p).to_string_lossy());

    let b = SingleBackend(Arc::new(fm_fs_local::LocalFs::new()));
    let undone = with(AttrSet::ALL, &CancelFlag::new(), |ctx| {
        let report = fm_ops::move_(&b, &[u("src/t")], &u("dst"), ctx)?;
        let mut stack = UndoStack::new();
        stack.push_report(OpKind::Move, &report);
        let record = stack.pop().expect("record");
        assert_ne!(fs::read_link(at("dst/t/link"))?, target, "retargeted");
        assert!(!at("src/t").exists());
        fm_ops::undo::apply(&b, &record, ctx)
    })?;
    assert!(undone.failed.is_empty(), "{:?}", undone.failed);
    assert_eq!(fs::read_link(at("src/t/link"))?, target);
    assert_eq!(fs::read_to_string(at("src/t/sub/f"))?, "f");
    assert_eq!(fs::metadata(at("src/t/sub"))?.modified()?, old);
    let left: Vec<_> = fs::read_dir(at("dst/t"))?.collect::<Result<_, _>>()?;
    assert_eq!(left.len(), 1, "only what was there");
    Ok(())
}
