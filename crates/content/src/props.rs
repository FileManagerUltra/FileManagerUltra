//! Image facts for listing columns (capability `listing-columns`): pixel size, bit depth and
//! EXIF fields. At most [`MAX_READ`] bytes of the file are read; only headers are parsed
//! (nothing is decoded), and every string is made display-safe and capped.

use std::io::{Cursor, Read};

use exif::{In, Tag, Value};

/// Bytes read from the start of a file: enough for JPEG/TIFF EXIF blocks and image headers.
pub const MAX_READ: u64 = 512 * 1024;
/// Longest EXIF text kept for a column.
pub const MAX_PROP_CHARS: usize = 256;

/// What a Details column can show about an image. `None` = unknown.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ImageProps {
    pub width: Option<u32>,
    pub height: Option<u32>,
    /// Bits per pixel (24 for RGB8, 32 for RGBA8, 8 for grey).
    pub bit_depth: Option<u16>,
    pub exif: ExifProps,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ExifProps {
    /// `YYYY-MM-DD HH:MM:SS` as the camera wrote it (no timezone); sorts as text.
    pub date_taken: Option<String>,
    pub make: Option<String>,
    pub model: Option<String>,
    pub lens: Option<String>,
    /// Seconds.
    pub exposure_time: Option<f64>,
    pub f_number: Option<f64>,
    pub iso: Option<u32>,
    /// Millimetres.
    pub focal_length: Option<f64>,
    pub focal_length_35mm: Option<u32>,
    pub flash: Option<String>,
    pub orientation: Option<String>,
    pub exposure_program: Option<String>,
    pub white_balance: Option<String>,
    pub metering_mode: Option<String>,
    /// Decimal degrees, north and east positive.
    pub gps_latitude: Option<f64>,
    pub gps_longitude: Option<f64>,
    /// Metres above sea level.
    pub gps_altitude: Option<f64>,
    pub software: Option<String>,
    pub artist: Option<String>,
    pub copyright: Option<String>,
    pub description: Option<String>,
}

/// Camera raw formats: TIFF-like containers whose first image is usually a small preview,
/// so their pixel size comes from EXIF (or an ISO-BMFF `ispe` box for CR3), never a decoder.
const RAW_EXT: &[&str] = &[
    "dng", "cr2", "cr3", "nef", "arw", "orf", "rw2", "raf", "pef", "srw",
];

/// Read image facts from `reader` (at most [`MAX_READ`] bytes). `ext` is the file's
/// extension (any case), used only to recognise camera raw files. `None` when the bytes are
/// neither a recognised image nor carry EXIF.
pub fn image_props(reader: impl Read, ext: &str) -> Option<ImageProps> {
    let mut buf = Vec::new();
    reader.take(MAX_READ).read_to_end(&mut buf).ok()?;
    let raw = RAW_EXT.iter().any(|r| r.eq_ignore_ascii_case(ext));
    image_props_from(&buf, raw)
}

pub fn image_props_from(buf: &[u8], raw: bool) -> Option<ImageProps> {
    let mut out = ImageProps::default();
    let mut known = false;
    if !raw
        && let Ok(reader) = image::ImageReader::new(Cursor::new(buf)).with_guessed_format()
        && reader.format().is_some()
        && let Ok(decoder) = reader.into_decoder()
    {
        use image::ImageDecoder;
        let (w, h) = decoder.dimensions();
        if w > 0 && h > 0 {
            out.width = Some(w);
            out.height = Some(h);
            out.bit_depth =
                Some(header_depth(buf).unwrap_or_else(|| decoder.color_type().bits_per_pixel()));
            known = true;
        }
    }
    if out.width.is_none()
        && let Some((w, h)) = isobmff_size(buf)
    {
        out.width = Some(w);
        out.height = Some(h);
        known = true;
    }
    if let Ok(exif) = exif::Reader::new().read_from_container(&mut Cursor::new(buf)) {
        out.exif = exif_props(&exif);
        if out.width.is_none()
            && let Some((w, h)) = exif_pixel_size(&exif)
        {
            out.width = Some(w);
            out.height = Some(h);
        }
        known = true;
    }
    known.then_some(out)
}

