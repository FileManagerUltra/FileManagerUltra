//! Safe-code walk of the DACL inside a self-relative security descriptor, for display.
//!
//! Every offset and size is bounds-checked against the blob; a malformed descriptor is an
//! error, never a panic. Only plain allow and deny rules are returned (at most
//! [`MAX_ACES`]); object, callback and audit rules, and rules past the cap, are counted.

use crate::SecError;
use crate::validate::validate_descriptor;

/// Most rules returned per descriptor.
pub const MAX_ACES: usize = 64;

const SE_DACL_PRESENT: u16 = 0x0004;
const SE_DACL_PROTECTED: u16 = 0x1000;
const ACL_HEADER: usize = 8;
const ACE_HEADER: usize = 4;
const ACCESS_ALLOWED: u8 = 0;
const ACCESS_DENIED: u8 = 1;
/// Largest SID: revision, count, 6-byte authority, 15 sub-authorities.
const MAX_SUB_AUTHORITIES: usize = 15;

/// One allow or deny rule.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ace {
    pub allow: bool,
    pub mask: u32,
    /// Inheritance flags (`OBJECT_INHERIT_ACE` = 1 … `INHERITED_ACE` = 0x10).
    pub flags: u8,
    /// The binary SID, validated by [`sid_string`]'s rules.
    pub sid: Vec<u8>,
}

/// The rules of a descriptor's DACL.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Dacl {
    pub aces: Vec<Ace>,
    /// Rules not returned: other kinds, or past [`MAX_ACES`].
    pub other: usize,
    /// The DACL does not take rules from the parent.
    pub protected: bool,
    /// No DACL at all: everyone has full access.
    pub null: bool,
}

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(
        b.get(at..at.checked_add(2)?)?.try_into().ok()?,
    ))
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        b.get(at..at.checked_add(4)?)?.try_into().ok()?,
    ))
}

/// Length of the SID at the start of `b`, if it is well formed.
fn sid_len(b: &[u8]) -> Option<usize> {
    let (&revision, &count) = (b.first()?, b.get(1)?);
    let count = usize::from(count);
    if revision != 1 || count > MAX_SUB_AUTHORITIES {
        return None;
    }
    let len = 8 + 4 * count;
    (b.len() >= len).then_some(len)
}

/// `S-1-5-21-…` for a binary SID, or `None` when it is malformed.
pub fn sid_string(sid: &[u8]) -> Option<String> {
    let len = sid_len(sid)?;
    let authority = sid
        .get(2..8)?
        .iter()
        .fold(0u64, |acc, &b| (acc << 8) | u64::from(b));
    let mut out = format!("S-1-{authority}");
    let mut at = 8;
    while at < len {
        out.push('-');
        out.push_str(&u32_at(sid, at)?.to_string());
        at += 4;
    }
    Some(out)
}

/// The binary SID for `S-1-5-21-…`, or `None` when `text` is not a well-formed SID string.
pub fn sid_from_string(text: &str) -> Option<Vec<u8>> {
    let rest = text.strip_prefix("S-1-")?;
    let mut parts = rest.split('-');
    let authority: u64 = parts.next()?.parse().ok()?;
    if authority >= 1 << 48 {
        return None;
    }
    let subs: Vec<u32> = parts.map(|p| p.parse().ok()).collect::<Option<_>>()?;
    if subs.len() > MAX_SUB_AUTHORITIES {
        return None;
    }
    let mut sid = vec![1, subs.len() as u8];
    sid.extend_from_slice(authority.to_be_bytes().get(2..)?);
    for s in subs {
        sid.extend_from_slice(&s.to_le_bytes());
    }
    Some(sid)
}

