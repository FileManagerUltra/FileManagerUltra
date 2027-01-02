//! Phone panes refresh by themselves (change `add-phone-backend`, task 4.5).
//!
//! Every phone folder a visible Files pane shows is checked in the background on the `mtp`
//! lane: at the remote refresh interval, and at once when the phone reports a change.
//! [`MtpFs::check`](fm_fs_mtp::MtpFs::check) keeps a check to one short request while
//! nothing changed. A phone answers one request at a time, so checks stay away while a file
//! job uses the phone, and the pause after a check grows with the time it took.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use fm_vfs::{Entry, FmError, Scheme, VfsUri};

use crate::Session;
use crate::dircache::DirState;
use crate::jobs::{JobEvent, JobId, JobLane};

/// Checks use at most this fraction of the phone's time.
const SHARE: u32 = 10;
/// The pause after a failed check; it doubles with every further failure.
const RETRY: Duration = Duration::from_secs(30);
const RETRY_MAX: Duration = Duration::from_secs(600);
/// After a phone reports a change, the check waits this long for the rest of it (one photo
/// is several reports).
const SETTLE: Duration = Duration::from_millis(200);
/// Checks the phone's reports ask for use at most this fraction of its time.
const REPORTED_SHARE: u32 = 2;
/// A check faster than this is repeated at once when the window regains focus.
const QUICK: Duration = Duration::from_millis(500);

/// A finished check: its outcome and how long the phone took.
/// A pane whose phone cannot be read yet tries again this soon: the user is changing that on
/// the phone and watches the pane. A slow try is followed by as long a rest.
const WAITING: Duration = Duration::from_secs(1);

type Checked = (Result<Arc<[Entry]>, FmError>, Duration);

#[derive(Clone, Copy, Debug)]
struct Plan {
    due: Instant,
    /// The last check's end and duration.
    ended: Instant,
    took: Duration,
    /// The phone reported a change then, and no check has started since.
    reported: Option<Instant>,
    failures: u32,
}

impl Plan {
    fn new(now: Instant, interval: Duration) -> Self {
        Self {
            due: now + interval,
            ended: now,
            took: Duration::ZERO,
            reported: None,
            failures: 0,
        }
    }

    /// When the next check starts.
    fn next(&self) -> Instant {
        match self.reported {
            Some(at) if self.failures == 0 => {
                let rested = self.ended + self.took.saturating_mul(REPORTED_SHARE);
                self.due.min((at + SETTLE).max(rested))
            }
            _ => self.due,
        }
    }
}

/// Checks planned and running.
#[derive(Debug, Default)]
pub(crate) struct PhoneRefresh {
    /// The phone folders on show.
    plans: HashMap<VfsUri, Plan>,
    running: HashMap<JobId, VfsUri>,
    inbox: Arc<Mutex<HashMap<JobId, Checked>>>,
    /// Listings under way, each with the flag that stops it.
    pub(crate) reads: HashMap<JobId, Arc<AtomicBool>>,
}

impl PhoneRefresh {
    pub(crate) fn is_busy(&self) -> bool {
        !self.running.is_empty()
    }
}

/// A failed listing that is asked for again by itself: the phone only has to be unlocked,
/// set to File transfer, connected again or let go by another program.
fn waits_for_phone(state: &DirState) -> bool {
    matches!(state, DirState::Failed { message, .. } if fm_fs_mtp::opens_later(message))
}

/// The pause after a check that took `took`, the `failures`th failure in a row.
fn pause(interval: Duration, took: Duration, failures: u32) -> Duration {
    let pause = interval.max(took.saturating_mul(SHARE));
    match failures.checked_sub(1) {
        Some(n) => pause.max(RETRY.saturating_mul(1 << n.min(8)).min(RETRY_MAX)),
        None => pause,
    }
}

impl Session {
    /// The phone folders visible Files panes show.
    pub(crate) fn shown_phone_folders(&self) -> Vec<VfsUri> {
        let panes = match self.layout.maximized {
            Some(p) => vec![p],
            None => self.layout.panes(),
        };
        let mut uris: Vec<VfsUri> = Vec::new();
        for id in panes {
            if let Some(st) = self.layout.state(id)
                && st.kind.is_files()
                && st.location.scheme() == Scheme::Mtp
                && !uris.contains(&st.location)
            {
                uris.push(st.location.clone());
            }
        }
        uris
    }

