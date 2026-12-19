//! The shared, capped list of discovered hosts.

use std::net::IpAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use crate::trace::{Trace, TraceLevel};

/// Hard cap on remembered hosts (hostile networks can announce unbounded names).
pub const MAX_HOSTS: usize = 512;
const MAX_NAME_CHARS: usize = 64;

/// What a host offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Service {
    Smb,
    Sftp,
}

/// Which discovery paths reported a host.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Seen {
    /// The `mdns-sd` listener: multicast answers and announcements on port 5353.
    pub listener: bool,
    /// A direct (legacy-unicast) mDNS question.
    pub query: bool,
    pub wsd: bool,
}

/// The path an upsert comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Source {
    Listener,
    Query,
    Wsd,
}

impl Source {
    fn how(self) -> &'static str {
        match self {
            Source::Listener => "an mDNS announcement (multicast)",
            Source::Query => "an answer to a direct mDNS question",
            Source::Wsd => "WS-Discovery",
        }
    }
}

impl Service {
    fn label(self) -> &'static str {
        match self {
            Service::Smb => "File Sharing",
            Service::Sftp => "Remote Control (SFTP)",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Host {
    /// Announcement identity (mDNS full name or `ws:<ip>`), used for removal.
    pub key: String,
    pub name: String,
    pub addr: IpAddr,
    pub smb: Option<u16>,
    pub sftp: Option<u16>,
    pub seen: Seen,
}

/// Clean an announced name for display: no control characters or path separators, capped.
pub fn sanitize_name(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, '/' | '\\'))
        .take(MAX_NAME_CHARS)
        .collect();
    cleaned.trim().to_string()
}

/// Whether `ip` is usable as a connect target (link-local v6 needs a scope we do not keep).
pub fn usable(ip: &IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => !v4.is_unspecified() && !v4.is_multicast() && !v4.is_loopback(),
        IpAddr::V6(v6) => {
            !v6.is_unspecified()
                && !v6.is_multicast()
                && !v6.is_loopback()
                && (v6.segments()[0] & 0xffc0) != 0xfe80
        }
    }
}

#[derive(Debug, Default)]
struct Inner {
    hosts: Vec<Host>,
    /// Completed rounds of direct mDNS questions.
    query_rounds: usize,
}

/// The discovered hosts, shared by the folder and its discovery threads. The second field
/// is the stop flag the folder sets when it is dropped; the third is where discovery
/// reports what it did.
#[derive(Clone, Debug, Default)]
pub struct HostList(Arc<Mutex<Inner>>, Arc<AtomicBool>, Trace);

/// Rounds of direct questions after which a host the listener never reported means its
/// announcements are blocked.
pub const BLOCKED_AFTER_ROUNDS: usize = 2;

impl HostList {
    pub fn new() -> Self {
        Self::default()
    }

    /// Where discovery reports what it did (the app's Console).
    pub fn trace(&self) -> &Trace {
        &self.2
    }

    /// Record `service` for the announcement `key` (the listener, or `ws:<ip>` for
    /// WS-Discovery). Returns `false` if rejected.
    pub fn upsert(&self, key: &str, name: &str, addr: IpAddr, service: Service, port: u16) -> bool {
        let source = if key.starts_with("ws:") {
            Source::Wsd
        } else {
            Source::Listener
        };
        self.upsert_from(source, key, name, addr, service, port)
    }

    /// Record a host named by the answer to a direct mDNS question.
    pub fn upsert_queried(
        &self,
        key: &str,
        name: &str,
        addr: IpAddr,
        service: Service,
        port: u16,
    ) -> bool {
        self.upsert_from(Source::Query, key, name, addr, service, port)
    }

    fn upsert_from(
        &self,
        source: Source,
        key: &str,
        name: &str,
        addr: IpAddr,
        service: Service,
        port: u16,
    ) -> bool {
        let name = sanitize_name(name);
        if name.is_empty() || !usable(&addr) || port == 0 {
            return false;
        }
        let Ok(mut inner) = self.0.lock() else {
            return false;
        };
        let hosts = &mut inner.hosts;
        let idx = match hosts.iter().position(|h| h.addr == addr) {
            Some(i) => i,
            None => {
                if hosts.len() >= MAX_HOSTS {
                    return false;
                }
                hosts.push(Host {
                    key: key.to_string(),
                    name: name.clone(),
                    addr,
                    smb: None,
                    sftp: None,
                    seen: Seen::default(),
                });
                hosts.len() - 1
            }
        };
        let mut news = None;
        if let Some(h) = hosts.get_mut(idx) {
            // A real name beats the bare address a WS-Discovery reply gives us.
            if h.name == h.addr.to_string() || !key.starts_with("ws:") {
                h.name = name;
                h.key = key.to_string();
            }
            let slot = match service {
                Service::Smb => &mut h.smb,
                Service::Sftp => &mut h.sftp,
            };
            let new_service = *slot != Some(port);
            *slot = Some(port);
            let seen = match source {
                Source::Listener => &mut h.seen.listener,
                Source::Query => &mut h.seen.query,
                Source::Wsd => &mut h.seen.wsd,
            };
            let new_path = !*seen;
            *seen = true;
            if new_service || new_path {
                news = Some((h.name.clone(), h.addr));
            }
        }
        drop(inner);
        // Only the first sighting of each host, service and path: bounded by the cap.
        if let Some((name, addr)) = news {
            self.2.emit(TraceLevel::Info, || {
                // WS-Discovery names a host only by its address until mDNS or NetBIOS
                // gives the real name.
                let who = if name == addr.to_string() {
                    "A host".to_string()
                } else {
                    name
                };
                format!(
                    "{who} at {addr}: {} on port {port}, found by {}",
                    service.label(),
                    source.how()
                )
            });
        }
        true
    }

