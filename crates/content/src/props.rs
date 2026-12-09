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

/// Read image facts from `reader` (at most [`MAX_READ`] bytes). `None` when the bytes are
/// neither a recognised image nor carry EXIF.
pub fn image_props(reader: impl Read) -> Option<ImageProps> {
    let mut buf = Vec::new();
    reader.take(MAX_READ).read_to_end(&mut buf).ok()?;
    image_props_from(&buf)
}

pub fn image_props_from(buf: &[u8]) -> Option<ImageProps> {
    let mut out = ImageProps::default();
    let mut known = false;
    if let Ok(reader) = image::ImageReader::new(Cursor::new(buf)).with_guessed_format()
        && reader.format().is_some()
        && let Ok(decoder) = reader.into_decoder()
    {
        use image::ImageDecoder;
        let (w, h) = decoder.dimensions();
        if w > 0 && h > 0 {
            out.width = Some(w);
            out.height = Some(h);
            out.bit_depth = Some(decoder.color_type().bits_per_pixel());
            known = true;
        }
    }
    if let Ok(exif) = exif::Reader::new().read_from_container(&mut Cursor::new(buf)) {
        out.exif = exif_props(&exif);
        known = true;
    }
    known.then_some(out)
}

fn exif_props(exif: &exif::Exif) -> ExifProps {
    let field = |tag| exif.get_field(tag, In::PRIMARY);
    let text = |tag| field(tag).and_then(|f| ascii(&f.value));
    let shown = |tag| {
        field(tag)
            .and_then(|f| fm_vfs::display_text(&f.display_value().to_string(), MAX_PROP_CHARS))
    };
    let number = |tag| field(tag).and_then(|f| first_f64(&f.value));
    ExifProps {
        date_taken: text(Tag::DateTimeOriginal)
            .or_else(|| text(Tag::DateTimeDigitized))
            .or_else(|| text(Tag::DateTime))
            .and_then(|d| exif_date(&d)),
        make: text(Tag::Make),
        model: text(Tag::Model),
        lens: text(Tag::LensModel).or_else(|| text(Tag::LensMake)),
        exposure_time: number(Tag::ExposureTime).filter(|v| *v > 0.0 && *v < 1e5),
        f_number: number(Tag::FNumber).filter(|v| *v > 0.0 && *v < 1e3),
        iso: number(Tag::PhotographicSensitivity)
            .filter(|v| *v > 0.0 && *v < 1e7)
            .map(|v| v as u32),
        focal_length: number(Tag::FocalLength).filter(|v| *v > 0.0 && *v < 1e5),
        focal_length_35mm: number(Tag::FocalLengthIn35mmFilm)
            .filter(|v| *v > 0.0 && *v < 1e5)
            .map(|v| v as u32),
        flash: shown(Tag::Flash),
        orientation: shown(Tag::Orientation),
        exposure_program: shown(Tag::ExposureProgram),
        white_balance: shown(Tag::WhiteBalance),
        metering_mode: shown(Tag::MeteringMode),
        gps_latitude: gps(exif, Tag::GPSLatitude, Tag::GPSLatitudeRef, b'S'),
        gps_longitude: gps(exif, Tag::GPSLongitude, Tag::GPSLongitudeRef, b'W'),
        gps_altitude: number(Tag::GPSAltitude)
            .filter(|v| v.is_finite() && v.abs() < 1e6)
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

/// Degrees, minutes, seconds → decimal degrees; `negative` is the ref letter for south/west.
fn gps(exif: &exif::Exif, tag: Tag, reference: Tag, negative: u8) -> Option<f64> {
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
    if !degrees.is_finite() || degrees > 180.0 {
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

/// `2024:05:01 12:34:56` → `2024-05-01 12:34:56`; anything else is refused.
fn exif_date(raw: &str) -> Option<String> {
    let raw = raw.trim();
    let (date, time) = raw.split_once(' ').unwrap_or((raw, "00:00:00"));
    let mut d = date.split(':');
    let (Some(y), Some(m), Some(day)) = (d.next(), d.next(), d.next()) else {
        return None;
    };
    let ok = |s: &str, len: usize| s.len() == len && s.chars().all(|c| c.is_ascii_digit());
    if !(ok(y, 4) && ok(m, 2) && ok(day, 2)) || y == "0000" {
        return None;
    }
    let time: String = time
        .chars()
        .filter(|c| c.is_ascii_digit() || *c == ':')
        .take(8)
        .collect();
    Some(format!("{y}-{m}-{day} {time}"))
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
        let props = image_props_from(&tiff).expect("tiff with exif");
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
            if let Some(p) = image_props_from(&bytes) {
                assert!(p.exif.exposure_time.is_none_or(|v| v.is_finite()));
            }
        }
    }

    #[test]
    fn overlong_strings_are_capped() {
        let long = [vec![b'x'; 10_000], vec![0]].concat();
        let tiff = tiff_with(&[(0x010f, 2, long.len() as u32, long)]);
        let props = image_props_from(&tiff).expect("exif");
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
        let p = image_props(&png[..]).expect("png");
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
        assert_eq!(exif_date("yesterday"), None);
    }
}
