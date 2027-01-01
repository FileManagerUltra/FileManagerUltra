//! [`SftpFs`]: the blocking [`Vfs`] over one live SFTP connection.

use std::io::{self, Read, SeekFrom, Write};
use std::sync::Arc;
use std::time::{Duration, Instant, UNIX_EPOCH};

use fm_vfs::redact::redact;
use fm_vfs::{
    AttrCaps, AttrFailKind, AttrGroup, AttrReport, AttrSet, Attrs, Authority, Entry, EntryKind,
    FmError, MAX_COMPONENT_BYTES, MAX_DIR_ENTRIES, Scheme, SpaceInfo, Vfs, VfsUri, WriteOpts,
};
use russh::client;
use russh_sftp::client::error::Error as SftpError;
use russh_sftp::client::fs::File as RemoteFile;
use russh_sftp::client::{RawSftpSession, SftpSession};
use russh_sftp::protocol::{FileAttributes, OpenFlags, StatusCode};
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};

use crate::access::{Me, Owned};
use crate::connect::Handler;
use crate::rt::{block_on_timeout, transport_error};
use crate::trace::Trace;

/// Reads and writes move in chunks this size; a reported file size is never trusted
/// for an allocation.
const CHUNK: usize = 32 * 1024;
/// Symlinks resolved (target + dir-ness) per listing; the rest show without a target.
const MAX_LINK_LOOKUPS: usize = 512;

struct Inner {
    handle: client::Handle<Handler>,
    sftp: SftpSession,
    /// A second channel used only for listings, so entry counts can be capped as the
    /// packets arrive instead of after the library has buffered everything.
    dir: RawSftpSession,
    authority: Authority,
    home: String,
    max_entries: usize,
    trace: Trace,
    protection: Arc<std::sync::Mutex<Option<crate::connect::Protection>>>,
    /// Owner and group names seen in listings (long names), for the owner pickers when the
    /// server's account files cannot be read. Capped per kind.
    seen: std::sync::Mutex<Seen>,
    /// Who we are on the server, once that is known.
    me: std::sync::OnceLock<Me>,
}

/// uid/gid → name, as listings showed them.
#[derive(Default)]
struct Seen {
    users: std::collections::BTreeMap<u32, Arc<str>>,
    groups: std::collections::BTreeMap<u32, Arc<str>>,
}

impl Seen {
    fn remember(&mut self, entries: &[Entry]) {
        for e in entries {
            for (id, name, map) in [
                (e.meta.uid, &e.meta.owner, &mut self.users),
                (e.meta.gid, &e.meta.group, &mut self.groups),
            ] {
                if let (Some(id), Some(name)) = (id, name)
                    && (map.len() < fm_vfs::MAX_PRINCIPALS || map.contains_key(&id))
                {
                    map.insert(id, name.clone());
                }
            }
        }
    }
}

/// Largest account file (`/etc/passwd`, `/etc/group`) read from a server.
const MAX_ACCOUNT_FILE: u64 = 4 * 1024 * 1024;

/// One connection to one server. Cheap to clone; all clones share the session.
#[derive(Clone)]
pub struct SftpFs {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for SftpFs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SftpFs")
            .field("authority", &self.inner.authority.to_string())
            .finish()
    }
}

impl SftpFs {
    pub(crate) fn from_parts(
        handle: client::Handle<Handler>,
        sftp: SftpSession,
        dir: RawSftpSession,
        authority: Authority,
        home: String,
        trace: Trace,
        protection: Arc<std::sync::Mutex<Option<crate::connect::Protection>>>,
    ) -> Self {
        Self {
            inner: Arc::new(Inner {
                handle,
                sftp,
                dir,
                authority,
                home,
                trace,
                protection,
                max_entries: MAX_DIR_ENTRIES,
                seen: std::sync::Mutex::new(Seen::default()),
                me: std::sync::OnceLock::new(),
            }),
        }
    }

    /// Test hook: fail listings past `max` entries instead of the production cap.
    #[must_use]
    pub fn with_max_entries(self, max: usize) -> Self {
        match Arc::try_unwrap(self.inner) {
            Ok(mut inner) => {
                inner.max_entries = max;
                Self {
                    inner: Arc::new(inner),
                }
            }
            Err(shared) => Self { inner: shared },
        }
    }

    pub fn authority(&self) -> &Authority {
        &self.inner.authority
    }

    /// The directory the connection opened in (absolute).
    pub fn start_uri(&self) -> Result<VfsUri, FmError> {
        self.uri_for(&self.inner.home)
    }

    /// How the connection is protected right now (a rekey can change it).
    pub fn protection(&self) -> crate::connect::Protection {
        self.inner
            .protection
            .lock()
            .ok()
            .and_then(|p| p.clone())
            .unwrap_or_default()
    }

    /// `false` once the link has dropped.
    pub fn is_alive(&self) -> bool {
        !self.inner.handle.is_closed()
    }

