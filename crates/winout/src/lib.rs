//! Dragging local files out of the window on Windows: when an in-app drag leaves the window
//! the same files continue as a native OLE drag, so Explorer, browsers, mail and chat
//! clients can receive them. winit can receive drops but cannot start one.
//!
//! [`drag`] blocks inside `DoDragDrop` until the button is released or Escape is pressed,
//! so it must run on the UI thread that owns the window the button was pressed in (OLE reads
//! the button state and takes the mouse capture from the calling thread). The files are
//! never read, copied, staged or deleted here; a receiver that performs a "move" does so
//! itself. [`drag_remote`] offers files that have no path here (on a phone or server): their
//! contents are read when the receiver asks. On other platforms every drag is `Unsupported`.

use std::path::PathBuf;

use fm_dragout::remote::{List, Progress, RemoteItem, checked};
pub use fm_dragout::{DragError, Outcome};

#[cfg_attr(not(windows), allow(dead_code))]
mod descriptors;
#[cfg(windows)]
mod ole;
mod paths;

pub use paths::{dropfiles, wide_paths};

/// Drag `paths` (absolute local paths) from the current pointer position and wait for the
/// result. The primary mouse button must be held. The receiver may only copy, unless
/// `allow_move` (the user held Shift): Explorer moves a file on the same drive when a
/// source allows it.
pub fn drag(paths: Vec<PathBuf>, allow_move: bool) -> Result<Outcome, DragError> {
    let blob = dropfiles(&wide_paths(&paths)?)?;
    run(blob, allow_move)
}

/// Drag files that have no path on this computer; the rules of [`drag`] apply. The receiver may
/// only copy, and may go on reading after this returned, until `progress` is over.
///
/// With folders among `items`, `list` gives everything in them; it is called after the drop,
/// on another thread.
pub fn drag_remote(
    items: Vec<RemoteItem>,
    list: Option<List>,
    progress: Progress,
) -> Result<Outcome, DragError> {
    let items = checked(items)?;
    #[cfg(windows)]
    {
        ole::remote::run(items, list, progress)
    }
    #[cfg(not(windows))]
    {
        let _ = (items, list, progress);
        Err(DragError::Unsupported("only Windows is implemented"))
    }
}

/// Where the pointer is on the screen, in physical pixels. winit reports files dropped from
/// another application without a position and sees no pointer during such a drag, so the app
/// asks when a drop arrives. `None` when the system does not say, and on other platforms.
pub fn pointer_on_screen() -> Option<(i32, i32)> {
    #[cfg(windows)]
    return ole::pointer_on_screen();
    #[cfg(not(windows))]
    None
}

#[cfg(windows)]
fn run(blob: Vec<u8>, allow_move: bool) -> Result<Outcome, DragError> {
    ole::run(blob, allow_move)
}

#[cfg(not(windows))]
fn run(_blob: Vec<u8>, _allow_move: bool) -> Result<Outcome, DragError> {
    Err(DragError::Unsupported("only Windows is implemented"))
}

#[cfg(all(test, not(windows)))]
mod tests {
    use super::*;

    #[test]
    fn other_platforms_report_unsupported_after_validating() {
        assert!(matches!(
            drag(vec![PathBuf::from("/a")], false),
            Err(DragError::Unsupported(_))
        ));
        assert!(matches!(
            drag(Vec::new(), false),
            Err(DragError::BadPayload(_))
        ));
    }
}
