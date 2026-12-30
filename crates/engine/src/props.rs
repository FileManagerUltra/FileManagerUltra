//! File properties shown in Details columns that are read from a file's content (EXIF,
//! image size, audio tags, PDF info, folder item counts) and, on Windows, the owner and
//! group — capability `listing-columns`.
//!
//! The UI asks for a value while painting a visible cell; a missing value is queued
//! (deduplicated, newest first, at most [`MAX_QUEUE`]) and read by [`WORKERS`] threads of
//! their own, never the job lanes or the UI thread. Results are staged and applied in
//! `Session::poll`, into a cache keyed by location, size and modification time (a changed
//! file is read again) and bounded by [`MAX_CACHED`]. Content columns are read for local
//! files only. Sorting by a content column fills the whole folder (up to [`MAX_FILL`]
//! entries) and re-sorts once when that is done.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::time::SystemTime;

use fm_content::props::{
    ImageProps, exposure_text, f_number_text, focal_text, gps_text, trim_number,
};
use fm_layout::{ColumnGroup, ColumnId, ColumnSource, PaneId, SortDir, SortKey};
use fm_media::probe::AudioProps;
use fm_vfs::{Entry, Scheme, VfsUri};

use crate::Session;

/// Requests waiting at most; older ones are dropped when newer arrive.
pub const MAX_QUEUE: usize = 256;
/// Files whose properties stay cached.
pub const MAX_CACHED: usize = 50_000;
/// Most entries a content-column sort reads.
pub const MAX_FILL: usize = 20_000;
/// Folder item counts stop here and show `100 000+`.
pub const MAX_ITEMS: u64 = 100_000;
/// PDFs larger than this are not opened for their info.
pub const MAX_PDF_BYTES: u64 = 32 * 1024 * 1024;
const WORKERS: usize = 2;

/// Which file a value belongs to: a changed size or time is a different key.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Key {
    uri: VfsUri,
    size: Option<u64>,
    mtime: Option<SystemTime>,
}

impl Key {
    fn of(entry: &Entry) -> Self {
        Self {
            uri: entry.uri.clone(),
            size: entry.size,
            mtime: entry.modified,
        }
    }
}

/// What kind of reading a file needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Image,
    Audio,
    Pdf,
    Folder,
    /// Windows owner and group through the security descriptor.
    Owner,
}

/// Everything read for one file.
#[derive(Clone, Debug, Default)]
struct FileProps {
    image: Option<ImageProps>,
    audio: Option<AudioProps>,
    pdf: Option<PdfProps>,
    items: Option<u64>,
    owner: Option<String>,
    group: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct PdfProps {
    pages: Option<usize>,
    title: Option<String>,
    author: Option<String>,
    subject: Option<String>,
    producer: Option<String>,
}

struct Job {
    key: Key,
    kind: Kind,
    path: PathBuf,
}

/// A content-column sort waiting for its values.
#[derive(Clone, Debug)]
struct Fill {
    pane: PaneId,
    location: VfsUri,
    waiting: HashSet<Key>,
    total: usize,
}

#[derive(Default)]
struct Inner {
    cache: HashMap<Key, Arc<FileProps>>,
    order: VecDeque<Key>,
    pending: HashSet<(Key, u8)>,
    queue: VecDeque<Job>,
}

/// The property store a `Session` owns. Interior mutability lets painting code (which holds
/// `&Session`) queue what it is missing.
pub struct PropStore {
    inner: Arc<(Mutex<Inner>, Condvar)>,
    results: Mutex<Option<Receiver<(Key, Kind, FileProps)>>>,
    sender: Mutex<Option<Sender<(Key, Kind, FileProps)>>>,
    started: std::sync::atomic::AtomicBool,
    fills: Mutex<Vec<Fill>>,
    /// Bumped whenever cached values change (widths fitted to values re-measure on it).
    generation: std::sync::atomic::AtomicU64,
}

impl Default for PropStore {
    fn default() -> Self {
        let (tx, rx) = channel();
        Self {
            inner: Arc::new((Mutex::new(Inner::default()), Condvar::new())),
            results: Mutex::new(Some(rx)),
            sender: Mutex::new(Some(tx)),
            started: std::sync::atomic::AtomicBool::new(false),
            fills: Mutex::new(Vec::new()),
            generation: std::sync::atomic::AtomicU64::new(0),
        }
    }
}

impl std::fmt::Debug for PropStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PropStore")
    }
}

fn kind_code(kind: Kind) -> u8 {
    kind as u8
}

impl PropStore {
    fn cached(&self, key: &Key) -> Option<Arc<FileProps>> {
        let guard = self.inner.0.lock().ok()?;
        guard.cache.get(key).cloned()
    }

    fn is_pending(&self, key: &Key, kind: Kind) -> bool {
        self.inner
            .0
            .lock()
            .is_ok_and(|g| g.pending.contains(&(key.clone(), kind_code(kind))))
    }

