//! File properties: name, location, kind, size, dates and permissions of the selection,
//! a live folder-size count, and `file.chmod`.
//!
//! The folder walk runs on its own thread (never a job lane, which directory reads share)
//! and publishes running totals through a mutex the UI reads each frame. It never follows
//! symlinks, is capped in entries and depth, and stops when the dialog closes.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use fm_vfs::{Entry, EntryKind, FmError, Vfs, VfsUri};

use crate::file_cmds::{focused_dir, focused_selection, object, parse_sources};
use crate::fileops::OpRequest;
use crate::registry::{CommandSpec, Params};
use crate::session::Session;

/// Entries visited before the count stops (shown as "more than").
pub const MAX_WALK_ENTRIES: u64 = 5_000_000;
/// Deepest folder level walked.
pub const MAX_WALK_DEPTH: usize = 256;

/// Running totals of the walk.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PropsInfo {
    /// `stat` of a single item whose parent listing is not cached.
    pub stat: Option<Entry>,
    pub files: u64,
    pub dirs: u64,
    pub bytes: u64,
    /// Folders that could not be read (permission denied, vanished…).
    pub unreadable: u64,
    pub done: bool,
    /// The walk hit [`MAX_WALK_ENTRIES`] or [`MAX_WALK_DEPTH`].
    pub truncated: bool,
    /// Why there is no folder count (e.g. SMB), or a stat error.
    pub note: Option<String>,
    /// Free and total space where a single item lives, as its backend reports it.
    pub space: Option<fm_vfs::SpaceInfo>,
    /// What the user may do with a single item, and its access rules (local items).
    pub access: Option<fm_vfs::AccessInfo>,
    /// Users and groups the owner pickers offer (shared: the dialog copies this every frame).
    pub principals: Option<Arc<fm_vfs::Principals>>,
}

#[derive(Debug)]
pub struct Properties {
    pub items: Vec<VfsUri>,
    /// The single item is the root of this volume: shown as a drive, not walked.
    pub volume: Option<crate::devices::Volume>,
    shared: Arc<Mutex<PropsInfo>>,
    cancel: Arc<AtomicBool>,
}

impl Properties {
    pub fn info(&self) -> PropsInfo {
        lock(&self.shared).clone()
    }
}

impl Drop for Properties {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

fn lock(m: &Mutex<PropsInfo>) -> std::sync::MutexGuard<'_, PropsInfo> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl Session {
    /// The single item's entry: from its parent's cached listing (fresh after a chmod), else
    /// the walker's `stat`.
    pub fn properties_entry(&self) -> Option<Entry> {
        let p = self.properties.as_ref()?;
        let [uri] = p.items.as_slice() else {
            return None;
        };
        uri.parent()
            .and_then(|parent| self.dirs.entries(&parent))
            .and_then(|entries| entries.iter().find(|e| e.uri == *uri).cloned())
            .or_else(|| p.info().stat)
    }
}

/// Count one top-level item and, for a folder, everything below it.
fn walk(
    vfs: &dyn Vfs,
    root: &VfsUri,
    single: bool,
    shared: &Mutex<PropsInfo>,
    cancel: &AtomicBool,
) {
    let entry = match vfs.stat(root) {
        Ok(e) => e,
        Err(e) => {
            lock(shared).note = Some(e.to_string());
            return;
        }
    };
    {
        let mut info = lock(shared);
        if single {
            info.stat = Some(entry.clone());
        }
        match entry.kind {
            EntryKind::Dir => info.dirs += 1,
            _ => {
                info.files += 1;
                info.bytes += entry.size.unwrap_or(0);
            }
        }
    }
    if entry.kind != EntryKind::Dir {
        return;
    }
    let mut stack = vec![(root.clone(), 0usize)];
    let mut seen: u64 = 0;
    while let Some((dir, depth)) = stack.pop() {
        if cancel.load(Ordering::Relaxed) {
            return;
        }
        let children = match vfs.read_dir(&dir) {
            Ok(c) => c,
            Err(_) => {
                lock(shared).unreadable += 1;
                continue;
            }
        };
        let (mut files, mut dirs, mut bytes) = (0u64, 0u64, 0u64);
        for child in children {
            seen += 1;
            match child.kind {
                EntryKind::Dir => {
                    dirs += 1;
                    if depth + 1 < MAX_WALK_DEPTH {
                        stack.push((child.uri, depth + 1));
                    } else {
                        lock(shared).truncated = true;
                    }
                }
                _ => {
                    files += 1;
                    bytes += child.size.unwrap_or(0);
                }
            }
        }
        let mut info = lock(shared);
        info.files += files;
        info.dirs += dirs;
        info.bytes += bytes;
        if seen >= MAX_WALK_ENTRIES {
            info.truncated = true;
            return;
        }
    }
}