/// The DACL rules of `sd`.
pub fn parse_dacl(sd: &[u8]) -> Result<Dacl, SecError> {
    validate_descriptor(sd)?;
    let bad = |why| SecError::Invalid(why);
    let control = u16_at(sd, 2).ok_or(bad("too short"))?;
    let offset = u32_at(sd, 16).ok_or(bad("too short"))? as usize;
    let mut out = Dacl {
        protected: control & SE_DACL_PROTECTED != 0,
        ..Dacl::default()
    };
    if control & SE_DACL_PRESENT == 0 || offset == 0 {
        out.null = true;
        return Ok(out);
    }
    let acl = sd.get(offset..).ok_or(bad("DACL outside the descriptor"))?;
    let size = usize::from(u16_at(acl, 2).ok_or(bad("DACL header cut off"))?);
    let count = usize::from(u16_at(acl, 4).ok_or(bad("DACL header cut off"))?);
    if size < ACL_HEADER {
        return Err(bad("DACL too short"));
    }
    let acl = acl
        .get(..size)
        .ok_or(bad("DACL runs past the descriptor"))?;
    let mut at = ACL_HEADER;
    for _ in 0..count {
        let kind = *acl.get(at).ok_or(bad("rule outside the DACL"))?;
        let flags = *acl.get(at + 1).ok_or(bad("rule outside the DACL"))?;
        let len = usize::from(u16_at(acl, at + 2).ok_or(bad("rule outside the DACL"))?);
        if len < ACE_HEADER {
            return Err(bad("rule too short"));
        }
        let ace = acl
            .get(at..at.checked_add(len).ok_or(bad("rule too long"))?)
            .ok_or(bad("rule runs past the DACL"))?;
        at += len;
        if kind != ACCESS_ALLOWED && kind != ACCESS_DENIED {
            out.other += 1;
            continue;
        }
        if out.aces.len() >= MAX_ACES {
            out.other += 1;
            continue;
        }
        let mask = u32_at(ace, 4).ok_or(bad("rule too short"))?;
        let sid = ace.get(8..).ok_or(bad("rule too short"))?;
        let sid_len = sid_len(sid).ok_or(bad("malformed SID"))?;
        out.aces.push(Ace {
            allow: kind == ACCESS_ALLOWED,
            mask,
            flags,
            sid: sid.get(..sid_len).ok_or(bad("malformed SID"))?.to_vec(),
        });
    }
    Ok(out)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A binary SID `S-1-<auth>-<subs…>`.
    pub fn sid(auth: u8, subs: &[u32]) -> Vec<u8> {
        let mut b = vec![1, subs.len() as u8, 0, 0, 0, 0, 0, auth];
        for s in subs {
            b.extend_from_slice(&s.to_le_bytes());
        }
        b
    }

    fn ace(kind: u8, flags: u8, mask: u32, sid: &[u8]) -> Vec<u8> {
        let len = (8 + sid.len()) as u16;
        let mut b = vec![kind, flags];
        b.extend_from_slice(&len.to_le_bytes());
        b.extend_from_slice(&mask.to_le_bytes());
        b.extend_from_slice(sid);
        b
    }

    /// A self-relative descriptor holding only a DACL with `aces`.
    pub fn descriptor(control: u16, aces: &[Vec<u8>]) -> Vec<u8> {
        let body: Vec<u8> = aces.concat();
        let mut acl = vec![2, 0];
        acl.extend_from_slice(&((8 + body.len()) as u16).to_le_bytes());
        acl.extend_from_slice(&(aces.len() as u16).to_le_bytes());
        acl.extend_from_slice(&[0, 0]);
        acl.extend_from_slice(&body);
        let mut sd = vec![1, 0];
        sd.extend_from_slice(&(control | 0x8000 | SE_DACL_PRESENT).to_le_bytes());
        sd.extend_from_slice(&[0; 12]);
        sd.extend_from_slice(&20u32.to_le_bytes());
        sd.extend_from_slice(&acl);
        sd
    }

    #[test]
    fn sids_print_like_windows() {
        assert_eq!(sid_string(&sid(5, &[18])).as_deref(), Some("S-1-5-18"));
        assert_eq!(
            sid_string(&sid(5, &[32, 544])).as_deref(),
            Some("S-1-5-32-544")
        );
        assert_eq!(sid_string(&sid(1, &[0])).as_deref(), Some("S-1-1-0"));
        assert_eq!(sid_string(&[2, 1, 0, 0, 0, 0, 0, 5, 0, 0, 0, 0]), None);
        assert_eq!(sid_string(&[1, 3, 0, 0, 0, 0, 0, 5]), None);
    }

    #[test]
    fn sid_strings_round_trip() {
        for text in ["S-1-5-18", "S-1-5-32-544", "S-1-1-0", "S-1-5-21-1-2-3-1001"] {
            let sid = sid_from_string(text).unwrap();
            assert_eq!(sid_string(&sid).as_deref(), Some(text));
        }
        for bad in [
            "",
            "S-1",
            "S-1-5-x",
            "S-2-5-18",
            "alice",
            "S-1-281474976710656-1",
        ] {
            assert_eq!(sid_from_string(bad), None, "{bad}");
        }
        let long = format!("S-1-5{}", "-1".repeat(16));
        assert_eq!(sid_from_string(&long), None);
    }

    #[test]
    fn rules_are_read_in_order() {
        let sd = descriptor(
            SE_DACL_PROTECTED,
            &[
                ace(1, 0, 0x0001_0000, &sid(1, &[0])),
                ace(0, 0x13, 0x001F_01FF, &sid(5, &[18])),
                ace(5, 0, 0x1, &sid(5, &[18])),
            ],
        );
        let d = parse_dacl(&sd).unwrap();
        assert!(d.protected && !d.null);
        assert_eq!(d.other, 1);
        assert_eq!(d.aces.len(), 2);
        assert!(!d.aces[0].allow);
        assert_eq!(d.aces[1].mask, 0x001F_01FF);
        assert_eq!(d.aces[1].flags, 0x13);
        assert_eq!(sid_string(&d.aces[1].sid).as_deref(), Some("S-1-5-18"));
    }

    #[test]
    fn a_missing_dacl_means_open_to_everyone() {
        let mut sd = descriptor(0, &[]);
        sd.truncate(20);
        sd[16..20].copy_from_slice(&0u32.to_le_bytes());
        assert!(parse_dacl(&sd).unwrap().null);
    }

    #[test]
    fn rules_past_the_cap_are_counted() {
        let aces: Vec<Vec<u8>> = (0..MAX_ACES + 3)
            .map(|_| ace(0, 0, 1, &sid(5, &[18])))
            .collect();
        let d = parse_dacl(&descriptor(0, &aces)).unwrap();
        assert_eq!(d.aces.len(), MAX_ACES);
        assert_eq!(d.other, 3);
    }

    #[test]
    fn hostile_descriptors_are_errors_not_panics() {
        let good = descriptor(0, &[ace(0, 0, 1, &sid(5, &[18]))]);
        // Every truncation, and every single-byte corruption, must not panic.
        for cut in 0..good.len() {
            let _ = parse_dacl(&good[..cut]);
        }
        for i in 0..good.len() {
            for v in [0u8, 1, 0x7F, 0xFF] {
                let mut bad = good.clone();
                bad[i] = v;
                let _ = parse_dacl(&bad);
            }
        }
        // An ACE count far larger than the rules present.
        let mut bad = good.clone();
        bad[24..26].copy_from_slice(&u16::MAX.to_le_bytes());
        assert!(parse_dacl(&bad).is_err());
        // A zero-length rule would loop forever without the length check.
        let mut bad = good.clone();
        bad[30..32].copy_from_slice(&0u16.to_le_bytes());
        assert!(parse_dacl(&bad).is_err());
    }
}
