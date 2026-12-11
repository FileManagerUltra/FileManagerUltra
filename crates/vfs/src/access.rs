//! Who may do what with one item — pure data, read with [`Vfs::access`](crate::Vfs::access).
//!
//! [`YourAccess`] is what the user running the app may do, as the operating system answers
//! it (so groups, deny rules and the Windows read-only attribute all count). On Windows
//! [`AccessInfo::entries`] also lists the item's access rules (its DACL) for display.
//! Values are untrusted: [`AccessInfo::push_entry`] caps the list and the name lengths.

/// Most access rules kept per item; the rest are counted in [`AccessInfo::more_entries`].
pub const MAX_ACCESS_ENTRIES: usize = 64;

/// Windows file rights (`winnt.h`), for classifying an access mask.
pub mod rights {
    pub const READ_DATA: u32 = 0x0001;
    pub const WRITE_DATA: u32 = 0x0002;
    pub const APPEND_DATA: u32 = 0x0004;
    pub const READ_EA: u32 = 0x0008;
    pub const WRITE_EA: u32 = 0x0010;
    pub const EXECUTE: u32 = 0x0020;
    pub const DELETE_CHILD: u32 = 0x0040;
    pub const READ_ATTRIBUTES: u32 = 0x0080;
    pub const WRITE_ATTRIBUTES: u32 = 0x0100;
    pub const DELETE: u32 = 0x0001_0000;
    pub const READ_CONTROL: u32 = 0x0002_0000;
    pub const WRITE_DAC: u32 = 0x0004_0000;
    pub const WRITE_OWNER: u32 = 0x0008_0000;
    pub const SYNCHRONIZE: u32 = 0x0010_0000;
    pub const GENERIC_ALL: u32 = 0x1000_0000;
    pub const GENERIC_EXECUTE: u32 = 0x2000_0000;
    pub const GENERIC_WRITE: u32 = 0x4000_0000;
    pub const GENERIC_READ: u32 = 0x8000_0000;

    pub const FILE_GENERIC_READ: u32 =
        READ_CONTROL | READ_DATA | READ_ATTRIBUTES | READ_EA | SYNCHRONIZE;
    pub const FILE_GENERIC_WRITE: u32 =
        READ_CONTROL | WRITE_DATA | WRITE_ATTRIBUTES | WRITE_EA | APPEND_DATA | SYNCHRONIZE;
    pub const FILE_GENERIC_EXECUTE: u32 = READ_CONTROL | READ_ATTRIBUTES | EXECUTE | SYNCHRONIZE;
    pub const FILE_ALL_ACCESS: u32 = 0x001F_01FF;
    /// Explorer's "Modify": read, write, run and delete.
    pub const MODIFY: u32 = FILE_GENERIC_READ | FILE_GENERIC_WRITE | FILE_GENERIC_EXECUTE | DELETE;
    /// Explorer's "Read & execute".
    pub const READ_EXECUTE: u32 = FILE_GENERIC_READ | FILE_GENERIC_EXECUTE;

    /// `mask` with the generic bits replaced by the file rights they stand for.
    pub fn map_generic(mask: u32) -> u32 {
        let mut out = mask & !(GENERIC_ALL | GENERIC_EXECUTE | GENERIC_WRITE | GENERIC_READ);
        if mask & GENERIC_ALL != 0 {
            out |= FILE_ALL_ACCESS;
        }
        if mask & GENERIC_READ != 0 {
            out |= FILE_GENERIC_READ;
        }
        if mask & GENERIC_WRITE != 0 {
            out |= FILE_GENERIC_WRITE;
        }
        if mask & GENERIC_EXECUTE != 0 {
            out |= FILE_GENERIC_EXECUTE;
        }
        out
    }
}

/// An access mask summed up the way Explorer's Security tab names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccessLevel {
    FullControl,
    /// Read, write, run and delete, but not change permissions or owner.
    Modify,
    /// Read and run (for a folder: list and open).
    ReadExecute,
    Read,
    Write,
    /// Some other combination of rights.
    Special,
}