fn start(s: &mut Session, items: Vec<VfsUri>) -> Result<(), FmError> {
    let shared = Arc::new(Mutex::new(PropsInfo::default()));
    let cancel = Arc::new(AtomicBool::new(false));
    // A drive (volume root) shows its used and free space; walking it could take minutes.
    let volume = match items.as_slice() {
        [one] => s.volumes.volume_root(one),
        _ => None,
    };
    if let Some(v) = &volume {
        let mut info = lock(&shared);
        info.bytes = v
            .total
            .zip(v.free)
            .map_or(0, |(total, free)| total.saturating_sub(free));
        info.space = v
            .total
            .zip(v.free)
            .map(|(total, available)| fm_vfs::SpaceInfo { total, available });
        info.done = true;
        drop(info);
        s.properties = Some(Properties {
            items,
            volume,
            shared,
            cancel,
        });
        return Ok(());
    }
    // Local, SFTP and SMB-share folders are walked on this thread (never a job lane); the
    // Network/Servers folders and an SMB server root show the cached listing only.
    let walkable: Vec<(Arc<dyn Vfs>, VfsUri)> = items
        .iter()
        .filter(|u| crate::search_cmds::searchable(u).is_ok())
        .filter_map(|u| s.backends.get_for(u).map(|vfs| (vfs, u.clone())))
        .collect();
    if walkable.len() < items.len() {
        let mut info = lock(&shared);
        info.note = Some("Folder contents are not counted on this kind of location".into());
        info.done = walkable.is_empty();
    }
    if !walkable.is_empty() {
        let single = items.len() == 1;
        let (thread_shared, thread_cancel) = (shared.clone(), cancel.clone());
        std::thread::Builder::new()
            .name("fm-props".into())
            .spawn(move || {
                // Free space where the item lives (local drive, SFTP or SMB server).
                if single && let Some((vfs, uri)) = walkable.first() {
                    let space = vfs.space(uri).ok().flatten();
                    lock(&thread_shared).space = space;
                    let access = vfs.access(uri).ok().flatten();
                    lock(&thread_shared).access = access;
                    let principals = vfs.principals(uri).ok().flatten().map(Arc::new);
                    lock(&thread_shared).principals = principals;
                }
                for (vfs, uri) in walkable {
                    if thread_cancel.load(Ordering::Relaxed) {
                        break;
                    }
                    walk(vfs.as_ref(), &uri, single, &thread_shared, &thread_cancel);
                }
                lock(&thread_shared).done = true;
            })
            .map_err(FmError::Io)?;
    }
    s.properties = Some(Properties {
        items,
        volume: None,
        shared,
        cancel,
    });
    Ok(())
}

/// A file job touched `uris`: when the open Properties shows one of them (or something
/// inside one), read its entry, owner and access again, off the UI thread.
pub(crate) fn items_changed(s: &mut Session, uris: &[VfsUri]) {
    let Some(props) = &s.properties else {
        return;
    };
    let [item] = props.items.as_slice() else {
        return;
    };
    if !uris.iter().any(|u| item.is_same_or_descendant_of(u)) {
        return;
    }
    let Some(vfs) = s.backends.get_for(item) else {
        return;
    };
    let (shared, item) = (props.shared.clone(), item.clone());
    let _ = std::thread::Builder::new()
        .name("fm-props-access".into())
        .spawn(move || {
            // The entry too: it is what the dialog shows when the parent is not listed.
            let stat = vfs.stat(&item).ok();
            let access = vfs.access(&item).ok().flatten();
            let mut info = lock(&shared);
            if stat.is_some() {
                info.stat = stat;
            }
            info.access = access;
        });
}

