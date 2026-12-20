use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use fm_vfs::{Entry, EntryKind, FmError, Scheme, SpaceInfo, Vfs, VfsUri, WriteOpts};
use mdns_sd::ServiceDaemon;

use crate::hosts::{Host, HostList, sanitize_name};
use crate::trace::TraceLevel;

const WSD_INTERVAL: Duration = Duration::from_secs(10);
/// How long a probe waits for a round of direct questions and WS-Discovery to finish.
const PROBE_WAIT: Duration = Duration::from_secs(12);
/// A probe always gives WS-Discovery (4 s of listening) this long before reporting.
const PROBE_MIN: Duration = Duration::from_secs(5);
/// Hosts reached by address (typed `\\host` or `smb://host`) kept in the folder this run.
pub const MAX_VISITED: usize = 64;

fn read_only() -> FmError {
    FmError::Unsupported("the Network folder is read-only")
}

/// The `network:///` folder: one entry per discovered SMB host, linking to the host's own
/// `smb://` root. SFTP hosts are found too, but the SFTP pane lists them
/// ([`NetworkFs::sftp_hosts`]). Discovery starts on the first listing.
#[derive(Default)]
pub struct NetworkFs {
    hosts: HostList,
    started: OnceLock<()>,
    daemon: Mutex<Option<ServiceDaemon>>,
    /// Host roots opened by address that discovery may never announce, oldest first.
    visited: Mutex<Vec<VfsUri>>,
    /// Listings of the folder, which pace the direct mDNS questions.
    activity: crate::mdns_unicast::Activity,
    /// Set to make WS-Discovery probe at once.
    wsd_now: Arc<AtomicBool>,
    /// A probe is running (one at a time).
    probing: Arc<AtomicBool>,
}

impl Drop for NetworkFs {
    /// Discovery threads end with the folder: they would otherwise keep their sockets and
    /// probe for the rest of the process (each holds a clone of the host list).
    fn drop(&mut self) {
        self.hosts.stop();
        if let Ok(mut slot) = self.daemon.lock()
            && let Some(daemon) = slot.take()
        {
            let _ = daemon.shutdown();
        }
    }
}

impl std::fmt::Debug for NetworkFs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NetworkFs").finish_non_exhaustive()
    }
}

impl NetworkFs {
    pub fn new() -> Self {
        Self::default()
    }

    /// A folder over a fixed host list that never touches the network (tests).
    pub fn fixed(hosts: HostList) -> Self {
        let mut fs = Self::default();
        fs.hosts = hosts;
        let _ = fs.started.set(());
        fs
    }

    /// The live host list (tests and the engine can seed or inspect it).
    pub fn hosts(&self) -> &HostList {
        &self.hosts
    }

    /// Ask the network again soon (direct mDNS questions), for example after a firewall
    /// or network change. Does nothing for a [`NetworkFs::fixed`] folder.
    pub fn requery(&self) {
        self.activity.force();
        if let Ok(slot) = self.daemon.lock()
            && let Some(daemon) = slot.as_ref()
        {
            crate::mdns::rebrowse(daemon, &self.hosts);
        }
    }

    /// Ask every discovery path at once and report what each one hears to the trace: the
    /// interfaces, every host with the paths that found it, the listener's counters and
    /// whether announcements look blocked. Returns at once; the report follows within
    /// [`PROBE_WAIT`]. `false` when a probe is already running.
    pub fn probe(&self) -> bool {
        if self.probing.swap(true, Ordering::Relaxed) {
            return false;
        }
        self.start();
        let trace = self.hosts.trace();
        trace.forget();
        let before = self.hosts.query_rounds();
        self.requery();
        self.wsd_now.store(true, Ordering::Relaxed);
        let hosts = self.hosts.clone();
        let probing = self.probing.clone();
        let daemon = self.daemon.lock().ok().and_then(|d| d.clone());
        let spawned = std::thread::Builder::new()
            .name("fm-net-probe".into())
            .spawn(move || {
                let start = Instant::now();
                while !hosts.orphaned()
                    && start.elapsed() < PROBE_WAIT
                    && (hosts.query_rounds() == before || start.elapsed() < PROBE_MIN)
                {
                    std::thread::sleep(Duration::from_millis(250));
                }
                if !hosts.orphaned() {
                    report(&hosts, daemon.as_ref(), hosts.query_rounds() > before);
                }
                probing.store(false, Ordering::Relaxed);
            });
        if let Err(e) = spawned {
            self.probing.store(false, Ordering::Relaxed);
            trace.emit(TraceLevel::Warn, || {
                format!("The network probe could not start: {e}")
            });
            return false;
        }
        true
    }

