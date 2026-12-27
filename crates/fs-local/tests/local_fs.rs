//! Tempdir round-trip suite for the local backend (capability `local-backend`).

use std::fs;
use std::io::{Read, Write};

use fm_fs_local::LocalFs;
#[cfg(unix)]
use fm_vfs::EntryKind;
use fm_vfs::{FmError, Vfs, VfsUri, WriteOpts};

#[allow(clippy::expect_used)] // test helpers
fn uri(path: &std::path::Path) -> VfsUri {
    // The raw OS path form (`/tmp/x`, `C:\Users\x`) parses on every platform.
    VfsUri::parse(&path.to_string_lossy()).expect("tempdir uri parses")
}

#[allow(clippy::expect_used)] // test helpers
fn tempdir() -> tempfile::TempDir {
    tempfile::tempdir().expect("tempdir")
}

#[test]
fn full_trait_walk_over_a_nested_tree() {
    let tmp = tempdir();
    let root = tmp.path();
    fs::create_dir(root.join("docs")).expect("mkdir docs");
    fs::create_dir(root.join("docs/2026")).expect("mkdir nested");
    fs::write(root.join("docs/readme.txt"), b"hello").expect("write");
    fs::write(root.join("docs/2026/log.bin"), vec![0u8; 1024]).expect("write");
    let fs_ = LocalFs::new();

    let root_uri = uri(root);
    let mut entries = fs_.read_dir(&root_uri).expect("read root");
    entries.sort_by(|a, b| a.name.cmp(&b.name));
    let names: Vec<_> = entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, vec!["docs"]);
    assert!(entries[0].is_dir());

    let docs_uri = root_uri.join("docs").expect("join");
    let mut docs = fs_.read_dir(&docs_uri).expect("read docs");
    docs.sort_by(|a, b| a.name.cmp(&b.name));
    assert_eq!(docs.len(), 2);
    assert!(docs[0].is_dir()); // 2026 first (dirs_first is the engine's job; here it's raw)
    assert!(docs[1].is_file());

    // stat: file with size and mtime
    let file_uri = docs_uri.join("readme.txt").expect("join");
    let st = fs_.stat(&file_uri).expect("stat file");
    assert!(st.is_file());
    assert_eq!(st.size, Some(5));
    assert!(st.modified.is_some());
    assert!(st.permissions.is_some() || cfg!(windows));

    // open_read
    let mut r = fs_.open_read(&file_uri).expect("open read");
    let mut buf = String::new();
    r.read_to_string(&mut buf).expect("read");
    assert_eq!(buf, "hello");

    // open_write append + truncate
    let mut w = fs_
        .open_write(
            &file_uri,
            WriteOpts {
                create: false,
                truncate: false,
                append: true,
                size: None,
            },
        )
        .expect("append");
    w.write_all(b" world").expect("append write");
    drop(w);
    let mut r2 = fs_.open_read(&file_uri).expect("reopen");
    let mut buf2 = String::new();
    r2.read_to_string(&mut buf2).expect("read");
    assert_eq!(buf2, "hello world");

    let mut w2 = fs_
        .open_write(&file_uri, WriteOpts::default())
        .expect("trunc");
    w2.write_all(b"x").expect("write");
    w2.flush().expect("flush");
    drop(w2);
    assert_eq!(fs_.stat(&file_uri).expect("stat").size, Some(1));

    // open_write create
    let new_uri = docs_uri.join("created.txt").expect("join");
    let mut w3 = fs_
        .open_write(
            &new_uri,
            WriteOpts {
                create: true,
                truncate: true,
                append: false,
                size: None,
            },
        )
        .expect("create");
    w3.write_all(b"new").expect("write");
    drop(w3);
    assert!(fs_.stat(&new_uri).expect("stat new").is_file());

    // create_dir
    let fresh = docs_uri.join("fresh").expect("join");
    fs_.create_dir(&fresh).expect("mkdir");
    assert!(fs_.stat(&fresh).expect("stat fresh").is_dir());

    // rename file
    let renamed = docs_uri.join("renamed.txt").expect("join");
    fs_.rename(&file_uri, &renamed).expect("rename");
    assert!(fs_.stat(&file_uri).is_err());
    assert!(fs_.stat(&renamed).expect("stat renamed").is_file());

    // remove file, then the now-empty dir
    fs_.remove(&renamed).expect("remove file");
    fs_.remove(&fresh).expect("remove empty dir");

    // space (best-effort: Some on Linux, None tolerated elsewhere)
    let sp = fs_.space(&root_uri).expect("space must not error");
    if let Some(info) = sp {
        assert!(info.total >= info.available);
    }

    assert!(fs_.same_device(&root_uri, &docs_uri));
    let missing = root_uri.join("missing").expect("join");
    assert!(!fs_.same_device(&missing, &docs_uri), "undecidable");
}