    /// Close the session. Safe to call more than once.
    pub fn disconnect(&self) {
        let inner = self.inner.clone();
        let _ = block_on_timeout(async move {
            let _ = inner.sftp.close().await;
            let _ = inner
                .handle
                .disconnect(russh::Disconnect::ByApplication, "", "en")
                .await;
        });
    }

    /// Run one request and report it as `op path → result (ms)` when a trace is attached.
    fn traced<T>(
        &self,
        op: &str,
        uri: &VfsUri,
        summary: impl FnOnce(&T) -> String,
        run: impl FnOnce() -> Result<T, FmError>,
    ) -> Result<T, FmError> {
        let trace = &self.inner.trace;
        if !trace.is_on() {
            return run();
        }
        let started = Instant::now();
        let result = run();
        trace.emit(|| {
            let outcome = match &result {
                Ok(v) => summary(v),
                Err(e) => format!("error: {e}"),
            };
            format!(
                "{op} {} → {outcome} ({} ms)",
                uri.path_str(),
                started.elapsed().as_millis()
            )
        });
        result
    }

    fn uri_for(&self, path: &str) -> Result<VfsUri, FmError> {
        VfsUri::parse(&format!("sftp://{}{}", self.inner.authority, path))
    }

    fn path<'a>(&self, uri: &'a VfsUri) -> Result<&'a str, FmError> {
        if uri.scheme() != Scheme::Sftp || *uri.authority() != self.inner.authority {
            return Err(FmError::backend(
                "sftp",
                format!(
                    "this connection serves {}, not {}",
                    self.inner.authority,
                    uri.authority()
                ),
            ));
        }
        Ok(uri.path_str())
    }

    fn entry(
        &self,
        uri: VfsUri,
        name: String,
        attrs: &FileAttributes,
        link: Option<(String, bool)>,
    ) -> Entry {
        let kind = if attrs.is_dir() {
            EntryKind::Dir
        } else if attrs.is_symlink() {
            EntryKind::Symlink {
                target: link.as_ref().map(|l| l.0.clone()).unwrap_or_default(),
            }
        } else if attrs.is_regular() {
            EntryKind::File
        } else if attrs.permissions.is_none() && !attrs.is_symlink() {
            // A server that reports no mode at all: treat as a plain file.
            EntryKind::File
        } else {
            EntryKind::Other
        };
        let is_file = matches!(kind, EntryKind::File);
        Entry {
            uri,
            name,
            size: if is_file { attrs.size } else { None },
            modified: attrs
                .mtime
                .map(|s| UNIX_EPOCH + Duration::from_secs(u64::from(s))),
            permissions: attrs.permissions.map(|m| m & 0o7777),
            hidden: false,
            link_to_dir: matches!(kind, EntryKind::Symlink { .. })
                && link.as_ref().is_some_and(|l| l.1),
            kind,
            label: None,
            meta: fm_vfs::EntryMeta {
                accessed: attrs
                    .atime
                    .map(|s| UNIX_EPOCH + Duration::from_secs(u64::from(s))),
                uid: attrs.uid,
                gid: attrs.gid,
                owner: attrs.user.as_deref().and_then(fm_vfs::EntryMeta::principal),
                group: attrs
                    .group
                    .as_deref()
                    .and_then(fm_vfs::EntryMeta::principal),
                ..Default::default()
            },
        }
    }
}

/// Attributes SFTP v3 can carry: whole-second times, mode, uid/gid.
const SFTP_ATTRS: AttrSet = AttrSet::of(&[
    AttrGroup::Mtime,
    AttrGroup::Atime,
    AttrGroup::Mode,
    AttrGroup::Owner,
]);

/// Owner and group from an `ls -l` style long name (`-rw-r--r-- 1 alice staff 42 …`), the
/// only place SFTP v3 servers name them. Anything that does not look like that yields nothing.
fn longname_principals(longname: &str) -> (Option<Arc<str>>, Option<Arc<str>>) {
    let mut cut = longname.len().min(512);
    while !longname.is_char_boundary(cut) {
        cut -= 1;
    }
    let head = longname.get(..cut).unwrap_or("");
    let mut fields = head.split_whitespace();
    let (Some(mode), Some(_links), Some(owner), Some(group)) =
        (fields.next(), fields.next(), fields.next(), fields.next())
    else {
        return (None, None);
    };
    let looks_like_mode =
        mode.chars().count() >= 10 && mode.starts_with(['-', 'd', 'l', 'c', 'b', 'p', 's']);
    if !looks_like_mode {
        return (None, None);
    }
    (
        fm_vfs::EntryMeta::principal(owner),
        fm_vfs::EntryMeta::principal(group),
    )
}

