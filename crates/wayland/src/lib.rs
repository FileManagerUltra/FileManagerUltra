//! Native Wayland drag and drop on the window's own connection.
//!
//! * **Drag out:** a `wl_data_source` offering a `text/uri-list`, started with the serial of
//!   the latest button press (seen through our own `wl_pointer` on the shared connection).
//! * **Drop in:** our own `wl_data_device` receives `enter`/`drop` for the window's surface and
//!   reads the dropped `text/uri-list`.
//!
//! winit 0.30 supports neither, and Wayland only lets the connection that owns the window
//! start a drag, so this attaches a private event queue to winit's `wl_display`. It is
//! temporary: replace it with winit 0.31's `start_drag` (see `docs/roadmap.md`).
#![cfg(all(unix, not(target_os = "macos")))]

mod foreign;
mod uri;

use std::collections::HashMap;
use std::fmt;
use std::io::{Read, Write};
use std::os::fd::{AsFd, OwnedFd};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use fm_dragout::later::{Answer, Reader};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_data_device::{self, WlDataDevice};
use wayland_client::protocol::wl_data_device_manager::{DndAction, WlDataDeviceManager};
use wayland_client::protocol::wl_data_offer::{self, WlDataOffer};
use wayland_client::protocol::wl_data_source::{self, WlDataSource};
use wayland_client::protocol::wl_pointer::{self, ButtonState, WlPointer};
use wayland_client::protocol::wl_registry::WlRegistry;
use wayland_client::protocol::wl_seat::WlSeat;
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{
    Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum, delegate_noop, event_created_child,
};

const URI_LIST: &str = "text/uri-list";
/// A source the receiver never finishes is dropped this long after it had the files.
const SOURCE_LINGER: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error(pub String);

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

fn err(e: impl fmt::Display) -> Error {
    Error(e.to_string())
}

/// How a drag that left the window ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DragEnd {
    Dropped,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    DragEnded(DragEnd),
    /// Files dropped on the window by another application; `pos` is in logical pixels.
    FilesDropped {
        paths: Vec<PathBuf>,
        pos: (f32, f32),
    },
}

#[derive(Default)]
struct Offer {
    mimes: Vec<String>,
    action: bool,
}

struct Hover {
    offer: WlDataOffer,
    pos: (f64, f64),
    mime: Option<&'static str>,
}

struct Dropped {
    offer: WlDataOffer,
    pos: (f64, f64),
    bytes: Vec<u8>,
}

/// Drops being served at once, beside the drag that is under way.
const MAX_SERVING: usize = 16;

/// A running drag-out. Its `wl_data_source` lives on its own event queue, served by a thread
/// (`fm-wayland-source`), so a receiver that asks for the files while the window draws no
/// frames (pointer elsewhere, nothing animating) gets them at once rather than on the next
/// mouse move over the window.
struct SourceRun {
    /// Ask the thread to abandon the drag.
    cancel: Arc<AtomicBool>,
    /// Set by the thread when it is done (finished, cancelled or abandoned).
    over: Arc<AtomicBool>,
    ends: Receiver<DragEnd>,
    answer: Answer,
}

