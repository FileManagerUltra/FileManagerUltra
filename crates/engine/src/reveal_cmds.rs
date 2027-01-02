//! `pane.reveal`: show in the Files pane what a pane is about (the target button).

use fm_layout::{PaneId, PaneKind};
use fm_vfs::{FmError, Scheme, VfsUri};

use crate::Session;
use crate::archive_cmds::tree_parent;
use crate::file_cmds::object;
use crate::registry::{CommandSpec, Params};
use crate::search_cmds::show_in_files;

impl Session {
    /// Whether `pane.reveal` has something to show for `pane`.
    pub fn can_reveal(&self, pane: PaneId) -> bool {
        match self.layout.state(pane).map(|p| p.kind) {
            Some(kind) if kind.is_files() => true,
            Some(PaneKind::Content) => self.content_place(pane).is_some(),
            Some(PaneKind::Git) => self.git_item(pane).is_some(),
            _ => false,
        }
    }

    /// The folder the target button pointed out in `pane`'s tree, as long as the list's cursor
    /// is on it.
    pub fn tree_mark(&mut self, pane: PaneId) -> Option<VfsUri> {
        let state = self.layout.state(pane)?;
        let marked = state.tree.marked.clone()?;
        let here = marked.parent().as_ref() == Some(&state.location);
        let loading = !self.dirs.state(&state.location).is_ready();
        if here && (loading || self.cursor_entry(pane).is_some_and(|e| e.uri == marked)) {
            return Some(marked);
        }
        self.layout.state_mut(pane)?.tree.marked = None;
        None
    }

    /// What a Content pane is about: the edited file, or the file or
    /// folder it shows (the first of several); and whether to open it as a folder.
    fn content_place(&self, pane: PaneId) -> Option<(VfsUri, bool)> {
        if let Some(doc) = self.editor(pane) {
            return Some((doc.uri.clone(), false));
        }
        let slot = self.content_slot(pane)?;
        let entry = slot.subject()?;
        Some((entry.uri.clone(), entry.is_dir_like()))
    }

    /// The Files pane to show `folder` in: the one focused last. A pane connected to a
    /// server gives way to one that suits the folder better, when there is one.
    pub(crate) fn reveal_pane(&self, folder: &VfsUri) -> Option<PaneId> {
        // The layout notes the last Files pane once a frame; the focused one is newer.
        let focused = self.layout.focused();
        let latest = if self
            .layout
            .state(focused)
            .is_some_and(|p| p.kind.is_files())
        {
            focused
        } else {
            self.layout.latest_files_pane()?
        };
        let suits = |id: &PaneId| {
            self.layout.state(*id).is_some_and(|p| {
                p.kind == PaneKind::Files
                    || (p.kind.is_files() && p.location.scheme() == folder.scheme())
            })
        };
        if suits(&latest) || folder.scheme() == Scheme::Archive {
            return Some(latest);
        }
        Some(
            self.layout
                .panes()
                .into_iter()
                .find(suits)
                .unwrap_or(latest),
        )
    }

    fn pane_reveal(&mut self, pane: PaneId) -> Result<(), FmError> {
        let kind = self
            .layout
            .state(pane)
            .map(|p| p.kind)
            .ok_or_else(|| FmError::NotFound(format!("pane {pane}")))?;
        self.reveal_in(pane, kind)?;
        // Whichever Files pane shows it now has the focus: its tree must be there to see.
        if let Some(state) = self.layout.state_mut(self.layout.focused())
            && state.sidebar_hidden
        {
            state.show_sidebar(true);
        }
        Ok(())
    }

