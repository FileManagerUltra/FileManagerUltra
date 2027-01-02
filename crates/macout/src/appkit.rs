//! The AppKit side. The only file of this crate with `unsafe`: declaring the two classes that
//! AppKit calls back, and three calls whose argument types the bindings cannot check. Every
//! block states what it relies on.
#![allow(unsafe_code)]

use std::cell::Cell;
use std::path::PathBuf;

use block2::{DynBlock, RcBlock};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSApplication, NSDragOperation, NSDraggingContext, NSDraggingItem, NSDraggingSession,
    NSDraggingSource, NSEvent, NSEventModifierFlags, NSEventType, NSFilePromiseProvider,
    NSFilePromiseProviderDelegate, NSImage, NSPasteboardWriting, NSWindow, NSWorkspace,
};
use objc2_foundation::{
    NSArray, NSError, NSOperationQueue, NSPoint, NSRect, NSSize, NSString, NSURL, ns_string,
};

use crate::{DragError, Item, OnRequest, Outcome, Request, Written, check};

/// Size of the picture under the pointer, and how far those of more items are apart.
const ICON: f64 = 48.0;
const STEP: f64 = 6.0;
/// Pictures beyond these lie on top of each other.
const SPREAD: usize = 8;

struct SourceState {
    allowed: NSDragOperation,
    ended: Cell<Option<Outcome>>,
    wake: Box<dyn Fn()>,
}

define_class!(
    // SAFETY: NSObject has no rules for subclasses, and this one has no `Drop` of its own.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "FMDragSource"]
    #[ivars = SourceState]
    struct Source;

    // SAFETY: nothing beyond the methods of NSObject itself.
    unsafe impl NSObjectProtocol for Source {}

    // SAFETY: the signatures are those of the protocol.
    unsafe impl NSDraggingSource for Source {
        #[unsafe(method(draggingSession:sourceOperationMaskForDraggingContext:))]
        fn allowed(
            &self,
            _session: &NSDraggingSession,
            context: NSDraggingContext,
        ) -> NSDragOperation {
            // Our own window handles drags inside it itself.
            if context == NSDraggingContext::OutsideApplication {
                self.ivars().allowed
            } else {
                NSDragOperation::None
            }
        }

        #[unsafe(method(draggingSession:endedAtPoint:operation:))]
        fn ended(&self, _session: &NSDraggingSession, _at: NSPoint, operation: NSDragOperation) {
            let outcome = if operation == NSDragOperation::None {
                Outcome::NoTarget
            } else {
                Outcome::Dropped
            };
            self.ivars().ended.set(Some(outcome));
            (self.ivars().wake)();
        }
    }
);

impl Source {
    fn new(mtm: MainThreadMarker, state: SourceState) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(state);
        // SAFETY: `init` of NSObject, on a newly allocated object with its state set.
        unsafe { msg_send![super(this), init] }
    }
}

struct PromiseState {
    item: usize,
    name: String,
    on_request: OnRequest,
    /// Requests arrive on this queue and not on the main thread.
    queue: Retained<NSOperationQueue>,
}

define_class!(
    // SAFETY: NSObject has no rules for subclasses, and this one has no `Drop` of its own.
    #[unsafe(super(NSObject))]
    #[name = "FMFilePromise"]
    #[ivars = PromiseState]
    struct Promise;

    // SAFETY: nothing beyond the methods of NSObject itself.
    unsafe impl NSObjectProtocol for Promise {}

    // SAFETY: the signatures are those of the protocol.
    unsafe impl NSFilePromiseProviderDelegate for Promise {
        #[unsafe(method_id(filePromiseProvider:fileNameForType:))]
        fn name(&self, _from: &NSFilePromiseProvider, _kind: &NSString) -> Retained<NSString> {
            NSString::from_str(&self.ivars().name)
        }

        #[unsafe(method(filePromiseProvider:writePromiseToURL:completionHandler:))]
        fn write(
            &self,
            _from: &NSFilePromiseProvider,
            url: &NSURL,
            completion: &DynBlock<dyn Fn(*mut NSError)>,
        ) {
            let completion = Completion(completion.copy());
            let written = Written::new(move |result| completion.call(result));
            // Without a path `written` is dropped, which reports the failure.
            if let Some(path) = url.path() {
                (self.ivars().on_request)(Request {
                    item: self.ivars().item,
                    target: PathBuf::from(path.to_string()),
                    written,
                });
            }
        }

        #[unsafe(method_id(operationQueueForFilePromiseProvider:))]
        fn queue(&self, _from: &NSFilePromiseProvider) -> Retained<NSOperationQueue> {
            self.ivars().queue.clone()
        }
    }
);

