//! Dragging out on macOS. A receiver says where it wants each item of a phone or server;
//! requests that come together become one job that writes them there.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use eframe::egui;
use fm_dragout::Outcome;
use fm_engine::drag_out::Placement;
use fm_engine::fileops::OpState;
use fm_engine::{JobId, Session};
use fm_macout::{Drag, Item, OnRequest};
use fm_vfs::VfsUri;

use super::{count, stayed_behind};

/// Requests of one drop arrive one by one; this long after the last one they are all there.
const TOGETHER: Duration = Duration::from_millis(200);

pub struct MacDrag {
    /// The drag under way, and whether all its items are on this computer.
    drag: Option<(Drag, bool)>,
    asked: (Sender<Placement>, Receiver<Placement>),
    waiting: Vec<Placement>,
    last: Option<Instant>,
    /// Copies for receivers, with the number of items.
    jobs: Vec<(JobId, usize)>,
}

impl Default for MacDrag {
    fn default() -> Self {
        Self {
            drag: None,
            asked: channel(),
            waiting: Vec::new(),
            last: None,
            jobs: Vec::new(),
        }
    }
}

fn say(session: &mut Session, text: String) {
    session.info = Some((text, Instant::now()));
}

impl MacDrag {
    /// Begin dragging `sources`. Only items on this computer may be moved.
    pub fn start(
        &mut self,
        ctx: &egui::Context,
        sources: &[VfsUri],
        allow_move: bool,
        session: &Session,
    ) -> Result<(), String> {
        let promised = session.promise_files(sources).map_err(|e| e.to_string())?;
        let items: Vec<Item> = sources
            .iter()
            .zip(promised)
            .map(|(uri, item)| match uri.local_path_string() {
                Some(path) => Item::Local(path.into()),
                None => Item::Promise {
                    name: item.path.concat(),
                    folder: item.folder,
                },
            })
            .collect();
        let local = items.iter().all(|i| matches!(i, Item::Local(_)));
        let on_request = self.on_request(ctx, sources);
        let wake = ctx.clone();
        let drag = Drag::start(&items, allow_move && local, &on_request, move || {
            wake.request_repaint();
        })
        .map_err(|e| e.to_string())?;
        self.drag = Some((drag, local));
        Ok(())
    }

    fn on_request(&self, ctx: &egui::Context, sources: &[VfsUri]) -> OnRequest {
        let (sources, asked, ctx) = (sources.to_vec(), self.asked.0.clone(), ctx.clone());
        Arc::new(move |request| {
            // Whatever is not passed on tells the receiver that it failed.
            if let Some(source) = sources.get(request.item) {
                let written = request.written;
                let _ = asked.send(Placement {
                    source: source.clone(),
                    target: request.target,
                    placed: Box::new(move |result| written.done(result)),
                });
                ctx.request_repaint();
            }
        })
    }

    /// Call once per frame.
    pub fn follow(&mut self, ctx: &egui::Context, session: &mut Session) {
        if let Some((outcome, local)) = self
            .drag
            .as_ref()
            .and_then(|(d, l)| Some((d.outcome()?, *l)))
        {
            self.drag = None;
            if local && outcome == Outcome::Dropped {
                say(session, "Dropped files into another application".to_owned());
            }
        }
        for request in self.asked.1.try_iter() {
            self.waiting.push(request);
            self.last = Some(Instant::now());
        }
        if let Some(last) = self.last {
            let quiet = last.elapsed();
            if quiet < TOGETHER {
                ctx.request_repaint_after(TOGETHER.saturating_sub(quiet));
            } else {
                self.last = None;
                let items = std::mem::take(&mut self.waiting);
                let many = items.len();
                match session.place(items) {
                    Ok(id) => {
                        self.jobs.push((id, many));
                        say(
                            session,
                            format!("Copying {} for another application", count(many)),
                        );
                    }
                    Err(err) => session.notice = Some(err.to_string()),
                }
            }
        }
        self.jobs.retain(|(id, many)| {
            let Some(job) = session.fileops.get(*id) else {
                return false;
            };
            let failed = job.summary.as_ref().and_then(|s| s.failed.first()).cloned();
            let skipped = job.summary.as_ref().map_or(0, |s| s.skipped);
            match job.state.clone() {
                OpState::Running | OpState::Waiting => return true,
                OpState::Cancelled => {}
                OpState::Failed(why) => {
                    session.notice = Some(format!("Not everything was handed over: {why}"));
                }
                OpState::Finished => match failed {
                    Some((_, why)) => {
                        session.notice = Some(format!("Not everything was handed over: {why}"));
                    }
                    None => {
                        say(
                            session,
                            format!("Handed {} to another application", count(*many)),
                        );
                        if skipped > 0 {
                            let skipped = usize::try_from(skipped).unwrap_or(usize::MAX);
                            session.notice = Some(stayed_behind(skipped));
                        }
                    }
                },
            }
            false
        });
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use fm_macout::{Request, Written};

    #[test]
    fn requests_of_one_drop_become_one_job_that_reports_back() {
        let dir = tempfile::tempdir().expect("dir");
        let mut sources = Vec::new();
        for name in ["a.txt", "b.txt"] {
            let path = dir.path().join(name);
            std::fs::write(&path, name).expect("file");
            sources.push(VfsUri::parse(path.to_str().expect("utf8")).expect("uri"));
        }
        let to = tempfile::tempdir().expect("dir");
        let ctx = egui::Context::default();
        let mut session = Session::new().expect("session");
        let mut mac = MacDrag::default();
        // Only the main thread of a Mac can start a drag; anywhere else that is an error.
        assert!(mac.start(&ctx, &sources, true, &session).is_err());
        let on_request = mac.on_request(&ctx, &sources);
        let (tx, told) = channel();
        for (item, name) in ["a.txt", "b.txt", "unknown"].into_iter().enumerate() {
            let tx = tx.clone();
            on_request(Request {
                item,
                target: to.path().join(name),
                written: Written::new(move |r| tx.send((item, r.is_ok())).expect("send")),
            });
        }
        assert_eq!(
            told.try_recv(),
            Ok((2, false)),
            "not one of the dragged items"
        );
        let end = Instant::now() + Duration::from_secs(10);
        mac.follow(&ctx, &mut session);
        assert!(mac.jobs.is_empty(), "waits for the others");
        let mut most = 0;
        while (most == 0 || !mac.jobs.is_empty()) && Instant::now() < end {
            session.poll();
            mac.follow(&ctx, &mut session);
            most = most.max(mac.jobs.len());
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(most, 1);
        assert_eq!(told.try_iter().collect::<Vec<_>>(), [(0, true), (1, true)]);
        let read = std::fs::read(to.path().join("b.txt")).expect("read");
        assert_eq!(read, b"b.txt");
        assert!(session.notice.is_none(), "{:?}", session.notice);
    }
}
