//! Comparisons of large files run beside the job lanes.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use fm_layout::PaneId;

use super::{Content, Key, Outcome};

/// Together larger than this, two sides are compared off the job lane: it takes seconds, and
/// folders are read on that lane.
const LARGE: usize = 4 * 1024 * 1024;

pub(super) type Compared = Result<(Outcome, Option<crate::diff_image_cmds::ImagePair>), String>;

fn size(content: &Content) -> usize {
    match content {
        Content::Missing => 0,
        Content::Bytes(b) => b.len(),
    }
}

pub(super) fn is_large(left: &Content, right: &Content) -> bool {
    size(left) + size(right) > LARGE
}

pub(super) fn compare(left: &Content, right: &Content, ignore_eol: bool) -> Compared {
    let outcome = fm_git::diff::diff(left, right, ignore_eol).map_err(|e| e.to_string())?;
    Ok((outcome, crate::diff_image_cmds::pair(left, right)))
}

/// Comparisons of large files: one at a time, on a thread of their own.
#[derive(Clone, Default)]
pub(super) struct Large {
    running: Arc<Mutex<()>>,
    /// What each pane shows now; a comparison that waited too long is skipped.
    wanted: Arc<Mutex<HashMap<PaneId, Key>>>,
}

impl Large {
    pub(super) fn want(&self, pane: PaneId, key: Key) {
        self.wanted
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(pane, key);
    }

    /// Drops what panes that show no comparison wanted.
    pub(super) fn keep(&self, shown: impl Fn(&PaneId) -> bool) {
        self.wanted
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .retain(|pane, _| shown(pane));
    }

    fn is_wanted(&self, pane: PaneId, key: &Key) -> bool {
        self.wanted
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(&pane)
            == Some(key)
    }

    pub(super) fn compare(
        &self,
        pane: PaneId,
        key: Key,
        (left, right, ignore_eol): (Content, Content, bool),
        finish: impl FnOnce(Compared) + Clone + Send + 'static,
    ) {
        let this = self.clone();
        let failed = finish.clone();
        let spawned = std::thread::Builder::new()
            .name("fm-diff".into())
            .spawn(move || {
                let _one = this.running.lock().unwrap_or_else(|p| p.into_inner());
                if this.is_wanted(pane, &key) {
                    finish(compare(&left, &right, ignore_eol));
                }
            });
        if let Err(e) = spawned {
            failed(Err(format!("Cannot start the comparison: {e}")));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::super::{DiffSide, DiffStatus};
    use super::*;
    use crate::Session;
    use serde_json::json;

    fn key(name: &str) -> Key {
        let side = DiffSide::File(name.into());
        (side.clone(), side, false, None)
    }

    #[test]
    fn a_comparison_nobody_waits_for_is_skipped() {
        let large = Large::default();
        let (tx, rx) = crossbeam_channel::unbounded();
        let running = large.running.lock().expect("lock");
        for name in ["old", "new"] {
            large.want(7, key(name));
            let tx = tx.clone();
            let sides = (Content::Missing, Content::Bytes(b"x\n".to_vec()), false);
            large.compare(7, key(name), sides, move |result| {
                let _ = tx.send((name, result.is_ok()));
            });
        }
        drop(tx);
        drop(running);
        let finished: Vec<_> = rx.iter().collect();
        assert_eq!(finished, [("new", true)]);
        large.keep(|_| false);
        assert!(!large.is_wanted(7, &key("new")));
    }

    #[test]
    fn a_large_comparison_does_not_hold_up_reading_folders() {
        let tmp = tempfile::tempdir().expect("tmp");
        let uri = |name: &str| {
            fm_vfs::VfsUri::parse(&tmp.path().join(name).to_string_lossy()).expect("uri")
        };
        let text = "some line of text\n".repeat(150_000);
        std::fs::write(tmp.path().join("a.txt"), &text).expect("a");
        std::fs::write(tmp.path().join("b.txt"), format!("{text}more\n")).expect("b");
        std::fs::create_dir(tmp.path().join("folder")).expect("folder");
        let mut s = Session::new().expect("session");
        let running = s.diffs.large.running.clone();
        let held = running.lock().expect("lock");
        let until = |s: &mut Session, what: &str, done: &mut dyn FnMut(&mut Session) -> bool| {
            for _ in 0..2_000 {
                s.poll();
                if done(s) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            panic!("timed out: {what}");
        };
        let files = s.layout.focused();
        let root = fm_vfs::VfsUri::parse(&tmp.path().to_string_lossy()).expect("uri");
        s.layout
            .state_mut(files)
            .expect("pane")
            .navigate(root.clone());
        s.ensure_read(root).expect("read");
        until(&mut s, "listing", &mut |s| s.pane_view_ready(files));
        s.dispatch("content.open", &json!({"uri": uri("a.txt").to_string()}))
            .expect("open");
        let content = fm_layout::PaneKind::Content;
        let mut panes = s.layout.panes().into_iter();
        let pane = panes
            .find(|p| s.pane_kind(*p) == Some(content))
            .expect("content pane");
        let pair = json!({"a": uri("a.txt").to_string(), "b": uri("b.txt").to_string()});
        s.dispatch("content.diff.compare", &pair).expect("compare");
        until(&mut s, "loading", &mut |s| s.diff_view(pane).is_some());
        s.ensure_read(uri("folder")).expect("read");
        until(&mut s, "folder read", &mut |s| {
            s.dirs.state(&uri("folder")).is_ready()
        });
        let loading = |s: &mut Session| {
            matches!(
                s.diff_view(pane).map(|v| &v.status),
                Some(DiffStatus::Loading)
            )
        };
        assert!(loading(&mut s), "still waiting for its turn");
        drop(held);
        until(&mut s, "compared", &mut |s| {
            matches!(
                s.diff_view(pane).map(|v| &v.status),
                Some(DiffStatus::Ready(_))
            )
        });
    }
}
