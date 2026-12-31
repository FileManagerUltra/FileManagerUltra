//! The inspector side of Content panes (capability `content-pane`, "Selection inspector"):
//! `content.view` switches a pane between Preview and Information, `content.scan.stop` stops
//! a folder count, and the session keeps an [`Inspection`](crate::inspection::Inspection)
//! for every pane that shows Information. That view follows the pane's selection like the
//! preview does; it stays on while other files are selected and is not saved.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use fm_content::Content;
use fm_layout::{PaneId, PaneKind};
use fm_vfs::{Entry, FmError, VfsUri};

use crate::content_cmds::{Body, has_content, no_content};
use crate::file_cmds::object;
use crate::registry::{CommandSpec, Params};
use crate::session::Session;

/// A selection too long for the preview is compared with what is inspected this often.
pub const COMPARE_EVERY: Duration = Duration::from_millis(250);

impl Session {
    /// What a Content pane showing Information knows about its selection.
    pub fn content_inspection(&self, pane: PaneId) -> Option<&crate::inspection::Inspection> {
        self.contents.inspections.get(&pane)
    }

    /// Whether `pane` shows files with a Preview and an Information view: not a folder (its
    /// summary is both), not an editor and not a comparison.
    pub fn content_has_views(&self, pane: PaneId) -> bool {
        self.editor(pane).is_none()
            && !self.pane_diff(pane).is_some_and(|d| d.active)
            && self.content_slot(pane).is_some_and(|slot| {
                slot.subjects().len() > 1 || slot.single_subject().is_some_and(|e| !e.is_dir_like())
            })
    }

    /// The items Information in `pane` is about.
    fn wanted_inspection(&mut self, pane: PaneId, now: Instant) -> Option<Vec<VfsUri>> {
        if !self.content_has_views(pane) {
            return None;
        }
        let slot = self.content_slot(pane)?;
        if !slot.pane().information {
            return None;
        }
        let several = slot.subjects().len() > 1;
        let shown: Vec<VfsUri> = match slot.single_subject() {
            Some(one) => vec![one.uri.clone()],
            None => slot.subjects().iter().map(|e| e.uri.clone()).collect(),
        };
        // The preview takes a limited number of files, the totals cover all of them.
        let target = slot.target().filter(|_| several);
        if shown.len() < crate::content_multi::MAX_SOURCES {
            return Some(shown);
        }
        if let Some(inspection) = self.contents.inspections.get_mut(&pane)
            && inspection.items.len() > shown.len()
        {
            if inspection
                .compared
                .is_some_and(|at| now.saturating_duration_since(at) < COMPARE_EVERY)
            {
                return Some(inspection.items.clone());
            }
            inspection.compared = Some(now);
        }
        if let Some(all) = target.and_then(|t| self.selected_uris(t)) {
            let known: HashSet<&VfsUri> = all.iter().collect();
            if all.len() > shown.len() && shown.iter().all(|uri| known.contains(uri)) {
                return Some(all);
            }
        }
        Some(shown)
    }

    fn selected_uris(&mut self, files: PaneId) -> Option<Vec<VfsUri>> {
        let count = self.layout.state(files)?.listing.selected_count();
        if count <= crate::content_multi::MAX_SOURCES {
            return None;
        }
        let (entries, order) = self.pane_view(files)?;
        let listing = &self.layout.state(files)?.listing;
        let chosen = |e: &&Entry| listing.is_selected(&e.name) && e.meta.unusable.is_none();
        Some(
            order
                .order
                .iter()
                .filter_map(|i| entries.get(*i as usize))
                .filter(chosen)
                .map(|e| e.uri.clone())
                .collect(),
        )
    }

    /// Keep one inspection per pane that shows Information, on what the pane shows now.
    pub(crate) fn refresh_inspections(&mut self, now: Instant) -> bool {
        let mut changed = false;
        let panes: Vec<PaneId> = self
            .layout
            .states
            .iter()
            .filter(|(_, state)| state.kind == PaneKind::Content)
            .map(|(id, _)| *id)
            .collect();
        let before = self.contents.inspections.len();
        self.contents.inspections.retain(|id, _| panes.contains(id));
        let recursive = self.prefs.recursive_content;
        for pane in panes {
            let Some(items) = self.wanted_inspection(pane, now) else {
                self.contents.inspections.remove(&pane);
                continue;
            };
            match self.contents.inspections.get_mut(&pane) {
                Some(inspection) if inspection.items == items => {
                    inspection.set_recursive(recursive);
                }
                _ => {
                    let inspection = self.inspect(items, recursive);
                    self.contents.inspections.insert(pane, inspection);
                    changed = true;
                }
            }
        }
        if let Some(props) = &mut self.properties {
            props.inspection.tick(now);
        }
        for inspection in self.contents.inspections.values_mut() {
            inspection.tick(now);
        }
        changed || before != self.contents.inspections.len()
    }
}

