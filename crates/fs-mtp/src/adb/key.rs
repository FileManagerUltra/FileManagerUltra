//! The ADB key: an RSA-2048 key made in memory when the app first needs it and dropped when
//! the app ends (decision D3b). It is never written anywhere, never formatted, and never
//! part of an error: the phone therefore asks "Allow USB debugging?" once per app session.
//!
//! The phone wants the public key in Android's own layout (`RSAPublicKey` of libcrypto_utils:
//! word count, `-1/n[0] mod 2^32`, the modulus and `R^2 mod n` as little-endian 32-bit words,
//! the exponent), base64-encoded and followed by a name.

use rsa::pkcs1v15::Pkcs1v15Sign;
use rsa::rand_core::{TryCryptoRng, TryRng};
use rsa::traits::PublicKeyParts;
use rsa::{BoxedUint, RsaPrivateKey, RsaPublicKey};
use std::convert::Infallible;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

/// Modulus size in 32-bit words (2048 bits): the only size phones accept.
pub const WORDS: usize = 64;
const BITS: usize = WORDS * 32;
/// Length of the encoded `RSAPublicKey` structure.
pub const BLOB: usize = 4 + 4 + WORDS * 4 + WORDS * 4 + 4;
/// A token to sign is a SHA-1-sized value.
pub const TOKEN: usize = 20;
const EXPONENT: u32 = 65_537;

/// Why there is no key or signature. Carries no key material.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyError {
    /// The system's random number source failed.
    Random,
    Generate,
    /// The phone sent a token of the wrong size.
    Token,
    Sign,
}

impl std::fmt::Display for KeyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Random => "the system's random number source failed",
            Self::Generate => "could not make a key for USB debugging",
            Self::Token => "the phone sent an invalid authentication token",
            Self::Sign => "could not answer the phone's authentication request",
        })
    }
}

impl std::error::Error for KeyError {}

/// The system's random numbers; a failure is remembered (and the key discarded) instead of
/// panicking, which the key generator's infallible interface would otherwise force.
struct SystemRandom {
    failed: bool,
}

impl TryRng for SystemRandom {
    type Error = Infallible;

    fn try_next_u32(&mut self) -> Result<u32, Infallible> {
        let mut b = [0u8; 4];
        self.try_fill_bytes(&mut b)?;
        Ok(u32::from_le_bytes(b))
    }

    fn try_next_u64(&mut self) -> Result<u64, Infallible> {
        let mut b = [0u8; 8];
        self.try_fill_bytes(&mut b)?;
        Ok(u64::from_le_bytes(b))
    }

    fn try_fill_bytes(&mut self, dst: &mut [u8]) -> Result<(), Infallible> {
        if getrandom::fill(dst).is_err() {
            self.failed = true;
            dst.fill(0);
        }
        Ok(())
    }
}

impl TryCryptoRng for SystemRandom {}

/// This computer's ADB identity for the running app.
pub struct AdbKey {
    private: RsaPrivateKey,
    /// The public key as sent to the phone: base64 of the structure, a space, a name, NUL.
    public: Vec<u8>,
}

impl std::fmt::Debug for AdbKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("AdbKey(…)")
    }
}

impl AdbKey {
    /// Make a new key.
    pub fn generate() -> Result<Self, KeyError> {
        let mut rng = SystemRandom { failed: false };
        let private = RsaPrivateKey::new(&mut rng, BITS).map_err(|_| KeyError::Generate)?;
        if rng.failed {
            return Err(KeyError::Random);
        }
        Self::from_private(private)
    }

    fn from_private(private: RsaPrivateKey) -> Result<Self, KeyError> {
        let n = private.n().as_ref().to_be_bytes();
        let blob = android_public_key(&n, EXPONENT).ok_or(KeyError::Generate)?;
        let name = format!("{}@computer", fm_brand::APP_SLUG);
        let mut public = base64(&blob).into_bytes();
        public.push(b' ');
        public.extend_from_slice(name.as_bytes());
        public.push(0);
        Ok(Self { private, public })
    }

    /// The key for this app session, made on first use and shared afterwards.
    pub fn session() -> Result<Arc<Self>, KeyError> {
        static KEY: OnceLock<Mutex<Option<Arc<AdbKey>>>> = OnceLock::new();
        let slot = KEY.get_or_init(|| Mutex::new(None));
        let mut held = slot.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(k) = held.as_ref() {
            return Ok(Arc::clone(k));
        }
        let key = Arc::new(Self::generate()?);
        *held = Some(Arc::clone(&key));
        Ok(key)
    }

