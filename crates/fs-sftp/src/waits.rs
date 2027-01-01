//! Time limits that stand still while the user is answering a question.

use std::future::Future;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How much of a connection attempt was spent waiting for the user.
#[derive(Default)]
pub(crate) struct Waits(Mutex<State>);

#[derive(Default)]
struct State {
    total: Duration,
    since: Option<Instant>,
}

impl Waits {
    /// Count the time until the returned guard is dropped as waiting for the user.
    pub(crate) fn begin(&self) -> Waiting<'_> {
        if let Ok(mut s) = self.0.lock() {
            s.since = Some(Instant::now());
        }
        Waiting(self)
    }

    fn total(&self) -> Duration {
        self.0
            .lock()
            .map(|s| s.total + s.since.map_or(Duration::ZERO, |at| at.elapsed()))
            .unwrap_or_default()
    }

    /// Run `fut` for at most `limit`, not counting time spent waiting for the user. `None`
    /// when the limit passed.
    pub(crate) async fn limit<F: Future>(&self, limit: Duration, fut: F) -> Option<F::Output> {
        tokio::pin!(fut);
        let start = Instant::now();
        let before = self.total();
        loop {
            let waited = self.total().saturating_sub(before);
            let left = limit.saturating_sub(start.elapsed().saturating_sub(waited));
            if left.is_zero() {
                return None;
            }
            // Never shorter than this, or an open question with little time left would spin.
            let nap = left.max(Duration::from_millis(20));
            match tokio::time::timeout(nap, &mut fut).await {
                Ok(out) => return Some(out),
                Err(_) => continue,
            }
        }
    }
}

pub(crate) struct Waiting<'a>(&'a Waits);

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        if let Ok(mut s) = self.0.0.lock()
            && let Some(at) = s.since.take()
        {
            s.total += at.elapsed();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run<T>(fut: impl Future<Output = T>) -> T {
        tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap()
            .block_on(fut)
    }

    #[test]
    fn waiting_for_the_user_does_not_count() {
        let waits = Waits::default();
        let out = run(waits.limit(Duration::from_millis(150), async {
            let open = waits.begin();
            tokio::time::sleep(Duration::from_millis(400)).await;
            drop(open);
            7
        }));
        assert_eq!(out, Some(7));
    }

    #[test]
    fn other_time_does_count_also_after_a_question() {
        let waits = Waits::default();
        let started = Instant::now();
        let out = run(waits.limit(Duration::from_millis(150), async {
            let open = waits.begin();
            tokio::time::sleep(Duration::from_millis(200)).await;
            drop(open);
            tokio::time::sleep(Duration::from_secs(20)).await;
        }));
        assert_eq!(out, None);
        assert!(started.elapsed() < Duration::from_secs(5));
    }
}
