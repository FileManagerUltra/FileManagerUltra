//! What the current user may do with a local item (capability `local-backend`, `Vfs::access`).
//!
//! The operating system is asked, never second-guessed: Unix `access(2)`; on Windows a
//! handle is opened with only the right in question (sharing everything, never creating,
//! truncating or deleting) and closed at once, so groups, deny rules, UAC and the
//! read-only attribute all count. On Windows the item's DACL is listed for display.

use std::fs;
use std::path::Path;

use fm_vfs::{AccessInfo, FmError, YourAccess};

pub fn read(path: &Path, display: &str) -> Result<Option<AccessInfo>, FmError> {
    let meta = fs::metadata(path).map_err(|e| crate::map_io(e, display))?;
    let mut info = AccessInfo::default();
    platform(path, &meta, &mut info);
    Ok(Some(info))
}

#[cfg(unix)]
fn platform(path: &Path, meta: &fs::Metadata, info: &mut AccessInfo) {
    use rustix::fs::{Access, access};
    use std::os::unix::fs::MetadataExt;
    let ask = |p: &Path, how: Access| match access(p, how) {
        Ok(()) => Some(true),
        Err(rustix::io::Errno::ACCESS | rustix::io::Errno::ROFS | rustix::io::Errno::PERM) => {
            Some(false)
        }
        Err(_) => None,
    };
    let dir = meta.is_dir();
    let search = if dir {
        Access::EXEC_OK
    } else {
        Access::empty()
    };
    let me = rustix::process::geteuid().as_raw();
    let root = me == 0;
    let parent = path.parent().filter(|p| !p.as_os_str().is_empty());
    let delete = parent.and_then(|p| {
        let allowed = ask(p, Access::WRITE_OK | Access::EXEC_OK)?;
        // In a sticky folder (like /tmp) only the item's or the folder's owner may delete.
        let sticky = fs::metadata(p).ok()?;
        if allowed && sticky.mode() & 0o1000 != 0 && !root {
            return Some(meta.uid() == me || sticky.uid() == me);
        }
        Some(allowed)
    });
    let (owner, group) = crate::principals::names(meta.uid(), meta.gid());
    info.owner = Some(fm_vfs::Account {
        name: owner.map(|n| n.to_string()),
        id: Some(meta.uid()),
        sid: None,
    });
    info.group = Some(fm_vfs::Account {
        name: group.map(|n| n.to_string()),
        id: Some(meta.gid()),
        sid: None,
    });
    info.you = YourAccess {
        read: ask(path, Access::READ_OK | search),
        change: ask(path, Access::WRITE_OK | search),
        delete,
        permissions: Some(root || meta.uid() == me),
    };
}

#[cfg(windows)]
fn platform(path: &Path, meta: &fs::Metadata, info: &mut AccessInfo) {
    use fm_vfs::access::rights;
    const FILE_ADD_FILE: u32 = 0x2;
    const FILE_ADD_SUBDIRECTORY: u32 = 0x4;
    let dir = meta.is_dir();
    let change = if dir {
        FILE_ADD_FILE | FILE_ADD_SUBDIRECTORY
    } else {
        rights::WRITE_DATA | rights::APPEND_DATA
    };
    // A read-only file fails the change probe (Windows refuses write access); deleting it
    // through the Recycle Bin still works, so the delete probe asks only for the right.
    info.you = YourAccess {
        read: probe(path, rights::READ_DATA, dir),
        change: probe(path, change, dir),
        delete: probe(path, rights::DELETE, dir),
        permissions: probe(path, rights::WRITE_DAC, dir),
    };
    rules(path, info);
}

/// Open `path` asking for exactly `access`; `Some(false)` when Windows says no.
#[cfg(windows)]
fn probe(path: &Path, access: u32, dir: bool) -> Option<bool> {
    use std::os::windows::fs::OpenOptionsExt;
    const SHARE_ALL: u32 = 0x1 | 0x2 | 0x4;
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    let mut options = fs::OpenOptions::new();
    // OPEN_EXISTING: no create, no truncate; no delete-on-close flag.
    options.access_mode(access).share_mode(SHARE_ALL);
    if dir {
        options.custom_flags(FILE_FLAG_BACKUP_SEMANTICS);
    }
    match options.open(path) {
        Ok(_handle) => Some(true),
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => Some(false),
        // In use without sharing, or anything else: cannot tell.
        Err(_) => None,
    }
}

/// The item's DACL as display rows.
#[cfg(windows)]
fn rules(path: &Path, info: &mut AccessInfo) {
    if let Ok(sec) = fm_winsec::read(path) {
        let account = |name: Option<String>| fm_vfs::Account {
            name,
            ..fm_vfs::Account::default()
        };
        info.owner = Some(account(sec.owner));
        info.group = Some(account(sec.group));
    }
    let Ok(descriptor) = fm_winsec::read_dacl(path) else {
        return;
    };
    let Ok(dacl) = fm_winsec::parse_dacl(&descriptor) else {
        return;
    };
    info.inherits = Some(!dacl.protected);
    info.open_to_everyone = dacl.null;
    info.more_entries = dacl.other;
    for ace in dacl.aces {
        let sid = fm_winsec::sid_string(&ace.sid).unwrap_or_default();
        info.push_entry(fm_vfs::AccessEntry {
            who: fm_winsec::account_name(&ace.sid).unwrap_or_else(|| sid.clone()),
            well_known: fm_vfs::WellKnown::from_sid(&sid),
            allow: ace.allow,
            mask: ace.mask,
            flags: ace.flags,
        });
    }
}

#[cfg(not(any(unix, windows)))]
fn platform(_: &Path, _: &fs::Metadata, _: &mut AccessInfo) {}