#[test]
fn typed_errors_for_the_common_mistakes() {
    let tmp = tempdir();
    let root = tmp.path();
    let fs_ = LocalFs::new();
    let root_uri = uri(root);

    // missing path
    let missing = root_uri.join("nope").expect("join");
    assert!(matches!(fs_.stat(&missing), Err(FmError::NotFound(_))));
    assert!(matches!(fs_.read_dir(&missing), Err(FmError::NotFound(_))));

    // file where a directory is expected
    let file = root_uri.join("f.txt").expect("join");
    fs_.open_write(&file, WriteOpts::default())
        .expect("create file");
    assert!(matches!(
        fs_.read_dir(&file),
        Err(FmError::NotADirectory(_))
    ));

    // non-empty directory removal
    let dir = root_uri.join("d").expect("join");
    fs_.create_dir(&dir).expect("mkdir");
    let inner = dir.join("inner.txt").expect("join");
    fs_.open_write(&inner, WriteOpts::default())
        .expect("create inner");
    assert!(matches!(fs_.remove(&dir), Err(FmError::NotEmpty(_))));
    fs_.remove(&inner).expect("remove inner");
    fs_.remove(&dir).expect("remove now-empty dir");

    // rename dir onto an existing *non-empty* dir → typed error (ENOTEMPTY)
    let a = root_uri.join("a").expect("join");
    let b = root_uri.join("b").expect("join");
    fs::create_dir(root.join("a")).expect("mkdir a");
    fs::write(root.join("a/x"), b"x").expect("write x");
    fs::create_dir(root.join("b")).expect("mkdir b");
    fs::write(root.join("b/y"), b"y").expect("write y");
    assert!(fs_.rename(&a, &b).is_err());

    // vanished between read_dir and stat
    let ghost = root_uri.join("ghost.txt").expect("join");
    fs::write(root.join("ghost.txt"), b"g").expect("write");
    fs_.read_dir(&root_uri).expect("read");
    fs::remove_file(root.join("ghost.txt")).expect("unlink");
    assert!(matches!(fs_.stat(&ghost), Err(FmError::NotFound(_))));
}

#[cfg(unix)]
#[test]
fn permission_denied_is_typed_when_not_root() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempdir();
    let root = tmp.path();
    let locked = root.join("locked");
    fs::create_dir(&locked).expect("mkdir");
    fs::write(locked.join("f"), b"x").expect("write");
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).expect("chmod");
    let fs_ = LocalFs::new();
    let err = fs_.read_dir(&uri(&locked));
    // Root bypasses mode bits; the assertion only holds for a real user.
    if err.is_ok() {
        let _ = fs::set_permissions(&locked, fs::Permissions::from_mode(0o755));
        eprintln!("skipping: running with privileges that ignore mode bits");
        return;
    }
    assert!(matches!(err, Err(FmError::PermissionDenied(_))), "{err:?}");
    let _ = fs::set_permissions(&locked, fs::Permissions::from_mode(0o755));
}

