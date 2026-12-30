//! File properties: the dialog's fixed selection and its tabs, `file.chmod` and `file.chown`.
//!
//! What the dialog shows is read by an [`Inspection`]: totals from the shared folder scans,
//! the rest on threads of its own (never a job lane, which directory reads share). It never
//! follows symlinks and lets go of its scans when the dialog closes.

use fm_vfs::{Entry, EntryKind, FmError, VfsUri};

use crate::file_cmds::{focused_dir, focused_selection, object, parse_sources};
use crate::fileops::OpRequest;
use crate::inspection::Inspection;
pub use crate::inspection::PropsInfo;
use crate::props::DetailKind;
use crate::registry::{CommandSpec, Params};
use crate::session::Session;

/// A page of the dialog.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Tab {
    #[default]
    General,
    Storage,
    Permissions,
    Details(DetailKind),
}

impl Tab {
    const IDS: [(&'static str, Self); 8] = [
        ("general", Self::General),
        ("storage", Self::Storage),
        ("permissions", Self::Permissions),
        ("image", Self::Details(DetailKind::Image)),
        ("exif", Self::Details(DetailKind::Exif)),
        ("media", Self::Details(DetailKind::Media)),
        ("tags", Self::Details(DetailKind::Tags)),
        ("document", Self::Details(DetailKind::Document)),
    ];

    /// The name commands use.
    pub fn id(self) -> &'static str {
        Self::IDS
            .iter()
            .find(|(_, tab)| *tab == self)
            .map_or("general", |(id, _)| id)
    }

    fn parse(id: &str) -> Option<Self> {
        Self::IDS.iter().find(|(i, _)| *i == id).map(|(_, t)| *t)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Storage => "Storage",
            Self::Permissions => "Permissions",
            Self::Details(DetailKind::Image) => "Image",
            Self::Details(DetailKind::Exif) => "EXIF",
            Self::Details(DetailKind::Media) => "Media",
            Self::Details(DetailKind::Tags) => "Tags",
            Self::Details(DetailKind::Document) => "Document",
        }
    }
}

/// The open Properties dialog. Its selection is fixed: it never follows the Files pane.
#[derive(Debug)]
pub struct Properties {
    pub inspection: Inspection,
    tab: Tab,
}

impl std::ops::Deref for Properties {
    type Target = Inspection;

    fn deref(&self) -> &Inspection {
        &self.inspection
    }
}

impl Properties {
    /// The pages that apply to the selection. Those read from the file itself come last, so
    /// the others do not move when they arrive.
    pub fn tabs(&self, entry: Option<&Entry>) -> Vec<Tab> {
        let mut tabs = vec![Tab::General];
        let single = self.single().is_some();
        let folder = entry.is_some_and(|e| e.kind == EntryKind::Dir);
        if self.volume.is_none() && (!single || folder) {
            tabs.push(Tab::Storage);
        }
        if single {
            tabs.push(Tab::Permissions);
            tabs.extend(self.info().details.iter().map(|d| Tab::Details(d.kind)));
        }
        tabs
    }

    /// The page on screen: the chosen one while it applies.
    pub fn tab(&self, entry: Option<&Entry>) -> Tab {
        if self.tabs(entry).contains(&self.tab) {
            self.tab
        } else {
            Tab::General
        }
    }
}

impl Session {
    /// The single item's entry: from its parent's cached listing (fresh after a chmod), else
    /// the last `stat`. `None` once it could not be read any more.
    pub fn properties_entry(&self) -> Option<Entry> {
        self.inspected_entry(&self.properties.as_ref()?.inspection)
    }

    /// [`Self::properties_entry`] for any inspection.
    pub fn inspected_entry(&self, inspection: &Inspection) -> Option<Entry> {
        let uri = inspection.single()?;
        let info = inspection.info();
        uri.parent()
            .filter(|_| info.missing.is_none())
            .and_then(|parent| self.dirs.entries(&parent))
            .and_then(|entries| entries.iter().find(|e| e.uri == *uri).cloned())
            .or(info.stat)
    }

