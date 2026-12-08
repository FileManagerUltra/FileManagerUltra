//! Pictures embedded in RTF (`\pict`): decoding their hex or `\bin` data and turning them
//! into a file the image decoder understands. PNG and JPEG pass through; device-independent
//! bitmaps get a BMP file header; Windows metafiles (WMF, EMF) give up the first bitmap they
//! draw. Vector drawing is not rendered. Every read is bounds-checked.

/// The picture holds only vector drawing records.
pub const VECTOR_ONLY: &str = "Picture (vector drawing) not shown";
/// A picture kind this reader does not handle (QuickDraw, OS/2 metafiles, ...).
pub const UNSUPPORTED: &str = "Picture format not supported";
/// The hex data or the metafile structure is broken.
pub const DAMAGED: &str = "Picture data is damaged";

/// Picture data as stored in the file: `hex` digits (whitespace between them allowed) or
/// raw `\bin` bytes. At most `max` decoded bytes; more is an error, not a cut picture.
pub fn decode_data(data: &[u8], hex: bool, max: usize) -> Result<Vec<u8>, String> {
    if !hex {
        if data.len() > max {
            return Err(too_large(max));
        }
        return Ok(data.to_vec());
    }
    let mut out = Vec::with_capacity((data.len() / 2).min(max));
    let mut high: Option<u8> = None;
    for &b in data {
        let digit = match b {
            b'0'..=b'9' => b - b'0',
            b'a'..=b'f' => b - b'a' + 10,
            b'A'..=b'F' => b - b'A' + 10,
            b' ' | b'\t' | b'\r' | b'\n' => continue,
            _ => return Err(DAMAGED.into()),
        };
        match high.take() {
            None => high = Some(digit),
            Some(h) => {
                if out.len() >= max {
                    return Err(too_large(max));
                }
                out.push((h << 4) | digit);
            }
        }
    }
    Ok(out)
}

fn too_large(max: usize) -> String {
    format!("The picture is larger than {} MiB", max >> 20)
}

/// Image file bytes for a picture of `kind` (`png`, `jpeg`, `dib`, `wmf`, `emf`).
pub fn to_image(kind: &str, data: Vec<u8>) -> Result<Vec<u8>, String> {
    match kind {
        "png" | "jpeg" => Ok(data),
        "dib" => bmp_from_dib(&data, None),
        "wmf" => wmf_bitmap(&data),
        "emf" => emf_bitmap(&data),
        _ => Err(UNSUPPORTED.into()),
    }
}

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    let s = b.get(at..at.checked_add(2)?)?;
    Some(u16::from_le_bytes([*s.first()?, *s.get(1)?]))
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    let s = b.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes([
        *s.first()?,
        *s.get(1)?,
        *s.get(2)?,
        *s.get(3)?,
    ]))
}

/// Size of the BITMAPINFO header plus colour table at the start of a DIB.
fn dib_header_len(dib: &[u8]) -> Option<usize> {
    let header = u32_at(dib, 0)? as usize;
    if header == 12 {
        // BITMAPCOREHEADER: RGB triples.
        let bits = u16_at(dib, 10)?;
        let colours = if bits <= 8 { 1usize << bits } else { 0 };
        return 12usize.checked_add(colours.checked_mul(3)?);
    }
    if !(40..=124).contains(&header) {
        return None;
    }
    let bits = u16_at(dib, 14)?;
    let compression = u32_at(dib, 16)?;
    let used = u32_at(dib, 32)? as usize;
    let colours = if used > 0 {
        used.min(256)
    } else if bits <= 8 {
        1usize << bits
    } else {
        0
    };
    // BI_BITFIELDS / BI_ALPHABITFIELDS with the plain 40-byte header: masks follow it.
    let masks = match (header, compression) {
        (40, 3) => 12,
        (40, 6) => 16,
        _ => 0,
    };
    header
        .checked_add(masks)?
        .checked_add(colours.checked_mul(4)?)
}

/// A BMP file from a DIB (header, colour table, bits). `header_len` overrides where the
/// bits start, when a metafile says so.
fn bmp_from_dib(dib: &[u8], header_len: Option<usize>) -> Result<Vec<u8>, String> {
    let header = header_len
        .or_else(|| dib_header_len(dib))
        .ok_or_else(|| DAMAGED.to_string())?;
    if header > dib.len() {
        return Err(DAMAGED.into());
    }
    let offset = u32::try_from(header + 14).map_err(|_| DAMAGED.to_string())?;
    let size = u32::try_from(dib.len() + 14).map_err(|_| DAMAGED.to_string())?;
    let mut out = Vec::with_capacity(dib.len() + 14);
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&size.to_le_bytes());
    out.extend_from_slice(&[0, 0, 0, 0]);
    out.extend_from_slice(&offset.to_le_bytes());
    out.extend_from_slice(dib);
    Ok(out)
}

