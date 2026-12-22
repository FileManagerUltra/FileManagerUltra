//! Builds a slot for a test without rendering a file: the one way in from outside this module.
//! Compiled for tests only (`fm-ui` turns the `slot-fixture` feature on as a dev-dependency).

use fm_layout::PaneId;
use fm_vfs::{Entry, VfsUri};

use super::ContentSlot;
use crate::Session;
use crate::content_cmds::Body;
use crate::video_cmds::VideoState;

/// The slot of one pane, open to a test.
pub struct SlotFixture<'a>(&'a mut ContentSlot);

impl Session {
    /// The slot of `pane`, made when the pane has none yet.
    pub fn slot_fixture(&mut self, pane: PaneId) -> SlotFixture<'_> {
        SlotFixture(
            self.contents
                .slots
                .entry(pane)
                .or_insert_with(ContentSlot::new),
        )
    }
}

impl ContentSlot {
    /// A slot that is in no pane.
    #[cfg(test)]
    pub(crate) fn fixture(&mut self) -> SlotFixture<'_> {
        SlotFixture(self)
    }
}

impl<'a> SlotFixture<'a> {
    /// Shows `body` for `entry`.
    pub fn show(self, entry: Entry, body: Body) -> Self {
        self.entry(entry).body(body)
    }

    /// The body is about `entry`, whatever it shows.
    pub fn entry(self, entry: Entry) -> Self {
        self.0.subject = Some(entry);
        self
    }

    /// Shows `body`, for whatever entry the slot has.
    pub fn body(self, body: Body) -> Self {
        self.0.body = body;
        self
    }

    /// Its entry is another file with the same data.
    pub fn uri(self, uri: VfsUri) -> Self {
        if let Some(entry) = &mut self.0.subject {
            entry.uri = uri;
        }
        self
    }

    pub fn scale(self, scale: f32) -> Self {
        self.0.pane.scale = scale;
        self
    }

    pub fn wrap(self, wrap: bool) -> Self {
        self.0.file.wrap = Some(wrap);
        self
    }

    /// The player of the video it shows.
    pub fn video(self) -> Option<&'a mut VideoState> {
        self.0.video.as_mut()
    }

    /// Takes that player away.
    pub fn take_video(self) -> Option<VideoState> {
        self.0.video.take()
    }

    /// Its player is playing, `seconds` from the start.
    pub fn playing_at(self, seconds: f64) -> Self {
        if let Some(video) = &mut self.0.video {
            video.pos = seconds;
            video.playing = true;
        }
        if let Some(audio) = &mut self.0.audio {
            audio.position = seconds;
            audio.playing = true;
        }
        self
    }
}
