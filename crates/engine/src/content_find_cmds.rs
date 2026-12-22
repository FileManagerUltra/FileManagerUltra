//! Pane-local find over loaded documents. Matching never runs on the UI thread.

use std::{ops::Range, sync::Arc};

use crossbeam_channel::Receiver;
use fm_content::{
    Content, TextDoc,
    markdown::{Inline, MdBlock},
};
use fm_layout::PaneId;
use fm_vfs::FmError;
use regex::RegexBuilder;

use crate::content_find_far::{FarHit, MAX_FAR};
use crate::{
    CommandSpec, Params, Session,
    content_cmds::{Body, ContentSlot},
};

pub const MAX_QUERY: usize = 1024;
/// Matches listed at a time; past them Find keeps counting, and Next/Previous fetch the next
/// or previous window, so every match is reachable.
pub const MAX_MATCHES: usize = 10_000;
/// Positions of the overview strip's match histogram.
pub const BUCKETS: usize = 1024;
/// PDF pages Find searches at most (text is extracted page by page first).
pub const MAX_PDF_FIND_PAGES: usize = 2_000;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Options {
    pub query: String,
    pub case_sensitive: bool,
    pub whole_word: bool,
    pub regex: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    /// Text line, or Markdown paragraph/heading/code block/table cell in render order.
    pub segment: usize,
    pub bytes: Range<usize>,
}

#[derive(Debug, Default)]
pub struct Matches {
    /// The listed window of matches, in order.
    pub hits: Vec<Hit>,
    /// More matches exist than are listed.
    pub capped: bool,
    /// Index of `hits[0]` among all matches.
    pub first: usize,
    /// All matches in the document.
    pub total: usize,
    /// Matches per strip position over the document's rows (text documents; empty otherwise).
    pub buckets: Vec<u32>,
    /// Of a part of a large file: matches before the part, and in it (the rest are after).
    pub before: usize,
    pub inside: usize,
    /// Matches outside the part (before ones, then after ones), up to [`MAX_FAR`].
    pub far: Vec<FarHit>,
}

/// The file behind a part of a large file, searched where the preview does not hold it.
#[derive(Clone)]
pub(crate) struct FarSource {
    pub vfs: Arc<dyn fm_vfs::Vfs>,
    pub uri: fm_vfs::VfsUri,
    pub cancel: Arc<std::sync::atomic::AtomicBool>,
}

impl std::fmt::Debug for FarSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FarSource").finish_non_exhaustive()
    }
}

/// Gathers the matches of one window while counting all of them.
struct Collector {
    skip: usize,
    rows: usize,
    m: Matches,
}

impl Collector {
    fn new(skip: usize, rows: usize) -> Self {
        Self {
            skip,
            rows,
            m: Matches {
                first: skip,
                buckets: if rows > 0 {
                    vec![0; BUCKETS]
                } else {
                    Vec::new()
                },
                ..Matches::default()
            },
        }
    }

    fn push(&mut self, segment: usize, bytes: Range<usize>) {
        let n = self.m.total;
        self.m.total += 1;
        if self.rows > 0
            && let Some(b) = self.m.buckets.get_mut(segment * BUCKETS / self.rows.max(1))
        {
            *b = b.saturating_add(1);
        }
        if n >= self.skip {
            if self.m.hits.len() < MAX_MATCHES {
                if self.m.hits.is_empty() {
                    self.m.first = n;
                }
                self.m.hits.push(Hit { segment, bytes });
            } else {
                self.m.capped = true;
            }
        } else {
            self.m.capped = true;
        }
    }

    /// A match outside the held part: counted, and remembered up to [`MAX_FAR`].
    fn push_far(&mut self, hit: FarHit) {
        self.m.total += 1;
        self.m.capped = true;
        if self.m.far.len() < MAX_FAR {
            self.m.far.push(hit);
        }
    }

    fn done(mut self) -> Matches {
        // A whole document: every match is in it.
        if self.m.far.is_empty() && self.m.before == 0 && self.m.inside == 0 {
            self.m.inside = self.m.total;
        }
        self.m
    }
}