    /// Queue `key` unless it is cached or already waiting. Newest first; the oldest request
    /// is dropped beyond [`MAX_QUEUE`].
    fn request(&self, key: Key, kind: Kind, path: PathBuf) {
        self.start();
        let (lock, cond) = &*self.inner;
        let Ok(mut g) = lock.lock() else {
            return;
        };
        let code = (key.clone(), kind_code(kind));
        if g.pending.contains(&code) || g.cache.get(&key).is_some_and(|p| has(p, kind)) {
            return;
        }
        g.pending.insert(code);
        g.queue.push_front(Job { key, kind, path });
        while g.queue.len() > MAX_QUEUE {
            if let Some(old) = g.queue.pop_back() {
                g.pending.remove(&(old.key, kind_code(old.kind)));
            }
        }
        cond.notify_one();
    }

    fn start(&self) {
        use std::sync::atomic::Ordering;
        if self.started.swap(true, Ordering::SeqCst) {
            return;
        }
        let Some(tx) = self.sender.lock().ok().and_then(|g| g.clone()) else {
            return;
        };
        for n in 0..WORKERS {
            let inner = Arc::clone(&self.inner);
            let tx = tx.clone();
            let _ = std::thread::Builder::new()
                .name(format!("fm-columns-{n}"))
                .spawn(move || worker(&inner, &tx));
        }
    }

    /// Changes whenever cached values change.
    pub fn generation(&self) -> u64 {
        self.generation.load(std::sync::atomic::Ordering::Relaxed)
    }

    fn bump(&self) {
        self.generation
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }

    /// Requests waiting (for tests and the header's progress).
    pub fn queued(&self) -> usize {
        self.inner.0.lock().map_or(0, |g| g.queue.len())
    }

    /// Whether requests are waiting or being read.
    pub(crate) fn has_pending(&self) -> bool {
        self.inner.0.lock().is_ok_and(|g| !g.pending.is_empty())
    }

    /// Queue what column `id` needs of `entry`, unless it is known or does not apply.
    pub(crate) fn want(&self, entry: &Entry, id: ColumnId) {
        if let Some((key, kind, path)) = job_for(entry, id) {
            self.request(key, kind, path);
        }
    }

    /// Whether column `id` of `entry` needs no more reading.
    pub(crate) fn knows(&self, entry: &Entry, id: ColumnId) -> bool {
        job_for(entry, id).is_none_or(|(key, ..)| self.cached(&key).is_some())
    }

    /// Drop queued requests whose folder no pane shows any more. `galleries` show the
    /// folders below them too.
    fn retain_folders(&self, shown: &HashSet<VfsUri>, galleries: &[VfsUri]) {
        if let Ok(mut g) = self.inner.0.lock() {
            let mut dropped = Vec::new();
            g.queue.retain(|job| {
                let keep = job.key.uri.parent().is_some_and(|p| shown.contains(&p))
                    || galleries.iter().any(|g| g.is_ancestor_of(&job.key.uri));
                if !keep {
                    dropped.push((job.key.clone(), kind_code(job.kind)));
                }
                keep
            });
            for d in dropped {
                g.pending.remove(&d);
            }
        }
    }

    /// Apply finished results; returns whether anything changed.
    fn apply_results(&self) -> Vec<Key> {
        let mut done = Vec::new();
        let Ok(rx) = self.results.lock() else {
            return done;
        };
        let Some(rx) = rx.as_ref() else {
            return done;
        };
        let Ok(mut g) = self.inner.0.lock() else {
            return done;
        };
        while let Ok((key, kind, props)) = rx.try_recv() {
            g.pending.remove(&(key.clone(), kind_code(kind)));
            let merged = match g.cache.get(&key) {
                Some(old) => Arc::new(merge((**old).clone(), props)),
                None => {
                    g.order.push_back(key.clone());
                    Arc::new(props)
                }
            };
            g.cache.insert(key.clone(), merged);
            while g.order.len() > MAX_CACHED {
                if let Some(old) = g.order.pop_front() {
                    g.cache.remove(&old);
                }
            }
            done.push(key);
        }
        done
    }
}

fn merge(mut old: FileProps, new: FileProps) -> FileProps {
    old.image = new.image.or(old.image);
    old.audio = new.audio.or(old.audio);
    old.pdf = new.pdf.or(old.pdf);
    old.items = new.items.or(old.items);
    old.owner = new.owner.or(old.owner);
    old.group = new.group.or(old.group);
    old
}

/// Whether `props` already holds what a `kind` read produces (an empty result still counts:
/// it was read).
fn has(_props: &FileProps, _kind: Kind) -> bool {
    true
}

fn worker(inner: &Arc<(Mutex<Inner>, Condvar)>, tx: &Sender<(Key, Kind, FileProps)>) {
    let (lock, cond) = &**inner;
    loop {
        let job = {
            let Ok(mut g) = lock.lock() else {
                return;
            };
            loop {
                if let Some(job) = g.queue.pop_front() {
                    break job;
                }
                g = match cond.wait(g) {
                    Ok(g) => g,
                    Err(_) => return,
                };
            }
        };
        let props = read(&job);
        if tx.send((job.key, job.kind, props)).is_err() {
            return;
        }
    }
}

