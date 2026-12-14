//! PTP/MTP container and dataset encoding. Pure: no I/O, every length checked before it is
//! used, nothing allocated from a size the device reported.
//!
//! All integers are little-endian. A container is a 12-byte header (length, type, code,
//! transaction id) followed by up to five 32-bit parameters (command, response, event) or a
//! payload (data). Strings are a length byte (characters, terminating NUL included) and
//! UTF-16 code units; arrays are a 32-bit count and the elements.

use std::fmt;

/// Header size of every container.
pub const HEADER: usize = 12;
/// A data container whose payload does not fit a 32-bit length announces this length and
/// runs until the end of the data phase.
pub const LENGTH_UNKNOWN: u32 = 0xFFFF_FFFF;
/// Most array elements accepted from a device (object handles in one folder, storages...).
pub const MAX_ARRAY: usize = 1_000_000;
/// Largest non-object dataset accepted from a device (device info, object info, property
/// lists are bounded by element caps on top of this).
pub const MAX_DATASET: usize = 64 * 1024 * 1024;

/// What went wrong decoding device data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DecodeError {
    /// The data ended before the field at `at` was complete.
    Truncated { at: usize },
    /// A count or length was over its cap.
    TooLarge { what: &'static str, len: usize },
    /// A field held a value that cannot be right.
    Invalid(&'static str),
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Truncated { at } => write!(f, "the phone sent incomplete data (at byte {at})"),
            Self::TooLarge { what, len } => write!(f, "the phone sent too large a {what} ({len})"),
            Self::Invalid(what) => write!(f, "the phone sent an invalid {what}"),
        }
    }
}

/// Container types.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Command,
    Data,
    Response,
    Event,
}

impl Kind {
    fn code(self) -> u16 {
        match self {
            Self::Command => 1,
            Self::Data => 2,
            Self::Response => 3,
            Self::Event => 4,
        }
    }

    fn from_code(code: u16) -> Option<Self> {
        match code {
            1 => Some(Self::Command),
            2 => Some(Self::Data),
            3 => Some(Self::Response),
            4 => Some(Self::Event),
            _ => None,
        }
    }
}

/// A container header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    /// Whole container length including the header; [`LENGTH_UNKNOWN`] for huge data.
    pub length: u32,
    pub kind: Kind,
    pub code: u16,
    pub transaction: u32,
}

impl Header {
    pub fn decode(bytes: &[u8]) -> Result<Self, DecodeError> {
        let mut r = Reader::new(bytes);
        let length = r.u32()?;
        let kind = Kind::from_code(r.u16()?).ok_or(DecodeError::Invalid("container type"))?;
        let code = r.u16()?;
        let transaction = r.u32()?;
        if length != LENGTH_UNKNOWN && (length as usize) < HEADER {
            return Err(DecodeError::Invalid("container length"));
        }
        Ok(Self {
            length,
            kind,
            code,
            transaction,
        })
    }

    pub fn encode(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.length.to_le_bytes());
        out.extend_from_slice(&self.kind.code().to_le_bytes());
        out.extend_from_slice(&self.code.to_le_bytes());
        out.extend_from_slice(&self.transaction.to_le_bytes());
    }

    /// Payload bytes after the header, when known.
    pub fn payload_len(&self) -> Option<u64> {
        (self.length != LENGTH_UNKNOWN).then(|| u64::from(self.length) - HEADER as u64)
    }
}

/// A command, response or event: a code and up to five parameters.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Params {
    pub kind: Kind,
    pub code: u16,
    pub transaction: u32,
    pub params: Vec<u32>,
}

impl Params {
    pub fn encode(&self) -> Vec<u8> {
        let n = self.params.len().min(5);
        let mut out = Vec::with_capacity(HEADER + 4 * n);
        Header {
            length: (HEADER + 4 * n) as u32,
            kind: self.kind,
            code: self.code,
            transaction: self.transaction,
        }
        .encode(&mut out);
        for p in self.params.iter().take(5) {
            out.extend_from_slice(&p.to_le_bytes());
        }
        out
    }