    /// Whether mDNS announcements seem blocked (a firewall drops them): a host answered
    /// direct questions but the listener never reported it.
    pub fn announcements_blocked(&self) -> bool {
        self.hosts.announcements_blocked()
    }

    /// Keep the host of `uri` (an `smb://` location that just listed) in the folder, so a
    /// host typed by address shows in the Network tree. `true` when it is new. Capped at
    /// [`MAX_VISITED`]; the oldest host makes room.
    pub fn remember_host(&self, uri: &VfsUri) -> bool {
        if uri.scheme() != Scheme::Smb {
            return false;
        }
        let mut root = uri.clone();
        while let Some(parent) = root.parent() {
            root = parent;
        }
        let Ok(mut visited) = self.visited.lock() else {
            return false;
        };
        if visited.contains(&root) {
            return false;
        }
        if visited.len() >= MAX_VISITED {
            visited.remove(0);
        }
        visited.push(root);
        true
    }

    /// The SFTP hosts found on the network, as (display name, `sftp://addr[:port]/`), for the
    /// SFTP pane's server list. Counts as a listing of the folder: it starts discovery and
    /// keeps the direct questions going (hosts behind a firewall show here too).
    pub fn sftp_hosts(&self) -> Vec<(String, VfsUri)> {
        self.start();
        self.activity.listed(Instant::now());
        self.hosts
            .snapshot()
            .iter()
            .filter_map(|host| {
                let port = host.sftp?;
                let port = if port == 22 {
                    String::new()
                } else {
                    format!(":{port}")
                };
                let uri = VfsUri::parse(&format!("sftp://{}{port}/", address(host))).ok()?;
                Some((host.name.clone(), uri))
            })
            .collect()
    }

    fn start(&self) {
        if self.started.set(()).is_err() {
            return;
        }
        if let Ok(mut slot) = self.daemon.lock() {
            *slot = crate::mdns::start(&self.hosts);
        }
        let hosts = self.hosts.clone();
        let now = self.wsd_now.clone();
        if let Err(e) = std::thread::Builder::new()
            .name("fm-wsd".into())
            .spawn(move || crate::wsd::run(hosts, WSD_INTERVAL, now))
        {
            log::debug!("ws-discovery thread: {e}");
        }
        let hosts = self.hosts.clone();
        let activity = self.activity.clone();
        if let Err(e) = std::thread::Builder::new()
            .name("fm-mdns-ask".into())
            .spawn(move || crate::mdns_unicast::run(hosts, activity))
        {
            log::debug!("mdns questions thread: {e}");
        }
    }
}

/// The probe's report: one entry with the interfaces, every host and the verdict.
fn report(hosts: &HostList, daemon: Option<&ServiceDaemon>, asked: bool) {
    let trace = hosts.trace();
    let found = hosts.snapshot();
    let blocked = hosts.announcements_blocked();
    trace.emit(TraceLevel::Info, || {
        let mut lines = vec![format!(
            "Network probe: {} host{} found",
            found.len(),
            if found.len() == 1 { "" } else { "s" }
        )];
        lines.push(format!("interfaces: {}", interfaces_line()));
        if !asked {
            lines.push("no round of direct mDNS questions finished in time".to_string());
        }
        for h in found.iter().take(64) {
            lines.push(host_line(h));
        }
        if found.len() > 64 {
            lines.push(format!("… and {} more hosts", found.len() - 64));
        }
        match daemon.and_then(crate::mdns::counters) {
            Some(c) => lines.push(format!("mDNS listener counters: {c}")),
            None => lines.push("mDNS listener: not running".to_string()),
        }
        lines.push(if blocked {
            "verdict: hosts answer direct questions but their announcements never reached the \
             listener: multicast to port 5353 does not arrive. A firewall, the network adapter \
             or its driver, or the router may be dropping it; the app still finds these hosts \
             by asking them directly"
                .to_string()
        } else if found.iter().any(|h| h.seen.listener) {
            "verdict: announcements arrive".to_string()
        } else {
            "verdict: nothing to compare yet (no host answered direct questions)".to_string()
        });
        lines.join("\n")
    });
}

