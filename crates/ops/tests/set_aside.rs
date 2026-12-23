//! Existing files are set aside, the rest is copied, and the answers run as a second pass.
//! For a move: no original goes without a verified copy.
#![allow(clippy::expect_used, clippy::panic)]

use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use fm_ops::transfer::run_answers;
use fm_ops::{
    Aside, CancelFlag, Choice, Conflict, ConflictPolicy, Decision, OpCtx, OpReport, Progress,
    SingleBackend,
};
use fm_testkit::{FaultFs, MemFs};
use fm_vfs::{AttrSet, FmError, Vfs, VfsUri};

fn uri(s: &str) -> VfsUri {
    VfsUri::parse(s).expect("uri")
}

fn at(secs: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(secs)
}

/// Asking on the spot would be a bug here.
fn never(c: &Conflict) -> Decision {
    panic!("asked at once about {}", c.existing.uri)
}

struct Job {
    fs: Arc<dyn Vfs>,
    cancel: CancelFlag,
    last: Progress,
    attrs: AttrSet,
}

impl Job {
    fn new(fs: impl Vfs + 'static) -> Self {
        Self {
            fs: Arc::new(fs),
            cancel: CancelFlag::new(),
            last: Progress::default(),
            attrs: AttrSet::NONE,
        }
    }

