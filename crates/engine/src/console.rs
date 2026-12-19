//! The Console: a complete, append-only, in-memory record of what the app did (file jobs,
//! sync runs, remote connections, git). It is for the curious: the Activity panel stays the
//! place for things that need attention.
//!
//! The engine alone appends (from job events, sync reports and backend results), always, so
//! the panel shows history when it opens. Recording costs one short entry per *finished*
//! operation: progress ticks and directory reads are never logged and per-item detail is
//! capped. Every entry is redacted at the single entry point, [`ConsoleLog::push`].

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use fm_vfs::FmError;

/// The oldest entries are dropped beyond this many.
pub const MAX_ENTRIES: usize = 20_000;
/// Longer one-line texts are cut.
pub const MAX_TEXT_CHARS: usize = 1_000;
/// Longer detail is cut.
pub const MAX_DETAIL_BYTES: usize = 64 * 1024;
/// Items listed in the detail of one run; the rest is summarised as a count.
pub const MAX_DETAIL_ITEMS: usize = 200;
/// The ceiling of a run's detail with its failures. Failures are never left out for the
/// caps above; this only guards memory against a runaway list (some 300 000 failed paths).
pub const MAX_REPORT_DETAIL_BYTES: usize = 32 * 1024 * 1024;
/// A running job's entry keeps growing line by line (every file it handled) up to this.
pub const MAX_LIVE_DETAIL_BYTES: usize = 512 * 1024;
/// The longest filter text.
pub const MAX_FILTER_CHARS: usize = 200;
const TRUNCATED: &str = "… [truncated]";

/// Where an entry comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Source {
    Job,
    Sync,
    Sftp,
    Smb,
    Local,
    Git,
    Phone,
    /// Finding hosts on the local network (the Network folder's discovery).
    Network,
    App,
}

impl Source {
    pub const ALL: [Source; 9] = [
        Source::Job,
        Source::Sync,
        Source::Sftp,
        Source::Smb,
        Source::Local,
        Source::Git,
        Source::Phone,
        Source::Network,
        Source::App,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Source::Job => "job",
            Source::Sync => "sync",
            Source::Sftp => "sftp",
            Source::Smb => "smb",
            Source::Local => "local",
            Source::Git => "git",
            Source::Phone => "phone",
            Source::Network => "network",
            Source::App => "app",
        }
    }

    pub fn parse(text: &str) -> Option<Source> {
        Source::ALL.into_iter().find(|s| s.as_str() == text)
    }
}

/// How serious an entry is; ordered, so a filter can ask for "warnings and worse".
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Level {
    /// Protocol-level detail for advanced users (handshakes, requests).
    Debug,
    Info,
    Warn,
    Error,
}

impl Level {
    pub const ALL: [Level; 4] = [Level::Debug, Level::Info, Level::Warn, Level::Error];

    pub fn as_str(self) -> &'static str {
        match self {
            Level::Debug => "debug",
            Level::Info => "info",
            Level::Warn => "warn",
            Level::Error => "error",
        }
    }

    pub fn parse(text: &str) -> Option<Level> {
        Level::ALL.into_iter().find(|l| l.as_str() == text)
    }
}

#[derive(Debug, Clone)]
pub struct Entry {
    /// Increases with every entry, never reused (survives `clear`).
    pub id: u64,
    pub at: jiff::Timestamp,
    pub source: Source,
    pub level: Level,
    pub text: String,
    pub detail: Option<String>,
    /// A growing detail reached [`MAX_LIVE_DETAIL_BYTES`]; later lines are only counted.
    pub detail_full: bool,
}

impl Entry {
    /// The entry as plain text: a header line and the detail indented below it.
    pub fn to_text(&self, tz: &jiff::tz::TimeZone) -> String {
        let at = self
            .at
            .to_zoned_datetime(tz.clone())
            .strftime("%Y-%m-%d %H:%M:%S%.3f");
        let mut out = format!(
            "{at} [{}] {}: {}",
            self.level.as_str(),
            self.source.as_str(),
            self.text
        );
        if let Some(detail) = &self.detail {
            for line in detail.lines() {
                out.push_str("\n    ");
                out.push_str(line);
            }
        }
        out
    }
}

