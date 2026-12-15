//! The ADB fast path (change `add-phone-backend`, decision D3b): when the user turned on USB
//! debugging on the phone and switched the fast path on for it, transfers go over ADB's file
//! sync protocol instead of MTP.
//!
//! Layers: [`packet`] (messages), [`key`] (the in-memory session key and Android's public
//! key format), [`conn`] (handshake, authentication, streams), [`sync`] (stat, list, receive,
//! send), [`shell`] (one-shot commands: make folders, move, remove), and [`fake`] (an in-process phone for tests). The USB side reuses
//! [`crate::usb::UsbTransport`] on the phone's ADB interface ([`crate::usb::adb_candidates`]).
//! This module never turns USB debugging on or asks for it.

pub mod conn;
pub mod key;
pub mod packet;
pub mod shell;
pub mod sync;

#[cfg(any(test, feature = "fake"))]
pub mod fake;

pub use conn::{AdbError, Banner, Channel, Connection, PROMPT, Shared, Stream};
pub use key::{AdbKey, KeyError};
pub use sync::{Dirent, Stat, Sync};