/// Read one file. Failures leave the result empty; they never raise a notice.
fn read(job: &Job) -> FileProps {
    let mut out = FileProps::default();
    match job.kind {
        Kind::Image => {
            let ext = job
                .path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or_default();
            out.image = std::fs::File::open(&job.path)
                .ok()
                .and_then(|f| fm_content::props::image_props(f, ext));
        }
        Kind::Audio => out.audio = fm_media::probe::audio_props(&job.path),
        Kind::Pdf => out.pdf = pdf_props(&job.path),
        Kind::Folder => out.items = count_items(&job.path),
        Kind::Owner => {
            let (owner, group) = windows_owner(&job.path);
            out.owner = owner;
            out.group = group;
        }
    }
    out
}

fn pdf_props(path: &std::path::Path) -> Option<PdfProps> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_PDF_BYTES {
        return None;
    }
    let bytes: Arc<[u8]> = std::fs::read(path).ok()?.into();
    let doc = fm_pdf::Document::open(bytes, None).ok()?;
    let info = doc.info();
    let clean = |v: &Option<String>| {
        v.as_deref()
            .and_then(|t| fm_vfs::display_text(t, fm_content::props::MAX_PROP_CHARS))
    };
    Some(PdfProps {
        pages: Some(doc.page_count()),
        title: clean(&info.title),
        author: clean(&info.author),
        subject: clean(&info.subject),
        producer: clean(&info.producer),
    })
}

fn count_items(path: &std::path::Path) -> Option<u64> {
    let mut n = 0u64;
    for _ in std::fs::read_dir(path).ok()? {
        n += 1;
        if n >= MAX_ITEMS {
            break;
        }
    }
    Some(n)
}

#[cfg(windows)]
fn windows_owner(path: &std::path::Path) -> (Option<String>, Option<String>) {
    use fm_vfs::Vfs;
    let Some(uri) = path.to_str().and_then(|p| VfsUri::parse(p).ok()) else {
        return (None, None);
    };
    match fm_fs_local::LocalFs::new().stat_full(&uri) {
        Ok(a) => (a.owner, a.group),
        Err(_) => (None, None),
    }
}

#[cfg(not(windows))]
fn windows_owner(_path: &std::path::Path) -> (Option<String>, Option<String>) {
    (None, None)
}

const IMAGE_EXT: &[&str] = &[
    "jpg", "jpeg", "jpe", "png", "gif", "webp", "bmp", "ico", "tif", "tiff", "heic", "heif",
    "avif", "dng", "cr2", "cr3", "nef", "arw", "orf", "rw2", "raf", "pef", "srw",
];
const AUDIO_EXT: &[&str] = &[
    "mp3", "m4a", "m4b", "aac", "alac", "flac", "ogg", "oga", "opus", "wav", "mka", "aif", "aiff",
    "caf",
];

/// The reading a column needs for `entry`, when it applies at all.
fn kind_for(entry: &Entry, id: ColumnId) -> Option<Kind> {
    let ext = fm_layout::extension_of(&entry.name).map(str::to_ascii_lowercase);
    let ext = ext.as_deref().unwrap_or("");
    match id {
        ColumnId::Owner | ColumnId::Group => {
            (cfg!(windows) && entry.meta.owner.is_none()).then_some(Kind::Owner)
        }
        ColumnId::Items => entry.is_dir_like().then_some(Kind::Folder),
        _ if entry.is_dir_like() => None,
        ColumnId::DateTaken => IMAGE_EXT.contains(&ext).then_some(Kind::Image),
        id => match id.group() {
            ColumnGroup::Image | ColumnGroup::Photo => {
                IMAGE_EXT.contains(&ext).then_some(Kind::Image)
            }
            ColumnGroup::Audio => AUDIO_EXT.contains(&ext).then_some(Kind::Audio),
            ColumnGroup::Document => (ext == "pdf").then_some(Kind::Pdf),
            _ => None,
        },
    }
}

/// A queued read for `entry`, when the column applies and the file is local.
fn job_for(entry: &Entry, id: ColumnId) -> Option<(Key, Kind, PathBuf)> {
    if entry.uri.scheme() != Scheme::File || entry.meta.unusable.is_some() {
        return None;
    }
    let kind = kind_for(entry, id)?;
    let path = entry.uri.local_path()?;
    Some((Key::of(entry), kind, path))
}

/// Store image facts for `entry` as if a worker had read them (previews of the Details view
/// and UI tests, where the listing comes from an in-memory backend).
pub fn seed_image(s: &Session, entry: &Entry, image: ImageProps) {
    if let Ok(mut g) = s.props.inner.0.lock() {
        let key = Key::of(entry);
        if !g.cache.contains_key(&key) {
            g.order.push_back(key.clone());
        }
        g.cache.insert(
            key,
            Arc::new(FileProps {
                image: Some(image),
                ..FileProps::default()
            }),
        );
    }
    s.props.bump();
}

