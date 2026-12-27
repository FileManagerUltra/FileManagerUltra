//! Find for any view that shows text: the query and its limits, the search in the background,
//! which results are still current, and stepping through the matches. A view brings a
//! [`Source`]: its text, and where a match is in it. Matching never runs on the UI thread.

use std::fmt::Debug;
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crossbeam_channel::{Receiver, TryRecvError};
use fm_vfs::FmError;
use regex::{Regex, RegexBuilder};
use serde_json::Map;

use crate::Params;

/// Longest query, in characters.
pub const MAX_QUERY: usize = 1024;
/// Matches listed at a time; past them Find keeps counting, and Next/Previous fetch the next
/// or previous window, so every match is reachable.
pub const MAX_MATCHES: usize = 10_000;
/// Positions of the overview strip's match histogram.
pub const BUCKETS: usize = 1024;
/// Largest compiled pattern, in bytes.
const MAX_PATTERN: usize = 1 << 20;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Options {
    pub query: String,
    pub case_sensitive: bool,
    pub whole_word: bool,
    pub regex: bool,
}

/// The parameters of a find command as an object, checked. `set` allows the query and the
/// options besides `pane`; anything else is refused, never ignored.
pub(crate) fn checked(params: &Params, set: bool) -> Result<Option<&Map<String, Params>>, FmError> {
    if params.is_null() {
        return Ok(None);
    }
    let object = params
        .as_object()
        .ok_or_else(|| FmError::InvalidParams("expected an object".into()))?;
    for (key, value) in object {
        let valid = match key.as_str() {
            "pane" => value.as_u64().is_some(),
            "query" if set => value
                .as_str()
                .is_some_and(|q| q.len() <= MAX_QUERY * 4 && q.chars().count() <= MAX_QUERY),
            "case_sensitive" | "whole_word" | "regex" if set => value.is_boolean(),
            _ => false,
        };
        if !valid {
            return Err(FmError::InvalidParams(format!(
                "invalid find parameter: {key}"
            )));
        }
    }
    Ok(Some(object))
}

/// Characters of context kept on either side of a match, and of the whole word.
const WORD_SIDE: usize = 60;
const WORD_MAX: usize = 160;

/// The match at `range` of `text` with the rest of the word (or words) it is in, up to the
/// nearest blanks: what a screen reader says of it. Bounded, without control characters.
pub fn word_around(text: &str, range: Range<usize>) -> String {
    let end = range.end.max(range.start);
    let (Some(before), Some(found), Some(after)) = (
        text.get(..range.start),
        text.get(range.start..end),
        text.get(end..),
    ) else {
        return String::new();
    };
    let ink = |c: &char| !c.is_whitespace();
    let mut lead: Vec<char> = before
        .chars()
        .rev()
        .take(WORD_SIDE)
        .take_while(ink)
        .collect();
    lead.reverse();
    let tail = after.chars().take(WORD_SIDE).take_while(ink);
    let word: String = lead
        .into_iter()
        .chain(found.chars())
        .chain(tail)
        .take(WORD_MAX)
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .collect();
    fm_term::sanitize(word.trim())
}

/// The compiled query.
pub struct Pattern {
    re: Regex,
    text: String,
    case_sensitive: bool,
    pub whole_word: bool,
}

/// One line for the Find bar: the library's message also draws the pattern, the reason is last.
fn invalid(e: regex::Error) -> String {
    let text = e.to_string();
    let reason = text.lines().last().unwrap_or_default().trim();
    let reason = reason.strip_prefix("error: ").unwrap_or(reason);
    format!("Invalid search pattern: {reason}")
}

impl Pattern {
    fn new(options: &Options) -> Result<Self, String> {
        let text = if options.regex {
            options.query.clone()
        } else {
            regex::escape(&options.query)
        };
        let re = RegexBuilder::new(&text)
            .case_insensitive(!options.case_sensitive)
            .size_limit(MAX_PATTERN)
            .dfa_size_limit(MAX_PATTERN)
            .build()
            .map_err(invalid)?;
        Ok(Self {
            re,
            text,
            case_sensitive: options.case_sensitive,
            whole_word: options.whole_word,
        })
    }

    /// The non-empty matches in `text`, in order.
    pub fn matches<'h>(&'h self, text: &'h str) -> impl Iterator<Item = regex::Match<'h>> + 'h {
        fm_editor::find_matches(&self.re, text, self.whole_word)
    }

    /// The same pattern over bytes, for text read straight from a file.
    pub fn bytes(&self) -> Result<regex::bytes::Regex, String> {
        regex::bytes::RegexBuilder::new(&self.text)
            .case_insensitive(!self.case_sensitive)
            .size_limit(MAX_PATTERN)
            .dfa_size_limit(MAX_PATTERN)
            .build()
            .map_err(invalid)
    }
}