const META_STRETCHDIB: u16 = 0x0F43;
const META_DIBSTRETCHBLT: u16 = 0x0B41;
const META_DIBBITBLT: u16 = 0x0940;
const PLACEABLE_KEY: u32 = 0x9AC6_CDD7;

/// The first bitmap a WMF draws.
fn wmf_bitmap(data: &[u8]) -> Result<Vec<u8>, String> {
    let start = if u32_at(data, 0) == Some(PLACEABLE_KEY) {
        22
    } else {
        0
    };
    let header_words = u16_at(data, start + 2).ok_or_else(|| DAMAGED.to_string())?;
    if header_words != 9 {
        return Err(DAMAGED.into());
    }
    let mut at = start + 18;
    while let (Some(words), Some(function)) = (u32_at(data, at), u16_at(data, at + 4)) {
        let len = (words as usize)
            .checked_mul(2)
            .filter(|l| *l >= 6)
            .ok_or_else(|| DAMAGED.to_string())?;
        let end = at.checked_add(len).ok_or_else(|| DAMAGED.to_string())?;
        let record = data.get(at..end.min(data.len())).unwrap_or_default();
        let dib_at = match function {
            0 => break,
            META_STRETCHDIB => Some(28),
            META_DIBSTRETCHBLT => Some(26),
            META_DIBBITBLT => Some(22),
            _ => None,
        };
        // The BLT records without a bitmap are shorter than a BITMAPINFOHEADER.
        if let Some(dib) = dib_at
            .and_then(|o| record.get(o..))
            .filter(|d| d.len() >= 40)
        {
            return bmp_from_dib(dib, None);
        }
        if end >= data.len() {
            break;
        }
        at = end;
    }
    Err(VECTOR_ONLY.into())
}

const EMR_EOF: u32 = 14;
const EMR_BITBLT: u32 = 76;
const EMR_STRETCHDIBITS: u32 = 81;

