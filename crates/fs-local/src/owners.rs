//! Choosing and changing the owner and group of local items (`Vfs::principals`,
//! `Vfs::set_owner`).
//!
//! Linux reads `/etc/passwd` and `/etc/group` (bounded, like the listing name cache); macOS
//! asks the local directory service with `dscl` (no shell, bounded output). A change uses
//! `lchown`, so a final symlink is changed itself and never followed. On Windows only the
//! owner can be set, by account name or SID (`fm-winsec`); Windows' primary group is left
//! alone.

use std::path::Path;

use fm_vfs::{FmError, OwnerChange, Principals};

/// (id, name) pairs of users or groups.
#[cfg(unix)]
type IdNames = Vec<(u32, String)>;

#[cfg(unix)]
pub fn principals() -> Option<Principals> {
    let mut p = Principals::default();
    let (users, groups) = lists();
    for (id, name) in users {
        p.push_user(id, &name);
    }
    for (id, name) in groups {
        p.push_group(id, &name);
    }
    let me = rustix::process::geteuid().as_raw();
    p.me = Some(me);
    p.admin = me == 0;
    p.my_groups.push(rustix::process::getegid().as_raw());
    if let Ok(more) = rustix::process::getgroups() {
        p.my_groups.extend(more.into_iter().map(|g| g.as_raw()));
    }
    p.finish();
    p.me_name = p.user_name(me).map(str::to_string);
    Some(p)
}

/// Windows lists no accounts (there may be a whole domain); the owner is typed or chosen
/// from shortcuts, so only the current account is known.
#[cfg(not(unix))]
pub fn principals() -> Option<Principals> {
    let user = std::env::var("USERNAME").ok()?;
    let name = match std::env::var("USERDOMAIN") {
        Ok(domain) if !domain.is_empty() => format!("{domain}\\{user}"),
        _ => user,
    };
    Some(Principals {
        me_name: fm_vfs::owner::display_name(&name),
        ..Principals::default()
    })
}

/// (id, name) of users and groups.
#[cfg(all(unix, not(target_os = "macos")))]
fn lists() -> (IdNames, IdNames) {
    let read = |path| {
        let mut list: IdNames = crate::principals::parse_db(&crate::principals::read_db(path))
            .into_iter()
            .map(|(id, name)| (id, name.to_string()))
            .collect();
        list.sort_unstable();
        list
    };
    (read("/etc/passwd"), read("/etc/group"))
}

/// macOS keeps accounts in the directory service, not in `/etc/passwd`.
#[cfg(target_os = "macos")]
fn lists() -> (IdNames, IdNames) {
    (
        dscl(&["/Users", "UniqueID"]),
        dscl(&["/Groups", "PrimaryGroupID"]),
    )
}

/// `dscl . -list <what> <key>`: `name   id` lines; bounded, junk skipped.
#[cfg(target_os = "macos")]
fn dscl(args: &[&str]) -> IdNames {
    let Ok(out) = std::process::Command::new("/usr/bin/dscl")
        .arg(".")
        .arg("-list")
        .args(args)
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
    else {
        return Vec::new();
    };
    let text = String::from_utf8_lossy(
        out.stdout
            .get(..out.stdout.len().min(4 * 1024 * 1024))
            .unwrap_or(&[]),
    )
    .into_owned();
    parse_dscl(&text)
}

#[cfg(any(target_os = "macos", test))]
fn parse_dscl(text: &str) -> Vec<(u32, String)> {
    text.lines()
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            let name = parts.next()?;
            let id = parts.next()?.parse::<u32>().ok()?;
            Some((id, name.to_string()))
        })
        .take(fm_vfs::MAX_PRINCIPALS)
        .collect()
}

#[cfg(unix)]
pub fn set_owner(path: &Path, change: &OwnerChange, display: &str) -> Result<(), FmError> {
    let (uid, gid) = change.ids()?;
    if uid.is_none() && gid.is_none() {
        return Err(FmError::InvalidParams("nothing to change".into()));
    }
    std::os::unix::fs::lchown(path, uid, gid).map_err(|e| crate::map_io(e, display))
}

#[cfg(windows)]
pub fn set_owner(path: &Path, change: &OwnerChange, display: &str) -> Result<(), FmError> {
    use fm_vfs::Principal;
    if change.group.is_some() {
        return Err(FmError::Unsupported(
            "Windows does not use a file's group; only the owner can be changed",
        ));
    }
    let Some(Principal::Account(name)) = &change.owner else {
        return Err(FmError::InvalidParams(
            "on Windows the owner is an account name".into(),
        ));
    };
    let sid = fm_winsec::lookup_account(name).map_err(|e| win_error(e, display))?;
    fm_winsec::set_owner(path, &sid).map_err(|e| win_error(e, display))
}

#[cfg(windows)]
fn win_error(e: fm_winsec::SecError, display: &str) -> FmError {
    use fm_winsec::SecError;
    match e {
        SecError::PermissionDenied => FmError::PermissionDenied(format!(
            "{display}: Windows did not allow changing the owner (it may need the app to run as administrator)"
        )),
        SecError::NotFound => FmError::NotFound(display.to_string()),
        SecError::Invalid(why) => FmError::InvalidParams(why.to_string()),
        other => FmError::backend("owner", other.to_string()),
    }
}

#[cfg(not(any(unix, windows)))]
pub fn set_owner(_: &Path, _: &OwnerChange, _: &str) -> Result<(), FmError> {
    Err(FmError::Unsupported("owners cannot be changed here"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dscl_lines_are_parsed_and_junk_skipped() {
        let got = parse_dscl("_www  70\nalice 501\nbroken\nbob x\n  carol   502  \n");
        assert_eq!(
            got,
            vec![
                (70, "_www".to_string()),
                (501, "alice".to_string()),
                (502, "carol".to_string())
            ]
        );
    }

    #[cfg(unix)]
    #[test]
    fn principals_know_me_and_my_groups() {
        let p = principals().expect("unix lists accounts");
        let me = p.me.expect("me");
        assert_eq!(p.admin, me == 0);
        assert!(!p.my_groups.is_empty());
        assert!(p.users.iter().any(|(id, _)| *id == 0), "root is listed");
    }

    #[cfg(unix)]
    #[test]
    fn my_own_group_can_be_set_and_a_link_is_not_followed() {
        let dir = tempfile::tempdir().expect("tmp");
        let file = dir.path().join("f");
        std::fs::write(&file, b"x").expect("w");
        let link = dir.path().join("l");
        std::os::unix::fs::symlink(&file, &link).expect("link");
        let gid = rustix::process::getegid().as_raw();
        let change = OwnerChange {
            owner: None,
            group: Some(fm_vfs::Principal::Id(gid)),
        };
        set_owner(&link, &change, "l").expect("own group");
        set_owner(&file, &change, "f").expect("own group");
        assert!(set_owner(&file, &OwnerChange::default(), "f").is_err());
        let names = OwnerChange {
            owner: Some(fm_vfs::Principal::Account("alice".into())),
            group: None,
        };
        assert!(matches!(
            set_owner(&file, &names, "f"),
            Err(FmError::InvalidParams(_))
        ));
    }
}