fn targets(s: &Session, params: &Params) -> Result<Vec<VfsUri>, FmError> {
    match object(params)?.and_then(|m| m.get("sources")) {
        Some(v) => parse_sources(v),
        None => {
            let sel = focused_selection(s);
            Ok(if sel.is_empty() {
                focused_dir(s).into_iter().collect()
            } else {
                sel
            })
        }
    }
}

/// `file.properties` — open the Properties dialog for the selection (or the folder).
pub fn properties() -> CommandSpec {
    CommandSpec {
        id: "file.properties",
        label: "Properties",
        menu: &["File", "Properties"],
        shortcut: Some("Alt+Enter"),
        params: "sources?: [uri] (default: the selection or else the folder)",
        enabled: |s| !focused_selection(s).is_empty() || focused_dir(s).is_some(),
        run: |s, params| {
            let items = targets(s, params)?;
            if items.is_empty() {
                return Err(FmError::InvalidParams("nothing to show".to_string()));
            }
            s.properties = None;
            start(s, items)
        },
    }
}

pub fn properties_close() -> CommandSpec {
    CommandSpec {
        id: "file.properties.close",
        label: "Close Properties",
        menu: &["File", "Close Properties"],
        shortcut: None,
        params: "none",
        enabled: |s| s.properties.is_some(),
        run: |s, params| {
            object(params)?;
            s.properties = None;
            Ok(())
        },
    }
}

/// Parse `mode` as a number (`493`) or an octal string (`"755"`, `"0o755"`).
pub fn parse_mode(value: &Params) -> Result<u32, FmError> {
    let bad = || FmError::InvalidParams("mode must be 0..=7777 (octal)".to_string());
    let mode = match value {
        Params::Number(n) => n
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .ok_or_else(bad)?,
        Params::String(text) => {
            let digits = text.trim().trim_start_matches("0o");
            if digits.is_empty() || digits.len() > 6 {
                return Err(bad());
            }
            u32::from_str_radix(digits, 8).map_err(|_| bad())?
        }
        _ => return Err(bad()),
    };
    if mode > 0o7777 {
        return Err(bad());
    }
    Ok(mode)
}

/// An optional boolean parameter (`false` when absent).
fn flag(map: Option<&serde_json::Map<String, Params>>, key: &str) -> Result<bool, FmError> {
    match map.and_then(|m| m.get(key)) {
        None | Some(Params::Null) => Ok(false),
        Some(Params::Bool(b)) => Ok(*b),
        Some(_) => Err(FmError::InvalidParams(format!(
            "{key} must be true or false"
        ))),
    }
}

/// The items to change: `sources`, else the Properties items, else the selection.
fn change_targets(
    s: &Session,
    map: Option<&serde_json::Map<String, Params>>,
) -> Result<Vec<VfsUri>, FmError> {
    let sources = match map.and_then(|m| m.get("sources")) {
        Some(v) => parse_sources(v)?,
        None => match &s.properties {
            Some(p) => p.items.clone(),
            None => focused_selection(s),
        },
    };
    if sources.is_empty() {
        return Err(FmError::InvalidParams("nothing selected".to_string()));
    }
    Ok(sources)
}

/// `file.chmod` — set the permission bits of the selection (recursively when asked).
pub fn chmod() -> CommandSpec {
    CommandSpec {
        id: "file.chmod",
        label: "Set Permissions",
        menu: &["File", "Set Permissions"],
        shortcut: None,
        params: "mode: octal string or number, sources?: [uri], recursive?: bool, elevate?: bool",
        enabled: |s| s.properties.is_some() || !focused_selection(s).is_empty(),
        run: |s, params| {
            let map = object(params)?;
            let mode = parse_mode(
                map.and_then(|m| m.get("mode"))
                    .ok_or_else(|| FmError::InvalidParams("mode is required".to_string()))?,
            )?;
            let recursive = flag(map, "recursive")?;
            let elevate = flag(map, "elevate")?;
            if elevate && recursive {
                return Err(FmError::InvalidParams(
                    "permissions are not changed recursively with administrator rights".into(),
                ));
            }
            let sources = change_targets(s, map)?;
            s.submit_op(OpRequest::Chmod {
                sources,
                mode,
                recursive,
                elevate,
            })
            .map(|_| ())
        },
    }
}