/// The first bitmap an EMF draws.
fn emf_bitmap(data: &[u8]) -> Result<Vec<u8>, String> {
    if u32_at(data, 0) != Some(1) {
        return Err(DAMAGED.into());
    }
    let mut at = 0usize;
    while let (Some(kind), Some(size)) = (u32_at(data, at), u32_at(data, at + 4)) {
        let size = size as usize;
        if size < 8 || !size.is_multiple_of(4) {
            return Err(DAMAGED.into());
        }
        let end = at.checked_add(size).ok_or_else(|| DAMAGED.to_string())?;
        let record = data.get(at..end).ok_or_else(|| DAMAGED.to_string())?;
        let fields = match kind {
            EMR_EOF => break,
            EMR_STRETCHDIBITS => Some(48),
            EMR_BITBLT => Some(84),
            _ => None,
        };
        if let Some(f) = fields
            && let (Some(off_bmi), Some(cb_bmi), Some(off_bits), Some(cb_bits)) = (
                u32_at(record, f),
                u32_at(record, f + 4),
                u32_at(record, f + 8),
                u32_at(record, f + 12),
            )
            && cb_bmi > 0
        {
            let slice = |off: u32, len: u32| {
                let off = off as usize;
                record.get(off..off.checked_add(len as usize)?)
            };
            let (Some(bmi), Some(bits)) = (slice(off_bmi, cb_bmi), slice(off_bits, cb_bits)) else {
                return Err(DAMAGED.into());
            };
            let mut dib = Vec::with_capacity(bmi.len() + bits.len());
            dib.extend_from_slice(bmi);
            dib.extend_from_slice(bits);
            return bmp_from_dib(&dib, Some(bmi.len()));
        }
        at = end;
    }
    Err(VECTOR_ONLY.into())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A 2×2 24-bit DIB (BITMAPINFOHEADER + bits).
    pub(crate) fn dib() -> Vec<u8> {
        let mut d = Vec::new();
        d.extend_from_slice(&40u32.to_le_bytes());
        d.extend_from_slice(&2i32.to_le_bytes());
        d.extend_from_slice(&2i32.to_le_bytes());
        d.extend_from_slice(&1u16.to_le_bytes());
        d.extend_from_slice(&24u16.to_le_bytes());
        d.extend_from_slice(&[0; 24]);
        // Two rows of 2 pixels × 3 bytes, padded to 8.
        d.extend_from_slice(&[0, 0, 255, 0, 255, 0, 0, 0, 255, 0, 0, 255, 255, 255, 0, 0]);
        d
    }

    /// A WMF whose drawing is one META_STRETCHDIB record holding [`dib`].
    pub(crate) fn wmf_with_bitmap() -> Vec<u8> {
        let dib = dib();
        let mut rec = Vec::new();
        let words = (6 + 22 + dib.len()) / 2;
        rec.extend_from_slice(&(words as u32).to_le_bytes());
        rec.extend_from_slice(&META_STRETCHDIB.to_le_bytes());
        rec.extend_from_slice(&[0; 22]);
        rec.extend_from_slice(&dib);
        wmf(&rec)
    }

    pub(crate) fn wmf(records: &[u8]) -> Vec<u8> {
        let mut w = Vec::new();
        w.extend_from_slice(&1u16.to_le_bytes());
        w.extend_from_slice(&9u16.to_le_bytes());
        w.extend_from_slice(&0x0300u16.to_le_bytes());
        w.extend_from_slice(&[0; 12]);
        w.extend_from_slice(records);
        // EOF record: 3 words, function 0.
        w.extend_from_slice(&3u32.to_le_bytes());
        w.extend_from_slice(&0u16.to_le_bytes());
        w
    }

    fn decodes(bytes: &[u8]) -> (u32, u32) {
        let img = image::load_from_memory(bytes).expect("decodes");
        (img.width(), img.height())
    }

    #[test]
    fn hex_and_binary_data_decode_within_the_cap() {
        assert_eq!(
            decode_data(b"89 50\r\n4e47", true, 16),
            Ok(vec![0x89, 0x50, 0x4e, 0x47])
        );
        assert_eq!(decode_data(b"zz", true, 16), Err(DAMAGED.to_string()));
        assert!(decode_data(b"00112233", true, 3).is_err());
        assert_eq!(decode_data(b"\x01\x02", false, 2), Ok(vec![1, 2]));
        assert!(decode_data(b"\x01\x02\x03", false, 2).is_err());
    }

    #[test]
    fn bitmaps_come_out_of_dibs_and_metafiles() {
        assert_eq!(decodes(&to_image("dib", dib()).expect("dib")), (2, 2));
        assert_eq!(
            decodes(&to_image("wmf", wmf_with_bitmap()).expect("wmf")),
            (2, 2)
        );

        // EMF: header record, then EMR_STRETCHDIBITS with the DIB split into bmi + bits.
        let dib = dib();
        let (bmi, bits) = dib.split_at(40);
        let mut rec = vec![0u8; 80];
        rec[0..4].copy_from_slice(&EMR_STRETCHDIBITS.to_le_bytes());
        let size = (80 + dib.len()) as u32;
        rec[4..8].copy_from_slice(&size.to_le_bytes());
        rec[48..52].copy_from_slice(&80u32.to_le_bytes());
        rec[52..56].copy_from_slice(&40u32.to_le_bytes());
        rec[56..60].copy_from_slice(&120u32.to_le_bytes());
        rec[60..64].copy_from_slice(&(bits.len() as u32).to_le_bytes());
        rec.extend_from_slice(bmi);
        rec.extend_from_slice(bits);
        let mut emf = vec![0u8; 8];
        emf[0..4].copy_from_slice(&1u32.to_le_bytes());
        emf[4..8].copy_from_slice(&8u32.to_le_bytes());
        emf.extend_from_slice(&rec);
        emf.extend_from_slice(&EMR_EOF.to_le_bytes());
        emf.extend_from_slice(&20u32.to_le_bytes());
        emf.extend_from_slice(&[0; 12]);
        assert_eq!(decodes(&to_image("emf", emf).expect("emf")), (2, 2));
    }

    #[test]
    fn vector_only_unknown_and_damaged_pictures_say_why() {
        // A LineTo record (function 0x0213) and nothing else.
        let mut line = Vec::new();
        line.extend_from_slice(&5u32.to_le_bytes());
        line.extend_from_slice(&0x0213u16.to_le_bytes());
        line.extend_from_slice(&[0; 4]);
        assert_eq!(to_image("wmf", wmf(&line)), Err(VECTOR_ONLY.to_string()));
        assert_eq!(to_image("pict", vec![1, 2]), Err(UNSUPPORTED.to_string()));
        assert_eq!(to_image("wmf", vec![1, 2, 3]), Err(DAMAGED.to_string()));
        assert_eq!(to_image("emf", vec![9; 8]), Err(DAMAGED.to_string()));
        // A record claiming 0 words, a DIB with a lying header size.
        let mut zero = wmf(&[]);
        zero.truncate(18);
        zero.extend_from_slice(&0u32.to_le_bytes());
        zero.extend_from_slice(&0x0F43u16.to_le_bytes());
        assert_eq!(to_image("wmf", zero), Err(DAMAGED.to_string()));
        let mut lying = dib();
        lying[0..4].copy_from_slice(&5000u32.to_le_bytes());
        assert!(to_image("dib", lying).is_err());
    }
}