fn interfaces_line() -> String {
    let Ok(all) = if_addrs::get_if_addrs() else {
        return "unknown (the list could not be read)".to_string();
    };
    let v4 = all.into_iter().filter_map(|i| match i.addr {
        if_addrs::IfAddr::V4(v4) if !v4.ip.is_loopback() => Some((i.name, v4.ip, v4.netmask)),
        _ => None,
    });
    let text = crate::mdns_unicast::describe(v4.take(16));
    if text.is_empty() {
        "none".to_string()
    } else {
        text
    }
}

fn host_line(h: &Host) -> String {
    let mut offers = Vec::new();
    if let Some(p) = h.smb {
        offers.push(format!("File Sharing {p}"));
    }
    if let Some(p) = h.sftp {
        offers.push(format!("SFTP {p}"));
    }
    let yes = |b: bool| if b { "yes" } else { "no" };
    format!(
        "{} at {}: {}; announcement {}, direct question {}, WS-Discovery {}",
        h.name,
        h.addr,
        offers.join(", "),
        yes(h.seen.listener),
        yes(h.seen.query),
        yes(h.seen.wsd)
    )
}

/// A host's address as a URI authority (IPv6 bracketed).
fn address(host: &Host) -> String {
    match host.addr {
        std::net::IpAddr::V4(a) => a.to_string(),
        std::net::IpAddr::V6(a) => format!("[{a}]"),
    }
}

/// The Network folder's entry for `host`: its SMB root, when it offers SMB.
fn host_entry(host: &Host) -> Option<Entry> {
    let port = host.smb?;
    let port = if port == 445 {
        String::new()
    } else {
        format!(":{port}")
    };
    let uri = VfsUri::parse(&format!("smb://{}{port}/", address(host))).ok()?;
    let mut e = Entry::new(uri, EntryKind::Dir);
    e.name = format!("{} (File Sharing)", host.name);
    Some(e)
}

impl Vfs for NetworkFs {
    fn scheme(&self) -> Scheme {
        Scheme::Network
    }

    fn read_dir(&self, uri: &VfsUri) -> Result<Vec<Entry>, FmError> {
        if uri.scheme() != Scheme::Network {
            return Err(FmError::NotFound(uri.to_string()));
        }
        self.start();
        self.activity.listed(Instant::now());
        let mut entries: Vec<Entry> = self
            .hosts
            .snapshot()
            .iter()
            .filter_map(host_entry)
            .collect();
        let visited = self.visited.lock().map(|v| v.clone()).unwrap_or_default();
        for root in visited {
            if root.scheme() != Scheme::Smb || entries.iter().any(|e| e.uri == root) {
                continue;
            }
            let mut e = Entry::new(root.clone(), EntryKind::Dir);
            e.name = format!("{} (File Sharing)", sanitize_name(&root.authority().host));
            entries.push(e);
        }
        entries.sort_by_cached_key(|e| (e.name.to_lowercase(), e.uri.to_string()));
        Ok(entries)
    }

    fn stat(&self, uri: &VfsUri) -> Result<Entry, FmError> {
        if uri.scheme() == Scheme::Network {
            let mut e = Entry::new(uri.clone(), EntryKind::Dir);
            e.name = "Network".into();
            Ok(e)
        } else {
            Err(FmError::NotFound(uri.to_string()))
        }
    }

    fn open_read(&self, uri: &VfsUri) -> Result<Box<dyn Read + Send>, FmError> {
        Err(FmError::NotADirectory(uri.to_string()))
    }

    fn open_write(&self, _: &VfsUri, _: WriteOpts) -> Result<Box<dyn Write + Send>, FmError> {
        Err(read_only())
    }

