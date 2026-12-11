//! Recursive permission and owner changes on a real temp tree (Unix).
#![cfg(unix)]
#![allow(clippy::expect_used)]

use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::sync::Arc;

use fm_ops::{Choice, ConflictPolicy, Decision, OpCtx};

fn no_conflicts(_: &fm_ops::Conflict) -> Decision {
    Decision {
        choice: Choice::Cancel,
        apply_to_all: false,
    }
}
use fm_vfs::{FmError, OwnerChange, Principal, Vfs, VfsUri};

fn uri(p: &std::path::Path) -> VfsUri {
    VfsUri::parse(p.to_str().expect("utf8")).expect("uri")
}

fn local() -> impl Fn(&VfsUri) -> Result<Arc<dyn Vfs>, FmError> {
    let fs: Arc<dyn Vfs> = Arc::new(fm_fs_local::LocalFs::new());
    move |_| Ok(fs.clone())
}

fn mode(p: &std::path::Path) -> u32 {
    std::fs::symlink_metadata(p)
        .expect("meta")
        .permissions()
        .mode()
        & 0o7777
}

fn tree() -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("tmp");
    let root = dir.path().join("root");
    std::fs::create_dir_all(root.join("sub")).expect("dirs");
    std::fs::write(root.join("plain.txt"), b"x").expect("w");
    std::fs::write(root.join("sub/run.sh"), b"x").expect("w");
    std::fs::set_permissions(
        root.join("plain.txt"),
        std::fs::Permissions::from_mode(0o600),
    )
    .expect("chmod");
    std::fs::set_permissions(
        root.join("sub/run.sh"),
        std::fs::Permissions::from_mode(0o700),
    )
    .expect("chmod");
    let outside = dir.path().join("outside.txt");
    std::fs::write(&outside, b"x").expect("w");
    std::fs::set_permissions(&outside, std::fs::Permissions::from_mode(0o600)).expect("chmod");
    std::os::unix::fs::symlink(&outside, root.join("link")).expect("link");
    dir
}

#[test]
fn recursive_permissions_keep_file_execute_bits_and_skip_links() {
    let dir = tree();
    let root = dir.path().join("root");
    let (mut progress, mut conflict) = (|_: &fm_ops::Progress| {}, no_conflicts);
    let mut ctx = OpCtx::new(ConflictPolicy::Ask, &mut progress, &mut conflict);
    let report = fm_ops::set_permissions(&local(), &[uri(&root)], 0o755, true, &mut ctx);
    assert!(report.failed.is_empty(), "{:?}", report.failed);
    assert_eq!(report.done, 4, "root, sub, two files");
    assert_eq!(report.skipped, 1, "the link");
    assert_eq!(mode(&root), 0o755);
    assert_eq!(mode(&root.join("sub")), 0o755);
    assert_eq!(
        mode(&root.join("plain.txt")),
        0o644,
        "no x added to a plain file"
    );
    assert_eq!(
        mode(&root.join("sub/run.sh")),
        0o755,
        "a program stays a program"
    );
    assert_eq!(
        mode(&dir.path().join("outside.txt")),
        0o600,
        "the link target is untouched"
    );

    let report = fm_ops::set_permissions(&local(), &[uri(&root)], 0o700, false, &mut ctx);
    assert_eq!(report.done, 1);
    assert_eq!(
        mode(&root.join("sub")),
        0o755,
        "not recursive: inside unchanged"
    );
}

#[test]
fn recursive_group_change_reaches_everything_and_can_be_cancelled() {
    let dir = tree();
    let root = dir.path().join("root");
    let gid = std::fs::metadata(&root).expect("meta").gid();
    let change = OwnerChange {
        owner: None,
        group: Some(Principal::Id(gid)),
    };
    let (mut progress, mut conflict) = (|_: &fm_ops::Progress| {}, no_conflicts);
    let mut ctx = OpCtx::new(ConflictPolicy::Ask, &mut progress, &mut conflict);
    let report = fm_ops::set_owner(&local(), &[uri(&root)], &change, true, &mut ctx);
    assert!(report.failed.is_empty(), "{:?}", report.failed);
    assert_eq!(report.done, 5, "root, sub, two files and the link itself");

    let empty = fm_ops::set_owner(
        &local(),
        &[uri(&root)],
        &OwnerChange::default(),
        true,
        &mut ctx,
    );
    assert_eq!(empty.failed.len(), 1);

    ctx.cancel.cancel();
    let cancelled = fm_ops::set_owner(&local(), &[uri(&root)], &change, true, &mut ctx);
    assert!(cancelled.cancelled);
    assert_eq!(cancelled.done, 0);
}

#[test]
fn a_vanished_item_fails_alone() {
    let dir = tree();
    let gone = dir.path().join("gone");
    let root = dir.path().join("root");
    let (mut progress, mut conflict) = (|_: &fm_ops::Progress| {}, no_conflicts);
    let mut ctx = OpCtx::new(ConflictPolicy::Ask, &mut progress, &mut conflict);
    let report =
        fm_ops::set_permissions(&local(), &[uri(&gone), uri(&root)], 0o750, false, &mut ctx);
    assert_eq!(report.failed.len(), 1);
    assert_eq!(report.done, 1);
}