    fn with<R>(&mut self, f: impl FnOnce(&SingleBackend, &mut OpCtx<'_>) -> R) -> R {
        let b = SingleBackend(self.fs.clone());
        let last = &mut self.last;
        let mut progress = |p: &Progress| *last = p.clone();
        let mut conflict = never;
        let mut ctx = OpCtx::new(ConflictPolicy::Ask, &mut progress, &mut conflict)
            .with_cancel(self.cancel.clone())
            .with_attrs(self.attrs)
            .with_set_aside(true);
        f(&b, &mut ctx)
    }

    fn first(&mut self, moving: bool, sources: &[&str]) -> OpReport {
        let sources: Vec<VfsUri> = sources.iter().map(|s| uri(s)).collect();
        self.with(|b, ctx| {
            if moving {
                fm_ops::move_(b, &sources, &uri("/dst"), ctx)
            } else {
                fm_ops::copy(b, &sources, &uri("/dst"), ctx)
            }
        })
        .expect("first pass")
    }

    fn second(&mut self, aside: &Aside, answers: &[Choice]) -> OpReport {
        self.with(|b, ctx| run_answers(b, aside, answers, ctx))
    }
}

fn aside(report: &mut OpReport) -> Box<Aside> {
    report.aside.take().expect("files were set aside")
}

/// `/src/tree` with `a`, `sub/b`, `sub/c`; `/dst/tree/sub/b` exists already.
fn tree() -> MemFs {
    let fs = MemFs::new();
    fs.put_str("/src/tree/a", b"new a").expect("put");
    fs.put_str("/src/tree/sub/b", b"new b!").expect("put");
    fs.put_str("/src/tree/sub/c", b"new c").expect("put");
    fs.put_str("/dst/tree/sub/b", b"old").expect("put");
    fs
}

fn leftovers(fs: &MemFs, dir: &str) -> usize {
    let entries = fs.read_dir(&uri(dir)).expect("listing");
    entries.iter().filter(|e| e.name.contains(".fm")).count()
}

#[test]
fn the_rest_is_copied_and_the_existing_file_is_untouched() {
    let fs = tree();
    let mut job = Job::new(fs.clone());
    let mut r = job.first(false, &["/src/tree"]);
    assert_eq!(fs.get_str("/dst/tree/a").expect("a"), b"new a");
    assert_eq!(fs.get_str("/dst/tree/sub/c").expect("c"), b"new c");
    assert_eq!(fs.get_str("/dst/tree/sub/b").expect("b"), b"old");
    assert_eq!(job.last.set_aside, 1);
    assert_eq!(job.last.items.done + 1, job.last.items.total);
    let a = aside(&mut r);
    assert_eq!(a.len(), 1);
    let c = a.conflict(0).expect("question");
    assert_eq!(c.existing.uri, uri("/dst/tree/sub/b"));
    assert_eq!((c.existing.size, c.incoming.size), (Some(3), Some(6)));

    r.absorb(job.second(&a, &[Choice::Overwrite]));
    assert!(r.is_clean() && r.aside.is_none());
    assert_eq!(fs.get_str("/dst/tree/sub/b").expect("b"), b"new b!");
    assert_eq!(leftovers(&fs, "/dst/tree/sub"), 0);
    assert_eq!(job.last.items.done, job.last.items.total);
    assert_eq!(job.last.bytes.done, job.last.bytes.total);
    assert_eq!(job.last.set_aside, 0);
    assert_eq!((r.done, r.skipped), (5, 0));
}

/// What each answer does to a moved folder: (existing file, original kept, other names).
#[test]
fn a_move_keeps_the_original_until_its_answer_is_carried_out() {
    for (choice, existing, kept) in [
        (Choice::Overwrite, b"new b!".as_slice(), false),
        (Choice::KeepBoth, b"old", false),
        (Choice::Skip, b"old", true),
        (Choice::Cancel, b"old", true),
    ] {
        let fs = tree();
        let mut job = Job::new(fs.clone());
        let mut r = job.first(true, &["/src/tree"]);
        assert!(!fs.exists(&uri("/src/tree/a")), "moved at once");
        assert_eq!(fs.get_str("/src/tree/sub/b").expect("kept"), b"new b!");
        assert!(r.moved.is_empty(), "the folder is not moved yet");
        let a = aside(&mut r);
        r.absorb(job.second(&a, &[choice]));
        assert!(r.failed.is_empty(), "{choice:?}: {:?}", r.failed);
        assert_eq!(fs.get_str("/dst/tree/sub/b").expect("b"), existing);
        assert_eq!(fs.exists(&uri("/src/tree/sub/b")), kept, "{choice:?}");
        assert_eq!(fs.exists(&uri("/src/tree")), kept, "{choice:?}");
        assert_eq!(r.moved.len(), usize::from(!kept), "{choice:?}");
        if choice == Choice::KeepBoth {
            let entries = fs.read_dir(&uri("/dst/tree/sub")).expect("listing");
            assert_eq!(entries.len(), 3, "both files and c");
        }
    }
}

#[test]
fn moving_one_file_with_keep_both_records_the_name_it_got() {
    let fs = MemFs::new();
    fs.put_str("/src/f.txt", b"new").expect("put");
    fs.put_str("/dst/f.txt", b"older").expect("put");
    let mut job = Job::new(fs.clone());
    let mut r = job.first(true, &["/src/f.txt"]);
    let a = aside(&mut r);
    r.absorb(job.second(&a, &[Choice::KeepBoth]));
    assert!(r.is_clean(), "{:?}", r.failed);
    let (from, to) = r.moved.first().expect("moved");
    assert_eq!(*from, uri("/src/f.txt"));
    assert_ne!(*to, uri("/dst/f.txt"), "undo must not move the old file");
    assert_eq!(fs.get_str(to.path_str()).expect("new"), b"new");
    assert_eq!(fs.get_str("/dst/f.txt").expect("old"), b"older");
    assert!(!fs.exists(&uri("/src/f.txt")));
}

/// The same for a job that does not ask: the copy is checked, not the file beside it.
#[test]
fn keep_both_policy_verifies_the_new_copy_before_removing_the_original() {
    let fs = MemFs::new();
    fs.put_str("/src/f.txt", b"new").expect("put");
    fs.put_str("/dst/f.txt", b"older").expect("put");
    let b = SingleBackend(Arc::new(fs.clone()));
    let (mut progress, mut conflict) = (|_: &Progress| {}, never);
    let mut ctx = OpCtx::new(ConflictPolicy::KeepBoth, &mut progress, &mut conflict);
    let r = fm_ops::move_(&b, &[uri("/src/f.txt")], &uri("/dst"), &mut ctx).expect("move");
    assert!(r.is_clean(), "{:?}", r.failed);
    assert!(!fs.exists(&uri("/src/f.txt")));
    assert_ne!(r.moved.first().expect("moved").1, uri("/dst/f.txt"));
}

#[test]
fn a_file_changed_while_waiting_is_asked_about_again() {
    for moving in [false, true] {
        let fs = tree();
        let mut job = Job::new(fs.clone());
        let mut r = job.first(moving, &["/src/tree"]);
        let a = aside(&mut r);
        // Same length: only the time tells.
        fs.put_file_at(&uri("/dst/tree/sub/b"), b"OLD", at(99))
            .expect("changed");
        r.absorb(job.second(&a, &[Choice::Overwrite]));
        assert_eq!(fs.get_str("/dst/tree/sub/b").expect("b"), b"OLD");
        assert!(fs.exists(&uri("/src/tree/sub/b")), "original kept");
        assert!(r.moved.is_empty());
        let again = aside(&mut r);
        assert_eq!(again.len(), 1);
        let c = again.conflict(0).expect("question");
        assert_eq!(c.existing.modified, Some(at(99)), "the new time");
        let before = c.changed_from.as_ref().expect("says it changed");
        let first = a.conflict(0).expect("first question");
        assert_eq!(**before, first.existing, "as it was when asked first");
        assert_eq!(first.changed_from, None);
        r.absorb(job.second(&again, &[Choice::Overwrite]));
        assert_eq!(fs.get_str("/dst/tree/sub/b").expect("b"), b"new b!");
        assert_eq!(fs.exists(&uri("/src/tree")), !moving);
        assert_eq!(r.moved.len(), usize::from(moving));
        assert_eq!(job.last.items.done, job.last.items.total);
    }
}

#[test]
fn a_file_gone_while_waiting_is_copied_but_a_skipped_one_never_is() {
    for (choice, copied) in [
        (Choice::Overwrite, true),
        (Choice::KeepBoth, true),
        (Choice::Skip, false),
        (Choice::Cancel, false),
    ] {
        let fs = tree();
        let mut job = Job::new(fs.clone());
        let mut r = job.first(false, &["/src/tree"]);
        let a = aside(&mut r);
        fs.remove(&uri("/dst/tree/sub/b")).expect("remove");
        r.absorb(job.second(&a, &[choice]));
        assert!(r.is_clean());
        assert_eq!(fs.exists(&uri("/dst/tree/sub/b")), copied, "{choice:?}");
    }
}

#[test]
fn a_source_gone_or_replaced_while_waiting_is_a_failure() {
    for replaced in [false, true] {
        let fs = tree();
        let mut job = Job::new(fs.clone());
        let mut r = job.first(false, &["/src/tree"]);
        let a = aside(&mut r);
        fs.remove(&uri("/src/tree/sub/b")).expect("remove");
        if replaced {
            fs.mkdirs_str("/src/tree/sub/b").expect("folder instead");
        }
        r.absorb(job.second(&a, &[Choice::Overwrite]));
        assert_eq!(r.failed.len(), 1);
        assert_eq!(fs.get_str("/dst/tree/sub/b").expect("b"), b"old");
    }
}

/// The source grew while waiting: the whole new file arrives and the move still verifies.
#[test]
fn a_source_changed_while_waiting_is_copied_as_it_is_now() {
    let fs = tree();
    let mut job = Job::new(fs.clone());
    let mut r = job.first(true, &["/src/tree"]);
    let a = aside(&mut r);
    fs.put_str("/src/tree/sub/b", b"much longer now")
        .expect("grown");
    r.absorb(job.second(&a, &[Choice::Overwrite]));
    assert!(r.is_clean(), "{:?}", r.failed);
    assert_eq!(
        fs.get_str("/dst/tree/sub/b").expect("b"),
        b"much longer now"
    );
    assert!(!fs.exists(&uri("/src/tree")));
    assert_eq!(job.last.bytes.done, job.last.bytes.total);
}

/// Three files, Overwrite for the first and Cancel for the second.
#[test]
fn cancel_leaves_the_current_and_later_files_alone() {
    for moving in [false, true] {
        let fs = MemFs::new();
        for n in ["a", "b", "c", "d"] {
            fs.put_str(&format!("/src/{n}"), b"new").expect("put");
        }
        for n in ["a", "b", "c"] {
            fs.put_str(&format!("/dst/{n}"), b"older").expect("put");
        }
        let mut job = Job::new(fs.clone());
        let mut r = job.first(moving, &["/src/a", "/src/b", "/src/c", "/src/d"]);
        let a = aside(&mut r);
        assert_eq!(a.len(), 3);
        // Answers after the Cancel are missing.
        r.absorb(job.second(&a, &[Choice::Overwrite, Choice::Cancel]));
        let read = |p: &str| fs.get_str(p).expect("file");
        assert_eq!(read("/dst/a"), b"new");
        assert_eq!(read("/dst/b"), b"older");
        assert_eq!(read("/dst/c"), b"older");
        assert_eq!(read("/dst/d"), b"new", "copied before");
        assert_eq!((r.done, r.skipped, r.cancelled), (2, 2, false));
        for (n, stays) in [("a", !moving), ("b", true), ("c", true), ("d", !moving)] {
            assert_eq!(fs.exists(&uri(&format!("/src/{n}"))), stays, "{n}");
        }
    }
}

#[test]
fn two_sources_with_one_name_never_overwrite_each_other_unasked() {
    let fs = MemFs::new();
    fs.put_str("/one/x", b"first").expect("put");
    fs.put_str("/two/x", b"second!").expect("put");
    fs.put_str("/dst/x", b"old").expect("put");
    let mut job = Job::new(fs.clone());
    let mut r = job.first(true, &["/one/x", "/two/x"]);
    let a = aside(&mut r);
    assert_eq!(a.len(), 2);
    r.absorb(job.second(&a, &[Choice::Overwrite, Choice::Overwrite]));
    // The second answer was about the old file, not about the one just moved there.
    assert_eq!(fs.get_str("/dst/x").expect("x"), b"first");
    assert_eq!(fs.get_str("/two/x").expect("kept"), b"second!");
    assert_eq!(aside(&mut r).len(), 1, "asked again");
}

#[test]
fn a_job_stopped_in_the_first_pass_asks_nothing() {
    let mem = tree();
    let fs = FaultFs::new(mem.clone());
    let mut job = Job::new(fs.clone());
    // `sub/b` is set aside before `sub/c` is read.
    let flag = job.cancel.clone();
    let reads = std::sync::atomic::AtomicUsize::new(0);
    fs.faults().read_chunk = Some(1);
    fs.faults().read_hook = Some(Arc::new(move || {
        // 5 bytes and the end of `a`, then `c`.
        if reads.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 7 {
            flag.cancel();
        }
    }));
    let r = job.first(true, &["/src/tree"]);
    assert!(r.cancelled && r.aside.is_none());
    let left: Vec<_> = r.left_out.iter().map(|(u, _)| u.clone()).collect();
    assert_eq!(left, [uri("/src/tree/sub/b")]);
    assert_eq!(mem.get_str("/src/tree/sub/b").expect("kept"), b"new b!");
    assert_eq!(mem.get_str("/dst/tree/sub/b").expect("b"), b"old");
}

/// Cancelled at every read of the second pass: each original or its full copy is there.
#[test]
fn a_move_cancelled_or_failing_in_the_second_pass_loses_nothing() {
    for stop_at in 0..14 {
        for fail in [false, true] {
            let mem = MemFs::new();
            for n in ["a", "b"] {
                mem.put_str(&format!("/src/t/{n}"), b"fresh").expect("put");
                mem.put_str(&format!("/dst/t/{n}"), b"old").expect("put");
            }
            let fs = FaultFs::new(mem.clone());
            let mut job = Job::new(fs.clone());
            let mut r = job.first(true, &["/src/t"]);
            let a = aside(&mut r);
            assert_eq!(a.len(), 2);
            let flag = job.cancel.clone();
            let reads = std::sync::atomic::AtomicUsize::new(0);
            {
                let mut faults = fs.faults();
                faults.read_chunk = Some(1);
                if fail {
                    faults.fail_write_after = Some(stop_at as u64);
                } else {
                    faults.read_hook = Some(Arc::new(move || {
                        if reads.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == stop_at {
                            flag.cancel();
                        }
                    }));
                }
            }
            r.absorb(job.second(&a, &[Choice::Overwrite; 2]));
            for n in ["a", "b"] {
                let there = mem.get_str(&format!("/dst/t/{n}")).expect("never missing");
                let kept = mem.exists(&uri(&format!("/src/t/{n}")));
                assert!(
                    there == b"fresh" || (there == b"old" && kept),
                    "{stop_at} {n}"
                );
            }
            assert_eq!(leftovers(&mem, "/dst/t"), 0, "{stop_at}");
            let whole = !mem.exists(&uri("/src/t"));
            assert_eq!(r.moved.len(), usize::from(whole), "{stop_at} {fail}");
        }
    }
}

#[test]
fn leaving_all_files_alone_needs_no_disk() {
    for cancelled in [false, true] {
        let fs = tree();
        let mut r = Job::new(fs.clone()).first(true, &["/src/tree"]);
        let a = aside(&mut r);
        let mut told = 0;
        a.leave_all(&mut r, cancelled, &mut |_| told += 1);
        assert_eq!(told, 1);
        assert_eq!((r.skipped, r.cancelled), (1, cancelled));
        assert_eq!(r.left_out.len(), usize::from(cancelled));
        assert_eq!(r.resolved.len(), usize::from(!cancelled));
        assert!(fs.exists(&uri("/src/tree/sub/b")));
    }
}

/// Real files: folder times survive the second pass, links are asked about too.
#[cfg(unix)]
#[test]
fn folder_times_and_links_on_a_real_disk() -> Result<(), FmError> {
    use fm_vfs::Attrs;
    for moving in [false, true] {
        let tmp = tempfile::tempdir().expect("tmp");
        let p = |s: &str| tmp.path().join(s);
        std::fs::create_dir_all(p("src/t/sub")).expect("dirs");
        std::fs::create_dir_all(p("dst/t/sub")).expect("dirs");
        std::fs::write(p("src/t/sub/f"), "new").expect("write");
        std::fs::write(p("dst/t/sub/f"), "older").expect("write");
        std::os::unix::fs::symlink("f", p("src/t/sub/link")).expect("link");
        std::os::unix::fs::symlink("elsewhere", p("dst/t/sub/link")).expect("link");
        let u = |s: &str| VfsUri::parse(&p(s).to_string_lossy()).expect("uri");
        let fs = fm_fs_local::LocalFs::new();
        let mtime = AttrSet::TIMES;
        let old = Attrs {
            mtime: Some(at(1_000_000)),
            ..Attrs::default()
        };
        for dir in ["src/t/sub", "src/t"] {
            fs.set_attrs(&u(dir), &old, mtime)?;
        }
        let mut job = Job::new(fs);
        job.attrs = mtime;
        let mut r = job.with(|b, ctx| {
            if moving {
                fm_ops::move_(b, &[u("src/t")], &u("dst"), ctx)
            } else {
                fm_ops::copy(b, &[u("src/t")], &u("dst"), ctx)
            }
        })?;
        let a = aside(&mut r);
        assert_eq!(a.len(), 2, "the file and the link");
        r.absorb(job.second(&a, &[Choice::Overwrite; 2]));
        assert!(r.is_clean(), "{:?}", r.failed);
        assert_eq!(std::fs::read(p("dst/t/sub/f")).expect("f"), b"new");
        let target = std::fs::read_link(p("dst/t/sub/link")).expect("link");
        assert_eq!(target, std::path::Path::new("f"));
        for dir in ["dst/t", "dst/t/sub"] {
            let meta = std::fs::metadata(p(dir)).expect("meta");
            assert_eq!(meta.modified().expect("time"), at(1_000_000), "{dir}");
        }
        assert_eq!(p("src/t").exists(), !moving);
    }
    Ok(())
}
