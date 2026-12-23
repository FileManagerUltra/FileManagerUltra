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

type Probe = Arc<dyn Fn(&str, u16) -> Result<(), Unreachable> + Send + Sync>;

struct Pending {
    target: VfsUri,
    pane: PaneId,
    /// The address as typed: editing it drops the check.
    text: String,
    since: Instant,
    answer: Receiver<Result<(), Unreachable>>,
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
                let _ = tx.send(probe(&host, port));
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
        match answer {
            Ok(()) => self.sign_in_to_typed(&p.target),
            Err(why) => self.notice = Some(explain(&p.target, why)),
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
    fn the_reason_names_the_server_and_the_usual_port() {
        let at = |s: &str| VfsUri::parse(s).expect("uri");
        let text = explain(&at("smb://me@nas/x"), Unreachable::Refused);
        assert!(text.contains("nas") && text.contains("445"), "{text}");
        assert!(!text.contains("me@"), "{text}");
        assert!(explain(&at("sftp://nas:2222/"), Unreachable::NoAnswer).contains("2222"));
    }
}