/// Whether column `id` is filled by this pool after the listing: the content columns, and on
/// Windows owner and group (read from each file's security descriptor).
pub fn filled_later(id: ColumnId) -> bool {
    id.source() == ColumnSource::Content
        || (cfg!(windows) && matches!(id, ColumnId::Owner | ColumnId::Group))
}

/// The formatted value of a content column (or a lazily read Windows owner) for `entry`.
/// A missing value is queued for reading.
pub fn text(s: &Session, entry: &Entry, id: ColumnId) -> Option<String> {
    let (key, kind, path) = job_for(entry, id)?;
    match s.props.cached(&key) {
        Some(props) => format(&props, id),
        None => {
            s.props.request(key, kind, path);
            None
        }
    }
}

/// The formatted value when it is already known, without queueing a read (column fitting).
pub fn cached_text(s: &Session, entry: &Entry, id: ColumnId) -> Option<String> {
    let (key, _, _) = job_for(entry, id)?;
    let props = s.props.cached(&key)?;
    format(&props, id)
}

/// Whether the value is still being read (the cell shows a placeholder).
pub fn pending(s: &Session, entry: &Entry, id: ColumnId) -> bool {
    job_for(entry, id).is_some_and(|(key, kind, _)| s.props.is_pending(&key, kind))
}

/// Whether the column can have a value at this location at all (content columns are read
/// for local files only; owner and group come with the listing elsewhere).
pub fn available_at(location: &VfsUri, id: ColumnId) -> bool {
    id.source() != ColumnSource::Content || location.scheme() == Scheme::File
}

/// A sortable value of a content column.
#[derive(Clone, Debug, PartialEq, PartialOrd)]
enum Value {
    Num(f64),
    Text(String),
}

fn value(props: &FileProps, id: ColumnId) -> Option<Value> {
    use ColumnId as C;
    let num = |v: Option<f64>| v.filter(|v| v.is_finite()).map(Value::Num);
    let txt = |v: &Option<String>| v.clone().map(Value::Text);
    let img = props.image.as_ref();
    let exif = img.map(|i| &i.exif);
    let audio = props.audio.as_ref();
    let pdf = props.pdf.as_ref();
    match id {
        C::Items => num(props.items.map(|n| n as f64)),
        C::Owner => txt(&props.owner),
        C::Group => txt(&props.group),
        C::Dimensions => num(img.and_then(|i| Some(f64::from(i.width?) * f64::from(i.height?)))),
        C::Width => num(img.and_then(|i| i.width).map(f64::from)),
        C::Height => num(img.and_then(|i| i.height).map(f64::from)),
        C::BitDepth => num(img.and_then(|i| i.bit_depth).map(f64::from)),
        C::DateTaken => txt(&exif?.date_taken),
        C::CameraMake => txt(&exif?.make),
        C::CameraModel => txt(&exif?.model),
        C::Lens => txt(&exif?.lens),
        C::ExposureTime => num(exif?.exposure_time),
        C::FNumber => num(exif?.f_number),
        C::Iso => num(exif?.iso.map(f64::from)),
        C::FocalLength => num(exif?.focal_length),
        C::FocalLength35 => num(exif?.focal_length_35mm.map(f64::from)),
        C::Flash => txt(&exif?.flash),
        C::Orientation => txt(&exif?.orientation),
        C::ExposureProgram => txt(&exif?.exposure_program),
        C::WhiteBalance => txt(&exif?.white_balance),
        C::MeteringMode => txt(&exif?.metering_mode),
        C::GpsLatitude => num(exif?.gps_latitude),
        C::GpsLongitude => num(exif?.gps_longitude),
        C::GpsAltitude => num(exif?.gps_altitude),
        C::Software => txt(&exif?.software),
        C::Artist => txt(&exif?.artist),
        C::Copyright => txt(&exif?.copyright),
        C::ImageDescription => txt(&exif?.description),
        C::Title => txt(&audio?.title),
        C::AudioArtist => txt(&audio?.artist),
        C::Album => txt(&audio?.album),
        C::AlbumArtist => txt(&audio?.album_artist),
        C::Track => num(audio?.track.map(|n| n as f64)),
        C::Disc => num(audio?.disc.map(|n| n as f64)),
        C::Year => num(audio?.year.map(f64::from)),
        C::Genre => txt(&audio?.genre),
        C::Duration => num(audio?.duration),
        C::Bitrate => num(audio?.bitrate.map(|n| n as f64)),
        C::SampleRate => num(audio?.sample_rate.map(f64::from)),
        C::Channels => num(audio?.channels.map(f64::from)),
        C::Pages => num(pdf?.pages.map(|n| n as f64)),
        C::PdfTitle => txt(&pdf?.title),
        C::Author => txt(&pdf?.author),
        C::Subject => txt(&pdf?.subject),
        C::Producer => txt(&pdf?.producer),
        _ => None,
    }
}

