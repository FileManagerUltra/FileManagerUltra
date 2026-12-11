//! The Win32 security calls: the only module of this crate allowed to use `unsafe`.
//!
//! Every block states the invariant it relies on. Buffers handed to Windows are owned
//! `Vec<u64>` (8-byte aligned, as ACL structures expect) that outlive the call; the
//! descriptor is validated in safe code first and checked with `IsValidSecurityDescriptor`
//! before any pointer inside it is used.
#![allow(unsafe_code)]

use std::ffi::c_void;

use windows::Win32::Foundation::{CloseHandle, HANDLE, HLOCAL, LUID, LocalFree};
use windows::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND, ERROR_INSUFFICIENT_BUFFER, ERROR_INVALID_OWNER,
    ERROR_INVALID_PRIMARY_GROUP, ERROR_NONE_MAPPED, ERROR_NOT_SUPPORTED, ERROR_PATH_NOT_FOUND,
    ERROR_PRIVILEGE_NOT_HELD, ERROR_SUCCESS, WIN32_ERROR,
};
use windows::Win32::Security::Authorization::{
    GetNamedSecurityInfoW, SE_FILE_OBJECT, SetNamedSecurityInfoW,
};
use windows::Win32::Security::{
    ACL, AdjustTokenPrivileges, DACL_SECURITY_INFORMATION, GROUP_SECURITY_INFORMATION,
    GetFileSecurityW, GetSecurityDescriptorControl, GetSecurityDescriptorDacl,
    GetSecurityDescriptorGroup, GetSecurityDescriptorLength, GetSecurityDescriptorOwner,
    IsValidSecurityDescriptor, LUID_AND_ATTRIBUTES, LookupAccountNameW, LookupAccountSidW,
    LookupPrivilegeValueW, OBJECT_SECURITY_INFORMATION, OWNER_SECURITY_INFORMATION,
    PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, SE_PRIVILEGE_ENABLED,
    SE_RESTORE_NAME, SE_TAKE_OWNERSHIP_NAME, SID_NAME_USE, TOKEN_ADJUST_PRIVILEGES,
    TOKEN_PRIVILEGES, TOKEN_PRIVILEGES_ATTRIBUTES, UNPROTECTED_DACL_SECURITY_INFORMATION,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::core::{BOOL, PCWSTR, PWSTR};

use crate::validate::MAX_SD_BYTES;
use crate::{Parts, SecError, Security};

const SE_DACL_PROTECTED: u16 = 0x1000;
const NAME_UNITS: usize = 256;

fn map_error(code: WIN32_ERROR) -> SecError {
    match code {
        ERROR_ACCESS_DENIED
        | ERROR_PRIVILEGE_NOT_HELD
        | ERROR_INVALID_OWNER
        | ERROR_INVALID_PRIMARY_GROUP => SecError::PermissionDenied,
        ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND | ERROR_NONE_MAPPED => SecError::NotFound,
        ERROR_NOT_SUPPORTED => SecError::Unsupported,
        other => SecError::Os(other.0),
    }
}

fn last_error() -> SecError {
    let code = std::io::Error::last_os_error().raw_os_error().unwrap_or(0);
    map_error(WIN32_ERROR(code as u32))
}

/// An 8-byte aligned copy of `bytes`, zero padded to a whole number of words.
fn aligned(bytes: &[u8]) -> Vec<u64> {
    let mut words = vec![0u64; bytes.len().div_ceil(8)];
    for (w, chunk) in words.iter_mut().zip(bytes.chunks(8)) {
        let mut b = [0u8; 8];
        b[..chunk.len()].copy_from_slice(chunk);
        *w = u64::from_ne_bytes(b);
    }
    words
}

fn psd(words: &mut [u64]) -> PSECURITY_DESCRIPTOR {
    PSECURITY_DESCRIPTOR(words.as_mut_ptr().cast::<c_void>())
}

pub fn read(wide: &[u16]) -> Result<Security, SecError> {
    let info = OWNER_SECURITY_INFORMATION | GROUP_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION;
    let name = PCWSTR(wide.as_ptr());
    let mut needed = 0u32;
    // SAFETY: `wide` is NUL-terminated (checked by `wide_path`) and outlives the call; a null
    // descriptor with length 0 only asks for the required size.
    let first = unsafe { GetFileSecurityW(name, info.0, None, 0, &mut needed) };
    if first.as_bool() {
        return Err(SecError::Invalid("empty descriptor"));
    }
    let err = last_error();
    if err != SecError::Os(ERROR_INSUFFICIENT_BUFFER.0) {
        return Err(err);
    }
    let needed = needed as usize;
    if needed == 0 || needed > MAX_SD_BYTES {
        return Err(SecError::Invalid("too large"));
    }
    let mut buf = vec![0u64; needed.div_ceil(8)];
    let mut written = 0u32;
    // SAFETY: `buf` holds at least `needed` bytes and lives past the call.
    let second = unsafe {
        GetFileSecurityW(
            name,
            info.0,
            Some(psd(&mut buf)),
            needed as u32,
            &mut written,
        )
    };
    if !second.as_bool() {
        return Err(last_error());
    }
    // SAFETY: Windows just filled `buf` with a descriptor it produced.
    let len = unsafe { GetSecurityDescriptorLength(psd(&mut buf)) } as usize;
    if len == 0 || len > needed || len > MAX_SD_BYTES {
        return Err(SecError::Invalid("inconsistent length"));
    }
    let mut descriptor = Vec::with_capacity(buf.len() * 8);
    for w in &buf {
        descriptor.extend_from_slice(&w.to_ne_bytes());
    }
    descriptor.truncate(len);
    let (owner, group) = names(&mut buf);
    Ok(Security {
        descriptor,
        owner,
        group,
    })
}

/// The DACL as a self-relative descriptor, read with `GetNamedSecurityInfoW`, which (unlike
/// `GetFileSecurityW`) reports which rules are inherited. For display only.
pub fn read_dacl(wide: &[u16]) -> Result<Vec<u8>, SecError> {
    let mut sd = PSECURITY_DESCRIPTOR::default();
    // SAFETY: `wide` is NUL-terminated (checked by `wide_path`) and outlives the call; on
    // success Windows stores a LocalAlloc'd self-relative descriptor in `sd`, freed below.
    let code = unsafe {
        GetNamedSecurityInfoW(
            PCWSTR(wide.as_ptr()),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            None,
            None,
            None,
            None,
            &mut sd,
        )
    };
    if code != ERROR_SUCCESS {
        return Err(map_error(code));
    }
    if sd.0.is_null() {
        return Err(SecError::Invalid("empty descriptor"));
    }
    // SAFETY: `sd` is the valid descriptor Windows just returned; it is copied out before
    // being freed exactly once, and not used afterwards.
    let out = unsafe {
        let len = GetSecurityDescriptorLength(sd) as usize;
        let copied = (len > 0 && len <= MAX_SD_BYTES)
            .then(|| std::slice::from_raw_parts(sd.0.cast::<u8>(), len).to_vec());
        let _ = LocalFree(Some(HLOCAL(sd.0)));
        copied
    };
    out.ok_or(SecError::Invalid("too large"))
}

/// Largest SID (`SECURITY_MAX_SID_SIZE` is 68 bytes), rounded up to whole words.
const SID_WORDS: usize = 9;

/// The binary SID of an account name (`DOMAIN\name` or `name`); `wide` is NUL-terminated.
pub fn lookup_account(wide: &[u16]) -> Result<Vec<u8>, SecError> {
    let mut sid = [0u64; SID_WORDS];
    let mut sid_len = (SID_WORDS * 8) as u32;
    let mut domain = [0u16; NAME_UNITS];
    let mut domain_len = NAME_UNITS as u32;
    let mut kind = SID_NAME_USE::default();
    // SAFETY: `wide` is NUL-terminated (checked by `wide_path`'s rules in the caller) and
    // outlives the call; `sid` and `domain` are local buffers whose sizes are passed with them.
    let found = unsafe {
        LookupAccountNameW(
            PCWSTR::null(),
            PCWSTR(wide.as_ptr()),
            Some(PSID(sid.as_mut_ptr().cast::<c_void>())),
            &mut sid_len,
            Some(PWSTR(domain.as_mut_ptr())),
            &mut domain_len,
            &mut kind,
        )
    };
    if found.is_err() {
        return Err(last_error());
    }
    let mut bytes: Vec<u8> = sid.iter().flat_map(|w| w.to_ne_bytes()).collect();
    bytes.truncate((sid_len as usize).min(SID_WORDS * 8));
    Ok(bytes)
}

/// Make `sid` (validated by `acl::sid_string`) the owner of `wide`. Taking ownership and
/// giving it to another account need `SeTakeOwnershipPrivilege` / `SeRestorePrivilege`:
/// they are switched on only for this call and only if the token already holds them (an
/// elevated session); they are switched off again afterwards.
pub fn set_owner(wide: &[u16], sid: &[u8]) -> Result<(), SecError> {
    let mut words = aligned(sid);
    let privileged = Privileges::enable();
    // SAFETY: `wide` is NUL-terminated and outlives the call; the SID points into `words`,
    // a private aligned copy of a validated SID, alive until the end of this function.
    let code = unsafe {
        SetNamedSecurityInfoW(
            PCWSTR(wide.as_ptr()),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION,
            Some(PSID(words.as_mut_ptr().cast::<c_void>())),
            None,
            None,
            None,
        )
    };
    drop(privileged);
    if code == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(map_error(code))
    }
}

