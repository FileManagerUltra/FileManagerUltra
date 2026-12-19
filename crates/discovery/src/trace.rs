//! Discovery's own log: short lines about what each discovery path did, for the app's
//! Console. Nothing is formatted while no sink is set, and repeating reports (one per
//! round, every few seconds) are passed on only when they differ from the last one, so a
//! quiet network costs nothing.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

/// How much a line matters to the reader.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TraceLevel {
    /// Protocol detail (each announcement, interface changes).
    Debug,
    /// What discovery found or concluded.
    Info,
    Warn,
}

type Sink = dyn Fn(TraceLevel, String) + Send + Sync;

/// Where discovery lines go; cheap to clone, shared by every discovery thread.
#[derive(Clone, Default)]
pub struct Trace(Arc<Inner>);

#[derive(Default)]
struct Inner {
    sink: OnceLock<Box<Sink>>,
    /// The last line of each repeating report, by report name.
    last: Mutex<HashMap<&'static str, String>>,
}

impl std::fmt::Debug for Trace {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Trace")
            .field("set", &self.0.sink.get().is_some())
            .finish()
    }
}

/// Longest text passed on (a hostile network can name hosts at length). A probe's
/// report is one multi-line text: its first line is the summary.
const MAX_LINE_CHARS: usize = 16_000;

impl Trace {
    /// Send lines to `sink` from now on. Only the first sink set counts.
    pub fn set(&self, sink: impl Fn(TraceLevel, String) + Send + Sync + 'static) {
        let _ = self.0.sink.set(Box::new(sink));
    }

    /// Whether a sink is set: callers skip gathering detail when not.
    pub fn on(&self) -> bool {
        self.0.sink.get().is_some()
    }

    /// Pass on one line; `line` runs only when a sink is set.
    pub fn emit(&self, level: TraceLevel, line: impl FnOnce() -> String) {
        if let Some(sink) = self.0.sink.get() {
            sink(level, cap(line()));
        }
    }

    /// Pass on the latest line of the repeating report `report`, only when it differs
    /// from the one passed on before.
    pub fn changed(&self, report: &'static str, level: TraceLevel, line: impl FnOnce() -> String) {
        let Some(sink) = self.0.sink.get() else {
            return;
        };
        let line = cap(line());
        let fresh = match self.0.last.lock() {
            Ok(mut last) => last.insert(report, line.clone()).as_ref() != Some(&line),
            Err(_) => true,
        };
        if fresh {
            sink(level, line);
        }
    }

    /// Pass on every repeating report once more, even unchanged (a probe asked).
    pub fn forget(&self) {
        if let Ok(mut last) = self.0.last.lock() {
            last.clear();
        }
    }
}

fn cap(line: String) -> String {
    if line.chars().count() <= MAX_LINE_CHARS {
        return line;
    }
    let mut out: String = line.chars().take(MAX_LINE_CHARS).collect();
    out.push('…');
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) type Lines = Arc<Mutex<Vec<(TraceLevel, String)>>>;

    /// A trace that records its lines.
    pub(crate) fn recording() -> (Trace, Lines) {
        let t = Trace::default();
        let lines: Lines = Arc::default();
        let sink = lines.clone();
        t.set(move |level, line| sink.lock().unwrap().push((level, line)));
        (t, lines)
    }

    #[test]
    fn nothing_is_formatted_without_a_sink() {
        let t = Trace::default();
        assert!(!t.on());
        t.emit(TraceLevel::Info, || panic!("formatted without a sink"));
        t.changed("r", TraceLevel::Info, || panic!("formatted without a sink"));
    }

    #[test]
    fn repeating_reports_pass_only_when_they_change_or_after_forget() {
        let (t, lines) = recording();
        t.changed("round", TraceLevel::Info, || "a".into());
        t.changed("round", TraceLevel::Info, || "a".into());
        t.changed("other", TraceLevel::Info, || "a".into());
        t.changed("round", TraceLevel::Info, || "b".into());
        t.forget();
        t.changed("round", TraceLevel::Info, || "b".into());
        let got: Vec<String> = lines.lock().unwrap().iter().map(|l| l.1.clone()).collect();
        assert_eq!(got, ["a", "a", "b", "b"]);
    }

    #[test]
    fn long_lines_are_cut() {
        let (t, lines) = recording();
        t.emit(TraceLevel::Debug, || "x".repeat(MAX_LINE_CHARS + 5_000));
        let got = lines.lock().unwrap();
        assert_eq!(got[0].1.chars().count(), MAX_LINE_CHARS + 1);
    }
}