    /// Sign the phone's token (PKCS#1 v1.5, the token standing for a SHA-1 digest).
    pub fn sign(&self, token: &[u8]) -> Result<Vec<u8>, KeyError> {
        if token.len() != TOKEN {
            return Err(KeyError::Token);
        }
        self.private
            .sign(Pkcs1v15Sign::new::<sha1::Sha1>(), token)
            .map_err(|_| KeyError::Sign)
    }

    /// The public key as sent to the phone.
    pub fn public_key(&self) -> &[u8] {
        &self.public
    }
}

/// `-1 / n0 mod 2^32` for odd `n0` (Newton's iteration doubles the correct bits each step).
pub fn n0inv(n0: u32) -> u32 {
    let mut inv: u32 = 1;
    for _ in 0..5 {
        inv = inv.wrapping_mul(2u32.wrapping_sub(n0.wrapping_mul(inv)));
    }
    inv.wrapping_neg()
}

/// `2^bits mod n`, `n` as little-endian words (`n > 1`), by repeated doubling.
pub fn pow2_mod(bits: usize, n: &[u32]) -> Vec<u32> {
    let mut r = vec![0u32; n.len()];
    if let Some(first) = r.first_mut() {
        *first = 1;
    }
    for _ in 0..bits {
        let mut carry = 0u32;
        for w in &mut r {
            let next = *w >> 31;
            *w = (*w << 1) | carry;
            carry = next;
        }
        if carry == 1 || !less(&r, n) {
            sub(&mut r, n);
        }
    }
    r
}

/// `a < b`, both little-endian words of one length.
fn less(a: &[u32], b: &[u32]) -> bool {
    for (x, y) in a.iter().rev().zip(b.iter().rev()) {
        if x != y {
            return x < y;
        }
    }
    false
}

/// `a -= b` modulo `2^(32·len)`.
fn sub(a: &mut [u32], b: &[u32]) {
    let mut borrow = 0u64;
    for (x, y) in a.iter_mut().zip(b) {
        let d = u64::from(*x)
            .wrapping_sub(u64::from(*y))
            .wrapping_sub(borrow);
        *x = d as u32;
        borrow = (d >> 63) & 1;
    }
}

/// Android's `RSAPublicKey` structure for a 2048-bit modulus (big-endian bytes).
pub fn android_public_key(n_be: &[u8], exponent: u32) -> Option<Vec<u8>> {
    let trimmed: Vec<u8> = n_be.iter().copied().skip_while(|b| *b == 0).collect();
    if trimmed.len() != WORDS * 4 {
        return None;
    }
    let mut words = [0u32; WORDS];
    for (w, chunk) in words.iter_mut().zip(trimmed.rchunks_exact(4)) {
        let mut b = [0u8; 4];
        b.copy_from_slice(chunk);
        *w = u32::from_be_bytes(b);
    }
    let n0 = *words.first()?;
    if n0 & 1 == 0 {
        return None;
    }
    let rr = pow2_mod(2 * BITS, &words);
    let mut out = Vec::with_capacity(BLOB);
    out.extend_from_slice(&(WORDS as u32).to_le_bytes());
    out.extend_from_slice(&n0inv(n0).to_le_bytes());
    for w in words.iter().chain(&rr) {
        out.extend_from_slice(&w.to_le_bytes());
    }
    out.extend_from_slice(&exponent.to_le_bytes());
    Some(out)
}