/// Bits per pixel as the file stores them, for formats whose decoder expands palettes
/// (PNG, GIF, BMP). `None` = use the decoder's colour type.
fn header_depth(buf: &[u8]) -> Option<u16> {
    match buf {
        // PNG: IHDR bit depth × channels of the colour type.
        [
            0x89,
            b'P',
            b'N',
            b'G',
            _,
            _,
            _,
            _,
            _,
            _,
            _,
            _,
            b'I',
            b'H',
            b'D',
            b'R',
            rest @ ..,
        ] => {
            let (&depth, &colour) = (rest.get(8)?, rest.get(9)?);
            let channels = match colour {
                0 | 3 => 1,
                2 => 3,
                4 => 2,
                6 => 4,
                _ => return None,
            };
            matches!(depth, 1 | 2 | 4 | 8 | 16).then(|| u16::from(depth) * channels)
        }
        // GIF: palette size of the global colour table, else the colour resolution.
        [
            b'G',
            b'I',
            b'F',
            b'8',
            b'7' | b'9',
            b'a',
            _,
            _,
            _,
            _,
            packed,
            ..,
        ] => Some(if packed & 0x80 != 0 {
            u16::from(packed & 0x07) + 1
        } else {
            u16::from((packed >> 4) & 0x07) + 1
        }),
        // BMP: biBitCount of the info header.
        [b'B', b'M', ..] => {
            let bits = u16::from_le_bytes([*buf.get(28)?, *buf.get(29)?]);
            matches!(bits, 1 | 2 | 4 | 8 | 16 | 24 | 32).then_some(bits)
        }
        _ => None,
    }
}

/// Largest `ispe` (image spatial extent) in an ISO-BMFF image (HEIC, HEIF, AVIF, CR3):
/// `ftyp`, then `meta` › `iprp` › `ipco`. The primary image (or a grid of tiles) is the
/// largest; thumbnails and tiles are smaller. Box walking is bounded by the buffer and depth.
fn isobmff_size(buf: &[u8]) -> Option<(u32, u32)> {
    if buf.get(4..8) != Some(b"ftyp") {
        return None;
    }
    let meta = find_box(buf, b"meta")?;
    let iprp = find_box(meta.get(4..)?, b"iprp")?;
    let ipco = find_box(iprp, b"ipco")?;
    let mut best: Option<(u32, u32)> = None;
    for (kind, body) in boxes(ipco) {
        if kind == *b"ispe"
            && let Some(dims) = body.get(4..12)
            && let ([w0, w1, w2, w3], [h0, h1, h2, h3]) = (
                <[u8; 4]>::try_from(dims.get(..4)?).ok()?,
                <[u8; 4]>::try_from(dims.get(4..)?).ok()?,
            )
        {
            let (w, h) = (
                u32::from_be_bytes([w0, w1, w2, w3]),
                u32::from_be_bytes([h0, h1, h2, h3]),
            );
            let area = u64::from(w) * u64::from(h);
            if w > 0 && h > 0 && best.is_none_or(|(bw, bh)| area > u64::from(bw) * u64::from(bh)) {
                best = Some((w, h));
            }
        }
    }
    best
}

/// The body of the first top-level box of `kind` in `buf`.
fn find_box<'a>(buf: &'a [u8], kind: &[u8; 4]) -> Option<&'a [u8]> {
    boxes(buf).find(|(k, _)| k == kind).map(|(_, body)| body)
}

