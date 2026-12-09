#![allow(clippy::unwrap_used, clippy::expect_used)]
use std::path::Path;
use std::process::Command;

use fm_git::{Mark, Rev};

fn git(dir: &Path, args: &[&str]) {
    let ok = Command::new("git")
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .current_dir(dir)
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    assert!(ok, "git {args:?} failed");
}

fn fixture() -> tempfile::TempDir {
    let t = tempfile::tempdir().unwrap();
    let d = t.path();
    git(d, &["init", "-q", "-b", "main"]);
    // Plain `git merge` and `exec::run` commits run without the `-c` overrides above: they
    // need an identity in the repository, as CI runners have no global one.
    for (key, value) in [
        ("user.name", "t"),
        ("user.email", "t@t"),
        ("commit.gpgsign", "false"),
    ] {
        git(d, &["config", key, value]);
    }
    std::fs::create_dir_all(d.join("src/deep")).unwrap();
    std::fs::write(d.join("a.txt"), "one\n").unwrap();
    std::fs::write(d.join("gone.txt"), "x\n").unwrap();
    std::fs::write(d.join("src/deep/m.rs"), "fn m() {}\n").unwrap();
    std::fs::write(d.join(".gitignore"), "*.log\n").unwrap();
    git(d, &["add", "."]);
    git(d, &["commit", "-q", "-m", "init"]);
    t
}

#[test]
fn reports_marks_and_folder_aggregates() {
    let t = fixture();
    let d = t.path();
    std::fs::write(d.join("src/deep/m.rs"), "fn m() { 1 }\n").unwrap();
    std::fs::remove_file(d.join("gone.txt")).unwrap();
    std::fs::write(d.join("new.txt"), "n\n").unwrap();
    std::fs::write(d.join("x.log"), "l\n").unwrap();
    std::fs::write(d.join("staged.txt"), "s\n").unwrap();
    git(d, &["add", "staged.txt"]);
    std::fs::create_dir(d.join("newdir")).unwrap();
    std::fs::write(d.join("newdir/f"), "f").unwrap();

    let root = fm_git::discover(&d.join("src/deep")).unwrap();
    assert_eq!(root, d);
    let s = fm_git::status(&root).unwrap();
    assert_eq!(s.branch.as_deref(), Some("main"));
    assert_eq!(s.mark("src/deep/m.rs"), Some(Mark::Modified));
    assert_eq!(s.mark("src/deep"), Some(Mark::Modified));
    assert_eq!(s.mark("src"), Some(Mark::Modified));
    assert_eq!(s.mark("gone.txt"), Some(Mark::Removed));
    assert_eq!(s.mark("new.txt"), Some(Mark::Untracked));
    assert_eq!(s.mark("x.log"), Some(Mark::Ignored));
    assert_eq!(s.mark("staged.txt"), Some(Mark::Added));
    assert_eq!(s.mark("newdir/f"), Some(Mark::Untracked));
    assert_eq!(s.mark("a.txt"), None);
    assert_eq!(s.mark_abs(&d.join("src")), Some(Mark::Modified));
    assert!(!s.truncated);
}

#[test]
fn repo_root_shows_change_made_directly_in_it() {
    let t = fixture();
    let d = t.path();
    assert_eq!(fm_git::status(d).unwrap().mark_abs(d), None);
    std::fs::write(d.join("x.log"), "l\n").unwrap();
    assert_eq!(fm_git::status(d).unwrap().mark_abs(d), None);
    std::fs::write(d.join("a.txt"), "two\n").unwrap();
    assert_eq!(fm_git::status(d).unwrap().mark_abs(d), Some(Mark::Modified));
}

#[test]
fn blobs_from_head_and_index() {
    let t = fixture();
    let d = t.path();
    std::fs::write(d.join("a.txt"), "two\n").unwrap();
    git(d, &["add", "a.txt"]);
    std::fs::write(d.join("a.txt"), "three\n").unwrap();
    let head = fm_git::blob(d, &Rev::Commit("HEAD".into()), "a.txt").unwrap();
    assert_eq!(head.as_deref(), Some(&b"one\n"[..]));
    let idx = fm_git::blob(d, &Rev::Index, "a.txt").unwrap();
    assert_eq!(idx.as_deref(), Some(&b"two\n"[..]));
    assert_eq!(
        fm_git::blob(d, &Rev::Commit("HEAD".into()), "nope").unwrap(),
        None
    );
}