/// The modulus (big-endian) and exponent of an Android public key as a phone receives it
/// ("base64 name\0"); `None` for anything malformed or inconsistent.
pub fn parse_public_key(text: &[u8]) -> Option<RsaPublicKey> {
    let end = text
        .iter()
        .position(|b| *b == b' ' || *b == 0)
        .unwrap_or(text.len());
    let blob = unbase64(text.get(..end)?)?;
    if blob.len() != BLOB {
        return None;
    }
    let (words, _) = blob.as_chunks::<4>();
    let word = |i: usize| words.get(i).map(|w| u32::from_le_bytes(*w));
    if word(0)? != WORDS as u32 {
        return None;
    }
    let n_le: Vec<u32> = (0..WORDS).filter_map(|i| word(2 + i)).collect();
    let exponent = word(2 + 2 * WORDS)?;
    let mut n_be = Vec::with_capacity(WORDS * 4);
    for w in n_le.iter().rev() {
        n_be.extend_from_slice(&w.to_be_bytes());
    }
    // The precomputed values must match the modulus, as the phone's own check requires.
    let expected = android_public_key(&n_be, exponent)?;
    if expected != blob {
        return None;
    }
    let n = BoxedUint::from_be_slice_vartime(&n_be);
    let e = BoxedUint::from_be_slice_vartime(&exponent.to_be_bytes());
    RsaPublicKey::new(n, e).ok()
}

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Standard base64 with padding.
pub fn base64(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [
            chunk.first().copied().unwrap_or(0),
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        let v = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                let idx = ((v >> (18 - 6 * i)) & 63) as usize;
                out.push(char::from(ALPHABET.get(idx).copied().unwrap_or(b'A')));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Decode standard base64 with padding; `None` for anything else.
pub fn unbase64(text: &[u8]) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(4) {
        return None;
    }
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (quads, _) = text.as_chunks::<4>();
    let last = quads.len().saturating_sub(1);
    for (qi, quad) in quads.iter().enumerate() {
        let mut v = 0u32;
        let mut pad = 0;
        for (i, c) in quad.iter().enumerate() {
            let d = if *c == b'=' {
                // Padding only at the end of the last quad.
                if qi != last || i < 2 {
                    return None;
                }
                pad += 1;
                0
            } else {
                if pad > 0 {
                    return None;
                }
                ALPHABET.iter().position(|a| a == c)? as u32
            };
            v = (v << 6) | d;
        }
        let bytes = v.to_be_bytes();
        out.extend_from_slice(bytes.get(1..4 - pad)?);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modular_helpers_match_wide_arithmetic() {
        for n0 in [1u32, 3, 0xFFFF_FFFF, 0x1234_5679, 0x8000_0001] {
            assert_eq!(n0.wrapping_mul(n0inv(n0)), u32::MAX, "-1 for {n0:#x}");
        }
        // Two-word moduli, checked against u128.
        for n in [
            0xFFFF_FFFF_FFFF_FFC5u64,
            0x8000_0000_0000_001D,
            0x0000_0001_0000_0001,
            97,
        ] {
            let words = [n as u32, (n >> 32) as u32];
            for bits in [0usize, 1, 31, 64, 100, 128, 257] {
                let want = (0..bits).fold(1u128 % u128::from(n), |r, _| (r * 2) % u128::from(n));
                let got = pow2_mod(bits, &words);
                let got = u128::from(got[0]) | (u128::from(got[1]) << 32);
                assert_eq!(got, want, "2^{bits} mod {n:#x}");
            }
        }
    }

    #[test]
    fn base64_round_trips_and_rejects_garbage() {
        for s in [&b""[..], b"f", b"fo", b"foo", b"foob", b"fooba", b"foobar"] {
            assert_eq!(unbase64(base64(s).as_bytes()).as_deref(), Some(s));
        }
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
        assert_eq!(base64(b"fo"), "Zm8=");
        for bad in [
            &b"Zm9"[..],
            b"Zm=v",
            b"=m9v",
            b"Zm9v!A==",
            b"Z===",
            b"Zm8=Zm8=",
        ] {
            assert_eq!(unbase64(bad), None, "{:?}", std::str::from_utf8(bad));
        }
    }

    #[test]
    fn a_session_key_signs_tokens_the_phone_can_check_with_the_key_it_was_given() {
        let key = AdbKey::session().expect("key");
        assert!(
            Arc::ptr_eq(&key, &AdbKey::session().expect("again")),
            "one per session"
        );
        let public = parse_public_key(key.public_key()).expect("phone parses our key");
        assert_eq!(public.n(), key.private.n(), "same modulus");
        let token = [7u8; TOKEN];
        let sig = key.sign(&token).expect("sign");
        assert_eq!(sig.len(), WORDS * 4);
        public
            .verify(Pkcs1v15Sign::new::<sha1::Sha1>(), &token, &sig)
            .expect("verifies");
        assert_eq!(key.sign(&[0u8; 19]), Err(KeyError::Token));
        let text = String::from_utf8_lossy(key.public_key());
        assert!(text.ends_with("@computer\0") && text.contains(' '));
        assert_eq!(format!("{key:?}"), "AdbKey(…)", "nothing secret in Debug");
    }

    #[test]
    fn tampered_public_keys_are_refused() {
        let key = AdbKey::session().expect("key");
        let text = key.public_key();
        let end = text.iter().position(|b| *b == b' ').unwrap_or(text.len());
        let mut blob = unbase64(&text[..end]).expect("blob");
        blob[10] ^= 1; // the modulus no longer matches n0inv and rr
        assert!(parse_public_key(base64(&blob).as_bytes()).is_none());
        assert!(parse_public_key(b"not base64").is_none());
        assert!(parse_public_key(b"").is_none());
    }
}