fn attrs_from(a: &FileAttributes) -> Attrs {
    let secs = |s: u32| UNIX_EPOCH + Duration::from_secs(u64::from(s));
    Attrs {
        mtime: a.mtime.map(secs),
        atime: a.atime.map(secs),
        mode: if a.is_symlink() {
            None
        } else {
            a.permissions.map(|m| m & 0o7777)
        },
        uid: a.uid,
        gid: a.gid,
        owner: a.user.as_deref().and_then(Attrs::bounded_name),
        group: a.group.as_deref().and_then(Attrs::bounded_name),
        ..Attrs::default()
    }
}

/// A refusal worth reporting per attribute, or `None` when the transport is dead.
fn attr_failure(e: &SftpError) -> Option<AttrFailKind> {
    match e {
        SftpError::Status(s) => Some(match s.status_code {
            StatusCode::PermissionDenied => AttrFailKind::PermissionDenied,
            StatusCode::OpUnsupported => AttrFailKind::Unsupported,
            StatusCode::NoConnection | StatusCode::ConnectionLost => return None,
            _ => AttrFailKind::Other(redact(&s.error_message)),
        }),
        SftpError::Timeout | SftpError::IO(_) => None,
        other => Some(AttrFailKind::Other(redact(&other.to_string()))),
    }
}

fn io_to_fm(e: io::Error, path: &str) -> FmError {
    use io::ErrorKind as K;
    match e.kind() {
        K::NotFound => FmError::NotFound(path.to_string()),
        K::PermissionDenied => FmError::PermissionDenied(path.to_string()),
        K::AlreadyExists => FmError::AlreadyExists(path.to_string()),
        K::ConnectionAborted
        | K::BrokenPipe
        | K::UnexpectedEof
        | K::TimedOut
        | K::ConnectionReset => transport_error("the connection to the server was lost"),
        _ => FmError::backend("sftp", format!("{path}: {e}")),
    }
}

/// Map a client error to `FmError`; transport failures become `Io(ConnectionAborted)`.
fn map_err(e: SftpError, path: &str) -> FmError {
    match e {
        SftpError::Status(s) => match s.status_code {
            StatusCode::NoSuchFile => FmError::NotFound(path.to_string()),
            StatusCode::PermissionDenied => FmError::PermissionDenied(path.to_string()),
            StatusCode::NoConnection | StatusCode::ConnectionLost => {
                transport_error("the connection to the server was lost")
            }
            StatusCode::OpUnsupported => {
                FmError::Unsupported("the server does not support this operation")
            }
            _ => FmError::backend("sftp", format!("{path}: {}", s.error_message)),
        },
        SftpError::Timeout => transport_error("the server stopped responding (timeout)"),
        SftpError::IO(_) => transport_error("the connection to the server was lost"),
        SftpError::UnexpectedBehavior(m) if is_closed_msg(&m) => {
            transport_error("the connection to the server was lost")
        }
        other => FmError::backend("sftp", format!("{path}: {other}")),
    }
}

fn is_closed_msg(m: &str) -> bool {
    m.contains("session closed") || m.contains("SendError") || m.contains("RecvError")
}

/// Errors surfaced by `AsyncRead`/`AsyncWrite` on a remote file: keep the kind, but
/// recognise the client library's "link is gone" messages as a lost connection.
fn lift_io(e: io::Error) -> io::Error {
    if is_closed_msg(&e.to_string()) {
        io::Error::new(
            io::ErrorKind::ConnectionAborted,
            "the connection to the server was lost",
        )
    } else {
        e
    }
}

fn valid_name(name: &str) -> bool {
    !(name.is_empty()
        || name == "."
        || name == ".."
        || name.contains('/')
        || name.contains('\\')
        || name.chars().any(|c| c.is_control())
        || name.len() > MAX_COMPONENT_BYTES)
}

fn fm_to_io(e: FmError) -> io::Error {
    match e {
        FmError::Io(e) => e,
        other => io::Error::other(other.to_string()),
    }
}

impl SftpFs {
    fn read_dir_raw(&self, uri: &VfsUri) -> Result<Vec<Entry>, FmError> {
        let path = self.path(uri)?;
        let inner = self.inner.clone();
        let this = self.clone();
        let dir = uri.clone();
        let p = path.to_string();
        block_on_timeout(async move {
            let handle = inner
                .dir
                .opendir(p.clone())
                .await
                .map_err(|e| map_err(e, &p))?
                .handle;
            let mut out = Vec::new();
            let mut link_lookups = 0usize;
            let result: Result<(), FmError> = async {
                loop {
                    let batch = match inner.dir.readdir(handle.clone()).await {
                        Ok(b) => b,
                        Err(SftpError::Status(s)) if s.status_code == StatusCode::Eof => break,
                        Err(e) => return Err(map_err(e, &p)),
                    };
                    for file in batch.files {
                        if !valid_name(&file.filename) {
                            continue;
                        }
                        let Ok(child) = dir.join(&file.filename) else {
                            continue;
                        };
                        let link = if file.attrs.is_symlink() && link_lookups < MAX_LINK_LOOKUPS {
                            link_lookups += 1;
                            Some(resolve_link(&inner.sftp, child.path_str()).await)
                        } else {
                            None
                        };
                        let mut entry = this.entry(child, file.filename, &file.attrs, link);
                        if entry.meta.owner.is_none() {
                            let (owner, group) = longname_principals(&file.longname);
                            entry.meta.owner = owner;
                            entry.meta.group = entry.meta.group.take().or(group);
                        }
                        out.push(entry);
                        if out.len() > inner.max_entries {
                            return Err(FmError::backend(
                                "sftp",
                                format!("directory too large (> {} entries)", inner.max_entries),
                            ));
                        }
                    }
                }
                Ok(())
            }
            .await;
            let _ = inner.dir.close(handle).await;
            result?;
            if let Ok(mut seen) = inner.seen.lock() {
                seen.remember(&out);
            }
            Ok(out)
        })?
    }