    /// Decode a whole parameter container (one USB transfer).
    pub fn decode(bytes: &[u8]) -> Result<Self, DecodeError> {
        let header = Header::decode(bytes)?;
        if header.kind == Kind::Data {
            return Err(DecodeError::Invalid("container type"));
        }
        let len = header.length as usize;
        if header.length == LENGTH_UNKNOWN
            || len > HEADER + 4 * 5
            || !(len - HEADER).is_multiple_of(4)
        {
            return Err(DecodeError::Invalid("parameter container length"));
        }
        let body = bytes
            .get(HEADER..len)
            .ok_or(DecodeError::Truncated { at: bytes.len() })?;
        let (words, _) = body.as_chunks::<4>();
        let params = words.iter().map(|c| u32::from_le_bytes(*c)).collect();
        Ok(Self {
            kind: header.kind,
            code: header.code,
            transaction: header.transaction,
            params,
        })
    }
}

/// The header of a data container carrying `payload` bytes.
pub fn data_header(code: u16, transaction: u32, payload: u64) -> Vec<u8> {
    let length = u32::try_from(payload + HEADER as u64).unwrap_or(LENGTH_UNKNOWN);
    let mut out = Vec::with_capacity(HEADER);
    Header {
        length,
        kind: Kind::Data,
        code,
        transaction,
    }
    .encode(&mut out);
    out
}

/// A bounds-checked little-endian reader over device data.
pub struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, at: 0 }
    }

    pub fn remaining(&self) -> usize {
        self.bytes.len().saturating_sub(self.at)
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], DecodeError> {
        let end = self
            .at
            .checked_add(n)
            .ok_or(DecodeError::Truncated { at: self.at })?;
        let slice = self
            .bytes
            .get(self.at..end)
            .ok_or(DecodeError::Truncated { at: self.at })?;
        self.at = end;
        Ok(slice)
    }

    pub fn u8(&mut self) -> Result<u8, DecodeError> {
        Ok(self.take(1)?.first().copied().unwrap_or(0))
    }

    pub fn u16(&mut self) -> Result<u16, DecodeError> {
        let b = self.take(2)?;
        Ok(u16::from_le_bytes([
            b.first().copied().unwrap_or(0),
            b.get(1).copied().unwrap_or(0),
        ]))
    }

    pub fn u32(&mut self) -> Result<u32, DecodeError> {
        let b: [u8; 4] = self
            .take(4)?
            .try_into()
            .map_err(|_| DecodeError::Truncated { at: self.at })?;
        Ok(u32::from_le_bytes(b))
    }

    pub fn u64(&mut self) -> Result<u64, DecodeError> {
        let b: [u8; 8] = self
            .take(8)?
            .try_into()
            .map_err(|_| DecodeError::Truncated { at: self.at })?;
        Ok(u64::from_le_bytes(b))
    }

    pub fn skip(&mut self, n: usize) -> Result<(), DecodeError> {
        self.take(n).map(|_| ())
    }

    /// A PTP string: length byte in UTF-16 units (NUL included), then the units. Unpaired
    /// surrogates become U+FFFD; the terminating NUL is dropped.
    pub fn string(&mut self) -> Result<String, DecodeError> {
        let units = usize::from(self.u8()?);
        let raw = self.take(units * 2)?;
        let (pairs, _) = raw.as_chunks::<2>();
        let mut code: Vec<u16> = pairs.iter().map(|c| u16::from_le_bytes(*c)).collect();
        while code.last() == Some(&0) {
            code.pop();
        }
        Ok(String::from_utf16_lossy(&code))
    }

    /// A 32-bit counted array of 16-bit values, capped.
    pub fn array_u16(&mut self) -> Result<Vec<u16>, DecodeError> {
        let n = self.count(2)?;
        (0..n).map(|_| self.u16()).collect()
    }

    /// A 32-bit counted array of 32-bit values, capped.
    pub fn array_u32(&mut self) -> Result<Vec<u32>, DecodeError> {
        let n = self.count(4)?;
        (0..n).map(|_| self.u32()).collect()
    }

    /// An element count, refused when over [`MAX_ARRAY`] or longer than the data left.
    pub fn count(&mut self, element: usize) -> Result<usize, DecodeError> {
        let n = self.u32()? as usize;
        if n > MAX_ARRAY {
            return Err(DecodeError::TooLarge {
                what: "list",
                len: n,
            });
        }
        if n.saturating_mul(element) > self.remaining() {
            return Err(DecodeError::Truncated { at: self.at });
        }
        Ok(n)
    }
}

