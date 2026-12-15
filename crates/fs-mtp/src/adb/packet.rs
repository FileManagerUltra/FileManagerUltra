//! ADB messages: a 24-byte header (command, two arguments, payload length, payload checksum,
//! magic) followed by the payload. Little-endian. Everything the phone sends is checked
//! before use: the magic, a known command, and a payload no larger than agreed.

pub const CNXN: u32 = 0x4e58_4e43;
pub const AUTH: u32 = 0x4854_5541;
pub const OPEN: u32 = 0x4e45_504f;
pub const OKAY: u32 = 0x5941_4b4f;
pub const CLSE: u32 = 0x4553_4c43;
pub const WRTE: u32 = 0x4554_5257;
pub const STLS: u32 = 0x534c_5453;

/// Protocol version we speak (checksums optional from this version on; we still send them,
/// for older phones).
pub const VERSION: u32 = 0x0100_0001;
/// Largest payload we accept or send.
pub const MAX_PAYLOAD: u32 = 1 << 20;
pub const HEADER: usize = 24;

pub const AUTH_TOKEN: u32 = 1;
pub const AUTH_SIGNATURE: u32 = 2;
pub const AUTH_RSAPUBLICKEY: u32 = 3;

/// One message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    pub command: u32,
    pub arg0: u32,
    pub arg1: u32,
    pub data: Vec<u8>,
}

/// A decoded header, its payload still to come.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    pub command: u32,
    pub arg0: u32,
    pub arg1: u32,
    pub len: u32,
    pub check: u32,
}

/// Sum of the payload bytes (the "checksum" of protocol version 1.0.0).
pub fn checksum(data: &[u8]) -> u32 {
    data.iter()
        .fold(0u32, |sum, b| sum.wrapping_add(u32::from(*b)))
}

impl Message {
    pub fn new(command: u32, arg0: u32, arg1: u32, data: Vec<u8>) -> Self {
        Self {
            command,
            arg0,
            arg1,
            data,
        }
    }

    pub fn header(&self) -> [u8; HEADER] {
        let len = u32::try_from(self.data.len()).unwrap_or(u32::MAX);
        let words = [
            self.command,
            self.arg0,
            self.arg1,
            len,
            checksum(&self.data),
            self.command ^ 0xffff_ffff,
        ];
        let mut out = [0u8; HEADER];
        for (chunk, word) in out.as_chunks_mut::<4>().0.iter_mut().zip(words) {
            *chunk = word.to_le_bytes();
        }
        out
    }
}

/// Decode a header; `max` is the largest payload allowed.
pub fn decode_header(bytes: &[u8; HEADER], max: u32) -> Result<Header, &'static str> {
    let (words, _) = bytes.as_chunks::<4>();
    let word = |i: usize| words.get(i).map_or(0, |w| u32::from_le_bytes(*w));
    let h = Header {
        command: word(0),
        arg0: word(1),
        arg1: word(2),
        len: word(3),
        check: word(4),
    };
    if word(5) != h.command ^ 0xffff_ffff {
        return Err("bad message magic");
    }
    if ![CNXN, AUTH, OPEN, OKAY, CLSE, WRTE, STLS].contains(&h.command) {
        return Err("unknown message");
    }
    if h.len > max.min(MAX_PAYLOAD) {
        return Err("message too large");
    }
    Ok(h)
}

/// Whether a payload matches its header's checksum (0 = not sent).
pub fn verify(h: &Header, data: &[u8]) -> bool {
    h.check == 0 || h.check == checksum(data)
}

/// A command as text, for messages: "CNXN".
pub fn name(command: u32) -> String {
    command
        .to_le_bytes()
        .iter()
        .map(|b| {
            if b.is_ascii_uppercase() {
                char::from(*b)
            } else {
                '?'
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headers_round_trip_and_hostile_ones_are_rejected() {
        let m = Message::new(WRTE, 7, 9, b"hello".to_vec());
        let h = decode_header(&m.header(), MAX_PAYLOAD).expect("header");
        assert_eq!((h.command, h.arg0, h.arg1, h.len), (WRTE, 7, 9, 5));
        assert!(verify(&h, b"hello"));
        assert!(!verify(&h, b"hellp"));
        assert_eq!(name(h.command), "WRTE");

        let mut bad = m.header();
        bad[20] ^= 1;
        assert_eq!(decode_header(&bad, MAX_PAYLOAD), Err("bad message magic"));
        let big = Message::new(WRTE, 0, 0, Vec::new()).header();
        let mut big = big;
        big[12..16].copy_from_slice(&(MAX_PAYLOAD + 1).to_le_bytes());
        assert_eq!(decode_header(&big, u32::MAX), Err("message too large"));
        let odd = Message::new(0x1234_5678, 0, 0, Vec::new()).header();
        assert_eq!(decode_header(&odd, MAX_PAYLOAD), Err("unknown message"));
    }

    #[test]
    fn random_headers_never_panic() {
        let mut x: u64 = 0x9e37_79b9_7f4a_7c15;
        for _ in 0..20_000 {
            let mut b = [0u8; HEADER];
            for byte in &mut b {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                *byte = x as u8;
            }
            if let Ok(h) = decode_header(&b, MAX_PAYLOAD) {
                assert!(h.len <= MAX_PAYLOAD);
            }
        }
    }
}