#[test]
fn hostile_inputs_are_rejected() {
    let t = fixture();
    let d = t.path();
    let h = || Rev::Commit("HEAD".into());
    assert!(fm_git::blob(d, &h(), "../x").is_err());
    assert!(fm_git::blob(d, &h(), "/etc/passwd").is_err());
    assert!(fm_git::blob(d, &Rev::Commit("--output=x".into()), "a.txt").is_err());
    assert!(fm_git::blob(d, &Rev::Commit(String::new()), "a.txt").is_err());
    assert!(fm_git::status(&d.join("missing")).is_err());
}

#[test]
fn fingerprint_changes_with_index() {
    let t = fixture();
    let d = t.path();
    let a = fm_git::fingerprint(d).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(30));
    std::fs::write(d.join("b.txt"), "b").unwrap();
    git(d, &["add", "b.txt"]);
    assert_ne!(a, fm_git::fingerprint(d).unwrap());
}

#[test]
fn fingerprint_changes_when_only_the_branch_moves() {
    let t = fixture();
    let d = t.path();
    git(d, &["commit", "-q", "--allow-empty", "-m", "second"]);
    let a = fm_git::fingerprint(d).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(30));
    // What a commit that leaves the index alone does: move the branch, nothing else.
    git(d, &["update-ref", "refs/heads/main", "HEAD~1"]);
    let b = fm_git::fingerprint(d).unwrap();
    assert_eq!((a.0, a.1), (b.0, b.1), "index and HEAD untouched");
    assert_ne!(a, b);
    // A packed branch is followed through packed-refs.
    git(d, &["pack-refs", "--all"]);
    let packed = fm_git::fingerprint(d).unwrap();
    assert!(packed.2.is_some());
    std::thread::sleep(std::time::Duration::from_millis(30));
    git(d, &["commit", "-q", "--allow-empty", "-m", "third"]);
    assert_ne!(packed, fm_git::fingerprint(d).unwrap());
}

#[test]
fn fingerprint_ignores_a_head_pointing_outside_refs() {
    let t = fixture();
    let d = t.path();
    for head in [
        "ref: ../../../etc/passwd\n",
        "ref: /etc/passwd\n",
        "ref: refs/../../x\n",
    ] {
        std::fs::write(d.join(".git/HEAD"), head).unwrap();
        let stamp = fm_git::fingerprint(d).unwrap();
        assert_eq!(stamp.2, None, "{head}");
    }
}

#[test]
fn locate_splits_repo_and_relative_path() {
    let t = fixture();
    let d = t.path();
    let (root, rel) = fm_git::locate(&d.join("src/deep/m.rs")).unwrap();
    assert_eq!((root.as_path(), rel.as_str()), (d, "src/deep/m.rs"));
    assert!(fm_git::locate(Path::new("/")).is_none());
}

#[test]
fn hostile_repo_config_is_never_executed() {
    let t = fixture();
    let d = t.path();
    let marker = d.join("pwned");
    let cmd = format!("touch {}", marker.display());
    git(d, &["config", "core.fsmonitor", &cmd]);
    git(d, &["config", "core.hooksPath", "/nonexistent"]);
    git(d, &["config", "filter.x.clean", &cmd]);
    std::fs::write(d.join(".gitattributes"), "*.txt filter=x\n").unwrap();
    std::fs::write(d.join("a.txt"), "changed\n").unwrap();
    let _ = fm_git::status(d);
    assert!(!marker.exists(), "status executed repo config");
    let _ = fm_git::blob(d, &Rev::Index, "a.txt");
    assert!(!marker.exists(), "blob executed repo config");
}

#[cfg(unix)]
#[test]
fn symlink_loops_do_not_hang_or_escape() {
    let t = fixture();
    let d = t.path();
    std::os::unix::fs::symlink(d, d.join("loop")).unwrap();
    std::os::unix::fs::symlink("/etc", d.join("etc-link")).unwrap();
    let st = fm_git::status(d).unwrap();
    assert!(st.len() < 100);
}

#[test]
fn blob_rejects_traversal_and_option_like_revisions() {
    let t = fixture();
    let d = t.path();
    for rel in ["../x", "/etc/passwd", "a\0b"] {
        assert!(fm_git::blob(d, &Rev::Index, rel).is_err(), "{rel:?}");
    }
    for rev in ["--output=/tmp/x", "-1"] {
        assert!(
            fm_git::blob(d, &Rev::Commit(rev.to_string()), "a.txt").is_err(),
            "{rev}"
        );
    }
    let long = "a".repeat(300);
    assert!(fm_git::blob(d, &Rev::Commit(long), "a.txt").is_err());
}