    fn reveal_in(&mut self, pane: PaneId, kind: PaneKind) -> Result<(), FmError> {
        let nothing = || FmError::InvalidParams("nothing to show in Files".to_string());
        match kind {
            kind if kind.is_files() => {
                let under_cursor = self
                    .cursor_entry(pane)
                    .filter(|e| e.is_dir())
                    .map(|e| e.uri);
                if let Some(state) = self.layout.state_mut(pane) {
                    state.reveal_location_via(&tree_parent);
                    state.tree.marked = None;
                    if let Some(folder) = under_cursor
                        && folder.parent().as_ref() == Some(&state.location)
                        && state.tree.focused.as_ref() == Some(&state.location)
                    {
                        let open = state.location.clone();
                        state.tree.expand(open);
                        state.tree.marked = Some(folder);
                    }
                    state.tree.reveal = true;
                    let listing = &mut state.listing;
                    listing.reveal_cursor = !listing.on_current && !listing.on_parent;
                }
                self.layout.focus_pane(pane)
            }
            PaneKind::Content => {
                let (uri, folder) = self.content_place(pane).ok_or_else(nothing)?;
                if folder {
                    return show_in_files(self, uri, None);
                }
                let parent = tree_parent(&uri).ok_or_else(nothing)?;
                let name = uri.file_name().map(str::to_string);
                show_in_files(self, parent, name)
            }
            PaneKind::Git => {
                let (root, path) = self.git_item(pane).ok_or_else(nothing)?;
                self.git_panel_reveal(&root, &path)
            }
            _ => Err(nothing()),
        }
    }
}

/// `pane.reveal {pane?}`: a Content pane's file or a Git pane's selected row in the Files
/// pane; in a Files pane, the folder under its cursor (else its own) in the tree and its
/// cursor in the list.
fn reveal() -> CommandSpec {
    CommandSpec {
        id: "pane.reveal",
        label: "Show in Files",
        menu: &["Go", "Show in Files"],
        shortcut: Some("Ctrl+Shift+L"),
        params: "{pane?: number} — default the focused pane",
        enabled: |s| s.can_reveal(s.layout.focused()),
        run: |s, p: &Params| {
            let pane = match object(p)?.and_then(|m| m.get("pane")) {
                None | Some(Params::Null) => s.layout.focused(),
                Some(v) => v
                    .as_u64()
                    .ok_or_else(|| FmError::InvalidParams("pane must be a number".to_string()))?,
            };
            s.pane_reveal(pane)
        },
    }
}

pub fn specs() -> Vec<CommandSpec> {
    vec![reveal()]
}

#[cfg(test)]
mod tests {
    use super::*;
    use fm_layout::Axis;
    use fm_testkit::MemFs;
    use serde_json::json;
    use std::sync::Arc;

    fn uri(p: &str) -> VfsUri {
        VfsUri::parse(p).expect("uri")
    }

    /// Two Files panes and a Content pane: `(session, first, second, content)`.
    fn session() -> (Session, PaneId, PaneId, PaneId) {
        let mut s = Session::default();
        s.registry = crate::Registry::from_specs(crate::commands::specs()).expect("registry");
        let mem = MemFs::new();
        mem.mkdirs_str("/w/a/b").expect("mkdirs");
        mem.put_str("/w/a/b/x.txt", b"x").expect("put");
        s.backends.register(Arc::new(mem));
        let first = s.layout.focused();
        let second = s.layout.split(first, Axis::Horizontal, 0.5).expect("split");
        let content = s
            .layout
            .split(second, Axis::Horizontal, 0.5)
            .expect("split");
        for pane in [first, second] {
            *s.layout.state_mut(pane).expect("pane") =
                fm_layout::PaneState::new_rooted(uri("/w"), uri("/"));
        }
        s.layout.state_mut(content).expect("pane").kind = PaneKind::Content;
        (s, first, second, content)
    }

    #[test]
    fn a_files_pane_brings_its_folder_back_in_the_tree_and_keeps_the_selection() {
        let (mut s, first, ..) = session();
        let st = s.layout.state_mut(first).expect("pane");
        st.navigate(uri("/w/a/b"));
        st.listing.select_only(Some("x.txt"), 0);
        st.tree.collapse(&uri("/w/a"));
        st.tree.reveal = false;
        st.tree.active = true;
        s.dispatch("pane.reveal", &json!({"pane": first}))
            .expect("reveal");
        let st = s.layout.state(first).expect("pane");
        assert!(st.tree.is_expanded(&uri("/w/a")) && st.tree.reveal);
        assert_eq!(st.tree.focused, Some(uri("/w/a/b")));
        assert!(st.listing.is_selected("x.txt") && st.listing.reveal_cursor);
        assert_eq!(s.layout.focused(), first);
    }