/// Top-level boxes of `buf` as (type, body). Stops at the first malformed size: below the
/// header, past the end, or 64-bit sizes (never used for the small boxes read here).
fn boxes(buf: &[u8]) -> impl Iterator<Item = ([u8; 4], &[u8])> {
    let mut at = 0usize;
    std::iter::from_fn(move || {
        let head = buf.get(at..at.checked_add(8)?)?;
        let size = u32::from_be_bytes(head.get(..4)?.try_into().ok()?) as usize;
        let kind: [u8; 4] = head.get(4..8)?.try_into().ok()?;
        let end = match size {
            0 => buf.len(),
            s if s < 8 => return None,
            s => at.checked_add(s)?,
        };
        let body = buf.get(at + 8..end)?;
        at = end;
        Some((kind, body))
    })
}

/// Pixel size from EXIF (PixelXDimension/PixelYDimension), for raw files.
fn exif_pixel_size(exif: &exif::Exif) -> Option<(u32, u32)> {
    let dim = |tag| {
        exif.get_field(tag, In::PRIMARY)
            .and_then(|f| f.value.get_uint(0))
            .filter(|v| (1..=1_000_000).contains(v))
    };
    Some((dim(Tag::PixelXDimension)?, dim(Tag::PixelYDimension)?))
}

fn exif_props(exif: &exif::Exif) -> ExifProps {
    let field = |tag| exif.get_field(tag, In::PRIMARY);
    let text = |tag| field(tag).and_then(|f| ascii(&f.value));
    let code = |tag| field(tag).and_then(|f| f.value.get_uint(0));
    let number = |tag| field(tag).and_then(|f| first_f64(&f.value));
    ExifProps {
        date_taken: text(Tag::DateTimeOriginal)
            .or_else(|| text(Tag::DateTimeDigitized))
            .or_else(|| text(Tag::DateTime))
            .and_then(|d| exif_date(&d)),
        make: text(Tag::Make),
        model: text(Tag::Model),
        lens: text(Tag::LensModel).or_else(|| text(Tag::LensMake)),
        exposure_time: number(Tag::ExposureTime).filter(|v| (1e-6..1e5).contains(v)),
        f_number: number(Tag::FNumber).filter(|v| (0.5..1e3).contains(v)),
        iso: number(Tag::PhotographicSensitivity)
            .filter(|v| (1.0..1e7).contains(v))
            .map(|v| v as u32),
        focal_length: number(Tag::FocalLength).filter(|v| (0.1..1e5).contains(v)),
        focal_length_35mm: number(Tag::FocalLengthIn35mmFilm)
            .filter(|v| (1.0..1e5).contains(v))
            .map(|v| v as u32),
        flash: code(Tag::Flash).and_then(flash_text),
        orientation: code(Tag::Orientation).and_then(orientation_text),
        exposure_program: code(Tag::ExposureProgram).and_then(exposure_program_text),
        white_balance: code(Tag::WhiteBalance).and_then(white_balance_text),
        metering_mode: code(Tag::MeteringMode).and_then(metering_text),
        gps_latitude: gps(exif, Tag::GPSLatitude, Tag::GPSLatitudeRef, b'S', 90.0),
        gps_longitude: gps(exif, Tag::GPSLongitude, Tag::GPSLongitudeRef, b'W', 180.0),
        gps_altitude: number(Tag::GPSAltitude)
            .filter(|v| v.is_finite() && v.abs() < 1e5)
            .map(|alt| {
                let below = field(Tag::GPSAltitudeRef)
                    .and_then(|f| f.value.get_uint(0))
                    .is_some_and(|r| r == 1);
                if below { -alt } else { alt }
            }),
        software: text(Tag::Software),
        artist: text(Tag::Artist),
        copyright: text(Tag::Copyright),
        description: text(Tag::ImageDescription),
    }
}

/// EXIF Orientation (1–8) in plain words; other values are unknown.
fn orientation_text(v: u32) -> Option<String> {
    let s = match v {
        1 => "Normal",
        2 => "Mirrored",
        3 => "Rotated 180°",
        4 => "Flipped",
        5 => "Mirrored, rotated 90° left",
        6 => "Rotated 90° right",
        7 => "Mirrored, rotated 90° right",
        8 => "Rotated 90° left",
        _ => return None,
    };
    Some(s.to_string())
}

