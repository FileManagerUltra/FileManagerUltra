//! Is a typed server there? Asked before a sign-in window opens for it: the name is looked
//! up and the port tried on a thread of its own, while the address stays open for editing.
//! Nothing is sent to the server.

use std::net::{TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, TryRecvError, bounded};
use fm_layout::PaneId;
use fm_vfs::{Scheme, VfsUri};

use crate::console::Source;
use crate::session::Session;

/// The answer is given up on after this long (a name lookup has no time limit of its own).
const GIVE_UP: Duration = Duration::from_secs(8);
/// Longest wait for one address of the server.
const PER_ADDRESS: Duration = Duration::from_secs(3);
const MAX_ADDRESSES: usize = 4;
/// Lookups that were given up on may still run; beyond this many the check is skipped.
const MAX_RUNNING: usize = 4;

/// Why a server cannot be signed in to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unreachable {
    /// No address belongs to the name.
    UnknownName,
    /// The computer answered, but nothing listens on the port.
    Refused,
    NoAnswer,
}

/// The name the server answers to, or why it does not.
type Answer = Result<String, Unreachable>;
type Probe = Arc<dyn Fn(&str, u16) -> Result<(), Unreachable> + Send + Sync>;

struct Pending {
    target: VfsUri,
    pane: PaneId,
    /// The address as typed: editing it drops the check.
    text: String,
    since: Instant,
    answer: Receiver<Answer>,
}

/// The check of the address typed last, if it still runs.
pub struct Reach {
    probe: Probe,
    running: Arc<AtomicUsize>,
    pending: Option<Pending>,
}

impl Default for Reach {
    fn default() -> Self {
        Self {
            probe: Arc::new(probe),
            running: Arc::default(),
            pending: None,
        }
    }
}

impl std::fmt::Debug for Reach {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Reach")
            .field("busy", &self.is_busy())
            .finish_non_exhaustive()
    }
}

impl Reach {
    pub fn is_busy(&self) -> bool {
        self.pending.is_some()
    }

    /// The server looked for from `pane`'s location bar.
    pub fn looking_for(&self, pane: PaneId) -> Option<&str> {
        let p = self.pending.as_ref().filter(|p| p.pane == pane)?;
        Some(&p.target.authority().host)
    }

    /// Answer checks with `probe` instead of the network (tests).
    pub fn set_probe(
        &mut self,
        probe: impl Fn(&str, u16) -> Result<(), Unreachable> + Send + Sync + 'static,
    ) {
        self.probe = Arc::new(probe);
    }
}

fn port_of(uri: &VfsUri) -> u16 {
    let usual = if uri.scheme() == Scheme::Smb { 445 } else { 22 };
    uri.authority().port.unwrap_or(usual)
}

/// Try `host`, and a short name also as `name.local`: many systems only find a computer on
/// the local network by that.
fn look_for(host: &str, probe: impl Fn(&str) -> Result<(), Unreachable>) -> Answer {
    let first = match probe(host) {
        Ok(()) => return Ok(host.to_string()),
        Err(why) => why,
    };
    if first != Unreachable::UnknownName || host.contains('.') {
        return Err(first);
    }
    let local = format!("{host}.local");
    probe(&local).map(|()| local)
}

/// `uri` on the server called `host`.
fn with_host(uri: &VfsUri, host: &str) -> Option<VfsUri> {
    let auth = fm_vfs::Authority {
        host: host.to_string(),
        ..uri.authority().clone()
    };
    VfsUri::parse(&format!(
        "{}://{auth}{}",
        uri.scheme().as_str(),
        uri.path_str()
    ))
    .ok()
}

fn probe(host: &str, port: u16) -> Result<(), Unreachable> {
    let found = (host, port)
        .to_socket_addrs()
        .map_err(|_| Unreachable::UnknownName)?;
    let mut why = Unreachable::UnknownName;
    for addr in found.take(MAX_ADDRESSES) {
        match TcpStream::connect_timeout(&addr, PER_ADDRESS) {
            Ok(_) => return Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::ConnectionRefused => {
                why = Unreachable::Refused;
            }
            Err(_) if why != Unreachable::Refused => why = Unreachable::NoAnswer,
            Err(_) => {}
        }
    }
    Err(why)
}

fn source_of(target: &VfsUri) -> Source {
    if target.scheme() == Scheme::Smb {
        Source::Smb
    } else {
        Source::Sftp
    }
}

/// What the search came to, for the Console.
fn outcome(target: &VfsUri, answer: &Answer, took: Duration) -> String {
    let (host, port) = (&target.authority().host, port_of(target));
    let took = format!("{:.1} s", took.as_secs_f32());
    match answer {
        Ok(name) if name == host => format!("{host} answers on port {port} ({took})"),
        Ok(name) => format!("{host} found as {name}, answers on port {port} ({took})"),
        Err(Unreachable::UnknownName) if host.contains('.') => {
            format!("{host} not found ({took})")
        }
        Err(Unreachable::UnknownName) => {
            format!("{host} not found, nor {host}.local ({took})")
        }
        Err(Unreachable::Refused) => format!("{host} refuses port {port} ({took})"),
        Err(Unreachable::NoAnswer) => format!("{host} does not answer on port {port} ({took})"),
    }
}

fn explain(target: &VfsUri, why: Unreachable) -> String {
    let host = &target.authority().host;
    let port = port_of(target);
    let service = if target.scheme() == Scheme::Smb {
        "file sharing (SMB)"
    } else {
        "SFTP"
    };
    match why {
        Unreachable::UnknownName => format!(
            "No server named “{host}” was found. Check the name, or type the server's IP address."
        ),
        Unreachable::Refused => format!(
            "“{host}” is there, but {service} is not available on port {port}. Check that it is \
             turned on, and the port."
        ),
        Unreachable::NoAnswer => format!(
            "“{host}” does not answer on port {port}. Check the address, the network or VPN, and \
             the firewall."
        ),
    }
}

