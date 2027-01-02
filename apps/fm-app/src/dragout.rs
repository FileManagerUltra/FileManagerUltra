//! Dragging files out of the window: when an in-app file drag leaves the window, the same
//! files continue as an OS drag so other applications (a browser drop field, an editor)
//! can receive them. The protocol work lives in `fm-dragout`; this only decides *when*.

#[cfg(any(target_os = "macos", test))]
mod mac;

use std::path::PathBuf;

use eframe::egui;
#[cfg(not(any(windows, target_os = "macos")))]
use fm_dragout::DragOut;
#[cfg(not(any(windows, target_os = "macos")))]
use fm_dragout::later::Answer;
#[cfg(windows)]
use fm_dragout::remote::{List, Progress, RemoteItem};
use fm_dragout::{DragError, Outcome};
use fm_engine::Session;
#[cfg(not(windows))]
use fm_engine::fileops::OpState;
use fm_ui::dnd::DragPayload;

#[derive(Default)]
pub struct OutDrag {
    /// The drag under way, and earlier drops that are still being served.
    #[cfg(not(any(windows, target_os = "macos")))]
    active: Vec<DragOut>,
    #[cfg(target_os = "macos")]
    mac: mac::MacDrag,
    /// Files on a phone or server that need a copy on this computer once they are dropped.
    #[cfg(not(any(windows, target_os = "macos")))]
    later: Vec<Later>,
    /// The compositor owns the pointer during an OS drag, so egui never sees the button
    /// release and would ignore the next press. Inject it where the drag started.
    release_at: Option<egui::Pos2>,
    /// Files on a phone or server that other programs are still reading.
    #[cfg(windows)]
    taken: Vec<Taken>,
    /// Native Wayland drag and drop on the window's connection (None under X11).
    #[cfg(target_os = "linux")]
    wl: Option<fm_wayland::Dnd>,
}

/// A drop of files from a phone or server.
#[cfg(windows)]
struct Taken {
    progress: Progress,
    files: usize,
    failed: bool,
}

/// A drag of files from a phone or server to a program that needs files with a path.
#[cfg(not(any(windows, target_os = "macos")))]
struct Later {
    answer: Answer,
    sources: Vec<fm_vfs::VfsUri>,
    /// The copy, once they were dropped.
    job: Option<fm_engine::JobId>,
}

/// Files another application dropped on the window, with the pointer position in points.
pub struct Incoming {
    pub paths: Vec<PathBuf>,
    pub pos: egui::Pos2,
}

/// The local paths of a drag payload; remote items cannot be handed to another application.
fn local_paths(payload: &DragPayload) -> Vec<PathBuf> {
    payload
        .sources
        .iter()
        .filter_map(|u| u.local_path_string())
        .map(PathBuf::from)
        .collect()
}

fn count(items: usize) -> String {
    match items {
        1 => "1 item".to_owned(),
        n => format!("{n} items"),
    }
}

/// Links and special files in a dragged folder that stayed behind.
fn stayed_behind(items: usize) -> String {
    format!(
        "{} not handed over: links and special files in folders are left out",
        count(items)
    )
}

#[cfg(windows)]
fn offered(item: fm_engine::drag_out::Promised) -> RemoteItem {
    RemoteItem {
        name: item.path.join("\\"),
        folder: item.folder,
        size: item.size,
        modified: item.modified,
        open: std::sync::Arc::new(move |from| (item.open)(from).map_err(std::io::Error::other)),
    }
}