/// Longest account name accepted for an owner or group.
const MAX_ACCOUNT: usize = 256;

/// An owner or group: a number (uid/gid) or an account name (Windows, `DOMAIN\name` or
/// a SID string). Digits-only strings are numbers.
pub fn parse_principal(value: &Params) -> Result<fm_vfs::Principal, FmError> {
    let bad = || FmError::InvalidParams("owner and group are a number or an account name".into());
    match value {
        Params::Number(n) => n
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .map(fm_vfs::Principal::Id)
            .ok_or_else(bad),
        Params::String(text) => {
            let text = text.trim();
            if text.is_empty()
                || text.chars().count() > MAX_ACCOUNT
                || text.chars().any(char::is_control)
            {
                return Err(bad());
            }
            if text.bytes().all(|b| b.is_ascii_digit()) {
                return text.parse().map(fm_vfs::Principal::Id).map_err(|_| bad());
            }
            Ok(fm_vfs::Principal::Account(text.to_string()))
        }
        _ => Err(bad()),
    }
}

/// `file.chown` — change the owner and/or group of the selection.
pub fn chown() -> CommandSpec {
    CommandSpec {
        id: "file.chown",
        label: "Change Owner",
        menu: &["File", "Change Owner"],
        shortcut: None,
        params: "owner?: number or account, group?: number or account (at least one), \
                 sources?: [uri], recursive?: bool, elevate?: bool",
        enabled: |s| s.properties.is_some() || !focused_selection(s).is_empty(),
        run: |s, params| {
            let map = object(params)?;
            let part = |key: &str| {
                map.and_then(|m| m.get(key))
                    .filter(|v| !v.is_null())
                    .map(parse_principal)
                    .transpose()
            };
            let change = fm_vfs::OwnerChange {
                owner: part("owner")?,
                group: part("group")?,
            };
            if change.is_empty() {
                return Err(FmError::InvalidParams("owner or group is required".into()));
            }
            let recursive = flag(map, "recursive")?;
            let elevate = flag(map, "elevate")?;
            if elevate {
                change.ids()?;
            }
            let sources = change_targets(s, map)?;
            s.submit_op(OpRequest::Chown {
                sources,
                change,
                recursive,
                elevate,
            })
            .map(|_| ())
        },
    }
}