    /// Folder `dir` changed on disk: what is inspected in or under it is read again.
    pub(crate) fn inspected_dir_changed(&mut self, dir: &VfsUri) {
        if let Some(p) = &mut self.properties {
            p.inspection.changed(dir);
        }
        for inspection in self.contents.inspections.values_mut() {
            inspection.changed(dir);
        }
    }

    fn open_properties(&mut self) -> Result<&mut Properties, FmError> {
        self.properties
            .as_mut()
            .ok_or_else(|| FmError::InvalidParams("Properties is not open".into()))
    }
}

/// A file job touched `uris`: an inspected single item that is (or holds) one of them gets
/// its entry, owner and access read again, off the UI thread.
pub(crate) fn items_changed(s: &mut Session, uris: &[VfsUri]) {
    let props = s.properties.as_mut().map(|p| &mut p.inspection);
    for inspection in props.into_iter().chain(s.contents.inspections.values_mut()) {
        if inspection
            .single()
            .is_some_and(|item| uris.iter().any(|u| item.is_same_or_descendant_of(u)))
        {
            inspection.read_facts();
        }
    }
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
            s.properties = Some(Properties {
                inspection: s.inspect(items, true),
                tab: Tab::General,
            });
            Ok(())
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

/// `file.properties.tab` — show another page of the dialog.
pub fn properties_tab() -> CommandSpec {
    CommandSpec {
        id: "file.properties.tab",
        label: "Show Properties Tab",
        menu: &["File", "Show Properties Tab"],
        shortcut: None,
        params: "tab: general | storage | permissions | image | exif | media | tags | document",
        enabled: |s| s.properties.is_some(),
        run: |s, params| {
            let tab = object(params)?
                .and_then(|m| m.get("tab"))
                .and_then(Params::as_str)
                .and_then(Tab::parse)
                .ok_or_else(|| FmError::InvalidParams("tab: the name of a tab".into()))?;
            let entry = s.properties_entry();
            let props = s.open_properties()?;
            if !props.tabs(entry.as_ref()).contains(&tab) {
                return Err(FmError::InvalidParams(format!(
                    "this selection has no {} tab",
                    tab.label()
                )));
            }
            props.tab = tab;
            Ok(())
        },
    }
}

/// `file.properties.recursive` — count with or without what is inside subfolders.
pub fn properties_recursive() -> CommandSpec {
    CommandSpec {
        id: "file.properties.recursive",
        label: "Include Subfolders in Properties",
        menu: &["File", "Include Subfolders in Properties"],
        shortcut: None,
        params: "value?: bool (default: the other one)",
        enabled: |s| s.properties.is_some(),
        run: |s, params| {
            let value = match object(params)?.and_then(|m| m.get("value")) {
                None => None,
                Some(Params::Bool(b)) => Some(*b),
                Some(_) => {
                    return Err(FmError::InvalidParams("value must be true or false".into()));
                }
            };
            let props = s.open_properties()?;
            let value = value.unwrap_or(!props.recursive);
            props.inspection.set_recursive(value);
            Ok(())
        },
    }
}

/// `file.properties.refresh` — read and count the dialog's selection again.
pub fn properties_refresh() -> CommandSpec {
    CommandSpec {
        id: "file.properties.refresh",
        label: "Refresh Properties",
        menu: &["File", "Refresh Properties"],
        shortcut: None,
        params: "none",
        enabled: |s| s.properties.is_some(),
        run: |s, params| {
            object(params)?;
            s.open_properties()?.inspection.refresh();
            Ok(())
        },
    }
}

/// `file.properties.stop` — stop counting and keep the totals so far.
pub fn properties_stop() -> CommandSpec {
    CommandSpec {
        id: "file.properties.stop",
        label: "Stop Counting in Properties",
        menu: &["File", "Stop Counting in Properties"],
        shortcut: None,
        params: "none",
        enabled: |s| s.properties.as_ref().is_some_and(|p| !p.info().counted),
        run: |s, params| {
            object(params)?;
            if s.open_properties()?.inspection.stop() {
                Ok(())
            } else {
                Err(FmError::InvalidParams("nothing is being counted".into()))
            }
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
    vec![
        properties(),
        properties_close(),
        properties_tab(),
        properties_recursive(),
        properties_refresh(),
        properties_stop(),
        chmod(),
        chown(),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::Arc;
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
        // As in a Content pane: a link to a folder counts as a folder, without its contents.
        assert_eq!(info.dirs, if cfg!(unix) { 3 } else { 2 }, "what is inside");
        assert_eq!(info.bytes, 123);
        assert_eq!(info.files, 2, "nothing behind the link");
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
        assert!(info.counted, "nothing to wait for");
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
        assert_eq!((info.dirs, info.files, info.bytes), (1, 2, 42));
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
            // No dialog is open.
            ("file.properties.tab", json!({"tab": "general"})),
            ("file.properties.recursive", json!({})),
            ("file.properties.refresh", json!({})),
            ("file.properties.stop", json!({})),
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

    /// A session over an in-memory disk with `/a` (3 files, 2 folders, 60 bytes) and `/b`.
    fn mem_session() -> (Session, Arc<fm_testkit::MemFs>) {
        let mem = Arc::new(fm_testkit::MemFs::new());
        for dir in ["/a/big", "/a/small", "/b"] {
            mem.mkdirs_str(dir).expect("dirs");
        }
        mem.put_str("/a/big/film.mkv", &[0; 40]).expect("file");
        mem.put_str("/a/small/x.txt", &[0; 10]).expect("file");
        mem.put_str("/a/top.txt", &[0; 10]).expect("file");
        mem.put_str("/b/other.txt", b"1").expect("file");
        let mut s = Session::new().expect("session");
        s.backends.register(mem.clone());
        (s, mem)
    }

    fn open(s: &mut Session, sources: &[&str]) {
        s.dispatch("file.properties", &json!({ "sources": sources }))
            .expect("open");
        settle(s, |s| s.properties.as_ref().is_some_and(|p| p.info().done));
    }

    fn props(s: &Session) -> &Properties {
        s.properties.as_ref().expect("open")
    }

    #[test]
    fn a_folder_has_storage_and_a_text_file_only_what_applies() {
        let (mut s, _) = mem_session();
        open(&mut s, &["/a"]);
        let entry = s.properties_entry();
        assert_eq!(
            props(&s).tabs(entry.as_ref()),
            [Tab::General, Tab::Storage, Tab::Permissions]
        );
        s.dispatch("file.properties.tab", &json!({"tab": "storage"}))
            .expect("tab");
        assert_eq!(props(&s).tab(entry.as_ref()), Tab::Storage);
        open(&mut s, &["/a/top.txt"]);
        let entry = s.properties_entry();
        assert_eq!(
            props(&s).tabs(entry.as_ref()),
            [Tab::General, Tab::Permissions]
        );
        assert_eq!(props(&s).tab(entry.as_ref()), Tab::General, "opens there");
        for bad in [
            json!({"tab": "storage"}),
            json!({"tab": "exif"}),
            json!({"tab": 1}),
            json!({"tab": "nope"}),
            json!({}),
        ] {
            assert!(s.dispatch("file.properties.tab", &bad).is_err(), "{bad}");
        }
        assert_eq!(props(&s).tab(entry.as_ref()), Tab::General, "unchanged");
        open(&mut s, &["/a", "/b"]);
        assert_eq!(props(&s).tabs(None), [Tab::General, Tab::Storage]);
    }

    #[test]
    fn a_picture_offers_its_image_tab() {
        let tmp = tempfile::tempdir().expect("tmp");
        let file = tmp.path().join("p.png");
        let mut png = Vec::new();
        image::DynamicImage::new_rgb8(30, 20)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .expect("png");
        std::fs::write(&file, &png).expect("write");
        let mut s = Session::new().expect("session");
        open(&mut s, &[file.to_str().expect("utf8")]);
        let info = props(&s).info();
        let image = info.details.first().expect("details");
        assert_eq!(image.kind, DetailKind::Image);
        assert!(
            image
                .rows
                .contains(&("Dimensions".into(), "30 × 20".into())),
            "{:?}",
            image.rows
        );
        s.dispatch("file.properties.tab", &json!({"tab": "image"}))
            .expect("tab");
        assert!(
            s.dispatch("file.properties.tab", &json!({"tab": "tags"}))
                .is_err()
        );
    }

    #[test]
    fn include_subfolders_counts_the_other_scope_and_bad_values_change_nothing() {
        let (mut s, _) = mem_session();
        open(&mut s, &["/a"]);
        let info = props(&s).info();
        assert_eq!((info.files, info.dirs, info.bytes), (3, 2, 60));
        assert!(
            s.dispatch("file.properties.recursive", &json!({"value": 1}))
                .is_err()
        );
        assert!(props(&s).recursive);
        s.dispatch("file.properties.recursive", &json!({"value": false}))
            .expect("off");
        settle(&mut s, |s| props(s).info().done);
        let info = props(&s).info();
        assert_eq!((info.files, info.dirs, info.bytes), (1, 2, 10));
        assert!(
            s.dispatch("file.properties.stop", &json!({})).is_err(),
            "nothing runs"
        );
    }

    #[test]
    fn the_dialog_keeps_its_selection_and_says_when_it_is_gone() {
        use fm_vfs::Vfs;
        let (mut s, mem) = mem_session();
        open(&mut s, &["/a/top.txt"]);
        let item = VfsUri::parse("/a/top.txt").expect("uri");
        let pane = s.layout.focused();
        s.layout
            .state_mut(pane)
            .expect("pane")
            .navigate(VfsUri::parse("/b").expect("uri"));
        s.poll();
        assert_eq!(props(&s).items, std::slice::from_ref(&item));
        mem.remove(&item).expect("remove");
        s.dir_changed(&VfsUri::parse("/a").expect("uri"));
        settle(&mut s, |s| props(s).info().missing.is_some());
        assert_eq!(props(&s).items, [item], "no other target");
        // Without `sources` a change goes to the dialog's item, not to the pane's selection.
        s.dispatch("file.chmod", &json!({"mode": "600"}))
            .expect("submitted");
        settle(&mut s, |s| {
            !s.fileops.jobs().is_empty() && s.fileops.jobs().iter().all(|j| !j.state.is_running())
        });
        let job = s.fileops.jobs().first().expect("job");
        assert_eq!(
            job.summary.as_ref().map(|r| r.failed_count),
            Some(1),
            "the vanished item is named, nothing else changed"
        );
    }

    #[test]
    fn properties_and_a_content_pane_show_the_same_totals() {
        let (mut s, _) = mem_session();
        s.prefs.recursive_content = true;
        s.dispatch("view.content.toggle", &Params::Null)
            .expect("content");
        let files = s.layout.latest_files_pane().expect("files");
        let folder = VfsUri::parse("/a").expect("uri");
        s.layout.state_mut(files).expect("pane").navigate(folder);
        s.layout.state_mut(files).expect("pane").listing.on_current = true;
        s.dispatch("file.properties", &json!({"sources": ["/a"]}))
            .expect("open");
        settle(&mut s, |s| {
            props(s).info().done
                && s.contents.slots.values().any(|slot| {
                    matches!(slot.body(), crate::content_cmds::Body::Static(c)
                        if matches!(c.as_ref(), fm_content::Content::Dir(d) if d.bytes == 60))
                })
        });
        assert_eq!(props(&s).info().bytes, 60);
        assert_eq!(s.contents.summaries.scans_open(), 0);
    }
}
