//! Terminal sessions: a pty-backed shell, a VT parser and a plain cell grid.
//!
//! No UI types and no filesystem access: the engine owns sessions, the UI paints
//! [`Snapshot`]s and sends bytes back. All pty I/O runs on helper threads.

mod a11y;
mod charset;
mod clip;
mod cwd;
mod emulator;
mod find_text;
mod links;
mod mouse;
mod queries;
mod quote;
mod session;
mod shell;

pub use a11y::{MAX_SCAN_ROWS, RowRead, RowText, join_rows, sanitize};
pub use emulator::{
    Cell, Color, Emulator, Erase, MAX_COLS, MAX_ROWS, MIN_SIZE, SCROLLBACK, Snapshot,
};
pub use find_text::{Line, Numbering, TermText, TextCopy};
pub use links::{Link, LinkSpan, link_at};
pub use mouse::{
    MouseAction, MouseButton, MouseEvent, MouseProtocol, MouseProtocolEncoding, MouseProtocolMode,
};
pub use quote::{Dialect, cd_command, path_arg};
pub use session::{MAX_INPUT, PUMP_BUDGET, Pump, Status, TermSession, spawn_env_allowed};
pub use shell::Shell;