#[test]
fn writable_asks_the_platform_and_leaves_the_file_alone() {
    let tmp = tempdir();
    let file = tmp.path().join("notes.txt");
    fs::write(&file, b"keep").expect("write");
    let fs_ = LocalFs::new();
    assert_eq!(fs_.writable(&uri(&file)), Some(true));
    assert_eq!(
        fs::read(&file).expect("read"),
        b"keep",
        "probe never truncates"
    );
    assert_eq!(fs_.writable(&uri(&tmp.path().join("gone"))), None);
    assert_eq!(
        fs_.writable(&uri(tmp.path())),
        None,
        "folders are not probed"
    );

    let mut perms = fs::metadata(&file).expect("meta").permissions();
    perms.set_readonly(true);
    fs::set_permissions(&file, perms.clone()).expect("read-only");
    let got = fs_.writable(&uri(&file));
    #[allow(clippy::permissions_set_readonly_false)]
    perms.set_readonly(false);
    let _ = fs::set_permissions(&file, perms);
    // Root bypasses mode bits; the assertion only holds for a real user.
    if got == Some(true) && cfg!(unix) {
        eprintln!("skipping: running with privileges that ignore mode bits");
        return;
    }
    assert_eq!(got, Some(false));
}

#[cfg(unix)]
#[test]
fn special_files_report_other_and_are_never_regular() {
    // /dev/null is a char device on every unix.
    let dev_null = VfsUri::parse("file:///dev/null").expect("static uri");
    let fs_ = LocalFs::new();
    let st = fs_.stat(&dev_null).expect("stat /dev/null");
    assert_eq!(st.kind, EntryKind::Other);
    assert!(!st.is_file());
    assert!(!st.is_dir());
}

#[test]
fn over_the_entry_cap_fails_actionably() {
    let tmp = tempdir();
    let root = tmp.path();
    for i in 0..4 {
        fs::write(root.join(format!("f{i}.txt")), b"x").expect("write");
    }
    let fs_ = LocalFs::with_max_entries(3);
    let err = fs_.read_dir(&uri(root)).expect_err("must cap");
    let msg = err.to_string();
    assert!(msg.contains("too large"), "{msg}");
    assert!(msg.contains('3'), "{msg}");
    // under the cap it succeeds
    let ok = LocalFs::with_max_entries(4).read_dir(&uri(root));
    assert!(ok.is_ok());
}

/// Create a file whose name is not UTF-8. `false` where the file system refuses such
/// names (macOS: APFS and HFS+ require UTF-8, "Illegal byte sequence"); elsewhere a
/// failure is a real one.
#[cfg(unix)]
#[allow(clippy::expect_used)]
fn write_bytes_name(path: &std::path::Path, data: &[u8]) -> bool {
    let written = fs::write(path, data);
    if cfg!(target_os = "macos")
        && let Err(err) = &written
    {
        eprintln!("skipped: the file system refuses names that are not UTF-8 ({err})");
        return false;
    }
    written.expect("write a name that is not UTF-8");
    true
}

#[cfg(unix)]
#[test]
fn non_utf8_names_render_lossily_without_panic() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    let tmp = tempdir();
    let root = tmp.path();
    let weird = OsStr::from_bytes(b"bad\xff.txt");
    if !write_bytes_name(&root.join(weird), b"x") {
        return;
    }
    let fs_ = LocalFs::new();
    let entries = fs_.read_dir(&uri(root)).expect("read");
    assert_eq!(entries.len(), 1);
    assert!(entries[0].name.contains("bad"), "{}", entries[0].name);
    assert!(!entries[0].name.contains('\u{fffd}') || entries[0].name.contains('.'));
}

#[test]
fn open_write_refuses_to_create_when_asked_not_to() {
    let tmp = tempdir();
    let root = tmp.path();
    let fs_ = LocalFs::new();
    let missing = uri(root).join("nope.bin").expect("join");
    let err = fs_.open_write(
        &missing,
        WriteOpts {
            create: false,
            truncate: true,
            append: false,
            size: None,
        },
    );
    assert!(err.is_err());
}

