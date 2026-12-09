//! Shared media playback primitives. Device discovery, decoding and resampling belong on
//! workers; the UI reads snapshots and never touches an audio device.

mod book;
mod buffer;
mod decoder;
mod device;
mod eq;
mod ffmpeg_decoder;
mod pipeline;
mod player;
mod playlist;
pub mod probe;
mod queue;
mod stretch;
mod subtitle;

pub use book::{
    Chapter, FINISHED_FRACTION, FINISHED_TAIL_SECS, MAX_CHAPTER_TITLE, MAX_CHAPTERS, Timeline,
    chapter_index, is_finished, next_chapter, previous_chapter, progress, skip_target,
};
pub use buffer::{AudioConsumer, AudioProducer, Clock, audio_buffer};
pub use decoder::{AudioDecoder, AudioInfo, AudioTags, CoverArt, DecodedAudio};
pub use device::{AudioSink, DeviceSink};
pub use eq::{BAND_HZ, BANDS, EqSettings, MAX_BAND_DB, PRESETS};
pub use ffmpeg_decoder::set_tool_locator;
pub use pipeline::{AudioFormat, Gain, Pipeline};
pub use player::{AudioPlayer, PlaybackState, PlaybackStatus};
pub use playlist::{
    DvdFile, MAX_PLAYLIST_BYTES, MAX_PLAYLIST_LINE_BYTES, Playlist, PlaylistFormat, dvd_file,
    is_dvd_folder, parse_playlist, write_m3u8,
};
pub use queue::{Group, GroupRef, MAX_GROUP_NAME, MAX_GROUPS, MAX_QUEUE_ITEMS, Queue, RepeatMode};
pub use stretch::{MAX_SPEED, MIN_SPEED, Stretcher};
pub use subtitle::{
    Cue, Cues, ExternalName, MAX_ACTIVE, MAX_CUE_LINE_CHARS, MAX_CUE_LINES, MAX_CUE_MS, MAX_CUES,
    MAX_DELAY_MS, MAX_SUBTITLE_BYTES, SUBTITLE_EXTENSIONS, decode_subtitle_text, match_external,
    normalize_language, parse_subtitles,
};

use fm_vfs::FmError;

fn error(message: impl Into<String>) -> FmError {
    FmError::backend("media", message)
}