/// EXIF Flash bits: fired (bit 0), mode (bits 3–4), no flash unit (bit 5), red-eye (bit 6).
fn flash_text(v: u32) -> Option<String> {
    if v > 0x7f {
        return None;
    }
    if v & 0x20 != 0 {
        return Some("No flash".to_string());
    }
    let auto = (v >> 3) & 0x3 == 3;
    let mut s = if v & 0x1 != 0 { "Fired" } else { "Off" }.to_string();
    if auto {
        s.push_str(", auto");
    }
    if v & 0x40 != 0 {
        s.push_str(", red-eye reduction");
    }
    Some(s)
}

fn exposure_program_text(v: u32) -> Option<String> {
    let s = match v {
        1 => "Manual",
        2 => "Program",
        3 => "Aperture priority",
        4 => "Shutter priority",
        5 => "Creative",
        6 => "Action",
        7 => "Portrait",
        8 => "Landscape",
        _ => return None,
    };
    Some(s.to_string())
}

fn white_balance_text(v: u32) -> Option<String> {
    match v {
        0 => Some("Auto".to_string()),
        1 => Some("Manual".to_string()),
        _ => None,
    }
}

fn metering_text(v: u32) -> Option<String> {
    let s = match v {
        1 => "Average",
        2 => "Center-weighted",
        3 => "Spot",
        4 => "Multi-spot",
        5 => "Matrix",
        6 => "Partial",
        255 => "Other",
        _ => return None,
    };
    Some(s.to_string())
}

/// The first ASCII string of a value, display-safe.
fn ascii(value: &Value) -> Option<String> {
    match value {
        Value::Ascii(parts) => parts.iter().find_map(|p| {
            let p = p.get(..p.len().min(4 * MAX_PROP_CHARS)).unwrap_or_default();
            fm_vfs::display_text(&String::from_utf8_lossy(p), MAX_PROP_CHARS)
        }),
        _ => None,
    }
}

fn first_f64(value: &Value) -> Option<f64> {
    let v = match value {
        Value::Rational(r) => r.first().filter(|r| r.denom != 0).map(|r| r.to_f64()),
        Value::SRational(r) => r.first().filter(|r| r.denom != 0).map(|r| r.to_f64()),
        Value::Short(v) => v.first().map(|v| f64::from(*v)),
        Value::Long(v) => v.first().map(|v| f64::from(*v)),
        Value::Byte(v) => v.first().map(|v| f64::from(*v)),
        _ => None,
    }?;
    v.is_finite().then_some(v)
}

/// Degrees, minutes, seconds → decimal degrees, at most `max` (90 for latitude, 180 for
/// longitude); `negative` is the ref letter for south/west.
fn gps(exif: &exif::Exif, tag: Tag, reference: Tag, negative: u8, max: f64) -> Option<f64> {
    let field = exif.get_field(tag, In::PRIMARY)?;
    let Value::Rational(parts) = &field.value else {
        return None;
    };
    let mut degrees = 0.0;
    for (part, scale) in parts.iter().zip([1.0, 60.0, 3600.0]) {
        if part.denom == 0 {
            return None;
        }
        degrees += part.to_f64() / scale;
    }
    if !degrees.is_finite() || degrees > max {
        return None;
    }
    let south_west = exif
        .get_field(reference, In::PRIMARY)
        .and_then(|f| match &f.value {
            Value::Ascii(v) => v.first().and_then(|s| s.first()).copied(),
            _ => None,
        })
        .is_some_and(|c| c.eq_ignore_ascii_case(&negative));
    Some(if south_west { -degrees } else { degrees })
}