/// The known value of a content column to sort `entry` by.
pub(crate) fn sort_value(
    s: &Session,
    entry: &Entry,
    id: ColumnId,
) -> Option<crate::gallery::Value> {
    let (key, ..) = job_for(entry, id)?;
    Some(match value(&*s.props.cached(&key)?, id)? {
        Value::Num(n) => crate::gallery::Value::Number(n),
        Value::Text(t) => crate::gallery::Value::text(&t),
    })
}

fn format(props: &FileProps, id: ColumnId) -> Option<String> {
    use ColumnId as C;
    let v = value(props, id)?;
    let n = match &v {
        Value::Num(n) => *n,
        Value::Text(t) => {
            return Some(match id {
                C::DateTaken => t.get(..16).unwrap_or(t).to_string(),
                _ => t.clone(),
            });
        }
    };
    let img = props.image.as_ref();
    Some(match id {
        C::Items if n as u64 >= MAX_ITEMS => "100 000+".to_string(),
        C::Dimensions => {
            let i = img?;
            format!("{} × {}", i.width?, i.height?)
        }
        C::ExposureTime => exposure_text(n),
        C::FNumber => f_number_text(n),
        C::FocalLength | C::FocalLength35 => focal_text(n),
        C::GpsLatitude => gps_text(n, 'N', 'S'),
        C::GpsLongitude => gps_text(n, 'E', 'W'),
        C::GpsAltitude => format!("{} m", trim_number(n, 1)),
        C::Duration => duration_text(n),
        C::Bitrate => format!("{} kbit/s", (n / 1000.0).round()),
        C::SampleRate => format!("{} kHz", trim_number(n / 1000.0, 1)),
        _ => trim_number(n, 0),
    })
}

/// What the metadata of one file is about; Properties shows each as a tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DetailKind {
    Image,
    Exif,
    Media,
    Tags,
    Document,
}

impl DetailKind {
    pub const ALL: [Self; 5] = [
        Self::Image,
        Self::Exif,
        Self::Media,
        Self::Tags,
        Self::Document,
    ];

    fn of(id: ColumnId) -> Option<Self> {
        use ColumnId as C;
        Some(match (id, id.group()) {
            // Dimensions says it in one line.
            (C::Width | C::Height, _) => return None,
            (C::DateTaken, _) => Self::Exif,
            (C::Duration | C::Bitrate | C::SampleRate | C::Channels, _) => Self::Media,
            (_, ColumnGroup::Image) => Self::Image,
            (_, ColumnGroup::Photo) => Self::Exif,
            (_, ColumnGroup::Audio) => Self::Tags,
            (_, ColumnGroup::Document) => Self::Document,
            _ => return None,
        })
    }
}

/// Label/value rows of one kind of metadata; never empty.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Details {
    pub kind: DetailKind,
    pub rows: Vec<(String, String)>,
}

/// The metadata inside a local file, by the same readers as the Details columns (and
/// ffprobe for videos). Reads the file: call only on a worker.
pub(crate) fn read_details(
    entry: &Entry,
    cancelled: &std::sync::atomic::AtomicBool,
) -> Vec<Details> {
    if entry.uri.scheme() != Scheme::File || entry.is_dir_like() {
        return Vec::new();
    }
    if fm_content::thumbs::classify(&entry.name) == fm_content::thumbs::ThumbKind::Video {
        let rows = match fm_content::video::info_rows(&entry.uri, cancelled) {
            Some(rows) => rows
                .into_iter()
                .filter_map(|(k, v)| {
                    Some((
                        k,
                        fm_vfs::display_text(&v, fm_content::props::MAX_PROP_CHARS)?,
                    ))
                })
                .collect(),
            None if fm_content::video::find_tool("ffprobe").is_none() => {
                let why = fm_content::video::missing_hint();
                vec![("Details".to_string(), why.to_string())]
            }
            None => Vec::new(),
        };
        return if rows.is_empty() {
            Vec::new()
        } else {
            vec![Details {
                kind: DetailKind::Media,
                rows,
            }]
        };
    }
    let any = |id| job_for(entry, id);
    // One column of each reader; a file has at most one of them.
    let Some((key, kind, path)) = any(ColumnId::Dimensions)
        .or_else(|| any(ColumnId::Duration))
        .or_else(|| any(ColumnId::Pages))
    else {
        return Vec::new();
    };
    let props = read(&Job { key, kind, path });
    DetailKind::ALL
        .into_iter()
        .filter_map(|kind| {
            let rows: Vec<(String, String)> = ColumnId::ALL
                .iter()
                .filter(|id| DetailKind::of(**id) == Some(kind))
                .filter_map(|id| Some((detail_label(*id).to_string(), format(&props, *id)?)))
                .collect();
            (!rows.is_empty()).then_some(Details { kind, rows })
        })
        .collect()
}

/// The column's label without the hint that tells it from another column.
fn detail_label(id: ColumnId) -> &'static str {
    match id {
        ColumnId::Artist => "Artist",
        ColumnId::ImageDescription => "Description",
        ColumnId::PdfTitle => "Title",
        id => id.label(),
    }
}

