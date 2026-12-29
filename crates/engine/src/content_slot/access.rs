//! What other modules may read of a slot, and the few things they may change.
//!
//! The shown entries and the body are read-only here: they change only with an accepted render
//! ([`super::render`]) or a body that stands for the same file ([`ContentSlot::show`]).

use std::sync::Arc;

use fm_vfs::{Entry, VfsUri};

use super::{ContentSlot, FileSettings, PaneSettings};
use crate::content_audio_cmds::AudioState;
use crate::content_cmds::{Body, PreviewTop};
use crate::content_find_cmds::Find;
use crate::pdf_view::PdfView;
use crate::video_cmds::VideoState;
use fm_content::Content;
use fm_content::table::TableDoc;
use fm_layout::PaneId;

impl ContentSlot {
    /// What the body is about; the first one for several files.
    pub fn subject(&self) -> Option<&Entry> {
        self.subject.as_ref()
    }

    pub fn subjects(&self) -> &[Entry] {
        &self.subjects
    }

    /// The first thumbnail selected in this pane's grid.
    pub fn thumb_selected(&self) -> Option<&VfsUri> {
        self.thumb_selected.as_ref()
    }

    pub fn set_thumb_selected(&mut self, uri: Option<VfsUri>) {
        self.thumb_selected = uri;
    }

    pub fn body(&self) -> &Body {
        &self.body
    }

    /// View settings that stay when another file is shown.
    pub fn pane(&self) -> &PaneSettings {
        &self.pane
    }

    pub(crate) fn pane_mut(&mut self) -> &mut PaneSettings {
        &mut self.pane
    }

    /// View settings of the shown file; another file starts with its own.
    pub fn file(&self) -> &FileSettings {
        &self.file
    }

    pub(crate) fn file_mut(&mut self) -> &mut FileSettings {
        &mut self.file
    }

    pub fn find(&self) -> &Find {
        &self.find
    }

    pub(crate) fn find_mut(&mut self) -> &mut Find {
        &mut self.find
    }

    /// The raw text of `table` as a text document; the same one as long as the table is.
    pub(crate) fn table_text(&mut self, table: &Arc<TableDoc>) -> Arc<Content> {
        if let Some((of, text)) = &self.table_text
            && Arc::ptr_eq(of, table)
        {
            return text.clone();
        }
        let text = Arc::new(Content::Text(table.raw.clone()));
        self.table_text = Some((table.clone(), text.clone()));
        text
    }

    /// Playback of a video shown by this pane.
    pub fn video(&self) -> Option<&VideoState> {
        self.video.as_ref()
    }

    pub(crate) fn video_mut(&mut self) -> Option<&mut VideoState> {
        self.video.as_mut()
    }

    /// Returns the player it replaces.
    pub(crate) fn set_video(&mut self, video: Option<VideoState>) -> Option<VideoState> {
        std::mem::replace(&mut self.video, video)
    }

    pub fn audio(&self) -> Option<&AudioState> {
        self.audio.as_ref()
    }

    pub(crate) fn audio_mut(&mut self) -> Option<&mut AudioState> {
        self.audio.as_mut()
    }

    /// Returns the player it replaces.
    pub(crate) fn set_audio(&mut self, audio: Option<AudioState>) -> Option<AudioState> {
        std::mem::replace(&mut self.audio, audio)
    }

    /// View state of a shown PDF (pages, fit, colours, Fill & Sign).
    pub fn pdf(&self) -> Option<&PdfView> {
        self.pdf.as_ref()
    }

    pub(crate) fn pdf_mut(&mut self) -> Option<&mut PdfView> {
        self.pdf.as_mut()
    }

    pub(crate) fn set_pdf(&mut self, pdf: Option<PdfView>) {
        self.pdf = pdf;
    }

    /// The Files pane being previewed (for the header).
    pub fn target(&self) -> Option<PaneId> {
        self.target
    }

    pub(crate) fn set_target(&mut self, target: Option<PaneId>) {
        self.target = target;
    }

    /// Entries the grid last asked for: `(first, count)`.
    pub fn thumb_window(&self) -> Option<(usize, usize)> {
        self.thumb_window
    }

    /// Returns the window it replaces.
    pub(crate) fn set_thumb_window(
        &mut self,
        window: Option<(usize, usize)>,
    ) -> Option<(usize, usize)> {
        std::mem::replace(&mut self.thumb_window, window)
    }

    /// Another body for the source that is on screen: an accepted result, or the same document
    /// opened further (an unlocked PDF).
    pub(crate) fn show(&mut self, body: Body) {
        self.body = body;
    }

    /// Turns the shown picture `step` quarters clockwise; false when nothing is shown.
    pub(crate) fn turn_image(&mut self, step: u8) -> bool {
        let turns = (self.image_turns() + step) % 4;
        self.turn = self.subject.as_ref().map(|e| (e.uri.clone(), turns));
        self.turn.is_some()
    }

    /// Switches a Mermaid block between its diagram and its source; false when nothing is
    /// shown.
    pub(crate) fn toggle_diagram_source(&mut self, block: usize) -> bool {
        let mut blocks = self.diagram_sources().to_vec();
        if let Some(at) = blocks.iter().position(|b| *b == block) {
            blocks.remove(at);
        } else {
            blocks.push(block);
        }
        self.diagram_source = self.subject.as_ref().map(|e| (e.uri.clone(), blocks));
        self.diagram_source.is_some()
    }

    /// Where the preview of which file is scrolled to.
    pub fn view_top(&self) -> Option<&(VfsUri, PreviewTop)> {
        self.view_top.as_ref()
    }

    /// The UI tells every frame where the shown file is scrolled to.
    pub fn set_view_top(&mut self, top: Option<PreviewTop>) {
        self.view_top = self.single_subject().map(|e| e.uri.clone()).zip(top);
    }

    /// The preview of `uri` opens at `line` (0-based) out of `lines`.
    pub(crate) fn set_reveal(&mut self, uri: VfsUri, line: usize, lines: usize) {
        self.reveal = Some((uri, line, lines));
    }

    /// The line to scroll to and the number of lines it was counted in: once, when the text of
    /// the file it is for is on screen. Dropped when the pane shows another file.
    pub fn take_reveal(&mut self) -> Option<(usize, usize)> {
        let (uri, _, _) = self.reveal.as_ref()?;
        if self.single_subject().map(|e| &e.uri) != Some(uri) {
            self.reveal = None;
            return None;
        }
        let shown = match &self.body {
            Body::Static(p) => matches!(
                &**p,
                Content::Text(_)
                    | Content::Structured(_)
                    | Content::Markdown(_)
                    | Content::Table(_)
            ),
            Body::Table(_) => self.file.source,
            _ => false,
        };
        if !shown {
            return None;
        }
        self.reveal.take().map(|(_, line, lines)| (line, lines))
    }
}