/// Which entries the panel lists.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Filter {
    /// `None`: every source.
    pub source: Option<Source>,
    /// Entries below this level are hidden.
    pub min_level: Option<Level>,
    /// Case-insensitive; matches the text and the detail. Empty: everything.
    pub text: String,
    text_lc: String,
}

impl Filter {
    pub fn set_text(&mut self, text: &str) {
        self.text = text.to_string();
        self.text_lc = text.to_lowercase();
    }

    pub fn is_default(&self) -> bool {
        self.source.is_none() && self.min_level.is_none() && self.text.is_empty()
    }

    pub fn matches(&self, e: &Entry) -> bool {
        if self.source.is_some_and(|s| s != e.source) {
            return false;
        }
        if self.min_level.is_some_and(|l| e.level < l) {
            return false;
        }
        self.text_lc.is_empty()
            || e.text.to_lowercase().contains(&self.text_lc)
            || e.detail
                .as_ref()
                .is_some_and(|d| d.to_lowercase().contains(&self.text_lc))
    }
}

/// Builds the detail of one run: every failure, then the first [`MAX_DETAIL_ITEMS`] other
/// lines, then a count of the rest.
#[derive(Debug, Default)]
pub struct DetailBuilder {
    buf: String,
    kept: usize,
    total: usize,
    /// Bytes taken by failure lines, which the caps do not count.
    failure_bytes: usize,
}

impl DetailBuilder {
    /// A failure: always kept, whatever the caps (push failures before other lines).
    pub fn push_failure(&mut self, line: &str) {
        let before = self.buf.len();
        if !self.buf.is_empty() {
            self.buf.push('\n');
        }
        self.buf.push_str(line);
        self.failure_bytes += self.buf.len() - before;
    }

    pub fn push_line(&mut self, line: &str) {
        self.total += 1;
        if self.kept < MAX_DETAIL_ITEMS
            && self.buf.len().saturating_sub(self.failure_bytes) < MAX_DETAIL_BYTES
        {
            if !self.buf.is_empty() {
                self.buf.push('\n');
            }
            self.buf.push_str(line);
            self.kept += 1;
        }
    }

    /// `None` when nothing was added.
    pub fn finish(mut self) -> Option<String> {
        if self.total > self.kept {
            self.buf
                .push_str(&format!("\n… and {} more", self.total - self.kept));
        }
        (!self.buf.is_empty() || self.total > 0).then_some(self.buf)
    }
}

/// Most trace lines waiting for the next poll; older ones are dropped first.
const MAX_PENDING_TRACE: usize = 5_000;

/// Protocol trace lines sent from worker threads, turned into entries by `poll`.
type TraceInbox = Arc<Mutex<VecDeque<(jiff::Timestamp, Source, Level, String, Option<String>)>>>;

/// Outcomes of `console.save` jobs, drained by `Session::poll`.
pub(crate) type SaveInbox = Arc<Mutex<Vec<(PathBuf, Result<(), String>)>>>;

#[derive(Debug)]
pub struct ConsoleLog {
    entries: VecDeque<Entry>,
    next_id: u64,
    /// Increases on every change, so views can tell an entry grew or was updated.
    rev: u64,
    /// Whether the bottom panel shows.
    pub open: bool,
    pub filter: Filter,
    /// Saves finished on a job lane: the path and the outcome, recorded by `poll`.
    pub(crate) saves: SaveInbox,
    trace: TraceInbox,
}

impl Default for ConsoleLog {
    fn default() -> Self {
        Self {
            entries: VecDeque::new(),
            next_id: 1,
            rev: 0,
            open: false,
            filter: Filter::default(),
            saves: Arc::default(),
            trace: Arc::default(),
        }
    }
}

impl ConsoleLog {
    /// Append an entry. The single entry point: text and detail are cut and redacted here,
    /// so no caller can forget to. Never blocks, never fails.
    pub fn push(&mut self, source: Source, level: Level, text: &str, detail: Option<String>) {
        self.push_at(jiff::Timestamp::now(), source, level, text, detail);
    }