impl OutDrag {
    /// Attach to the window's Wayland connection when it is a Wayland window.
    #[cfg(target_os = "linux")]
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let ctx = cc.egui_ctx.clone();
        let wake: std::sync::Arc<dyn Fn() + Send + Sync> =
            std::sync::Arc::new(move || ctx.request_repaint());
        let wl = fm_wayland::Dnd::new(cc, cc, wake).ok();
        Self {
            active: Vec::new(),
            later: Vec::new(),
            release_at: None,
            wl,
        }
    }

    #[cfg(not(target_os = "linux"))]
    pub fn new(_cc: &eframe::CreationContext<'_>) -> Self {
        Self::default()
    }

    /// Feed the button release egui missed while the OS drag ran. Call from `raw_input_hook`.
    pub fn raw_input(&mut self, raw: &mut egui::RawInput) {
        if let Some(pos) = self.release_at.take() {
            raw.events.push(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            });
        }
    }

    /// Call once per frame, before the panes draw. Returns files dropped by other apps.
    pub fn update(&mut self, ctx: &egui::Context, session: &mut Session) -> Vec<Incoming> {
        let incoming = self.poll_wayland(ctx, session);
        #[cfg(not(any(windows, target_os = "macos")))]
        self.follow_active(session);
        #[cfg(target_os = "macos")]
        self.mac.follow(ctx, session);
        #[cfg(windows)]
        self.follow_taken(session);
        #[cfg(not(any(windows, target_os = "macos")))]
        self.follow_later(session);
        self.start_if_leaving(ctx, session);
        incoming
    }

    #[cfg(target_os = "linux")]
    fn poll_wayland(&mut self, ctx: &egui::Context, session: &mut Session) -> Vec<Incoming> {
        let Some(wl) = self.wl.as_mut() else {
            return Vec::new();
        };
        let zoom = ctx.zoom_factor().max(0.1);
        let mut incoming = Vec::new();
        for event in wl.poll() {
            match event {
                // `follow_later` tells about files that are still to be copied.
                fm_wayland::Event::DragEnded(fm_wayland::DragEnd::Dropped)
                    if self.later.is_empty() =>
                {
                    session.info = Some((
                        "Dropped files into another application".to_string(),
                        std::time::Instant::now(),
                    ));
                }
                fm_wayland::Event::DragEnded(_) => {}
                fm_wayland::Event::FilesDropped { paths, pos } => incoming.push(Incoming {
                    paths,
                    pos: egui::pos2(pos.0 / zoom, pos.1 / zoom),
                }),
            }
        }
        if wl.busy() {
            ctx.request_repaint_after(std::time::Duration::from_millis(30));
        }
        incoming
    }

    #[cfg(not(target_os = "linux"))]
    fn poll_wayland(&mut self, _ctx: &egui::Context, _session: &mut Session) -> Vec<Incoming> {
        Vec::new()
    }

    /// Report drags that ended, and keep the others.
    #[cfg(not(any(windows, target_os = "macos")))]
    fn follow_active(&mut self, session: &mut Session) {
        let (over, active): (Vec<_>, Vec<_>) = std::mem::take(&mut self.active)
            .into_iter()
            .partition(DragOut::is_finished);
        self.active = active;
        for drag in over {
            self.report(session, drag);
        }
    }

    #[cfg(not(any(windows, target_os = "macos")))]
    fn report(&self, session: &mut Session, drag: DragOut) {
        let told = !self.later.is_empty();
        match drag.finish() {
            Ok(Outcome::Dropped) if !told => {
                session.info = Some((
                    "Dropped files into another application".to_string(),
                    std::time::Instant::now(),
                ));
            }
            Ok(_) => {}
            Err(err) => session.notice = Some(err.to_string()),
        }
    }

    /// Say how the receivers of files from a phone or server got on.
    #[cfg(windows)]
    fn follow_taken(&mut self, session: &mut Session) {
        self.taken.retain_mut(|t| {
            // Asked first: a failure just before the end must not be missed.
            let over = t.progress.is_over();
            let failures = t.progress.take_failures();
            if !failures.is_empty() {
                t.failed = true;
                session.notice = Some(format!("Not copied completely: {}", failures.join("; ")));
            }
            if over && !t.failed {
                session.info = Some((
                    format!("Another application took {}", count(t.files)),
                    std::time::Instant::now(),
                ));
                if t.progress.left_out() > 0 {
                    session.notice = Some(stayed_behind(t.progress.left_out()));
                }
            }
            !over
        });
    }

    /// Copy dropped files of a phone or server for their receiver, and say how that went.
    #[cfg(not(any(windows, target_os = "macos")))]
    fn follow_later(&mut self, session: &mut Session) {
        let say = |session: &mut Session, text: String| {
            session.info = Some((text, std::time::Instant::now()));
        };
        self.later.retain_mut(|l| {
            let Some(id) = l.job else {
                if !l.answer.is_dropped() {
                    return !l.answer.is_over();
                }
                let answer = l.answer.clone();
                let files = count(l.sources.len());
                match session.hand_over(&l.sources, move |paths| {
                    answer.give(fm_dragout::uri_list(&paths).unwrap_or_default());
                }) {
                    Ok(id) => {
                        l.job = Some(id);
                        say(session, format!("Copying {files} for another application"));
                    }
                    Err(err) => session.notice = Some(err.to_string()),
                }
                return l.job.is_some();
            };
            let job = session.fileops.get(id);
            let state = job.map(|job| job.state.clone());
            let skipped = job.and_then(|job| job.summary.as_ref()).map(|s| s.skipped);
            let left_out = usize::try_from(skipped.unwrap_or(0)).unwrap_or(usize::MAX);
            match state {
                Some(OpState::Running | OpState::Waiting) => {
                    if !l.answer.is_wanted() {
                        let _ = session.cancel_op(id);
                        session.notice = Some(
                            "The other application did not wait for the files, so copying them \
                             was stopped. Copy them to a folder first."
                                .to_owned(),
                        );
                        return false;
                    }
                    return true;
                }
                Some(OpState::Failed(why)) => {
                    session.notice = Some(format!("Nothing was handed over: {why}"));
                }
                Some(OpState::Cancelled) => {}
                Some(OpState::Finished) | None => {
                    let files = count(l.sources.len());
                    say(session, format!("Handed {files} to another application"));
                    if left_out > 0 {
                        session.notice = Some(stayed_behind(left_out));
                    }
                }
            }
            false
        });
    }

    /// Offer files on a phone or server. They are copied to this computer once they are
    /// dropped; the receiver waits for that.
    #[cfg(not(any(windows, target_os = "macos")))]
    fn start_remote(&mut self, ctx: &egui::Context, payload: &DragPayload, session: &mut Session) {
        // Says now what cannot be dragged, rather than after the drop.
        if let Err(err) = session.promise_files(&payload.sources) {
            session.notice = Some(err.to_string());
            return;
        }
        let wake = ctx.clone();
        let answer = Answer::later(move || wake.request_repaint());
        if let Err(err) = self.start_answered(answer.clone(), false) {
            session.notice = Some(err.to_string());
            return;
        }
        self.later.push(Later {
            answer,
            sources: payload.sources.clone(),
            job: None,
        });
    }

    /// Start the drag on the window system in use. It replaces one that was not dropped yet.
    #[cfg(not(any(windows, target_os = "macos")))]
    fn start_answered(&mut self, answer: Answer, allow_move: bool) -> Result<(), DragError> {
        #[cfg(target_os = "linux")]
        if let Some(wl) = self.wl.as_mut() {
            return wl
                .start_drag(answer, allow_move)
                .map_err(|e| DragError::System(e.0));
        }
        // X11 offers only Copy (XDND), so `allow_move` does not apply.
        let _ = allow_move;
        let drag = DragOut::start_answered(answer)?;
        self.active.retain(DragOut::is_dropped);
        self.active.push(drag);
        Ok(())
    }

    /// Offer files on a phone or server; they are read once they are dropped, and only copied.
    /// Blocks until the drag ends, like [`OutDrag::start_native`].
    #[cfg(windows)]
    fn start_remote(&mut self, ctx: &egui::Context, payload: &DragPayload, session: &mut Session) {
        let promised = match session.promise_files(&payload.sources) {
            Ok(files) => files,
            Err(err) => {
                session.notice = Some(err.to_string());
                return;
            }
        };
        let tree = match session.promise_tree(&payload.sources) {
            Ok(tree) => tree,
            Err(err) => {
                session.notice = Some(err.to_string());
                return;
            }
        };
        let items: Vec<RemoteItem> = promised.into_iter().map(offered).collect();
        let files = items.len();
        let ctx = ctx.clone();
        let progress = Progress::new(move || ctx.request_repaint());
        let seen = progress.clone();
        let folders = tree.is_some();
        let list = tree.map(|tree| -> List {
            std::sync::Arc::new(move || {
                let tree = tree().map_err(std::io::Error::other)?;
                seen.set_left_out(tree.left_out);
                Ok(tree.items.into_iter().map(offered).collect())
            })
        });
        match fm_winout::drag_remote(items, list, progress.clone()) {
            Ok(Outcome::Dropped) => {
                if folders && !progress.is_over() {
                    session.info = Some((
                        "Listing the folders for another application".to_owned(),
                        std::time::Instant::now(),
                    ));
                }
                self.taken.push(Taken {
                    progress,
                    files,
                    failed: false,
                });
            }
            Ok(_) => {}
            Err(err) => session.notice = Some(err.to_string()),
        }
    }

    /// Offer files on a phone or server; they are written where they are dropped.
    #[cfg(target_os = "macos")]
    fn start_remote(&mut self, ctx: &egui::Context, payload: &DragPayload, session: &mut Session) {
        if let Err(err) = self.mac.start(ctx, &payload.sources, false, session) {
            session.notice = Some(err);
        }
    }

    fn start_if_leaving(&mut self, ctx: &egui::Context, session: &mut Session) {
        let Some(payload) = egui::DragAndDrop::payload::<DragPayload>(ctx) else {
            return;
        };
        let content = ctx.content_rect();
        let (down, outside) = ctx.input(|i| {
            let inside = i.pointer.latest_pos().is_some_and(|p| content.contains(p));
            (i.pointer.primary_down(), !inside)
        });
        if !down || !outside {
            return;
        }
        // The in-app drag is over either way; the OS drag (if any) carries on from here.
        egui::DragAndDrop::clear_payload(ctx);
        // The pointer is usually already gone (no position). A far-away release is never a
        // click on a row.
        self.release_at = Some(
            ctx.input(|i| i.pointer.latest_pos())
                .unwrap_or(egui::pos2(-1.0e5, -1.0e5)),
        );
        // Other applications copy; Shift held as the drag leaves the window allows a move.
        let allow_move = ctx.input(|i| i.modifiers.shift);
        let paths = local_paths(&payload);
        if paths.len() < payload.sources.len() {
            self.start_remote(ctx, &payload, session);
            return;
        }
        if paths.is_empty() {
            session.notice = Some(
                DragError::BadPayload("only local files can be dragged out".into()).to_string(),
            );
            return;
        }
        #[cfg(target_os = "macos")]
        if let Err(err) = self.mac.start(ctx, &payload.sources, allow_move, session) {
            session.notice = Some(err);
        }
        #[cfg(not(target_os = "macos"))]
        self.start_native(paths, allow_move, session);
    }

    /// Blocks until the drag ends: OLE runs its modal loop on this (the window's) thread.
    #[cfg(windows)]
    fn start_native(&mut self, paths: Vec<PathBuf>, allow_move: bool, session: &mut Session) {
        match fm_winout::drag(paths, allow_move) {
            Ok(Outcome::Dropped) => {
                session.info = Some((
                    "Dropped files into another application".to_string(),
                    std::time::Instant::now(),
                ));
            }
            Ok(_) => {}
            Err(err) => session.notice = Some(err.to_string()),
        }
    }

    #[cfg(not(any(windows, target_os = "macos")))]
    fn start_native(&mut self, paths: Vec<PathBuf>, allow_move: bool, session: &mut Session) {
        let started = fm_dragout::uri_list(&paths)
            .and_then(|list| self.start_answered(Answer::ready(list), allow_move));
        if let Err(err) = started {
            session.notice = Some(err.to_string());
        }
    }
}
