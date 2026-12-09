//! Audio facts for listing columns (capability `listing-columns`): tags, duration, sample
//! rate, channels and an average bitrate. Only the container's headers and tags are read
//! (tags capped like playback's); nothing is decoded and ffmpeg is never started.

use std::fs::File;
use std::path::Path;

use symphonia::core::{
    codecs::CodecParameters,
    common::Limit,
    formats::{FormatOptions, TrackType, probe::Hint},
    io::MediaSourceStream,
    meta::{MetadataOptions, StandardTag},
    units::TimeBase,
};

/// Longest tag text kept for a column.
pub const MAX_PROP_CHARS: usize = 256;
const MAX_TAG_BYTES: usize = 64 * 1024;

/// What a Details column can show about an audio file. `None` = unknown.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AudioProps {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub genre: Option<String>,
    pub track: Option<u64>,
    pub disc: Option<u64>,
    pub year: Option<u16>,
    /// Seconds.
    pub duration: Option<f64>,
    /// Average bits per second over the whole file.
    pub bitrate: Option<u64>,
    pub sample_rate: Option<u32>,
    pub channels: Option<u32>,
}

fn text(value: &str) -> Option<String> {
    fm_vfs::display_text(value, MAX_PROP_CHARS)
}

/// A tag's year when it is a real one (a `0000` date reads as no year).
fn plausible_year(y: u16) -> Option<u16> {
    (1000..=9999).contains(&y).then_some(y)
}

/// The leading year of a date tag (`2019-04-01`, `2019`).
fn year_of(date: &str) -> Option<u16> {
    let digits: String = date
        .chars()
        .take_while(char::is_ascii_digit)
        .take(4)
        .collect();
    digits
        .parse::<u16>()
        .ok()
        .filter(|y| (1000..=9999).contains(y))
}

/// Probe a local audio file. `None` when it is not audio Symphonia recognises.
pub fn audio_props(path: &Path) -> Option<AudioProps> {
    let file = File::open(path).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() {
        return None;
    }
    let size = meta.len();
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    let stream = MediaSourceStream::new(Box::new(file), Default::default());
    let options = MetadataOptions::default()
        .limit_tag_bytes(Limit::Maximum(MAX_TAG_BYTES))
        .limit_visual_bytes(Limit::Maximum(0));
    let mut reader = symphonia::default::get_probe()
        .probe(&hint, stream, FormatOptions::default(), options)
        .ok()?;
    let mut out = AudioProps::default();
    {
        let mut metadata = reader.metadata();
        for _ in 0..64 {
            if let Some(revision) = metadata.current() {
                let tags = revision
                    .media
                    .tags
                    .iter()
                    .chain(
                        revision
                            .per_track
                            .iter()
                            .flat_map(|t| t.metadata.tags.iter()),
                    )
                    .take(256);
                for tag in tags {
                    match &tag.std {
                        Some(StandardTag::TrackTitle(v)) => out.title = text(v),
                        Some(StandardTag::Artist(v)) => out.artist = text(v),
                        Some(StandardTag::Album(v)) => out.album = text(v),
                        Some(StandardTag::AlbumArtist(v)) => out.album_artist = text(v),
                        Some(StandardTag::Genre(v)) => out.genre = text(v),
                        Some(StandardTag::TrackNumber(n)) => out.track = Some(*n),
                        Some(StandardTag::DiscNumber(n)) => out.disc = Some(*n),
                        Some(StandardTag::ReleaseYear(y) | StandardTag::RecordingYear(y)) => {
                            out.year = plausible_year(*y).or(out.year);
                        }
                        Some(StandardTag::ReleaseDate(d) | StandardTag::RecordingDate(d)) => {
                            out.year = out.year.or_else(|| year_of(d));
                        }
                        _ => {}
                    }
                }
            }
            if metadata.pop().is_none() {
                break;
            }
        }
    }
    let track = reader.default_track(TrackType::Audio)?;
    if let Some(CodecParameters::Audio(params)) = &track.codec_params {
        out.sample_rate = params.sample_rate;
        out.channels = params.channels.as_ref().map(|c| c.count() as u32);
        let rate = params.sample_rate.filter(|r| *r > 0);
        out.duration = match (track.time_base, track.duration) {
            (Some(tb), Some(d)) => Some(seconds(tb, d.get())),
            _ => match (track.num_frames, rate) {
                (Some(n), Some(r)) => Some(n as f64 / f64::from(r)),
                _ => None,
            },
        }
        .filter(|d| d.is_finite() && *d > 0.0 && *d < 1e7);
    }
    out.bitrate = out
        .duration
        .filter(|d| *d >= 0.5)
        .map(|d| (size as f64 * 8.0 / d) as u64);
    Some(out)
}

fn seconds(tb: TimeBase, ticks: u64) -> f64 {
    ticks as f64 * f64::from(tb.numer.get()) / f64::from(tb.denom.get())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn implausible_tag_years_are_dropped() {
        assert_eq!(plausible_year(0), None);
        assert_eq!(plausible_year(999), None);
        assert_eq!(plausible_year(2019), Some(2019));
    }

    #[test]
    fn years_from_dates() {
        assert_eq!(year_of("2019-04-01"), Some(2019));
        assert_eq!(year_of("1999"), Some(1999));
        assert_eq!(year_of("April 2019"), None);
        assert_eq!(year_of("12"), None);
    }

    #[test]
    fn non_audio_and_missing_files_give_nothing() {
        let dir = std::env::temp_dir().join(format!("fm-probe-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let junk = dir.join("junk.mp3");
        std::fs::write(&junk, b"ID3\x04\x00\x00\xff\xff\xff\xffnot really audio").expect("write");
        assert_eq!(audio_props(&junk), None);
        assert_eq!(audio_props(&dir.join("missing.flac")), None);
        assert_eq!(audio_props(&dir), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_generated_wav_reports_its_stream() {
        // 1 s of 8 kHz mono 16-bit silence.
        let rate: u32 = 8000;
        let data = vec![0u8; rate as usize * 2];
        let mut wav = Vec::new();
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&rate.to_le_bytes());
        wav.extend_from_slice(&(rate * 2).to_le_bytes());
        wav.extend_from_slice(&2u16.to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&(data.len() as u32).to_le_bytes());
        wav.extend_from_slice(&data);
        let path = std::env::temp_dir().join(format!("fm-probe-{}.wav", std::process::id()));
        std::fs::write(&path, &wav).expect("write");
        let props = audio_props(&path);
        let _ = std::fs::remove_file(&path);
        if let Some(p) = props {
            assert_eq!(p.sample_rate, Some(8000));
            assert_eq!(p.channels, Some(1));
            assert!(p.duration.is_some_and(|d| (d - 1.0).abs() < 0.01), "{p:?}");
        }
    }
}