/// `2024:05:01 12:34:56` → `2024-05-01 12:34:56`; anything that is not a real calendar date
/// and clock time (month 13, hour 25, year 0000) is refused.
fn exif_date(raw: &str) -> Option<String> {
    let raw = raw.trim();
    let (date, time) = raw.split_once(' ').unwrap_or((raw, "00:00:00"));
    let field = |s: Option<&str>, len: usize, range: std::ops::RangeInclusive<u32>| {
        s.filter(|s| s.len() == len && s.chars().all(|c| c.is_ascii_digit()))
            .and_then(|s| s.parse::<u32>().ok())
            .filter(|v| range.contains(v))
    };
    let mut d = date.split(':');
    let y = field(d.next(), 4, 1..=9999)?;
    let m = field(d.next(), 2, 1..=12)?;
    let day = field(d.next(), 2, 1..=days_in_month(y, m))?;
    let mut t = time.trim().split(':');
    let h = field(t.next(), 2, 0..=23)?;
    let min = field(t.next(), 2, 0..=59)?;
    let sec = field(t.next(), 2, 0..=60)?;
    if d.next().is_some() || t.next().is_some() {
        return None;
    }
    Some(format!("{y:04}-{m:02}-{day:02} {h:02}:{min:02}:{sec:02}"))
}

fn days_in_month(year: u32, month: u32) -> u32 {
    match month {
        2 if year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400)) => {
            29
        }
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// `1/250 s`, `0.5 s`, `2 s`, `30 s`.
pub fn exposure_text(seconds: f64) -> String {
    if seconds <= 0.0 || !seconds.is_finite() {
        return String::new();
    }
    if seconds < 0.5 {
        format!("1/{} s", (1.0 / seconds).round() as u64)
    } else {
        format!("{} s", trim_number(seconds, 1))
    }
}

pub fn f_number_text(f: f64) -> String {
    format!("f/{}", trim_number(f, 1))
}

pub fn focal_text(mm: f64) -> String {
    format!("{} mm", trim_number(mm, 1))
}

/// `52.37012° N` / `4.89° E`.
pub fn gps_text(degrees: f64, positive: char, negative: char) -> String {
    let letter = if degrees < 0.0 { negative } else { positive };
    format!("{:.5}° {letter}", degrees.abs())
}

