//! Turns a file into a plain [`Content`] model: content sniffing, decoding, highlighting,
//! pretty-printing, images, hex and log parsing. No UI types and no threads of its own;
//! the engine runs [`render`] on a job lane. Everything read from disk is hostile:
//! sizes are capped, dimensions are checked from headers, and parsers are depth-limited.

pub mod audio;
pub mod dir;
pub mod dvd_iso;
pub mod fonts;
pub mod hex;
pub mod highlight;
pub mod image_prev;
pub mod log;
pub mod markdown;
pub mod mermaid;
pub mod notices;
pub mod pdf_prev;
pub mod pixels;
pub mod platform;
pub mod player;
pub mod props;
pub mod raw_prev;
pub mod rtf;
pub mod snapshot;
pub mod sniff;
pub mod structured;
pub mod subtitles;
pub mod svg;
pub mod table;
pub mod text;
pub mod textdoc;
pub mod thumbs;
pub mod video;

use std::time::SystemTime;

use fm_vfs::{Entry, FmError, Vfs};

pub use highlight::{Class, Span};
pub use sniff::Kind;
pub use structured::Format;
pub use textdoc::TextDoc;

/// Hard limits for one preview. Tests shrink them.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// Bytes read for text previews.
    pub text_bytes: usize,
    /// Highlighted lines kept (Markdown, tables and logs: lines kept).
    pub text_lines: usize,
    /// Bytes read for the plain text and data previews, shown whole: the vim-like view
    /// holds the text once and lays out only the rows in sight.
    pub text_view_bytes: usize,
    /// Rows kept by the plain text and data previews.
    pub text_rows: usize,
    /// Largest file the Pretty toggle will parse.
    pub pretty_bytes: u64,
    /// Encoded image size.
    pub image_bytes: u64,
    /// Decoded pixels.
    pub image_pixels: u64,
    /// Longest edge of the stored RGBA preview.
    pub image_edge: u32,
    /// Animation frames kept.
    pub gif_frames: usize,
    /// Bytes shown in the hex dump.
    pub hex_bytes: usize,
    /// Directory entries counted.
    pub dir_entries: usize,
    /// Directory entries kept for the thumbnail grid.
    pub dir_items: usize,
    /// Entries visited by a recursive folder scan (files, folders and other nodes).
    pub dir_scan_entries: usize,
    /// Subfolder listings opened by a recursive folder scan.
    pub dir_scan_dirs: usize,
    /// Levels below the previewed folder a recursive scan descends.
    pub dir_scan_depth: usize,
    /// Wall-clock budget of a recursive folder scan.
    pub dir_scan_millis: u64,
}

impl Limits {
    /// A recursive scan that runs to completion (cancelled by the caller, not by a budget);
    /// the caps only exist to stop a pathological tree from running forever.
    pub fn unbounded_scan() -> Self {
        Self {
            dir_scan_entries: 100_000_000,
            dir_scan_dirs: 10_000_000,
            dir_scan_depth: 512,
            dir_scan_millis: 24 * 3600 * 1000,
            dir_entries: 100_000_000,
            ..Self::default()
        }
    }
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            text_bytes: 1 << 20,
            text_lines: 20_000,
            text_view_bytes: 1 << 30,
            text_rows: usize::MAX,
            pretty_bytes: 16 << 20,
            image_bytes: 64 << 20,
            image_pixels: 100_000_000,
            image_edge: 2048,
            gif_frames: 120,
            hex_bytes: 4096,
            dir_entries: 100_000,
            dir_items: 5_000,
            dir_scan_entries: 25_000,
            dir_scan_dirs: 2_000,
            dir_scan_depth: 32,
            dir_scan_millis: 4_000,
        }
    }
}