    /// A small text file from the server (capped), or `None` when it cannot be read.
    fn read_text(&self, path: &str) -> Option<String> {
        let mut text = String::new();
        let reader = self.open_read(&self.uri_for(path).ok()?).ok()?;
        reader
            .take(MAX_ACCOUNT_FILE)
            .read_to_string(&mut text)
            .ok()?;
        Some(text)
    }

    /// Mode, owner and group of what `path` leads to.
    fn owned(&self, path: &str) -> Result<(Owned, bool), FmError> {
        let inner = self.inner.clone();
        let path = path.to_string();
        block_on_timeout(async move {
            let found = inner.sftp.metadata(path.clone()).await;
            let a = found.map_err(|e| map_err(e, &path))?;
            let owned = Owned {
                mode: a.permissions.map(|m| m & 0o7777),
                uid: a.uid,
                gid: a.gid,
            };
            Ok((owned, a.is_dir()))
        })?
    }

    /// Who we are on the server: from its account files, else from the folder it puts us in
    /// after signing in (which need not be the folder the connection was opened in).
    fn me(&self) -> Me {
        if let Some(me) = self.inner.me.get() {
            return me.clone();
        }
        let name = self.inner.authority.user.clone().unwrap_or_default();
        let from_files = || {
            let passwd = self.read_text("/etc/passwd")?;
            Me::from_files(&name, &passwd, self.read_text("/etc/group").as_deref())
        };
        let me = from_files().or_else(|| {
            let inner = self.inner.clone();
            let folder = block_on_timeout(async move { inner.sftp.canonicalize(".").await });
            let (folder, _) = self.owned(&folder.ok()?.ok()?).ok()?;
            Some(Me::from_login_folder(&name, folder))
        });
        let me = me.unwrap_or_default();
        // Asked again when it failed, for example on a link that just dropped.
        if me.uid.is_some() {
            let _ = self.inner.me.set(me.clone());
        }
        me
    }

    fn access_raw(&self, uri: &VfsUri) -> Result<fm_vfs::AccessInfo, FmError> {
        let (item, is_dir) = self.owned(self.path(uri)?)?;
        let folder = uri.parent().and_then(|p| {
            let (folder, _) = self.owned(self.path(&p).ok()?).ok()?;
            Some(folder)
        });
        Ok(fm_vfs::AccessInfo {
            you: self.me().access(item, is_dir, folder),
            ..Default::default()
        })
    }

    fn stat_raw(&self, uri: &VfsUri) -> Result<Entry, FmError> {
        let path = self.path(uri)?.to_string();
        let inner = self.inner.clone();
        let this = self.clone();
        let uri = uri.clone();
        block_on_timeout(async move {
            let attrs = inner
                .sftp
                .symlink_metadata(path.clone())
                .await
                .map_err(|e| map_err(e, &path))?;
            let link = if attrs.is_symlink() {
                Some(resolve_link(&inner.sftp, &path).await)
            } else {
                None
            };
            let name = uri
                .file_name()
                .map(str::to_string)
                .unwrap_or_else(|| path.clone());
            Ok(this.entry(uri, name, &attrs, link))
        })?
    }

    fn open_read_at_raw(&self, uri: &VfsUri, offset: u64) -> Result<Box<dyn Read + Send>, FmError> {
        let path = self.path(uri)?.to_string();
        let inner = self.inner.clone();
        let file = block_on_timeout(async move {
            let mut f = inner
                .sftp
                .open(path.clone())
                .await
                .map_err(|e| map_err(e, &path))?;
            if offset > 0 {
                f.seek(SeekFrom::Start(offset))
                    .await
                    .map_err(|e| io_to_fm(e, &path))?;
            }
            Ok::<_, FmError>(f)
        })??;
        Ok(Box::new(RemoteReader {
            file,
            meter: Meter::new(self.inner.trace.clone(), uri.path_str(), "read"),
        }))
    }

