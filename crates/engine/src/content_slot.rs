//! The Content slot: what one Content pane shows (change `content-slot`).
//!
//! A slot's *shown source* is either entries on disk or an editor snapshot. It answers two
//! questions in one place: "is this still current" (compare sources) and "which bytes are on
//! screen" ([`Session::shown_file`]). Whatever reads what the pane shows goes through the
//! latter, so a live preview is never mixed up with the saved file.

use std::sync::Arc;
use std::time::SystemTime;

use fm_content::Content;
use fm_content::snapshot::SnapshotVfs;
use fm_layout::PaneId;
use fm_vfs::{Entry, FmError, Vfs, VfsUri};
use serde::{Deserialize, Serialize};

use crate::Session;
use crate::backends::lane_for;
use crate::content_cmds::{Body, LogView, PreviewTop, Zoom};
use crate::jobs::JobLane;

pub(crate) mod render;

#[derive(Debug)]
pub struct ContentSlot {
    /// What the body is about.
    pub subject: Option<Entry>,
    pub subjects: Vec<Entry>,
    pub body: Body,
    /// View settings that stay when another file is shown.
    pub pane: PaneSettings,
    /// View settings of the shown file; another file starts with its own.
    pub file: FileSettings,
    /// Quarter turns clockwise the user gave the shown picture, with the file it is for.
    pub(crate) turn: Option<(VfsUri, u8)>,
    /// Mermaid blocks (code-block indices) the user switched to their source, with the file
    /// they are for.
    pub(crate) diagram_source: Option<(VfsUri, Vec<usize>)>,
    pub find: crate::content_find_cmds::Find,
    /// Entries the grid last asked for: `(first, count)`.
    pub thumb_window: Option<(usize, usize)>,
    /// Playback of a video shown by this pane.
    pub video: Option<crate::video_cmds::VideoState>,
    pub audio: Option<crate::content_audio_cmds::AudioState>,
    /// View state of a shown PDF (pages, fit, colours, Fill & Sign).
    pub pdf: Option<crate::pdf_view::PdfView>,
    /// The Files pane being previewed (for the header).
    pub target: Option<PaneId>,
    /// Where the preview of which file is scrolled to; the UI writes it every frame.
    pub view_top: Option<(VfsUri, PreviewTop)>,
    /// A line (0-based) out of a number of lines the preview of the file should scroll to
    /// once; set when Edit mode closes so the preview opens where the editor was.
    pub reveal: Option<(VfsUri, usize, usize)>,
    render: render::RenderState,
}

impl ContentSlot {
    /// The pane shows a finished recursive folder summary (what `content.rescan` renews).
    pub fn shows_finished_folder_scan(&self) -> bool {
        matches!(&self.body, Body::Static(c)
            if matches!(c.as_ref(), Content::Dir(d) if d.recursive && !d.scanning))
    }

    /// The one file this pane shows: the only selected item, else the subject. `None`
    /// for several files at once.
    pub fn single_subject(&self) -> Option<&Entry> {
        match self.subjects.as_slice() {
            [one] => Some(one),
            [] => self.subject.as_ref(),
            _ => None,
        }
    }

    /// Whether long lines wrap: the choice made for this file, else on for text with a line longer
    /// than 4 000 characters (shown whole only when wrapped), else the preference `default`.
    pub fn wraps(&self, default: bool) -> bool {
        self.file
            .wrap
            .unwrap_or_else(|| default || self.has_long_lines())
    }

    /// The shown text is the first part of a large file whose rest is still being read.
    pub fn loading_rest(&self) -> bool {
        match &self.body {
            Body::Static(content) => match content.as_ref() {
                Content::Text(doc) => doc.loading,
                Content::Structured(doc) => doc.raw.loading,
                _ => false,
            },
            _ => false,
        }
    }

    /// The shown text has a line split over several rows.
    fn has_long_lines(&self) -> bool {
        let Body::Static(content) = &self.body else {
            return false;
        };
        match content.as_ref() {
            Content::Text(doc) => doc.has_long_lines(),
            // Pretty re-indents a one-line file into short lines: those decide, not the file's.
            Content::Structured(doc) => match (&doc.pretty, self.file.pretty) {
                (Ok(pretty), true) => pretty.has_long_lines(),
                _ => doc.raw.has_long_lines(),
            },
            _ => false,
        }
    }

    pub(crate) fn new() -> Self {
        Self {
            subject: None,
            subjects: Vec::new(),
            view_top: None,
            reveal: None,
            body: Body::Empty,
            pane: PaneSettings::default(),
            file: FileSettings::default(),
            turn: None,
            diagram_source: None,
            find: Default::default(),
            thumb_window: None,
            video: None,
            audio: None,
            pdf: None,
            target: None,
            render: render::RenderState::default(),
        }
    }

    /// Mermaid blocks of the current document shown as source instead of a diagram; another
    /// file starts with every diagram drawn.
    pub fn diagram_sources(&self) -> &[usize] {
        match (&self.diagram_source, &self.subject) {
            (Some((uri, blocks)), Some(subject)) if *uri == subject.uri => blocks,
            _ => &[],
        }
    }

    /// Quarter turns clockwise (0-3) to show the current picture with; another file starts
    /// upright again.
    pub fn image_turns(&self) -> u8 {
        match (&self.turn, &self.subject) {
            (Some((uri, turns)), Some(subject)) if *uri == subject.uri => *turns,
            _ => 0,
        }
    }

    pub fn log(&self) -> Option<&LogView> {
        match &self.body {
            Body::Log(l) => Some(l),
            _ => None,
        }
    }

    pub(crate) fn log_mut(&mut self) -> Option<&mut LogView> {
        match &mut self.body {
            Body::Log(l) => Some(l),
            _ => None,
        }
    }

    pub fn table(&self) -> Option<&crate::content_table::TableView> {
        match &self.body {
            Body::Table(t) => Some(t),
            _ => None,
        }
    }

    pub(crate) fn table_mut(&mut self) -> Option<&mut crate::content_table::TableView> {
        match &mut self.body {
            Body::Table(t) => Some(t),
            _ => None,
        }
    }
}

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

    pub(crate) fn is_snapshot(&self) -> bool {
        self.snapshot_id().is_some()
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

impl Session {
    /// The file on screen in Content pane `pane` and the backend to read it from: the
    /// editor's text for a live preview, else the file on disk.
    pub(crate) fn shown_file(&self, pane: PaneId) -> Result<ShownFile, FmError> {
        let slot = self
            .contents
            .slot(pane)
            .ok_or(FmError::Unsupported("no loaded content"))?;
        if let Some(ShownSource::Snapshot { text, .. }) = slot.source() {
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
