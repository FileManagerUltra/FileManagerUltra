//! Permission and owner changes, optionally for everything inside a folder.
//!
//! The walk never follows symbolic links: a link's own owner is changed (`lchown`) but its
//! target is left alone, and permission changes skip links (they have no mode of their own
//! on Linux). It is bounded in depth and entries, reports each failure and stops when
//! cancelled. A recursive permission change gives execute bits only to files that were
//! executable already (`chmod`'s capital `X`), so plain files do not all become programs.

use fm_vfs::{EntryKind, FmError, OwnerChange, Vfs, VfsUri};

use crate::TransferProgress;
use crate::ctx::{Backends, OpCtx, OpReport, Progress};

/// Deepest folder level a recursive change walks.
pub const MAX_DEPTH: usize = 256;
/// Most items one recursive change touches.
pub const MAX_ITEMS: u64 = 5_000_000;

/// The mode a file inside a recursively changed folder gets, like `chmod`'s capital `X`: a
/// file that was executable for anyone gets `mode` with its execute bits, any other file
/// gets `mode` without them.
pub fn file_mode(mode: u32, old: u32) -> u32 {
    if old & 0o111 != 0 {
        mode
    } else {
        mode & !0o111
    }
}

/// Set the permission bits of `sources` (and everything inside folders when `recursive`).
pub fn set_permissions(
    backends: &dyn Backends,
    sources: &[VfsUri],
    mode: u32,
    recursive: bool,
    ctx: &mut OpCtx,
) -> OpReport {
    let mode = mode & 0o7777;
    apply(
        backends,
        sources,
        recursive,
        ctx,
        &mut |vfs, uri, kind, old, inside| match kind {
            // A link has no mode of its own: never change its target through it.
            EntryKind::Symlink { .. } => Ok(false),
            // The chosen items get the mode exactly; files inside a folder by the X rule.
            EntryKind::File if inside => {
                let wanted = old.map_or(mode, |old| file_mode(mode, old));
                vfs.set_permissions(uri, wanted).map(|()| true)
            }
            _ => vfs.set_permissions(uri, mode).map(|()| true),
        },
    )
}

/// Change the owner and/or group of `sources` (and everything inside folders when
/// `recursive`); links are changed themselves, never followed.
pub fn set_owner(
    backends: &dyn Backends,
    sources: &[VfsUri],
    change: &OwnerChange,
    recursive: bool,
    ctx: &mut OpCtx,
) -> OpReport {
    if change.is_empty() {
        let mut report = OpReport::default();
        for uri in sources {
            report.failed.push((
                uri.clone(),
                FmError::InvalidParams("nothing to change".into()),
            ));
        }
        return report;
    }
    apply(
        backends,
        sources,
        recursive,
        ctx,
        &mut |vfs, uri, _, _, _| vfs.set_owner(uri, change).map(|()| true),
    )
}

/// `change(vfs, uri, kind, old_mode, inside_a_chosen_folder) -> Ok(applied)`.
type Change<'a> =
    dyn FnMut(&dyn Vfs, &VfsUri, &EntryKind, Option<u32>, bool) -> Result<bool, FmError> + 'a;

fn apply(
    backends: &dyn Backends,
    sources: &[VfsUri],
    recursive: bool,
    ctx: &mut OpCtx,
    change: &mut Change<'_>,
) -> OpReport {
    let mut report = OpReport::default();
    let mut seen: u64 = 0;
    for root in sources {
        let vfs = match backends.vfs(root) {
            Ok(v) => v,
            Err(e) => {
                report.failed.push((root.clone(), e));
                continue;
            }
        };
        let entry = match vfs.stat(root) {
            Ok(e) => e,
            Err(e) => {
                report.failed.push((root.clone(), e));
                continue;
            }
        };
        // The item itself first; a folder's contents after (a folder made unreadable by the
        // change is reported, not silently skipped).
        let mut stack = vec![(root.clone(), entry.kind, entry.permissions, 0usize)];
        while let Some((uri, kind, old, depth)) = stack.pop() {
            if ctx.cancel.is_cancelled() {
                report.cancelled = true;
                return report;
            }
            seen += 1;
            (ctx.on_progress)(&Progress {
                bytes: TransferProgress::default(),
                items: TransferProgress {
                    done: seen,
                    total: 0,
                },
                current: uri.file_name().unwrap_or("").to_string(),
                ..Progress::default()
            });
            match change(vfs.as_ref(), &uri, &kind, old, depth > 0) {
                Ok(true) => report.done += 1,
                Ok(false) => report.skipped += 1,
                Err(e) => report.failed.push((uri.clone(), e)),
            }
            if !recursive || kind != EntryKind::Dir {
                continue;
            }
            if depth + 1 >= MAX_DEPTH || seen >= MAX_ITEMS {
                report.failed.push((
                    uri.clone(),
                    FmError::InvalidParams("too deep or too many items; stopped here".into()),
                ));
                continue;
            }
            match vfs.read_dir(&uri) {
                Ok(children) => stack.extend(
                    children
                        .into_iter()
                        .map(|c| (c.uri, c.kind, c.permissions, depth + 1)),
                ),
                Err(e) => report.failed.push((uri.clone(), e)),
            }
        }
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_keep_their_own_execute_bits() {
        assert_eq!(file_mode(0o755, 0o644), 0o644);
        assert_eq!(file_mode(0o755, 0o700), 0o755);
        assert_eq!(file_mode(0o750, 0o755), 0o750);
        assert_eq!(file_mode(0o644, 0o755), 0o644, "the new mode clears x");
        assert_eq!(file_mode(0o4755, 0o100), 0o4755);
        assert_eq!(file_mode(0o4755, 0o600), 0o4644);
    }
}
