//! Find in a Content pane: the `content.find.*` commands and its documents as a
//! [`crate::find::Source`], including the part of a large file the preview does not hold.

use std::{ops::Range, sync::Arc};

use fm_content::{
    Content, TextDoc,
    markdown::{Inline, MdBlock},
};
use fm_layout::PaneId;
use fm_vfs::FmError;

use crate::content_find_far::{FarHit, MAX_FAR};
use crate::{
    CommandSpec, Params, Session,
    content_cmds::{Body, ContentSlot},
    find::{Collector, Pattern, Source},
};

pub use crate::find::{BUCKETS, MAX_MATCHES, MAX_QUERY, Options};

/// PDF pages Find searches at most (text is extracted page by page first).
pub const MAX_PDF_FIND_PAGES: usize = 2_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    /// Text line, or Markdown paragraph/heading/code block/table cell in render order.
    pub segment: usize,
    pub bytes: Range<usize>,
}

/// Matches of a large file of which the preview holds a part.
#[derive(Debug)]
pub struct Part {
    /// Matches before the part, and in it (the rest are after).
    pub before: usize,
    pub inside: usize,
    /// Matches outside the part (before ones, then after ones), up to [`MAX_FAR`].
    pub far: Vec<FarHit>,
}

/// `extra` is set for a part of a large file only.
pub type Matches = crate::find::Matches<Hit, Option<Part>>;
type Out = Collector<Hit, Option<Part>>;
pub type Find = crate::find::Find<Document>;

/// What a Content pane shows, as Find searches it.
#[derive(Clone, Debug)]
pub struct Document {
    content: Arc<Content>,
    pretty: bool,
    /// Code blocks drawn as diagrams: they have no text to highlight.
    diagrams: Vec<usize>,
    far: Option<FarSource>,
}

/// The file behind a part of a large file, searched where the preview does not hold it.
#[derive(Clone)]
pub(crate) struct FarSource {
    pub vfs: Arc<dyn fm_vfs::Vfs>,
    pub uri: fm_vfs::VfsUri,
}

impl std::fmt::Debug for FarSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FarSource").finish_non_exhaustive()
    }
}

/// Matches in a part of a large file and, from the file itself, before and after it.
fn part_matches(
    doc: &TextDoc,
    pattern: &Pattern,
    source: &FarSource,
    out: &mut Out,
) -> Result<(), String> {
    use crate::content_find_far::scan;
    let re = pattern.bytes()?;
    let stop = out.stop_flag();
    let stopped = || "The search stopped before the end of the file.".to_string();
    let mut far = Vec::new();
    let mut hit = |h: FarHit| {
        out.count_unlisted();
        if far.len() < MAX_FAR {
            far.push(h);
        }
    };
    if !scan(
        &*source.vfs,
        &source.uri,
        (0, doc.start_byte, 0, 0),
        (&re, pattern.whole_word),
        &stop,
        &mut hit,
    ) {
        return Err(stopped());
    }
    let before = out.total();
    text_matches(doc, pattern, out);
    let inside = out.total() - before;
    // After the part: from where it ends, inside its last line unless it ended on one.
    let end = doc.start_byte + doc.held_bytes();
    let (line, line_start) = if doc.text().ends_with('\n') || doc.is_empty() {
        (doc.last_file_line(), end)
    } else {
        let last = doc.len() - 1;
        let mut row = last;
        while doc.is_continued(row) && row > 0 {
            row -= 1;
        }
        (
            doc.file_line_of(last),
            doc.start_byte + doc.row_start(row).unwrap_or(0) as u64,
        )
    };
    let mut hit = |h: FarHit| {
        out.count_unlisted();
        if far.len() < MAX_FAR {
            far.push(h);
        }
    };
    if !scan(
        &*source.vfs,
        &source.uri,
        (end, doc.total_bytes, line, line_start),
        (&re, pattern.whole_word),
        &stop,
        &mut hit,
    ) {
        return Err(stopped());
    }
    *out.extra() = Some(Part {
        before,
        inside,
        far,
    });
    Ok(())
}

