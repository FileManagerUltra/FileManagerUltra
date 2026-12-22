//! The Content slot: what one Content pane shows (change `content-slot`).
//!
//! A slot's *shown source* is either entries on disk or an editor snapshot. It answers two
//! questions in one place: "is this still current" (compare sources) and "which bytes are on
//! screen" ([`Session::shown_file`]). Whatever reads what the pane shows goes through the
//! latter, so a live preview is never mixed up with the saved file.

use std::sync::Arc;
use std::time::SystemTime;

use fm_content::snapshot::SnapshotVfs;
use fm_layout::PaneId;
use fm_vfs::{Entry, FmError, Vfs, VfsUri};
use serde::{Deserialize, Serialize};

use crate::Session;
use crate::backends::lane_for;
use crate::content_cmds::{ContentSlot, Zoom};
use crate::jobs::JobLane;

/// View settings of a Content pane that stay when it shows another file.
#[derive(Clone, Debug, PartialEq)]
pub struct PaneSettings {
    pub zoom: Zoom,
    /// Magnification, separate from image fit mode and UI zoom. Not stored in a workspace.
    pub scale: f32,
    /// Directory thumbnail grid instead of the summary card.
    pub thumbs: bool,
    /// Index into [`fm_content::thumbs::EDGES`].
    pub thumb_size: usize,
    /// Order of the thumbnail grid.
    pub thumb_sort: fm_content::arrange::ThumbSort,
    /// Recursive grids: headings per subfolder instead of one flat list.
    pub thumb_group: bool,
}

impl Default for PaneSettings {
    fn default() -> Self {
        Self {
            zoom: Zoom::Fit,
            scale: 1.0,
            thumbs: false,
            thumb_size: 0,
            thumb_sort: Default::default(),
            thumb_group: true,
        }
    }
}

/// View settings that hold for one file only. A file and an editor's unsaved text of it are
/// the same file (they have the same uri).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FileSettings {
    /// The file they are for: the shown one, or after a workspace restore the one the pane
    /// has yet to open on.
    pub(crate) uri: Option<VfsUri>,
    pub pretty: bool,
    /// Show a Markdown file's text instead of its rendered document.
    pub source: bool,
    /// Wrapping set by hand; `None` follows `Prefs::content_wrap`.
    pub wrap: Option<bool>,
}

impl FileSettings {
    /// The pane shows `uri` now: settings made for another file are dropped.
    pub(crate) fn keep_for(&mut self, uri: &VfsUri) {
        if self.uri.as_ref() != Some(uri) {
            *self = Self {
                uri: Some(uri.clone()),
                ..Self::default()
            };
        }
    }

    /// What a workspace stores: nothing when no setting was made.
    pub(crate) fn to_save(&self) -> Option<Self> {
        let made = self.pretty || self.source || self.wrap.is_some();
        (made && self.uri.is_some()).then(|| self.clone())
    }
}

/// One entry on disk as rendered: its uri, modification time and size, and the recursive
/// and hidden-files settings.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct DiskKey {
    uri: VfsUri,
    modified: Option<SystemTime>,
    size: Option<u64>,
    recursive: bool,
    show_hidden: bool,
}

impl DiskKey {
    pub(crate) fn new(e: &Entry, recursive: bool, show_hidden: bool) -> Self {
        Self {
            uri: e.uri.clone(),
            modified: e.modified,
            size: e.size,
            recursive,
            show_hidden,
        }
    }
}

/// Which text of which editor a snapshot holds.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SnapshotId {
    pub(crate) uri: VfsUri,
    /// The opening of the editor ([`crate::editor_doc::EditorDoc::token`]): buffer versions
    /// start over when a file is opened or read again.
    pub(crate) opening: u64,
    pub(crate) version: u64,
}

/// Where the bytes a slot shows (or is rendering) come from.
#[derive(Clone)]
pub(crate) enum ShownSource {
    Disk(Vec<DiskKey>),
    Snapshot {
        id: SnapshotId,
        /// `None` when the text was too large to preview: there is nothing to read.
        text: Option<Arc<SnapshotVfs>>,
    },
}

impl std::fmt::Debug for ShownSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Disk(keys) => f.debug_tuple("Disk").field(keys).finish(),
            Self::Snapshot { id, .. } => f.debug_tuple("Snapshot").field(id).finish(),
        }
    }
}

impl ShownSource {
    pub(crate) fn is_disk(&self, keys: &[DiskKey]) -> bool {
        matches!(self, Self::Disk(shown) if shown == keys)
    }

    pub(crate) fn snapshot_id(&self) -> Option<&SnapshotId> {
        match self {
            Self::Snapshot { id, .. } => Some(id),
            Self::Disk(_) => None,
        }
    }
}

/// The one file a slot shows, with the backend its bytes come from.
pub(crate) struct ShownFile {
    pub(crate) vfs: Arc<dyn Vfs>,
    pub(crate) entry: Entry,
    /// Where to read it: a snapshot is in memory and never waits for a remote lane.
    pub(crate) lane: JobLane,
}

impl ContentSlot {
    pub(crate) fn shows_snapshot(&self) -> bool {
        self.shown
            .as_ref()
            .is_some_and(|s| s.snapshot_id().is_some())
    }

    /// The slot now shows the text `id` of an editor; `token` is the render that brings it.
    /// Reads and folder scans for what it showed before are given up.
    pub(crate) fn show_snapshot(
        &mut self,
        id: SnapshotId,
        text: Option<Arc<SnapshotVfs>>,
        token: u64,
    ) {
        self.file.keep_for(&id.uri);
        self.shown = Some(ShownSource::Snapshot { id, text });
        self.live = None;
        self.cancel_disk_render();
        self.token = token;
    }

    /// Render files from disk again even if they look unchanged. A snapshot is kept: it is
    /// what is on screen, and never equals the file on disk.
    pub(crate) fn forget_disk_source(&mut self) {
        if !self.shows_snapshot() {
            self.shown = None;
        }
    }
}

impl Session {
    /// The file on screen in Content pane `pane` and the backend to read it from: the
    /// editor's text for a live preview, else the file on disk.
    pub(crate) fn shown_file(&self, pane: PaneId) -> Result<ShownFile, FmError> {
        let slot = self
            .contents
            .slot(pane)
            .ok_or(FmError::Unsupported("no loaded content"))?;
        if let Some(ShownSource::Snapshot { text, .. }) = &slot.shown {
            let text = text
                .clone()
                .ok_or(FmError::Unsupported("the text is too large to preview"))?;
            return Ok(ShownFile {
                entry: text.entry(),
                vfs: text,
                lane: JobLane::Local,
            });
        }
        let entry = slot
            .single_subject()
            .cloned()
            .ok_or(FmError::Unsupported("no file to read"))?;
        Ok(ShownFile {
            vfs: self.backends.require(&entry.uri)?,
            lane: lane_for(entry.uri.scheme()),
            entry,
        })
    }
}

#[cfg(test)]
mod tests;
