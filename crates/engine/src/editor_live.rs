//! Live preview (change `add-editor-folding-live-preview`): an ordinary Content pane
//! whose source is a Content pane in Edit mode renders that editor's unsaved text. The
//! editor's buffer is snapshotted after a short pause in typing and rendered through
//! the usual preview pipeline off the UI thread; links and images resolve against the
//! file's folder because the snapshot keeps the file's uri.

use std::time::Instant;

use fm_layout::{Axis, ContentSource, PaneId, PaneKind};
use fm_vfs::{Entry, EntryKind, FmError};

use crate::content_slot::render::Wanted;
use crate::content_slot::{ContentSlot, SnapshotId};
use crate::editor_doc::{EditorDoc, Phase};
use crate::registry::{CommandSpec, Params};
use crate::session::Session;

fn snapshot_id(doc: &EditorDoc) -> SnapshotId {
    SnapshotId {
        uri: doc.uri.clone(),
        opening: doc.token,
        version: doc.buffer.version(),
    }
}

impl Session {
    /// Whether `src` can be followed live by `follower`: another Content pane, in Edit
    /// mode, that is not itself a live follower (no chains).
    pub(crate) fn live_source_ok(&self, follower: PaneId, src: PaneId) -> bool {
        src != follower
            && self.layout.state(src).is_some_and(|st| {
                st.kind == PaneKind::Content
                    && !matches!(st.content_source, ContentSource::Editor(_))
            })
            && !self.editors.docs.contains_key(&follower)
    }

    /// One poll for a live follower: re-render when the editor's text changed and the
    /// typing pause is over. An editor that left Edit mode shows its file from disk.
    pub(crate) fn live_preview_tick(&mut self, pane: PaneId, src: PaneId, now: Instant) -> bool {
        if !self.live_source_ok(pane, src) {
            if let Some(st) = self.layout.state_mut(pane)
                && st.content_source == ContentSource::Editor(src)
            {
                st.content_source = ContentSource::Follow;
            }
            return true;
        }
        let slot = self
            .contents
            .slots
            .entry(pane)
            .or_insert_with(ContentSlot::new);
        slot.set_target(None);
        let cx = self.render_context(now);
        let Some(doc) = self.editors.docs.get(&src) else {
            // The source pane shows its file as a preview: so does the follower.
            let desired: Vec<Entry> = self.content_subject(src).into_iter().collect();
            return self.advance_slot(pane, desired, now);
        };
        if doc.phase == Phase::Loading || doc.blocked.is_some() || doc.load_error.is_some() {
            return false;
        }
        // Too large to preview from memory, but while nothing is unsaved the file on disk is
        // the same text.
        if doc.buffer.len_bytes() > cx.live_max && !doc.dirty() {
            let mut entry = Entry::new(doc.uri.clone(), EntryKind::File);
            if let Some(disk) = &doc.baseline {
                entry.size = disk.size;
                entry.modified = disk.modified;
            }
            return self.advance_slot(pane, vec![entry], now);
        }
        let Some(slot) = self.contents.slots.get_mut(&pane) else {
            return false;
        };
        let step = slot.follow(
            Wanted::Editor {
                id: snapshot_id(doc),
                bytes: doc.buffer.len_bytes(),
                buffer: &doc.buffer,
            },
            &cx,
        );
        self.take_step(pane, step)
    }

    /// Opens (or reuses) a Content pane that follows editor `src` live; focus stays in
    /// the editor.
    pub(crate) fn open_live_preview(&mut self, src: PaneId) -> Result<PaneId, FmError> {
        let panes = self.layout.panes();
        let follower = panes
            .iter()
            .copied()
            .find(|p| {
                self.layout
                    .state(*p)
                    .is_some_and(|st| st.content_source == ContentSource::Editor(src))
            })
            .or_else(|| {
                panes.iter().copied().find(|p| {
                    *p != src
                        && !self.editors.docs.contains_key(p)
                        && self.layout.state(*p).is_some_and(|st| {
                            st.kind == PaneKind::Content
                                && !matches!(st.content_source, ContentSource::Editor(_))
                        })
                })
            });
        let follower = match follower {
            Some(p) => p,
            None => {
                let p = self.layout.split(src, Axis::Horizontal, 0.5)?;
                if let Some(st) = self.layout.state_mut(p) {
                    st.kind = PaneKind::Content;
                    st.edit = None;
                }
                p
            }
        };
        self.follow_editor(follower, src)?;
        self.layout.focus_pane(src)?;
        Ok(follower)
    }