/// Text a view shows, as Find sees it. Cheap to clone (it goes to the search thread) and it
/// owns what it stands for, so [`Source::same`] can compare identities safely.
pub trait Source: Clone + Debug + Send + 'static {
    /// Where a match is.
    type Place: Debug + Send + Sync + 'static;
    /// What the view wants to know besides the matches; `()` for most.
    type Extra: Debug + Default + Send + Sync + 'static;

    /// Whether matches found in `other` are matches in this.
    fn same(&self, other: &Self) -> bool;

    /// Whether this is `older` with more output: what was found stays until this text is
    /// searched, the current match is kept (see [`Collector::mark`]) and nothing scrolls.
    fn continues(&self, _older: &Self) -> bool {
        false
    }

    /// Reports every match to `out` in order. Asks [`Collector::stopped`] at least once per
    /// 256 pieces of text, and returns when it says so.
    fn search(
        &self,
        pattern: &Pattern,
        out: &mut Collector<Self::Place, Self::Extra>,
    ) -> Result<(), String>;
}

#[derive(Debug)]
pub struct Matches<P, X = ()> {
    /// The listed window of matches, in order.
    pub hits: Vec<P>,
    /// [`word_around`] each of `hits`.
    pub words: Vec<String>,
    /// More matches exist than are listed.
    pub capped: bool,
    /// Index of `hits[0]` among all matches.
    pub first: usize,
    /// All matches in the text.
    pub total: usize,
    /// Matches per strip position over the rows; empty when the source has no rows.
    pub buckets: Vec<u32>,
    /// How many matches came before [`Collector::mark`] was last called: the last of them
    /// becomes the current one.
    pub marked: Option<usize>,
    pub extra: X,
}

impl<P, X: Default> Default for Matches<P, X> {
    fn default() -> Self {
        Self {
            hits: Vec::new(),
            words: Vec::new(),
            capped: false,
            first: 0,
            total: 0,
            buckets: Vec::new(),
            marked: None,
            extra: X::default(),
        }
    }
}

/// Gathers the matches of one window while counting all of them.
#[derive(Debug)]
pub struct Collector<P, X = ()> {
    skip: usize,
    rows: usize,
    stop: Arc<AtomicBool>,
    found: Matches<P, X>,
}

impl<P, X: Default> Collector<P, X> {
    fn new(skip: usize, stop: Arc<AtomicBool>) -> Self {
        Self {
            skip,
            rows: 0,
            stop,
            found: Matches {
                first: skip,
                ..Matches::default()
            },
        }
    }
}

impl<P, X> Collector<P, X> {
    /// The search is no longer wanted.
    pub fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    /// [`Self::stopped`] for a reader that runs while matches are reported.
    pub fn stop_flag(&self) -> Arc<AtomicBool> {
        self.stop.clone()
    }

    /// The text has `rows` rows: count the matches per strip position.
    pub fn over_rows(&mut self, rows: usize) {
        self.rows = rows;
        self.found.buckets = if rows > 0 {
            vec![0; BUCKETS]
        } else {
            Vec::new()
        };
    }

    /// A match in `row` (ignored without [`Self::over_rows`]), found at `at` of `text`.
    pub fn push(&mut self, row: usize, place: P, text: &str, at: Range<usize>) {
        let n = self.found.total;
        self.found.total += 1;
        if self.rows > 0
            && let Some(b) = self
                .found
                .buckets
                .get_mut(row.saturating_mul(BUCKETS) / self.rows)
        {
            *b = b.saturating_add(1);
        }
        if n < self.skip || self.found.hits.len() >= MAX_MATCHES {
            self.found.capped = true;
            return;
        }
        if self.found.hits.is_empty() {
            self.found.first = n;
        }
        self.found.hits.push(place);
        self.found.words.push(word_around(text, at));
    }

    /// A match the view cannot show as it is: counted, never listed.
    pub fn count_unlisted(&mut self) {
        self.found.total += 1;
        self.found.capped = true;
    }

    /// Makes the last match so far the current one; without a mark it is the first.
    pub fn mark(&mut self) {
        self.found.marked = Some(self.found.total);
    }

    /// Matches so far.
    pub fn total(&self) -> usize {
        self.found.total
    }

    pub fn extra(&mut self) -> &mut X {
        &mut self.found.extra
    }
}

