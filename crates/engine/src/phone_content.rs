//! What a Content pane reads from a phone (change `add-phone-backend`, task 4.2).
//!
//! A phone answers one request at a time, so a preview the user has moved on from keeps the
//! next folder listing waiting. [`PhoneContent`] stops such a preview at its next read, and
//! shows a folder from the listing the app already has instead of asking for it again: a
//! folder of thousands of photos takes the phone seconds.

use std::io::{self, Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use fm_fs_mtp::MtpFs;
use fm_vfs::{Entry, FmError, Scheme, SpaceInfo, Vfs, VfsUri, WriteOpts};

use crate::Session;
use crate::dircache::DirState;

/// A preview opens a file again after a look at its start. Up to this much of what was read
/// is kept, so the second time goes on where the first ended.
const KEEP: usize = 1 << 20;

/// The phone as one preview sees it.
pub(crate) struct PhoneContent {
    phone: Arc<MtpFs>,
    /// The listing of the previewed folder a Files pane shows.
    shown: Option<(VfsUri, Arc<[Entry]>)>,
    /// Nobody waits for the preview any more.
    ended: Arc<AtomicBool>,
    kept: Kept,
}

/// A file the preview closed after reading only its start.
struct Started {
    uri: VfsUri,
    seen: Vec<u8>,
    rest: Box<dyn Read + Send>,
}

type Kept = Arc<Mutex<Option<Started>>>;

fn take(kept: &Kept) -> Option<Started> {
    kept.lock().unwrap_or_else(PoisonError::into_inner).take()
}

impl PhoneContent {
    /// Before every other request: a file left open half-way keeps the phone to itself.
    fn ask(&self) -> Result<&MtpFs, FmError> {
        drop(take(&self.kept));
        if self.ended.load(Ordering::Relaxed) {
            return Err(FmError::Cancelled);
        }
        Ok(&self.phone)
    }
}

/// Stops once the preview is not wanted. Dropping it stops the phone's transfer, unless only
/// the start was read: then it is kept for the next time the file is opened.
struct WantedReader {
    uri: VfsUri,
    /// What was read before, and how much of it was given out again.
    seen: Vec<u8>,
    at: usize,
    /// `None` only while dropping.
    rest: Option<Box<dyn Read + Send>>,
    /// Everything read so far is in `seen`.
    whole: bool,
    ended: Arc<AtomicBool>,
    kept: Kept,
}

impl Read for WantedReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.ended.load(Ordering::Relaxed) {
            // Not `Interrupted`: that one is retried.
            return Err(io::Error::other("the preview is not wanted any more"));
        }
        if let Some(mut again) = self.seen.get(self.at..).filter(|s| !s.is_empty()) {
            let n = again.read(buf)?;
            self.at += n;
            return Ok(n);
        }
        let Some(rest) = self.rest.as_mut() else {
            return Ok(0);
        };
        let n = rest.read(buf)?;
        if self.whole {
            self.whole = self.seen.len() + n <= KEEP;
            if self.whole {
                self.seen.extend(buf.iter().take(n));
            } else {
                self.seen = Vec::new();
            }
            self.at = self.seen.len();
        }
        Ok(n)
    }
}

impl Drop for WantedReader {
    fn drop(&mut self) {
        if let Some(rest) = self.rest.take()
            && self.whole
            && !self.ended.load(Ordering::Relaxed)
        {
            let started = Started {
                uri: self.uri.clone(),
                seen: std::mem::take(&mut self.seen),
                rest,
            };
            let old = self
                .kept
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .replace(started);
            drop(old);
        }
    }
}

