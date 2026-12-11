//! Owners and groups — pure data for showing and changing who owns an item.
//!
//! On Unix and SFTP an owner or group is a number (uid/gid) with an optional name; on
//! Windows and SMB it is an account (`DOMAIN\name`) with a SID. [`Principals`] lists the
//! choices a backend knows about; it is untrusted input and capped by [`Principals::push_user`]
//! and [`Principals::push_group`].

use crate::entry::display_text;

/// Most users and most groups kept in one [`Principals`] list.
pub const MAX_PRINCIPALS: usize = 16_384;
/// Longest account name kept.
pub const MAX_ACCOUNT_NAME: usize = 256;

/// The owner or group of an item, as far as the backend knows it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Account {
    /// `alice`, or `DOMAIN\alice` on Windows.
    pub name: Option<String>,
    /// uid or gid (Unix, SFTP).
    pub id: Option<u32>,
    /// `S-1-5-…` (Windows, SMB).
    pub sid: Option<String>,
}

impl Account {
    /// The name, else the id, else the SID; empty when nothing is known.
    pub fn shown(&self) -> String {
        match (&self.name, self.id, &self.sid) {
            (Some(name), Some(id), _) => format!("{name} ({id})"),
            (Some(name), None, _) => name.clone(),
            (None, Some(id), _) => id.to_string(),
            (None, None, Some(sid)) => sid.clone(),
            (None, None, None) => String::new(),
        }
    }
}

/// An account name cleaned for display (control characters dropped, length capped).
pub fn display_name(name: &str) -> Option<String> {
    display_text(name, MAX_ACCOUNT_NAME)
}

/// `(id, name)` from `name:password:id:…` lines (`/etc/passwd`, `/etc/group`); lines that
/// do not have that shape are skipped. Bounded by the text itself (callers cap its size).
pub fn account_db(text: &str) -> impl Iterator<Item = (u32, &str)> {
    text.lines().filter_map(|line| {
        let mut f = line.split(':');
        let (name, _, id) = (f.next()?, f.next()?, f.next()?);
        let id = id.trim().parse().ok()?;
        (!name.is_empty() && !name.starts_with('#')).then_some((id, name))
    })
}

/// Who an owner or group should become.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Principal {
    /// uid or gid (Unix, SFTP).
    Id(u32),
    /// `DOMAIN\name`, `name` or a SID string (Windows).
    Account(String),
}

/// A requested owner and/or group change; `None` keeps the current one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OwnerChange {
    pub owner: Option<Principal>,
    pub group: Option<Principal>,
}

impl OwnerChange {
    pub fn is_empty(&self) -> bool {
        self.owner.is_none() && self.group.is_none()
    }

    /// Both parts as ids, when they are ids (Unix, SFTP).
    pub fn ids(&self) -> Result<(Option<u32>, Option<u32>), crate::FmError> {
        let id = |p: &Option<Principal>| match p {
            None => Ok(None),
            Some(Principal::Id(id)) => Ok(Some(*id)),
            Some(Principal::Account(_)) => Err(crate::FmError::InvalidParams(
                "owner and group are numbers here".into(),
            )),
        };
        Ok((id(&self.owner)?, id(&self.group)?))
    }
}

/// The users and groups a location knows, for choosing an owner or group.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Principals {
    /// (uid, name), sorted by name.
    pub users: Vec<(u32, String)>,
    /// (gid, name), sorted by name.
    pub groups: Vec<(u32, String)>,
    /// Groups the user running the app belongs to (may change a group to these).
    pub my_groups: Vec<u32>,
    /// The user running the app.
    pub me: Option<u32>,
    /// The account name of the user running the app (Windows: `DOMAIN\name`), for
    /// "take ownership".
    pub me_name: Option<String>,
    /// Root: may change any owner without elevation.
    pub admin: bool,
    /// Some users or groups were left out ([`MAX_PRINCIPALS`]).
    pub truncated: bool,
}

