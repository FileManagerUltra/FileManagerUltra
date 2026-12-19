//! mDNS / DNS-SD browsing for SMB and SFTP hosts.

use mdns_sd::{DaemonEvent, ServiceDaemon, ServiceEvent};

use crate::hosts::{HostList, Service};
use crate::trace::TraceLevel;

const SMB: &str = "_smb._tcp.local.";
const SFTP: &str = "_sftp-ssh._tcp.local.";

/// Instance label of `fullname` (`nas._smb._tcp.local.` → `nas`).
pub fn instance_name(fullname: &str, ty_domain: &str) -> String {
    fullname
        .strip_suffix(ty_domain)
        .map(|s| s.trim_end_matches('.'))
        .unwrap_or(fullname)
        .to_string()
}

fn browse(daemon: &ServiceDaemon, ty: &'static str, service: Service, hosts: HostList) {
    let rx = match daemon.browse(ty) {
        Ok(rx) => rx,
        Err(e) => {
            log::debug!("mdns browse {ty}: {e}");
            return;
        }
    };
    let spawned = std::thread::Builder::new()
        .name(format!("fm-mdns{ty}"))
        .spawn(move || {
            while let Ok(event) = rx.recv() {
                let trace = hosts.trace();
                match event {
                    ServiceEvent::SearchStarted(what) => {
                        // Sent once per browse (not for its repeats): which interfaces
                        // the listener asks and hears on.
                        // Every fresh browse (a probe, a firewall change) says it
                        // again; only a change of interfaces is news.
                        trace.changed(ty, TraceLevel::Info, || {
                            format!("mDNS listener asking for {}", clean(&what))
                        });
                    }
                    ServiceEvent::ServiceFound(_, fullname) => {
                        trace.emit(TraceLevel::Debug, || {
                            format!("mDNS listener heard of {}", clean(&fullname))
                        });
                    }
                    ServiceEvent::ServiceResolved(info) => {
                        let name = instance_name(&info.fullname, &info.ty_domain);
                        let mut addrs: Vec<_> =
                            info.addresses.iter().map(|a| a.to_ip_addr()).collect();
                        addrs.sort_by_key(|a| a.is_ipv6());
                        for addr in addrs {
                            if hosts.upsert(&info.fullname, &name, addr, service, info.port) {
                                break;
                            }
                        }
                    }
                    ServiceEvent::ServiceRemoved(_, fullname) => {
                        trace.emit(TraceLevel::Info, || {
                            format!("mDNS listener: {} said goodbye", clean(&fullname))
                        });
                        hosts.remove_key(&fullname);
                    }
                    _ => {}
                }
            }
        });
    if let Err(e) = spawned {
        log::debug!("mdns thread: {e}");
    }
}

/// Browse again: a fresh multicast question, so the listener hears the answers once a
/// firewall lets them in. The old browse's thread ends when its channel closes.
pub fn rebrowse(daemon: &ServiceDaemon, hosts: &HostList) {
    for (ty, service) in [(SMB, Service::Smb), (SFTP, Service::Sftp)] {
        let _ = daemon.stop_browse(ty);
        browse(daemon, ty, service, hosts.clone());
    }
}

/// Untrusted text from the network, as one short line.
fn clean(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(400)
        .collect()
}

/// Report the daemon's own events: the addresses it listens on, and its errors. The
/// thread ends when the daemon shuts down (its channel closes).
fn monitor(daemon: &ServiceDaemon, hosts: &HostList) {
    if !hosts.trace().on() {
        return;
    }
    let Ok(rx) = daemon.monitor() else { return };
    let trace = hosts.trace().clone();
    let spawned = std::thread::Builder::new()
        .name("fm-mdns-monitor".into())
        .spawn(move || {
            while let Ok(event) = rx.recv() {
                match event {
                    DaemonEvent::IpAdd(ip) => trace.emit(TraceLevel::Debug, || {
                        format!("mDNS listener uses address {ip}")
                    }),
                    DaemonEvent::IpDel(ip) => trace.emit(TraceLevel::Debug, || {
                        format!("mDNS listener stopped using address {ip}")
                    }),
                    DaemonEvent::Error(e) => trace.emit(TraceLevel::Warn, || {
                        format!("mDNS listener error: {}", clean(&e.to_string()))
                    }),
                    _ => {}
                }
            }
        });
    if let Err(e) = spawned {
        log::debug!("mdns monitor thread: {e}");
    }
}

/// The listener's counters, as `name value` pairs sorted by name (a probe reports them).
pub fn counters(daemon: &ServiceDaemon) -> Option<String> {
    let rx = daemon.get_metrics().ok()?;
    let metrics = rx.recv_timeout(std::time::Duration::from_secs(1)).ok()?;
    let mut pairs: Vec<(String, i64)> = metrics.into_iter().collect();
    pairs.sort();
    let parts: Vec<String> = pairs
        .iter()
        .take(40)
        .map(|(k, v)| format!("{} {v}", clean(k)))
        .collect();
    Some(parts.join(", "))
}

/// Start browsing; the returned daemon must be kept alive for as long as results are wanted.
pub fn start(hosts: &HostList) -> Option<ServiceDaemon> {
    match ServiceDaemon::new() {
        Ok(daemon) => {
            monitor(&daemon, hosts);
            browse(&daemon, SMB, Service::Smb, hosts.clone());
            browse(&daemon, SFTP, Service::Sftp, hosts.clone());
            Some(daemon)
        }
        Err(e) => {
            log::debug!("mdns daemon: {e}");
            hosts.trace().emit(TraceLevel::Warn, || {
                format!(
                    "The mDNS listener could not start: {}",
                    clean(&e.to_string())
                )
            });
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn instance_names() {
        assert_eq!(instance_name("nas._smb._tcp.local.", SMB), "nas");
        assert_eq!(instance_name("my.box._smb._tcp.local.", SMB), "my.box");
        assert_eq!(instance_name("weird", SMB), "weird");
    }
}