    /// Stop listing phone folders no pane is in any more while a pane waits for a folder asked
    /// for later. A tree that still shows such a folder asks again, now behind that one.
    fn leave_phone_folders(&mut self) {
        let reads = &self.reads;
        self.phone_refresh
            .reads
            .retain(|job, _| reads.contains_key(job));
        if self.phone_refresh.reads.len() < 2 {
            return;
        }
        let at: Vec<VfsUri> = self
            .layout
            .panes()
            .into_iter()
            .filter_map(|p| self.layout.state(p))
            .filter(|st| st.kind.is_files())
            .map(|st| st.location.clone())
            .collect();
        let on_phone = |uri: &VfsUri| uri.scheme() == Scheme::Mtp;
        let newest = self
            .inflight
            .iter()
            .filter(|(uri, _)| on_phone(uri) && at.contains(uri))
            .map(|(_, job)| *job)
            .max();
        let left: Vec<(VfsUri, JobId)> = self
            .inflight
            .iter()
            .filter(|(uri, job)| on_phone(uri) && !at.contains(uri) && Some(**job) < newest)
            .map(|(uri, job)| (uri.clone(), *job))
            .collect();
        for (uri, job) in left {
            if let Some(stop) = self.phone_refresh.reads.remove(&job) {
                stop.store(true, Ordering::Relaxed);
            }
            self.inflight.remove(&uri);
            self.reads.remove(&job);
            self.dirs.invalidate(&uri);
        }
    }

    /// Start the checks that are due.
    pub(crate) fn phone_tick(&mut self) {
        self.leave_phone_folders();
        let shown = self.shown_phone_folders();
        self.phone_refresh.plans.retain(|u, _| shown.contains(u));
        if shown.is_empty() {
            return;
        }
        let Some(mtp) = self.backends.mtp().cloned() else {
            return;
        };
        let now = Instant::now();
        let interval = self.prefs.remote_poll();
        for key in mtp.take_changed() {
            for (uri, plan) in &mut self.phone_refresh.plans {
                if uri.mtp_device() == Some(key.as_str()) {
                    plan.reported.get_or_insert(now);
                }
            }
        }
        for uri in shown {
            let state = self.dirs.state(&uri);
            if !state.is_ready() && (!waits_for_phone(&state) || self.volumes.blocks(&uri)) {
                // Read anew by the user, or unplugged: its plan starts over.
                self.phone_refresh.plans.remove(&uri);
                continue;
            }
            let plan = *self
                .phone_refresh
                .plans
                .entry(uri.clone())
                .or_insert_with(|| {
                    Plan::new(now, if state.is_ready() { interval } else { WAITING })
                });
            if now < plan.next()
                || self.phone_refresh.running.values().any(|u| *u == uri)
                || self.scans_paused(&uri)
                || self.volumes.blocks(&uri)
                || uri.mtp_device().is_none_or(|key| mtp.is_released(key))
            {
                continue;
            }
            let (fs, target) = (Arc::clone(&mtp), uri.clone());
            let inbox = Arc::clone(&self.phone_refresh.inbox);
            let traffic = self.contents.summaries.traffic().clone();
            let job = self.jobs.submit(JobLane::Mtp, move |ctx| {
                let started = Instant::now();
                let found = fs
                    .check(&target, &|| traffic.user_waits(&target))
                    .map(Arc::from);
                inbox
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .insert(ctx.id(), (found, started.elapsed()));
                Ok(())
            });
            if let Some(plan) = self.phone_refresh.plans.get_mut(&uri) {
                plan.reported = None;
            }
            self.phone_refresh.running.insert(job, uri);
        }
    }