/// `content.view {view, pane?}`: the file itself, or what is known about it.
pub fn view() -> CommandSpec {
    CommandSpec {
        id: "content.view",
        label: "Preview or Information",
        menu: &["View", "Preview or Information"],
        shortcut: None,
        params: "{view?: preview | information (default: the other one), pane?: number}",
        enabled: has_content,
        run: |s, params| {
            let wanted = match object(params)?.and_then(|m| m.get("view")) {
                None | Some(Params::Null) => None,
                Some(Params::String(v)) if v == "preview" => Some(false),
                Some(Params::String(v)) if v == "information" => Some(true),
                Some(_) => {
                    return Err(FmError::InvalidParams(
                        "view must be preview or information".into(),
                    ));
                }
            };
            let pane = s.content_pane(params)?;
            let slot = s.contents.slots.get_mut(&pane).ok_or_else(no_content)?;
            let on = wanted.unwrap_or(!slot.pane().information);
            slot.pane_mut().information = on;
            // Nothing plays behind the information.
            let (video, audio) = (
                slot.video().is_some_and(|v| v.playing),
                slot.audio().is_some_and(|a| a.playing),
            );
            if on {
                let off = serde_json::json!({ "pane": pane, "on": false });
                if video {
                    s.dispatch("content.video.play", &off)?;
                }
                if audio {
                    s.dispatch("content.audio.play", &off)?;
                }
            }
            s.refresh_inspections(Instant::now());
            Ok(())
        },
    }
}

/// `content.scan.stop {pane?}`: stop counting a folder and keep the totals so far.
pub fn scan_stop() -> CommandSpec {
    CommandSpec {
        id: "content.scan.stop",
        label: "Stop Folder Scan",
        menu: &["View", "Stop Folder Scan"],
        shortcut: None,
        params: "{pane?: number}",
        enabled: |s| {
            let counting = |i: &crate::inspection::Inspection| !i.info().counted;
            s.contents.inspections.values().any(counting)
                || s.contents.slots.values().any(|slot| {
                    matches!(slot.body(), Body::Static(c)
                        if matches!(c.as_ref(), Content::Dir(d) if d.scanning))
                })
        },
        run: |s, params| {
            let pane = s.content_pane(params)?;
            let stopped = if let Some(i) = s.contents.inspections.get_mut(&pane) {
                i.stop()
            } else {
                s.contents
                    .slots
                    .get_mut(&pane)
                    .is_some_and(crate::content_cmds::ContentSlot::stop_scan)
            };
            if stopped {
                Ok(())
            } else {
                Err(FmError::InvalidParams("no folder scan is running".into()))
            }
        },
    }
}