#[test]
fn repo_autocrlf_checkout_is_not_reported_modified() {
    let t = fixture();
    let d = t.path();
    git(d, &["config", "core.autocrlf", "true"]);
    std::fs::write(d.join("a.txt"), "one\r\n").unwrap();
    let st = fm_git::status(d).unwrap();
    assert_eq!(st.mark_abs(&d.join("a.txt")), None);
}

#[test]
fn refs_lists_branches_tags_and_recent_checkouts() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    git(d, &["init", "-q", "-b", "main"]);
    std::fs::write(d.join("a"), "1\n").unwrap();
    git(d, &["add", "."]);
    git(d, &["commit", "-q", "-m", "i"]);
    git(d, &["tag", "v1"]);
    git(d, &["checkout", "-q", "-b", "feature/x"]);
    git(d, &["checkout", "-q", "main"]);
    let refs = fm_git::refs::list(d).unwrap();
    assert_eq!(refs.current.as_deref(), Some("main"));
    assert_eq!(refs.local, ["feature/x", "main"]);
    assert_eq!(refs.tags, ["v1"]);
    assert_eq!(refs.recent.first().map(String::as_str), Some("main"));
    assert!(refs.recent.iter().any(|r| r == "feature/x"));
}

fn status_of(d: &Path) -> fm_git::RepoStatus {
    fm_git::status(d).unwrap()
}

fn change<'a>(s: &'a fm_git::RepoStatus, path: &str) -> &'a fm_git::Change {
    s.changes
        .iter()
        .find(|c| &*c.path == path)
        .expect("change present")
}

#[test]
fn changes_split_index_and_worktree_state() {
    let t = fixture();
    let d = t.path();
    std::fs::write(d.join("a.txt"), "two\n").unwrap();
    git(d, &["add", "a.txt"]);
    std::fs::write(d.join("a.txt"), "three\n").unwrap();
    std::fs::write(d.join("new.txt"), "n\n").unwrap();
    git(d, &["add", "new.txt"]);
    std::fs::remove_file(d.join("gone.txt")).unwrap();
    std::fs::create_dir(d.join("newdir")).unwrap();
    std::fs::write(d.join("newdir/f"), "f").unwrap();
    std::fs::write(d.join("x.log"), "ignored").unwrap();
    git(d, &["mv", "src/deep/m.rs", "src/deep/renamed.rs"]);

    let s = status_of(d);
    let a = change(&s, "a.txt");
    assert_eq!(
        (a.staged, a.unstaged),
        (Some(Mark::Modified), Some(Mark::Modified))
    );
    let n = change(&s, "new.txt");
    assert_eq!((n.staged, n.unstaged), (Some(Mark::Added), None));
    let g = change(&s, "gone.txt");
    assert_eq!((g.staged, g.unstaged), (None, Some(Mark::Removed)));
    let f = change(&s, "newdir/f");
    assert_eq!(
        (f.staged, f.unstaged, f.folder),
        (None, Some(Mark::Untracked), false)
    );
    assert_eq!(s.mark("newdir"), Some(Mark::Untracked));
    let r = change(&s, "src/deep/renamed.rs");
    assert_eq!(r.from.as_deref(), Some("src/deep/m.rs"));
    assert!(
        s.changes.iter().all(|c| &*c.path != "x.log"),
        "ignored files are not changes"
    );
    let paths: Vec<_> = s.changes.iter().map(|c| &*c.path).collect();
    let mut sorted = paths.clone();
    sorted.sort_unstable();
    assert_eq!(paths, sorted);
    // The marks Files panes show keep their meaning.
    assert_eq!(s.mark("a.txt"), Some(Mark::Modified));
}

#[test]
fn an_unfinished_merge_is_reported() {
    let t = fixture();
    let d = t.path();
    assert_eq!(status_of(d).state, fm_git::RepoState::Clean);
    git(d, &["checkout", "-q", "-b", "side"]);
    std::fs::write(d.join("a.txt"), "side\n").unwrap();
    git(d, &["commit", "-q", "-am", "side"]);
    git(d, &["checkout", "-q", "main"]);
    std::fs::write(d.join("a.txt"), "main\n").unwrap();
    git(d, &["commit", "-q", "-am", "main"]);
    let merged = Command::new("git")
        .args(["merge", "side"])
        .current_dir(d)
        .output()
        .unwrap();
    assert!(!merged.status.success(), "the merge must conflict");
    let s = status_of(d);
    assert_eq!(s.state, fm_git::RepoState::Merge);
    assert_eq!(change(&s, "a.txt").unstaged, Some(Mark::Conflicted));
}

