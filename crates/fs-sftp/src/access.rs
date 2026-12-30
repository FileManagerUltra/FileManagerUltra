//! What the signed-in user may do with an item on the server (`Vfs::access`).
//!
//! SFTP has no question for this, so it is worked out from the mode bits the way the server
//! does: owner, else group, else others. Nothing is tried out: opening a file for writing
//! counts as an upload on some servers. What cannot be known stays `None`.

use fm_vfs::YourAccess;

/// The signed-in user on the server, as far as it is known.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Me {
    pub uid: Option<u32>,
    pub groups: Vec<u32>,
    /// `groups` is the whole list, from the server's account files.
    pub all_groups: bool,
}

/// The mode, owner and group of an item.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Owned {
    pub mode: Option<u32>,
    pub uid: Option<u32>,
    pub gid: Option<u32>,
}

const READ: u32 = 0o4;
const WRITE: u32 = 0o2;
const SEARCH: u32 = 0o1;
const STICKY: u32 = 0o1000;

impl Me {
    /// `name` looked up in the server's `/etc/passwd` and `/etc/group`; `None` without an
    /// entry (an account from a directory service).
    pub(crate) fn from_files(name: &str, passwd: &str, group: Option<&str>) -> Option<Self> {
        let (uid, gid) = passwd.lines().find_map(|line| {
            let mut fields = line.trim_end().split(':');
            if fields.next() != Some(name) {
                return None;
            }
            let uid = fields.nth(1)?.parse().ok()?;
            Some((uid, fields.next()?.parse().ok()?))
        })?;
        let member = |line: &str| -> Option<u32> {
            let mut fields = line.trim_end().split(':');
            let gid = fields.nth(2)?.parse().ok()?;
            let mut names = fields.next()?.split(',');
            names.any(|n| n.trim() == name).then_some(gid)
        };
        let mut groups = vec![gid];
        groups.extend(group.unwrap_or_default().lines().filter_map(member));
        Some(Self {
            uid: Some(uid),
            groups,
            all_groups: group.is_some(),
        })
    }

    /// Without an entry: the owner of the folder the server puts `name` in after signing in.
    /// Not when that is root: folders users are locked into always belong to root.
    pub(crate) fn from_login_folder(name: &str, folder: Owned) -> Self {
        Self {
            uid: folder.uid.filter(|uid| *uid != 0 || name == "root"),
            ..Self::default()
        }
    }

    fn root(&self) -> bool {
        self.uid == Some(0)
    }

    /// Whether all of the `want` bits are granted on `item`.
    fn may(&self, item: Owned, want: u32) -> Option<bool> {
        if self.root() {
            return Some(true);
        }
        let mode = item.mode?;
        let class = |shift: u32| (mode >> shift) & want == want;
        let (owner, group, others) = (class(6), class(3), class(0));
        let same = |answers: &[bool]| {
            let first = answers.first().copied();
            first.filter(|f| answers.iter().all(|a| a == f))
        };
        let (Some(me), Some(uid)) = (self.uid, item.uid) else {
            return same(&[owner, group, others]);
        };
        if me == uid {
            return Some(owner);
        }
        match item.gid {
            Some(gid) if self.groups.contains(&gid) => Some(group),
            Some(_) if self.all_groups => Some(others),
            _ => same(&[group, others]),
        }
    }

