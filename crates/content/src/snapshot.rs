//! Live preview input (change `add-editor-folding-live-preview`): one file's unsaved
//! text, served as a read-only, single-file [`Vfs`] so every renderer works on it as on
//! the file itself. The file keeps its real uri, so links and images resolve against
//! its folder through the session's own backends.

use std::io::{Cursor, Read, Write};
use std::sync::{Arc, Mutex, OnceLock};

use fm_vfs::{Entry, EntryKind, FmError, Scheme, SpaceInfo, Vfs, VfsUri, WriteOpts};

type WriteOut = Box<dyn FnOnce() -> String + Send>;

/// The text of an edited file at one version.
pub struct SnapshotVfs {
    uri: VfsUri,
    len: u64,
    /// Writes the text out; gone after the first read.
    text: Mutex<Option<WriteOut>>,
    bytes: OnceLock<Arc<[u8]>>,
}

impl SnapshotVfs {
    /// `text` returns the `len` bytes of the text. It is called by the first read, so on the
    /// thread that renders: writing out a large text would hold up typing.
    pub fn new(uri: VfsUri, len: usize, text: impl FnOnce() -> String + Send + 'static) -> Self {
        Self {
            uri,
            len: len as u64,
            text: Mutex::new(Some(Box::new(text))),
            bytes: OnceLock::new(),
        }
    }

    fn bytes(&self) -> Arc<[u8]> {
        self.bytes
            .get_or_init(|| {
                let text = self.text.lock().ok().and_then(|mut text| text.take());
                Arc::from(text.map(|write| write()).unwrap_or_default().into_bytes())
            })
            .clone()
    }

    /// The entry renderers are given.
    pub fn entry(&self) -> Entry {
        let mut e = Entry::new(self.uri.clone(), EntryKind::File);
        e.size = Some(self.len);
        e
    }

    fn check(&self, uri: &VfsUri) -> Result<(), FmError> {
        if *uri == self.uri {
            Ok(())
        } else {
            Err(FmError::NotFound(uri.to_string()))
        }
    }
}

const READ_ONLY: &str = "a live preview is read-only";

impl Vfs for SnapshotVfs {
    fn scheme(&self) -> Scheme {
        self.uri.scheme()
    }

    fn read_dir(&self, _: &VfsUri) -> Result<Vec<Entry>, FmError> {
        Err(FmError::Unsupported(READ_ONLY))
    }

    fn stat(&self, uri: &VfsUri) -> Result<Entry, FmError> {
        self.check(uri)?;
        Ok(self.entry())
    }

    fn open_read(&self, uri: &VfsUri) -> Result<Box<dyn Read + Send>, FmError> {
        self.check(uri)?;
        Ok(Box::new(Cursor::new(ArcBytes(self.bytes()))))
    }

    fn open_read_at(&self, uri: &VfsUri, offset: u64) -> Result<Box<dyn Read + Send>, FmError> {
        self.check(uri)?;
        let mut c = Cursor::new(ArcBytes(self.bytes()));
        c.set_position(offset.min(self.len));
        Ok(Box::new(c))
    }

    fn open_write(&self, _: &VfsUri, _: WriteOpts) -> Result<Box<dyn Write + Send>, FmError> {
        Err(FmError::Unsupported(READ_ONLY))
    }

    fn create_dir(&self, _: &VfsUri) -> Result<(), FmError> {
        Err(FmError::Unsupported(READ_ONLY))
    }

    fn remove(&self, _: &VfsUri) -> Result<(), FmError> {
        Err(FmError::Unsupported(READ_ONLY))
    }

    fn rename(&self, _: &VfsUri, _: &VfsUri) -> Result<(), FmError> {
        Err(FmError::Unsupported(READ_ONLY))
    }

    fn same_device(&self, _: &VfsUri, _: &VfsUri) -> bool {
        false
    }

    fn space(&self, _: &VfsUri) -> Result<Option<SpaceInfo>, FmError> {
        Ok(None)
    }
}

struct ArcBytes(Arc<[u8]>);

impl AsRef<[u8]> for ArcBytes {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used, clippy::unwrap_used)]
    use super::*;

    #[test]
    fn serves_only_its_own_text() {
        let uri = VfsUri::parse("/notes/a.md").expect("uri");
        let vfs = SnapshotVfs::new(uri.clone(), 8, || "# Title\n".into());
        let mut text = String::new();
        vfs.open_read(&uri)
            .expect("read")
            .read_to_string(&mut text)
            .expect("text");
        assert_eq!(text, "# Title\n");
        assert_eq!(vfs.stat(&uri).expect("stat").size, Some(8));
        let other = VfsUri::parse("/notes/b.md").expect("uri");
        assert!(matches!(vfs.stat(&other), Err(FmError::NotFound(_))));
        assert!(vfs.open_write(&uri, WriteOpts::default()).is_err());
    }

    #[test]
    fn the_text_is_written_out_by_the_first_read_and_only_once() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let uri = VfsUri::parse("/notes/a.md").expect("uri");
        let calls = Arc::new(AtomicUsize::new(0));
        let counted = calls.clone();
        let vfs = SnapshotVfs::new(uri.clone(), 3, move || {
            counted.fetch_add(1, Ordering::Relaxed);
            "abc".into()
        });
        assert_eq!(vfs.entry().size, Some(3));
        assert_eq!(calls.load(Ordering::Relaxed), 0, "not to make it");
        for _ in 0..2 {
            let mut text = String::new();
            vfs.open_read_at(&uri, 1)
                .expect("read")
                .read_to_string(&mut text)
                .expect("text");
            assert_eq!(text, "bc");
        }
        assert_eq!(calls.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn markdown_renders_from_the_snapshot() {
        let uri = VfsUri::parse("/notes/a.md").expect("uri");
        let vfs = SnapshotVfs::new(uri, 21, || "# Live\n\nchanged text\n".into());
        let content = crate::render(&vfs, &vfs.entry(), &crate::Limits::default());
        assert!(
            matches!(content, crate::Content::Markdown(_)),
            "{content:?}"
        );
    }
}
