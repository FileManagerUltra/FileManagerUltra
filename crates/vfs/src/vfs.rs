//! The [`Vfs`] trait — the only door to a filesystem.
//!
//! Every method is **blocking** by contract (the `fm-engine` job lanes own the
//! threads; the UI thread never calls these directly). Implementations must be
//! `Send + Sync` so a `Vfs` can be shared across lanes.

use std::io::{Read, Write};

use crate::access::AccessInfo;
use crate::attrs::{AttrCaps, AttrReport, AttrSet, Attrs};
use crate::entry::Entry;
use crate::error::FmError;
use crate::uri::VfsUri;

/// Options for [`Vfs::open_write`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WriteOpts {
    /// Create the file if missing.
    pub create: bool,
    /// Truncate to zero length first.
    pub truncate: bool,
    /// Append instead of overwriting.
    pub append: bool,
    /// How many bytes will be written, when the caller knows. Backends that must announce
    /// a file's size before its data (phones over MTP) stream with it; without it they
    /// may hold the data until `flush`.
    pub size: Option<u64>,
}

impl Default for WriteOpts {
    fn default() -> Self {
        Self {
            create: true,
            truncate: true,
            append: false,
            size: None,
        }
    }
}

/// Free space report for a volume.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpaceInfo {
    pub total: u64,
    pub available: u64,
}

/// One backend (local disk, SMB, SFTP, memory). No I/O happens outside an impl.
pub trait Vfs: Send + Sync {
    /// Which scheme this backend serves (exactly one).
    fn scheme(&self) -> crate::uri::Scheme;

    /// True only for the real local-disk backend, whose `file://` paths may also be read
    /// with `std::fs` directly (fast walks). Test and remote backends keep the default.
    fn is_native_local(&self) -> bool {
        false
    }

    /// Children of a directory, unsorted; backends may report them in any order.
    fn read_dir(&self, uri: &VfsUri) -> Result<Vec<Entry>, FmError>;

    /// [`read_dir`](Vfs::read_dir) for background work that gives way to the user. A backend
    /// that answers one request at a time asks `stop` every moment; once it says so, the
    /// listing ends with [`FmError::Cancelled`], and asking again goes on where it ended.
    /// The default lists in one go.
    fn read_dir_aside(
        &self,
        uri: &VfsUri,
        stop: &(dyn Fn() -> bool + Sync),
    ) -> Result<Vec<Entry>, FmError> {
        let _ = stop;
        self.read_dir(uri)
    }

    /// The listing of `uri` if this backend read it moments ago and still trusts it, without
    /// asking the device or server.
    fn listed_just_now(&self, uri: &VfsUri) -> Option<Vec<Entry>> {
        let _ = uri;
        None
    }

    /// [`read_dir`](Vfs::read_dir) for a pane. A backend that answers one request at a time
    /// ends it with [`FmError::Cancelled`] soon after `stop` says the user went elsewhere.
    /// The default lists in one go.
    fn read_dir_until(
        &self,
        uri: &VfsUri,
        stop: &(dyn Fn() -> bool + Sync),
    ) -> Result<Vec<Entry>, FmError> {
        let _ = stop;
        self.read_dir(uri)
    }

    /// Metadata for one path.
    fn stat(&self, uri: &VfsUri) -> Result<Entry, FmError>;

    /// Open for reading (whole file for v1; streaming lands with copy pipelines).
    fn open_read(&self, uri: &VfsUri) -> Result<Box<dyn Read + Send>, FmError>;

    /// Open for reading starting at byte `offset`. The default skips by reading;
    /// backends that can seek override it so tail/range reads of huge files are cheap.
    fn open_read_at(&self, uri: &VfsUri, offset: u64) -> Result<Box<dyn Read + Send>, FmError> {
        let mut r = self.open_read(uri)?;
        std::io::copy(&mut (&mut r).take(offset), &mut std::io::sink())?;
        Ok(r)
    }

    /// Open for writing. `flush` commits; dropping without flush is best-effort.
    fn open_write(&self, uri: &VfsUri, opts: WriteOpts) -> Result<Box<dyn Write + Send>, FmError>;

    fn create_dir(&self, uri: &VfsUri) -> Result<(), FmError>;

    fn remove(&self, uri: &VfsUri) -> Result<(), FmError>;

    /// Remove folder `uri` and everything in it in one step, when the backend can do that
    /// much faster than item by item (a phone over USB debugging: one command instead of
    /// one per photo). `None`: not offered, remove item by item. Links inside are removed,
    /// never followed. Callers must have confirmed with the user first.
    fn remove_tree(&self, uri: &VfsUri) -> Option<Result<(), FmError>> {
        let _ = uri;
        None
    }

    /// Create a symbolic link at `link` holding `target` verbatim (never resolved or
    /// followed). Backends that cannot represent links keep this default.
    fn create_symlink(&self, target: &str, link: &VfsUri) -> Result<(), FmError> {
        let _ = (target, link);
        Err(FmError::Unsupported(
            "this location cannot hold symbolic links",
        ))
    }

    fn rename(&self, from: &VfsUri, to: &VfsUri) -> Result<(), FmError>;