    /// Like [`push`](Self::push) for a run's outcome built with [`DetailBuilder`]: its
    /// failures are kept whole (up to [`MAX_REPORT_DETAIL_BYTES`]).
    pub fn push_report(
        &mut self,
        source: Source,
        level: Level,
        text: &str,
        detail: Option<String>,
    ) {
        self.push_capped(
            jiff::Timestamp::now(),
            source,
            level,
            text,
            detail,
            MAX_REPORT_DETAIL_BYTES,
        );
    }

    /// Append an entry that will grow: returns its id for [`append_detail`] and
    /// [`finish_entry`]. `None` when the text was empty.
    ///
    /// [`append_detail`]: Self::append_detail
    /// [`finish_entry`]: Self::finish_entry
    pub fn begin(&mut self, source: Source, text: &str) -> Option<u64> {
        self.push_at(jiff::Timestamp::now(), source, Level::Info, text, None)
    }

    /// Add lines to the detail of an entry still in the log. Ignored when it is gone.
    pub fn append_detail(&mut self, id: u64, lines: &[String]) {
        let Some(index) = self.index_of(id) else {
            return;
        };
        let Some(entry) = self.entries.get_mut(index) else {
            return;
        };
        let detail = entry.detail.get_or_insert_with(String::new);
        for line in lines {
            if entry.detail_full {
                break;
            }
            if detail.len() >= MAX_LIVE_DETAIL_BYTES {
                detail.push('\n');
                detail.push_str(TRUNCATED);
                entry.detail_full = true;
                break;
            }
            let flat: String = line
                .chars()
                .take(MAX_TEXT_CHARS)
                .map(|c| if c.is_control() { ' ' } else { c })
                .collect();
            if !detail.is_empty() {
                detail.push('\n');
            }
            detail.push_str(&redact(&flat));
        }
        if entry.detail.as_deref().is_some_and(str::is_empty) {
            entry.detail = None;
        }
        self.rev = self.rev.wrapping_add(1);
    }

    /// The final text and level of a growing entry; `extra` is added to its detail.
    /// Returns false when the entry is gone (cleared or pushed out).
    pub fn finish_entry(
        &mut self,
        id: u64,
        level: Level,
        text: &str,
        extra: Option<String>,
    ) -> bool {
        let Some(index) = self.index_of(id) else {
            return false;
        };
        let Some(entry) = self.entries.get_mut(index) else {
            return false;
        };
        entry.level = level;
        entry.text = scrub(text, MAX_TEXT_CHARS, |s| {
            s.chars()
                .map(|c| if c.is_control() { ' ' } else { c })
                .collect()
        });
        if let Some(extra) = extra.filter(|d| !d.trim().is_empty()) {
            // A run's outcome: its failures are kept whole.
            let extra = scrub_bytes(&extra, MAX_REPORT_DETAIL_BYTES);
            match entry.detail.as_mut() {
                Some(detail) => {
                    detail.push('\n');
                    detail.push_str(&extra);
                }
                None => entry.detail = Some(extra),
            }
        }
        self.rev = self.rev.wrapping_add(1);
        true
    }

    fn index_of(&self, id: u64) -> Option<usize> {
        let first = self.entries.front()?.id;
        let index = usize::try_from(id.checked_sub(first)?).ok()?;
        self.entries
            .get(index)
            .filter(|e| e.id == id)
            .map(|_| index)
    }

    pub fn rev(&self) -> u64 {
        self.rev
    }

    /// `push` with an explicit time (fixed clocks in snapshot tests).
    pub fn push_at(
        &mut self,
        at: jiff::Timestamp,
        source: Source,
        level: Level,
        text: &str,
        detail: Option<String>,
    ) -> Option<u64> {
        self.push_capped(at, source, level, text, detail, MAX_DETAIL_BYTES)
    }