/// The source thread's own state.
struct SourceState {
    answer: Answer,
    done: bool,
    ends: Sender<DragEnd>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

struct State {
    conn: Connection,
    surface: WlSurface,
    manager: WlDataDeviceManager,
    press_serial: Option<u32>,
    /// A drag-out of ours is running (our own drag over the window is not an import).
    dragging: bool,
    offers: HashMap<wayland_client::backend::ObjectId, Offer>,
    hover: Option<Hover>,
    events: Vec<Event>,
    reads_tx: Sender<Dropped>,
}

pub struct Dnd {
    conn: Connection,
    queue: EventQueue<State>,
    state: State,
    device: WlDataDevice,
    _pointer: WlPointer,
    reads_rx: Receiver<Dropped>,
    /// The drag under way, and earlier drops whose receivers are not done.
    sources: Vec<SourceRun>,
    wake: Arc<dyn Fn() + Send + Sync>,
    stop: Arc<AtomicBool>,
    /// A drag is running: the waker thread reads the socket itself and wakes quickly.
    live: Arc<AtomicBool>,
    /// A drop is being served, possibly for minutes: the waker thread still reads the socket,
    /// but wakes only when something came.
    serving: Arc<AtomicBool>,
}

impl Dnd {
    /// Attach to the Wayland connection of `window`. `wake` is called (from another thread)
    /// when the compositor sent something, so the UI can run a frame and call [`Dnd::poll`].
    ///
    /// The window must outlive the returned value. Fails when the window is not a Wayland one.
    pub fn new(
        display: &dyn HasDisplayHandle,
        window: &dyn HasWindowHandle,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> Result<Self, Error> {
        let RawDisplayHandle::Wayland(d) = display.display_handle().map_err(err)?.as_raw() else {
            return Err(Error("not a Wayland window".into()));
        };
        let RawWindowHandle::Wayland(w) = window.window_handle().map_err(err)?.as_raw() else {
            return Err(Error("not a Wayland window".into()));
        };
        let conn = foreign::connection(d.display);
        let surface =
            foreign::surface(&conn, w.surface).ok_or_else(|| Error("no window surface".into()))?;
        let (globals, mut queue) = registry_queue_init::<State>(&conn).map_err(err)?;
        let qh = queue.handle();
        let seat: WlSeat = globals.bind(&qh, 1..=5, ()).map_err(err)?;
        let manager: WlDataDeviceManager = globals.bind(&qh, 1..=3, ()).map_err(err)?;
        let pointer = seat.get_pointer(&qh, ());
        let device = manager.get_data_device(&seat, &qh, ());
        let (reads_tx, reads_rx) = channel();
        let mut state = State {
            conn: conn.clone(),
            surface,
            manager,
            press_serial: None,
            dragging: false,
            offers: HashMap::new(),
            hover: None,
            events: Vec::new(),
            reads_tx,
        };
        queue.roundtrip(&mut state).map_err(err)?;
        let stop = Arc::new(AtomicBool::new(false));
        let live = Arc::new(AtomicBool::new(false));
        let serving = Arc::new(AtomicBool::new(false));
        let flags = (stop.clone(), live.clone(), serving.clone());
        spawn_waker(&conn, wake.clone(), flags)?;
        Ok(Self {
            conn,
            queue,
            state,
            device,
            _pointer: pointer,
            reads_rx,
            sources: Vec::new(),
            wake,
            stop,
            live,
            serving,
        })
    }

    /// Whether a drag started by [`Dnd::start_drag`] is under way (not dropped yet).
    pub fn drag_active(&self) -> bool {
        self.sources.iter().any(|run| !run.answer.is_dropped())
    }

    /// Begin dragging the files that `answer` lists (RFC 2483), now or after the drop. Must be called while the button
    /// that started the in-app drag is still held. The receiver may only copy, unless
    /// `allow_move` (the user held Shift): many file managers move a file that stays on the
    /// same disk when a source allows it.
    pub fn start_drag(&mut self, answer: Answer, allow_move: bool) -> Result<(), Error> {
        self.pump();
        let serial = self
            .state
            .press_serial
            .ok_or_else(|| Error("no mouse button press to start the drag from".into()))?;
        self.cancel();
        if self.sources.len() >= MAX_SERVING {
            return Err(Error("too many drops are still being handed over".into()));
        }
        let queue = self.conn.new_event_queue::<SourceState>();
        let source = self.state.manager.create_data_source(&queue.handle(), ());
        source.offer(URI_LIST.to_string());
        if source.version() >= 3 {
            // Copy by default. Move only when asked: a receiving file manager performs the
            // move itself (we never delete the originals), so offering it would make Move
            // the default there.
            source.set_actions(if allow_move {
                DndAction::Copy | DndAction::Move
            } else {
                DndAction::Copy
            });
        }
        self.device
            .start_drag(Some(&source), &self.state.surface, None, serial);
        self.conn.flush().map_err(err)?;
        let (tx, ends) = channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let over = Arc::new(AtomicBool::new(false));
        let state = SourceState {
            answer: answer.clone(),
            done: false,
            ends: tx,
            wake: self.wake.clone(),
        };
        let run = (
            self.conn.clone(),
            cancel.clone(),
            over.clone(),
            self.stop.clone(),
        );
        // The waker thread reads the socket while `live`; this one only dispatches.
        self.live.store(true, Ordering::Relaxed);
        std::thread::Builder::new()
            .name("fm-wayland-source".into())
            .spawn(move || serve_source(run, queue, source, state))
            .map_err(err)?;
        self.sources.push(SourceRun {
            cancel,
            over,
            ends,
            answer,
        });
        self.state.dragging = true;
        Ok(())
    }

    /// Abandon the drag under way. Earlier drops are still served.
    pub fn cancel(&mut self) {
        self.sources.retain(|run| {
            let dropped = run.answer.is_dropped();
            if !dropped {
                run.cancel.store(true, Ordering::Relaxed);
            }
            dropped
        });
        self.state.dragging = false;
    }

    fn pump(&mut self) {
        // Reading the socket steals winit's wake-ups (window not shown, stale redraws), so
        // only do it while a drag is running, when the compositor addresses us and not winit.
        if self.busy()
            && let Some(guard) = self.conn.prepare_read()
        {
            let _ = guard.read();
        }
        let _ = self.queue.dispatch_pending(&mut self.state);
    }

    /// Process compositor messages; call once per frame.
    pub fn poll(&mut self) -> Vec<Event> {
        self.pump();
        for read in self.reads_rx.try_iter() {
            self.state.finish_read(read);
        }
        let events = &mut self.state.events;
        self.sources.retain(|run| {
            // Asked first: an end reported just before it must not be missed.
            let over = run.over.load(Ordering::Acquire);
            events.extend(run.ends.try_iter().map(Event::DragEnded));
            !over
        });
        self.state.dragging = self.drag_active();
        let _ = self.conn.flush();
        self.live.store(self.busy(), Ordering::Relaxed);
        self.serving
            .store(!self.sources.is_empty(), Ordering::Relaxed);
        std::mem::take(&mut self.state.events)
    }

    /// Something is in flight that needs frequent polling.
    pub fn busy(&self) -> bool {
        self.drag_active() || self.state.hover.is_some()
    }
}

impl Drop for Dnd {
    fn drop(&mut self) {
        // Also ends the drops being served.
        self.stop.store(true, Ordering::Relaxed);
        self.cancel();
    }
}

/// Wake the UI when the connection becomes readable; winit reads it, we only nudge a frame.
fn spawn_waker(
    conn: &Connection,
    wake: Arc<dyn Fn() + Send + Sync>,
    (stop, live, serving): (Arc<AtomicBool>, Arc<AtomicBool>, Arc<AtomicBool>),
) -> Result<(), Error> {
    use rustix::event::{PollFd, PollFlags, Timespec, poll};
    let conn = conn.clone();
    let fd: OwnedFd = conn.backend().poll_fd().try_clone_to_owned().map_err(err)?;
    std::thread::Builder::new()
        .name("fm-wayland-wake".into())
        .spawn(move || {
            let idle = Timespec {
                tv_sec: 0,
                tv_nsec: 500_000_000,
            };
            let fast = Timespec {
                tv_sec: 0,
                tv_nsec: 8_000_000,
            };
            while !stop.load(Ordering::Relaxed) {
                let mut fds = [PollFd::new(&fd, PollFlags::IN)];
                if live.load(Ordering::Relaxed) {
                    // The receiver may block on our data-send handler: read and wake at once.
                    let _ = poll(&mut fds, Some(&fast));
                    if let Some(guard) = conn.prepare_read() {
                        let _ = guard.read();
                    }
                    wake();
                    continue;
                }
                if serving.load(Ordering::Relaxed) {
                    // Short enough to notice a new drag soon.
                    let quiet = Timespec {
                        tv_sec: 0,
                        tv_nsec: 50_000_000,
                    };
                    if poll(&mut fds, Some(&quiet)).is_ok_and(|n| n > 0) {
                        if let Some(guard) = conn.prepare_read() {
                            let _ = guard.read();
                        }
                        wake();
                        std::thread::sleep(Duration::from_millis(4));
                    }
                    continue;
                }
                match poll(&mut fds, Some(&idle)) {
                    Ok(n) if n > 0 => {
                        wake();
                        std::thread::sleep(Duration::from_millis(15));
                    }
                    Ok(_) => {}
                    Err(_) => std::thread::sleep(Duration::from_millis(100)),
                }
            }
        })
        .map_err(err)?;
    Ok(())
}

impl State {
    fn forget(&mut self, offer: &WlDataOffer) {
        self.offers.remove(&offer.id());
        offer.destroy();
    }