/// A little-endian writer for host → device datasets.
#[derive(Default)]
pub struct Writer {
    pub out: Vec<u8>,
}

impl Writer {
    pub fn u8(&mut self, v: u8) -> &mut Self {
        self.out.push(v);
        self
    }

    pub fn u16(&mut self, v: u16) -> &mut Self {
        self.out.extend_from_slice(&v.to_le_bytes());
        self
    }

    pub fn u32(&mut self, v: u32) -> &mut Self {
        self.out.extend_from_slice(&v.to_le_bytes());
        self
    }

    pub fn u64(&mut self, v: u64) -> &mut Self {
        self.out.extend_from_slice(&v.to_le_bytes());
        self
    }

    /// A PTP string, cut at 254 UTF-16 units (255 with the NUL) on a character boundary;
    /// empty strings are a single zero byte.
    pub fn string(&mut self, s: &str) -> &mut Self {
        let mut units: Vec<u16> = Vec::new();
        for c in s.chars() {
            let mut buf = [0u16; 2];
            let enc = c.encode_utf16(&mut buf);
            if units.len() + enc.len() > 254 {
                break;
            }
            units.extend_from_slice(enc);
        }
        if units.is_empty() {
            return self.u8(0);
        }
        self.u8((units.len() + 1) as u8);
        for u in units {
            self.u16(u);
        }
        self.u16(0)
    }

    pub fn array_u16(&mut self, v: &[u16]) -> &mut Self {
        self.u32(v.len() as u32);
        for x in v {
            self.u16(*x);
        }
        self
    }

    pub fn array_u32(&mut self, v: &[u32]) -> &mut Self {
        self.u32(v.len() as u32);
        for x in v {
            self.u32(*x);
        }
        self
    }
}

/// PTP date strings look like `20241231T235959` (optionally `.s`, `Z` or `±hhmm`): seconds
/// since the Unix epoch, taken as UTC; anything else is `None`.
pub fn parse_date(s: &str) -> Option<i64> {
    let digits = |r: std::ops::Range<usize>| -> Option<i64> {
        let part = s.get(r)?;
        part.bytes()
            .all(|b| b.is_ascii_digit())
            .then(|| part.parse().ok())
            .flatten()
    };
    if s.get(8..9) != Some("T") {
        return None;
    }
    let (y, mo, d) = (digits(0..4)?, digits(4..6)?, digits(6..8)?);
    let (h, mi, sec) = (digits(9..11)?, digits(11..13)?, digits(13..15)?);
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || sec > 60 {
        return None;
    }
    Some(days_from_civil(y, mo, d) * 86_400 + h * 3600 + mi * 60 + sec)
}