/// What is being previewed.
#[derive(Clone, Debug)]
pub struct Subject {
    pub entry: Entry,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StructDoc {
    pub format: Format,
    pub raw: TextDoc,
    /// Re-indented form, or why it is unavailable (invalid, too large).
    pub pretty: Result<TextDoc, String>,
    /// Caveat shown next to the Pretty button (e.g. comments are dropped).
    pub pretty_note: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ImageDoc {
    pub width: u32,
    pub height: u32,
    /// Frames of `width * height * 4` RGBA bytes with their delay in ms.
    pub frames: Vec<(Vec<u8>, u32)>,
    /// Source dimensions when the stored image was downscaled.
    pub original: (u32, u32),
    pub format: &'static str,
}

/// An SVG file: the drawing (or why it could not be drawn) and its XML source.
#[derive(Clone, Debug, PartialEq)]
pub struct SvgDoc {
    /// `original` is the declared size; the raster is larger or smaller so Fit stays sharp.
    pub image: Result<ImageDoc, String>,
    pub source: StructDoc,
}

#[derive(Clone, Debug, PartialEq)]
pub struct HexDoc {
    pub bytes: Vec<u8>,
    pub total: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DirDoc {
    pub files: usize,
    pub dirs: usize,
    pub other: usize,
    pub bytes: u64,
    pub newest: Option<(String, SystemTime)>,
    pub truncated: bool,
    /// Visible children (folders first, then by name) for the thumbnail grid.
    /// When `recursive`, `name` is the path relative to the previewed folder.
    pub items: Vec<Entry>,
    /// More children exist than `items` holds.
    pub items_truncated: bool,
    /// The totals include every subfolder below the previewed one.
    pub recursive: bool,
    /// Subfolders whose listing could not be read (permission, vanished, dead share).
    pub unreadable: usize,
    /// Recursive scans: subfolders not walked because another filesystem is mounted there
    /// (`/proc`, `/dev`, a USB disk); their contents are not on the scanned volume.
    pub other_filesystems: usize,
    pub oldest: Option<(String, SystemTime)>,
    pub largest: Option<(String, u64)>,
    pub hidden: usize,
    /// Recursive scans: each direct subfolder → (files, bytes) below it; at most `SUBDIRS_MAX`.
    pub subdirs: std::collections::BTreeMap<String, (usize, u64)>,
    /// A recursive scan is still running; the totals are partial.
    pub scanning: bool,
    /// When a finished recursive scan was made; set on results the engine keeps for
    /// reuse, so the summary can say how old they are.
    pub scanned_at: Option<SystemTime>,
    /// Something changed under the folder after this kept scan was made.
    pub outdated: bool,
    /// The user stopped the scan: the totals only cover what was counted before that.
    pub stopped: bool,
    /// File type (lower-case extension, empty for none) → (files, bytes); at most
    /// `TYPES_MAX`, what does not fit any more is counted under [`OTHER_TYPES`].
    pub types: std::collections::BTreeMap<String, (usize, u64)>,
}

impl DirDoc {
    /// A copy without the entry list (which can take megabytes), for who only shows totals.
    pub fn without_items(&self) -> Self {
        Self {
            files: self.files,
            dirs: self.dirs,
            other: self.other,
            bytes: self.bytes,
            newest: self.newest.clone(),
            truncated: self.truncated,
            items: Vec::new(),
            items_truncated: self.items_truncated,
            recursive: self.recursive,
            unreadable: self.unreadable,
            other_filesystems: self.other_filesystems,
            oldest: self.oldest.clone(),
            largest: self.largest.clone(),
            hidden: self.hidden,
            subdirs: self.subdirs.clone(),
            scanning: self.scanning,
            scanned_at: self.scanned_at,
            outdated: self.outdated,
            stopped: self.stopped,
            types: self.types.clone(),
        }
    }

    /// Totals of nothing yet.
    pub fn empty(recursive: bool) -> Self {
        Self {
            files: 0,
            dirs: 0,
            other: 0,
            bytes: 0,
            newest: None,
            truncated: false,
            items: Vec::new(),
            items_truncated: false,
            recursive,
            unreadable: 0,
            other_filesystems: 0,
            oldest: None,
            largest: None,
            hidden: 0,
            subdirs: Default::default(),
            scanning: false,
            scanned_at: None,
            outdated: false,
            stopped: false,
            types: Default::default(),
        }
    }
}

pub const SUBDIRS_MAX: usize = 10_000;
pub const TYPES_MAX: usize = 1_000;
/// The key in `DirDoc::types` for files of all types beyond `TYPES_MAX`; no extension
/// holds a `/`.
pub const OTHER_TYPES: &str = "/other";

#[derive(Clone, Debug, PartialEq)]
pub struct MetaDoc {
    pub rows: Vec<(String, String)>,
    pub hint: Option<String>,
    /// A frame to show under the rows (video posters).
    pub poster: Option<Box<ImageDoc>>,
    /// Set when the video can be played in the pane.
    pub video: Option<VideoInfo>,
    /// Local audio metadata and playback source; loaded on an engine worker.
    pub audio: Option<audio::AudioDoc>,
}

/// What the player needs to know about a local video.
#[derive(Clone, Debug, PartialEq)]
pub struct VideoInfo {
    /// Absolute local path (checked again before it reaches ffmpeg).
    pub path: String,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    /// Seconds; 0 when unknown.
    pub duration: f64,
    /// Native format of the first audio stream, if present and supported.
    pub audio: Option<fm_media::AudioFormat>,
    /// Delay of the first audio stream relative to the container timeline.
    pub audio_delay: f64,
    /// Embedded audio and subtitle streams; empty when only `audio` is known.
    pub tracks: Tracks,
    /// Byte range of `path` that holds the video (a DVD image's main title), read through
    /// ffmpeg's `subfile` protocol; `None` plays the whole file.
    pub range: Option<(u64, u64)>,
}

/// Embedded streams of a video, in container order and capped at [`MAX_TRACKS`] each.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tracks {
    pub audio: Vec<AudioTrack>,
    pub subtitles: Vec<SubtitleTrack>,
    /// Audio stream decoded by the player: an index into `audio`.
    pub selected_audio: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AudioTrack {
    /// Display text from the stream's language, title and codec, sanitized and capped.
    pub label: String,
    /// `None` when the stream cannot be decoded, which makes it unselectable.
    pub format: Option<fm_media::AudioFormat>,
    pub delay: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SubtitleTrack {
    pub label: String,
    /// Text codecs (SubRip, ASS, WebVTT, mov_text…) can be extracted and drawn;
    /// bitmap tracks (PGS, VobSub) cannot yet.
    pub text: bool,
    /// Container language tag, sanitized; `None` when missing or "und".
    pub language: Option<String>,
}

pub const MAX_TRACKS: usize = 16;

impl VideoInfo {
    /// The `-protocol_whitelist` and `-i` values that make ffmpeg read this video.
    pub fn ffmpeg_input(&self) -> Option<(&'static str, String)> {
        video::input_for(&self.path, self.range)
    }

    /// Format and start delay of the selected audio stream.
    pub fn audio_source(&self) -> Option<(fm_media::AudioFormat, f64)> {
        if self.tracks.audio.is_empty() {
            return self.audio.map(|format| (format, self.audio_delay));
        }
        let track = self.tracks.audio.get(self.tracks.selected_audio)?;
        Some((track.format?, track.delay))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Content {
    Text(TextDoc),
    Structured(StructDoc),
    Markdown(markdown::MdDoc),
    Image(ImageDoc),
    Svg(SvgDoc),
    Hex(HexDoc),
    Dir(DirDoc),
    Log(log::LogDoc),
    Meta(MetaDoc),
    /// A PDF document (pages rendered by the engine's PDF pool).
    Pdf(pdf_prev::PdfDoc),
    /// Delimited text; the engine opens the whole file in the background.
    Table(Box<table::TableDoc>),
    Error(String),
}

/// Basic metadata rows shared by the cards.
pub fn base_meta(e: &Entry) -> Vec<(String, String)> {
    let mut rows = vec![("Name".to_string(), e.name.clone())];
    if let Some(s) = e.size {
        rows.push(("Size".into(), format!("{s} bytes")));
    }
    rows
}

/// Per-request choices that change the preview model (not the global limits).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RenderOpts {
    /// Directory previews count and list every file below the folder.
    pub recursive: bool,
    /// Directory previews list hidden entries too.
    pub show_hidden: bool,
}

/// Preview `entry`, never panicking: a parser panic becomes an error card.
pub fn render(vfs: &dyn Vfs, entry: &Entry, limits: &Limits) -> Content {
    render_with(vfs, entry, limits, RenderOpts::default())
}

/// [`render`] with per-request options.
pub fn render_with(vfs: &dyn Vfs, entry: &Entry, limits: &Limits, opts: RenderOpts) -> Content {
    render_with_log_limits(vfs, entry, limits, opts, &log::LogLimits::default())
}

/// Render with a shared-budget allocation for log windows in a multi-file preview.
pub fn render_with_log_limits(
    vfs: &dyn Vfs,
    entry: &Entry,
    limits: &Limits,
    opts: RenderOpts,
    logs: &log::LogLimits,
) -> Content {
    render_caught(vfs, entry, limits, opts, logs, Detection::Builtin, None)
}

/// Render using user filename associations, with content-only fallback when unmatched.
pub fn render_configured(
    vfs: &dyn Vfs,
    entry: &Entry,
    limits: &Limits,
    opts: RenderOpts,
    logs: &log::LogLimits,
    association: Option<Kind>,
) -> Content {
    render_caught(
        vfs,
        entry,
        limits,
        opts,
        logs,
        Detection::Configured(association),
        None,
    )
}

/// Files larger than this show their first part while the rest is read.
pub const FIRST_SCREEN_BYTES: usize = 1 << 20;

/// [`render_configured`], handing a text or data file larger than [`FIRST_SCREEN_BYTES`]
/// to `first` as soon as its start is read (marked `loading`), then returning the whole.
pub fn render_configured_progressive(
    vfs: &dyn Vfs,
    entry: &Entry,
    limits: &Limits,
    opts: RenderOpts,
    logs: &log::LogLimits,
    association: Option<Kind>,
    first: &dyn Fn(Content),
) -> Content {
    render_caught(
        vfs,
        entry,
        limits,
        opts,
        logs,
        Detection::Configured(association),
        Some(first),
    )
}

/// The start of a large text or data file, shown while the rest is read.
fn first_screen(vfs: &dyn Vfs, entry: &Entry, limits: &Limits, kind: &Kind) -> Option<Content> {
    let large = entry
        .size
        .is_some_and(|size| size > FIRST_SCREEN_BYTES as u64)
        && limits.text_view_bytes > FIRST_SCREEN_BYTES;
    if !large {
        return None;
    }
    let head = Limits {
        text_view_bytes: FIRST_SCREEN_BYTES,
        pretty_bytes: 0,
        ..*limits
    };
    match kind {
        Kind::Text(lang) => match text::render_text(vfs, entry, &head, lang).ok()? {
            Content::Text(mut doc) => {
                doc.loading = true;
                Some(Content::Text(doc))
            }
            _ => None,
        },
        Kind::Structured(f) => match structured::render(vfs, entry, &head, *f).ok()? {
            Content::Structured(mut doc) => {
                doc.raw.loading = true;
                doc.pretty = Err("the file is still loading".into());
                Some(Content::Structured(doc))
            }
            _ => None,
        },
        _ => None,
    }
}

enum Detection {
    Builtin,
    Configured(Option<Kind>),
}

fn render_caught(
    vfs: &dyn Vfs,
    entry: &Entry,
    limits: &Limits,
    opts: RenderOpts,
    logs: &log::LogLimits,
    detection: Detection,
    first: Option<&dyn Fn(Content)>,
) -> Content {
    let run = std::panic::AssertUnwindSafe(|| {
        render_inner(vfs, entry, limits, opts, logs, detection, first)
    });
    match std::panic::catch_unwind(run) {
        Ok(Ok(p)) => p,
        Ok(Err(e)) => Content::Error(e.to_string()),
        Err(_) => Content::Error("the preview failed to render this file".into()),
    }
}

fn render_inner(
    vfs: &dyn Vfs,
    entry: &Entry,
    limits: &Limits,
    opts: RenderOpts,
    logs: &log::LogLimits,
    detection: Detection,
    first: Option<&dyn Fn(Content)>,
) -> Result<Content, FmError> {
    if entry.is_dir_like() {
        return dir::summarize_cancellable(
            vfs,
            entry,
            limits,
            opts.recursive,
            opts.show_hidden,
            None,
            None,
        )
        .map(Content::Dir);
    }
    if !entry.is_file() && !entry.is_symlink() {
        return Ok(Content::Meta(MetaDoc {
            rows: base_meta(entry),
            hint: Some("Special files are never opened.".into()),
            poster: None,
            video: None,
            audio: None,
        }));
    }
    let head = read_head(vfs, entry, 8192)?;
    let kind = match detection {
        Detection::Configured(association) => {
            sniff::configured(entry.uri.path_str(), &head, association)
        }
        Detection::Builtin => sniff::sniff(entry.uri.path_str(), &head),
    };
    if let Some(first) = first
        && let Some(content) = first_screen(vfs, entry, limits, &kind)
    {
        first(content);
    }
    match kind {
        // Camera RAW photos (TIFF structure) are read in pieces: only their embedded JPEG.
        Kind::Image(_) if raw_prev::is_tiff(&head) => raw_prev::render(vfs, entry, limits),
        Kind::Image(_) => image_prev::render(vfs, entry, limits),
        Kind::Log => log::open_doc_with(vfs, entry, limits, logs).map(Content::Log),
        Kind::Text(lang) => text::render_text(vfs, entry, limits, &lang),
        Kind::Table => table::render(vfs, entry, limits, table::TableOptions::default()),
        Kind::Structured(f) => structured::render(vfs, entry, limits, f),
        Kind::Markdown => markdown::render(vfs, entry, limits),
        Kind::Rtf => rtf::render(vfs, entry, limits),
        Kind::Svg => svg::render(vfs, entry, limits).map(Content::Svg),
        Kind::Video => Ok(video::render(entry, limits)),
        Kind::Audio => audio::render(entry, limits),
        Kind::Pdf => pdf_prev::render(vfs, entry),
        Kind::Binary => hex::render(vfs, entry, limits).map(Content::Hex),
    }
}

/// Read up to `n` bytes from the start.
pub fn read_head(vfs: &dyn Vfs, entry: &Entry, n: usize) -> Result<Vec<u8>, FmError> {
    use std::io::Read;
    let mut r = vfs.open_read(&entry.uri)?;
    let mut buf = Vec::with_capacity(n.min(1 << 16));
    r.by_ref().take(n as u64).read_to_end(&mut buf)?;
    Ok(buf)
}

#[cfg(test)]
mod progressive_tests {
    use super::*;
    use fm_testkit::MemFs;
    use fm_vfs::VfsUri;
    use std::sync::Mutex;

    fn open(vfs: &MemFs, path: &str, kind: Option<Kind>, firsts: &Mutex<Vec<Content>>) -> Content {
        let entry = vfs.stat(&VfsUri::parse(path).expect("uri")).expect("stat");
        render_configured_progressive(
            vfs,
            &entry,
            &Limits::default(),
            RenderOpts::default(),
            &log::LogLimits::default(),
            kind,
            &|c| firsts.lock().expect("lock").push(c),
        )
    }

    #[test]
    fn a_large_text_file_shows_its_start_first_then_the_whole() {
        let vfs = MemFs::new();
        let text = "line of text\n".repeat(200_000);
        vfs.put_str("/big.txt", text.as_bytes()).expect("file");
        let firsts = Mutex::new(Vec::new());
        let whole = open(&vfs, "/big.txt", None, &firsts);
        let firsts = firsts.into_inner().expect("lock");
        let [Content::Text(first)] = firsts.as_slice() else {
            panic!("one first part, got {}", firsts.len());
        };
        assert!(first.loading && first.truncated);
        assert!(first.text().len() <= FIRST_SCREEN_BYTES);
        let Content::Text(whole) = whole else {
            panic!("text");
        };
        assert!(!whole.loading && !whole.truncated);
        assert_eq!(whole.line_count(), 200_000);
    }

    #[test]
    fn large_data_shows_raw_first_and_small_files_come_once() {
        let vfs = MemFs::new();
        let json = format!("[{}0]", "1, ".repeat(600_000));
        vfs.put_str("/big.json", json.as_bytes()).expect("file");
        let firsts = Mutex::new(Vec::new());
        let whole = open(
            &vfs,
            "/big.json",
            Some(Kind::Structured(Format::Json)),
            &firsts,
        );
        let firsts = firsts.into_inner().expect("lock");
        let [Content::Structured(first)] = firsts.as_slice() else {
            panic!("one first part, got {}", firsts.len());
        };
        assert!(first.raw.loading && first.pretty.is_err());
        let Content::Structured(whole) = whole else {
            panic!("structured");
        };
        assert!(!whole.raw.loading && whole.pretty.is_ok());

        vfs.put_str("/small.txt", b"hi\n").expect("file");
        let firsts = Mutex::new(Vec::new());
        open(&vfs, "/small.txt", None, &firsts);
        assert!(firsts.into_inner().expect("lock").is_empty());
    }
}
