//! Dragging files out of the window: when an in-app file drag leaves the window, the same
//! files continue as an OS drag so other applications (a browser drop field, an editor)
//! can receive them. The protocol work lives in `fm-dragout`; this only decides *when*.

use std::path::PathBuf;

use eframe::egui;
use fm_dragout::remote::{Progress, RemoteItem};
use fm_dragout::{DragError, DragOut, Outcome};
use fm_engine::Session;
use fm_ui::dnd::DragPayload;

#[derive(Default)]
pub struct OutDrag {
    active: Option<DragOut>,
    /// The compositor owns the pointer during an OS drag, so egui never sees the button
    /// release and would ignore the next press. Inject it where the drag started.
    release_at: Option<egui::Pos2>,
    /// Files on a phone or server that other programs are still reading.
    taken: Vec<Taken>,
    /// Native Wayland drag and drop on the window's connection (None under X11).
    #[cfg(target_os = "linux")]
    wl: Option<fm_wayland::Dnd>,
}

/// A drop of files from a phone or server.
struct Taken {
    progress: Progress,
    files: usize,
    failed: bool,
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

/// Blocks until the drag ends, like [`OutDrag::start_native`]; the files are read later.
#[cfg(windows)]
fn offer_remote(items: Vec<RemoteItem>, progress: Progress) -> Result<Outcome, DragError> {
    fm_winout::drag_remote(items, progress)
}

#[cfg(not(windows))]
fn offer_remote(_items: Vec<RemoteItem>, _progress: Progress) -> Result<Outcome, DragError> {
    Err(DragError::Unsupported(
        "only local files can be dragged out",
    ))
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
            active: None,
            release_at: None,
            taken: Vec::new(),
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
        if let Some(drag) = self.active.take() {
            if !drag.is_finished() {
                self.active = Some(drag);
            } else {
                Self::report(session, drag);
            }
        }
        self.follow_taken(session);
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
                fm_wayland::Event::DragEnded(fm_wayland::DragEnd::Dropped) => {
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

    fn report(session: &mut Session, drag: DragOut) {
        match drag.finish() {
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

    /// Say how the receivers of files from a phone or server got on.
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
                let files = if t.files == 1 { "file" } else { "files" };
                session.info = Some((
                    format!("Another application took {} {files}", t.files),
                    std::time::Instant::now(),
                ));
            }
            !over
        });
    }

    /// Offer files on a phone or server; they are read once they are dropped, and only copied.
    fn start_remote(&mut self, ctx: &egui::Context, payload: &DragPayload, session: &mut Session) {
        let promised = match session.promise_files(&payload.sources) {
            Ok(files) => files,
            Err(err) => {
                session.notice = Some(err.to_string());
                return;
            }
        };
        let items: Vec<RemoteItem> = promised
            .into_iter()
            .map(|file| RemoteItem {
                name: file.name,
                size: file.size,
                modified: file.modified,
                open: std::sync::Arc::new(move |from| {
                    (file.open)(from).map_err(std::io::Error::other)
                }),
            })
            .collect();
        let files = items.len();
        let ctx = ctx.clone();
        let progress = Progress::new(move || ctx.request_repaint());
        match offer_remote(items, progress.clone()) {
            Ok(Outcome::Dropped) => self.taken.push(Taken {
                progress,
                files,
                failed: false,
            }),
            Ok(_) => {}
            Err(err) => session.notice = Some(err.to_string()),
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
        if cfg!(windows) && paths.len() < payload.sources.len() {
            self.start_remote(ctx, &payload, session);
            return;
        }
        if paths.is_empty() {
            session.notice = Some(
                DragError::BadPayload("only local files can be dragged out".into()).to_string(),
            );
            return;
        }
        #[cfg(target_os = "linux")]
        if let Some(wl) = self.wl.as_mut() {
            let started = fm_dragout::uri_list(&paths).and_then(|list| {
                wl.start_drag(list, allow_move)
                    .map_err(|e| DragError::System(e.0))
            });
            if let Err(err) = started {
                session.notice = Some(err.to_string());
            }
            return;
        }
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

    /// A still-running earlier drag is replaced (dropping it cancels it).
    /// X11 offers only Copy (XDND), so `allow_move` does not apply.
    #[cfg(not(windows))]
    fn start_native(&mut self, paths: Vec<PathBuf>, _allow_move: bool, session: &mut Session) {
        match DragOut::start(paths) {
            Ok(drag) => self.active = Some(drag),
            Err(err) => session.notice = Some(err.to_string()),
        }
    }
}