    /// Apply a finished check; `true` when `ev` was one.
    pub(crate) fn finish_phone_check(&mut self, ev: &JobEvent) -> bool {
        let id = ev.job_id();
        let Some(uri) = self.phone_refresh.running.remove(&id) else {
            return false;
        };
        let staged = self
            .phone_refresh
            .inbox
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&id);
        let (result, took) = staged.unwrap_or((Err(FmError::Cancelled), Duration::ZERO));
        let state = self.dirs.state(&uri);
        let waiting = waits_for_phone(&state);
        let failed = match result {
            // The phone is ready: read it the usual way.
            Ok(_) if waiting => {
                self.forget_waiting_folders(&uri);
                self.reread_phone(uri.clone());
                false
            }
            Ok(entries) => {
                if self.dirs.refresh(&uri, entries).is_some() {
                    self.after_read(&uri);
                }
                false
            }
            // Deleted on the phone: show that instead of a listing of nothing.
            Err(FmError::NotFound(_)) if state.is_ready() || waiting => {
                self.reread_phone(uri.clone());
                false
            }
            // It gave way to the user and goes on next time.
            Err(FmError::Cancelled) => false,
            // Still not ready is no failure. Say so when it now waits for something else
            // (File transfer was chosen, but the phone is locked); a phone that is gone for
            // a moment keeps its message.
            Err(err) if waiting && fm_fs_mtp::opens_later(&err.to_string()) => {
                let now = err.to_string();
                let same = matches!(&state, DirState::Failed { message, .. } if *message == now);
                if !same && !fm_fs_mtp::says_disconnected(&now) {
                    self.dirs.set_failed(&uri, now);
                    self.after_read(&uri);
                }
                false
            }
            // Any other error leaves the pane as it is: Devices notices a phone that is gone.
            Err(_) => true,
        };
        let interval = self.prefs.remote_poll();
        if let Some(plan) = self.phone_refresh.plans.get_mut(&uri) {
            plan.failures = if failed { plan.failures + 1 } else { 0 };
            plan.took = took;
            plan.ended = Instant::now();
            plan.due = plan.ended
                + if waiting && plan.failures == 0 {
                    WAITING.max(took)
                } else {
                    pause(interval, took, plan.failures)
                };
        }
        true
    }

    /// The phone of `uri` is ready: the folders its trees could not read are read again.
    fn forget_waiting_folders(&mut self, uri: &VfsUri) {
        let folders: Vec<VfsUri> = self
            .layout
            .states
            .values()
            .flat_map(|st| st.tree.expanded())
            .filter(|u| u.mtp_device().is_some() && u.mtp_device() == uri.mtp_device())
            .filter(|u| waits_for_phone(&self.dirs.state(u)))
            .cloned()
            .collect();
        for folder in &folders {
            self.dirs.invalidate(folder);
        }
    }

    fn reread_phone(&mut self, uri: VfsUri) {
        if let Err(err) = self.refresh_read(uri) {
            self.notice = Some(err.to_string());
        }
    }

    /// The window regained focus: check the phone folders on show now, except those that
    /// are slow or failing.
    pub fn refresh_phone_panes(&mut self) {
        let now = Instant::now();
        for plan in self.phone_refresh.plans.values_mut() {
            if plan.failures == 0 && plan.took < QUICK {
                plan.due = plan.due.min(now);
            }
        }
    }

    /// When the app must call [`Session::poll`] for the next check, if a phone is on show.
    pub fn phone_refresh_wake(&self) -> Option<Duration> {
        let next = self.phone_refresh.plans.values().map(Plan::next).min()?;
        // An overdue check waits for a file job or the running check: look now and then.
        Some(match next.saturating_duration_since(Instant::now()) {
            Duration::ZERO => Duration::from_millis(250),
            left => left,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slow_and_failing_checks_wait_longer() {
        let s = Duration::from_secs;
        assert_eq!(pause(s(5), Duration::from_millis(20), 0), s(5));
        assert_eq!(pause(s(5), s(6), 0), s(60));
        assert_eq!(pause(s(5), s(0), 1), s(30));
        assert_eq!(pause(s(5), s(0), 2), s(60));
        assert_eq!(pause(s(5), s(0), u32::MAX), RETRY_MAX);
    }

    #[test]
    fn a_report_brings_the_next_check_forward() {
        let (now, s) = (Instant::now(), Duration::from_secs);
        let mut p = Plan::new(now, s(5));
        assert_eq!(p.next(), now + s(5));
        p.reported = Some(now);
        assert_eq!(p.next(), now + SETTLE);
        // A slow folder rests first, and a failing phone is not pressed.
        p.took = s(2);
        assert_eq!(p.next(), now + s(4));
        p.failures = 1;
        assert_eq!(p.next(), now + s(5));
    }

    #[test]
    fn a_file_job_on_the_phone_goes_first() {
        use fm_fs_mtp::fake::FakeDevice;
        use fm_fs_mtp::session::Transport;

        let dev = FakeDevice::new();
        dev.add_file(0, "a.jpg", b"a");
        let mut s = Session::new().expect("session");
        let fake = dev.clone();
        s.backends
            .register_mtp(Arc::new(fm_fs_mtp::MtpFs::with_transport(Box::new(
                move |_| Ok(Box::new(fake.transport()) as Box<dyn Transport>),
            ))));
        let at = VfsUri::mtp_root(&fm_fs_mtp::device_key("18d1-4ee1-TEST"))
            .and_then(|r| r.with_path("/Internal shared storage"))
            .expect("uri");
        let pane = s.layout.focused();
        s.layout.state_mut(pane).expect("pane").navigate(at.clone());
        s.ensure_read(at.clone()).expect("read");
        let run = |s: &mut Session, until: &dyn Fn(&Session) -> bool| {
            let end = Instant::now() + Duration::from_secs(1);
            while !until(s) && Instant::now() < end {
                s.poll();
                std::thread::sleep(Duration::from_millis(2));
            }
        };
        run(&mut s, &|s| s.dirs.state(&at).is_ready());
        s.poll();
        dev.clear_ops();
        let job = s
            .contents
            .summaries
            .traffic()
            .job(std::slice::from_ref(&at));
        s.refresh_phone_panes();
        run(&mut s, &|_| false);
        assert!(dev.ops().is_empty(), "checked during a copy");
        drop(job);
        run(&mut s, &|_| !dev.ops().is_empty());
        assert!(!dev.ops().is_empty(), "checked after it");
    }
}