/// Matches `skip..skip + MAX_MATCHES` of the search, with the count of all.
pub(crate) fn search<S: Source>(
    source: &S,
    options: &Options,
    skip: usize,
    stop: Arc<AtomicBool>,
) -> Result<Matches<S::Place, S::Extra>, String> {
    let pattern = Pattern::new(options)?;
    let mut out = Collector::new(skip, stop);
    source.search(&pattern, &mut out)?;
    Ok(out.found)
}

type Found<S> = Result<Matches<<S as Source>::Place, <S as Source>::Extra>, String>;

#[derive(Debug)]
struct Pending<S: Source> {
    source: S,
    options: Options,
    /// First match index of the window asked for.
    skip: usize,
    rx: Receiver<Found<S>>,
    stop: Arc<AtomicBool>,
}

impl<S: Source> Drop for Pending<S> {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Find in one view: what is asked, what is found and which match is current.
#[derive(Debug)]
pub struct Find<S: Source> {
    pub open: bool,
    pub options: Options,
    pub matches: Option<Arc<Matches<S::Place, S::Extra>>>,
    /// The current match's index in the listed window.
    pub current: usize,
    pub error: Option<String>,
    pub busy: bool,
    /// UI focus and reveal requests; each is handled once by the view's widgets.
    pub focus: u64,
    pub reveal: u64,
    source: Option<S>,
    searched: Options,
    pending: Option<Pending<S>>,
    /// A window of matches to fetch: `(first index, match to make current)`.
    window: Option<(usize, usize)>,
    /// A match that is not in the text yet; see [`Self::await_match`].
    awaited: Option<usize>,
    /// The text went on ([`Source::continues`]) and is not searched again yet.
    refresh: bool,
    /// The running search follows such a refresh: its result does not scroll the view.
    quiet: bool,
}

impl<S: Source> Default for Find<S> {
    fn default() -> Self {
        Self {
            open: false,
            options: Options::default(),
            matches: None,
            current: 0,
            error: None,
            busy: false,
            focus: 0,
            reveal: 0,
            source: None,
            searched: Options::default(),
            pending: None,
            window: None,
            awaited: None,
            refresh: false,
            quiet: false,
        }
    }
}

impl<S: Source> Find<S> {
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

    /// The listed matches, in order.
    pub fn hits(&self) -> &[S::Place] {
        self.matches.as_ref().map_or(&[], |m| m.hits.as_slice())
    }

    /// The current match, once the search is done.
    pub fn current_hit(&self) -> Option<&S::Place> {
        self.hits().get(self.current)
    }

    /// The current match with the word around it, see [`word_around`].
    pub fn current_word(&self) -> &str {
        self.matches
            .as_ref()
            .and_then(|m| m.words.get(self.current))
            .map_or("", String::as_str)
    }

    /// Whether there is a match to step to.
    pub fn can_step(&self) -> bool {
        self.open && !self.hits().is_empty()
    }

    pub(crate) fn show(&mut self) {
        self.open = true;
        self.focus = self.focus.wrapping_add(1);
    }

    pub(crate) fn close(&mut self) -> Result<(), FmError> {
        if !self.open {
            return Err(FmError::Unsupported("Find is not open"));
        }
        self.open = false;
        Ok(())
    }

    /// Takes the query and the options from [`checked`] parameters.
    pub(crate) fn set(&mut self, object: Option<&Map<String, Params>>) -> Result<(), FmError> {
        let object =
            object.ok_or_else(|| FmError::InvalidParams("expected search options".into()))?;
        let query = object
            .get("query")
            .and_then(Params::as_str)
            .ok_or_else(|| FmError::InvalidParams("query is required".into()))?;
        self.options.query = query.into();
        for (key, target) in [
            ("case_sensitive", &mut self.options.case_sensitive),
            ("whole_word", &mut self.options.whole_word),
            ("regex", &mut self.options.regex),
        ] {
            if let Some(value) = object.get(key).and_then(Params::as_bool) {
                *target = value;
            }
        }
        Ok(())
    }

    /// The index of the match after (or before) the current one, wrapping around.
    pub(crate) fn target(&self, backward: bool) -> Result<usize, FmError> {
        if !self.can_step() {
            return Err(FmError::Unsupported("no search matches"));
        }
        let total = self.total();
        let at = self.current_index();
        Ok(if backward {
            (at + total - 1) % total
        } else {
            (at + 1) % total
        })
    }

    /// Makes match `target` current, fetching the window that holds it if needed. No match
    /// before `lowest` can be listed.
    pub(crate) fn go(&mut self, target: usize, backward: bool, lowest: usize) {
        self.quiet = false;
        let (first, count) = self
            .matches
            .as_ref()
            .map_or((0, 0), |m| (m.first, m.hits.len()));
        if (first..first + count).contains(&target) {
            self.current = target - first;
            self.window = None;
            self.reveal = self.reveal.wrapping_add(1);
        } else {
            let skip = if backward {
                target.saturating_sub(MAX_MATCHES - 1).max(lowest)
            } else {
                target
            };
            self.window = Some((skip, target));
        }
    }

