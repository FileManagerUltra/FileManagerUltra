//! Delete pipelines: trash (the default) and confirmed permanent delete.

use fm_vfs::{EntryKind, FmError, VfsUri};

use crate::ctx::{Backends, ItemEvent, OpCtx, OpReport};
use crate::plan::PlanLimits;
use crate::trash::trash_local;

/// Move each source to the platform trash. A failure on one item is reported and the job
/// continues; nothing is ever deleted permanently here.
pub fn trash_items(sources: &[VfsUri], ctx: &mut OpCtx<'_>) -> OpReport {
    let mut report = OpReport::default();
    let mut progress = crate::ctx::Progress::default();
    progress.items.total = sources.len() as u64;
    (ctx.on_progress)(&progress);
    for src in sources {
        if ctx.cancel.is_cancelled() {
            report.cancelled = true;
            break;
        }
        progress.current = src.file_name().unwrap_or_default().to_string();
        // The contents are listed before the folder goes, or they could not be read.
        let inside = if ctx.on_item.is_some() {
            list_local_tree(src)
        } else {
            Vec::new()
        };
        match trash_local(src) {
            Ok(()) => {
                report.done += 1;
                report.trashed.push(src.clone());
                ctx.item(ItemEvent::Trashed(src));
                for (uri, note) in &inside {
                    match note {
                        Some(note) => ctx.item(ItemEvent::Note(note)),
                        None => ctx.item(ItemEvent::Trashed(uri)),
                    }
                }
            }
            Err(e) => {
                ctx.item(ItemEvent::Failed(src, &e.to_string()));
                report.failed.push((src.clone(), e));
            }
        }
        progress.items.done += 1;
        (ctx.on_progress)(&progress);
    }
    report
}

/// Permanently remove the sources, bottom-up through `Vfs::remove`. Symlinks are removed as
/// links and never followed. Callers must have confirmed with the user first.
pub fn delete_permanent(
    backends: &dyn Backends,
    sources: &[VfsUri],
    ctx: &mut OpCtx<'_>,
) -> Result<OpReport, FmError> {
    let limits = PlanLimits::default();
    // Each source with everything in it, bottom-up.
    let mut trees: Vec<Vec<VfsUri>> = Vec::new();
    let mut listed = 0;
    for src in sources {
        if src.file_name().is_none() {
            return Err(FmError::InvalidParams(
                "cannot delete a filesystem root".into(),
            ));
        }
        let mut order = Vec::new();
        collect_post_order(backends, src, 0, limits, &mut order)?;
        listed += order.len();
        if listed > limits.max_items {
            return Err(FmError::InvalidParams(
                "selection too large or too deeply nested to delete".into(),
            ));
        }
        trees.push(order);
    }
    let mut report = OpReport::default();
    let mut progress = crate::ctx::Progress::default();
    progress.items.total = listed as u64;
    (ctx.on_progress)(&progress);
    for tree in trees {
        if ctx.cancel.is_cancelled() {
            report.cancelled = true;
            break;
        }
        // A folder with contents goes in one step where the backend offers it; item by
        // item otherwise, or after that step failed (what is left).
        if let [.., root] = tree.as_slice()
            && tree.len() > 1
        {
            progress.current = root.file_name().unwrap_or_default().to_string();
            (ctx.on_progress)(&progress);
            let whole = backends
                .vfs(root)
                .ok()
                .and_then(|vfs| vfs.remove_tree(root));
            if let Some(Ok(())) = whole {
                for uri in &tree {
                    report.done += 1;
                    ctx.item(ItemEvent::Deleted(uri));
                }
                progress.items.done += tree.len() as u64;
                (ctx.on_progress)(&progress);
                continue;
            }
        }
        for uri in tree {
            if ctx.cancel.is_cancelled() {
                report.cancelled = true;
                break;
            }
            progress.current = uri.file_name().unwrap_or_default().to_string();
            match backends.vfs(&uri).and_then(|vfs| vfs.remove(&uri)) {
                Ok(()) | Err(FmError::NotFound(_)) => {
                    report.done += 1;
                    ctx.item(ItemEvent::Deleted(&uri));
                }
                Err(e) => {
                    ctx.item(ItemEvent::Failed(&uri, &e.to_string()));
                    report.failed.push((uri, e));
                }
            }
            progress.items.done += 1;
            (ctx.on_progress)(&progress);
        }
    }
    Ok(report)
}

