//! SSH/SFTP backend (change 4): `russh` + `russh-sftp`, one tokio runtime owned by this
//! crate, bridged to the blocking [`Vfs`](fm_vfs::Vfs) contract with `Handle::block_on`.
//! No other crate depends on tokio.

mod access;
mod algorithms;
mod connect;
mod fs;
mod rt;
mod trace;
mod waits;

#[cfg(all(feature = "test-server", unix))]
pub mod testserver;

#[cfg(feature = "test-server")]
pub use connect::set_connect_limit_for_tests;
pub use connect::{
    AuthMethod, ConnectParams, HostKeyInfo, HostKeyVerdict, HostKeyVerifier, Protection, RejectAll,
    connect, connect_traced,
};
pub use fs::SftpFs;
pub use rt::{DEFAULT_KEEPALIVE_SECS, DEFAULT_OP_TIMEOUT_SECS, is_transport_error, set_timeouts};
pub use secrecy::SecretString;
pub use trace::Trace;
