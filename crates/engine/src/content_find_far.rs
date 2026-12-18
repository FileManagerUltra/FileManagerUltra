//! Find past the part of a large file the preview holds: the rest is searched straight from
//! the file, streamed in chunks on the search thread, like vim searching a file it has not
//! drawn. Each match keeps its byte offset and line, so going to it can load the part of the
//! file around it.

use std::io::Read;
use std::sync::atomic::{AtomicBool, Ordering};

use fm_vfs::{Vfs, VfsUri};
use regex::bytes::Regex;

/// Bytes read at a time.
const CHUNK: usize = 4 << 20;
/// A line longer than this is searched in pieces, each overlapping the last by [`OVERLAP`]
/// bytes (a match longer than that across a cut is not found).
const MAX_LINE: usize = 16 << 20;
const OVERLAP: usize = 4096;
/// Matches outside the held part remembered for going to them; past this they are counted.
pub const MAX_FAR: usize = 1_000_000;

/// A match outside the held part of the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FarHit {
    /// Where the match starts in the file.
    pub byte: u64,
    /// Its line (0-based) and where that line starts.
    pub line: u64,
    pub line_start: u64,
}

/// Searches bytes `from..to` of `uri`, calling `hit` for every match in order. `from` lies in
/// line `line`, which starts at byte `line_start` (`from` itself unless the range starts
/// inside a line). Stops early, returning `false`, when `cancel` is set or reading fails.
pub fn scan(
    vfs: &dyn Vfs,
    uri: &VfsUri,
    (from, to, line, first_start): (u64, u64, u64, u64),
    (re, whole_word): (&Regex, bool),
    cancel: &AtomicBool,
    hit: &mut dyn FnMut(FarHit),
) -> bool {
    if from >= to {
        return true;
    }
    let Ok(reader) = vfs.open_read_at(uri, from) else {
        return false;
    };
    let mut reader = reader.take(to - from);
    let mut chunk = vec![0u8; CHUNK];
    // The line being read: its start in the file, its number, and its bytes so far.
    let mut line_no = line;
    let mut line_start = first_start.min(from);
    let mut pending: Vec<u8> = Vec::new();
    // Bytes of the current line before `pending` (searched already, or before `from`).
    let mut dropped = from - line_start;
    let mut search = |bytes: &[u8], base: u64, line_no: u64, line_start: u64, upto: usize| {
        for m in fm_editor::find_matches_bytes(re, bytes, whole_word).filter(|m| m.start() < upto) {
            hit(FarHit {
                byte: base + m.start() as u64,
                line: line_no,
                line_start,
            });
        }
    };
    loop {
        if cancel.load(Ordering::Relaxed) {
            return false;
        }
        let n = match reader.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => n,
            Err(_) => return false,
        };
        let mut rest = chunk.get(..n).unwrap_or(&[]);
        while let Some(ix) = rest.iter().position(|b| *b == b'\n') {
            let (head, tail) = rest.split_at(ix);
            pending.extend_from_slice(head);
            let base = line_start + dropped;
            search(&pending, base, line_no, line_start, usize::MAX);
            line_start = base + pending.len() as u64 + 1;
            line_no += 1;
            dropped = 0;
            pending.clear();
            rest = tail.get(1..).unwrap_or(&[]);
        }
        pending.extend_from_slice(rest);
        if pending.len() > MAX_LINE {
            // A very long line: search all but the last OVERLAP bytes, keep those.
            let keep = pending.len() - OVERLAP;
            search(&pending, line_start + dropped, line_no, line_start, keep);
            pending.drain(..keep);
            dropped += keep as u64;
        }
    }
    search(
        &pending,
        line_start + dropped,
        line_no,
        line_start,
        usize::MAX,
    );
    true
}

