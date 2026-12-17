//! Copying a text preview copies the file it shows, not the preview's model: the preview
//! keeps only the first part of a large file and clips very long lines, which a copy must
//! never do silently.

use std::sync::{Arc, Mutex};

use fm_content::{Content, Format};
use fm_vfs::{Entry, EntryKind, FmError, Vfs};

use crate::Session;

/// Largest file copied as text (the same as the largest editor paste).
pub const MAX_COPY_BYTES: usize = crate::editor_doc::MAX_INPUT_BYTES;

type Done = Vec<Result<String, String>>;

/// Copies being read in the background.
#[derive(Debug, Default)]
pub struct TextCopies {
    inbox: Arc<Mutex<Done>>,
}

/// What a copy of `content` reads from the file: `None` when the preview is not the file's
/// text (rendered Markdown); else the format to re-indent it in, if Pretty is shown.
pub(crate) fn from_file(content: &Content, pretty: bool) -> Option<Option<Format>> {
    match content {
        Content::Text(_) => Some(None),
        Content::Structured(d) if pretty && d.pretty.is_ok() => Some(Some(d.format)),
        Content::Structured(_) => Some(None),
        Content::Markdown(_) if pretty => Some(None),
        _ => None,
    }
}

/// The whole text of `entry`, re-indented as `format` when given.
fn read(vfs: &dyn Vfs, entry: &Entry, format: Option<Format>) -> Result<String, String> {
    let (bytes, more) =
        fm_content::text::read_capped(vfs, entry, MAX_COPY_BYTES).map_err(|e| e.to_string())?;
    if more {
        return Err(format!(
            "{} is larger than {} MiB, too large to copy as text. Copy the file itself instead.",
            entry.name,
            MAX_COPY_BYTES >> 20
        ));
    }
    let text = fm_content::text::decode(&bytes);
    match format {
        Some(format) => fm_content::structured::pretty(format, &text),
        None => Ok(text),
    }
}

impl Session {
    /// Start copying the text of the file `entry`; the clipboard is filled once it is read.
    pub(crate) fn copy_file_text(
        &mut self,
        entry: &Entry,
        format: Option<Format>,
    ) -> Result<(), FmError> {
        if entry.kind != EntryKind::File {
            return Err(FmError::Unsupported("not a file"));
        }
        let vfs = self
            .backends
            .get_for(&entry.uri)
            .ok_or(FmError::Unsupported("no backend for this file"))?;
        let inbox = self.text_copies.inbox.clone();
        let entry = entry.clone();
        self.jobs
            .submit(crate::backends::lane_for(entry.uri.scheme()), move |_| {
                let result = read(vfs.as_ref(), &entry, format);
                inbox.lock().unwrap_or_else(|p| p.into_inner()).push(result);
                Ok(())
            });
        Ok(())
    }

    pub(crate) fn pump_text_copies(&mut self) -> bool {
        let done = std::mem::take(
            &mut *self
                .text_copies
                .inbox
                .lock()
                .unwrap_or_else(|p| p.into_inner()),
        );
        let changed = !done.is_empty();
        for result in done {
            match result {
                Ok(text) => {
                    let lines = text.lines().count();
                    self.clipboard_out = Some(text);
                    let what = if lines == 1 {
                        "1 line".to_string()
                    } else {
                        format!("{lines} lines")
                    };
                    self.info = Some((
                        format!("Copied {what} to the clipboard"),
                        std::time::Instant::now(),
                    ));
                }
                Err(why) => self.notice = Some(format!("Could not copy the text: {why}")),
            }
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use fm_layout::PaneKind;
    use fm_testkit::MemFs;
    use fm_vfs::VfsUri;
    use serde_json::json;

    use crate::Session;
    use crate::content_cmds::Body;

    /// A session previewing `text` as `/w/{name}` in a focused Content pane.
    fn previewing(name: &str, text: &[u8]) -> (Session, u64) {
        let mem = MemFs::new();
        let uri = VfsUri::parse(&format!("/w/{name}")).expect("uri");
        mem.put_file(&uri, text).expect("put");
        let mut s = Session::new().expect("session");
        s.backends.register(std::sync::Arc::new(mem));
        let dir = VfsUri::parse("/w").expect("dir");
        let files = s.layout.focused();
        s.layout
            .state_mut(files)
            .expect("pane")
            .navigate(dir.clone());
        s.ensure_read(dir).expect("read");
        let deadline = Instant::now() + Duration::from_secs(20);
        while !s.pane_view_ready(files) {
            assert!(Instant::now() < deadline, "listing timed out");
            s.poll();
            std::thread::sleep(Duration::from_millis(5));
        }
        s.dispatch("content.open", &json!({ "uri": uri.to_string() }))
            .expect("open");
        let pane = s
            .layout
            .panes()
            .into_iter()
            .find(|p| s.pane_kind(*p) == Some(PaneKind::Content))
            .expect("content");
        s.layout.focus_pane(pane).expect("focus");
        wait(&mut s, |s| {
            s.content_slot(pane)
                .is_some_and(|slot| matches!(slot.body, Body::Static(_)))
        });
        (s, pane)
    }

    fn wait(s: &mut Session, done: impl Fn(&Session) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while !done(s) {
            assert!(Instant::now() < deadline, "timed out");
            s.poll();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn copy(s: &mut Session) -> Result<String, String> {
        s.dispatch("content.text.select_all", &serde_json::Value::Null)
            .expect("select all");
        s.dispatch("content.text.copy", &serde_json::Value::Null)
            .expect("copy");
        wait(s, |s| s.clipboard_out.is_some() || s.notice.is_some());
        s.clipboard_out
            .take()
            .ok_or_else(|| s.notice.take().unwrap_or_default())
    }

    /// One `len`-character line of base64-like text inside JSON: the preview clips it at
    /// 4 000 characters (and reads only its first part when large); the copy must not.
    fn long_line_json(len: usize) -> String {
        let blob: String = "QUJDREVGR0hJSktMTU5PUFFSU1RVVldYWVo"
            .chars()
            .cycle()
            .take(len)
            .collect();
        format!("{{\"name\":\"put\",\"data\":\"{blob}\"}}\n")
    }

    #[test]
    fn copying_a_large_preview_copies_the_whole_file() {
        let text = long_line_json(6_000_000);
        let (mut s, _) = previewing("put.json", text.as_bytes());
        assert_eq!(copy(&mut s).expect("copied"), text);
    }

    #[test]
    fn copying_pretty_json_copies_all_of_it_re_indented() {
        // Small enough for Pretty, far past the 4 000 characters a preview row keeps.
        let text = long_line_json(900_000);
        let (mut s, pane) = previewing("put.json", text.as_bytes());
        s.dispatch("content.toggle_pretty", &json!({ "pane": pane }))
            .expect("pretty");
        let copied = copy(&mut s).expect("copied");
        let pretty = fm_content::structured::pretty(fm_content::Format::Json, &text).expect("ok");
        assert_eq!(copied, pretty);
        assert!(copied.len() > 900_000, "the long value is whole");
    }

    #[test]
    fn a_file_too_large_to_copy_says_so_instead_of_cutting_it() {
        let text = "x".repeat(super::MAX_COPY_BYTES + 1);
        let (mut s, _) = previewing("huge.txt", text.as_bytes());
        let why = copy(&mut s).expect_err("refused");
        assert!(why.contains("too large to copy as text"), "{why}");
    }
}
