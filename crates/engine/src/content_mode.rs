//! The mode label of a Content pane (capability `preview-pane`, "Mode label in the header"):
//! derived from the pane's state, never stored, so it cannot disagree with what is shown.

use fm_layout::PaneId;

use crate::content_cmds::Body;
use crate::session::Session;

/// What a Content pane is doing, in the order the header checks it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContentMode {
    /// The editor holds the file and takes typing.
    Editing,
    /// The editor holds the file but cannot change it (read-only, blocked or failed).
    ReadOnly,
    /// The Diff view, Compare With or the picture compare.
    Compare,
    /// Log mode following the file as it grows.
    LiveLog,
    /// A multiple selection of this many entries.
    Files(usize),
    /// A folder: its details or its thumbnail grid.
    Folder,
    /// A file rendered read-only.
    Preview,
}

impl ContentMode {
    /// The word shown in the header chip.
    pub fn label(self) -> String {
        match self {
            Self::Editing => "Editing".to_owned(),
            Self::ReadOnly => "Read-only".to_owned(),
            Self::Compare => "Compare".to_owned(),
            Self::LiveLog => "Live log".to_owned(),
            Self::Files(n) => format!("{n} files"),
            Self::Folder => "Folder".to_owned(),
            Self::Preview => "Preview".to_owned(),
        }
    }
}

/// What the mode is derived from.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct ModeFacts {
    /// `Some(writable)` while the pane's editor holds a file.
    pub editor: Option<bool>,
    pub compare: bool,
    pub live_log: bool,
    pub subjects: usize,
    pub has_subject: bool,
    pub folder: bool,
}

pub(crate) fn derive(f: ModeFacts) -> Option<ContentMode> {
    match f.editor {
        Some(true) => return Some(ContentMode::Editing),
        Some(false) => return Some(ContentMode::ReadOnly),
        None => {}
    }
    if !f.has_subject && f.subjects == 0 {
        return None;
    }
    Some(if f.compare {
        ContentMode::Compare
    } else if f.live_log {
        ContentMode::LiveLog
    } else if f.subjects > 1 {
        ContentMode::Files(f.subjects)
    } else if f.folder {
        ContentMode::Folder
    } else {
        ContentMode::Preview
    })
}

impl Session {
    /// The mode label of a Content pane; `None` when it shows nothing (or is no Content pane).
    pub fn content_mode(&self, pane: PaneId) -> Option<ContentMode> {
        let editor = self
            .editor(pane)
            .map(|d| d.read_only.is_none() && d.blocked.is_none() && d.load_error.is_none());
        let slot = self.content_slot(pane);
        let facts = ModeFacts {
            editor,
            compare: self.pane_diff(pane).is_some_and(|d| d.active),
            live_log: slot.is_some_and(|s| matches!(&s.body, Body::Log(v) if v.follow)),
            subjects: slot.map_or(0, |s| s.subjects.len()),
            has_subject: slot.is_some_and(|s| s.subject.is_some()),
            folder: slot
                .and_then(|s| s.subject.as_ref())
                .is_some_and(|e| e.is_dir_like()),
        };
        derive(facts)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one_file() -> ModeFacts {
        ModeFacts {
            has_subject: true,
            subjects: 1,
            ..ModeFacts::default()
        }
    }

    #[test]
    fn each_mode_follows_from_its_state() {
        assert_eq!(derive(one_file()), Some(ContentMode::Preview));
        let cases = [
            (
                ModeFacts {
                    editor: Some(true),
                    ..one_file()
                },
                ContentMode::Editing,
            ),
            (
                ModeFacts {
                    editor: Some(false),
                    ..one_file()
                },
                ContentMode::ReadOnly,
            ),
            (
                ModeFacts {
                    compare: true,
                    ..one_file()
                },
                ContentMode::Compare,
            ),
            (
                ModeFacts {
                    live_log: true,
                    ..one_file()
                },
                ContentMode::LiveLog,
            ),
            (
                ModeFacts {
                    subjects: 3,
                    ..one_file()
                },
                ContentMode::Files(3),
            ),
            (
                ModeFacts {
                    folder: true,
                    ..one_file()
                },
                ContentMode::Folder,
            ),
        ];
        for (facts, mode) in cases {
            assert_eq!(derive(facts), Some(mode), "{facts:?}");
        }
    }

    #[test]
    fn editing_and_read_only_win_over_compare_and_files_over_folder() {
        let all = ModeFacts {
            compare: true,
            live_log: true,
            subjects: 3,
            folder: true,
            ..one_file()
        };
        assert_eq!(
            derive(ModeFacts {
                editor: Some(true),
                ..all
            }),
            Some(ContentMode::Editing)
        );
        assert_eq!(
            derive(ModeFacts {
                editor: Some(false),
                ..all
            }),
            Some(ContentMode::ReadOnly)
        );
        assert_eq!(derive(all), Some(ContentMode::Compare));
        assert_eq!(
            derive(ModeFacts {
                compare: false,
                ..all
            }),
            Some(ContentMode::LiveLog)
        );
        assert_eq!(
            derive(ModeFacts {
                compare: false,
                live_log: false,
                ..all
            }),
            Some(ContentMode::Files(3))
        );
    }

    #[test]
    fn nothing_selected_has_no_mode() {
        assert_eq!(derive(ModeFacts::default()), None);
        assert_eq!(
            derive(ModeFacts {
                compare: true,
                folder: true,
                ..ModeFacts::default()
            }),
            None
        );
    }

    #[test]
    fn labels_read_as_in_the_spec() {
        assert_eq!(ContentMode::Files(3).label(), "3 files");
        assert_eq!(ContentMode::ReadOnly.label(), "Read-only");
        assert_eq!(ContentMode::LiveLog.label(), "Live log");
    }

    #[test]
    fn an_unknown_pane_has_no_mode() {
        let s = Session::new().expect("session");
        assert_eq!(s.content_mode(s.layout.focused()), None);
    }
}