    /// Set the Unix permission bits (`mode & 0o7777`) of one item, never following a
    /// final symlink further than the platform does. Backends without Unix modes keep this
    /// default.
    fn set_permissions(&self, uri: &VfsUri, mode: u32) -> Result<(), FmError> {
        let _ = (uri, mode);
        Err(FmError::Unsupported(
            "this location does not support Unix permissions",
        ))
    }

    /// May this user change the contents of the existing file at `uri`? `None` when the
    /// backend cannot tell. The default reads the mode bits from `stat`: a file without
    /// any write bit is read-only. Backends that can ask the platform override it.
    fn writable(&self, uri: &VfsUri) -> Option<bool> {
        self.stat(uri)
            .ok()?
            .permissions
            .map(|mode| mode & 0o222 != 0)
    }

    /// What the user running the app may do with one item and, where the platform has
    /// them, the item's access rules. `None` when the backend cannot tell. Must never
    /// change the item (no writes, no truncation, no time updates).
    fn access(&self, uri: &VfsUri) -> Result<Option<AccessInfo>, FmError> {
        let _ = uri;
        Ok(None)
    }

    /// The users and groups this location knows, for choosing an owner or group. `None`
    /// when the backend cannot list them (Windows: accounts are typed by name).
    fn principals(&self, uri: &VfsUri) -> Result<Option<crate::Principals>, FmError> {
        let _ = uri;
        Ok(None)
    }

    /// Change the owner and/or group of one item, never following a final symlink.
    /// Backends that cannot keep this default.
    fn set_owner(&self, uri: &VfsUri, change: &crate::OwnerChange) -> Result<(), FmError> {
        let _ = (uri, change);
        Err(FmError::Unsupported(
            "the owner cannot be changed on this kind of location",
        ))
    }

    /// Every attribute the backend can read for one item (a final symlink is not followed).
    /// Backends without attribute support keep this default.
    fn stat_full(&self, uri: &VfsUri) -> Result<Attrs, FmError> {
        let _ = uri;
        Err(FmError::Unsupported(
            "this location does not expose full attributes",
        ))
    }

    /// Apply the attribute groups in `which` that `attrs` carries, best effort: one failing
    /// group never stops the others (see [`AttrReport`]). A final symlink is not followed.
    fn set_attrs(
        &self,
        uri: &VfsUri,
        attrs: &Attrs,
        which: AttrSet,
    ) -> Result<AttrReport, FmError> {
        let _ = (uri, attrs, which);
        Err(FmError::Unsupported("this location cannot set attributes"))
    }

    /// What this backend can read and write at `uri`; nothing by default.
    fn attr_caps(&self, uri: &VfsUri) -> AttrCaps {
        let _ = uri;
        AttrCaps::NONE
    }

    /// Are both paths on the same volume? Drives move/copy decisions.
    fn same_device(&self, a: &VfsUri, b: &VfsUri) -> bool;

    /// Disk usage of a volume, if the backend can tell.
    fn space(&self, uri: &VfsUri) -> Result<Option<SpaceInfo>, FmError>;

    /// A small preview image the backend already has for this item (a phone's own JPEG
    /// thumbnail of a photo or video), so a thumbnail grid need not download whole files.
    /// `None` when there is none; the bytes are untrusted and decoded with the usual caps.
    fn thumbnail(&self, uri: &VfsUri) -> Result<Option<Vec<u8>>, FmError> {
        let _ = uri;
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::uri::{Scheme, VfsUri};

    struct Bare;

    impl Vfs for Bare {
        fn scheme(&self) -> Scheme {
            Scheme::File
        }
        fn read_dir(&self, _: &VfsUri) -> Result<Vec<Entry>, FmError> {
            Ok(vec![])
        }
        fn stat(&self, u: &VfsUri) -> Result<Entry, FmError> {
            Err(FmError::NotFound(u.to_string()))
        }
        fn open_read(&self, u: &VfsUri) -> Result<Box<dyn Read + Send>, FmError> {
            Err(FmError::NotFound(u.to_string()))
        }
        fn open_write(&self, u: &VfsUri, _: WriteOpts) -> Result<Box<dyn Write + Send>, FmError> {
            Err(FmError::NotFound(u.to_string()))
        }
        fn create_dir(&self, _: &VfsUri) -> Result<(), FmError> {
            Ok(())
        }
        fn remove(&self, _: &VfsUri) -> Result<(), FmError> {
            Ok(())
        }
        fn rename(&self, _: &VfsUri, _: &VfsUri) -> Result<(), FmError> {
            Ok(())
        }
        fn same_device(&self, _: &VfsUri, _: &VfsUri) -> bool {
            true
        }
        fn space(&self, _: &VfsUri) -> Result<Option<SpaceInfo>, FmError> {
            Ok(None)
        }
    }

    #[test]
    fn a_backend_without_attribute_support_reports_unsupported() {
        let uri = VfsUri::root_file();
        assert!(matches!(Bare.stat_full(&uri), Err(FmError::Unsupported(_))));
        assert!(matches!(
            Bare.set_attrs(&uri, &Attrs::default(), AttrSet::ALL),
            Err(FmError::Unsupported(_))
        ));
        assert_eq!(Bare.attr_caps(&uri), AttrCaps::NONE);
    }
}