/// Ownership privileges switched on for the lifetime of the value (best effort).
struct Privileges {
    token: Option<HANDLE>,
}

impl Privileges {
    fn enable() -> Self {
        let mut token = HANDLE::default();
        // SAFETY: the pseudo handle of this process needs no closing; `token` is a live local.
        let opened =
            unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES, &mut token) };
        if opened.is_err() {
            return Self { token: None };
        }
        Self::set(token, SE_PRIVILEGE_ENABLED);
        Self { token: Some(token) }
    }

    fn set(token: HANDLE, attributes: TOKEN_PRIVILEGES_ATTRIBUTES) {
        for name in [SE_TAKE_OWNERSHIP_NAME, SE_RESTORE_NAME] {
            let mut luid = LUID::default();
            // SAFETY: `name` is a static NUL-terminated constant; `luid` is a live local.
            if unsafe { LookupPrivilegeValueW(PCWSTR::null(), name, &mut luid) }.is_err() {
                continue;
            }
            let wanted = TOKEN_PRIVILEGES {
                PrivilegeCount: 1,
                Privileges: [LUID_AND_ATTRIBUTES {
                    Luid: luid,
                    Attributes: attributes,
                }],
            };
            // SAFETY: `token` is open with TOKEN_ADJUST_PRIVILEGES; `wanted` outlives the
            // call. A privilege the token does not hold is simply not assigned.
            let _ = unsafe { AdjustTokenPrivileges(token, false, Some(&wanted), 0, None, None) };
        }
    }
}