#[test]
fn head_info_has_the_message_and_whether_it_was_pushed() {
    let t = fixture();
    let d = t.path();
    let info = fm_git::head_info(d).unwrap().expect("a commit");
    assert_eq!(info.message, "init");
    assert!(!info.pushed);
    let remote = tempfile::tempdir().unwrap();
    git(remote.path(), &["init", "-q", "--bare", "-b", "main"]);
    git(
        d,
        &["remote", "add", "origin", remote.path().to_str().unwrap()],
    );
    git(d, &["push", "-q", "-u", "origin", "main"]);
    assert!(fm_git::head_info(d).unwrap().unwrap().pushed);

    let empty = tempfile::tempdir().unwrap();
    git(empty.path(), &["init", "-q", "-b", "main"]);
    assert_eq!(fm_git::head_info(empty.path()).unwrap(), None);
}

fn run_git(d: &Path, args: &[&str], stdin: Option<&[u8]>) -> fm_git::exec::Output {
    let args: Vec<String> = args.iter().map(|a| (*a).to_string()).collect();
    fm_git::exec::run(&fm_git::exec::Run {
        root: d,
        args: &args,
        stdin,
        timeout: std::time::Duration::from_secs(20),
        cancel: &[],
        on_line: None,
    })
    .unwrap()
}

#[test]
fn exec_stages_hostile_names_literally_and_commits_from_stdin() {
    let t = fixture();
    let d = t.path();
    let hostile = "--force; rm -rf ~";
    std::fs::write(d.join(hostile), "x").unwrap();
    // A glob that would match `other.rs`; `*` cannot be in a Windows file name, brackets can.
    let glob = "[o]ther.rs";
    std::fs::write(d.join(glob), "x").unwrap();
    std::fs::write(d.join("other.rs"), "x").unwrap();
    let paths = vec![hostile.to_string(), glob.to_string()];
    let args = fm_git::exec::with_paths(&["add"], &paths).unwrap();
    let out = fm_git::exec::run(&fm_git::exec::Run {
        root: d,
        args: &args,
        stdin: None,
        timeout: std::time::Duration::from_secs(20),
        cancel: &[],
        on_line: None,
    })
    .unwrap();
    assert!(out.success(), "{}", out.message());
    let s = status_of(d);
    assert_eq!(change(&s, hostile).staged, Some(Mark::Added));
    assert_eq!(
        change(&s, glob).staged,
        Some(Mark::Added),
        "no glob expansion"
    );
    assert_eq!(
        change(&s, "other.rs").staged,
        None,
        "the glob must not match other files"
    );

    let out = run_git(
        d,
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-q",
            "-F",
            "-",
        ],
        Some(b"Subject line\n\nbody\n"),
    );
    assert!(out.success(), "{}", out.message());
    assert_eq!(
        fm_git::head_info(d).unwrap().unwrap().message,
        "Subject line\n\nbody"
    );
}

#[test]
fn exec_reports_failures_timeouts_and_cancellation() {
    let t = fixture();
    let d = t.path();
    let out = run_git(d, &["rev-parse", "--verify", "nope"], None);
    assert!(!out.success() && !out.message().is_empty());

    // A hook that never ends is killed at the timeout.
    let hook = d.join(".git/hooks/pre-commit");
    std::fs::write(&hook, "#!/bin/sh\nsleep 30\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(d.join("z.txt"), "z").unwrap();
        git(d, &["add", "z.txt"]);
        let args: Vec<String> = ["commit", "-q", "-m", "z"].map(String::from).to_vec();
        let started = std::time::Instant::now();
        let out = fm_git::exec::run(&fm_git::exec::Run {
            root: d,
            args: &args,
            stdin: None,
            timeout: std::time::Duration::from_millis(400),
            cancel: &[],
            on_line: None,
        })
        .unwrap();
        assert!(out.timed_out && out.code.is_none());
        assert!(started.elapsed() < std::time::Duration::from_secs(10));

        let stop = std::sync::atomic::AtomicBool::new(true);
        let out = fm_git::exec::run(&fm_git::exec::Run {
            root: d,
            args: &args,
            stdin: None,
            timeout: std::time::Duration::from_secs(20),
            cancel: &[&stop],
            on_line: None,
        })
        .unwrap();
        assert!(out.cancelled);
    }
}

#[test]
fn a_hook_failure_is_visible_and_makes_no_commit() {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let t = fixture();
        let d = t.path();
        let hook = d.join(".git/hooks/pre-commit");
        std::fs::write(&hook, "#!/bin/sh\necho 'lint failed' >&2\nexit 1\n").unwrap();
        std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(d.join("z.txt"), "z").unwrap();
        git(d, &["add", "z.txt"]);
        let out = run_git(
            d,
            &[
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "commit",
                "-q",
                "-F",
                "-",
            ],
            Some(b"nope"),
        );
        assert!(!out.success());
        assert!(out.message().contains("lint failed"), "{}", out.message());
        assert_eq!(fm_git::head_info(d).unwrap().unwrap().message, "init");
    }
}