    fn open_write_raw(
        &self,
        uri: &VfsUri,
        opts: WriteOpts,
    ) -> Result<Box<dyn Write + Send>, FmError> {
        let path = self.path(uri)?.to_string();
        let mut flags = OpenFlags::WRITE;
        if opts.create {
            flags |= OpenFlags::CREATE;
        }
        if opts.truncate && !opts.append {
            flags |= OpenFlags::TRUNCATE;
        }
        if opts.append {
            flags |= OpenFlags::APPEND;
        }
        let inner = self.inner.clone();
        let file = block_on_timeout(async move {
            inner
                .sftp
                .open_with_flags(path.clone(), flags)
                .await
                .map_err(|e| map_err(e, &path))
        })??;
        Ok(Box::new(RemoteWriter {
            file: Some(file),
            meter: Meter::new(self.inner.trace.clone(), uri.path_str(), "written"),
        }))
    }

    fn create_dir_raw(&self, uri: &VfsUri) -> Result<(), FmError> {
        let path = self.path(uri)?.to_string();
        let inner = self.inner.clone();
        block_on_timeout(async move {
            match inner.sftp.create_dir(path.clone()).await {
                Ok(()) => Ok(()),
                Err(e) => {
                    // Servers answer "Failure" for an existing directory.
                    if inner.sftp.try_exists(path.clone()).await.unwrap_or(false) {
                        Err(FmError::AlreadyExists(path))
                    } else {
                        Err(map_err(e, &path))
                    }
                }
            }
        })?
    }

    fn remove_raw(&self, uri: &VfsUri) -> Result<(), FmError> {
        let path = self.path(uri)?.to_string();
        let inner = self.inner.clone();
        block_on_timeout(async move {
            let attrs = inner
                .sftp
                .symlink_metadata(path.clone())
                .await
                .map_err(|e| map_err(e, &path))?;
            if attrs.is_dir() {
                inner.sftp.remove_dir(path.clone()).await.map_err(|e| {
                    let err = map_err(e, &path);
                    match err {
                        FmError::Backend { .. } => FmError::NotEmpty(path.clone()),
                        other => other,
                    }
                })
            } else {
                inner
                    .sftp
                    .remove_file(path.clone())
                    .await
                    .map_err(|e| map_err(e, &path))
            }
        })?
    }

    fn create_symlink_raw(&self, target: &str, link: &VfsUri) -> Result<(), FmError> {
        let path = self.path(link)?.to_string();
        let target = target.to_string();
        let inner = self.inner.clone();
        block_on_timeout(async move {
            // russh-sftp's argument order matches OpenSSH's (reversed) SYMLINK packet.
            inner
                .sftp
                .symlink(path.clone(), target)
                .await
                .map_err(|e| map_err(e, &path))
        })?
    }

    fn set_permissions_raw(&self, uri: &VfsUri, mode: u32) -> Result<(), FmError> {
        let path = self.path(uri)?.to_string();
        let inner = self.inner.clone();
        block_on_timeout(async move {
            let attrs = FileAttributes {
                permissions: Some(mode & 0o7777),
                ..FileAttributes::empty()
            };
            inner
                .sftp
                .set_metadata(path.clone(), attrs)
                .await
                .map_err(|e| map_err(e, &path))
        })?
    }

    /// SETSTAT with uid and gid (the protocol sets both together: the one not asked for
    /// keeps its current value). It follows symlinks, so a link is refused instead.
    fn set_owner_raw(
        &self,
        uri: &VfsUri,
        uid: Option<u32>,
        gid: Option<u32>,
    ) -> Result<(), FmError> {
        let path = self.path(uri)?.to_string();
        let inner = self.inner.clone();
        block_on_timeout(async move {
            let current = inner
                .sftp
                .symlink_metadata(path.clone())
                .await
                .map_err(|e| map_err(e, &path))?;
            if current.is_symlink() {
                return Err(FmError::Unsupported(
                    "the owner of a symbolic link cannot be changed over SFTP",
                ));
            }
            let attrs = FileAttributes {
                uid: uid.or(current.uid),
                gid: gid.or(current.gid),
                ..FileAttributes::empty()
            };
            inner
                .sftp
                .set_metadata(path.clone(), attrs)
                .await
                .map_err(|e| map_err(e, &path))
        })?
    }

    fn stat_full_raw(&self, uri: &VfsUri) -> Result<Attrs, FmError> {
        let path = self.path(uri)?.to_string();
        let inner = self.inner.clone();
        block_on_timeout(async move {
            let a = inner
                .sftp
                .symlink_metadata(path.clone())
                .await
                .map_err(|e| map_err(e, &path))?;
            Ok(attrs_from(&a))
        })?
    }