    fn create_dir(&self, _: &VfsUri) -> Result<(), FmError> {
        Err(read_only())
    }

    fn remove(&self, _: &VfsUri) -> Result<(), FmError> {
        Err(read_only())
    }

    fn rename(&self, _: &VfsUri, _: &VfsUri) -> Result<(), FmError> {
        Err(read_only())
    }

    fn same_device(&self, _: &VfsUri, _: &VfsUri) -> bool {
        false
    }

    fn space(&self, _: &VfsUri) -> Result<Option<SpaceInfo>, FmError> {
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hosts::Service;

    #[test]
    fn a_probe_reports_every_host_and_the_paths_that_found_it() {
        let hosts = HostList::new();
        let lines: Arc<Mutex<Vec<String>>> = Arc::default();
        let sink = lines.clone();
        hosts
            .trace()
            .set(move |_, line| sink.lock().unwrap().push(line));
        hosts.upsert_queried(
            "nas.",
            "nas",
            "10.0.0.2".parse().unwrap(),
            Service::Smb,
            445,
        );
        let fs = NetworkFs::fixed(hosts.clone());
        assert!(fs.probe());
        assert!(!fs.probe(), "one probe at a time");
        hosts.query_round_done();
        hosts.query_round_done();
        let deadline = Instant::now() + PROBE_WAIT + Duration::from_secs(5);
        let report = loop {
            let found = lines
                .lock()
                .unwrap()
                .iter()
                .find(|l| l.starts_with("Network probe:"))
                .cloned();
            if let Some(r) = found {
                break r;
            }
            assert!(Instant::now() < deadline, "no report");
            std::thread::sleep(Duration::from_millis(100));
        };
        assert!(
            report.starts_with("Network probe: 1 host found\n"),
            "{report}"
        );
        assert!(
            report.contains(
                "nas at 10.0.0.2: File Sharing 445; announcement no, direct question yes, WS-Discovery no"
            ),
            "{report}"
        );
        assert!(
            report.contains(
                "verdict: hosts answer direct questions but their announcements never reached \
                 the listener: multicast to port 5353 does not arrive. A firewall, the network \
                 adapter or its driver, or the router may be dropping it"
            ),
            "{report}"
        );
        assert!(report.contains("mDNS listener: not running"), "{report}");
    }

    #[test]
    fn dropping_the_folder_stops_its_discovery() {
        let hosts = HostList::new();
        let fs = NetworkFs::fixed(hosts.clone());
        // Two discovery threads' own clones: neither is ever "the last one", so only the
        // folder's stop flag can end them.
        let other_thread = hosts.clone();
        let thread_view = hosts;
        assert!(!thread_view.orphaned());
        drop(fs);
        assert!(thread_view.orphaned() && other_thread.orphaned());
    }

    /// Threads named by discovery (`fm-wsd`, `fm-mdns…`) running in this process.
    #[cfg(target_os = "linux")]
    fn discovery_threads() -> usize {
        std::fs::read_dir("/proc/self/task")
            .map(|tasks| {
                tasks
                    .flatten()
                    .filter_map(|t| std::fs::read_to_string(t.path().join("comm")).ok())
                    .filter(|name| name.starts_with("fm-wsd") || name.starts_with("fm-mdns"))
                    .count()
            })
            .unwrap_or(0)
    }

    /// The Windows engine fuzz tests aborted on exit while dozens of leaked discovery
    /// threads were still probing: every started folder left its threads running.
    #[cfg(target_os = "linux")]
    #[test]
    fn discovery_threads_end_with_their_folder() {
        for _ in 0..3 {
            let fs = NetworkFs::new();
            let _ = fs.read_dir(&VfsUri::network());
            std::thread::sleep(Duration::from_millis(200));
            drop(fs);
        }
        let deadline = Instant::now() + Duration::from_secs(15);
        while discovery_threads() > 0 {
            assert!(
                Instant::now() < deadline,
                "{} discovery threads still running",
                discovery_threads()
            );
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    #[test]
    fn lists_hosts_as_links_and_is_read_only() {
        let fs = NetworkFs::new();
        // Mark started so tests never touch the network.
        let _ = fs.started.set(());
        let ip = "192.168.1.9".parse().unwrap();
        fs.hosts().upsert("k", "nas", ip, Service::Smb, 445);
        fs.hosts().upsert("k", "nas", ip, Service::Sftp, 2222);
        let net = VfsUri::network();
        let list = fs.read_dir(&net).unwrap();
        let names: Vec<_> = list.iter().map(|e| e.name.as_str()).collect();
        // SFTP belongs to the SFTP pane: only the SMB side is listed here.
        assert_eq!(names, ["nas (File Sharing)"]);
        assert_eq!(list[0].uri.to_string(), "smb://192.168.1.9/");
        let file = VfsUri::parse("file:///tmp").unwrap();
        assert!(fs.read_dir(&file).is_err());
        assert!(fs.create_dir(&net).is_err());
        assert!(fs.remove(&net).is_err());
        assert!(fs.open_write(&net, WriteOpts::default()).is_err());
        assert!(fs.open_read(&net).is_err());
    }

    #[test]
    fn hosts_reached_by_address_join_the_folder_once_and_are_capped() {
        let fs = NetworkFs::fixed(HostList::new());
        let ip = "192.168.0.9".parse().unwrap();
        fs.hosts().upsert("k", "nas", ip, Service::Smb, 445);
        let net = VfsUri::network();
        let share = VfsUri::parse("smb://192.168.0.5/media/films").unwrap();
        assert!(fs.remember_host(&share));
        assert!(!fs.remember_host(&share), "already known");
        // A discovered host is not listed twice.
        assert!(fs.remember_host(&VfsUri::parse("smb://192.168.0.9/x").unwrap()));
        // Only SMB hosts count: SFTP servers are the SFTP pane's.
        assert!(!fs.remember_host(&VfsUri::parse("file:///tmp").unwrap()));
        assert!(!fs.remember_host(&VfsUri::parse("sftp://192.168.0.7/").unwrap()));
        assert!(!fs.remember_host(&net));
        let list = fs.read_dir(&net).unwrap();
        let shown: Vec<_> = list
            .iter()
            .map(|e| (e.name.as_str(), e.uri.to_string()))
            .collect();
        assert_eq!(
            shown,
            [
                (
                    "192.168.0.5 (File Sharing)",
                    "smb://192.168.0.5/".to_string()
                ),
                ("nas (File Sharing)", "smb://192.168.0.9/".to_string()),
            ]
        );
        for n in 0..MAX_VISITED + 10 {
            let uri = VfsUri::parse(&format!("smb://10.0.{}.{}/", n / 200, n % 200 + 1)).unwrap();
            fs.remember_host(&uri);
        }
        assert!(fs.read_dir(&net).unwrap().len() <= MAX_VISITED + 1);
    }

    #[test]
    fn sftp_hosts_are_reported_for_the_sftp_pane() {
        let fs = NetworkFs::fixed(HostList::new());
        let nas = "192.168.1.9".parse().unwrap();
        let pi = "192.168.1.20".parse().unwrap();
        let pc = "192.168.1.30".parse().unwrap();
        fs.hosts().upsert("a", "nas", nas, Service::Smb, 445);
        fs.hosts().upsert("a", "nas", nas, Service::Sftp, 22);
        fs.hosts().upsert("b", "pi", pi, Service::Sftp, 2222);
        fs.hosts().upsert("c", "pc", pc, Service::Smb, 445);
        assert!(!fs.activity.due(Instant::now()), "nothing shown yet");
        let mut found: Vec<_> = fs
            .sftp_hosts()
            .into_iter()
            .map(|(name, uri)| (name, uri.to_string()))
            .collect();
        found.sort();
        assert_eq!(
            found,
            [
                ("nas".to_string(), "sftp://192.168.1.9/".to_string()),
                ("pi".to_string(), "sftp://192.168.1.20:2222/".to_string()),
            ]
        );
        // The SFTP list showing keeps the direct questions going, like the Network folder.
        assert!(fs.activity.due(Instant::now()));
    }
}
