//! Phones and other MTP devices (OpenSpec change `add-phone-backend`).
//!
//! Layers, bottom up: [`codec`] (containers and primitive types, pure), [`dataset`] (device,
//! storage and object info, property lists), [`ops`] (codes), [`session`] (transactions
//! over a [`session::Transport`]), and [`fake`] (an in-process device for tests). The
//! [`usb`] transport (nusb, Linux and macOS), and [`MtpFs`], the `Vfs` for `mtp://`.
//! On Windows, phones go through Windows Portable Devices instead (`wpd`, over `fm-winmtp`);
//! both sit behind [`device::Device`]. Optional ADB follows. Everything a device sends is untrusted: sizes are
//! checked before use and nothing is allocated from a reported length.

pub mod adb;
pub mod codec;
pub mod dataset;
pub mod device;
pub mod events;
mod fs;
mod log;
pub mod ops;
pub mod session;
pub mod usb;
#[cfg(windows)]
mod wpd;

pub use fs::{
    AdbConnector, CHARGING_ONLY, Connector, FastPath, MAX_SPOOL, MtpFs, PRIMARY_ROOT, PhoneInfo,
    Resetter, TransportConnector, UNLOCK, device_key, opens_later, phones, says_disconnected,
};
pub use log::{LogLevel, set_log};

#[cfg(any(test, feature = "fake"))]
pub mod fake;