    fn push_capped(
        &mut self,
        at: jiff::Timestamp,
        source: Source,
        level: Level,
        text: &str,
        detail: Option<String>,
        max_detail: usize,
    ) -> Option<u64> {
        let text = scrub(text, MAX_TEXT_CHARS, |s| {
            s.chars()
                .map(|c| if c.is_control() { ' ' } else { c })
                .collect()
        });
        if text.trim().is_empty() {
            return None;
        }
        let detail = detail
            .filter(|d| !d.trim().is_empty())
            .map(|d| scrub_bytes(&d, max_detail));
        if self.entries.len() >= MAX_ENTRIES {
            self.entries.pop_front();
        }
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1);
        self.entries.push_back(Entry {
            id,
            at,
            source,
            level,
            text,
            detail,
            detail_full: false,
        });
        self.rev = self.rev.wrapping_add(1);
        Some(id)
    }

    pub fn info(&mut self, source: Source, text: &str) {
        self.push(source, Level::Info, text, None);
    }

    pub fn warn(&mut self, source: Source, text: &str) {
        self.push(source, Level::Warn, text, None);
    }

    pub fn error(&mut self, source: Source, text: &str) {
        self.push(source, Level::Error, text, None);
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The id the next entry gets; the UI compares it to follow new entries.
    pub fn next_id(&self) -> u64 {
        self.next_id
    }

    /// Oldest first.
    pub fn entries(&self) -> impl Iterator<Item = &Entry> {
        self.entries.iter()
    }

    /// Oldest first, only what the filter lets through.
    pub fn visible(&self) -> impl Iterator<Item = &Entry> {
        self.entries.iter().filter(|e| self.filter.matches(e))
    }

    pub fn get(&self, id: u64) -> Option<&Entry> {
        self.index_of(id).and_then(|i| self.entries.get(i))
    }

    pub fn clear(&mut self) {
        self.rev = self.rev.wrapping_add(1);
        self.entries.clear();
    }

    /// The entries as text, one block per entry.
    pub fn to_text<'a>(
        entries: impl Iterator<Item = &'a Entry>,
        tz: &jiff::tz::TimeZone,
    ) -> String {
        let mut out = String::new();
        for e in entries {
            out.push_str(&e.to_text(tz));
            out.push('\n');
        }
        out
    }

    /// A function that worker threads call with technical detail lines of `source`; they
    /// become `debug` entries at the next [`Self::drain_trace`]. Never blocks for long.
    pub fn trace_sink(&self, source: Source) -> impl Fn(String) + Send + Sync + 'static {
        let sink = self.sink(source);
        move |line| sink(Level::Debug, line)
    }

    /// Like [`Self::trace_sink`], for lines of any level (connections, errors).
    pub fn sink(&self, source: Source) -> impl Fn(Level, String) + Send + Sync + 'static {
        let sink = self.detail_sink(source);
        move |level, line| sink(level, line, None)
    }

    /// Like [`Self::sink`], for an entry with detail lines under its text.
    pub fn detail_sink(
        &self,
        source: Source,
    ) -> impl Fn(Level, String, Option<String>) + Send + Sync + 'static {
        let inbox = self.trace.clone();
        move |level, line, detail| {
            let mut queue = inbox.lock().unwrap_or_else(|p| p.into_inner());
            if queue.len() >= MAX_PENDING_TRACE {
                queue.pop_front();
            }
            queue.push_back((jiff::Timestamp::now(), source, level, line, detail));
        }
    }

    /// Turn the queued trace lines into entries (stamped when they were sent).
    pub(crate) fn drain_trace(&mut self) -> bool {
        let lines = std::mem::take(&mut *self.trace.lock().unwrap_or_else(|p| p.into_inner()));
        let changed = !lines.is_empty();
        for (at, source, level, line, detail) in lines {
            self.push_at(at, source, level, &line, detail);
        }
        changed
    }

    /// Record the outcome of finished saves.
    pub(crate) fn drain_saves(&mut self) -> bool {
        let done: Vec<_> = std::mem::take(
            &mut *self
                .saves
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()),
        );
        let changed = !done.is_empty();
        for (path, result) in done {
            match result {
                Ok(()) => self.info(
                    Source::App,
                    &format!("Saved the console to {}", path.display()),
                ),
                Err(err) => self.error(
                    Source::App,
                    &format!("Could not save the console to {}: {err}", path.display()),
                ),
            }
        }
        changed
    }
}

/// Cut `text` to `max` characters, then redact credentials. `prepare` runs first.
fn scrub(text: &str, max: usize, prepare: impl Fn(&str) -> String) -> String {
    let cut: String = text.chars().take(max).collect();
    let was_cut = cut.len() < text.len();
    let mut out = redact(&prepare(&cut));
    if was_cut || out.chars().count() > max {
        out = out.chars().take(max).collect();
        out.push_str(TRUNCATED);
    }
    out
}