/// The PTP date string for Unix seconds (UTC).
pub fn format_date(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    format!(
        "{y:04}{m:02}{d:02}T{:02}{:02}{:02}",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

// Howard Hinnant's civil-date algorithms (public domain).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parameter_containers_round_trip() {
        let c = Params {
            kind: Kind::Command,
            code: 0x1007,
            transaction: 9,
            params: vec![0x0001_0001, 0, 0xFFFF_FFFF],
        };
        let bytes = c.encode();
        assert_eq!(bytes.len(), HEADER + 12);
        assert_eq!(Params::decode(&bytes), Ok(c));
    }

    #[test]
    fn hostile_headers_are_refused() {
        // Shorter than a header.
        assert!(Header::decode(&[1, 2, 3]).is_err());
        // Unknown container type.
        let mut b = Vec::new();
        b.extend_from_slice(&20u32.to_le_bytes());
        b.extend_from_slice(&9u16.to_le_bytes());
        b.extend_from_slice(&[0; 6]);
        assert_eq!(
            Header::decode(&b),
            Err(DecodeError::Invalid("container type"))
        );
        // A length below the header size.
        let mut b = Vec::new();
        b.extend_from_slice(&4u32.to_le_bytes());
        b.extend_from_slice(&3u16.to_le_bytes());
        b.extend_from_slice(&[0; 6]);
        assert!(Header::decode(&b).is_err());
        // A response announcing more parameters than it carries.
        let mut b = Params {
            kind: Kind::Response,
            code: 0x2001,
            transaction: 1,
            params: vec![1, 2],
        }
        .encode();
        b.truncate(HEADER + 4);
        assert!(Params::decode(&b).is_err());
    }

    #[test]
    fn arrays_cannot_claim_more_than_they_carry() {
        let mut w = Writer::default();
        w.u32(4_000_000_000);
        assert!(matches!(
            Reader::new(&w.out).array_u32(),
            Err(DecodeError::TooLarge { .. })
        ));
        let mut w = Writer::default();
        w.u32(10).u32(1);
        assert!(matches!(
            Reader::new(&w.out).array_u32(),
            Err(DecodeError::Truncated { .. })
        ));
        let mut w = Writer::default();
        w.array_u32(&[7, 8, 9]);
        assert_eq!(Reader::new(&w.out).array_u32(), Ok(vec![7, 8, 9]));
    }

    #[test]
    fn strings_round_trip_and_are_capped() {
        for s in ["", "DCIM", "Ünïcødé 📷", "a/b"] {
            let mut w = Writer::default();
            w.string(s);
            assert_eq!(Reader::new(&w.out).string().as_deref(), Ok(s));
        }
        let long = "x".repeat(400);
        let mut w = Writer::default();
        w.string(&long);
        let back = Reader::new(&w.out).string().unwrap_or_default();
        assert_eq!(back.len(), 254);
        // A surrogate pair is never split at the cap.
        let emoji = "📷".repeat(200);
        let mut w = Writer::default();
        w.string(&emoji);
        let back = Reader::new(&w.out).string().unwrap_or_default();
        assert!(back.chars().all(|c| c == '📷'));
        // A length byte past the end is a truncation, not a panic.
        assert!(Reader::new(&[200, b'a', 0]).string().is_err());
    }

    #[test]
    fn dates_round_trip() {
        assert_eq!(parse_date("19700101T000000"), Some(0));
        assert_eq!(parse_date("20241231T235959"), Some(1_735_689_599));
        assert_eq!(parse_date("20241231T235959.0Z"), Some(1_735_689_599));
        assert_eq!(format_date(1_735_689_599), "20241231T235959");
        for bad in [
            "",
            "2024",
            "20241331T000000",
            "2024123xT000000",
            "20241231 000000",
        ] {
            assert_eq!(parse_date(bad), None, "{bad}");
        }
    }

    #[test]
    fn decoding_random_bytes_never_panics() {
        // A tiny deterministic fuzz pass; the cargo-fuzz target runs the same decoders.
        let mut seed = 0x9E37_79B9_7F4A_7C15u64;
        for _ in 0..20_000 {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            let len = (seed % 64) as usize;
            let bytes: Vec<u8> = (0..len)
                .map(|i| (seed.rotate_left(i as u32) & 0xFF) as u8)
                .collect();
            let _ = Header::decode(&bytes);
            let _ = Params::decode(&bytes);
            let mut r = Reader::new(&bytes);
            let _ = r.string();
            let _ = r.array_u32();
            let _ = crate::dataset::ObjectInfo::decode(&bytes);
            let _ = crate::dataset::DeviceInfo::decode(&bytes);
            let _ = crate::dataset::StorageInfo::decode(&bytes);
            let _ = crate::dataset::decode_prop_list(&bytes);
        }
    }
}
