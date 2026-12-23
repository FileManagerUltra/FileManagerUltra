//! What a pane header names on its left for kinds that have no title widget of their own:
//! a Terminal's current folder, a Git pane's repository, the Media pane's current item.
//! Files and Content panes draw their own titles; Trash names nothing.

use fm_layout::{PaneId, PaneKind};

use crate::Session;
use crate::git_panel::Target;
use crate::media_cmds::MediaSession;

impl Session {
    /// The header title of a Terminal, Git or Media pane, `None` when it has nothing to name.
    /// Never blocks: a Git pane whose repository is still being looked up has no title yet.
    pub fn pane_title(&mut self, pane: PaneId) -> Option<String> {
        match self.pane_kind(pane)? {
            PaneKind::Terminal => {
                let dir = self.terminal(pane)?.cwd()?;
                Some(tilde(&dir, crate::goto_cmds::home_dir().as_deref()))
            }
            PaneKind::Git => match self.git_panel_target(pane) {
                Target::Repo(root) => root
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned()),
                _ => None,
            },
            PaneKind::Media => media_title(&self.media),
            _ => None,
        }
    }
}

impl Session {
    /// How a Content pane's pin names source pane `id` (capability `content-pane`):
    /// `Files: <path>`, `Git: <repository>` or, for an editor, its file name. Never blocks.
    pub fn content_source_label(&self, id: PaneId) -> Option<String> {
        let state = self.layout.state(id)?;
        match state.kind {
            kind if kind.is_files() => Some(format!(
                "Files: {}",
                crate::item_cmds::display_path(&state.location)
            )),
            PaneKind::Git => {
                let dir = self.git_pane_dir(id);
                let repo = dir
                    .as_ref()
                    .and_then(fm_vfs::VfsUri::local_path)
                    .and_then(|path| self.git.known_root(&path))
                    .and_then(|root| {
                        root.file_name()
                            .map(|name| name.to_string_lossy().into_owned())
                    })
                    .or_else(|| dir.as_ref().map(crate::item_cmds::display_path));
                Some(repo.map_or_else(|| "Git".to_string(), |name| format!("Git: {name}")))
            }
            PaneKind::Content => self.editor(id).map(|doc| doc.name.clone()),
            _ => None,
        }
    }
}

/// The current item's title tag, else its file name; `None` when nothing is queued.
pub fn media_title(media: &MediaSession) -> Option<String> {
    media
        .info
        .as_ref()
        .and_then(|info| info.tags.title.clone())
        .filter(|title| !title.trim().is_empty())
        .or_else(|| {
            media
                .queue
                .current()
                .and_then(|uri| uri.file_name())
                .map(str::to_owned)
        })
}

/// `dir` with the home folder written as `~`.
fn tilde(dir: &str, home: Option<&str>) -> String {
    let Some(home) = home.map(|h| h.trim_end_matches(['/', '\\'])) else {
        return dir.to_string();
    };
    if home.is_empty() {
        return dir.to_string();
    }
    match dir.strip_prefix(home) {
        Some("") => "~".to_string(),
        Some(rest) if rest.starts_with(['/', '\\']) => format!("~{rest}"),
        _ => dir.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn home_and_folders_below_it_read_with_a_tilde() {
        let home = Some("/home/ann");
        assert_eq!(tilde("/home/ann", home), "~");
        assert_eq!(tilde("/home/ann/code/x", home), "~/code/x");
        assert_eq!(tilde("/home/anna/code", home), "/home/anna/code");
        assert_eq!(tilde("/tmp", home), "/tmp");
        assert_eq!(tilde("/home/ann/x", Some("/home/ann/")), "~/x");
        assert_eq!(tilde("/tmp", None), "/tmp");
        assert_eq!(tilde("/tmp", Some("/")), "/tmp");
        assert_eq!(tilde(r"C:\Users\ann\src", Some(r"C:\Users\ann")), r"~\src");
    }

    #[test]
    fn trash_files_and_content_panes_have_no_title_here() {
        let mut s = Session::new().expect("session");
        let pane = s.layout.focused();
        for kind in [PaneKind::Trash, PaneKind::Files, PaneKind::Content] {
            if let Some(state) = s.layout.state_mut(pane) {
                state.kind = kind;
            }
            assert_eq!(s.pane_title(pane), None, "{kind:?}");
        }
    }

    #[test]
    fn idle_media_and_a_terminal_without_a_shell_have_no_title() {
        let mut s = Session::new().expect("session");
        let pane = s.layout.focused();
        for kind in [PaneKind::Media, PaneKind::Terminal] {
            if let Some(state) = s.layout.state_mut(pane) {
                state.kind = kind;
            }
            assert_eq!(s.pane_title(pane), None, "{kind:?}");
        }
    }

    #[test]
    fn the_media_title_prefers_the_tag_over_the_file_name() {
        let mut media = MediaSession::default();
        assert_eq!(media_title(&media), None);
        let uri = fm_vfs::VfsUri::parse("/music/song.flac").expect("uri");
        let index = media.queue.enqueue(uri).expect("enqueue");
        media.queue.select(index).expect("select");
        assert_eq!(media_title(&media).as_deref(), Some("song.flac"));
    }
}