impl Drop for Privileges {
    fn drop(&mut self) {
        if let Some(token) = self.token.take() {
            Self::set(token, TOKEN_PRIVILEGES_ATTRIBUTES(0));
            // SAFETY: `token` was opened by `enable` and is closed exactly once here.
            let _ = unsafe { CloseHandle(token) };
        }
    }
}

/// Resolve owner and group to `DOMAIN\name`; unresolvable accounts just yield `None`.
fn names(buf: &mut [u64]) -> (Option<String>, Option<String>) {
    let mut owner = PSID::default();
    let mut group = PSID::default();
    let mut defaulted = BOOL(0);
    // SAFETY: `buf` holds a valid descriptor; the returned SIDs point inside it and are only
    // used while `buf` is alive.
    let (o, g) = unsafe {
        (
            GetSecurityDescriptorOwner(psd(buf), &mut owner, &mut defaulted).is_ok(),
            GetSecurityDescriptorGroup(psd(buf), &mut group, &mut defaulted).is_ok(),
        )
    };
    (
        o.then(|| lookup(owner)).flatten(),
        g.then(|| lookup(group)).flatten(),
    )
}

/// Name of a SID already validated by `acl::sid_string` (revision 1, its sub-authority
/// count matching its length), so `LookupAccountSidW` reads only inside `words`, which
/// outlives the call.
pub fn account_name(sid: &[u8]) -> Option<String> {
    let mut words = aligned(sid);
    lookup(PSID(words.as_mut_ptr().cast::<c_void>()))
}