/// Matches in a text document, searched line by line (a long line's rows together, so a match
/// across a row split is found), each placed at the row it starts in.
fn text_matches(doc: &TextDoc, pattern: &Pattern, out: &mut Out) {
    let rows = doc.len();
    let mut row = 0;
    while row < rows && !out.stopped() {
        let mut last = row;
        while doc.is_continued(last + 1) {
            last += 1;
        }
        let (Some(start), Some(last_start)) = (doc.row_start(row), doc.row_start(last)) else {
            break;
        };
        let end = last_start + doc.row(last).map_or(0, str::len);
        let line = doc.text().get(start..end).unwrap_or("");
        let mut at = row;
        for hit in pattern.matches(line) {
            let abs = start + hit.start();
            while at < last && doc.row_start(at + 1).is_some_and(|next| next <= abs) {
                at += 1;
            }
            let row_start = doc.row_start(at).unwrap_or(start);
            let row_len = doc.row(at).map_or(0, str::len);
            let from = abs - row_start;
            let to = (start + hit.end() - row_start).min(row_len).max(from);
            out.push(
                at,
                Hit {
                    segment: at,
                    bytes: from..to,
                },
                line,
                hit.range(),
            );
        }
        row = last + 1;
    }
}

/// What `options` finds in `doc`, for a text shown outside a Content pane.
pub(crate) fn text_hits(
    doc: &TextDoc,
    options: &Options,
    stop: Arc<std::sync::atomic::AtomicBool>,
) -> Result<Matches, String> {
    let source = Document {
        content: Arc::new(Content::Text(doc.clone())),
        pretty: false,
        diagrams: Vec::new(),
        far: None,
    };
    crate::find::search(&source, options, 0, stop)
}

pub fn searchable(p: &Content) -> bool {
    matches!(
        p,
        Content::Text(_) | Content::Structured(_) | Content::Markdown(_)
    ) || matches!(p, Content::Pdf(d) if d.document().is_some())
}

/// Whether `slot` shows text Find searches: a searchable preview, or a table's Source view.
pub fn slot_searchable(slot: &ContentSlot) -> bool {
    match slot.body() {
        Body::Static(p) => searchable(p.as_ref()),
        Body::Table(_) => slot.file().source,
        _ => false,
    }
}

/// The document Find searches in `slot`, see [`slot_searchable`]. A table's Source view is
/// its raw text, wrapped once as a text document.
fn find_document(slot: &mut ContentSlot) -> Option<Arc<Content>> {
    match slot.body() {
        Body::Static(p) if searchable(p) => Some(p.clone()),
        Body::Table(v) if slot.file().source => {
            let table = v.doc.clone();
            Some(slot.table_text(&table))
        }
        _ => None,
    }
}

pub fn available(s: &Session) -> bool {
    crate::diff_find_cmds::available(s)
        || s.content_slot(s.layout.focused())
            .is_some_and(|slot| matches!(slot.body(), Body::Log(_)) || slot_searchable(slot))
            && s.focused_kind() == Some(fm_layout::PaneKind::Content)
}

fn text_available(s: &Session) -> bool {
    crate::diff_find_cmds::available(s)
        || available(s)
            && s.content_slot(s.layout.focused())
                .is_some_and(slot_searchable)
}

fn can_navigate(s: &Session) -> bool {
    crate::diff_find_cmds::can_navigate(s)
        || text_available(s)
            && s.content_slot(s.layout.focused())
                .is_some_and(|slot| slot.find().can_step())
}

fn can_close(s: &Session) -> bool {
    crate::diff_find_cmds::can_close(s)
        || s.focused_kind() == Some(fm_layout::PaneKind::Content)
            && s.content_slot(s.layout.focused())
                .is_some_and(|slot| slot.find().open)
}

/// Code-block indices (as in `content.code.copy`) the preview draws as diagrams rather than
/// text: Mermaid blocks while the preference is on, except those that failed to draw or that
/// the user switched to their source. Find keeps their segment but reports no matches in them.
fn diagram_blocks(s: &Session, p: &Content, pretty: bool, as_source: &[usize]) -> Vec<usize> {
    let Content::Markdown(doc) = p else {
        return Vec::new();
    };
    if pretty || !s.prefs.content_mermaid {
        return Vec::new();
    }
    crate::md_diagrams::mermaid_blocks(&doc.blocks)
        .into_iter()
        .take(fm_content::mermaid::MAX_PER_DOCUMENT)
        .filter(|(index, source)| !as_source.contains(index) && !s.md_diagrams.has_failed(source))
        .map(|(index, _)| index)
        .collect()
}