    pub fn contains_addr(&self, addr: &IpAddr) -> bool {
        self.0
            .lock()
            .map(|i| i.hosts.iter().any(|x| &x.addr == addr))
            .unwrap_or(false)
    }

    /// Drop the host announced under `key` (mDNS goodbye).
    pub fn remove_key(&self, key: &str) {
        if let Ok(mut inner) = self.0.lock() {
            inner.hosts.retain(|h| h.key != key);
        }
    }

    pub fn snapshot(&self) -> Vec<Host> {
        self.0.lock().map(|i| i.hosts.clone()).unwrap_or_default()
    }

    /// Rounds of direct mDNS questions finished so far.
    pub fn query_rounds(&self) -> usize {
        self.0.lock().map(|i| i.query_rounds).unwrap_or(0)
    }

    /// A round of direct mDNS questions finished.
    pub fn query_round_done(&self) {
        if let Ok(mut inner) = self.0.lock() {
            inner.query_rounds = inner.query_rounds.saturating_add(1);
        }
    }

    /// Whether mDNS announcements seem blocked: after [`BLOCKED_AFTER_ROUNDS`] rounds of
    /// direct questions, a host answered them that the listener never reported.
    pub fn announcements_blocked(&self) -> bool {
        self.0
            .lock()
            .map(|i| {
                i.query_rounds >= BLOCKED_AFTER_ROUNDS
                    && i.hosts.iter().any(|h| h.seen.query && !h.seen.listener)
            })
            .unwrap_or(false)
    }

    /// Tell every discovery thread using this list to finish.
    pub fn stop(&self) {
        self.1.store(true, Ordering::Relaxed);
    }

