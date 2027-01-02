//! Dragging files out of the window on macOS.
//!
//! Files on this Mac are offered as file URLs. Files and folders on a phone or server are
//! offered as file promises (`NSFilePromiseProvider`): the receiver says where it wants them,
//! and the application writes them there. This crate never touches a file itself; it passes
//! each request on, with a [`Written`] to report how it went. On other systems every call
//! reports [`DragError::Unsupported`].

#[cfg(target_os = "macos")]
mod appkit;

use std::path::PathBuf;
use std::sync::Arc;

pub use fm_dragout::{DragError, Outcome};

#[cfg(target_os = "macos")]
pub use appkit::Drag;

/// One dragged item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Item {
    /// A file or folder on this Mac (absolute path).
    Local(PathBuf),
    /// A file or folder that is written once the receiver says where. The name is a safe one
    /// (`fm_dragout::remote::safe_name`).
    Promise { name: String, folder: bool },
}

/// A receiver wants item `item` at `target`.
#[derive(Debug)]
pub struct Request {
    /// Index in the dragged items.
    pub item: usize,
    pub target: PathBuf,
    pub written: Written,
}

/// Called on a background thread for every item a receiver takes.
pub type OnRequest = Arc<dyn Fn(Request) + Send + Sync>;

/// Tells the receiver that its file is complete, or that it failed. Dropping it is a failure,
/// so a receiver never waits for nothing.
pub struct Written(Option<Tell>);

type Tell = Box<dyn FnOnce(Result<(), String>) + Send>;

impl Written {
    pub fn new(tell: impl FnOnce(Result<(), String>) + Send + 'static) -> Self {
        Self(Some(Box::new(tell)))
    }

    pub fn done(mut self, result: Result<(), String>) {
        if let Some(tell) = self.0.take() {
            tell(result);
        }
    }
}

impl Drop for Written {
    fn drop(&mut self) {
        if let Some(tell) = self.0.take() {
            tell(Err("the files could not be handed over".to_owned()));
        }
    }
}

impl std::fmt::Debug for Written {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Written")
    }
}

/// Refuse what no receiver could use.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn check(items: &[Item]) -> Result<(), DragError> {
    if items.is_empty() {
        return Err(DragError::BadPayload("nothing to drag".into()));
    }
    if items.len() > fm_dragout::MAX_PATHS {
        return Err(DragError::BadPayload(format!(
            "at most {} items can be dragged out at once",
            fm_dragout::MAX_PATHS
        )));
    }
    let bad = items.iter().any(|item| match item {
        Item::Local(path) => !path.is_absolute() || path.to_str().is_none_or(|p| p.contains('\0')),
        Item::Promise { name, .. } => fm_dragout::remote::safe_name(name) != *name,
    });
    if bad {
        return Err(DragError::BadPayload("unusable file name".into()));
    }
    Ok(())
}

/// A running drag. Keep it until [`Drag::outcome`] says how it ended.
#[cfg(not(target_os = "macos"))]
#[derive(Debug)]
pub struct Drag(());

#[cfg(not(target_os = "macos"))]
impl Drag {
    /// Begin dragging `items` from the window in use. Call it on the main thread while the
    /// mouse button is held; it returns at once. Receivers may only copy, unless `allow_move`.
    /// `wake` is called when the drag has ended.
    pub fn start(
        _items: &[Item],
        _allow_move: bool,
        _on_request: &OnRequest,
        _wake: impl Fn() + 'static,
    ) -> Result<Self, DragError> {
        Err(DragError::Unsupported("only macOS is implemented"))
    }

    pub fn outcome(&self) -> Option<Outcome> {
        None
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    #[test]
    fn hostile_items_are_refused() {
        let promise = |name: &str| Item::Promise {
            name: name.into(),
            folder: false,
        };
        assert!(check(&[promise("a.jpg"), Item::Local("/tmp/a".into())]).is_ok());
        for bad in [
            promise("../a"),
            promise("a/b"),
            promise(""),
            Item::Local("a".into()),
            Item::Local("/tmp/a\0b".into()),
        ] {
            assert!(check(std::slice::from_ref(&bad)).is_err(), "{bad:?}");
        }
        assert!(check(&[]).is_err());
        assert!(check(&vec![promise("a"); fm_dragout::MAX_PATHS + 1]).is_err());
    }

    #[test]
    fn a_receiver_is_told_once_also_when_the_request_is_dropped() {
        let (tx, rx) = channel();
        let other = tx.clone();
        Written::new(move |r| tx.send(r.is_ok()).expect("send")).done(Ok(()));
        drop(Written::new(move |r| other.send(r.is_ok()).expect("send")));
        assert_eq!(rx.iter().collect::<Vec<_>>(), [true, false]);
    }
}
