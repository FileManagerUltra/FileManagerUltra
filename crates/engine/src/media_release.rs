//! Let go of files that are playing before a job deletes, moves or renames them.
//!
//! On Windows a file ffmpeg has open cannot be deleted or renamed. The players are stopped
//! on the UI thread, which never waits; the job waits until their workers have really ended.

use std::any::Any;
use std::sync::Weak;
use std::time::{Duration, Instant};

use fm_vfs::{Scheme, VfsUri};

use crate::Session;
use crate::audio_owner::AudioOwner;
use crate::fileops::OpRequest;

/// Alive for as long as a player's worker is.
pub(crate) type Worker = Weak<dyn Any + Send + Sync>;

/// A worker that hangs must not hold the job forever; the job then reports the file as in use.
const RELEASE_TIMEOUT: Duration = Duration::from_secs(3);
const RELEASE_TICK: Duration = Duration::from_millis(5);

impl OpRequest {
    /// Items whose path this request takes away.
    fn taken_away(&self) -> Vec<VfsUri> {
        match self {
            Self::Trash { sources }
            | Self::DeletePermanent { sources }
            | Self::Move { sources, .. } => sources.clone(),
            Self::Rename { uri, .. } => vec![uri.clone()],
            Self::Undo(_) => self.uris(),
            _ => Vec::new(),
        }
    }
}

impl Session {
    /// Stop the players that would block `request`; the job waits for the result with
    /// [`wait_released`]. Other systems let an open file go, so playback continues there.
    pub(crate) fn release_for(&mut self, request: &OpRequest) -> Vec<Worker> {
        if cfg!(windows) {
            self.release_playing(&request.taken_away())
        } else {
            Vec::new()
        }
    }

    /// Pause every player of a local file in `items` (or inside a folder of them) and close
    /// the file. The position is kept, so Play continues if the file is still there.
    fn release_playing(&mut self, items: &[VfsUri]) -> Vec<Worker> {
        let hit = |file: &VfsUri| {
            file.scheme() == Scheme::File
                && items.iter().any(|item| item.is_same_or_descendant_of(file))
        };
        let mut workers = Vec::new();
        for slot in self.contents.slots.values_mut() {
            if !slot.subject().is_some_and(|entry| hit(&entry.uri)) {
                continue;
            }
            if let Some(video) = slot.video_mut() {
                workers.extend(video.worker());
                video.pause();
            }
            if let Some(audio) = slot.audio_mut() {
                workers.extend(audio.worker());
                audio.stop();
            }
        }
        if self.media.queue.current().is_some_and(hit) {
            workers.extend(self.media.release_file());
            self.release_audio(AudioOwner::Media);
        }
        self.reconcile_audio_owner();
        workers
    }
}