    /// The folder that owned the list is gone ([`HostList::stop`]), or only the caller
    /// still holds it: discovery threads end. Each thread holds its own clone, so the
    /// count alone never reaches one while several run.
    pub fn orphaned(&self) -> bool {
        self.1.load(Ordering::Relaxed) || Arc::strong_count(&self.0) == 1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    #[test]
    fn each_host_service_and_path_is_logged_once() {
        let (trace, lines) = crate::trace::tests::recording();
        let l = HostList(Arc::default(), Arc::default(), trace);
        l.upsert_queried("nas.", "nas", ip("10.0.0.2"), Service::Smb, 445);
        l.upsert_queried("nas.", "nas", ip("10.0.0.2"), Service::Smb, 445);
        l.upsert_queried("nas.", "nas", ip("10.0.0.2"), Service::Sftp, 22);
        l.upsert("ws:10.0.0.2", "10.0.0.2", ip("10.0.0.2"), Service::Smb, 445);
        let got: Vec<String> = lines.lock().unwrap().iter().map(|l| l.1.clone()).collect();
        assert_eq!(
            got,
            [
                "nas at 10.0.0.2: File Sharing on port 445, found by an answer to a direct mDNS question",
                "nas at 10.0.0.2: Remote Control (SFTP) on port 22, found by an answer to a direct mDNS question",
                "nas at 10.0.0.2: File Sharing on port 445, found by WS-Discovery",
            ]
        );
        let (trace, lines) = crate::trace::tests::recording();
        let l = HostList(Arc::default(), Arc::default(), trace);
        l.upsert("ws:10.0.0.3", "10.0.0.3", ip("10.0.0.3"), Service::Smb, 445);
        assert_eq!(
            lines.lock().unwrap()[0].1,
            "A host at 10.0.0.3: File Sharing on port 445, found by WS-Discovery"
        );
    }

    #[test]
    fn sanitizes_names() {
        assert_eq!(sanitize_name("a\u{0}b/c\\d\n"), "abcd");
        assert_eq!(
            sanitize_name(&"x".repeat(500)).chars().count(),
            MAX_NAME_CHARS
        );
        assert_eq!(sanitize_name("  \t "), "");
    }

    #[test]
    fn rejects_unusable_addresses() {
        let l = HostList::new();
        for a in ["0.0.0.0", "127.0.0.1", "224.0.0.1", "fe80::1", "::1"] {
            assert!(!l.upsert("k", "h", ip(a), Service::Smb, 445), "{a}");
        }
        assert!(!l.upsert("k", "h", ip("10.0.0.1"), Service::Smb, 0));
        assert!(!l.upsert("k", "", ip("10.0.0.1"), Service::Smb, 445));
        assert!(l.snapshot().is_empty());
    }

    #[test]
    fn merges_services_and_prefers_real_names() {
        let l = HostList::new();
        l.upsert("ws:10.0.0.2", "10.0.0.2", ip("10.0.0.2"), Service::Smb, 445);
        l.upsert(
            "nas._smb._tcp.local.",
            "nas",
            ip("10.0.0.2"),
            Service::Smb,
            445,
        );
        l.upsert(
            "nas._sftp-ssh._tcp.local.",
            "nas",
            ip("10.0.0.2"),
            Service::Sftp,
            22,
        );
        l.upsert("ws:10.0.0.2", "10.0.0.2", ip("10.0.0.2"), Service::Smb, 445);
        let hosts = l.snapshot();
        assert_eq!(hosts.len(), 1);
        assert_eq!(hosts[0].name, "nas");
        assert_eq!((hosts[0].smb, hosts[0].sftp), (Some(445), Some(22)));
    }

    #[test]
    fn a_host_seen_by_listener_and_query_is_listed_once() {
        let l = HostList::new();
        l.upsert_queried(
            "nas._smb._tcp.local.",
            "nas",
            ip("10.0.0.2"),
            Service::Smb,
            445,
        );
        l.upsert(
            "nas._smb._tcp.local.",
            "nas",
            ip("10.0.0.2"),
            Service::Smb,
            445,
        );
        l.upsert_queried(
            "nas._sftp-ssh._tcp.local.",
            "nas",
            ip("10.0.0.2"),
            Service::Sftp,
            22,
        );
        let hosts = l.snapshot();
        assert_eq!(hosts.len(), 1);
        assert_eq!((hosts[0].smb, hosts[0].sftp), (Some(445), Some(22)));
        assert_eq!(
            hosts[0].seen,
            Seen {
                listener: true,
                query: true,
                wsd: false
            }
        );
    }

    #[test]
    fn a_queried_name_replaces_the_bare_ws_discovery_address() {
        let l = HostList::new();
        l.upsert("ws:10.0.0.2", "10.0.0.2", ip("10.0.0.2"), Service::Smb, 445);
        l.upsert_queried(
            "nas._smb._tcp.local.",
            "nas",
            ip("10.0.0.2"),
            Service::Smb,
            445,
        );
        let hosts = l.snapshot();
        assert_eq!(
            (hosts[0].name.as_str(), hosts[0].key.as_str()),
            ("nas", "nas._smb._tcp.local.")
        );
        assert!(hosts[0].seen.wsd && hosts[0].seen.query);
    }

    #[test]
    fn blocked_only_after_rounds_with_a_host_the_listener_missed() {
        let l = HostList::new();
        l.upsert_queried(
            "nas._smb._tcp.local.",
            "nas",
            ip("10.0.0.2"),
            Service::Smb,
            445,
        );
        l.query_round_done();
        assert!(!l.announcements_blocked(), "one round is not enough");
        l.query_round_done();
        assert!(l.announcements_blocked());
        l.upsert(
            "nas._smb._tcp.local.",
            "nas",
            ip("10.0.0.2"),
            Service::Smb,
            445,
        );
        assert!(
            !l.announcements_blocked(),
            "the listener heard it after all"
        );
        let quiet = HostList::new();
        quiet.query_round_done();
        quiet.query_round_done();
        assert!(!quiet.announcements_blocked(), "nobody answered at all");
        // WS-Discovery replies pass the firewall too: they say nothing about announcements.
        let ws = HostList::new();
        ws.upsert("ws:10.0.0.3", "10.0.0.3", ip("10.0.0.3"), Service::Smb, 445);
        ws.query_round_done();
        ws.query_round_done();
        assert!(!ws.announcements_blocked());
    }

    #[test]
    fn caps_and_removes() {
        let l = HostList::new();
        for i in 0..(MAX_HOSTS + 50) {
            let a = IpAddr::from([10, 1, (i / 250) as u8, (i % 250 + 1) as u8]);
            l.upsert(&format!("k{i}"), "h", a, Service::Smb, 445);
        }
        assert_eq!(l.snapshot().len(), MAX_HOSTS);
        l.remove_key("k0");
        assert_eq!(l.snapshot().len(), MAX_HOSTS - 1);
    }
}
