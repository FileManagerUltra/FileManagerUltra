//! The file list of a drag, which may be known only some time after the drop: files on a
//! phone or server are copied to this computer first. Receivers that ask earlier wait.

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// Receivers kept waiting at once; a runaway one is refused.
const MAX_READERS: usize = 32;

/// Shared by the drag source, which asks, and the application, which answers. Clones are the
/// same answer.
#[derive(Clone)]
pub struct Answer(Arc<Shared>);

struct Shared {
    state: Mutex<State>,
    changed: Condvar,
    wake: Box<dyn Fn() + Send + Sync>,
}

#[derive(Default)]
struct State {
    /// The `text/uri-list`; empty: there is nothing to give.
    list: Option<Arc<str>>,
    answered: Option<Instant>,
    dropped: Option<Instant>,
    over: bool,
    readers: usize,
}

impl Answer {
    /// Files that are on this computer already.
    pub fn ready(list: String) -> Self {
        let answer = Self::later(|| {});
        answer.give(list);
        answer
    }

    /// Files that are made ready after the drop. `wake` is called, from another thread, when
    /// the drag was dropped or is over.
    pub fn later(wake: impl Fn() + Send + Sync + 'static) -> Self {
        Self(Arc::new(Shared {
            state: Mutex::default(),
            changed: Condvar::new(),
            wake: Box::new(wake),
        }))
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Answer everyone who asked and will ask. Only the first answer counts.
    pub fn give(&self, list: String) {
        let mut state = self.state();
        if state.list.is_none() {
            state.list = Some(list.into());
            state.answered = Some(Instant::now());
        }
        drop(state);
        self.0.changed.notify_all();
    }

    pub fn list(&self) -> Option<Arc<str>> {
        self.state().list.clone()
    }

    /// The user let go over a receiver.
    pub fn set_dropped(&self) {
        self.state().dropped.get_or_insert_with(Instant::now);
        (self.0.wake)();
    }

    pub fn is_dropped(&self) -> bool {
        self.state().dropped.is_some()
    }

    /// The drag source is gone: nobody will ask any more. Without a drop, whoever asked while
    /// the files hovered over it gets nothing.
    pub fn end(&self) {
        let mut state = self.state();
        state.over = true;
        let given_up = state.dropped.is_none();
        drop(state);
        if given_up {
            self.give(String::new());
        }
        (self.0.wake)();
    }

    pub fn is_over(&self) -> bool {
        self.state().over
    }

    /// Whether an answer would still reach anyone.
    pub fn is_wanted(&self) -> bool {
        let state = self.state();
        !state.over || state.readers > 0
    }

    /// How long the receiver has had both the drop and the answer.
    pub fn settled_for(&self) -> Option<Duration> {
        let state = self.state();
        Some(state.dropped?.max(state.answered?).elapsed())
    }

    /// Register a receiver that asked; `None` when too many are waiting.
    pub fn reader(&self) -> Option<Reader> {
        let mut state = self.state();
        if state.readers >= MAX_READERS {
            return None;
        }
        state.readers += 1;
        drop(state);
        Some(Reader(self.clone()))
    }
}

/// A receiver that is waiting for the answer.
pub struct Reader(Answer);

impl Reader {
    /// The answer, if it comes within `patience`.
    pub fn wait(&self, patience: Duration) -> Option<Arc<str>> {
        let state = self.0.state();
        let (state, _) = self
            .0
            .0
            .changed
            .wait_timeout_while(state, patience, |s| s.list.is_none())
            .unwrap_or_else(PoisonError::into_inner);
        state.list.clone()
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        let mut state = self.0.state();
        state.readers = state.readers.saturating_sub(1);
        let last = state.readers == 0 && state.over;
        drop(state);
        if last {
            (self.0.0.wake)();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LONG: Duration = Duration::from_secs(10);

    #[test]
    fn whoever_asked_before_the_drop_gets_the_answer_given_after_it() {
        let answer = Answer::later(|| {});
        let reader = answer.reader().expect("reader");
        assert!(reader.wait(Duration::from_millis(5)).is_none());
        let waiting = std::thread::spawn(move || reader.wait(LONG));
        answer.set_dropped();
        assert!(answer.is_dropped() && answer.settled_for().is_none());
        answer.give("file:///a\r\n".into());
        answer.give("file:///b\r\n".into());
        let got = waiting.join().expect("thread").expect("list");
        assert_eq!(&*got, "file:///a\r\n", "the first answer counts");
        assert!(answer.settled_for().is_some());
    }

    #[test]
    fn a_drag_given_up_answers_with_nothing() {
        let answer = Answer::later(|| {});
        let reader = answer.reader().expect("reader");
        answer.end();
        assert_eq!(reader.wait(LONG).as_deref(), Some(""));
        assert!(answer.is_over() && !answer.is_dropped());
    }

    #[test]
    fn an_answer_is_wanted_until_the_last_receiver_leaves() {
        let answer = Answer::later(|| {});
        answer.set_dropped();
        let reader = answer.reader().expect("reader");
        answer.end();
        assert!(answer.is_wanted() && answer.list().is_none());
        drop(reader);
        assert!(!answer.is_wanted());
        let all: Vec<_> = (0..40).map_while(|_| answer.reader()).collect();
        assert_eq!(all.len(), MAX_READERS);
    }
}
