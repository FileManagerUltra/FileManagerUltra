//! Listing metadata beyond size and mtime: created/accessed times, owner and group, and the
//! Windows attribute bits, taken from the `Metadata` a listing already has (capability
//! `listing-columns`). Owner and group names come from `/etc/passwd` and `/etc/group`, read
//! at most once per [`TTL`] and shared by every listing, so a 200 000-entry folder resolves
//! each id from memory. Names the files do not hold (directory services) stay unknown.

use std::fs::Metadata;
#[cfg(unix)]
use std::sync::Arc;
use std::time::SystemTime;

use fm_vfs::EntryMeta;

/// What a listing row gets from `meta` (the followed metadata for a symlink to a file).
pub fn meta_of(meta: &Metadata) -> EntryMeta {
    let mut out = EntryMeta {
        created: sane(meta.created().ok()),
        accessed: sane(meta.accessed().ok()),
        ..EntryMeta::default()
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        out.device = Some(meta.dev());
        let (uid, gid) = (meta.uid(), meta.gid());
        out.uid = Some(uid);
        out.gid = Some(gid);
        let (owner, group) = names(uid, gid);
        out.owner = owner;
        out.group = group;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        out.attributes = Some(meta.file_attributes());
    }
    out
}

/// Times before the epoch or unrepresentable are dropped rather than shown as 1970.
fn sane(t: Option<SystemTime>) -> Option<SystemTime> {
    t.filter(|t| t.duration_since(SystemTime::UNIX_EPOCH).is_ok())
}

#[cfg(unix)]
const TTL: std::time::Duration = std::time::Duration::from_secs(30);
/// Most ids remembered per database; a hostile or huge file cannot grow memory past this.
#[cfg(unix)]
const MAX_IDS: usize = 16_384;
#[cfg(unix)]
const MAX_DB_BYTES: u64 = 4 * 1024 * 1024;

#[cfg(unix)]
struct Db {
    read_at: std::time::Instant,
    users: std::collections::HashMap<u32, Arc<str>>,
    groups: std::collections::HashMap<u32, Arc<str>>,
}

#[cfg(unix)]
static DB: std::sync::Mutex<Option<Db>> = std::sync::Mutex::new(None);

#[cfg(unix)]
pub(crate) fn names(uid: u32, gid: u32) -> (Option<Arc<str>>, Option<Arc<str>>) {
    let Ok(mut guard) = DB.lock() else {
        return (None, None);
    };
    let stale = guard.as_ref().is_none_or(|db| db.read_at.elapsed() > TTL);
    if stale {
        *guard = Some(Db {
            read_at: std::time::Instant::now(),
            users: parse_db(&read_db("/etc/passwd")),
            groups: parse_db(&read_db("/etc/group")),
        });
    }
    match guard.as_ref() {
        Some(db) => (db.users.get(&uid).cloned(), db.groups.get(&gid).cloned()),
        None => (None, None),
    }
}

#[cfg(unix)]
pub(crate) fn read_db(path: &str) -> String {
    use std::io::Read;
    let mut text = String::new();
    if let Ok(file) = std::fs::File::open(path) {
        let _ = file.take(MAX_DB_BYTES).read_to_string(&mut text);
    }
    text
}

/// `name:password:id:…` lines; the first name for an id wins, malformed lines are skipped.
#[cfg(unix)]
pub(crate) fn parse_db(text: &str) -> std::collections::HashMap<u32, Arc<str>> {
    let mut map = std::collections::HashMap::new();
    for line in text.lines() {
        if map.len() >= MAX_IDS {
            break;
        }
        let mut f = line.split(':');
        let (Some(name), Some(_), Some(id)) = (f.next(), f.next(), f.next()) else {
            continue;
        };
        let Ok(id) = id.trim().parse::<u32>() else {
            continue;
        };
        if let Some(name) = EntryMeta::principal(name) {
            map.entry(id).or_insert(name);
        }
    }
    map
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn parses_names_and_skips_junk() {
        let db = parse_db(
            "root:x:0:0:root:/root:/bin/sh\n\
             # comment\n\
             broken\n\
             alice:x:1000:1000::/home/alice:/bin/sh\n\
             dup:x:1000:1000::/:/bin/sh\n\
             evil\u{202E}name:x:1001:1001::/:/bin/sh\n\
             big:x:99999999999:1::/:/bin/sh\n",
        );
        assert_eq!(db.get(&0).map(|n| &**n), Some("root"));
        assert_eq!(db.get(&1000).map(|n| &**n), Some("alice"));
        assert_eq!(db.get(&1001).map(|n| &**n), Some("evilname"));
        assert_eq!(db.len(), 3);
    }

    #[test]
    fn caps_the_number_of_ids() {
        let text: String = (0..MAX_IDS + 50)
            .map(|i| format!("u{i}:x:{i}:0::/:/x\n"))
            .collect();
        assert_eq!(parse_db(&text).len(), MAX_IDS);
    }

    #[test]
    fn own_file_has_ids_and_times() {
        let dir = std::env::temp_dir();
        let meta = std::fs::metadata(&dir).expect("temp dir");
        let m = meta_of(&meta);
        assert!(m.uid.is_some() && m.gid.is_some());
        assert!(m.accessed.is_some());
    }
}
