//! Files on a phone or server for a drag to another program: what the receiver is told, and
//! how it reads them once they are dropped. Nothing is read before that.

use std::io::Read;
use std::sync::Arc;
use std::time::SystemTime;

use fm_vfs::{FmError, Scheme, VfsUri};

use crate::Session;
use crate::server_traffic::JobHold;

/// Opens a file from a byte offset. It blocks on the phone or server: never on the UI thread.
pub type OpenAt = Arc<dyn Fn(u64) -> Result<Box<dyn Read + Send>, FmError> + Send + Sync>;

/// One file another program may ask for.
pub struct Promised {
    pub name: String,
    pub size: Option<u64>,
    pub modified: Option<SystemTime>,
    pub open: OpenAt,
}

/// Reads for the receiver; folder counts on the same server wait meanwhile, as for a copy.
struct Held {
    reader: Box<dyn Read + Send>,
    _hold: JobHold,
}

impl Read for Held {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.reader.read(buf)
    }
}

impl Session {
    /// The files `sources` for a drag out of the window. Local ones may be among them.
    pub fn promise_files(&self, sources: &[VfsUri]) -> Result<Vec<Promised>, FmError> {
        sources.iter().map(|uri| self.promise(uri)).collect()
    }

    fn promise(&self, uri: &VfsUri) -> Result<Promised, FmError> {
        if !matches!(
            uri.scheme(),
            Scheme::File | Scheme::Mtp | Scheme::Sftp | Scheme::Smb
        ) {
            return Err(FmError::Unsupported(
                "these items cannot be dragged to another program; copy them to a folder first",
            ));
        }
        let entry = uri
            .parent()
            .and_then(|folder| self.dirs.entries(&folder))
            .and_then(|all| all.iter().find(|e| e.uri == *uri).cloned());
        // The top of a server or phone has no name to give a file.
        let name = match (&entry, uri.file_name()) {
            (Some(e), Some(_)) if !e.is_dir_like() => e.name.clone(),
            // A folder that was listed here is one, also when the folder above it was not.
            (None, Some(name)) if self.dirs.entries(uri).is_none() => name.to_string(),
            _ => {
                return Err(FmError::Unsupported(
                    "folders on a phone or server cannot be dragged to another program yet; \
                     copy them to a folder in another pane",
                ));
            }
        };
        let vfs = self.backends.require(uri)?;
        let traffic = self.contents.summaries.traffic().clone();
        let at = uri.clone();
        Ok(Promised {
            name,
            size: entry.as_ref().and_then(|e| e.size),
            modified: entry.as_ref().and_then(|e| e.modified),
            open: Arc::new(move |from| {
                let hold = traffic.job(std::slice::from_ref(&at));
                let reader = match from {
                    0 => vfs.open_read(&at)?,
                    from => vfs.open_read_at(&at, from)?,
                };
                Ok(Box::new(Held {
                    reader,
                    _hold: hold,
                }))
            }),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fm_testkit::{FaultFs, MemFs};
    use std::time::{Duration, Instant};

    fn uri(at: &str) -> VfsUri {
        VfsUri::parse(at).expect("uri")
    }

    #[test]
    fn a_remote_file_is_read_only_when_asked_and_counts_wait() {
        let at = uri("sftp://host/r");
        let mem = MemFs::new().with_scheme(Scheme::Sftp);
        mem.mkdirs(&at.join("sub").expect("uri")).expect("dirs");
        let file = at.join("a.jpg").expect("uri");
        mem.put_file(&file, b"0123456789").expect("file");
        let mut s = Session::new().expect("session");
        s.backends
            .register_at(at.authority(), Arc::new(FaultFs::new(mem)));
        s.ensure_read(at.clone()).expect("read");
        let until = Instant::now() + Duration::from_secs(10);
        while !s.dirs.state(&at).is_ready() && Instant::now() < until {
            s.poll();
            std::thread::sleep(Duration::from_millis(2));
        }
        let files = s.promise_files(std::slice::from_ref(&file)).expect("files");
        let first = files.first().expect("one");
        assert_eq!((first.name.as_str(), first.size), ("a.jpg", Some(10)));
        assert!(!s.contents.summaries.traffic().job_running(&file));
        let mut text = String::new();
        let mut reader = (first.open)(4).expect("open");
        reader.read_to_string(&mut text).expect("read");
        assert_eq!(text, "456789");
        assert!(s.contents.summaries.traffic().job_running(&file));
        drop(reader);
        assert!(!s.contents.summaries.traffic().job_running(&file));

        let folder = at.join("sub").expect("uri");
        assert!(s.promise_files(&[file, folder]).is_err(), "no folders yet");
        assert!(
            s.promise_files(&[at]).is_err(),
            "a folder whose parent was never listed"
        );
        // A file that went away fails when it is read, not before.
        let gone = s.promise_files(&[uri("sftp://host/gone.txt")]);
        let gone = gone.expect("offered");
        assert!(gone.iter().all(|f| (f.open)(0).is_err()));
    }
}