fn segments(p: &Content, pretty: bool, diagrams: &[usize], visit: &mut impl FnMut(String)) {
    fn text(doc: &TextDoc, visit: &mut impl FnMut(String)) {
        for row in 0..doc.len() {
            visit(doc.row(row).unwrap_or_default().to_string());
        }
    }
    fn inlines(parts: &[Inline]) -> String {
        parts.iter().map(|part| part.text.as_str()).collect()
    }
    fn markdown(
        blocks: &[MdBlock],
        diagrams: &[usize],
        code_index: &mut usize,
        visit: &mut impl FnMut(String),
    ) {
        for block in blocks {
            match block {
                MdBlock::Heading(_, parts) | MdBlock::Para(parts) => visit(inlines(parts)),
                MdBlock::Code(code) => {
                    if diagrams.contains(code_index) {
                        visit(String::new());
                    } else {
                        visit(code.text.clone());
                    }
                    *code_index += 1;
                }
                MdBlock::List { items, .. } => {
                    for item in items {
                        markdown(&item.blocks, diagrams, code_index, visit);
                    }
                }
                MdBlock::Quote(blocks) | MdBlock::Centered(blocks) => {
                    markdown(blocks, diagrams, code_index, visit);
                }
                MdBlock::Table(table) => {
                    let header = (!table.headerless).then_some(&table.header);
                    for row in header.into_iter().chain(&table.rows) {
                        for column in 0..table.alignments.len().max(1) {
                            visit(inlines(row.get(column).map_or(&[], Vec::as_slice)));
                        }
                    }
                }
                MdBlock::Rule | MdBlock::Images(_) => {}
            }
        }
    }
    match p {
        Content::Text(doc) => text(doc, visit),
        Content::Structured(doc) => text(
            if pretty {
                doc.pretty.as_ref().unwrap_or(&doc.raw)
            } else {
                &doc.raw
            },
            visit,
        ),
        Content::Markdown(doc) if pretty => text(&doc.source, visit),
        Content::Markdown(doc) => markdown(&doc.blocks, diagrams, &mut 0, visit),
        Content::Pdf(doc) => {
            let pages = doc.document().map_or(0, |d| d.page_count());
            for page in 0..pages.min(MAX_PDF_FIND_PAGES) {
                visit(
                    doc.text
                        .get(page)
                        .map(|t| t.text.clone())
                        .unwrap_or_default(),
                );
            }
        }
        _ => {}
    }
}

/// The text document `p` shows, if it is one.
fn text_doc(p: &Content, pretty: bool) -> Option<&TextDoc> {
    match p {
        Content::Text(doc) => Some(doc),
        Content::Structured(doc) if pretty => Some(doc.pretty.as_ref().unwrap_or(&doc.raw)),
        Content::Structured(doc) => Some(&doc.raw),
        Content::Markdown(doc) if pretty => Some(&doc.source),
        _ => None,
    }
}

impl Source for Document {
    type Place = Hit;
    type Extra = Option<Part>;

    fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.content, &other.content)
            && self.pretty == other.pretty
            && self.diagrams == other.diagrams
    }

    fn search(&self, pattern: &Pattern, out: &mut Out) -> Result<(), String> {
        if let Some(doc) = text_doc(&self.content, self.pretty) {
            out.over_rows(doc.len());
            match self.far.as_ref().filter(|_| doc.is_part()) {
                Some(source) => part_matches(doc, pattern, source, out)?,
                None => text_matches(doc, pattern, out),
            }
            return Ok(());
        }
        let mut segment = 0;
        let mut any_text = false;
        segments(&self.content, self.pretty, &self.diagrams, &mut |text| {
            if out.stopped() {
                return;
            }
            any_text |= !text.trim().is_empty();
            for hit in pattern.matches(&text) {
                out.push(
                    segment,
                    Hit {
                        segment,
                        bytes: hit.range(),
                    },
                    &text,
                    hit.range(),
                );
            }
            segment += 1;
        });
        if matches!(&*self.content, Content::Pdf(_)) && !any_text && !out.stopped() {
            return Err(
                "This PDF has no searchable text. It may be a scanned image of pages.".into(),
            );
        }
        Ok(())
    }
}