impl Session {
    /// Check the server of `target` before its sign-in window opens. `false` when no check
    /// could start.
    pub(crate) fn check_reachable(&mut self, target: &VfsUri, text: &str) -> bool {
        let Some(pane) = self.path_edit.as_ref().map(|e| e.pane) else {
            return false;
        };
        if self
            .reach
            .pending
            .as_ref()
            .is_some_and(|p| p.target == *target && p.pane == pane)
        {
            return true;
        }
        let running = self.reach.running.clone();
        if running.fetch_add(1, Ordering::Relaxed) >= MAX_RUNNING {
            running.fetch_sub(1, Ordering::Relaxed);
            return false;
        }
        let (tx, answer) = bounded(1);
        let probe = self.reach.probe.clone();
        let (host, port) = (target.authority().host.clone(), port_of(target));
        let started = std::thread::Builder::new()
            .name("fm-reach".into())
            .spawn(move || {
                let _ = tx.send(look_for(&host, |name| probe(name, port)));
                running.fetch_sub(1, Ordering::Relaxed);
            });
        if started.is_err() {
            self.reach.running.fetch_sub(1, Ordering::Relaxed);
            return false;
        }
        if let Some(edit) = self.path_edit.as_mut()
            && edit.text != text
        {
            edit.set_text(text.to_string());
        }
        self.info = Some((
            format!("Looking for {}…", target.authority().host),
            Instant::now(),
        ));
        self.console.info(
            source_of(target),
            &format!(
                "Looking for {} (port {})",
                target.authority().host,
                port_of(target)
            ),
        );
        self.reach.pending = Some(Pending {
            target: target.clone(),
            pane,
            text: text.to_string(),
            since: Instant::now(),
            answer,
        });
        true
    }

    /// Apply the answer: the sign-in window, or why there is none. An address that was
    /// edited or closed meanwhile is no longer asked for.
    pub(crate) fn pump_reach(&mut self) -> bool {
        let Some(p) = self.reach.pending.take() else {
            return false;
        };
        let wanted = self.layout.focused() == p.pane
            && self
                .path_edit
                .as_ref()
                .is_some_and(|e| e.pane == p.pane && e.text == p.text);
        if self
            .info
            .as_ref()
            .is_some_and(|(text, _)| text.starts_with("Looking for "))
            && (!wanted || !p.answer.is_empty())
        {
            self.info = None;
        }
        if !wanted {
            let text = format!("Stopped looking for {}", p.target.authority().host);
            self.console.info(source_of(&p.target), &text);
            return true;
        }
        let answer = match p.answer.try_recv() {
            Ok(answer) => answer,
            Err(TryRecvError::Empty) if p.since.elapsed() < GIVE_UP => {
                self.reach.pending = Some(p);
                return false;
            }
            Err(_) => Err(Unreachable::NoAnswer),
        };
        let text = outcome(&p.target, &answer, p.since.elapsed());
        match &answer {
            Ok(_) => self.console.info(source_of(&p.target), &text),
            Err(_) => self.console.warn(source_of(&p.target), &text),
        }
        match answer {
            Ok(name) => {
                let target = with_host(&p.target, &name).unwrap_or(p.target);
                self.sign_in_to_typed(&target);
            }
            Err(why) => {
                let why = explain(&p.target, why);
                // Shown under the address, which is still open: no message elsewhere.
                if let Some(edit) = self.path_edit.as_mut() {
                    edit.unreachable = Some((p.text, why));
                }
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_port_is_open_refused_or_its_name_unknown() {
        let open = std::net::TcpListener::bind("127.0.0.1:0").expect("listener");
        let port = open.local_addr().expect("address").port();
        assert_eq!(probe("127.0.0.1", port), Ok(()));
        drop(open);
        assert!(probe("127.0.0.1", port).is_err());
        assert_eq!(
            probe("no-such-host.invalid", 22),
            Err(Unreachable::UnknownName)
        );
    }

    #[test]
    fn a_short_name_is_also_looked_for_as_local() {
        let only = |known: &'static str| {
            move |name: &str| match name == known {
                true => Ok(()),
                false => Err(Unreachable::UnknownName),
            }
        };
        assert_eq!(look_for("nas", only("nas")), Ok("nas".into()));
        assert_eq!(look_for("nas", only("nas.local")), Ok("nas.local".into()));
        let unknown = Err(Unreachable::UnknownName);
        assert_eq!(look_for("nas", only("other.local")), unknown);
        assert_eq!(look_for("a.example", only("a.example.local")), unknown);
        // The computer was found, so no other one is tried.
        let refused = |_: &str| Err(Unreachable::Refused);
        assert_eq!(look_for("nas", refused), Err(Unreachable::Refused));
        let uri = VfsUri::parse("sftp://me@nas:2222/srv/a b").expect("uri");
        let there = with_host(&uri, "nas.local").expect("uri");
        assert_eq!(there.to_string(), "sftp://me@nas.local:2222/srv/a b");
    }

    #[test]
    fn the_reason_names_the_server_and_the_usual_port() {
        let at = |s: &str| VfsUri::parse(s).expect("uri");
        let text = explain(&at("smb://me@nas/x"), Unreachable::Refused);
        assert!(text.contains("nas") && text.contains("445"), "{text}");
        assert!(!text.contains("me@"), "{text}");
        assert!(explain(&at("sftp://nas:2222/"), Unreachable::NoAnswer).contains("2222"));
    }
}