pub fn specs() -> Vec<CommandSpec> {
    vec![view(), scan_stop()]
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::Arc;

    fn uri(p: &str) -> VfsUri {
        VfsUri::parse(p).expect("uri")
    }

    fn settle(s: &mut Session, what: &str, until: impl Fn(&Session) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            s.poll();
            if until(s) {
                return;
            }
            assert!(Instant::now() < deadline, "{what}");
            std::thread::sleep(Duration::from_millis(3));
        }
    }

    /// A Files pane on `folder` and a Content pane beside it.
    fn session(vfs: Arc<dyn fm_vfs::Vfs>, folder: &str) -> (Session, PaneId, PaneId) {
        let mut s = Session::new().expect("session");
        s.backends.register(vfs);
        let files = s.layout.focused();
        s.dispatch("view.content.toggle", &Params::Null)
            .expect("content");
        let content = s
            .layout
            .states
            .iter()
            .find(|(_, p)| p.kind == PaneKind::Content)
            .map(|(id, _)| *id)
            .expect("pane");
        s.layout
            .state_mut(files)
            .expect("pane")
            .navigate(uri(folder));
        s.ensure_read(uri(folder)).expect("read");
        settle(&mut s, "listing", |s| s.dirs.state(&uri(folder)).is_ready());
        (s, files, content)
    }

    fn select(s: &mut Session, files: PaneId, names: &[&str]) {
        let listing = &mut s.layout.state_mut(files).expect("pane").listing;
        listing.on_current = false;
        listing.on_parent = false;
        listing.select_only(names.first().copied(), 0);
        for (i, name) in names.iter().enumerate().skip(1) {
            listing.toggle(name, i);
        }
    }

    fn disk() -> Arc<fm_testkit::MemFs> {
        let mem = fm_testkit::MemFs::new();
        mem.mkdirs_str("/w/dir/deep").expect("dirs");
        mem.put_str("/w/dir/deep/a.txt", &[0; 30]).expect("file");
        mem.put_str("/w/b.txt", &[0; 5]).expect("file");
        mem.put_str("/w/c.txt", &[0; 7]).expect("file");
        Arc::new(mem)
    }

    #[test]
    fn information_follows_the_selection_and_counts_several_items_together() {
        let (mut s, files, pane) = session(disk(), "/w");
        s.prefs.recursive_content = true;
        select(&mut s, files, &["b.txt"]);
        settle(&mut s, "preview", |s| {
            s.content_slot(pane)
                .is_some_and(|slot| slot.subject().is_some())
        });
        assert!(s.content_inspection(pane).is_none(), "only when shown");
        s.dispatch("content.view", &json!({"view": "information"}))
            .expect("information");
        let one = s.content_inspection(pane).expect("inspection");
        assert_eq!(one.items, [uri("/w/b.txt")]);
        select(&mut s, files, &["dir", "b.txt", "c.txt"]);
        settle(&mut s, "combined", |s| {
            s.content_inspection(pane)
                .is_some_and(|i| i.items.len() == 3 && i.info().done)
        });
        let info = s.content_inspection(pane).expect("inspection").info();
        assert_eq!((info.files, info.dirs, info.bytes), (3, 2, 42));
        // The multi-file preview is still there.
        s.dispatch("content.view", &json!({"view": "preview"}))
            .expect("preview");
        assert!(s.content_inspection(pane).is_none());
        settle(&mut s, "grid", |s| {
            s.content_slot(pane)
                .is_some_and(|slot| matches!(slot.body(), Body::Grid(g) if g.len() == 3))
        });
    }

    #[test]
    fn information_covers_a_selection_longer_than_the_preview_takes() {
        let mem = fm_testkit::MemFs::new();
        mem.mkdirs_str("/many").expect("dir");
        let count = crate::content_multi::MAX_SOURCES + 5;
        let names: Vec<String> = (0..count).map(|i| format!("f{i:04}.txt")).collect();
        for name in &names {
            mem.put_str(&format!("/many/{name}"), b"12").expect("file");
        }
        let (mut s, files, pane) = session(Arc::new(mem), "/many");
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        select(&mut s, files, &names);
        settle(&mut s, "slot", |s| {
            s.content_slot(pane)
                .is_some_and(|slot| slot.subjects().len() > 1)
        });
        s.dispatch("content.view", &json!({"view": "information"}))
            .expect("information");
        settle(&mut s, "all", |s| {
            s.content_inspection(pane)
                .is_some_and(|i| i.items.len() == count && i.info().done)
        });
        let info = s.content_inspection(pane).expect("inspection").info();
        assert_eq!((info.files, info.bytes), (count as u64, 2 * count as u64));
    }

    #[test]
    fn a_scan_can_be_stopped_and_made_again() {
        let gate = crate::summary::tests::Gated::new(true);
        let (mut s, files, pane) = session(gate, "/r");
        s.prefs.recursive_content = true;
        s.layout.state_mut(files).expect("pane").listing.on_current = true;
        let summary = |s: &Session| match s.content_slot(pane)?.body() {
            Body::Static(c) => match c.as_ref() {
                Content::Dir(d) => Some(d.clone()),
                _ => None,
            },
            _ => None,
        };
        settle(&mut s, "summary", |s| {
            summary(s).is_some_and(|d| !d.scanning)
        });
        assert!(s.dispatch("content.scan.stop", &json!({})).is_err());
        // Halfway: what a progress report looks like.
        let mut half = summary(&s).expect("doc");
        half.scanning = true;
        s.slot_fixture(pane)
            .body(Body::Static(Arc::new(Content::Dir(half))));
        s.dispatch("content.scan.stop", &json!({"pane": pane}))
            .expect("stop");
        let doc = summary(&s).expect("doc");
        assert!(doc.stopped && !doc.scanning);
        s.dir_changed(&uri("/r"));
        s.poll();
        assert!(summary(&s).expect("doc").stopped, "not started by a change");
        s.dispatch("content.rescan", &json!({"pane": pane}))
            .expect("again");
        settle(&mut s, "rescan", |s| {
            summary(s).is_some_and(|d| !d.stopped && !d.scanning)
        });
    }

    /// Capability `content-pane`: a server folder larger than the quick look's limits is
    /// counted to the end, gives way to a job there, and stops when the pane moves on.
    #[test]
    fn a_large_folder_on_a_server_is_counted_completely_and_gives_way() {
        let folders = fm_content::Limits::default().dir_scan_dirs + 50;
        for scheme in ["sftp", "smb"] {
            let root = uri(&format!("{scheme}://me@nas/share"));
            let mem = fm_testkit::MemFs::new().with_scheme(root.scheme());
            for i in 0..folders {
                let dir = root.join(&format!("d{i}")).expect("uri");
                mem.mkdirs(&dir).expect("dirs");
                mem.put_file(&dir.join("a.txt").expect("uri"), b"12")
                    .expect("file");
            }
            let (mut s, files, pane) = session(disk(), "/w");
            s.backends.register_at(root.authority(), Arc::new(mem));
            s.prefs.recursive_content = true;
            // A job runs there first: the count is asked for and waits.
            let job = s
                .contents
                .summaries
                .traffic()
                .job(std::slice::from_ref(&root));
            let state = s.layout.state_mut(files).expect("pane");
            state.navigate(root.clone());
            state.listing.on_current = true;
            s.ensure_read(root.clone()).expect("read");
            settle(&mut s, "asked", |s| s.contents.summaries.scans_open() == 1);
            for _ in 0..30 {
                s.poll();
                std::thread::sleep(Duration::from_millis(5));
            }
            assert!(s.scans_paused(&root));
            assert_eq!(s.contents.summaries.scans_open(), 1, "it waits");
            drop(job);
            let doc = |s: &Session| match s.content_slot(pane)?.body() {
                Body::Static(c) => match c.as_ref() {
                    Content::Dir(d) => Some(d.clone()),
                    _ => None,
                },
                _ => None,
            };
            settle(&mut s, "counted", |s| {
                doc(s).is_some_and(|d| !d.scanning && d.files == folders)
            });
            let done = doc(&s).expect("doc");
            assert!(!done.truncated, "{scheme}");
            assert_eq!(done.dirs, folders);

            // Moving on while a count waits ends it, also with the job still running.
            let job = s
                .contents
                .summaries
                .traffic()
                .job(std::slice::from_ref(&root));
            s.dispatch("content.rescan", &json!({"pane": pane}))
                .expect("again");
            settle(&mut s, "again", |s| s.contents.summaries.scans_open() == 1);
            s.prefs.recursive_content = false;
            s.layout.state_mut(files).expect("pane").navigate(uri("/w"));
            settle(&mut s, "ended", |s| s.contents.summaries.scans_open() == 0);
            drop(job);
        }
    }

    #[test]
    fn properties_joins_the_scan_of_a_content_pane_that_then_moves_on() {
        let gate = crate::summary::tests::Gated::new(true);
        let (mut s, files, pane) = session(gate.clone(), "/r");
        s.prefs.recursive_content = true;
        gate.close();
        s.layout.state_mut(files).expect("pane").listing.on_current = true;
        settle(&mut s, "scan", |s| s.contents.summaries.scans_open() == 1);
        s.dispatch("file.properties", &json!({"sources": ["/r"]}))
            .expect("properties");
        // Give the dialog's thread the time to ask; it must not start another scan.
        for _ in 0..20 {
            s.poll();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(s.contents.summaries.scans_started(), 1);
        select(&mut s, files, &["d0"]);
        settle(&mut s, "moved on", |s| {
            s.contents.summaries.scans_started() == 2
        });
        gate.release();
        settle(&mut s, "both", |s| {
            s.properties.as_ref().is_some_and(|p| p.info().done)
                && s.content_slot(pane).is_some_and(|slot| {
                    slot.subject().is_some_and(|e| e.uri == uri("/r/d0"))
                        && matches!(slot.body(), Body::Static(c)
                            if matches!(c.as_ref(), Content::Dir(d) if d.bytes == 5))
                })
        });
        assert_eq!(s.properties.as_ref().expect("open").info().bytes, 15);
        assert_eq!(s.contents.summaries.scans_started(), 2, "one per folder");
    }

    #[test]
    fn bad_params_change_nothing() {
        let mut s = Session::new().expect("session");
        assert!(s.dispatch("content.view", &json!({})).is_err(), "no pane");
        assert!(s.dispatch("content.scan.stop", &json!({})).is_err());
        let (mut s, files, pane) = session(disk(), "/w");
        select(&mut s, files, &["b.txt"]);
        settle(&mut s, "slot", |s| s.content_slot(pane).is_some());
        for bad in [
            json!({"view": "x"}),
            json!({"view": 1}),
            json!({"view": "information", "pane": 999}),
            json!([]),
        ] {
            assert!(s.dispatch("content.view", &bad).is_err(), "{bad}");
        }
        assert!(!s.content_slot(pane).expect("slot").pane().information);
    }
}