/// Keeps the pane's search up to date with what it shows; called every frame.
pub fn prepare(s: &mut Session, pane: PaneId) {
    if !pdf_text_ready(s, pane) {
        if let Some(slot) = s.contents.slots.get_mut(&pane) {
            slot.find_mut().busy = true;
        }
        return;
    }
    prepare_ready(s, pane);
}

/// A PDF is searched once the text of its pages is extracted (on the PDF pool).
fn pdf_text_ready(s: &Session, pane: PaneId) -> bool {
    let Some(slot) = s.contents.slots.get(&pane) else {
        return true;
    };
    let Body::Static(p) = slot.body() else {
        return true;
    };
    let Content::Pdf(d) = &**p else {
        return true;
    };
    let Some(doc) = d.document() else {
        return true;
    };
    let f = slot.find();
    if !f.open || f.options.query.is_empty() || f.matches.is_some() || f.error.is_some() {
        return true;
    }
    let n = doc.page_count().min(MAX_PDF_FIND_PAGES);
    let mut ready = true;
    for page in 0..n {
        if !s.pdf.text_done(d.id, &d.text, page) {
            s.pdf.want_text(d.id, doc, &d.text, page);
            ready = false;
        }
    }
    ready
}

fn prepare_ready(s: &mut Session, pane: PaneId) {
    let far = far_source(s, pane).map(|(vfs, uri)| FarSource { vfs, uri });
    let diagrams = match s.contents.slots.get(&pane) {
        Some(slot) => match slot.body() {
            Body::Static(p) => diagram_blocks(
                s,
                p,
                slot.file().pretty || slot.file().source,
                slot.diagram_sources(),
            ),
            _ => Vec::new(),
        },
        None => return,
    };
    let Some(slot) = s.contents.slots.get_mut(&pane) else {
        return;
    };
    let pretty = slot.file().pretty || slot.file().source;
    let source = find_document(slot).map(|content| Document {
        content,
        pretty,
        diagrams,
        far,
    });
    slot.find_mut().prepare(source);
}

/// The file behind the pane's text, when it shows a part of a large file.
fn far_source(s: &Session, pane: PaneId) -> Option<(Arc<dyn fm_vfs::Vfs>, fm_vfs::VfsUri)> {
    let slot = s.contents.slots.get(&pane)?;
    let Body::Static(p) = slot.body() else {
        return None;
    };
    let doc = text_doc(p, slot.file().pretty || slot.file().source)?;
    if !doc.is_part() {
        return None;
    }
    let file = s.shown_file(pane).ok()?;
    Some((file.vfs, file.entry.uri))
}

/// Makes match `target` current, loading the part of a large file that holds it.
fn go_to(s: &mut Session, pane: PaneId, target: usize, backward: bool) -> Result<(), FmError> {
    let Some(slot) = s.contents.slots.get_mut(&pane) else {
        return Ok(());
    };
    let find = slot.find_mut();
    let matches = find.matches.clone();
    let part = matches.as_ref().and_then(|m| m.extra.as_ref());
    // Outside the part of the file held: load the part around the match.
    let far = part.and_then(|p| {
        if target < p.before {
            Some(target)
        } else {
            Some(p.before + target.checked_sub(p.before + p.inside)?)
        }
    });
    let Some(ix) = far else {
        find.go(target, backward, part.map_or(0, |p| p.before));
        return Ok(());
    };
    let hit = part.and_then(|p| p.far.get(ix)).ok_or(FmError::Unsupported(
        "too many matches outside the loaded part of the file to go to this one; narrow the search",
    ))?;
    find.await_match(target);
    s.load_text_part(pane, *hit)
}

/// A match of Find Files on its way to a Content pane: the file loads, Find searches it, then
/// the match becomes the current one.
#[derive(Debug)]
pub(crate) struct Coming {
    pub pane: PaneId,
    pub uri: fm_vfs::VfsUri,
    pub query: String,
    /// Which match, and where it is in the text.
    pub index: usize,
    pub hit: Option<Hit>,
    pub until: std::time::Instant,
    pub searching: bool,
}