    /// What this user may do with `item`, which stands in `folder` (`None` for the top).
    pub(crate) fn access(&self, item: Owned, is_dir: bool, folder: Option<Owned>) -> YourAccess {
        let search = if is_dir { SEARCH } else { 0 };
        let owns = |what: Owned| Some(self.uid? == what.uid?);
        let delete = folder.and_then(|folder| {
            let allowed = self.may(folder, WRITE | SEARCH)?;
            // In a sticky folder (like /tmp) only the item's or the folder's owner may delete.
            if allowed && !self.root() && folder.mode? & STICKY != 0 {
                return Some(owns(item)? || owns(folder)?);
            }
            Some(allowed)
        });
        YourAccess {
            read: self.may(item, READ | search),
            change: self.may(item, WRITE | search),
            delete,
            permissions: if self.root() { Some(true) } else { owns(item) },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PASSWD: &str = "root:x:0:0:root:/root:/bin/sh\njunk\nann:x:bad:1::/:\n\
        bob:x:1001:1001:Bob:/home/bob:/bin/sh\r\nbobby:x:1002:1002::/:/bin/sh\n";
    const GROUP: &str = "wheel:x:10:bobby\nweb:x:33:ann,bob\nbob:x:1001:\nbad:x:x:bob\n";

    fn owned(mode: u32, uid: u32, gid: u32) -> Owned {
        Owned {
            mode: Some(mode),
            uid: Some(uid),
            gid: Some(gid),
        }
    }

    #[test]
    fn the_account_files_say_who_we_are() {
        let bob = Me::from_files("bob", PASSWD, Some(GROUP)).expect("bob");
        assert_eq!(bob.uid, Some(1001));
        assert_eq!(bob.groups, vec![1001, 33]);
        assert!(bob.all_groups);
        assert!(!Me::from_files("bob", PASSWD, None).expect("bob").all_groups);
        assert_eq!(Me::from_files("ann", PASSWD, Some(GROUP)), None, "bad id");
        assert_eq!(Me::from_files("r.silvis", PASSWD, Some(GROUP)), None);
        assert_eq!(Me::from_files("", PASSWD, Some(GROUP)), None);
    }

    #[test]
    fn a_folder_of_root_does_not_make_us_root() {
        let jail = owned(0o755, 0, 0);
        assert_eq!(Me::from_login_folder("bob", jail).uid, None);
        assert_eq!(Me::from_login_folder("root", jail).uid, Some(0));
        let home = owned(0o700, 1001, 1001);
        assert_eq!(Me::from_login_folder("bob", home).uid, Some(1001));
    }

    #[test]
    fn owner_group_and_others_count_as_on_the_server() {
        let bob = Me::from_files("bob", PASSWD, Some(GROUP)).expect("bob");
        let home = Some(owned(0o755, 1001, 1001));
        let all = bob.access(owned(0o660, 1001, 5), false, home);
        assert_eq!(
            [all.read, all.change, all.delete, all.permissions],
            [Some(true); 4]
        );
        // Only the owner's own bits count for the owner.
        assert_eq!(bob.may(owned(0o077, 1001, 33), READ), Some(false));
        assert_eq!(bob.may(owned(0o640, 7, 33), READ), Some(true), "group");
        assert_eq!(bob.may(owned(0o640, 7, 33), WRITE), Some(false));
        assert_eq!(bob.may(owned(0o664, 7, 8), WRITE), Some(false), "others");
        // A folder needs search as well.
        let you = bob.access(owned(0o744, 7, 8), true, None);
        assert_eq!((you.read, you.delete), (Some(false), None));
        assert_eq!(you.permissions, Some(false));
    }

    #[test]
    fn what_is_not_known_is_not_claimed() {
        // From a directory service: our groups are not known.
        let me = Me::from_login_folder("r.silvis", owned(0o700, 5000, 100));
        assert_eq!(me.may(owned(0o660, 7, 100), READ), None);
        assert_eq!(me.may(owned(0o644, 7, 100), READ), Some(true));
        assert_eq!(me.may(owned(0o644, 7, 100), WRITE), Some(false));
        assert_eq!(me.may(owned(0o600, 5000, 100), WRITE), Some(true));
        let nobody = Me::default();
        assert_eq!(nobody.may(owned(0o600, 7, 7), READ), None);
        assert_eq!(nobody.may(owned(0o666, 7, 7), READ), Some(true));
        let you = nobody.access(owned(0o666, 7, 7), false, Some(owned(0o1777, 0, 0)));
        assert_eq!((you.delete, you.permissions), (None, None));
        let bare = Owned {
            mode: None,
            uid: None,
            gid: None,
        };
        assert_eq!(me.access(bare, false, Some(bare)), YourAccess::default());
    }

    #[test]
    fn a_sticky_folder_protects_the_files_of_others() {
        let bob = Me::from_files("bob", PASSWD, Some(GROUP)).expect("bob");
        let tmp = Some(owned(0o1777, 0, 0));
        assert_eq!(
            bob.access(owned(0o666, 7, 7), false, tmp).delete,
            Some(false)
        );
        assert_eq!(
            bob.access(owned(0o600, 1001, 7), false, tmp).delete,
            Some(true)
        );
        let root = Me::from_files("root", PASSWD, Some(GROUP)).expect("root");
        let you = root.access(owned(0o000, 7, 7), false, tmp);
        assert_eq!((you.read, you.delete), (Some(true), Some(true)));
    }
}