/// Block (on a job worker) until every player has closed its file, at most for a while.
pub(crate) fn wait_released(workers: &[Worker], cancelled: &dyn Fn() -> bool) {
    let deadline = Instant::now() + RELEASE_TIMEOUT;
    while workers.iter().any(|worker| worker.strong_count() > 0)
        && !cancelled()
        && Instant::now() < deadline
    {
        std::thread::sleep(RELEASE_TICK);
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]
    use super::*;
    use crate::content_cmds::Body;
    use crate::video_cmds::pump;
    use fm_content::{Content, MetaDoc, VideoInfo};
    use fm_layout::PaneId;
    use fm_vfs::{Entry, EntryKind};
    use serde_json::json;
    use std::sync::Arc;

    fn uri(s: &str) -> VfsUri {
        VfsUri::parse(s).expect("uri")
    }

    /// A Content pane with the video at `path`, playing from second 3.
    fn playing(path: &str) -> (Session, PaneId) {
        let mut s = Session::new().expect("session");
        s.dispatch("pane.kind.set", &json!({"kind": "content"}))
            .expect("content");
        let pane = s.layout.focused();
        let video = VideoInfo {
            path: path.into(),
            range: None,
            width: 320,
            height: 240,
            fps: 25.0,
            duration: 30.0,
            audio: None,
            audio_delay: 0.0,
            tracks: Default::default(),
        };
        s.slot_fixture(pane).show(
            Entry::new(uri(path), EntryKind::File),
            Body::Static(Arc::new(Content::Meta(MetaDoc {
                rows: vec![],
                hint: None,
                poster: None,
                audio: None,
                video: Some(video),
            }))),
        );
        s.video_tick();
        let video = s.slot_fixture(pane).video().expect("video");
        video.playing = true;
        video.pos = 3.0;
        (s, pane)
    }

    #[test]
    fn only_a_player_of_an_item_or_of_a_file_inside_it_is_stopped() {
        for (item, stops) in [
            ("/films/a.mp4", true),
            ("/films", true),
            ("/films/a.mp4.txt", false),
            ("/films/b.mp4", false),
            ("sftp://u@host/films/a.mp4", false),
        ] {
            let (mut s, pane) = playing("/films/a.mp4");
            s.release_playing(&[uri(item)]);
            let video = s.slot_fixture(pane).video().expect("video");
            assert_eq!(video.playing, !stops, "{item}");
            assert!((video.pos - 3.0).abs() < 1e-9, "the position is kept");
        }
    }

    #[test]
    fn the_media_pane_lets_go_of_its_current_file() {
        let mut s = Session::new().expect("session");
        s.media.queue.enqueue(uri("/music/a.mp3")).expect("queue");
        s.media.queue.select(0).expect("select");
        s.media.playing = true;
        s.media.position = 7.0;
        s.release_playing(&[uri("/music/b.mp3")]);
        assert!(s.media.playing);
        s.release_playing(&[uri("/music")]);
        assert!(!s.media.playing);
        assert_eq!(s.media.position, 7.0);
        assert_eq!(s.media.queue.items().len(), 1, "the playlist is untouched");
    }

    #[test]
    fn requests_that_leave_the_file_in_place_stop_nothing() {
        let file = uri("/films/a.mp4");
        let copy = OpRequest::Copy {
            sources: vec![file.clone()],
            dest: uri("/other"),
            policy: fm_ops::ConflictPolicy::Ask,
        };
        assert!(copy.taken_away().is_empty());
        let rename = OpRequest::Rename {
            uri: file.clone(),
            name: "b.mp4".into(),
        };
        assert_eq!(rename.taken_away(), [file]);
    }

    #[test]
    fn waiting_ends_when_the_worker_has_ended_and_not_before() {
        let alive: Arc<dyn Any + Send + Sync> = Arc::new(());
        let worker = Arc::downgrade(&alive);
        wait_released(std::slice::from_ref(&worker), &|| true); // Cancelled: returns at once.
        assert_eq!(worker.strong_count(), 1);
        let ending = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            drop(alive);
        });
        wait_released(std::slice::from_ref(&worker), &|| false);
        assert_eq!(worker.strong_count(), 0);
        ending.join().expect("join");
    }

    #[test]
    fn a_running_decoder_has_ended_after_the_wait() {
        let Some(ffmpeg) = fm_content::video::find_tool("ffmpeg") else {
            return;
        };
        let dir = tempfile::tempdir().expect("tmp");
        let clip = dir.path().join("clip.mkv");
        let made = std::process::Command::new(ffmpeg)
            .args(["-v", "error", "-f", "lavfi", "-i"])
            .arg("testsrc=size=320x240:rate=25:duration=30")
            .args(["-c:v", "mpeg4", "-y"])
            .arg(&clip)
            .status();
        assert!(made.is_ok_and(|s| s.success()));
        let path = clip.to_string_lossy();
        let (mut s, pane) = playing(&path);
        let video = s.slot_fixture(pane).video().expect("video");
        video.width = Some(320);
        video.restart();
        let deadline = Instant::now() + Duration::from_secs(8);
        while video.frame.is_none() {
            pump(video);
            assert!(Instant::now() < deadline, "no frame: {:?}", video.error);
            std::thread::sleep(RELEASE_TICK);
        }
        let workers = s.release_playing(&[uri(&path)]);
        assert_eq!(workers.len(), 1);
        wait_released(&workers, &|| false);
        assert!(workers.iter().all(|worker| worker.strong_count() == 0));
        std::fs::remove_file(&clip).expect("nothing holds the file");
    }
}