    pub(crate) fn step(&mut self, backward: bool) -> Result<(), FmError> {
        let target = self.target(backward)?;
        self.go(target, backward, 0);
        Ok(())
    }

    /// The view is loading other text to show match `target`: it becomes current once that
    /// text is here and searched.
    pub(crate) fn await_match(&mut self, target: usize) {
        self.awaited = Some(target);
    }

    /// First match of the window to search for now; `None` when nothing is missing.
    fn wanted(&self) -> Option<usize> {
        if !self.open
            || self.options.query.is_empty()
            || self.error.is_some()
            || self.source.is_none()
        {
            return None;
        }
        match (self.window, &self.matches) {
            (Some((skip, _)), _) => Some(skip),
            (None, None) => Some(0),
            (None, Some(m)) if self.refresh => Some(m.first),
            (None, Some(_)) => None,
        }
    }

    /// Call every frame with the text the view shows: takes a finished search, and starts
    /// one when the text or the query changed. At most one search runs per view.
    pub(crate) fn prepare(&mut self, source: Option<S>) {
        let same = self.searched == self.options
            && match (&self.source, &source) {
                (Some(old), Some(new)) => new.same(old),
                (None, None) => true,
                _ => false,
            };
        let grown = !same
            && self.searched == self.options
            && self.matches.is_some()
            && match (&self.source, &source) {
                (Some(old), Some(new)) => new.continues(old),
                _ => false,
            };
        self.source = source;
        if grown {
            self.refresh = true;
            self.quiet = self.window.is_none();
        } else if !same {
            (self.refresh, self.quiet) = (false, false);
            self.searched = self.options.clone();
            self.matches = None;
            self.error = None;
            self.current = 0;
            // Text loaded to go to a match: list the matches from that one on.
            self.window = self.awaited.take().map(|t| (t, t));
            self.reveal = self.reveal.wrapping_add(1);
        }
        self.receive();
        self.start();
        self.busy = self.pending.is_some() || self.awaited.is_some();
    }

    fn receive(&mut self) {
        let wanted = self.wanted();
        let Some(pending) = &self.pending else {
            return;
        };
        let current = wanted == Some(pending.skip)
            && pending.options == self.options
            && self
                .source
                .as_ref()
                .is_some_and(|s| s.same(&pending.source));
        if !current {
            // Stays stopped, also when the same search is wanted again before it ended.
            pending.stop.store(true, Ordering::Relaxed);
        }
        let stopped = pending.stop.load(Ordering::Relaxed);
        let result = match pending.rx.try_recv() {
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                Err("The search stopped; change the query to try again.".into())
            }
            Ok(result) => result,
        };
        self.pending = None;
        if stopped {
            return;
        }
        match result {
            Ok(matches) => {
                self.refresh = false;
                let asked = self.window.take().map(|(_, target)| target);
                let marked = matches.marked.map(|n| n.saturating_sub(1));
                if let Some(target) = asked.or(marked) {
                    let listed = matches.hits.len();
                    self.current = target
                        .saturating_sub(matches.first)
                        .min(listed.saturating_sub(1));
                    let inside = (matches.first..matches.first + listed).contains(&target);
                    if asked.is_none() && !inside && target < matches.total {
                        // List the matches around it instead.
                        self.window = Some((target.saturating_sub(MAX_MATCHES / 2), target));
                    }
                }
                self.matches = Some(Arc::new(matches));
            }
            Err(error) => self.error = Some(error),
        }
        if self.window.is_none() && !std::mem::take(&mut self.quiet) {
            self.reveal = self.reveal.wrapping_add(1);
        }
    }

    fn start(&mut self) {
        if self.pending.is_some() {
            return;
        }
        let (Some(skip), Some(source)) = (self.wanted(), self.source.clone()) else {
            return;
        };
        let options = self.options.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, rx) = crossbeam_channel::bounded(1);
        let (worker, asked, flag) = (source.clone(), options.clone(), stop.clone());
        let spawned = std::thread::Builder::new()
            .name("fm-find".into())
            .spawn(move || {
                let _ = tx.send(search(&worker, &asked, skip, flag));
            });
        match spawned {
            Ok(_) => {
                self.pending = Some(Pending {
                    source,
                    options,
                    skip,
                    rx,
                    stop,
                })
            }
            Err(e) => self.error = Some(format!("Cannot start the search: {e}")),
        }
    }
}

#[cfg(test)]
mod tests;