impl Promise {
    fn new(state: PromiseState) -> Retained<Self> {
        let this = Self::alloc().set_ivars(state);
        // SAFETY: `init` of NSObject, on a newly allocated object with its state set.
        unsafe { msg_send![super(this), init] }
    }
}

/// The receiver's completion handler.
struct Completion(RcBlock<dyn Fn(*mut NSError)>);

// SAFETY: AppKit hands this block to a delegate that may finish its work anywhere and call it
// then; blocks are reference counted atomically. It is called once, by whoever owns it.
unsafe impl Send for Completion {}

impl Completion {
    fn call(self, result: Result<(), String>) {
        match result {
            Ok(()) => self.0.call((std::ptr::null_mut(),)),
            // The application tells the user what went wrong; the receiver only needs to know
            // that it did.
            Err(_) => {
                // NSFileWriteUnknownError
                let error = NSError::new(512, ns_string!("NSCocoaErrorDomain"));
                self.0.call((Retained::as_ptr(&error).cast_mut(),));
            }
        }
    }
}

/// A running drag. Keep it until [`Drag::outcome`] says how it ended.
pub struct Drag {
    source: Retained<Source>,
}

impl Drag {
    /// Begin dragging `items` from the window in use. Call it on the main thread while the
    /// mouse button is held; it returns at once. Receivers may only copy, unless `allow_move`.
    /// `wake` is called when the drag has ended.
    pub fn start(
        items: &[Item],
        allow_move: bool,
        on_request: &OnRequest,
        wake: impl Fn() + 'static,
    ) -> Result<Self, DragError> {
        check(items)?;
        let system = |why: &str| DragError::System(why.to_owned());
        let mtm = MainThreadMarker::new().ok_or_else(|| system("not on the main thread"))?;
        let app = NSApplication::sharedApplication(mtm);
        let window = app.keyWindow().or_else(|| app.mainWindow());
        let window = window.ok_or_else(|| system("no window to drag from"))?;
        let view = window.contentView();
        let view = view.ok_or_else(|| system("no window to drag from"))?;
        let event = mouse_event(&app, &window).ok_or_else(|| system("no mouse event"))?;
        let at = view.convertPoint_fromView(event.locationInWindow(), None);

        let queue = NSOperationQueue::new();
        let dragged: Vec<_> = items
            .iter()
            .enumerate()
            .map(|(nth, item)| dragging_item(nth, item, at, on_request, &queue))
            .collect();
        let allowed = if allow_move {
            NSDragOperation::Copy | NSDragOperation::Move
        } else {
            NSDragOperation::Copy
        };
        let source = Source::new(
            mtm,
            SourceState {
                allowed,
                ended: Cell::new(None),
                wake: Box::new(wake),
            },
        );
        view.beginDraggingSessionWithItems_event_source(
            &NSArray::from_retained_slice(&dragged),
            &event,
            ProtocolObject::from_ref(&*source),
        );
        Ok(Self { source })
    }

    /// How the drag ended; `None` while it is under way.
    pub fn outcome(&self) -> Option<Outcome> {
        self.source.ivars().ended.get()
    }
}

/// The press or drag being handled, or one like it: a drag can only begin from such an event.
fn mouse_event(app: &NSApplication, window: &NSWindow) -> Option<Retained<NSEvent>> {
    let current = app.currentEvent().filter(|e| {
        matches!(
            e.r#type(),
            NSEventType::LeftMouseDown | NSEventType::LeftMouseDragged
        )
    });
    current.or_else(|| {
        NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
            NSEventType::LeftMouseDragged,
            window.mouseLocationOutsideOfEventStream(),
            NSEventModifierFlags::empty(),
            app.currentEvent().map_or(0.0, |e| e.timestamp()),
            window.windowNumber(),
            None,
            0,
            1,
            1.0,
        )
    })
}