/// A number with at most `decimals` decimals and no trailing zeros.
pub fn trim_number(v: f64, decimals: usize) -> String {
    let s = format!("{v:.decimals$}");
    if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type Entry = (u16, u16, u32, Vec<u8>);

    /// A minimal big-endian TIFF: IFD0 with `ifd0`, and when `exif` is not empty an EXIF
    /// sub-IFD (pointer tag 0x8769) holding it, as a camera writes them.
    fn tiff(ifd0: &[Entry], exif: &[Entry]) -> Vec<u8> {
        fn ifd(entries: &[Entry], at: u32) -> (Vec<u8>, Vec<u8>) {
            let n = entries.len() as u16;
            let mut head = n.to_be_bytes().to_vec();
            let mut data = Vec::new();
            let mut data_at = at + 2 + u32::from(n) * 12 + 4;
            for (tag, ty, count, bytes) in entries {
                head.extend_from_slice(&tag.to_be_bytes());
                head.extend_from_slice(&ty.to_be_bytes());
                head.extend_from_slice(&count.to_be_bytes());
                if bytes.len() <= 4 {
                    let mut v = bytes.clone();
                    v.resize(4, 0);
                    head.extend_from_slice(&v);
                } else {
                    head.extend_from_slice(&data_at.to_be_bytes());
                    data_at += bytes.len() as u32;
                    data.extend_from_slice(bytes);
                }
            }
            head.extend_from_slice(&0u32.to_be_bytes());
            (head, data)
        }
        let mut first: Vec<Entry> = ifd0.to_vec();
        let pointer_ix = (!exif.is_empty()).then(|| {
            first.push((0x8769, 4, 1, vec![0; 4]));
            first.len() - 1
        });
        let (mut head, data) = ifd(&first, 8);
        let exif_at = 8 + (head.len() + data.len()) as u32;
        if let Some(ix) = pointer_ix {
            let slot = 2 + ix * 12 + 8;
            if let Some(dst) = head.get_mut(slot..slot + 4) {
                dst.copy_from_slice(&exif_at.to_be_bytes());
            }
        }
        let mut out = b"MM\x00\x2a\x00\x00\x00\x08".to_vec();
        out.extend_from_slice(&head);
        out.extend_from_slice(&data);
        if !exif.is_empty() {
            let (h, d) = ifd(exif, exif_at);
            out.extend_from_slice(&h);
            out.extend_from_slice(&d);
        }
        out
    }

    fn tiff_with(entries: &[Entry]) -> Vec<u8> {
        tiff(entries, &[])
    }

    fn rational(n: u32, d: u32) -> Vec<u8> {
        [n.to_be_bytes(), d.to_be_bytes()].concat()
    }

    #[test]
    fn reads_camera_fields_and_formats_them() {
        let model = b"Lumix\xe2\x80\xaeEvil\x00".to_vec();
        let date = b"2024:05:01 12:34:56\x00".to_vec();
        let tiff = tiff(
            &[
                (0x0110, 2, model.len() as u32, model),
                (0x0132, 2, date.len() as u32, date),
            ],
            &[
                (0x829a, 5, 1, rational(1, 250)),
                (0x829d, 5, 1, rational(28, 10)),
                (0x920a, 5, 1, rational(35, 1)),
            ],
        );
        let props = image_props_from(&tiff, false).expect("tiff with exif");
        let e = &props.exif;
        assert_eq!(
            e.model.as_deref(),
            Some("LumixEvil"),
            "bidi override dropped"
        );
        assert_eq!(e.date_taken.as_deref(), Some("2024-05-01 12:34:56"));
        assert_eq!(
            e.exposure_time.map(exposure_text).as_deref(),
            Some("1/250 s")
        );
        assert_eq!(e.f_number.map(f_number_text).as_deref(), Some("f/2.8"));
        assert_eq!(e.focal_length.map(focal_text).as_deref(), Some("35 mm"));
    }

    #[test]
    fn hostile_bytes_give_nothing_without_panicking() {
        // Truncated header, IFD pointing past the end, absurd entry counts, zero denominators.
        let cases: Vec<Vec<u8>> = vec![
            Vec::new(),
            b"MM\x00\x2a".to_vec(),
            b"MM\x00\x2a\xff\xff\xff\xff".to_vec(),
            b"MM\x00\x2a\x00\x00\x00\x08\xff\xff".to_vec(),
            tiff(&[], &[(0x829a, 5, 1, rational(1, 0))]),
            tiff(&[], &[(0x829a, 5, 0x0fff_ffff, rational(1, 2))]),
            b"\xff\xd8\xff\xe1\xff\xffExif\x00\x00MM".to_vec(),
            vec![0xff; 10_000],
        ];
        for bytes in cases {
            if let Some(p) = image_props_from(&bytes, false) {
                assert!(p.exif.exposure_time.is_none_or(|v| v.is_finite()));
            }
        }
    }

    #[test]
    fn overlong_strings_are_capped() {
        let long = [vec![b'x'; 10_000], vec![0]].concat();
        let tiff = tiff_with(&[(0x010f, 2, long.len() as u32, long)]);
        let props = image_props_from(&tiff, false).expect("exif");
        assert_eq!(
            props.exif.make.map(|m| m.chars().count()),
            Some(MAX_PROP_CHARS)
        );
    }

    #[test]
    fn png_header_gives_size_and_depth() {
        let mut png = Vec::new();
        image::DynamicImage::new_rgba8(3, 2)
            .write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
            .expect("encode");
        let p = image_props(&png[..], "png").expect("png");
        assert_eq!(
            (p.width, p.height, p.bit_depth),
            (Some(3), Some(2), Some(32))
        );
    }

    #[test]
    fn number_formats() {
        assert_eq!(exposure_text(2.0), "2 s");
        assert_eq!(exposure_text(0.5), "0.5 s");
        assert_eq!(exposure_text(1.0 / 60.0), "1/60 s");
        assert_eq!(gps_text(-33.86, 'N', 'S'), "33.86000° S");
        assert_eq!(trim_number(4.0, 1), "4");
        assert_eq!(exif_date("2024:05:01"), Some("2024-05-01 00:00:00".into()));
        assert_eq!(exif_date("0000:00:00 00:00:00"), None);
        assert_eq!(exif_date("2024:13:45 25:61:61"), None);
        assert_eq!(exif_date("2023:02:29 12:00:00"), None);
        assert_eq!(
            exif_date("2024:02:29 23:59:60"),
            Some("2024-02-29 23:59:60".into())
        );
        assert_eq!(exif_date("2024:05:01 12:00"), None);
        assert_eq!(exif_date("yesterday"), None);
    }

    #[test]
    fn enum_fields_read_as_plain_words() {
        assert_eq!(orientation_text(6).as_deref(), Some("Rotated 90° right"));
        assert_eq!(orientation_text(999), None);
        assert_eq!(flash_text(0x10).as_deref(), Some("Off"));
        assert_eq!(flash_text(0x19).as_deref(), Some("Fired, auto"));
        assert_eq!(
            flash_text(0x59).as_deref(),
            Some("Fired, auto, red-eye reduction")
        );
        assert_eq!(flash_text(0x20).as_deref(), Some("No flash"));
        assert_eq!(flash_text(0xffff), None);
        assert_eq!(exposure_program_text(0), None);
        assert_eq!(metering_text(5).as_deref(), Some("Matrix"));
        assert_eq!(white_balance_text(9), None);
    }

    #[test]
    fn out_of_range_numbers_and_coordinates_are_dropped() {
        let tiff = tiff(
            &[],
            &[
                (0x829a, 5, 1, rational(1, 0xffff_ffff)),
                (0x829d, 5, 1, rational(1, 0xffff_ffff)),
                (0x8827, 3, 1, vec![0, 0]),
            ],
        );
        let e = image_props_from(&tiff, false).expect("exif").exif;
        assert_eq!((e.exposure_time, e.f_number, e.iso), (None, None, None));
    }

    #[test]
    fn png_gif_and_bmp_report_stored_depth() {
        let enc = |img: image::DynamicImage, fmt| {
            let mut out = Vec::new();
            img.write_to(&mut Cursor::new(&mut out), fmt)
                .expect("encode");
            out
        };
        let grey16 = enc(
            image::DynamicImage::new_luma16(4, 4),
            image::ImageFormat::Png,
        );
        assert_eq!(
            image_props(&grey16[..], "png").and_then(|p| p.bit_depth),
            Some(16)
        );
        let rgb = enc(image::DynamicImage::new_rgb8(4, 4), image::ImageFormat::Bmp);
        assert_eq!(
            image_props(&rgb[..], "bmp").and_then(|p| p.bit_depth),
            Some(24)
        );
        // A GIF with a 256-colour global table is 8 bits per pixel, not RGBA's 32.
        let mut gif = b"GIF89a\x02\x00\x02\x00\xf7\x00\x00".to_vec();
        gif.extend_from_slice(&[0u8; 768]);
        gif.extend_from_slice(b"\x2c\x00\x00\x00\x00\x02\x00\x02\x00\x00\x02\x02\x44\x01\x00\x3b");
        assert_eq!(header_depth(&gif), Some(8));
    }

    #[test]
    fn tiff_dimensions_come_from_the_decoder() {
        let mut out = Vec::new();
        image::DynamicImage::new_rgb8(7, 3)
            .write_to(&mut Cursor::new(&mut out), image::ImageFormat::Tiff)
            .expect("encode");
        let p = image_props(&out[..], "TIF").expect("tiff");
        assert_eq!((p.width, p.height), (Some(7), Some(3)));
        // The same bytes named as a raw file: the decoder (which would read a preview) is
        // skipped and nothing else gives a size.
        let p = image_props(&out[..], "nef");
        assert!(p.is_none_or(|p| p.width.is_none()));
    }

    fn bmff_box(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut v = ((body.len() + 8) as u32).to_be_bytes().to_vec();
        v.extend_from_slice(kind);
        v.extend_from_slice(body);
        v
    }

    fn ispe(w: u32, h: u32) -> Vec<u8> {
        bmff_box(
            b"ispe",
            &[&[0u8; 4][..], &w.to_be_bytes(), &h.to_be_bytes()].concat(),
        )
    }

    #[test]
    fn heif_size_is_the_largest_ispe() {
        let ipco = bmff_box(
            b"ipco",
            &[ispe(512, 512), ispe(4032, 3024), ispe(320, 240)].concat(),
        );
        let meta = bmff_box(
            b"meta",
            &[
                &[0u8; 4][..],
                &bmff_box(b"hdlr", &[0; 20]),
                &bmff_box(b"iprp", &ipco),
            ]
            .concat(),
        );
        let heic = [bmff_box(b"ftyp", b"heic\0\0\0\0mif1heic"), meta].concat();
        let p = image_props(&heic[..], "heic").expect("heic");
        assert_eq!((p.width, p.height), (Some(4032), Some(3024)));
    }

    #[test]
    fn hostile_bmff_boxes_stop_the_walk() {
        let ftyp = bmff_box(b"ftyp", b"heic\0\0\0\0");
        let cases: Vec<Vec<u8>> = vec![
            [ftyp.clone(), 0u32.to_be_bytes().to_vec(), b"meta".to_vec()].concat(),
            [
                ftyp.clone(),
                1u32.to_be_bytes().to_vec(),
                b"meta".to_vec(),
                vec![0; 16],
            ]
            .concat(),
            [ftyp.clone(), 4u32.to_be_bytes().to_vec(), b"meta".to_vec()].concat(),
            [
                ftyp.clone(),
                0xffff_fff0u32.to_be_bytes().to_vec(),
                b"meta".to_vec(),
            ]
            .concat(),
            [
                ftyp,
                bmff_box(
                    b"meta",
                    &[
                        &[0u8; 4][..],
                        &bmff_box(b"iprp", &bmff_box(b"ipco", &bmff_box(b"ispe", &[0; 6]))),
                    ]
                    .concat(),
                ),
            ]
            .concat(),
        ];
        for bytes in cases {
            assert_eq!(isobmff_size(&bytes), None);
        }
    }

    #[test]
    fn gps_latitude_stops_at_90_degrees() {
        let gps_ifd = |deg: u32| {
            // IFD0 holding only a GPS pointer, then the GPS IFD: ref N, latitude deg/1 0 0.
            let mut out = b"MM\x00\x2a\x00\x00\x00\x08".to_vec();
            out.extend_from_slice(&1u16.to_be_bytes());
            out.extend_from_slice(&[0x88, 0x25, 0, 4, 0, 0, 0, 1, 0, 0, 0, 26]);
            out.extend_from_slice(&0u32.to_be_bytes());
            out.extend_from_slice(&2u16.to_be_bytes());
            out.extend_from_slice(&[0, 1, 0, 2, 0, 0, 0, 2, b'N', 0, 0, 0]);
            out.extend_from_slice(&[0, 2, 0, 5, 0, 0, 0, 3, 0, 0, 0, 56]);
            out.extend_from_slice(&0u32.to_be_bytes());
            for (n, d) in [(deg, 1), (0, 1), (0, 1)] {
                out.extend_from_slice(&rational(n, d));
            }
            out
        };
        let lat = |deg| image_props_from(&gps_ifd(deg), false).and_then(|p| p.exif.gps_latitude);
        assert_eq!(lat(52), Some(52.0));
        assert_eq!(lat(170), None);
    }
}