impl Vfs for PhoneContent {
    fn scheme(&self) -> Scheme {
        Scheme::Mtp
    }
    fn read_dir(&self, uri: &VfsUri) -> Result<Vec<Entry>, FmError> {
        let phone = self.ask()?;
        if let Some((_, entries)) = self.shown.as_ref().filter(|(at, _)| at == uri) {
            return Ok(entries.to_vec());
        }
        match phone.listed_just_now(uri) {
            Some(entries) => Ok(entries),
            None => phone.read_dir(uri),
        }
    }
    fn stat(&self, uri: &VfsUri) -> Result<Entry, FmError> {
        self.ask()?.stat(uri)
    }
    fn open_read(&self, uri: &VfsUri) -> Result<Box<dyn Read + Send>, FmError> {
        let (seen, rest) = match take(&self.kept).filter(|k| k.uri == *uri) {
            Some(k) => (k.seen, k.rest),
            None => (Vec::new(), self.ask()?.open_read(uri)?),
        };
        Ok(Box::new(WantedReader {
            uri: uri.clone(),
            seen,
            at: 0,
            rest: Some(rest),
            whole: true,
            ended: Arc::clone(&self.ended),
            kept: Arc::clone(&self.kept),
        }))
    }
    fn open_read_at(&self, uri: &VfsUri, offset: u64) -> Result<Box<dyn Read + Send>, FmError> {
        if offset == 0 {
            return self.open_read(uri);
        }
        Ok(Box::new(WantedReader {
            uri: uri.clone(),
            seen: Vec::new(),
            at: 0,
            rest: Some(self.ask()?.open_read_at(uri, offset)?),
            whole: false,
            ended: Arc::clone(&self.ended),
            kept: Arc::clone(&self.kept),
        }))
    }
    fn open_write(&self, _: &VfsUri, _: WriteOpts) -> Result<Box<dyn Write + Send>, FmError> {
        Err(FmError::Unsupported("a preview only reads"))
    }
    fn create_dir(&self, _: &VfsUri) -> Result<(), FmError> {
        Err(FmError::Unsupported("a preview only reads"))
    }
    fn remove(&self, _: &VfsUri) -> Result<(), FmError> {
        Err(FmError::Unsupported("a preview only reads"))
    }
    fn rename(&self, _: &VfsUri, _: &VfsUri) -> Result<(), FmError> {
        Err(FmError::Unsupported("a preview only reads"))
    }
    fn same_device(&self, a: &VfsUri, b: &VfsUri) -> bool {
        self.phone.same_device(a, b)
    }
    fn space(&self, uri: &VfsUri) -> Result<Option<SpaceInfo>, FmError> {
        self.ask()?.space(uri)
    }
    fn thumbnail(&self, uri: &VfsUri) -> Result<Option<Vec<u8>>, FmError> {
        self.ask()?.thumbnail(uri)
    }
}

impl Session {
    /// The phone for a preview of `entry` that stops once `ended` is set; `None` when the
    /// entry is not on a phone.
    pub(crate) fn phone_content(
        &self,
        entry: &Entry,
        ended: &Arc<AtomicBool>,
    ) -> Option<Arc<dyn Vfs>> {
        if entry.uri.scheme() != Scheme::Mtp {
            return None;
        }
        // The regular checks keep only the folders on show up to date.
        let shown = entry.is_dir_like() && self.shown_phone_folders().contains(&entry.uri);
        let shown = match self.dirs.state(&entry.uri) {
            DirState::Ready { entries, .. } if shown => Some((entry.uri.clone(), entries)),
            _ => None,
        };
        Some(Arc::new(PhoneContent {
            phone: Arc::clone(self.backends.mtp()?),
            shown,
            ended: Arc::clone(ended),
            kept: Kept::default(),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reader(seen: &[u8], rest: impl Read + Send + 'static, kept: &Kept) -> WantedReader {
        WantedReader {
            uri: VfsUri::root_file(),
            seen: seen.to_vec(),
            at: 0,
            rest: Some(Box::new(rest)),
            whole: true,
            ended: Arc::default(),
            kept: Arc::clone(kept),
        }
    }

    #[test]
    fn a_reader_stops_once_the_preview_is_not_wanted() {
        let kept = Kept::default();
        let mut r = reader(&[], io::repeat(7), &kept);
        let mut buf = [0; 16];
        assert_eq!(r.read(&mut buf).ok(), Some(16));
        r.ended.store(true, Ordering::Relaxed);
        let mut all = Vec::new();
        assert!(r.read_to_end(&mut all).is_err() && all.is_empty());
        drop(r);
        assert!(take(&kept).is_none(), "the transfer ends");
    }

    #[test]
    fn a_file_opened_again_goes_on_where_it_was_left() {
        let data: Vec<u8> = (0..3 * KEEP).map(|i| (i % 251) as u8).collect();
        let kept = Kept::default();
        let mut first = reader(&[], io::Cursor::new(data.clone()), &kept);
        let mut head = vec![0; 8192];
        first.read_exact(&mut head).expect("head");
        drop(first);
        // Twice only a look, then everything.
        let k = take(&kept).expect("kept");
        assert_eq!(k.seen, head);
        let mut second = reader(&k.seen, k.rest, &kept);
        second.read_exact(&mut [0; 100]).expect("a part of it");
        drop(second);
        let k = take(&kept).expect("kept");
        let mut third = reader(&k.seen, k.rest, &kept);
        let mut all = Vec::new();
        third.read_to_end(&mut all).expect("all");
        assert!(all == data);
        drop(third);
        assert!(take(&kept).is_none(), "too much to keep");
    }
}