/// Like [`scrub`] for multi-line detail, bounded by bytes on a character boundary.
fn scrub_bytes(text: &str, max: usize) -> String {
    let mut end = text.len().min(max);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let was_cut = end < text.len();
    let mut out = redact(text.get(..end).unwrap_or_default());
    if was_cut {
        out.push('\n');
        out.push_str(TRUNCATED);
    }
    out
}

/// Credentials in URLs and `key=value` pairs (shared with error text), plus whole
/// private-key blocks.
fn redact(text: &str) -> String {
    fm_vfs::redact::redact(&mask_private_keys(text))
}

fn mask_private_keys(text: &str) -> String {
    const BEGIN: &str = "-----BEGIN ";
    const END: &str = "-----END ";
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find(BEGIN) {
        let (head, tail) = rest.split_at(start);
        let block_is_key = tail
            .lines()
            .next()
            .is_some_and(|l| l.contains("PRIVATE KEY"));
        out.push_str(head);
        if !block_is_key {
            out.push_str(BEGIN);
            rest = tail.get(BEGIN.len()..).unwrap_or_default();
            continue;
        }
        out.push_str("***");
        // The block ends after its END line; an unterminated block hides the rest.
        rest = match tail.find(END) {
            Some(end) => {
                let after = tail.get(end..).unwrap_or_default();
                after.split_once('\n').map_or("", |(_, r)| r)
            }
            None => "",
        };
    }
    out.push_str(rest);
    out
}

// ---- filter commands' parameter parsing ----

/// Apply `{source?, level?, text?}` to `filter`; every key is validated before any change.
pub fn apply_filter_params(filter: &mut Filter, params: &serde_json::Value) -> Result<(), FmError> {
    let map = match params {
        serde_json::Value::Object(m) => m,
        serde_json::Value::Null => return Ok(()),
        _ => return Err(FmError::InvalidParams("params must be an object".into())),
    };
    let mut next = filter.clone();
    for (key, value) in map {
        match (key.as_str(), value) {
            ("source", serde_json::Value::Null) => next.source = None,
            ("source", serde_json::Value::String(s)) if s == "all" => next.source = None,
            ("source", serde_json::Value::String(s)) => {
                next.source = Some(Source::parse(s).ok_or_else(|| {
                    FmError::InvalidParams(format!("source: unknown source `{}`", short(s)))
                })?);
            }
            ("level", serde_json::Value::Null) => next.min_level = None,
            ("level", serde_json::Value::String(s)) if s == "all" => next.min_level = None,
            ("level", serde_json::Value::String(s)) => {
                next.min_level = Some(Level::parse(s).ok_or_else(|| {
                    FmError::InvalidParams(format!("level: unknown level `{}`", short(s)))
                })?);
            }
            ("text", serde_json::Value::Null) => next.set_text(""),
            ("text", serde_json::Value::String(s)) => {
                if s.chars().count() > MAX_FILTER_CHARS {
                    return Err(FmError::InvalidParams(format!(
                        "text: at most {MAX_FILTER_CHARS} characters"
                    )));
                }
                next.set_text(s);
            }
            ("source" | "level" | "text", _) => {
                return Err(FmError::InvalidParams(format!(
                    "{key}: a string is required"
                )));
            }
            _ => {
                return Err(FmError::InvalidParams(format!(
                    "unknown key `{}`",
                    short(key)
                )));
            }
        }
    }
    *filter = next;
    Ok(())
}