/// Most items listed inside a trashed folder.
const MAX_TRASH_LISTING: usize = 2000;

/// What a trashed local folder held, for the job log: every descendant (links are not
/// followed), cut after [`MAX_TRASH_LISTING`] with a closing remark. Empty for a file.
fn list_local_tree(root: &VfsUri) -> Vec<(VfsUri, Option<String>)> {
    let mut out: Vec<(VfsUri, Option<String>)> = Vec::new();
    let mut stack = vec![root.clone()];
    while let Some(dir) = stack.pop() {
        let Some(path) = dir.local_path() else {
            continue;
        };
        let Ok(read) = std::fs::read_dir(&path) else {
            continue;
        };
        for entry in read.flatten() {
            if out.len() >= MAX_TRASH_LISTING {
                out.push((
                    root.clone(),
                    Some("… more items inside were not listed".into()),
                ));
                return out;
            }
            let Ok(child) = dir.join(&entry.file_name().to_string_lossy()) else {
                continue;
            };
            let is_dir = entry.file_type().is_ok_and(|t| t.is_dir());
            out.push((child.clone(), None));
            if is_dir {
                stack.push(child);
            }
        }
    }
    out
}

fn collect_post_order(
    backends: &dyn Backends,
    uri: &VfsUri,
    depth: usize,
    limits: PlanLimits,
    out: &mut Vec<VfsUri>,
) -> Result<(), FmError> {
    if depth > limits.max_depth || out.len() >= limits.max_items {
        return Err(FmError::InvalidParams(
            "selection too large or too deeply nested to delete".into(),
        ));
    }
    let vfs = backends.vfs(uri)?;
    if matches!(vfs.stat(uri)?.kind, EntryKind::Dir) {
        for child in vfs.read_dir(uri)? {
            collect_post_order(backends, &child.uri, depth + 1, limits, out)?;
        }
    }
    out.push(uri.clone());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ConflictPolicy;
    use crate::ctx::{Choice, Decision, SingleBackend};
    use fm_testkit::MemFs;
    use std::sync::Arc;

    fn uri(s: &str) -> VfsUri {
        VfsUri::parse(s).expect("uri")
    }

    #[test]
    fn a_folder_listing_names_every_descendant() {
        let dir = std::env::temp_dir().join(format!("fm-trash-list-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("a/b")).expect("mkdir");
        std::fs::write(dir.join("a/one.txt"), b"1").expect("write");
        std::fs::write(dir.join("a/b/two.txt"), b"2").expect("write");
        // `C:\Users\…` on Windows becomes `/C:/Users/…`.
        let path = dir.to_string_lossy().replace('\\', "/");
        let path = if path.starts_with('/') {
            path
        } else {
            format!("/{path}")
        };
        let root = uri(&format!("file://{path}"));
        let mut names: Vec<String> = list_local_tree(&root)
            .into_iter()
            .map(|(u, note)| {
                assert!(note.is_none());
                u.path_str()
                    .rsplit('/')
                    .next()
                    .unwrap_or_default()
                    .to_string()
            })
            .collect();
        names.sort();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(names, ["a", "b", "one.txt", "two.txt"]);
    }

    fn ctx_run<T>(f: impl FnOnce(&mut OpCtx<'_>) -> T) -> T {
        let mut progress = |_: &crate::ctx::Progress| {};
        let mut conflict = |_: &crate::ctx::Conflict| Decision {
            choice: Choice::Cancel,
            apply_to_all: false,
        };
        let mut ctx = OpCtx::new(ConflictPolicy::Ask, &mut progress, &mut conflict);
        f(&mut ctx)
    }

    #[test]
    fn permanent_delete_removes_a_tree_bottom_up() {
        let fs = MemFs::new();
        fs.put_str("/d/a/b/f.txt", b"1").expect("put");
        fs.put_str("/d/a/g.txt", b"2").expect("put");
        fs.put_str("/keep.txt", b"3").expect("put");
        let b = SingleBackend(Arc::new(fs.clone()));
        let report = ctx_run(|ctx| delete_permanent(&b, &[uri("/d")], ctx)).expect("delete");
        assert!(report.is_clean());
        assert_eq!(report.done, 5);
        assert!(report.trashed.is_empty());
        assert!(!fs.exists(&uri("/d")));
        assert!(fs.exists(&uri("/keep.txt")));
    }

    /// A backend that removes whole folders in one step, or refuses to.
    struct Trees {
        fs: MemFs,
        refuse: bool,
        calls: std::sync::atomic::AtomicUsize,
    }

    impl fm_vfs::Vfs for Trees {
        fn scheme(&self) -> fm_vfs::Scheme {
            self.fs.scheme()
        }
        fn read_dir(&self, uri: &VfsUri) -> Result<Vec<fm_vfs::Entry>, FmError> {
            self.fs.read_dir(uri)
        }
        fn stat(&self, uri: &VfsUri) -> Result<fm_vfs::Entry, FmError> {
            self.fs.stat(uri)
        }
        fn open_read(&self, uri: &VfsUri) -> Result<Box<dyn std::io::Read + Send>, FmError> {
            self.fs.open_read(uri)
        }
        fn open_write(
            &self,
            uri: &VfsUri,
            opts: fm_vfs::WriteOpts,
        ) -> Result<Box<dyn std::io::Write + Send>, FmError> {
            self.fs.open_write(uri, opts)
        }
        fn create_dir(&self, uri: &VfsUri) -> Result<(), FmError> {
            self.fs.create_dir(uri)
        }
        fn remove(&self, uri: &VfsUri) -> Result<(), FmError> {
            self.fs.remove(uri)
        }
        fn remove_tree(&self, uri: &VfsUri) -> Option<Result<(), FmError>> {
            self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if self.refuse {
                return Some(Err(FmError::Unsupported("not today")));
            }
            let mut order = Vec::new();
            let b = SingleBackend(Arc::new(self.fs.clone()));
            if let Err(e) = collect_post_order(&b, uri, 0, PlanLimits::default(), &mut order) {
                return Some(Err(e));
            }
            Some(order.iter().try_for_each(|u| self.fs.remove(u)))
        }
        fn rename(&self, from: &VfsUri, to: &VfsUri) -> Result<(), FmError> {
            self.fs.rename(from, to)
        }
        fn same_device(&self, a: &VfsUri, b: &VfsUri) -> bool {
            self.fs.same_device(a, b)
        }
        fn space(&self, uri: &VfsUri) -> Result<Option<fm_vfs::SpaceInfo>, FmError> {
            self.fs.space(uri)
        }
    }

    #[test]
    fn a_folder_goes_in_one_step_where_the_backend_offers_it() {
        for refuse in [false, true] {
            let fs = MemFs::new();
            fs.put_str("/d/a/b/f.txt", b"1").expect("put");
            fs.put_str("/d/a/g.txt", b"2").expect("put");
            fs.put_str("/one.txt", b"3").expect("put");
            fs.put_str("/keep.txt", b"4").expect("put");
            let trees = Arc::new(Trees {
                fs: fs.clone(),
                refuse,
                calls: std::sync::atomic::AtomicUsize::new(0),
            });
            let b = SingleBackend(trees.clone());
            let report = ctx_run(|ctx| delete_permanent(&b, &[uri("/d"), uri("/one.txt")], ctx))
                .expect("delete");
            assert!(report.is_clean(), "refuse {refuse}");
            assert_eq!(report.done, 6, "every item counted, refuse {refuse}");
            // Only the folder is offered; a single file goes the usual way.
            assert_eq!(trees.calls.load(std::sync::atomic::Ordering::SeqCst), 1);
            assert!(!fs.exists(&uri("/d")) && !fs.exists(&uri("/one.txt")));
            assert!(fs.exists(&uri("/keep.txt")));
        }
    }

    #[test]
    fn roots_are_refused() {
        let b = SingleBackend(Arc::new(MemFs::new()));
        let got = ctx_run(|ctx| delete_permanent(&b, &[uri("/")], ctx));
        assert!(matches!(got, Err(FmError::InvalidParams(_))));
    }

    #[test]
    fn trash_failure_never_deletes() {
        let remote = uri("smb://nas/share/f.txt");
        let report = ctx_run(|ctx| trash_items(std::slice::from_ref(&remote), ctx));
        assert_eq!(report.failed.len(), 1);
        assert!(matches!(report.failed[0].1, FmError::Unsupported(_)));
        assert!(report.trashed.is_empty());
    }
}