fn lookup(sid: PSID) -> Option<String> {
    if sid.0.is_null() {
        return None;
    }
    let mut name = [0u16; NAME_UNITS];
    let mut domain = [0u16; NAME_UNITS];
    let (mut nl, mut dl) = (NAME_UNITS as u32, NAME_UNITS as u32);
    let mut kind = SID_NAME_USE::default();
    // SAFETY: both buffers are `NAME_UNITS` long and their lengths are passed alongside;
    // `sid` points into a live, valid descriptor or a live, validated SID copy.
    let ok = unsafe {
        LookupAccountSidW(
            PCWSTR::null(),
            sid,
            Some(PWSTR(name.as_mut_ptr())),
            &mut nl,
            Some(PWSTR(domain.as_mut_ptr())),
            &mut dl,
            &mut kind,
        )
    };
    ok.ok()?;
    let n = String::from_utf16(name.get(..nl as usize)?).ok()?;
    let d = String::from_utf16(domain.get(..dl as usize)?).ok()?;
    Some(if d.is_empty() { n } else { format!("{d}\\{n}") })
}

pub fn write(wide: &[u16], descriptor: &[u8], parts: Parts) -> Result<(), SecError> {
    let mut buf = aligned(descriptor);
    let sd = psd(&mut buf);
    // SAFETY: `buf` is a private, aligned copy of the (size- and offset-checked) blob.
    if !unsafe { IsValidSecurityDescriptor(sd) }.as_bool() {
        return Err(SecError::Invalid("rejected by Windows"));
    }

    let mut control = 0u16;
    let mut revision = 0u32;
    // SAFETY: `sd` is valid (above) and the out-pointers are live locals.
    unsafe { GetSecurityDescriptorControl(sd, &mut control, &mut revision) }
        .map_err(|_| SecError::Invalid("no control flags"))?;

    let (mut owner, mut group) = (PSID::default(), PSID::default());
    let mut dacl: *mut ACL = std::ptr::null_mut();
    let (mut defaulted, mut present) = (BOOL(0), BOOL(0));
    // SAFETY: as above; the SID and ACL pointers returned point inside `buf`, which lives
    // until the end of this function.
    unsafe {
        GetSecurityDescriptorOwner(sd, &mut owner, &mut defaulted)
            .map_err(|_| SecError::Invalid("bad owner"))?;
        GetSecurityDescriptorGroup(sd, &mut group, &mut defaulted)
            .map_err(|_| SecError::Invalid("bad group"))?;
        GetSecurityDescriptorDacl(sd, &mut present, &mut dacl, &mut defaulted)
            .map_err(|_| SecError::Invalid("bad DACL"))?;
    }

    let mut info = OBJECT_SECURITY_INFORMATION(0);
    if parts.owner && !owner.0.is_null() {
        info |= OWNER_SECURITY_INFORMATION;
    }
    if parts.owner && !group.0.is_null() {
        info |= GROUP_SECURITY_INFORMATION;
    }
    if parts.dacl && present.as_bool() {
        info |= DACL_SECURITY_INFORMATION;
        info |= if control & SE_DACL_PROTECTED != 0 {
            PROTECTED_DACL_SECURITY_INFORMATION
        } else {
            UNPROTECTED_DACL_SECURITY_INFORMATION
        };
    }
    if info.0 == 0 {
        return Ok(());
    }
    // SAFETY: `wide` is NUL-terminated; the SID/ACL pointers are null or point into `buf`,
    // which outlives the call. Windows only reads them.
    let code = unsafe {
        SetNamedSecurityInfoW(
            PCWSTR(wide.as_ptr()),
            SE_FILE_OBJECT,
            info,
            (parts.owner && !owner.0.is_null()).then_some(owner),
            (parts.owner && !group.0.is_null()).then_some(group),
            (parts.dacl && present.as_bool() && !dacl.is_null()).then_some(dacl.cast_const()),
            None,
        )
    };
    if code == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(map_error(code))
    }
}