fn short(text: &str) -> String {
    text.chars().take(40).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn log() -> ConsoleLog {
        ConsoleLog::default()
    }

    #[test]
    fn keeps_only_the_newest_entries() {
        let mut l = log();
        for i in 0..MAX_ENTRIES + 10 {
            l.info(Source::Job, &format!("entry {i}"));
        }
        assert_eq!(l.len(), MAX_ENTRIES);
        assert_eq!(
            l.entries().next().map(|e| e.text.as_str()),
            Some("entry 10")
        );
        assert!(l.get(l.next_id() - 1).is_some());
        assert!(l.get(1).is_none());
    }

    #[test]
    fn ids_survive_clear() {
        let mut l = log();
        l.info(Source::App, "one");
        l.clear();
        l.info(Source::App, "two");
        assert_eq!(l.entries().next().map(|e| e.id), Some(2));
    }

    #[test]
    fn long_text_and_detail_are_cut_with_a_marker() {
        let mut l = log();
        l.push(
            Source::App,
            Level::Info,
            &"x".repeat(5_000),
            Some("y".repeat(200_000)),
        );
        let e = l.entries().next().expect("entry");
        assert!(e.text.ends_with(TRUNCATED));
        assert!(e.text.chars().count() <= MAX_TEXT_CHARS + TRUNCATED.chars().count());
        let detail = e.detail.as_deref().expect("detail");
        assert!(detail.ends_with(TRUNCATED));
        assert!(detail.len() <= MAX_DETAIL_BYTES + TRUNCATED.len() + 1);
    }

    #[test]
    fn multibyte_detail_is_cut_on_a_boundary() {
        let mut l = log();
        l.push(
            Source::App,
            Level::Info,
            "t",
            Some("é".repeat(MAX_DETAIL_BYTES)),
        );
        assert!(l.entries().next().and_then(|e| e.detail.as_ref()).is_some());
    }

    #[test]
    fn blank_text_is_not_recorded_and_control_characters_are_flattened() {
        let mut l = log();
        l.info(Source::App, "   ");
        assert!(l.is_empty());
        l.info(Source::App, "a\nb\u{1b}[31mc");
        assert_eq!(
            l.entries().next().map(|e| e.text.as_str()),
            Some("a b [31mc")
        );
    }

    #[test]
    fn credentials_never_reach_the_log() {
        let mut l = log();
        l.error(Source::Sftp, "connect to sftp://me:hunter2@host/ failed");
        l.push(
            Source::Smb,
            Level::Warn,
            "smb",
            Some("password=hunter2\ntoken: abc123 ok".into()),
        );
        l.push(
            Source::App,
            Level::Info,
            "key",
            Some(
                "before\n-----BEGIN OPENSSH PRIVATE KEY-----\nSECRETBYTES\n-----END OPENSSH PRIVATE KEY-----\nafter"
                    .into(),
            ),
        );
        l.info(
            Source::App,
            "-----BEGIN RSA PRIVATE KEY----- AAAA unterminated",
        );
        let all = dump(&l);
        for secret in ["hunter2", "abc123", "SECRETBYTES", "AAAA"] {
            assert!(!all.contains(secret), "{secret} leaked: {all}");
        }
        assert!(all.contains("sftp://me:") && all.contains("@host/"));
        assert!(all.contains("before") && all.contains("after"));
    }

    fn dump(l: &ConsoleLog) -> String {
        ConsoleLog::to_text(l.entries(), &jiff::tz::TimeZone::UTC)
    }

    #[test]
    fn detail_builder_caps_items_and_counts_the_rest() {
        let mut d = DetailBuilder::default();
        for i in 0..50_000 {
            d.push_line(&format!("copied f{i}"));
        }
        let text = d.finish().expect("detail");
        assert_eq!(text.lines().count(), MAX_DETAIL_ITEMS + 1);
        assert!(text.ends_with("… and 49800 more"));
        assert!(DetailBuilder::default().finish().is_none());
    }

    #[test]
    fn filter_by_source_level_and_text() {
        let mut l = log();
        l.error(Source::Git, "push failed");
        l.info(Source::Git, "status ok");
        l.push(
            Source::Job,
            Level::Error,
            "copy",
            Some("Report.PDF failed".into()),
        );
        l.filter.source = Some(Source::Git);
        l.filter.min_level = Some(Level::Error);
        assert_eq!(l.visible().count(), 1);
        l.filter = Filter::default();
        l.filter.set_text("report.pdf");
        assert_eq!(
            l.visible().map(|e| e.source).collect::<Vec<_>>(),
            [Source::Job]
        );
        let text = ConsoleLog::to_text(l.visible(), &jiff::tz::TimeZone::UTC);
        assert!(text.contains("[error] job: copy\n    Report.PDF failed"));
    }

    #[test]
    fn filter_params_validate_before_changing_anything() {
        let mut f = Filter::default();
        let bad = serde_json::json!({"source": "git", "level": "loud"});
        assert!(apply_filter_params(&mut f, &bad).is_err());
        assert!(f.is_default());
        assert!(apply_filter_params(&mut f, &serde_json::json!(null)).is_ok());
        for bad in [
            serde_json::json!([1]),
            serde_json::json!({"text": 5}),
            serde_json::json!({"text": "x".repeat(MAX_FILTER_CHARS + 1)}),
            serde_json::json!({"nope": 1}),
            serde_json::json!({"source": "kernel"}),
        ] {
            assert!(apply_filter_params(&mut f, &bad).is_err(), "{bad}");
        }
        let ok = serde_json::json!({"source": "git", "level": "error", "text": "Push"});
        apply_filter_params(&mut f, &ok).expect("valid");
        assert_eq!(
            (f.source, f.min_level),
            (Some(Source::Git), Some(Level::Error))
        );
        apply_filter_params(
            &mut f,
            &serde_json::json!({"source": "all", "level": null, "text": null}),
        )
        .expect("reset");
        assert!(f.is_default());
    }

    #[test]
    fn a_growing_entry_is_updated_in_place() {
        let mut log = ConsoleLog::default();
        let id = log.begin(Source::Job, "Copy: started").expect("id");
        let before = log.rev();
        log.append_detail(id, &["copied a".into(), "token=hunter2 b".into()]);
        assert_ne!(log.rev(), before);
        assert!(log.finish_entry(id, Level::Warn, "Copy: 1 failed", Some("failed c".into())));
        let e = log.get(id).expect("entry");
        assert_eq!(e.level, Level::Warn);
        let detail = e.detail.as_deref().expect("detail");
        assert!(detail.starts_with("copied a\n") && detail.ends_with("failed c"));
        assert!(!detail.contains("hunter2"));
        log.clear();
        assert!(!log.finish_entry(id, Level::Info, "x", None));
        log.append_detail(id, &["ignored".into()]);
        assert_eq!(log.len(), 0);
    }

    #[test]
    fn a_growing_entry_stops_at_its_cap() {
        let mut log = ConsoleLog::default();
        let id = log.begin(Source::Job, "Copy").expect("id");
        let line = "x".repeat(900);
        for _ in 0..1000 {
            log.append_detail(id, std::slice::from_ref(&line));
        }
        let detail = log
            .get(id)
            .and_then(|e| e.detail.as_deref())
            .expect("detail");
        assert!(detail.len() <= MAX_LIVE_DETAIL_BYTES + 2 * MAX_TEXT_CHARS);
        assert!(detail.ends_with(TRUNCATED));
    }

    #[test]
    fn trace_lines_become_debug_entries_with_their_own_time() {
        let mut l = ConsoleLog::default();
        let sink = l.trace_sink(Source::Sftp);
        std::thread::spawn(move || sink("SSH_FXP_LSTAT /x → ok password=hunter2 (3 ms)".into()))
            .join()
            .expect("thread");
        assert!(l.drain_trace());
        assert!(!l.drain_trace());
        let e = l.entries().next().expect("entry");
        assert_eq!((e.source, e.level), (Source::Sftp, Level::Debug));
        assert!(e.text.contains("SSH_FXP_LSTAT") && !e.text.contains("hunter2"));
        l.filter.min_level = Some(Level::Info);
        assert_eq!(l.visible().count(), 0);
    }

    #[test]
    fn phone_events_keep_their_level_and_can_be_filtered() {
        let mut l = ConsoleLog::default();
        let sink = l.sink(Source::Phone);
        sink(Level::Info, "Pixel 7: File transfer (MTP) connected".into());
        sink(Level::Error, "Pixel 7: connection lost".into());
        assert!(l.drain_trace());
        let got: Vec<_> = l.entries().map(|e| (e.source, e.level)).collect();
        assert_eq!(
            got,
            [(Source::Phone, Level::Info), (Source::Phone, Level::Error)]
        );
        let mut f = Filter::default();
        apply_filter_params(&mut f, &serde_json::json!({"source": "phone"})).expect("filter");
        assert_eq!(f.source, Some(Source::Phone));
    }
}