impl Session {
    /// Called once a frame. Returns whether anything changed.
    pub(crate) fn pump_coming_match(&mut self) -> bool {
        let Some(mut coming) = self.coming_match.take() else {
            return false;
        };
        if std::time::Instant::now() > coming.until {
            return false;
        }
        let here = self
            .shown_file(coming.pane)
            .is_ok_and(|file| file.entry.uri == coming.uri);
        let slot = self.contents.slots.get_mut(&coming.pane);
        let Some(slot) = slot.filter(|slot| here && slot_searchable(slot)) else {
            self.coming_match = Some(coming);
            return false;
        };
        let find = slot.find_mut();
        if !coming.searching {
            // Open without taking the keyboard: the user may go on in Find Files.
            find.open = true;
            find.options = Options {
                query: coming.query.clone(),
                ..Options::default()
            };
            find.matches = None;
            coming.searching = true;
            self.coming_match = Some(coming);
            return true;
        }
        if !find.open || find.options.query != coming.query || find.error.is_some() {
            return false;
        }
        let Some(matches) = &find.matches else {
            self.coming_match = Some(coming);
            return false;
        };
        let Some(last) = matches.total.checked_sub(1) else {
            return false;
        };
        // Find knows upper and lower case beyond ASCII, so its count can differ.
        let place = matches
            .hits
            .iter()
            .position(|hit| Some(hit) == coming.hit.as_ref());
        let target = match place {
            Some(ix) if matches.extra.is_none() => matches.first + ix,
            _ => coming.index.min(last),
        };
        if let Err(e) = go_to(self, coming.pane, target, false) {
            self.notice = Some(e.to_string());
        }
        true
    }
}

fn change(s: &mut Session, params: &Params, mode: &str) -> Result<(), FmError> {
    let object = crate::find::checked(params, mode == "set")?;
    let pane = s.content_pane(params)?;
    if crate::diff_find_cmds::active(s, pane) {
        return crate::diff_find_cmds::change(s, pane, object, mode);
    }
    let slot = s
        .contents
        .slots
        .get_mut(&pane)
        .ok_or(FmError::Unsupported("no loaded content"))?;
    if mode != "close" && !matches!(slot.body(), Body::Log(_)) && !slot_searchable(slot) {
        return Err(FmError::Unsupported(
            "Find is available in text, structured, Markdown, PDF and log previews",
        ));
    }
    if matches!(slot.body(), Body::Log(_)) && !matches!(mode, "open" | "close") {
        return Err(FmError::Unsupported(
            "use the log record search and filters",
        ));
    }
    let find = slot.find_mut();
    match mode {
        "open" => find.show(),
        "close" => find.close()?,
        "set" => find.set(object)?,
        _ => {
            let backward = mode != "next";
            let target = find.target(backward)?;
            return go_to(s, pane, target, backward);
        }
    }
    Ok(())
}