impl AccessLevel {
    /// The highest named level `mask` (generic bits allowed) fully contains.
    pub fn of(mask: u32) -> Self {
        let m = rights::map_generic(mask);
        let has = |want: u32| m & want == want;
        if has(rights::FILE_ALL_ACCESS) {
            Self::FullControl
        } else if has(rights::MODIFY) {
            Self::Modify
        } else if has(rights::READ_EXECUTE) {
            Self::ReadExecute
        } else if has(rights::FILE_GENERIC_READ) {
            Self::Read
        } else if has(rights::FILE_GENERIC_WRITE & !rights::READ_CONTROL) {
            Self::Write
        } else {
            Self::Special
        }
    }
}

/// An account Windows knows by a fixed SID, so the app can describe it in any language.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WellKnown {
    Everyone,
    System,
    Administrators,
    Users,
    AuthenticatedUsers,
    CreatorOwner,
    TrustedInstaller,
}

impl WellKnown {
    /// The account for a SID string (`S-1-5-18`), if it is one of these.
    pub fn from_sid(sid: &str) -> Option<Self> {
        Some(match sid {
            "S-1-1-0" => Self::Everyone,
            "S-1-5-18" => Self::System,
            "S-1-5-32-544" => Self::Administrators,
            "S-1-5-32-545" => Self::Users,
            "S-1-5-11" => Self::AuthenticatedUsers,
            "S-1-3-0" => Self::CreatorOwner,
            "S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464" => {
                Self::TrustedInstaller
            }
            _ => return None,
        })
    }
}

/// Inheritance flags of a rule (`OBJECT_INHERIT_ACE` …).
pub mod ace_flags {
    pub const OBJECT_INHERIT: u8 = 0x01;
    pub const CONTAINER_INHERIT: u8 = 0x02;
    pub const NO_PROPAGATE: u8 = 0x04;
    pub const INHERIT_ONLY: u8 = 0x08;
    pub const INHERITED: u8 = 0x10;
}

/// Where a folder's rule applies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppliesTo {
    /// This item only (always the case for a file).
    ThisOnly,
    ThisSubfoldersAndFiles,
    ThisAndSubfolders,
    ThisAndFiles,
    SubfoldersAndFilesOnly,
    SubfoldersOnly,
    FilesOnly,
}

/// One access rule of an item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccessEntry {
    /// `DOMAIN\name`, or the SID string when the name does not resolve.
    pub who: String,
    pub well_known: Option<WellKnown>,
    /// `false`: a deny rule.
    pub allow: bool,
    pub mask: u32,
    /// [`ace_flags`].
    pub flags: u8,
}

impl AccessEntry {
    pub fn level(&self) -> AccessLevel {
        AccessLevel::of(self.mask)
    }

    /// Taken from the folder above rather than set on this item.
    pub fn inherited(&self) -> bool {
        self.flags & ace_flags::INHERITED != 0
    }

    /// Where the rule applies, for an item that is a folder.
    pub fn applies_to(&self) -> AppliesTo {
        let objects = self.flags & ace_flags::OBJECT_INHERIT != 0;
        let containers = self.flags & ace_flags::CONTAINER_INHERIT != 0;
        let only_inside = self.flags & ace_flags::INHERIT_ONLY != 0;
        match (only_inside, containers, objects) {
            (false, false, false) => AppliesTo::ThisOnly,
            (false, true, true) => AppliesTo::ThisSubfoldersAndFiles,
            (false, true, false) => AppliesTo::ThisAndSubfolders,
            (false, false, true) => AppliesTo::ThisAndFiles,
            (true, true, true) => AppliesTo::SubfoldersAndFilesOnly,
            (true, true, false) => AppliesTo::SubfoldersOnly,
            (true, false, true) => AppliesTo::FilesOnly,
            // Inherit-only without any target never applies; show it as "only this".
            (true, false, false) => AppliesTo::ThisOnly,
        }
    }
}

/// What the user running the app may do with the item. `None`: could not tell.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct YourAccess {
    /// Open and read a file; list a folder.
    pub read: Option<bool>,
    /// Change a file's contents; add items to a folder.
    pub change: Option<bool>,
    /// Delete or rename the item.
    pub delete: Option<bool>,
    /// Change who has access (Windows security; on Unix: being the owner).
    pub permissions: Option<bool>,
}