/// Matches in a part of a large file and, from the file itself, before and after it.
fn part_matches(
    doc: &TextDoc,
    re: &regex::Regex,
    pattern: &str,
    options: &Options,
    source: &FarSource,
    out: &mut Collector,
) -> Result<(), String> {
    use crate::content_find_far::scan;
    let bytes_re = regex::bytes::RegexBuilder::new(pattern)
        .case_insensitive(!options.case_sensitive)
        .size_limit(1 << 20)
        .dfa_size_limit(1 << 20)
        .build()
        .map_err(|e| format!("Invalid search pattern: {e}"))?;
    let stopped = || "The search stopped before the end of the file.".to_string();
    let mut far = |h: FarHit| out.push_far(h);
    if !scan(
        &*source.vfs,
        &source.uri,
        (0, doc.start_byte, 0, 0),
        (&bytes_re, options.whole_word),
        &source.cancel,
        &mut far,
    ) {
        return Err(stopped());
    }
    out.m.before = out.m.total;
    text_matches(doc, re, options.whole_word, out);
    out.m.inside = out.m.total - out.m.before;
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
    let mut far = |h: FarHit| out.push_far(h);
    if !scan(
        &*source.vfs,
        &source.uri,
        (end, doc.total_bytes, line, line_start),
        (&bytes_re, options.whole_word),
        &source.cancel,
        &mut far,
    ) {
        return Err(stopped());
    }
    Ok(())
}

/// Matches in a text document, searched line by line (a long line's rows together, so a match
/// across a row split is found), each placed at the row it starts in.
fn text_matches(doc: &TextDoc, re: &regex::Regex, whole_word: bool, out: &mut Collector) {
    let rows = doc.len();
    let mut row = 0;
    while row < rows {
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
        for hit in fm_editor::find_matches(re, line, whole_word) {
            let abs = start + hit.start();
            while at < last && doc.row_start(at + 1).is_some_and(|next| next <= abs) {
                at += 1;
            }
            let row_start = doc.row_start(at).unwrap_or(start);
            let row_len = doc.row(at).map_or(0, str::len);
            let from = abs - row_start;
            let to = (start + hit.end() - row_start).min(row_len).max(from);
            out.push(at, from..to);
        }
        row = last + 1;
    }
}

#[derive(Debug)]
struct Pending {
    document: Arc<Content>,
    pretty: bool,
    options: Options,
    diagrams: Vec<usize>,
    /// First match index of the window asked for.
    skip: usize,
    rx: Receiver<Result<Matches, String>>,
    /// Set when the search is no longer wanted: a scan of the file stops.
    cancel: Arc<std::sync::atomic::AtomicBool>,
}