pub fn specs() -> Vec<CommandSpec> {
    vec![properties(), properties_close(), chmod(), chown()]
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::time::{Duration, Instant};

    fn settle(s: &mut Session, until: impl Fn(&Session) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !until(s) {
            assert!(Instant::now() < deadline, "timed out");
            s.poll();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn folder_sizes_are_counted_without_following_links() {
        let tmp = tempfile::tempdir().expect("tmp");
        let root = tmp.path().join("root");
        std::fs::create_dir_all(root.join("a/b")).expect("dirs");
        std::fs::write(root.join("x.bin"), [0u8; 100]).expect("w");
        std::fs::write(root.join("a/b/y.bin"), [0u8; 23]).expect("w");
        #[cfg(unix)]
        std::os::unix::fs::symlink(tmp.path(), root.join("loop")).expect("link");
        let mut s = Session::new().expect("session");
        let uri = VfsUri::parse(root.to_str().expect("utf8")).expect("uri");
        s.dispatch("file.properties", &json!({"sources": [uri.as_str()]}))
            .expect("open");
        settle(&mut s, |s| {
            s.properties.as_ref().is_some_and(|p| p.info().done)
        });
        let info = s.properties.as_ref().expect("open").info();
        assert_eq!(info.dirs, 3, "root, a, b");
        assert_eq!(info.bytes, 123);
        assert_eq!(
            info.files,
            if cfg!(unix) { 3 } else { 2 },
            "the link counts, its target not"
        );
        assert_eq!(s.properties_entry().map(|e| e.kind), Some(EntryKind::Dir));
        let access = info.access.expect("a local folder reports access");
        assert_eq!(access.you.read, Some(true));
        assert_eq!(access.you.change, Some(true));
        s.dispatch("file.properties.close", &Params::Null)
            .expect("close");
        assert!(s.properties.is_none());
    }

    #[test]
    fn a_volume_root_shows_its_space_and_is_not_walked() {
        let tmp = tempfile::tempdir().expect("tmp");
        std::fs::write(tmp.path().join("x.bin"), [0u8; 100]).expect("w");
        let mount = VfsUri::parse(tmp.path().to_str().expect("utf8")).expect("uri");
        let mut s = Session::new().expect("session");
        s.volumes.set_local_volumes(vec![crate::devices::Volume {
            name: "Data (D:)".into(),
            mount: mount.clone(),
            filesystem: "NTFS".into(),
            total: Some(2000),
            free: Some(1200),
        }]);
        s.dispatch("file.properties", &json!({"sources": [mount.as_str()]}))
            .expect("open");
        let props = s.properties.as_ref().expect("open");
        assert_eq!(
            props.volume.as_ref().map(|v| v.name.as_str()),
            Some("Data (D:)")
        );
        let info = props.info();
        assert!(info.done, "nothing to wait for");
        assert_eq!((info.files, info.dirs), (0, 0), "not walked");
        assert_eq!(info.bytes, 800, "size is the used space");
        assert_eq!(
            info.space.map(|sp| (sp.total, sp.available)),
            Some((2000, 1200))
        );
        // Inside the volume it is a normal folder again.
        let inner = mount.join("x.bin").expect("uri");
        s.dispatch("file.properties", &json!({"sources": [inner.as_str()]}))
            .expect("open");
        assert!(s.properties.as_ref().expect("open").volume.is_none());
    }

    #[test]
    fn a_single_item_reports_the_free_space_where_it_lives() {
        let share = VfsUri::parse("smb://nas/media").expect("uri");
        let fs = fm_testkit::MemFs::new().with_scheme(fm_vfs::Scheme::Smb);
        let file = share.join("a.mkv").expect("uri");
        fs.put_file(&file, b"x").expect("file");
        let mut s = Session::new().expect("session");
        s.backends.register_at(share.authority(), Arc::new(fs));
        s.dispatch("file.properties", &json!({"sources": [file.as_str()]}))
            .expect("open");
        settle(&mut s, |s| {
            s.properties.as_ref().is_some_and(|p| p.info().done)
        });
        let space = s.properties.as_ref().expect("open").info().space;
        assert_eq!(
            space.map(|sp| (sp.total, sp.available)),
            Some((1 << 40, 1 << 39))
        );
    }

    #[test]
    fn a_folder_on_an_smb_share_is_counted() {
        let share = VfsUri::parse("smb://nas/media").expect("uri");
        let fs = fm_testkit::MemFs::new().with_scheme(fm_vfs::Scheme::Smb);
        let movies = share.join("Movies").expect("uri");
        fs.mkdirs(&movies.join("2024").expect("uri")).expect("dirs");
        let a = movies
            .join("2024")
            .and_then(|d| d.join("a.mkv"))
            .expect("uri");
        fs.put_file(&a, &[0u8; 40]).expect("file");
        fs.put_file(&movies.join("b.mkv").expect("uri"), &[0u8; 2])
            .expect("file");
        let mut s = Session::new().expect("session");
        s.backends.register_at(share.authority(), Arc::new(fs));
        s.dispatch("file.properties", &json!({"sources": [movies.as_str()]}))
            .expect("open");
        settle(&mut s, |s| {
            s.properties.as_ref().is_some_and(|p| p.info().done)
        });
        let info = s.properties.as_ref().expect("open").info();
        assert_eq!((info.dirs, info.files, info.bytes), (2, 2, 42));
        assert_eq!(info.note, None, "no \"not counted\" note");
    }

    #[cfg(unix)]
    #[test]
    fn chmod_sets_the_mode_of_the_dialog_items() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().expect("tmp");
        let file = tmp.path().join("run.sh");
        std::fs::write(&file, b"x").expect("w");
        let mut s = Session::new().expect("session");
        let uri = VfsUri::parse(file.to_str().expect("utf8")).expect("uri");
        s.dispatch("file.properties", &json!({"sources": [uri.as_str()]}))
            .expect("open");
        s.dispatch("file.chmod", &json!({"mode": "750"}))
            .expect("chmod");
        let mode = || std::fs::metadata(&file).map(|m| m.permissions().mode() & 0o7777);
        settle(&mut s, |_| mode().ok() == Some(0o750));
    }

    #[test]
    fn principals_parse_as_ids_or_names() {
        use fm_vfs::Principal;
        assert_eq!(
            parse_principal(&json!(1000)).ok(),
            Some(Principal::Id(1000))
        );
        assert_eq!(
            parse_principal(&json!(" 42 ")).ok(),
            Some(Principal::Id(42))
        );
        assert_eq!(
            parse_principal(&json!("BUILTIN\\Administrators")).ok(),
            Some(Principal::Account("BUILTIN\\Administrators".into()))
        );
        assert!(parse_principal(&json!("99999999999")).is_err());
        assert!(parse_principal(&json!(true)).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn chown_to_my_own_group_runs_as_a_job() {
        use std::os::unix::fs::MetadataExt;
        let tmp = tempfile::tempdir().expect("tmp");
        let dir = tmp.path().join("d");
        std::fs::create_dir(&dir).expect("dir");
        std::fs::write(dir.join("f"), b"x").expect("w");
        let gid = std::fs::metadata(&dir).expect("meta").gid();
        let mut s = Session::new().expect("session");
        let uri = VfsUri::parse(dir.to_str().expect("utf8")).expect("uri");
        s.dispatch(
            "file.chown",
            &json!({"group": gid, "sources": [uri.as_str()], "recursive": true}),
        )
        .expect("chown");
        settle(&mut s, |s| {
            !s.fileops.jobs().is_empty() && s.fileops.jobs().iter().all(|j| !j.state.is_running())
        });
        let job = s.fileops.jobs().first().expect("job");
        assert_eq!(
            job.state,
            crate::fileops::OpState::Finished,
            "{:?}",
            job.summary
        );
    }

    #[test]
    fn modes_parse_strictly() {
        assert_eq!(parse_mode(&json!("755")).ok(), Some(0o755));
        assert_eq!(parse_mode(&json!("0o644")).ok(), Some(0o644));
        assert_eq!(parse_mode(&json!(0o600)).ok(), Some(0o600));
        for bad in [
            json!("8"),
            json!("77777"),
            json!(-1),
            json!(0o10000),
            json!(""),
            json!(null),
        ] {
            assert!(parse_mode(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn bad_params_are_errors() {
        let mut s = Session::new().expect("session");
        for (id, p) in [
            ("file.properties", json!({"sources": 1})),
            ("file.properties", json!({"sources": []})),
            ("file.chmod", json!({})),
            ("file.chmod", json!({"mode": "999", "sources": ["/x"]})),
            ("file.chmod", json!({"mode": "644", "sources": []})),
            (
                "file.chmod",
                json!({"mode": "644", "sources": ["/x"], "recursive": "yes"}),
            ),
            (
                "file.chmod",
                json!({"mode": "644", "sources": ["/x"], "recursive": true, "elevate": true}),
            ),
            ("file.chown", json!({})),
            ("file.chown", json!({"sources": ["/x"]})),
            ("file.chown", json!({"owner": -1, "sources": ["/x"]})),
            (
                "file.chown",
                json!({"owner": 1u64 << 40, "sources": ["/x"]}),
            ),
            ("file.chown", json!({"owner": "", "sources": ["/x"]})),
            ("file.chown", json!({"owner": "a\nb", "sources": ["/x"]})),
            (
                "file.chown",
                json!({"owner": "x".repeat(300), "sources": ["/x"]}),
            ),
            ("file.chown", json!({"owner": [1], "sources": ["/x"]})),
            ("file.chown", json!({"group": 5, "sources": []})),
            (
                "file.chown",
                json!({"group": 5, "sources": ["/x"], "elevate": 1}),
            ),
            (
                "file.chown",
                json!({"owner": "alice", "sources": ["/x"], "elevate": true}),
            ),
        ] {
            assert!(s.dispatch(id, &p).is_err(), "{id} {p}");
        }
    }
}