    /// Makes Content pane `follower` a live preview of editor `src`.
    pub(crate) fn follow_editor(&mut self, follower: PaneId, src: PaneId) -> Result<(), FmError> {
        if !self.live_source_ok(follower, src) {
            return Err(FmError::InvalidParams(
                "this pane cannot show a live preview of that editor".into(),
            ));
        }
        if let Some(st) = self.layout.state_mut(follower) {
            st.content_source = ContentSource::Editor(src);
        }
        if let Some(slot) = self.contents.slots.get_mut(&follower) {
            slot.source_changed();
        }
        Ok(())
    }
}

pub fn specs() -> Vec<CommandSpec> {
    vec![CommandSpec {
        id: "editor.open_live_preview",
        label: "Live Preview",
        menu: &["File", "Editor", "Live Preview"],
        shortcut: None,
        params: "{pane?: number}: show the editor's unsaved text rendered in another Content pane",
        enabled: |s| {
            s.editor(s.layout.focused())
                .is_some_and(|d| d.blocked.is_none())
        },
        run: |s, p: &Params| {
            let map = crate::file_cmds::object(p)?;
            if let Some(key) = map.and_then(|m| m.keys().find(|k| *k != "pane")) {
                return Err(FmError::InvalidParams(format!("unknown parameter {key:?}")));
            }
            let pane = match map.and_then(|m| m.get("pane")) {
                None => s.layout.focused(),
                Some(v) => v
                    .as_u64()
                    .ok_or_else(|| FmError::InvalidParams("pane: number".into()))?,
            };
            if !s.editors.docs.contains_key(&pane) {
                return Err(FmError::Unsupported(
                    "the focused pane is not editing a file",
                ));
            }
            s.open_live_preview(pane).map(|_| ())
        },
    }]
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used, clippy::unwrap_used)]
    use std::sync::Arc;
    use std::time::Duration;

    use super::*;
    use crate::content_cmds::Body;
    use fm_content::Content;
    use fm_testkit::MemFs;
    use fm_vfs::VfsUri;
    use serde_json::json;

    fn settle(s: &mut Session, what: &str, until: impl Fn(&Session) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !until(s) {
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
            s.poll();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn markdown_heading(s: &Session, pane: PaneId) -> Option<String> {
        match s.contents.slot(pane)?.body() {
            Body::Static(p) => match &**p {
                Content::Markdown(doc) => Some(format!("{doc:?}")),
                _ => None,
            },
            _ => None,
        }
    }

    #[test]
    fn a_follower_renders_the_unsaved_text_and_reverts_when_the_editor_closes() {
        let mem = MemFs::new();
        let file = VfsUri::parse("/w/a.md").expect("uri");
        mem.put_file(&file, b"# Saved\n").expect("put");
        let mut s = Session::new().expect("session");
        s.backends.register(Arc::new(mem));
        s.dispatch("editor.open", &json!({ "uri": file.to_string() }))
            .expect("open");
        let editor = s.layout.focused();
        settle(&mut s, "load", |s| {
            s.editor(editor).is_some_and(|d| d.phase == Phase::Ready)
        });
        s.dispatch("editor.open_live_preview", &json!(null))
            .expect("live");
        assert_eq!(s.layout.focused(), editor, "focus stays in the editor");
        let follower = s
            .layout
            .panes()
            .into_iter()
            .find(|p| {
                s.layout.state(*p).map(|st| st.content_source)
                    == Some(ContentSource::Editor(editor))
            })
            .expect("follower");
        s.dispatch(
            "editor.input",
            &json!({"op": "insert", "text": "# Unsaved draft\n"}),
        )
        .expect("type");
        settle(&mut s, "live render", |s| {
            markdown_heading(s, follower).is_some_and(|d| d.contains("Unsaved draft"))
        });
        assert!(s.editor(editor).expect("doc").dirty(), "nothing was saved");
        // A chain is refused; following itself is refused.
        assert!(!s.live_source_ok(follower, follower));
        s.layout.close(editor).expect("close editor pane");
        s.poll();
        assert_eq!(
            s.layout.state(follower).expect("follower").content_source,
            ContentSource::Follow
        );
    }

    #[test]
    fn the_new_content_pane_shortcut_opens_another_live_preview_from_an_editor() {
        let mem = MemFs::new();
        let file = VfsUri::parse("/w/README.md").expect("uri");
        mem.put_file(&file, b"# Title\n").expect("put");
        let mut s = Session::new().expect("session");
        s.backends.register(Arc::new(mem));
        s.dispatch("editor.open", &json!({ "uri": file.to_string() }))
            .expect("open");
        let editor = s.layout.focused();
        settle(&mut s, "load", |s| {
            s.editor(editor).is_some_and(|d| d.phase == Phase::Ready)
        });
        let followers = |s: &Session| {
            s.layout
                .panes()
                .into_iter()
                .filter(|p| {
                    s.layout.state(*p).map(|st| st.content_source)
                        == Some(ContentSource::Editor(editor))
                })
                .count()
        };
        s.dispatch("editor.open_live_preview", &json!(null))
            .expect("live");
        assert_eq!(followers(&s), 1);
        let before = s.layout.panes().len();
        s.dispatch("view.content.toggle", &json!(null))
            .expect("new pane");
        assert_eq!(s.layout.panes().len(), before + 1, "always a new pane");
        assert_eq!(followers(&s), 2, "the new pane is a live preview too");
        assert_eq!(s.layout.focused(), editor, "the editor keeps focus");
        assert!(s.editor(editor).is_some(), "still editing");
    }

    #[test]
    fn an_unpinned_live_preview_keeps_following_the_editor_and_pins_to_it_again() {
        let mem = MemFs::new();
        let file = VfsUri::parse("/w/a.md").expect("uri");
        mem.put_file(&file, b"# Saved\n").expect("put");
        let mut s = Session::new().expect("session");
        s.backends.register(Arc::new(mem));
        s.dispatch("editor.open", &json!({ "uri": file.to_string() }))
            .expect("open");
        let editor = s.layout.focused();
        settle(&mut s, "load", |s| {
            s.editor(editor).is_some_and(|d| d.phase == Phase::Ready)
        });
        let follower = s.open_live_preview(editor).expect("live");
        s.poll();
        s.dispatch(
            "pane.content.source",
            &json!({"source": "focus", "pane": follower}),
        )
        .expect("unpin");
        assert_eq!(
            s.layout.state(follower).expect("st").content_source,
            ContentSource::Follow
        );
        assert_eq!(
            s.layout.content_editor_source(follower),
            Some(editor),
            "the editor had focus last: the follower still shows it"
        );
        s.dispatch(
            "editor.input",
            &json!({"op": "insert", "text": "# Draft\n", "pane": editor}),
        )
        .expect("type");
        settle(&mut s, "live render while unpinned", |s| {
            markdown_heading(s, follower).is_some_and(|d| d.contains("Draft"))
        });
        let shown = s.layout.content_shown(follower).expect("shown");
        assert_eq!(shown, editor);
        s.dispatch(
            "pane.content.source",
            &json!({"source": shown, "pane": follower}),
        )
        .expect("pin again");
        assert_eq!(
            s.layout.state(follower).expect("st").content_source,
            ContentSource::Editor(editor)
        );
    }

    #[test]
    fn the_command_needs_an_editor_and_takes_only_pane() {
        let mut s = Session::new().expect("session");
        assert!(
            s.dispatch("editor.open_live_preview", &json!(null))
                .is_err()
        );
        assert!(matches!(
            s.dispatch("editor.open_live_preview", &json!({"bogus": 1})),
            Err(FmError::InvalidParams(_))
        ));
    }
}