fn dragging_item(
    nth: usize,
    item: &Item,
    at: NSPoint,
    on_request: &OnRequest,
    queue: &Retained<NSOperationQueue>,
) -> Retained<NSDraggingItem> {
    let (writer, icon) = match item {
        Item::Local(path) => {
            let path = NSString::from_str(&path.to_string_lossy());
            let url = NSURL::fileURLWithPath(&path);
            let icon = NSWorkspace::sharedWorkspace().iconForFile(&path);
            let writer: Retained<ProtocolObject<dyn NSPasteboardWriting>> =
                ProtocolObject::from_retained(url);
            (writer, icon)
        }
        Item::Promise { name, folder } => {
            let provider = provider(
                PromiseState {
                    item: nth,
                    name: name.clone(),
                    on_request: on_request.clone(),
                    queue: queue.clone(),
                },
                *folder,
            );
            (
                ProtocolObject::from_retained(provider),
                icon_for(name, *folder),
            )
        }
    };
    let item = NSDraggingItem::initWithPasteboardWriter(NSDraggingItem::alloc(), &writer);
    let shift = STEP * nth.min(SPREAD) as f64;
    let origin = NSPoint::new(at.x - ICON / 2.0 + shift, at.y - ICON / 2.0 - shift);
    let frame = NSRect::new(origin, NSSize::new(ICON, ICON));
    // SAFETY: the contents are an NSImage, one of the two types AppKit takes here.
    unsafe { item.setDraggingFrame_contents(frame, Some(&icon)) };
    item
}

fn provider(state: PromiseState, folder: bool) -> Retained<NSFilePromiseProvider> {
    // Only these fixed types: AppKit raises an exception for one it does not know.
    let kind = if folder {
        ns_string!("public.folder")
    } else {
        ns_string!("public.data")
    };
    let delegate = Promise::new(state);
    let provider = NSFilePromiseProvider::initWithFileType_delegate(
        NSFilePromiseProvider::alloc(),
        kind,
        ProtocolObject::from_ref(&*delegate),
    );
    let keep: &AnyObject = &delegate;
    // The provider does not keep its delegate alive, and the pasteboard keeps the provider for
    // as long as a receiver may ask.
    // SAFETY: any object may be the user info; nothing reads it back as another type.
    unsafe { provider.setUserInfo(Some(keep)) };
    provider
}

// The replacement needs another framework for the same picture.
#[allow(deprecated)]
fn icon_for(name: &str, folder: bool) -> Retained<NSImage> {
    let kind = if folder {
        "public.folder"
    } else {
        name.rsplit_once('.').map_or("", |(_, ext)| ext)
    };
    NSWorkspace::sharedWorkspace().iconForFileType(&NSString::from_str(kind))
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::mpsc::{Receiver, channel};
    use std::time::Duration;

    const LONG: Duration = Duration::from_secs(10);

    fn promised(folder: bool) -> (Retained<NSFilePromiseProvider>, Receiver<Request>) {
        let (tx, rx) = channel();
        let state = PromiseState {
            item: 3,
            name: "a b.jpg".into(),
            on_request: Arc::new(move |r| tx.send(r).expect("send")),
            queue: NSOperationQueue::new(),
        };
        (provider(state, folder), rx)
    }

    /// Ask for the file as a receiver does; the channel gets whether an error was reported.
    fn ask(provider: &NSFilePromiseProvider) -> Receiver<bool> {
        let (tx, rx) = channel();
        let block = RcBlock::new(move |error: *mut NSError| {
            tx.send(error.is_null()).expect("send");
        });
        let url = NSURL::fileURLWithPath(ns_string!("/tmp/fm drop/a b.jpg"));
        let delegate = provider.delegate().expect("the delegate is kept");
        delegate.filePromiseProvider_writePromiseToURL_completionHandler(provider, &url, &block);
        rx
    }

    #[test]
    fn a_request_carries_the_place_and_reports_back_from_another_thread() {
        let (provider, requests) = promised(false);
        assert_eq!(provider.fileType().to_string(), "public.data");
        let told = ask(&provider);
        let request = requests.recv_timeout(LONG).expect("request");
        assert_eq!(request.item, 3);
        assert_eq!(request.target, PathBuf::from("/tmp/fm drop/a b.jpg"));
        assert!(told.try_recv().is_err(), "told before it was written");
        std::thread::spawn(move || request.written.done(Ok(())))
            .join()
            .expect("thread");
        assert_eq!(told.recv_timeout(LONG), Ok(true));
    }

    #[test]
    fn a_failure_or_a_dropped_request_reaches_the_receiver() {
        let (provider, requests) = promised(true);
        assert_eq!(provider.fileType().to_string(), "public.folder");
        let told = ask(&provider);
        let request = requests.recv_timeout(LONG).expect("request");
        request.written.done(Err("unplugged".into()));
        assert_eq!(told.recv_timeout(LONG), Ok(false));
        let told = ask(&provider);
        drop(requests.recv_timeout(LONG).expect("request"));
        assert_eq!(told.recv_timeout(LONG), Ok(false));
    }
}
