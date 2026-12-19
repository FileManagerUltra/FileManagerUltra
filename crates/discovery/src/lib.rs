//! LAN host discovery and the virtual read-only `network:///` folder.

mod hosts;
mod mdns;
mod mdns_unicast;
mod netbios;
mod network_fs;
mod trace;
mod wsd;

pub use hosts::{BLOCKED_AFTER_ROUNDS, Host, HostList, MAX_HOSTS, Seen, Service, sanitize_name};
pub use network_fs::NetworkFs;
pub use trace::{Trace, TraceLevel};
pub use wsd::parse_xaddrs;