pub fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec {
            id: "content.find.open",
            label: "Find in Content",
            menu: &["Content", "Find"],
            shortcut: Some("Ctrl+F"),
            params: "{pane?: number}",
            enabled: available,
            run: |s, p| change(s, p, "open"),
        },
        CommandSpec {
            id: "content.find.close",
            label: "Close Content Find",
            menu: &["Content", "Close Find"],
            shortcut: Some("Escape"),
            params: "{pane?: number}",
            enabled: can_close,
            run: |s, p| change(s, p, "close"),
        },
        CommandSpec {
            id: "content.find.set",
            label: "Set Content Find Options",
            menu: &["Content", "Find Options"],
            shortcut: None,
            params: "{pane?: number, query: string <=1024 characters, case_sensitive?: bool, whole_word?: bool, regex?: bool}",
            enabled: text_available,
            run: |s, p| change(s, p, "set"),
        },
        CommandSpec {
            id: "content.find.next",
            label: "Next Content Match",
            menu: &["Content", "Next Match"],
            shortcut: Some("F3"),
            params: "{pane?: number}",
            enabled: can_navigate,
            run: |s, p| change(s, p, "next"),
        },
        CommandSpec {
            id: "content.find.previous",
            label: "Previous Content Match",
            menu: &["Content", "Previous Match"],
            shortcut: Some("Shift+F3"),
            params: "{pane?: number}",
            enabled: can_navigate,
            run: |s, p| change(s, p, "previous"),
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use fm_content::{Class, Span};
    use serde_json::json;

    fn search(p: &Content, pretty: bool, options: &Options) -> Result<Matches, String> {
        search_skipping(p, pretty, &[], options)
    }

    fn search_skipping(
        p: &Content,
        pretty: bool,
        diagrams: &[usize],
        options: &Options,
    ) -> Result<Matches, String> {
        let document = Document {
            content: Arc::new(p.clone()),
            pretty,
            diagrams: diagrams.to_vec(),
            far: None,
        };
        crate::find::search(&document, options, 0, Arc::default())
    }

    fn text(lines: &[&str]) -> Content {
        Content::Text(TextDoc::from_lines(
            lines
                .iter()
                .map(|text| {
                    vec![Span {
                        text: (*text).into(),
                        class: Class::Plain,
                    }]
                })
                .collect(),
            "text",
            false,
            0,
        ))
    }

    fn session(p: Content) -> (Session, PaneId) {
        let mut s = Session::new().expect("session");
        let pane = s.layout.focused();
        s.layout.state_mut(pane).expect("pane").kind = fm_layout::PaneKind::Content;
        s.slot_fixture(pane).body(Body::Static(Arc::new(p)));
        (s, pane)
    }

    fn wait(s: &mut Session, pane: PaneId) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            prepare(s, pane);
            let find = s.content_slot(pane).expect("slot").find();
            if !find.busy {
                break;
            }
            assert!(std::time::Instant::now() < deadline, "search timed out");
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }

    #[test]
    fn matching_handles_unicode_case_words_regex_and_zero_width_patterns() {
        let p = text(&["Été été étés", "a.b axb", "猫 猫咪"]);
        let mut options = Options {
            query: "ÉTÉ".into(),
            ..Default::default()
        };
        assert_eq!(search(&p, false, &options).expect("search").hits.len(), 3);
        options.whole_word = true;
        assert_eq!(search(&p, false, &options).expect("words").hits.len(), 2);
        options.case_sensitive = true;
        assert!(search(&p, false, &options).expect("case").hits.is_empty());
        options = Options {
            query: "a.b".into(),
            ..Default::default()
        };
        assert_eq!(search(&p, false, &options).expect("literal").hits.len(), 1);
        options.regex = true;
        assert_eq!(search(&p, false, &options).expect("regex").hits.len(), 2);
        options.query = "^".into();
        assert!(
            search(&p, false, &options)
                .expect("zero width")
                .hits
                .is_empty()
        );
        options.query = "[".into();
        assert!(search(&p, false, &options).is_err());
        options = Options {
            query: "opts".into(),
            whole_word: true,
            ..Default::default()
        };
        let p2 = text(&["JAVA_OPTS=$OPTS OPTSX"]);
        assert_eq!(
            search(&p2, false, &options).expect("separators").hits,
            vec![
                Hit {
                    segment: 0,
                    bytes: 5..9
                },
                Hit {
                    segment: 0,
                    bytes: 11..15
                }
            ],
            "underscores and punctuation separate whole words"
        );
        options.query = "猫".into();
        options.regex = false;
        options.whole_word = true;
        assert_eq!(
            search(&p, false, &options).expect("unicode words").hits,
            vec![Hit {
                segment: 2,
                bytes: 0..3
            }]
        );
    }

    #[test]
    fn drawn_diagrams_keep_their_segment_but_have_no_matches() {
        let p = Content::Markdown(fm_content::markdown::MdDoc {
            blocks: fm_content::markdown::parse(
                "foo\n\n```mermaid\nflowchart LR\nfoo-->bar\n```\n\n```text\nfoo\n```\n\n```mermaid\nflowchart LR\n foo[[[ }}}\n```\n\nfoo",
            ),
            source: Default::default(),
            truncated: false,
            total_bytes: 0,
        });
        let options = Options {
            query: "foo".into(),
            ..Options::default()
        };
        let segments_of = |diagrams: &[usize]| -> Vec<usize> {
            search_skipping(&p, false, diagrams, &options)
                .expect("search")
                .hits
                .iter()
                .map(|hit| hit.segment)
                .collect()
        };
        assert_eq!(
            segments_of(&[]),
            [0, 1, 2, 3, 4],
            "off: every block is code"
        );
        assert_eq!(
            segments_of(&[0, 2]),
            [0, 2, 4],
            "same numbering, diagrams skipped"
        );

        let mut s = Session::new().expect("session");
        assert_eq!(diagram_blocks(&s, &p, false, &[]), [0, 2]);
        assert_eq!(diagram_blocks(&s, &p, false, &[2]), [0], "shown as source");
        assert!(
            diagram_blocks(&s, &p, true, &[]).is_empty(),
            "source view searches all"
        );
        s.prefs.content_mermaid = false;
        assert!(
            diagram_blocks(&s, &p, false, &[]).is_empty(),
            "preference off"
        );
    }

    #[test]
    fn markdown_segments_match_render_order_and_exclude_chrome() {
        let p = Content::Markdown(fm_content::markdown::MdDoc {
            blocks: fm_content::markdown::parse(
                "# **needle**\n\n> quoted needle\n\n- needle\n\n```needle\nneedle\n```\n\n| needle | other |\n| --- | --- |\n| cell | needle |\n",
            ),
            source: Default::default(),
            truncated: false,
            total_bytes: 0,
        });
        let hits = search(
            &p,
            false,
            &Options {
                query: "needle".into(),
                ..Default::default()
            },
        )
        .expect("markdown")
        .hits;
        assert_eq!(
            hits.iter().map(|hit| hit.segment).collect::<Vec<_>>(),
            vec![0, 1, 2, 3, 4, 7]
        );
        let joined = text(&["raw"]);
        let Content::Text(raw) = joined else {
            panic!("text")
        };
        let Content::Text(pretty) = text(&["pretty", "needle"]) else {
            panic!("text")
        };
        let p = Content::Structured(fm_content::StructDoc {
            format: fm_content::Format::Json,
            raw,
            pretty: Ok(pretty),
            pretty_note: None,
        });
        let options = Options {
            query: "needle".into(),
            ..Default::default()
        };
        assert!(search(&p, false, &options).expect("raw").hits.is_empty());
        assert_eq!(
            search(&p, true, &options).expect("pretty").hits[0].segment,
            1
        );
    }

    #[test]
    fn asynchronous_search_rejects_stale_results_wraps_and_is_pane_local() {
        let (mut s, pane) = session(text(&["old old"]));
        s.dispatch("content.find.open", &Params::Null)
            .expect("open");
        s.dispatch("content.find.set", &json!({"query": "old"}))
            .expect("query");
        prepare(&mut s, pane);
        s.slot_fixture(pane)
            .body(Body::Static(Arc::new(text(&["new", "new", "new"]))));
        s.dispatch("content.find.set", &json!({"query": "new"}))
            .expect("new query");
        wait(&mut s, pane);
        let find = s.content_slot(pane).expect("slot").find();
        assert_eq!(find.matches.as_ref().expect("matches").hits.len(), 3);
        assert_eq!(find.current, 0);
        s.dispatch("content.find.previous", &Params::Null)
            .expect("previous");
        assert_eq!(s.content_slot(pane).expect("slot").find().current, 2);
        s.dispatch("content.find.next", &Params::Null)
            .expect("next");
        assert_eq!(s.content_slot(pane).expect("slot").find().current, 0);
        let other = s
            .layout
            .split(pane, fm_layout::Axis::Horizontal, 0.5)
            .expect("split");
        s.layout.state_mut(other).expect("pane").kind = fm_layout::PaneKind::Content;
        s.slot_fixture(other)
            .body(Body::Static(Arc::new(text(&["other"]))));
        s.dispatch("content.find.open", &Params::Null)
            .expect("other open");
        assert!(
            s.content_slot(other)
                .expect("other")
                .find()
                .options
                .query
                .is_empty()
        );
        assert_eq!(
            s.content_slot(pane).expect("first").find().options.query,
            "new"
        );
        s.dispatch("content.find.close", &json!({"pane": pane}))
            .expect("close");
        assert!(!s.content_slot(pane).expect("first").find().open);
    }

    #[test]
    fn a_match_across_a_long_line_split_is_found() {
        let line = format!("{}needle{}", "a".repeat(3998), "b".repeat(100));
        let doc = Content::Text(TextDoc::build(line, &[], "txt", usize::MAX, false, 0));
        let options = Options {
            query: "needle".into(),
            ..Default::default()
        };
        let m = search(&doc, false, &options).expect("search");
        assert_eq!(m.total, 1, "the match straddles rows 0 and 1");
        assert_eq!(
            m.hits.first().map(|h| (h.segment, h.bytes.clone())),
            Some((0, 3998..4000))
        );
    }

    #[test]
    fn every_match_is_reachable_past_the_listed_window() {
        let n = MAX_MATCHES * 2 + 5;
        let lines: Vec<String> = (0..n).map(|i| format!("x{i}")).collect();
        let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
        let (mut s, pane) = session(text(&refs));
        s.dispatch("content.find.open", &Params::Null)
            .expect("open");
        s.dispatch("content.find.set", &json!({"query": "x"}))
            .expect("query");
        wait(&mut s, pane);
        let find = |s: &Session| {
            let f = s.content_slot(pane).expect("slot").find();
            (f.current_index(), f.total())
        };
        assert_eq!(find(&s), (0, n));
        let buckets: u32 = s
            .content_slot(pane)
            .and_then(|slot| slot.find().matches.as_ref())
            .map_or(0, |m| m.buckets.iter().sum());
        assert_eq!(buckets as usize, n, "the strip counts every match");
        // Previous from the first match wraps to the last, outside the first window.
        s.dispatch("content.find.previous", &Params::Null)
            .expect("previous");
        wait(&mut s, pane);
        assert_eq!(find(&s), (n - 1, n));
        let hit = |s: &Session| {
            let f = s.content_slot(pane).expect("slot").find();
            f.matches
                .as_ref()
                .and_then(|m| m.hits.get(f.current))
                .map(|h| h.segment)
        };
        assert_eq!(hit(&s), Some(n - 1));
        // Next wraps to the first again, then steps across a window boundary.
        s.dispatch("content.find.next", &Params::Null)
            .expect("next");
        wait(&mut s, pane);
        assert_eq!(find(&s).0, 0);
        for _ in 0..MAX_MATCHES {
            s.dispatch("content.find.next", &Params::Null)
                .expect("next");
            wait(&mut s, pane);
        }
        assert_eq!(find(&s).0, MAX_MATCHES);
        assert_eq!(hit(&s), Some(MAX_MATCHES));
    }

    #[test]
    fn malformed_parameters_errors_and_match_limits_are_explicit() {
        let (mut s, pane) = session(text(&["x"]));
        for id in [
            "content.find.open",
            "content.find.close",
            "content.find.set",
            "content.find.next",
            "content.find.previous",
        ] {
            for bad in [
                json!([]),
                json!("x"),
                json!({"pane": -1}),
                json!({"pane": 999999}),
                json!({"unknown": true}),
            ] {
                assert!(s.dispatch(id, &bad).is_err(), "{id}: {bad}");
            }
        }
        for bad in [
            json!({"query": 4}),
            json!({"query": "x".repeat(MAX_QUERY + 1)}),
            json!({"regex": 1}),
            json!({"whole_word": "yes"}),
            json!({"case_sensitive": null}),
        ] {
            assert!(s.dispatch("content.find.set", &bad).is_err());
        }
        s.dispatch("content.find.open", &Params::Null)
            .expect("open");
        s.dispatch("content.find.set", &json!({"query": "[", "regex": true}))
            .expect("pattern");
        wait(&mut s, pane);
        assert!(s.content_slot(pane).expect("slot").find().error.is_some());
        s.dispatch("content.find.set", &json!({"query": "x", "regex": false}))
            .expect("recover");
        wait(&mut s, pane);
        assert_eq!(
            s.content_slot(pane)
                .expect("slot")
                .find()
                .matches
                .as_ref()
                .expect("matches")
                .hits
                .len(),
            1
        );
        let result = search(
            &text(&[&"x".repeat(MAX_MATCHES + 1)]),
            false,
            &Options {
                query: "x".into(),
                ..Default::default()
            },
        )
        .expect("bounded");
        assert_eq!(result.hits.len(), MAX_MATCHES);
        assert!(result.capped);
        s.slot_fixture(pane)
            .body(Body::Static(Arc::new(Content::Error("unavailable".into()))));
        prepare(&mut s, pane);
        assert!(!s.command_enabled("content.find.open"));
        assert!(s.content_slot(pane).expect("slot").find().matches.is_none());
        assert!(s.dispatch("content.find.open", &Params::Null).is_err());
        assert!(s.dispatch("content.find.close", &Params::Null).is_ok());
    }
}