#[test]
fn ignored_entries_are_listed_with_the_rule_that_ignores_them() {
    let t = fixture();
    let d = t.path();
    std::fs::write(d.join(".gitignore"), "# build output\n/target/\n*.log\n").unwrap();
    std::fs::create_dir_all(d.join("target/debug")).unwrap();
    for i in 0..50 {
        std::fs::write(d.join(format!("target/debug/f{i}")), "x").unwrap();
    }
    std::fs::write(d.join("src/debug.log"), "l").unwrap();
    let s = status_of(d);
    // The ignored folder is one entry; the log file is listed itself.
    let paths: Vec<&str> = s.ignored.iter().map(|c| &*c.path).collect();
    assert_eq!(paths, ["src/debug.log", "target"]);
    assert!(s.ignored.iter().any(|c| &*c.path == "target" && c.folder));
    assert!(!s.ignored_truncated);
    let log = s.ignore_rule("src/debug.log").expect("rule");
    assert_eq!((log.pattern.as_str(), log.line), ("*.log", 3));
    assert_eq!(log.source.as_deref(), Some(d.join(".gitignore").as_path()));
    let target = s.ignore_rule("target").expect("rule");
    assert_eq!((target.pattern.as_str(), target.line), ("/target/", 2));
    // Inside an ignored folder, the folder's entry answers.
    assert_eq!(
        s.ignored_entry("target/debug/f1").map(|c| &*c.path),
        Some("target")
    );
    assert!(s.ignored_entry("src/other.rs").is_none());
}

fn find<'a>(s: &'a fm_git::RepoStatus, path: &str) -> Option<&'a fm_git::Change> {
    s.changes.iter().find(|c| &*c.path == path)
}

#[test]
fn a_file_moved_outside_git_is_one_rename_from_its_old_path() {
    let t = fixture();
    let d = t.path();
    std::fs::write(
        d.join("LICENSE"),
        "Permission is granted to anyone.\n".repeat(20),
    )
    .unwrap();
    git(d, &["add", "LICENSE"]);
    git(d, &["commit", "-q", "-m", "licence"]);
    std::fs::create_dir(d.join("docs")).unwrap();
    std::fs::rename(d.join("LICENSE"), d.join("docs/LICENSE")).unwrap();

    let s = fm_git::status(d).unwrap();
    let moved = find(&s, "docs/LICENSE").expect("moved entry");
    assert_eq!(moved.unstaged, Some(Mark::Renamed));
    assert_eq!(moved.staged, None);
    assert_eq!(moved.from.as_deref(), Some("LICENSE"));
    assert!(
        find(&s, "LICENSE").is_none(),
        "no deletion row: {:?}",
        s.changes
    );
    assert_eq!(s.mark("docs/LICENSE"), Some(Mark::Renamed));
}

#[test]
fn a_moved_and_edited_file_still_pairs_but_unrelated_files_do_not() {
    let t = fixture();
    let d = t.path();
    let body: String = (0..40)
        .map(|i| format!("line {i} of the module\n"))
        .collect();
    std::fs::write(d.join("old.rs"), &body).unwrap();
    std::fs::write(d.join("other.txt"), "alpha beta gamma delta\n".repeat(10)).unwrap();
    git(d, &["add", "."]);
    git(d, &["commit", "-q", "-m", "more"]);
    std::fs::remove_file(d.join("old.rs")).unwrap();
    std::fs::write(d.join("new.rs"), body.replace("line 3 ", "row 3 ")).unwrap();
    std::fs::remove_file(d.join("other.txt")).unwrap();
    std::fs::write(
        d.join("fresh.txt"),
        "0123456789 completely different\n".repeat(10),
    )
    .unwrap();

    let s = fm_git::status(d).unwrap();
    let moved = find(&s, "new.rs").expect("moved entry");
    assert_eq!(moved.unstaged, Some(Mark::Renamed));
    assert_eq!(moved.from.as_deref(), Some("old.rs"));
    assert!(find(&s, "old.rs").is_none());
    assert_eq!(s.mark("other.txt"), Some(Mark::Removed));
    assert_eq!(s.mark("fresh.txt"), Some(Mark::Untracked));
    assert_eq!(find(&s, "fresh.txt").and_then(|c| c.from.clone()), None);
}