impl crate::Session {
    /// Load the part of the pane's large file around `hit` (a match outside the part shown),
    /// in the background; it replaces the shown part when read.
    pub(crate) fn load_text_part(
        &mut self,
        pane: fm_layout::PaneId,
        hit: FarHit,
    ) -> Result<(), fm_vfs::FmError> {
        use crate::content_cmds::{Body, ContentHub, Msg};
        use fm_content::{Content, StructDoc};
        use fm_vfs::FmError;
        let slot = self
            .contents
            .slots
            .get(&pane)
            .ok_or(FmError::Unsupported("no loaded content"))?;
        let entry = slot
            .single_subject()
            .cloned()
            .ok_or(FmError::Unsupported("no file to read"))?;
        // What the part is shown as: the same kind of preview as now.
        let shape = match &slot.body {
            Body::Static(p) => match p.as_ref() {
                Content::Text(doc) => Some((doc.lang.clone(), None)),
                Content::Structured(doc) => Some((doc.raw.lang.clone(), Some(doc.format))),
                _ => None,
            },
            _ => None,
        };
        let (lang, format) = shape.ok_or(FmError::Unsupported(
            "only a text preview holds part of a file",
        ))?;
        let token = slot.token;
        let vfs = self.backends.require(&entry.uri)?;
        let inbox = self.contents.inbox.clone();
        let limits = self.contents.limits();
        // The match in the middle of the part, where the file allows.
        let from = hit
            .line_start
            .saturating_sub(limits.text_view_bytes as u64 / 2);
        self.jobs
            .submit(crate::backends::lane_for(entry.uri.scheme()), move |_ctx| {
                let content = match fm_content::text::read_part(
                    &*vfs,
                    &entry,
                    &limits,
                    &lang,
                    from,
                    (hit.line_start, hit.line),
                ) {
                    Ok(raw) => match format {
                        Some(format) => Content::Structured(StructDoc {
                            format,
                            raw,
                            pretty: Err("the file is too large for Pretty".into()),
                            pretty_note: None,
                        }),
                        None => Content::Text(raw),
                    },
                    Err(e) => Content::Error(e.to_string()),
                };
                ContentHub::push(
                    &inbox,
                    Msg::Rendered {
                        pane,
                        token,
                        content: Box::new(content),
                    },
                );
                Ok(())
            });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fm_testkit::MemFs;

    fn hits(text: &str, range: (u64, u64, u64, u64), pattern: &str) -> Vec<(u64, u64, u64)> {
        hits_as(text, range, pattern, false)
    }

    fn hits_as(
        text: &str,
        range: (u64, u64, u64, u64),
        pattern: &str,
        whole_word: bool,
    ) -> Vec<(u64, u64, u64)> {
        let vfs = MemFs::new();
        vfs.put_str("/f.txt", text.as_bytes()).expect("file");
        let uri = VfsUri::parse("/f.txt").expect("uri");
        let re = Regex::new(pattern).expect("re");
        let mut out = Vec::new();
        let done = scan(
            &vfs,
            &uri,
            range,
            (&re, whole_word),
            &AtomicBool::new(false),
            &mut |h| {
                out.push((h.byte, h.line, h.line_start));
            },
        );
        assert!(done);
        out
    }

    #[test]
    fn whole_words_on_disk_are_split_by_underscores_too() {
        let text = "JAVA_OPTS=$OPTS\nOPTSX é_OPTS\n";
        assert_eq!(
            hits_as(text, (0, text.len() as u64, 0, 0), "OPTS", true),
            vec![(5, 0, 0), (11, 0, 0), (25, 1, 16)]
        );
    }

    #[test]
    fn matches_carry_their_offset_line_and_line_start() {
        let text = "ab x\ncd\n x x\n";
        assert_eq!(
            hits(text, (0, text.len() as u64, 0, 0), "x"),
            vec![(3, 0, 0), (9, 2, 8), (11, 2, 8)]
        );
        // From the second line on, counted from its own number.
        assert_eq!(
            hits(text, (5, text.len() as u64, 1, 5), "x"),
            vec![(9, 2, 8), (11, 2, 8)]
        );
        // From inside a line: it keeps its number and start.
        assert_eq!(
            hits(text, (10, text.len() as u64, 2, 8), "x"),
            vec![(11, 2, 8)]
        );
        // Up to a byte: the rest is not searched.
        assert_eq!(hits(text, (0, 5, 0, 0), "x"), vec![(3, 0, 0)]);
    }

    #[test]
    fn a_line_longer_than_a_chunk_is_searched_whole_once() {
        let line = format!("{}needle{}", "a".repeat(CHUNK + 10), "b".repeat(CHUNK));
        let text = format!("x\n{line}\nneedle\n");
        let found = hits(&text, (0, text.len() as u64, 0, 0), "needle");
        assert_eq!(
            found,
            vec![
                (2 + CHUNK as u64 + 10, 1, 2),
                (2 + line.len() as u64 + 1, 2, 2 + line.len() as u64 + 1)
            ]
        );
    }

    #[test]
    fn a_line_longer_than_the_piece_size_finds_every_match_once() {
        let line = "needle ".repeat(MAX_LINE / 7 * 2 + 3);
        let text = format!("{line}\n");
        let n = hits(&text, (0, text.len() as u64, 0, 0), "needle").len();
        assert_eq!(n, MAX_LINE / 7 * 2 + 3);
    }

    #[test]
    fn a_cancelled_scan_stops() {
        let vfs = MemFs::new();
        vfs.put_str("/f.txt", b"x\n").expect("file");
        let uri = VfsUri::parse("/f.txt").expect("uri");
        let re = Regex::new("x").expect("re");
        assert!(!scan(
            &vfs,
            &uri,
            (0, 2, 0, 0),
            (&re, false),
            &AtomicBool::new(true),
            &mut |_| {}
        ));
    }
}