    #[test]
    fn a_folder_under_the_cursor_is_marked_in_the_tree_until_the_cursor_leaves() {
        let (mut s, first, ..) = session();
        s.layout.state_mut(first).expect("pane").navigate(uri("/w"));
        s.ensure_read(uri("/w")).expect("read");
        let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !s.pane_view_ready(first) && std::time::Instant::now() < until {
            s.poll();
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        let st = s.layout.state_mut(first).expect("pane");
        st.listing.on_current = false;
        st.listing.on_parent = false;
        st.listing.select_only(Some("a"), 0);
        st.tree.collapse(&uri("/w"));
        s.dispatch("pane.reveal", &json!({"pane": first}))
            .expect("reveal");
        let st = s.layout.state(first).expect("pane");
        assert!(st.tree.is_expanded(&uri("/w")) && st.tree.reveal);
        assert_eq!(st.location, uri("/w"), "not opened");
        assert_eq!(
            st.tree.focused,
            Some(uri("/w")),
            "the tree's own cursor stays"
        );
        assert!(st.listing.is_selected("a"));
        assert_eq!(s.tree_mark(first), Some(uri("/w/a")));
        s.layout.state_mut(first).expect("pane").listing.on_current = true;
        assert_eq!(s.tree_mark(first), None);
        s.layout.state_mut(first).expect("pane").listing.on_current = false;
        assert_eq!(s.tree_mark(first), None, "gone for good");
    }

    #[test]
    fn an_item_goes_to_the_files_pane_used_last_even_when_it_is_there_already() {
        let (mut s, first, second, content) = session();
        s.layout.note_files_focus(second);
        s.layout.focus_pane(content).expect("focus");
        let st = s.layout.state_mut(second).expect("pane");
        st.navigate(uri("/w/a/b"));
        st.tree.collapse(&uri("/w/a"));
        st.tree.reveal = false;
        st.listing.filter = Some("zzz".into());
        s.dispatch("file.reveal", &json!({"uri": "/w/a/b/x.txt"}))
            .expect("reveal");
        assert_eq!(s.layout.focused(), second);
        let st = s.layout.state(second).expect("pane");
        assert!(st.tree.is_expanded(&uri("/w/a")) && st.tree.reveal);
        assert_eq!(st.listing.reveal.as_deref(), Some("x.txt"));
        assert_eq!(st.listing.filter, None);
        assert_eq!(s.layout.state(first).expect("pane").location, uri("/w"));
    }

    /// A collapsed sidebar opens in the pane that shows the item, and in no other.
    #[test]
    fn revealing_brings_back_a_collapsed_sidebar_in_that_pane_only() {
        let (mut s, first, second, content) = session();
        for pane in [first, second] {
            let st = s.layout.state_mut(pane).expect("pane");
            st.navigate(uri("/w/a/b"));
            st.tree_width = 260.0;
            st.show_sidebar(false);
        }
        s.layout.note_files_focus(second);
        s.layout.focus_pane(content).expect("focus");
        assert!(s.dispatch("pane.reveal", &json!({"pane": 999})).is_err());
        assert!(s.layout.state(first).expect("pane").sidebar_hidden);
        s.dispatch("pane.reveal", &json!({"pane": first}))
            .expect("reveal");
        let st = s.layout.state(first).expect("pane");
        assert!(!st.sidebar_hidden && st.tree.reveal && st.tree_width == 260.0);
        assert!(s.layout.state(second).expect("pane").sidebar_hidden);
    }

    #[test]
    fn a_server_pane_gives_way_to_a_files_pane_for_a_local_folder() {
        let (mut s, first, second, _) = session();
        s.layout.focus_pane(second).expect("focus");
        s.layout.state_mut(second).expect("pane").kind = PaneKind::Sftp;
        s.layout.state_mut(second).expect("pane").location = uri("sftp://host/home");
        assert_eq!(s.reveal_pane(&uri("/w/a")), Some(first));
        assert_eq!(s.reveal_pane(&uri("sftp://host/srv")), Some(second));
    }

    #[test]
    fn nothing_to_show_and_bad_params_are_errors() {
        let (mut s, .., content) = session();
        assert!(!s.can_reveal(content) && !s.can_reveal(999));
        s.layout.focus_pane(content).expect("focus");
        assert!(!s.command_enabled("pane.reveal"));
        for p in [
            json!({"pane": content}),
            json!({"pane": 999}),
            json!({"pane": "x"}),
            json!([1]),
        ] {
            assert!(s.dispatch("pane.reveal", &p).is_err(), "{p}");
        }
    }
}