#[test]
fn read_write_roundtrip_through_the_trait_objects() {
    // Guards the Box<dyn Read + Send>/Write plumbing end to end.
    let tmp = tempdir();
    let root = tmp.path();
    let fs_ = LocalFs::new();
    let u = uri(root).join("blob.bin").expect("join");
    let mut w = fs_.open_write(&u, WriteOpts::default()).expect("create");
    w.write_all(b"0123456789").expect("write");
    w.flush().expect("flush");
    drop(w);
    let mut r = fs_.open_read(&u).expect("open");
    let mut all = Vec::new();
    r.read_to_end(&mut all).expect("read all");
    assert_eq!(all, b"0123456789");
}

#[cfg(unix)]
#[test]
#[allow(clippy::expect_used)]
fn create_symlink_stores_the_target_verbatim_and_never_follows_it() {
    let tmp = tempdir();
    let root = tmp.path();
    fs::write(root.join("real.txt"), b"data").expect("write");
    let fs_ = LocalFs::new();

    let link = uri(&root.join("link"));
    fs_.create_symlink("real.txt", &link).expect("create");
    fs_.create_symlink("/does/not/exist", &uri(&root.join("dangling")))
        .expect("dangling");
    assert_eq!(
        fs::read_link(root.join("link")).expect("read_link"),
        std::path::Path::new("real.txt")
    );
    assert!(matches!(
        fs_.stat(&link).expect("stat").kind,
        EntryKind::Symlink { ref target } if target == "real.txt"
    ));
    assert!(matches!(
        fs_.create_symlink("x", &link),
        Err(FmError::AlreadyExists(_))
    ));
    fs_.remove(&link).expect("remove link");
    assert!(
        root.join("real.txt").exists(),
        "removing a link keeps its target"
    );
}

#[test]
#[allow(clippy::expect_used)]
fn links_to_directories_are_flagged_openable() {
    let tmp = tempdir();
    let root = tmp.path();
    fs::create_dir(root.join("realdir")).expect("mkdir");
    fs::write(root.join("file.txt"), b"x").expect("write");
    let fs_ = LocalFs::new();
    // Skip silently where the OS refuses links (Windows without the privilege).
    if fs_
        .create_symlink("realdir", &uri(&root.join("dlink")))
        .is_err()
        || fs_
            .create_symlink("file.txt", &uri(&root.join("flink")))
            .is_err()
        || fs_
            .create_symlink("nowhere", &uri(&root.join("broken")))
            .is_err()
    {
        return;
    }
    let by_name = |n: &str| fs_.stat(&uri(&root.join(n))).expect("stat");
    assert!(by_name("dlink").link_to_dir && by_name("dlink").is_dir_like());
    assert!(!by_name("flink").link_to_dir);
    assert!(!by_name("broken").link_to_dir);
    assert!(!by_name("realdir").link_to_dir && by_name("realdir").is_dir_like());
}

#[cfg(unix)]
#[test]
#[allow(clippy::expect_used)]
fn set_permissions_changes_the_mode_but_refuses_symlinks() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempdir();
    let file = dir.path().join("run.sh");
    fs::write(&file, b"#!/bin/sh").expect("write");
    let vfs = LocalFs::new();
    vfs.set_permissions(&uri(&file), 0o100_755).expect("chmod");
    let mode = fs::metadata(&file).expect("meta").permissions().mode();
    assert_eq!(mode & 0o7777, 0o755, "file-type bits are masked off");
    assert_eq!(
        vfs.stat(&uri(&file)).expect("stat").permissions,
        Some(0o755)
    );
    let link = dir.path().join("link");
    std::os::unix::fs::symlink(&file, &link).expect("symlink");
    assert!(matches!(
        vfs.set_permissions(&uri(&link), 0o700),
        Err(FmError::Unsupported(_))
    ));
    assert!(matches!(
        vfs.set_permissions(&uri(&dir.path().join("gone")), 0o700),
        Err(FmError::NotFound(_))
    ));
}

