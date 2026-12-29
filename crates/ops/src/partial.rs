//! The name a file has while it is being written: `video.mkv.part` next to `video.mkv`.

use std::collections::HashSet;
use std::sync::{Mutex, MutexGuard, PoisonError};

use fm_vfs::{FmError, Vfs, VfsUri};

const END: &str = ".part";
/// Names up to this many bytes are kept whole.
const WHOLE_NAME: usize = 100;
/// Room for the longest ending, `.999.part`.
const LONGEST_END: usize = 9;
const MAX_TRIES: u32 = 999;

/// Partial files being written by this process.
static WRITING: Mutex<Option<HashSet<VfsUri>>> = Mutex::new(None);

fn writing() -> MutexGuard<'static, Option<HashSet<VfsUri>>> {
    WRITING.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether `uri` is the partial file of a copy running in this process.
pub fn is_partial(uri: &VfsUri) -> bool {
    writing().as_ref().is_some_and(|w| w.contains(uri))
}

/// A partial file's name, reserved until this is dropped.
pub(crate) struct Partial {
    uri: VfsUri,
}

impl Partial {
    /// Reserve a free name for writing `dst`. A file that is already there, such as a
    /// browser's download, is never used.
    pub(crate) fn reserve(vfs: &dyn Vfs, parent: &VfsUri, dst: &VfsUri) -> Result<Self, FmError> {
        let name = dst.file_name().unwrap_or_default().to_string();
        for n in 1..=MAX_TRIES {
            let uri = parent.join(&partial_name(&name, n))?;
            if !writing().get_or_insert_default().insert(uri.clone()) {
                continue;
            }
            let reserved = Self { uri };
            match vfs.stat(&reserved.uri) {
                Err(FmError::NotFound(_)) => return Ok(reserved),
                Err(e) => return Err(e),
                Ok(_) => {}
            }
        }
        Err(FmError::AlreadyExists(format!("{dst}{END}")))
    }

    pub(crate) fn uri(&self) -> &VfsUri {
        &self.uri
    }
}

impl Drop for Partial {
    fn drop(&mut self) {
        if let Some(w) = writing().as_mut() {
            w.remove(&self.uri);
        }
    }
}

/// A long name is shortened so the partial name is no longer than the name itself, which
/// the filesystem must accept anyway.
fn partial_name(name: &str, n: u32) -> String {
    let max = name.len().saturating_sub(LONGEST_END).max(WHOLE_NAME);
    let stem: String = name
        .char_indices()
        .take_while(|(i, c)| i + c.len_utf8() <= max)
        .map(|(_, c)| c)
        .collect();
    if n <= 1 {
        format!("{stem}{END}")
    } else {
        format!("{stem}.{n}{END}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fm_testkit::MemFs;

    fn uri(p: &str) -> VfsUri {
        VfsUri::parse(p).expect("uri")
    }

    #[test]
    fn long_names_never_grow() {
        assert_eq!(partial_name("video.mkv", 1), "video.mkv.part");
        assert_eq!(partial_name("video.mkv", 2), "video.mkv.2.part");
        for name in ["a".repeat(255), "é".repeat(127), "語".repeat(47)] {
            for n in [1, 999] {
                let p = partial_name(&name, n);
                assert!(p.len() <= name.len(), "{} > {}", p.len(), name.len());
                assert!(p.ends_with(END));
            }
        }
    }

    #[test]
    fn taken_names_are_passed_over_and_released() {
        let fs = MemFs::new();
        fs.put_str("/partial-test/a.bin.part", b"mine")
            .expect("put");
        let (dir, dst) = (uri("/partial-test"), uri("/partial-test/a.bin"));
        let first = Partial::reserve(&fs, &dir, &dst).expect("first");
        assert_eq!(first.uri(), &uri("/partial-test/a.bin.2.part"));
        let second = Partial::reserve(&fs, &dir, &dst).expect("second");
        assert_eq!(second.uri(), &uri("/partial-test/a.bin.3.part"));
        assert!(is_partial(first.uri()));
        assert!(!is_partial(&uri("/partial-test/a.bin.part")));
        let was = first.uri().clone();
        drop(first);
        assert!(!is_partial(&was));
    }
}
