//! Connection events for the app's Console: a phone's File transfer (MTP) and fast
//! transfer (USB debugging) sessions opening, failing, being lost, reset or released.
//! Lines name the phone and never carry file contents or key material.
//!
//! One sink per process ([`set_log`]); without one, nothing is formatted.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex, PoisonError, RwLock};

/// How serious a line is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogLevel {
    Debug,
    Info,
    Warn,
    Error,
}

type Sink = Arc<dyn Fn(LogLevel, String) + Send + Sync>;

static SINK: RwLock<Option<Sink>> = RwLock::new(None);

/// Per phone: its name, and the last line sent for it (repeats are dropped).
#[derive(Default)]
struct Known {
    names: HashMap<String, String>,
    last: HashMap<String, (LogLevel, String)>,
}

static KNOWN: LazyLock<Mutex<Known>> = LazyLock::new(Mutex::default);

/// Most phones remembered; more are forgotten wholesale (keys come from USB descriptors).
const MAX_PHONES: usize = 64;
/// Longest phone name kept.
const MAX_NAME: usize = 64;

/// Send phone events to `sink` from now on (replacing an earlier one).
pub fn set_log(sink: impl Fn(LogLevel, String) + Send + Sync + 'static) {
    *SINK.write().unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(sink));
}

fn sink() -> Option<Sink> {
    SINK.read().unwrap_or_else(PoisonError::into_inner).clone()
}

/// Remember phone `key`'s display name for later lines.
pub(crate) fn name(key: &str, name: &str) {
    let name: String = name
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_NAME)
        .collect();
    let name = name.trim();
    if name.is_empty() {
        return;
    }
    let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
    if known.names.len() >= MAX_PHONES && !known.names.contains_key(key) {
        known.names.clear();
    }
    known.names.insert(key.to_owned(), name.to_owned());
}

/// Send a line about phone `key`; `text` runs only when somebody listens, and a line
/// equal to the previous one for that phone is dropped (a retry failing the same way).
pub(crate) fn phone(level: LogLevel, key: &str, text: impl FnOnce() -> String) {
    let Some(sink) = sink() else { return };
    let text = text();
    let line = {
        let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
        if known
            .last
            .get(key)
            .is_some_and(|(l, t)| *l == level && *t == text)
        {
            return;
        }
        if known.last.len() >= MAX_PHONES && !known.last.contains_key(key) {
            known.last.clear();
        }
        known.last.insert(key.to_owned(), (level, text.clone()));
        let short: String = key.chars().take(8).collect();
        match known.names.get(key) {
            Some(n) => format!("{n} ({short}): {text}"),
            None => format!("phone {short}: {text}"),
        }
    };
    sink(level, line);
}

pub(crate) fn info(key: &str, text: impl FnOnce() -> String) {
    phone(LogLevel::Info, key, text);
}

pub(crate) fn warn(key: &str, text: impl FnOnce() -> String) {
    phone(LogLevel::Warn, key, text);
}

pub(crate) fn error(key: &str, text: impl FnOnce() -> String) {
    phone(LogLevel::Error, key, text);
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Collect lines while `f` runs. Tests that log share the one sink, so they take turns.
    pub(crate) fn capture(f: impl FnOnce()) -> Vec<(LogLevel, String)> {
        static TURN: Mutex<()> = Mutex::new(());
        let _turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
        let lines = Arc::new(Mutex::new(Vec::new()));
        let into = Arc::clone(&lines);
        set_log(move |l, t| into.lock().unwrap().push((l, t)));
        KNOWN.lock().unwrap().last.clear();
        f();
        *SINK.write().unwrap() = None;
        lines.lock().unwrap().clone()
    }

    #[test]
    fn lines_name_the_phone_and_repeats_are_dropped() {
        let lines = capture(|| {
            name("abcdef0123456789", "Pixel\u{1b}[31m 7");
            error("abcdef0123456789", || "it failed".into());
            error("abcdef0123456789", || "it failed".into());
            info("abcdef0123456789", || "connected".into());
            info("ffff000011112222", || "connected".into());
        });
        assert_eq!(
            lines,
            vec![
                (LogLevel::Error, "Pixel[31m 7 (abcdef01): it failed".into()),
                (LogLevel::Info, "Pixel[31m 7 (abcdef01): connected".into()),
                (LogLevel::Info, "phone ffff0000: connected".into()),
            ]
        );
    }
}