/// Names no path can carry (a line break, an escape, bytes that are not UTF-8) are listed,
/// flagged and shown escaped, never dropped: a planted file must not hide from the listing.
#[cfg(unix)]
#[test]
fn unusable_names_are_listed_and_flagged() {
    use std::os::unix::ffi::OsStrExt;
    let tmp = tempdir();
    let root = tmp.path();
    fs::write(root.join("a\nb.txt"), b"x").expect("newline name");
    fs::write(root.join("esc\x1b[31m.txt"), b"x").expect("escape name");
    let bytes = write_bytes_name(
        &root.join(std::ffi::OsStr::from_bytes(b"bad-\xff.jpg")),
        b"xyz",
    );
    fs::write(root.join("fine.txt"), b"x").expect("plain");
    let entries = LocalFs::new().read_dir(&uri(root)).expect("read");
    assert_eq!(entries.len(), if bytes { 4 } else { 3 });
    let mut shown: Vec<_> = entries
        .iter()
        .filter(|e| e.meta.unusable.is_some())
        .map(|e| (e.display_name().to_string(), e.meta.unusable))
        .collect();
    shown.sort_by(|a, b| a.0.cmp(&b.0));
    let mut expected = vec![
        (
            "a\\nb.txt".to_string(),
            Some(fm_vfs::Unusable::ControlCharacter),
        ),
        (
            "esc\\e[31m.txt".to_string(),
            Some(fm_vfs::Unusable::ControlCharacter),
        ),
    ];
    if bytes {
        expected.insert(
            1,
            ("bad-\\xFF.jpg".to_string(), Some(fm_vfs::Unusable::NotUtf8)),
        );
    }
    assert_eq!(shown, expected);
    if bytes {
        let bad = entries
            .iter()
            .find(|e| e.meta.unusable == Some(fm_vfs::Unusable::NotUtf8))
            .expect("bad");
        assert_eq!(bad.size, Some(3), "metadata comes from the real file");
        // The row's uri never names the real file (nor a plausible other one).
        assert!(
            bad.uri
                .file_name()
                .is_some_and(|n| n.starts_with('\u{fffd}'))
        );
    }
    let fine = entries.iter().find(|e| e.name == "fine.txt").expect("fine");
    assert!(fine.meta.unusable.is_none() && fine.label.is_none());
}

#[test]
fn access_reports_what_this_user_may_do_and_changes_nothing() {
    let tmp = tempdir();
    let file = tmp.path().join("notes.txt");
    fs::write(&file, b"keep").expect("write");
    let before = fs::metadata(&file).expect("meta").modified().ok();
    let fs_ = LocalFs::new();

    let info = fs_
        .access(&uri(&file))
        .expect("access")
        .expect("local answers");
    assert_eq!(info.you.read, Some(true));
    assert_eq!(info.you.change, Some(true));
    assert_eq!(info.you.delete, Some(true));
    assert_eq!(info.you.permissions, Some(true));
    let dir = fs_
        .access(&uri(tmp.path()))
        .expect("access")
        .expect("local answers");
    assert_eq!(dir.you.read, Some(true));
    assert_eq!(dir.you.change, Some(true));
    #[cfg(windows)]
    assert!(!info.entries.is_empty(), "a temp file has access rules");

    let mut perms = fs::metadata(&file).expect("meta").permissions();
    perms.set_readonly(true);
    fs::set_permissions(&file, perms.clone()).expect("read-only");
    let locked = fs_
        .access(&uri(&file))
        .expect("access")
        .expect("local answers");
    #[allow(clippy::permissions_set_readonly_false)]
    perms.set_readonly(false);
    let _ = fs::set_permissions(&file, perms);
    assert_eq!(
        fs::read(&file).expect("read"),
        b"keep",
        "probes never write"
    );
    assert_eq!(fs::metadata(&file).expect("meta").modified().ok(), before);
    assert!(fs_.access(&uri(&tmp.path().join("gone"))).is_err());
    if locked.you.change == Some(true) && cfg!(unix) {
        eprintln!("skipping: running with privileges that ignore mode bits");
        return;
    }
    assert_eq!(locked.you.change, Some(false));
    assert_eq!(locked.you.read, Some(true));
}