/// Everything [`Vfs::access`](crate::Vfs::access) found out.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AccessInfo {
    pub you: YourAccess,
    /// The item's access rules (Windows), in order; empty where the platform has none.
    pub entries: Vec<AccessEntry>,
    /// Rules past [`MAX_ACCESS_ENTRIES`], or of kinds not listed (object or callback rules).
    pub more_entries: usize,
    /// `Some(false)`: the item does not take rules from the folder above (Windows).
    pub inherits: Option<bool>,
    /// The item has no rule list at all, so everyone may do everything (Windows null DACL).
    pub open_to_everyone: bool,
    /// Who owns the item, when the backend reads it here (Windows, SMB, Unix).
    pub owner: Option<crate::Account>,
    /// The item's group (Unix group, or Windows' primary group).
    pub group: Option<crate::Account>,
}

impl AccessInfo {
    /// Add a rule, counting it in `more_entries` once the list is full.
    pub fn push_entry(&mut self, mut entry: AccessEntry) {
        if self.entries.len() >= MAX_ACCESS_ENTRIES {
            self.more_entries += 1;
            return;
        }
        if entry.who.len() > crate::MAX_OWNER_NAME {
            let mut cut = crate::MAX_OWNER_NAME;
            while !entry.who.is_char_boundary(cut) {
                cut -= 1;
            }
            entry.who.truncate(cut);
        }
        self.entries.push(entry);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_match_explorer() {
        assert_eq!(AccessLevel::of(0x001F_01FF), AccessLevel::FullControl);
        assert_eq!(
            AccessLevel::of(rights::GENERIC_ALL),
            AccessLevel::FullControl
        );
        assert_eq!(AccessLevel::of(0x0013_01BF), AccessLevel::Modify);
        assert_eq!(AccessLevel::of(0x0012_00A9), AccessLevel::ReadExecute);
        assert_eq!(AccessLevel::of(0x0012_0089), AccessLevel::Read);
        assert_eq!(AccessLevel::of(0x0010_0116), AccessLevel::Write);
        assert_eq!(AccessLevel::of(rights::GENERIC_READ), AccessLevel::Read);
        assert_eq!(
            AccessLevel::of(rights::GENERIC_READ | rights::GENERIC_EXECUTE),
            AccessLevel::ReadExecute
        );
        assert_eq!(AccessLevel::of(rights::DELETE), AccessLevel::Special);
        assert_eq!(AccessLevel::of(0), AccessLevel::Special);
    }

    #[test]
    fn scope_follows_the_inheritance_flags() {
        let e = |flags| AccessEntry {
            who: "x".into(),
            well_known: None,
            allow: true,
            mask: 0,
            flags,
        };
        use ace_flags::*;
        assert_eq!(e(0).applies_to(), AppliesTo::ThisOnly);
        assert_eq!(
            e(OBJECT_INHERIT | CONTAINER_INHERIT | INHERITED).applies_to(),
            AppliesTo::ThisSubfoldersAndFiles
        );
        assert_eq!(
            e(OBJECT_INHERIT | CONTAINER_INHERIT | INHERIT_ONLY).applies_to(),
            AppliesTo::SubfoldersAndFilesOnly
        );
        assert_eq!(
            e(CONTAINER_INHERIT).applies_to(),
            AppliesTo::ThisAndSubfolders
        );
        assert!(e(INHERITED).inherited());
        assert!(!e(OBJECT_INHERIT).inherited());
    }

    #[test]
    fn well_known_accounts_are_found_by_sid() {
        assert_eq!(WellKnown::from_sid("S-1-5-18"), Some(WellKnown::System));
        assert_eq!(WellKnown::from_sid("S-1-1-0"), Some(WellKnown::Everyone));
        assert_eq!(WellKnown::from_sid("S-1-5-21-1-2-3-1001"), None);
    }

    #[test]
    fn the_rule_list_is_capped_and_names_are_bounded() {
        let mut info = AccessInfo::default();
        for _ in 0..MAX_ACCESS_ENTRIES + 5 {
            info.push_entry(AccessEntry {
                who: "é".repeat(400),
                well_known: None,
                allow: true,
                mask: 0,
                flags: 0,
            });
        }
        assert_eq!(info.entries.len(), MAX_ACCESS_ENTRIES);
        assert_eq!(info.more_entries, 5);
        assert!(
            info.entries
                .iter()
                .all(|e| e.who.len() <= crate::MAX_OWNER_NAME)
        );
    }
}