impl Principals {
    pub fn push_user(&mut self, id: u32, name: &str) {
        if let Some(name) = Self::clean(name, &mut self.truncated, self.users.len()) {
            self.users.push((id, name));
        }
    }

    pub fn push_group(&mut self, id: u32, name: &str) {
        if let Some(name) = Self::clean(name, &mut self.truncated, self.groups.len()) {
            self.groups.push((id, name));
        }
    }

    fn clean(name: &str, truncated: &mut bool, len: usize) -> Option<String> {
        if len >= MAX_PRINCIPALS {
            *truncated = true;
            return None;
        }
        display_text(name, MAX_ACCOUNT_NAME)
    }

    /// Sort both lists by name and drop repeated ids (first wins).
    pub fn finish(&mut self) {
        for list in [&mut self.users, &mut self.groups] {
            let mut seen = std::collections::HashSet::new();
            list.retain(|(id, _)| seen.insert(*id));
            list.sort_by_key(|a| a.1.to_lowercase());
        }
        self.my_groups.sort_unstable();
        self.my_groups.dedup();
    }

    /// Add the users of a `/etc/passwd`-style text (`name:x:id:…`; junk lines skipped).
    pub fn push_users_db(&mut self, text: &str) {
        for (id, name) in account_db(text) {
            self.push_user(id, name);
        }
    }

    /// Add the groups of a `/etc/group`-style text.
    pub fn push_groups_db(&mut self, text: &str) {
        for (id, name) in account_db(text) {
            self.push_group(id, name);
        }
    }

    pub fn user_name(&self, id: u32) -> Option<&str> {
        self.users
            .iter()
            .find(|(u, _)| *u == id)
            .map(|(_, n)| n.as_str())
    }

    pub fn group_name(&self, id: u32) -> Option<&str> {
        self.groups
            .iter()
            .find(|(g, _)| *g == id)
            .map(|(_, n)| n.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn account_files_parse_and_skip_junk() {
        let mut p = Principals::default();
        p.push_users_db("root:x:0:0:root:/root:/bin/sh\n# x:y:1\nbroken\nbob:x:1001:1001::/:/bin/sh\nbig:x:99999999999:1\n");
        p.push_groups_db("wheel:x:10:alice\n");
        p.finish();
        assert_eq!(p.user_name(0), Some("root"));
        assert_eq!(p.user_name(1001), Some("bob"));
        assert_eq!(p.users.len(), 2);
        assert_eq!(p.group_name(10), Some("wheel"));
    }

    #[test]
    fn lists_are_capped_cleaned_sorted_and_unique() {
        let mut p = Principals::default();
        p.push_user(1000, "zoe");
        p.push_user(0, "root");
        p.push_user(1000, "zoe-again");
        p.push_user(5, "bad\u{202e}name\n");
        p.finish();
        assert_eq!(
            p.users,
            vec![
                (5, "badname".to_string()),
                (0, "root".to_string()),
                (1000, "zoe".to_string())
            ]
        );
        let mut big = Principals::default();
        for i in 0..MAX_PRINCIPALS as u32 + 3 {
            big.push_group(i, "g");
        }
        assert_eq!(big.groups.len(), MAX_PRINCIPALS);
        assert!(big.truncated);
    }

    #[test]
    fn accounts_show_what_is_known() {
        let a = Account {
            name: Some("alice".into()),
            id: Some(1000),
            sid: None,
        };
        assert_eq!(a.shown(), "alice (1000)");
        let s = Account {
            sid: Some("S-1-5-18".into()),
            ..Account::default()
        };
        assert_eq!(s.shown(), "S-1-5-18");
    }

    #[test]
    fn ids_refuse_account_names() {
        let c = OwnerChange {
            owner: Some(Principal::Id(5)),
            group: None,
        };
        assert_eq!(c.ids().unwrap(), (Some(5), None));
        let w = OwnerChange {
            owner: Some(Principal::Account("PC\\bob".into())),
            group: None,
        };
        assert!(w.ids().is_err());
        assert!(OwnerChange::default().is_empty());
    }
}