    fn set_attrs_raw(
        &self,
        uri: &VfsUri,
        attrs: &Attrs,
        which: AttrSet,
    ) -> Result<AttrReport, FmError> {
        let path = self.path(uri)?.to_string();
        let inner = self.inner.clone();
        let attrs = attrs.clone();
        block_on_timeout(async move {
            let current = inner
                .sftp
                .symlink_metadata(path.clone())
                .await
                .map_err(|e| map_err(e, &path))?;
            let mut report = AttrReport::default();
            let wanted = which.intersect(attrs.present());
            let is_link = current.is_symlink();
            for g in wanted.iter() {
                // SETSTAT follows symlinks, so a link's own attributes are never written.
                if !SFTP_ATTRS.contains(g) || is_link {
                    report.fail(g, AttrFailKind::Unsupported);
                }
            }
            if is_link {
                return Ok(report);
            }
            let secs = |t: std::time::SystemTime| {
                t.duration_since(UNIX_EPOCH)
                    .ok()
                    .and_then(|d| u32::try_from(d.as_secs()).ok())
            };
            // One request per group so a refusal of one does not cost the others.
            let mut requests: Vec<(Vec<AttrGroup>, FileAttributes)> = Vec::new();
            if wanted.contains(AttrGroup::Owner) {
                requests.push((
                    vec![AttrGroup::Owner],
                    FileAttributes {
                        uid: attrs.uid,
                        gid: attrs.gid,
                        ..FileAttributes::empty()
                    },
                ));
            }
            if wanted.contains(AttrGroup::Mode) {
                requests.push((
                    vec![AttrGroup::Mode],
                    FileAttributes {
                        permissions: attrs.mode.map(|m| m & 0o7777),
                        ..FileAttributes::empty()
                    },
                ));
            }
            let groups: Vec<AttrGroup> = [AttrGroup::Mtime, AttrGroup::Atime]
                .into_iter()
                .filter(|g| wanted.contains(*g))
                .collect();
            if !groups.is_empty() {
                // The protocol sets both times together: keep the other one as it is.
                let mtime = attrs
                    .mtime
                    .filter(|_| wanted.contains(AttrGroup::Mtime))
                    .and_then(secs)
                    .or(current.mtime);
                let atime = attrs
                    .atime
                    .filter(|_| wanted.contains(AttrGroup::Atime))
                    .and_then(secs)
                    .or(current.atime)
                    .or(mtime);
                requests.push((
                    groups,
                    FileAttributes {
                        atime,
                        mtime,
                        ..FileAttributes::empty()
                    },
                ));
            }
            for (groups, req) in requests {
                let res = inner.sftp.set_metadata(path.clone(), req).await;
                for g in groups {
                    match &res {
                        Ok(_) => report.ok(g),
                        Err(e) => match attr_failure(e) {
                            Some(kind) => report.fail(g, kind),
                            None => {
                                return Err(transport_error(
                                    "the connection to the server was lost",
                                ));
                            }
                        },
                    }
                }
            }
            Ok(report)
        })?
    }

    fn rename_raw(&self, from: &VfsUri, to: &VfsUri) -> Result<(), FmError> {
        let a = self.path(from)?.to_string();
        let b = self.path(to)?.to_string();
        let inner = self.inner.clone();
        block_on_timeout(async move {
            if inner.sftp.try_exists(b.clone()).await.unwrap_or(false) {
                return Err(FmError::AlreadyExists(b));
            }
            inner
                .sftp
                .rename(a.clone(), b)
                .await
                .map_err(|e| map_err(e, &a))
        })?
    }

    fn space_raw(&self, uri: &VfsUri) -> Result<Option<SpaceInfo>, FmError> {
        let path = self.path(uri)?.to_string();
        let inner = self.inner.clone();
        block_on_timeout(async move {
            match inner.sftp.fs_info(path.clone()).await {
                Ok(Some(s)) => {
                    let unit = s.fragment_size.max(1);
                    Ok(Some(SpaceInfo {
                        total: s.blocks.saturating_mul(unit),
                        available: s.blocks_avail.saturating_mul(unit),
                    }))
                }
                Ok(None) => Ok(None),
                Err(SftpError::Status(s)) if s.status_code == StatusCode::OpUnsupported => Ok(None),
                Err(e) => Err(map_err(e, &path)),
            }
        })?
    }
}

impl Vfs for SftpFs {
    fn scheme(&self) -> Scheme {
        Scheme::Sftp
    }

    fn read_dir(&self, uri: &VfsUri) -> Result<Vec<Entry>, FmError> {
        self.traced(
            "SSH_FXP_OPENDIR + READDIR",
            uri,
            |r: &Vec<Entry>| format!("{} entries", r.len()),
            || self.read_dir_raw(uri),
        )
    }

    fn stat(&self, uri: &VfsUri) -> Result<Entry, FmError> {
        self.traced(
            "SSH_FXP_LSTAT",
            uri,
            |e: &Entry| format!("{:?}, {} bytes", e.kind, e.size.unwrap_or_default()),
            || self.stat_raw(uri),
        )
    }

    fn open_read(&self, uri: &VfsUri) -> Result<Box<dyn Read + Send>, FmError> {
        self.open_read_at(uri, 0)
    }