impl Drop for Pending {
    fn drop(&mut self) {
        self.cancel
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

#[derive(Debug, Default)]
pub struct Find {
    pub open: bool,
    pub options: Options,
    pub matches: Option<Arc<Matches>>,
    pub current: usize,
    pub error: Option<String>,
    pub busy: bool,
    /// UI focus and reveal requests; each is handled once by the pane's widgets.
    pub focus: u64,
    pub reveal: u64,
    document: Option<Arc<Content>>,
    pretty: bool,
    /// Code blocks drawn as diagrams when the matches were computed.
    diagrams: Vec<usize>,
    searched: Options,
    pending: Option<Pending>,
    /// A window of matches to fetch: `(first index, match to make current)`.
    window: Option<(usize, usize)>,
    /// A match outside the held part of a large file, being loaded: made current once the
    /// part around it is shown and searched.
    goto: Option<usize>,
    /// A table's raw text (its Source view) as a text document, made once per table so
    /// Find sees the same document every frame: `(table identity, document)`.
    table_text: Option<(usize, Arc<Content>)>,
}

impl Find {
    /// The current match's index among all matches.
    pub fn current_index(&self) -> usize {
        self.matches.as_ref().map_or(0, |m| m.first) + self.current
    }

    /// All matches found (not only the listed window).
    pub fn total(&self) -> usize {
        self.matches
            .as_ref()
            .map_or(0, |m| m.total.max(m.hits.len()))
    }
}

pub fn searchable(p: &Content) -> bool {
    matches!(
        p,
        Content::Text(_) | Content::Structured(_) | Content::Markdown(_)
    ) || matches!(p, Content::Pdf(d) if d.document().is_some())
}

/// Whether `slot` shows text Find searches: a searchable preview, or a table's Source view.
pub fn slot_searchable(slot: &ContentSlot) -> bool {
    match &slot.body {
        Body::Static(p) => searchable(p.as_ref()),
        Body::Table(_) => slot.file.source,
        _ => false,
    }
}

/// The document Find searches in `slot`, see [`slot_searchable`]. A table's Source view is
/// its raw text, wrapped once as a text document.
fn find_document(slot: &mut ContentSlot) -> Option<Arc<Content>> {
    match &slot.body {
        Body::Static(p) if searchable(p) => Some(p.clone()),
        Body::Table(v) if slot.file.source => {
            let key = Arc::as_ptr(&v.doc) as usize;
            if let Some((k, doc)) = &slot.find.table_text
                && *k == key
            {
                return Some(doc.clone());
            }
            let doc = Arc::new(Content::Text(v.doc.raw.clone()));
            slot.find.table_text = Some((key, doc.clone()));
            Some(doc)
        }
        _ => None,
    }
}

pub fn available(s: &Session) -> bool {
    crate::diff_find_cmds::available(s)
        || s.content_slot(s.layout.focused())
            .is_some_and(|slot| matches!(&slot.body, Body::Log(_)) || slot_searchable(slot))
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
            && s.content_slot(s.layout.focused()).is_some_and(|slot| {
                slot.find.open
                    && slot
                        .find
                        .matches
                        .as_ref()
                        .is_some_and(|m| !m.hits.is_empty())
            })
}

fn can_close(s: &Session) -> bool {
    crate::diff_find_cmds::can_close(s)
        || s.focused_kind() == Some(fm_layout::PaneKind::Content)
            && s.content_slot(s.layout.focused())
                .is_some_and(|slot| slot.find.open)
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

#[cfg(test)]
fn search(p: &Content, pretty: bool, options: &Options) -> Result<Matches, String> {
    search_skipping(p, pretty, &[], options, 0, None)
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

/// Matches `skip..skip + MAX_MATCHES` of the search, with the total and histogram of all.
fn search_skipping(
    p: &Content,
    pretty: bool,
    diagrams: &[usize],
    options: &Options,
    skip: usize,
    far: Option<&FarSource>,
) -> Result<Matches, String> {
    let pattern = if options.regex {
        options.query.clone()
    } else {
        regex::escape(&options.query)
    };
    let re = RegexBuilder::new(&pattern)
        .case_insensitive(!options.case_sensitive)
        .size_limit(1 << 20)
        .dfa_size_limit(1 << 20)
        .build()
        .map_err(|e| format!("Invalid search pattern: {e}"))?;
    if let Some(doc) = text_doc(p, pretty) {
        let mut out = Collector::new(skip, doc.len());
        match far.filter(|_| doc.is_part()) {
            Some(source) => part_matches(doc, &re, &pattern, options, source, &mut out)?,
            None => text_matches(doc, &re, options.whole_word, &mut out),
        }
        return Ok(out.done());
    }
    let mut out = Collector::new(skip, 0);
    let mut segment = 0;
    let mut any_text = false;
    segments(p, pretty, diagrams, &mut |text| {
        any_text |= !text.trim().is_empty();
        for hit in fm_editor::find_matches(&re, &text, options.whole_word) {
            out.push(segment, hit.range());
        }
        segment += 1;
    });
    if let Content::Pdf(_) = p
        && !any_text
    {
        return Err("This PDF has no searchable text. It may be a scanned image of pages.".into());
    }
    Ok(out.done())
}

/// Poll/start at most one bounded search worker per pane; stale results are discarded.
pub fn prepare(s: &mut Session, pane: PaneId) {
    if !pdf_text_ready(s, pane) {
        if let Some(slot) = s.contents.slots.get_mut(&pane) {
            slot.find.busy = true;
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
    let Body::Static(p) = &slot.body else {
        return true;
    };
    let Content::Pdf(d) = &**p else {
        return true;
    };
    let Some(doc) = d.document() else {
        return true;
    };
    let f = &slot.find;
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
    let far = far_source(s, pane);
    let diagrams = match s.contents.slots.get(&pane) {
        Some(slot) => match &slot.body {
            Body::Static(p) => diagram_blocks(
                s,
                p,
                slot.file.pretty || slot.file.source,
                slot.diagram_sources(),
            ),
            _ => Vec::new(),
        },
        None => return,
    };
    let Some(slot) = s.contents.slots.get_mut(&pane) else {
        return;
    };
    let doc = find_document(slot);
    let doc = doc.as_ref();
    let find = &mut slot.find;
    let same = find.pretty == (slot.file.pretty || slot.file.source)
        && find.searched == find.options
        && find.diagrams == diagrams
        && match (&find.document, doc) {
            (Some(old), Some(new)) => Arc::ptr_eq(old, new),
            (None, None) => true,
            _ => false,
        };
    if !same {
        find.document = doc.cloned();
        find.pretty = slot.file.pretty || slot.file.source;
        find.searched = find.options.clone();
        find.diagrams = diagrams.clone();
        find.matches = None;
        find.error = None;
        find.current = 0;
        // A part loaded to go to a match: fetch the matches from that one on.
        find.window = find.goto.take().map(|t| (t, t));
        find.reveal = find.reveal.wrapping_add(1);
    }
    if let Some(pending) = &find.pending {
        match pending.rx.try_recv() {
            Ok(result) => {
                if doc.is_some_and(|doc| Arc::ptr_eq(doc, &pending.document))
                    && pending.pretty == (slot.file.pretty || slot.file.source)
                    && pending.options == find.options
                    && pending.diagrams == diagrams
                {
                    match result {
                        Ok(matches) => {
                            if let Some((skip, target)) = find.window
                                && skip == pending.skip
                            {
                                find.current = target
                                    .saturating_sub(matches.first)
                                    .min(matches.hits.len().saturating_sub(1));
                                find.window = None;
                            }
                            find.matches = Some(Arc::new(matches));
                        }
                        Err(error) => find.error = Some(error),
                    }
                    find.reveal = find.reveal.wrapping_add(1);
                }
                find.pending = None;
            }
            Err(crossbeam_channel::TryRecvError::Disconnected) => {
                find.pending = None;
                find.error =
                    Some("Content search worker stopped; change the query to retry.".into());
            }
            Err(crossbeam_channel::TryRecvError::Empty) => {}
        }
    }
    if find.open
        && !find.options.query.is_empty()
        && (find.matches.is_none() || find.window.is_some())
        && find.error.is_none()
        && find.pending.is_none()
        && let Some(document) = doc
    {
        let document = document.clone();
        let options = find.options.clone();
        let pretty = slot.file.pretty || slot.file.source;
        let skip = find.window.map_or(0, |(skip, _)| skip);
        let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let worker_far = far.map(|(vfs, uri)| FarSource {
            vfs,
            uri,
            cancel: cancel.clone(),
        });
        let (tx, rx) = crossbeam_channel::bounded(1);
        let worker_doc = document.clone();
        let worker_options = options.clone();
        let worker_diagrams = diagrams.clone();
        match std::thread::Builder::new()
            .name("fm-content-find".into())
            .spawn(move || {
                let _ = tx.send(search_skipping(
                    &worker_doc,
                    pretty,
                    &worker_diagrams,
                    &worker_options,
                    skip,
                    worker_far.as_ref(),
                ));
            }) {
            Ok(_) => {
                find.pending = Some(Pending {
                    document,
                    options,
                    pretty,
                    diagrams,
                    skip,
                    rx,
                    cancel,
                })
            }
            Err(error) => find.error = Some(format!("Cannot start content search: {error}")),
        }
    }
    find.busy = find.pending.is_some() || find.goto.is_some();
}

/// The file behind the pane's text, when it shows a part of a large file.
fn far_source(s: &Session, pane: PaneId) -> Option<(Arc<dyn fm_vfs::Vfs>, fm_vfs::VfsUri)> {
    let slot = s.contents.slots.get(&pane)?;
    let Body::Static(p) = &slot.body else {
        return None;
    };
    let doc = text_doc(p, slot.file.pretty || slot.file.source)?;
    if !doc.is_part() {
        return None;
    }
    let file = s.shown_file(pane).ok()?;
    Some((file.vfs, file.entry.uri))
}

fn change(s: &mut Session, params: &Params, mode: &str) -> Result<(), FmError> {
    let object = if params.is_null() {
        None
    } else {
        Some(
            params
                .as_object()
                .ok_or_else(|| FmError::InvalidParams("expected an object".into()))?,
        )
    };
    if let Some(object) = object {
        for (key, value) in object {
            let valid = match key.as_str() {
                "pane" => value.as_u64().is_some(),
                "query" if mode == "set" => value
                    .as_str()
                    .is_some_and(|q| q.len() <= MAX_QUERY * 4 && q.chars().count() <= MAX_QUERY),
                "case_sensitive" | "whole_word" | "regex" if mode == "set" => value.is_boolean(),
                _ => false,
            };
            if !valid {
                return Err(FmError::InvalidParams(format!(
                    "invalid content find parameter: {key}"
                )));
            }
        }
    }
    let pane = s.content_pane(params)?;
    if crate::diff_find_cmds::active(s, pane) {
        return crate::diff_find_cmds::change(s, pane, object, mode);
    }
    let slot = s
        .contents
        .slots
        .get_mut(&pane)
        .ok_or(FmError::Unsupported("no loaded content"))?;
    if mode != "close" && !matches!(&slot.body, Body::Log(_)) && !slot_searchable(slot) {
        return Err(FmError::Unsupported(
            "Find is available in text, structured, Markdown, PDF and log previews",
        ));
    }
    if matches!(&slot.body, Body::Log(_)) && !matches!(mode, "open" | "close") {
        return Err(FmError::Unsupported(
            "use the log record search and filters",
        ));
    }
    let mut load_part = None;
    let find = &mut slot.find;
    match mode {
        "open" => {
            find.open = true;
            find.focus = find.focus.wrapping_add(1);
        }
        "close" => {
            if !find.open {
                return Err(FmError::Unsupported("Content Find is not open"));
            }
            find.open = false;
        }
        "set" => {
            let object =
                object.ok_or_else(|| FmError::InvalidParams("expected search options".into()))?;
            let query = object
                .get("query")
                .and_then(Params::as_str)
                .ok_or_else(|| FmError::InvalidParams("query is required".into()))?;
            find.options.query = query.into();
            for (key, target) in [
                ("case_sensitive", &mut find.options.case_sensitive),
                ("whole_word", &mut find.options.whole_word),
                ("regex", &mut find.options.regex),
            ] {
                if let Some(value) = object.get(key).and_then(Params::as_bool) {
                    *target = value;
                }
            }
        }
        _ => {
            let (first, count) = find
                .matches
                .as_ref()
                .map_or((0, 0), |m| (m.first, m.hits.len()));
            if count == 0 || !find.open {
                return Err(FmError::Unsupported("no content search matches"));
            }
            let total = find.total();
            let at = find.current_index();
            let target = if mode == "next" {
                (at + 1) % total
            } else {
                (at + total - 1) % total
            };
            let (before, inside, far) = find.matches.as_ref().map_or((0, total, None), |m| {
                let far_ix = if target < m.before {
                    Some(target)
                } else {
                    target
                        .checked_sub(m.before + m.inside)
                        .map(|after| m.before + after)
                };
                (m.before, m.inside, far_ix.map(|i| m.far.get(i).copied()))
            });
            if (first..first + count).contains(&target) {
                find.current = target - first;
                find.reveal = find.reveal.wrapping_add(1);
            } else if let Some(far) = far.filter(|_| !(before..before + inside).contains(&target)) {
                // Outside the part of the file held: load the part around it.
                let Some(hit) = far else {
                    return Err(FmError::Unsupported(
                        "too many matches outside the loaded part of the file to go to this one; narrow the search",
                    ));
                };
                find.goto = Some(target);
                load_part = Some(hit);
            } else {
                // Past the listed window: fetch the window holding the target.
                let skip = if mode == "next" {
                    target
                } else {
                    target.saturating_sub(MAX_MATCHES - 1).max(before)
                };
                find.window = Some((skip, target));
            }
        }
    }
    if let Some(hit) = load_part {
        s.load_text_part(pane, hit)?;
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
    use crate::content_cmds::ContentSlot;
    use fm_content::{Class, Span};
    use serde_json::json;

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
        let mut slot = ContentSlot::new();
        slot.body = Body::Static(Arc::new(p));
        s.contents.slots.insert(pane, slot);
        (s, pane)
    }

    fn wait(s: &mut Session, pane: PaneId) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            prepare(s, pane);
            let find = &s.content_slot(pane).expect("slot").find;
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
            search_skipping(&p, false, diagrams, &options, 0, None)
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
        s.contents.slots.get_mut(&pane).expect("slot").body =
            Body::Static(Arc::new(text(&["new", "new", "new"])));
        s.dispatch("content.find.set", &json!({"query": "new"}))
            .expect("new query");
        wait(&mut s, pane);
        let find = &s.content_slot(pane).expect("slot").find;
        assert_eq!(find.matches.as_ref().expect("matches").hits.len(), 3);
        assert_eq!(find.current, 0);
        s.dispatch("content.find.previous", &Params::Null)
            .expect("previous");
        assert_eq!(s.content_slot(pane).expect("slot").find.current, 2);
        s.dispatch("content.find.next", &Params::Null)
            .expect("next");
        assert_eq!(s.content_slot(pane).expect("slot").find.current, 0);
        let other = s
            .layout
            .split(pane, fm_layout::Axis::Horizontal, 0.5)
            .expect("split");
        let mut slot = ContentSlot::new();
        slot.body = Body::Static(Arc::new(text(&["other"])));
        s.layout.state_mut(other).expect("pane").kind = fm_layout::PaneKind::Content;
        s.contents.slots.insert(other, slot);
        s.dispatch("content.find.open", &Params::Null)
            .expect("other open");
        assert!(
            s.content_slot(other)
                .expect("other")
                .find
                .options
                .query
                .is_empty()
        );
        assert_eq!(
            s.content_slot(pane).expect("first").find.options.query,
            "new"
        );
        s.dispatch("content.find.close", &json!({"pane": pane}))
            .expect("close");
        assert!(!s.content_slot(pane).expect("first").find.open);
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
            let f = &s.content_slot(pane).expect("slot").find;
            (f.current_index(), f.total())
        };
        assert_eq!(find(&s), (0, n));
        let buckets: u32 = s
            .content_slot(pane)
            .and_then(|slot| slot.find.matches.as_ref())
            .map_or(0, |m| m.buckets.iter().sum());
        assert_eq!(buckets as usize, n, "the strip counts every match");
        // Previous from the first match wraps to the last, outside the first window.
        s.dispatch("content.find.previous", &Params::Null)
            .expect("previous");
        wait(&mut s, pane);
        assert_eq!(find(&s), (n - 1, n));
        let hit = |s: &Session| {
            let f = &s.content_slot(pane).expect("slot").find;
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
        assert!(s.content_slot(pane).expect("slot").find.error.is_some());
        s.dispatch("content.find.set", &json!({"query": "x", "regex": false}))
            .expect("recover");
        wait(&mut s, pane);
        assert_eq!(
            s.content_slot(pane)
                .expect("slot")
                .find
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
        s.contents.slots.get_mut(&pane).expect("slot").body =
            Body::Static(Arc::new(Content::Error("unavailable".into())));
        prepare(&mut s, pane);
        assert!(!s.command_enabled("content.find.open"));
        assert!(s.content_slot(pane).expect("slot").find.matches.is_none());
        assert!(s.dispatch("content.find.open", &Params::Null).is_err());
        assert!(s.dispatch("content.find.close", &Params::Null).is_ok());
    }
}
