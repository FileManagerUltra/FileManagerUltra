//! [`Entry`] — one row in a directory listing.

use std::sync::Arc;
use std::time::SystemTime;

use crate::uri::VfsUri;

/// What a directory entry *is*.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum EntryKind {
    File,
    Dir,
    /// Symlink; `target` is the raw target as read from the backend (may be
    /// relative, may dangle — resolution is the caller's problem).
    Symlink {
        target: String,
    },
    /// Anything else (socket, fifo, device…): shown, never opened blindly.
    Other,
}

/// One listing row. Backends fill in what they know; `None` means "unknown", never 0.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Entry {
    pub uri: VfsUri,
    /// Display name (last path segment as the backend reports it).
    pub name: String,
    pub kind: EntryKind,
    pub size: Option<u64>,
    pub modified: Option<SystemTime>,
    /// Unix permission bits (mode & 0o7777). `None` on Windows / unknown.
    pub permissions: Option<u32>,
    /// Platform hidden flag (Windows `HIDDEN` attribute, macOS `UF_HIDDEN`). Dot-names are
    /// hidden regardless; see the engine's `is_hidden`.
    pub hidden: bool,
    /// A symlink whose target resolves to a directory (always false for other kinds).
    #[serde(default)]
    pub link_to_dir: bool,
    /// What to show instead of `name` (a Windows drive's volume label: `Data (D:)`).
    /// `name` stays the key for selection and paths.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// What else the backend learnt while listing (times, owner, attributes), for Details
    /// columns. Every field is optional; nothing here costs an extra call per entry.
    #[serde(default, skip_serializing_if = "EntryMeta::is_empty")]
    pub meta: EntryMeta,
}

/// Longest owner or group name kept from a backend (longer ones are cut).
pub const MAX_PRINCIPAL_LEN: usize = 64;

/// Extra listing metadata. `None` means unknown, never zero.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct EntryMeta {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created: Option<SystemTime>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accessed: Option<SystemTime>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uid: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gid: Option<u32>,
    /// Owner name, shared between the entries of one owner.
    #[serde(default, skip_serializing_if = "Option::is_none", with = "arc_str")]
    pub owner: Option<Arc<str>>,
    #[serde(default, skip_serializing_if = "Option::is_none", with = "arc_str")]
    pub group: Option<Arc<str>>,
    /// Windows/SMB attribute bits (`FILE_ATTRIBUTE_*`: read-only 0x1, hidden 0x2, system 0x4,
    /// archive 0x20).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attributes: Option<u32>,
}

impl EntryMeta {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// A display-safe principal name: control characters dropped, at most
    /// [`MAX_PRINCIPAL_LEN`] characters, `None` when nothing is left.
    pub fn principal(name: &str) -> Option<Arc<str>> {
        display_text(name, MAX_PRINCIPAL_LEN).map(Arc::from)
    }
}

/// Text from an untrusted source (file metadata, a server) made safe to show on one line:
/// control and bidirectional-override characters dropped, at most `max_chars` characters,
/// trimmed; `None` when nothing is left.
pub fn display_text(text: &str, max_chars: usize) -> Option<String> {
    let clean: String = text
        .chars()
        .filter(|c| !c.is_control() && !is_bidi_control(*c))
        .take(max_chars)
        .collect();
    let clean = clean.trim();
    (!clean.is_empty()).then(|| clean.to_string())
}

/// Bidirectional formatting characters that can make a name display differently from what
/// it is (U+202A..U+202E, U+2066..U+2069, U+200E/U+200F, U+061C).
pub fn is_bidi_control(c: char) -> bool {
    matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{200E}' | '\u{200F}' | '\u{061C}')
}

mod arc_str {
    use std::sync::Arc;

    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(v: &Option<Arc<str>>, s: S) -> Result<S::Ok, S::Error> {
        match v {
            Some(v) => s.serialize_some(&**v),
            None => s.serialize_none(),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Arc<str>>, D::Error> {
        Ok(Option::<String>::deserialize(d)?
            .as_deref()
            .and_then(super::EntryMeta::principal))
    }
}

impl Entry {
    pub fn new(uri: VfsUri, kind: EntryKind) -> Self {
        let name = uri.file_name().unwrap_or("/").to_string();
        Self {
            uri,
            name,
            kind,
            size: None,
            modified: None,
            permissions: None,
            hidden: false,
            link_to_dir: false,
            label: None,
            meta: EntryMeta::default(),
        }
    }

    /// The text shown for this entry: the label if the backend set one, else the name.
    pub fn display_name(&self) -> &str {
        self.label.as_deref().unwrap_or(&self.name)
    }

    pub fn is_dir(&self) -> bool {
        matches!(self.kind, EntryKind::Dir)
    }

    pub fn is_file(&self) -> bool {
        matches!(self.kind, EntryKind::File)
    }

    pub fn is_symlink(&self) -> bool {
        matches!(self.kind, EntryKind::Symlink { .. })
    }

    /// A directory, or a symlink that resolves to one: something the user can open.
    pub fn is_dir_like(&self) -> bool {
        self.is_dir() || (self.is_symlink() && self.link_to_dir)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_derives_name_from_uri() {
        let uri = VfsUri::parse("/home/alice/Docs").unwrap();
        let entry = Entry::new(uri, EntryKind::Dir);
        assert_eq!(entry.name, "Docs");
        assert!(entry.is_dir());
        assert!(!entry.is_file());
        assert!(entry.size.is_none());
    }

    #[test]
    fn principal_names_are_cleaned_and_capped() {
        assert_eq!(EntryMeta::principal("alice").as_deref(), Some("alice"));
        assert_eq!(
            EntryMeta::principal("ev\u{202E}il\n").as_deref(),
            Some("evil")
        );
        assert_eq!(EntryMeta::principal(" \u{7} ").as_deref(), None);
        let long = "x".repeat(500);
        assert_eq!(
            EntryMeta::principal(&long).map(|n| n.len()),
            Some(MAX_PRINCIPAL_LEN)
        );
    }

    #[test]
    fn meta_round_trips_and_old_entries_load() {
        let mut e = Entry::new(VfsUri::parse("/a").unwrap(), EntryKind::File);
        e.meta.owner = EntryMeta::principal("bob");
        e.meta.uid = Some(1000);
        e.meta.created = Some(SystemTime::UNIX_EPOCH);
        let json = serde_json::to_string(&e).unwrap();
        assert_eq!(serde_json::from_str::<Entry>(&json).unwrap(), e);
        let plain = Entry::new(VfsUri::parse("/a").unwrap(), EntryKind::File);
        let json = serde_json::to_string(&plain).unwrap();
        assert!(!json.contains("meta"));
        assert_eq!(serde_json::from_str::<Entry>(&json).unwrap(), plain);
    }

    #[test]
    fn root_entry_name_is_slash() {
        let entry = Entry::new(VfsUri::parse("/").unwrap(), EntryKind::Dir);
        assert_eq!(entry.name, "/");
    }
}