    fn open_read_at(&self, uri: &VfsUri, offset: u64) -> Result<Box<dyn Read + Send>, FmError> {
        let op = if offset > 0 {
            format!("SSH_FXP_OPEN read, SSH_FXP_READ from byte {offset}")
        } else {
            "SSH_FXP_OPEN read".to_string()
        };
        self.traced(
            &op,
            uri,
            |_| "handle opened".into(),
            || self.open_read_at_raw(uri, offset),
        )
    }

    fn open_write(&self, uri: &VfsUri, opts: WriteOpts) -> Result<Box<dyn Write + Send>, FmError> {
        let op = format!(
            "SSH_FXP_OPEN write{}{}{}",
            if opts.create { ", create" } else { "" },
            if opts.truncate && !opts.append {
                ", truncate"
            } else {
                ""
            },
            if opts.append { ", append" } else { "" },
        );
        self.traced(
            &op,
            uri,
            |_| "handle opened".into(),
            || self.open_write_raw(uri, opts),
        )
    }

    fn create_dir(&self, uri: &VfsUri) -> Result<(), FmError> {
        self.traced(
            "SSH_FXP_MKDIR",
            uri,
            |()| "ok".into(),
            || self.create_dir_raw(uri),
        )
    }

    fn remove(&self, uri: &VfsUri) -> Result<(), FmError> {
        self.traced(
            "SSH_FXP_LSTAT + REMOVE/RMDIR",
            uri,
            |()| "ok".into(),
            || self.remove_raw(uri),
        )
    }

    fn create_symlink(&self, target: &str, link: &VfsUri) -> Result<(), FmError> {
        let op = format!("SSH_FXP_SYMLINK (target {target})");
        self.traced(
            &op,
            link,
            |()| "ok".into(),
            || self.create_symlink_raw(target, link),
        )
    }

    /// What the signed-in user may do, worked out from the permissions (see `access.rs`).
    fn access(&self, uri: &VfsUri) -> Result<Option<fm_vfs::AccessInfo>, FmError> {
        self.traced(
            "SSH_FXP_STAT (access)",
            uri,
            |_| "ok".into(),
            || self.access_raw(uri).map(Some),
        )
    }

    /// Users and groups for the owner pickers: the server's `/etc/passwd` and `/etc/group`
    /// when it lets us read them, plus every name a listing showed (chrooted servers).
    /// Whether a change is allowed stays the server's decision.
    fn principals(&self, _uri: &VfsUri) -> Result<Option<fm_vfs::Principals>, FmError> {
        let mut p = fm_vfs::Principals::default();
        if let Some(text) = self.read_text("/etc/passwd") {
            p.push_users_db(&text);
        }
        if let Some(text) = self.read_text("/etc/group") {
            p.push_groups_db(&text);
        }
        if let Ok(seen) = self.inner.seen.lock() {
            for (id, name) in &seen.users {
                p.push_user(*id, name);
            }
            for (id, name) in &seen.groups {
                p.push_group(*id, name);
            }
        }
        let me = self.me();
        p.me = me.uid;
        p.my_groups = me.groups;
        p.admin = p.me == Some(0);
        p.finish();
        p.me_name = p.me.and_then(|me| p.user_name(me)).map(str::to_string);
        if p.users.is_empty() && p.groups.is_empty() {
            return Ok(None);
        }
        Ok(Some(p))
    }

    fn set_owner(&self, uri: &VfsUri, change: &fm_vfs::OwnerChange) -> Result<(), FmError> {
        let (uid, gid) = change.ids()?;
        if uid.is_none() && gid.is_none() {
            return Err(FmError::InvalidParams("nothing to change".into()));
        }
        let op = format!("SSH_FXP_SETSTAT uid {uid:?} gid {gid:?}");
        self.traced(
            &op,
            uri,
            |()| "ok".into(),
            || self.set_owner_raw(uri, uid, gid),
        )
    }

    fn set_permissions(&self, uri: &VfsUri, mode: u32) -> Result<(), FmError> {
        let op = format!("SSH_FXP_SETSTAT mode {:04o}", mode & 0o7777);
        self.traced(
            &op,
            uri,
            |()| "ok".into(),
            || self.set_permissions_raw(uri, mode),
        )
    }

    fn stat_full(&self, uri: &VfsUri) -> Result<Attrs, FmError> {
        self.traced(
            "SSH_FXP_LSTAT (all attributes)",
            uri,
            |_| "ok".into(),
            || self.stat_full_raw(uri),
        )
    }

    fn set_attrs(
        &self,
        uri: &VfsUri,
        attrs: &Attrs,
        which: AttrSet,
    ) -> Result<AttrReport, FmError> {
        self.traced(
            "SSH_FXP_LSTAT + SETSTAT",
            uri,
            |_| "ok".into(),
            || self.set_attrs_raw(uri, attrs, which),
        )
    }

    fn attr_caps(&self, _uri: &VfsUri) -> AttrCaps {
        AttrCaps {
            read: SFTP_ATTRS,
            write: SFTP_ATTRS,
        }
    }