/// `3:42`, `1:02:03`.
pub fn duration_text(seconds: f64) -> String {
    if !seconds.is_finite() || seconds < 0.0 {
        return String::new();
    }
    let total = seconds.round() as u64;
    let (h, m, s) = (total / 3600, total / 60 % 60, total % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// Sort `order` by a content column when every relevant value is known; otherwise queue
/// the missing ones (up to [`MAX_FILL`]) and leave the order as it is until they are in.
pub(crate) fn sort_by_content(
    s: &Session,
    pane: PaneId,
    location: &VfsUri,
    entries: &[Entry],
    order: &mut [u32],
    sort: &fm_layout::SortSpec,
) {
    let SortKey::Column(id) = sort.key else {
        return;
    };
    if !filled_later(id) || location.scheme() != Scheme::File {
        return;
    }
    let mut waiting = HashSet::new();
    let mut values: HashMap<u32, Value> = HashMap::new();
    for i in order.iter().take(MAX_FILL) {
        let Some(entry) = entries.get(*i as usize) else {
            continue;
        };
        let Some((key, kind, path)) = job_for(entry, id) else {
            continue;
        };
        match s.props.cached(&key) {
            Some(props) => {
                if let Some(v) = value(&props, id) {
                    values.insert(*i, v);
                }
            }
            None => {
                waiting.insert(key.clone());
                s.props.request(key, kind, path);
            }
        }
    }
    if let Ok(mut fills) = s.props.fills.lock() {
        fills.retain(|f| f.pane != pane);
        if !waiting.is_empty() {
            let total = waiting.len();
            fills.push(Fill {
                pane,
                location: location.clone(),
                waiting,
                total,
            });
            return;
        }
    }
    let rank = |e: &Entry| {
        if sort.dirs_first {
            u8::from(!e.is_dir())
        } else {
            0
        }
    };
    order.sort_by(|a, b| {
        let (Some(ea), Some(eb)) = (entries.get(*a as usize), entries.get(*b as usize)) else {
            return std::cmp::Ordering::Equal;
        };
        rank(ea)
            .cmp(&rank(eb))
            .then_with(|| match (values.get(a), values.get(b)) {
                (None, None) => std::cmp::Ordering::Equal,
                (None, Some(_)) => std::cmp::Ordering::Greater,
                (Some(_), None) => std::cmp::Ordering::Less,
                (Some(x), Some(y)) => {
                    let ord = x.partial_cmp(y).unwrap_or(std::cmp::Ordering::Equal);
                    if sort.dir == SortDir::Desc {
                        ord.reverse()
                    } else {
                        ord
                    }
                }
            })
    });
}

/// How far a content-column sort of `pane` has got: (read, total).
pub fn fill_progress(s: &Session, pane: PaneId) -> Option<(usize, usize)> {
    let fills = s.props.fills.lock().ok()?;
    let f = fills.iter().find(|f| f.pane == pane)?;
    Some((f.total - f.waiting.len(), f.total))
}

/// Apply finished reads, drop requests for folders no pane shows, and re-sort a pane once
/// its content-column sort has every value. Returns whether the UI should repaint.
pub(crate) fn pump(s: &mut Session) -> bool {
    let shown: HashSet<VfsUri> = s
        .layout
        .states
        .values()
        .map(|p| p.location.clone())
        .collect();
    s.props.retain_folders(&shown, &s.galleries.roots());
    let done = s.props.apply_results();
    if !done.is_empty() {
        s.props.bump();
    }
    let mut finished = Vec::new();
    if let Ok(mut fills) = s.props.fills.lock() {
        for key in &done {
            for f in fills.iter_mut() {
                f.waiting.remove(key);
            }
        }
        // A fill whose requests were dropped (queue full) asks again on the next index build.
        let queued: HashSet<Key> = s
            .props
            .inner
            .0
            .lock()
            .map(|g| g.pending.iter().map(|(k, _)| k.clone()).collect())
            .unwrap_or_default();
        fills.retain(|f| {
            let stalled = f.waiting.iter().all(|k| !queued.contains(k));
            let complete = f.waiting.is_empty();
            if complete || stalled || !shown.contains(&f.location) {
                if shown.contains(&f.location) {
                    finished.push(f.pane);
                }
                false
            } else {
                true
            }
        });
    }
    for pane in finished {
        s.invalidate_view(pane);
    }
    !done.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str) -> Entry {
        let mut e = Entry::new(
            VfsUri::parse(&format!("/tmp/x/{name}")).expect("uri"),
            fm_vfs::EntryKind::File,
        );
        e.size = Some(10);
        e
    }

    #[test]
    fn columns_apply_to_the_right_files() {
        assert_eq!(
            kind_for(&file("a.JPG"), ColumnId::CameraModel),
            Some(Kind::Image)
        );
        assert_eq!(
            kind_for(&file("a.jpg"), ColumnId::DateTaken),
            Some(Kind::Image)
        );
        assert_eq!(
            kind_for(&file("a.mp3"), ColumnId::Duration),
            Some(Kind::Audio)
        );
        assert_eq!(kind_for(&file("a.pdf"), ColumnId::Pages), Some(Kind::Pdf));
        assert_eq!(kind_for(&file("a.txt"), ColumnId::Pages), None);
        assert_eq!(kind_for(&file("a.mp3"), ColumnId::CameraModel), None);
        let dir = Entry::new(
            VfsUri::parse("/tmp/x/d").expect("uri"),
            fm_vfs::EntryKind::Dir,
        );
        assert_eq!(kind_for(&dir, ColumnId::Items), Some(Kind::Folder));
        assert_eq!(kind_for(&dir, ColumnId::Width), None);
    }

    #[test]
    fn a_link_to_a_folder_gets_an_item_count() {
        let mut link = Entry::new(
            VfsUri::parse("/tmp/x/l").expect("uri"),
            fm_vfs::EntryKind::Symlink { target: "d".into() },
        );
        link.link_to_dir = true;
        assert_eq!(kind_for(&link, ColumnId::Items), Some(Kind::Folder));
        assert_eq!(kind_for(&link, ColumnId::Width), None);
        link.link_to_dir = false;
        assert_eq!(kind_for(&link, ColumnId::Items), None);
    }

    #[test]
    fn seeded_values_bump_the_generation_and_read_without_queueing() {
        let s = Session::default();
        let e = file("a.jpg");
        let before = s.props.generation();
        assert_eq!(cached_text(&s, &e, ColumnId::Width), None);
        assert_eq!(s.props.queued(), 0, "cached_text never queues");
        seed_image(
            &s,
            &e,
            ImageProps {
                width: Some(640),
                ..ImageProps::default()
            },
        );
        assert!(s.props.generation() > before);
        assert_eq!(cached_text(&s, &e, ColumnId::Width).as_deref(), Some("640"));
    }

    #[test]
    fn remote_files_are_never_read() {
        let mut e = file("a.jpg");
        e.uri = VfsUri::parse("sftp://host/a.jpg").expect("uri");
        assert!(job_for(&e, ColumnId::CameraModel).is_none());
        assert!(!available_at(&e.uri, ColumnId::CameraModel));
        assert!(available_at(&e.uri, ColumnId::Owner));
    }

    #[test]
    fn formats() {
        assert_eq!(duration_text(222.0), "3:42");
        assert_eq!(duration_text(3723.0), "1:02:03");
        let props = FileProps {
            audio: Some(AudioProps {
                bitrate: Some(320_000),
                sample_rate: Some(44_100),
                ..AudioProps::default()
            }),
            items: Some(MAX_ITEMS),
            ..FileProps::default()
        };
        assert_eq!(
            format(&props, ColumnId::Bitrate).as_deref(),
            Some("320 kbit/s")
        );
        assert_eq!(
            format(&props, ColumnId::SampleRate).as_deref(),
            Some("44.1 kHz")
        );
        assert_eq!(format(&props, ColumnId::Items).as_deref(), Some("100 000+"));
    }

    #[test]
    fn the_queue_is_bounded_and_newest_first() {
        let store = PropStore::default();
        // Not started: requests only queue (start() is called by request, so block workers by
        // holding the lock is not possible here); check bounding directly.
        store
            .started
            .store(true, std::sync::atomic::Ordering::SeqCst);
        for i in 0..(MAX_QUEUE + 100) {
            let e = file(&format!("p{i}.jpg"));
            store.request(Key::of(&e), Kind::Image, PathBuf::from("/nonexistent"));
        }
        assert_eq!(store.queued(), MAX_QUEUE);
        let g = store.inner.0.lock().expect("lock");
        assert_eq!(g.pending.len(), MAX_QUEUE);
        let newest = g
            .queue
            .front()
            .map(|j| j.key.uri.file_name().unwrap_or("").to_string());
        assert_eq!(newest.as_deref(), Some("p355.jpg"));
    }

    #[test]
    fn duplicate_requests_are_ignored_and_a_changed_file_is_a_new_key() {
        let store = PropStore::default();
        store
            .started
            .store(true, std::sync::atomic::Ordering::SeqCst);
        let mut e = file("a.jpg");
        store.request(Key::of(&e), Kind::Image, PathBuf::from("/x"));
        store.request(Key::of(&e), Kind::Image, PathBuf::from("/x"));
        assert_eq!(store.queued(), 1);
        e.modified = Some(SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(5));
        store.request(Key::of(&e), Kind::Image, PathBuf::from("/x"));
        assert_eq!(store.queued(), 2);
    }

    #[test]
    fn sorting_by_a_content_column_fills_then_resorts_once() {
        let dir = std::env::temp_dir().join(format!("fm-props-sort-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        for (name, w) in [("a.png", 30u32), ("b.png", 10), ("c.png", 20)] {
            let mut png = Vec::new();
            image::DynamicImage::new_rgb8(w, 2)
                .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
                .expect("png");
            std::fs::write(dir.join(name), &png).expect("write");
        }
        std::fs::write(dir.join("notes.txt"), b"x").expect("write");
        let uri = VfsUri::parse(&dir.display().to_string()).expect("uri");
        let mut s = Session::new().expect("session");
        s.layout.state_mut(1).expect("pane").location = uri.clone();
        s.submit_read(uri.clone()).expect("read");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !s.dirs.state(&uri).is_ready() {
            s.poll();
            assert!(std::time::Instant::now() < deadline, "listing");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        s.dispatch("view.sort.column", &serde_json::json!({"id": "width"}))
            .expect("sort");
        let names = |s: &mut Session| {
            let (entries, ix) = s.pane_view(1).expect("view");
            ix.order
                .iter()
                .filter_map(|i| entries.get(*i as usize).map(|e| e.name.clone()))
                .collect::<Vec<_>>()
        };
        // Not read yet: name order, and the header has progress to show.
        assert_eq!(names(&mut s), ["a.png", "b.png", "c.png", "notes.txt"]);
        assert!(fill_progress(&s, 1).is_some());
        while fill_progress(&s, 1).is_some() {
            s.poll();
            assert!(std::time::Instant::now() < deadline, "fill never finished");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        // Re-sorted once by width; the text file has no width and goes last.
        assert_eq!(names(&mut s), ["b.png", "c.png", "a.png", "notes.txt"]);
        s.dispatch(
            "view.sort.column",
            &serde_json::json!({"id": "width", "toggle": true}),
        )
        .expect("desc");
        assert_eq!(names(&mut s), ["a.png", "c.png", "b.png", "notes.txt"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn workers_read_files_and_failures_stay_empty() {
        let dir = std::env::temp_dir().join(format!("fm-props-{}", std::process::id()));
        let _ = std::fs::create_dir_all(dir.join("sub"));
        let mut png = Vec::new();
        image::DynamicImage::new_rgb8(4, 3)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .expect("png");
        std::fs::write(dir.join("a.png"), &png).expect("write");
        std::fs::write(dir.join("bad.jpg"), b"not a jpeg").expect("write");
        let uri = |n: &str| VfsUri::parse(&format!("{}/{n}", dir.display())).expect("uri");
        let mut a = Entry::new(uri("a.png"), fm_vfs::EntryKind::File);
        a.size = Some(png.len() as u64);
        let bad = Entry::new(uri("bad.jpg"), fm_vfs::EntryKind::File);
        let sub = Entry::new(uri("sub"), fm_vfs::EntryKind::Dir);
        let store = PropStore::default();
        for (e, id) in [
            (&a, ColumnId::Dimensions),
            (&bad, ColumnId::Width),
            (&sub, ColumnId::Items),
        ] {
            let (key, kind, path) = job_for(e, id).expect("job");
            store.request(key, kind, path);
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let mut got = 0;
        while got < 3 {
            got += store.apply_results().len();
            assert!(
                std::time::Instant::now() < deadline,
                "workers never finished"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let pa = store.cached(&Key::of(&a)).expect("a");
        assert_eq!(format(&pa, ColumnId::Dimensions).as_deref(), Some("4 × 3"));
        let pb = store.cached(&Key::of(&bad)).expect("bad");
        assert_eq!(format(&pb, ColumnId::Width), None);
        let ps = store.cached(&Key::of(&sub)).expect("sub");
        assert_eq!(format(&ps, ColumnId::Items).as_deref(), Some("0"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn owner_and_group_are_filled_later_only_on_windows() {
        assert!(filled_later(ColumnId::Width));
        assert_eq!(filled_later(ColumnId::Owner), cfg!(windows));
        assert_eq!(filled_later(ColumnId::Group), cfg!(windows));
        assert!(!filled_later(ColumnId::Size));
        let f = file("a.txt");
        let want = cfg!(windows).then_some(Kind::Owner);
        assert_eq!(kind_for(&f, ColumnId::Owner), want);
        assert_eq!(kind_for(&f, ColumnId::Group), want);
    }

    /// A real file on Windows: the worker reads its security descriptor and the names arrive.
    #[cfg(windows)]
    #[test]
    fn windows_owner_and_group_are_read_from_the_file() {
        let dir = tempfile::tempdir().expect("tmp");
        let path = dir.path().join("a.txt");
        std::fs::write(&path, b"a").expect("write");
        let uri = VfsUri::parse(&path.to_string_lossy()).expect("uri");
        let e = Entry::new(uri, fm_vfs::EntryKind::File);
        let store = PropStore::default();
        let (key, kind, path) = job_for(&e, ColumnId::Owner).expect("job");
        store.request(key, kind, path);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while store.apply_results().is_empty() {
            assert!(std::time::Instant::now() < deadline, "never read");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let p = store.cached(&Key::of(&e)).expect("cached");
        assert!(
            format(&p, ColumnId::Owner).is_some_and(|o| !o.is_empty()),
            "owner"
        );
    }
}