    fn finish_read(&mut self, read: Dropped) {
        let paths = uri::parse(&read.bytes);
        if !paths.is_empty() {
            self.events.push(Event::FilesDropped {
                paths,
                pos: (read.pos.0 as f32, read.pos.1 as f32),
            });
        }
        let negotiated = self.offers.get(&read.offer.id()).is_some_and(|o| o.action);
        if negotiated && read.offer.version() >= 3 {
            read.offer.finish();
        }
        self.forget(&read.offer);
    }

    fn drop_on_surface(&mut self) {
        let Some(h) = self.hover.take() else {
            return;
        };
        let Some(mime) = h.mime else {
            self.forget(&h.offer);
            return;
        };
        let Ok((read_end, write_end)) = rustix::pipe::pipe_with(rustix::pipe::PipeFlags::CLOEXEC)
        else {
            self.forget(&h.offer);
            return;
        };
        h.offer.receive(mime.to_string(), write_end.as_fd());
        drop(write_end);
        let _ = self.conn.flush();
        let tx = self.reads_tx.clone();
        let (offer, pos) = (h.offer.clone(), h.pos);
        let spawned = std::thread::Builder::new()
            .name("fm-wayland-read".into())
            .spawn(move || {
                let mut bytes = Vec::new();
                let _ = std::fs::File::from(read_end)
                    .take(uri::MAX_BYTES as u64)
                    .read_to_end(&mut bytes);
                let _ = tx.send(Dropped { offer, pos, bytes });
            });
        if spawned.is_err() {
            self.forget(&h.offer);
        }
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for State {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: <WlRegistry as Proxy>::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

delegate_noop!(State: ignore WlSeat);
delegate_noop!(State: ignore WlDataDeviceManager);

impl Dispatch<WlPointer, ()> for State {
    fn event(
        state: &mut Self,
        _: &WlPointer,
        event: wl_pointer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_pointer::Event::Button {
            serial,
            state: WEnum::Value(ButtonState::Pressed),
            ..
        } = event
        {
            state.press_serial = Some(serial);
        }
    }
}

impl Dispatch<WlDataOffer, ()> for State {
    fn event(
        state: &mut Self,
        offer: &WlDataOffer,
        event: wl_data_offer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(info) = state.offers.get_mut(&offer.id()) else {
            return;
        };
        match event {
            wl_data_offer::Event::Offer { mime_type } if info.mimes.len() < 64 => {
                info.mimes.push(mime_type);
            }
            wl_data_offer::Event::Action { dnd_action } => {
                info.action = matches!(dnd_action, WEnum::Value(a) if !a.is_empty());
            }
            _ => {}
        }
    }
}

impl Dispatch<WlDataDevice, ()> for State {
    event_created_child!(State, WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (WlDataOffer, ()),
    ]);

    fn event(
        state: &mut Self,
        _: &WlDataDevice,
        event: wl_data_device::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_data_device::Event::DataOffer { id } => {
                // A runaway compositor cannot grow this without bound.
                if state.offers.len() < 32 {
                    state.offers.insert(id.id(), Offer::default());
                } else {
                    id.destroy();
                }
            }
            wl_data_device::Event::Enter {
                serial,
                surface,
                x,
                y,
                id: Some(offer),
            } => {
                if let Some(old) = state.hover.take() {
                    state.forget(&old.offer);
                }
                // Our own drag coming back over the window is not an import.
                let wants = surface == state.surface
                    && !state.dragging
                    && state
                        .offers
                        .get(&offer.id())
                        .is_some_and(|o| o.mimes.iter().any(|m| m == URI_LIST));
                let mime = wants.then_some(URI_LIST);
                offer.accept(serial, mime.map(str::to_string));
                if mime.is_some() && offer.version() >= 3 {
                    offer.set_actions(DndAction::Copy, DndAction::Copy);
                }
                if surface == state.surface {
                    state.hover = Some(Hover {
                        offer,
                        pos: (x, y),
                        mime,
                    });
                } else {
                    state.forget(&offer);
                }
            }
            wl_data_device::Event::Motion { x, y, .. } => {
                if let Some(h) = state.hover.as_mut() {
                    h.pos = (x, y);
                }
            }
            wl_data_device::Event::Leave => {
                if let Some(h) = state.hover.take() {
                    state.forget(&h.offer);
                }
            }
            wl_data_device::Event::Drop => state.drop_on_surface(),
            // The clipboard is not ours to manage; release the offer.
            wl_data_device::Event::Selection { id: Some(offer) } => state.forget(&offer),
            _ => {}
        }
    }
}

/// Serve a drag-out until the receiver finishes or cancels it, the app abandons it, or it
/// lingers past [`SOURCE_LINGER`] after the receiver had both the drop and the files. Dispatches every few milliseconds; the
/// waker thread (or winit) reads the socket into this queue.
fn serve_source(
    (conn, cancel, over, stop): (
        Connection,
        Arc<AtomicBool>,
        Arc<AtomicBool>,
        Arc<AtomicBool>,
    ),
    mut queue: EventQueue<SourceState>,
    source: WlDataSource,
    mut state: SourceState,
) {
    while !state.done {
        let abandoned = cancel.load(Ordering::Relaxed)
            || stop.load(Ordering::Relaxed)
            || state
                .answer
                .settled_for()
                .is_some_and(|t| t > SOURCE_LINGER);
        if abandoned || queue.dispatch_pending(&mut state).is_err() {
            if !state.done {
                source.destroy();
            }
            break;
        }
        let _ = conn.flush();
        if !state.done {
            std::thread::sleep(Duration::from_millis(4));
        }
    }
    let _ = conn.flush();
    over.store(true, Ordering::Release);
    state.answer.end();
    (state.wake)();
}

impl Dispatch<WlDataSource, ()> for SourceState {
    fn event(
        state: &mut Self,
        source: &WlDataSource,
        event: wl_data_source::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_data_source::Event::Send { mime_type, fd } => {
                if mime_type == URI_LIST
                    && let Some(reader) = state.answer.reader()
                {
                    send_list(reader, fd);
                }
            }
            wl_data_source::Event::DndDropPerformed => {
                state.answer.set_dropped();
                let _ = state.ends.send(DragEnd::Dropped);
                (state.wake)();
            }
            wl_data_source::Event::Cancelled => {
                source.destroy();
                state.done = true;
                if !state.answer.is_dropped() {
                    let _ = state.ends.send(DragEnd::Cancelled);
                }
            }
            wl_data_source::Event::DndFinished => {
                source.destroy();
                state.done = true;
            }
            _ => {}
        }
    }
}

/// Write the list on its own thread, as soon as there is one, so a slow receiver cannot stall
/// the UI. A receiver that closes its end stops waiting.
fn send_list(reader: Reader, fd: OwnedFd) {
    let _ = std::thread::Builder::new()
        .name("fm-wayland-send".into())
        .spawn(move || {
            loop {
                if let Some(list) = reader.wait(Duration::from_millis(250)) {
                    let _ = std::fs::File::from(fd).write_all(list.as_bytes());
                    return;
                }
                if hung_up(&fd) {
                    return;
                }
            }
        });
}

/// Whether the reading end of the pipe `fd` is closed.
fn hung_up(fd: &OwnedFd) -> bool {
    use rustix::event::{PollFd, PollFlags, Timespec, poll};
    let mut fds = [PollFd::new(fd, PollFlags::empty())];
    let now = Timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    poll(&mut fds, Some(&now)).is_ok()
        && fds
            .iter()
            .any(|f| f.revents().intersects(PollFlags::ERR | PollFlags::NVAL))
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use std::time::Instant;

    fn pipe() -> (OwnedFd, OwnedFd) {
        rustix::pipe::pipe_with(rustix::pipe::PipeFlags::CLOEXEC).expect("pipe")
    }

    #[test]
    fn a_receiver_that_asks_early_reads_the_late_answer() {
        let answer = Answer::later(|| {});
        let (read, write) = pipe();
        send_list(answer.reader().expect("reader"), write);
        answer.set_dropped();
        std::thread::sleep(Duration::from_millis(400));
        answer.give("file:///a\r\n".into());
        let mut got = String::new();
        std::fs::File::from(read)
            .read_to_string(&mut got)
            .expect("read");
        assert_eq!(got, "file:///a\r\n");
    }

    #[test]
    fn a_receiver_that_leaves_is_no_longer_waited_for() {
        let answer = Answer::later(|| {});
        let (read, write) = pipe();
        send_list(answer.reader().expect("reader"), write);
        answer.set_dropped();
        answer.end();
        assert!(answer.is_wanted());
        drop(read);
        let end = Instant::now() + Duration::from_secs(10);
        while answer.is_wanted() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(!answer.is_wanted());
    }
}