    fn rename(&self, from: &VfsUri, to: &VfsUri) -> Result<(), FmError> {
        let op = format!("SSH_FXP_RENAME → {}", to.path_str());
        self.traced(&op, from, |()| "ok".into(), || self.rename_raw(from, to))
    }

    fn same_device(&self, a: &VfsUri, b: &VfsUri) -> bool {
        a.scheme() == Scheme::Sftp
            && b.scheme() == Scheme::Sftp
            && a.authority() == b.authority()
            && *a.authority() == self.inner.authority
    }

    fn space(&self, uri: &VfsUri) -> Result<Option<SpaceInfo>, FmError> {
        self.traced(
            "statvfs@openssh.com",
            uri,
            |r: &Option<SpaceInfo>| match r {
                Some(i) => format!("{} of {} bytes free", i.available, i.total),
                None => "not supported by the server".into(),
            },
            || self.space_raw(uri),
        )
    }
}

/// `(target, resolves_to_dir)`; failures degrade to an empty target, never an error.
async fn resolve_link(sftp: &SftpSession, path: &str) -> (String, bool) {
    let target = sftp.read_link(path.to_string()).await.unwrap_or_default();
    let is_dir = sftp
        .metadata(path.to_string())
        .await
        .is_ok_and(|m| m.is_dir());
    (target, is_dir)
}

/// Counts what moved through one open file and reports it when the handle closes.
struct Meter {
    trace: Trace,
    path: String,
    verb: &'static str,
    bytes: u64,
    started: Instant,
}

impl Meter {
    fn new(trace: Trace, path: &str, verb: &'static str) -> Self {
        Self {
            path: if trace.is_on() {
                path.to_string()
            } else {
                String::new()
            },
            trace,
            verb,
            bytes: 0,
            started: Instant::now(),
        }
    }
}

impl Drop for Meter {
    fn drop(&mut self) {
        self.trace.emit(|| {
            let ms = self.started.elapsed().as_millis();
            let rate = if ms > 0 {
                format!(", {:.1} MB/s", self.bytes as f64 / 1_000.0 / ms as f64)
            } else {
                String::new()
            };
            format!(
                "SSH_FXP_CLOSE {}: {} bytes {} in {ms} ms{rate}",
                self.path, self.bytes, self.verb
            )
        });
    }
}

struct RemoteReader {
    file: RemoteFile,
    meter: Meter,
}

impl Read for RemoteReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let n = buf.len().min(CHUNK);
        let Some(chunk) = buf.get_mut(..n) else {
            return Ok(0);
        };
        let file = &mut self.file;
        match block_on_timeout(async { file.read(chunk).await }) {
            Ok(r) => r
                .map_err(lift_io)
                .inspect(|n| self.meter.bytes += *n as u64),
            Err(e) => Err(fm_to_io(e)),
        }
    }
}

struct RemoteWriter {
    file: Option<RemoteFile>,
    meter: Meter,
}

impl Write for RemoteWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let Some(file) = self.file.as_mut() else {
            return Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "file already closed",
            ));
        };
        if buf.is_empty() {
            return Ok(0);
        }
        let chunk = buf.get(..buf.len().min(CHUNK)).unwrap_or(buf);
        match block_on_timeout(async { file.write(chunk).await }) {
            Ok(r) => r
                .map_err(lift_io)
                .inspect(|n| self.meter.bytes += *n as u64),
            Err(e) => Err(fm_to_io(e)),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        let Some(file) = self.file.as_mut() else {
            return Ok(());
        };
        match block_on_timeout(async { file.flush().await }) {
            Ok(r) => r.map_err(lift_io),
            Err(e) => Err(fm_to_io(e)),
        }
    }
}

impl Drop for RemoteWriter {
    fn drop(&mut self) {
        if let Some(file) = self.file.take() {
            // Waits for pending writes; skipped (the file closes itself) if we are
            // somehow on a runtime thread, where blocking would panic.
            let _ = block_on_timeout(async move { file.close().await });
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn long_names_give_owner_and_group() {
        let (o, g) = super::longname_principals(
            "-rw-r--r--    1 alice    staff        42 Jan  1 12:00 a.txt",
        );
        assert_eq!(o.as_deref(), Some("alice"));
        assert_eq!(g.as_deref(), Some("staff"));
        let (o, g) = super::longname_principals("a.txt");
        assert!(o.is_none() && g.is_none());
        let hostile = format!("drwxr-xr-x 2 ev\u{202E}il {} 0 x", "g".repeat(10_000));
        let (o, g) = super::longname_principals(&hostile);
        assert_eq!(o.as_deref(), Some("evil"));
        assert!(g.is_some_and(|g| g.len() <= fm_vfs::MAX_PRINCIPAL_LEN));
        assert_eq!(super::longname_principals("").0, None);
        assert_eq!(super::longname_principals(&"é".repeat(400)).0, None);
    }
}
