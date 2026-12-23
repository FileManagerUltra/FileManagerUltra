//! Direct mDNS questions (RFC 6762 §6.7, "legacy unicast").
//!
//! A question sent to the mDNS group from a port other than 5353 is answered by unicast
//! to that port. Firewalls let such answers in as replies to our own query, where they
//! drop the multicast announcements the `mdns-sd` listener waits for on 5353 (Windows on
//! a network marked Public, or with the app not allowed on the network's profile). The
//! answers carry instance, port, host name and address, so hosts show by name anyway.
//!
//! Replies are untrusted: the parser reads every field through `get()`, caps sizes and
//! record counts, and follows name-compression pointers only backwards.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::hosts::{HostList, Service};
use crate::trace::TraceLevel;

pub const SMB_TYPE: &str = "_smb._tcp.local";
pub const SFTP_TYPE: &str = "_sftp-ssh._tcp.local";
const PORT: u16 = 5353;
const GROUP: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 251);
pub const MAX_DATAGRAM: usize = 9000;
pub const MAX_RECORDS: usize = 64;
const MAX_NAME_BYTES: usize = 255;
const MAX_LABELS: usize = 128;
const MAX_HOPS: usize = 32;
/// Records kept from all replies of one round.
const MAX_POOL: usize = 1024;
const MAX_FOLLOW_UPS: usize = 16;
const MAX_IFACES: usize = 16;
/// How long one round listens; the question goes out twice (UDP is lossy).
const LISTEN: Duration = Duration::from_secs(2);
const RESEND: Duration = Duration::from_millis(700);
/// Rounds repeat this often while a Network pane is visible.
pub const INTERVAL: Duration = Duration::from_secs(30);
/// The engine re-reads the Network folder twice a second while a pane shows it: a longer
/// gap means no pane showed it, and the next listing starts a round at once.
const VISIBLE_GAP: Duration = Duration::from_secs(2);

const TYPE_A: u16 = 1;
const TYPE_PTR: u16 = 12;
const TYPE_AAAA: u16 = 28;
const TYPE_SRV: u16 = 33;
const CLASS_IN: u16 = 1;

/// A domain name as its labels, in the case it arrived in. Compare with [`same_name`].
pub type Name = Vec<String>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Data {
    Ptr(Name),
    Srv { port: u16, target: Name },
    Addr(IpAddr),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    pub name: Name,
    pub data: Data,
}

/// DNS names compare without regard to ASCII case.
pub fn same_name(a: &[String], b: &[String]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.eq_ignore_ascii_case(y))
}

fn labels(dotted: &str) -> Name {
    dotted
        .trim_end_matches('.')
        .split('.')
        .map(str::to_string)
        .collect()
}

fn push_name(out: &mut Vec<u8>, name: &[String]) {
    for label in name {
        let bytes = label.as_bytes();
        let len = bytes.len().min(63);
        out.push(len as u8);
        out.extend_from_slice(bytes.get(..len).unwrap_or(&[]));
    }
    out.push(0);
}

/// A standard query with id `id` (QU bit clear, no EDNS) asking `questions`.
pub fn query(id: u16, questions: &[(Name, u16)]) -> Vec<u8> {
    let count = questions.len().min(MAX_FOLLOW_UPS + 2) as u16;
    let mut out = Vec::with_capacity(64);
    out.extend_from_slice(&id.to_be_bytes());
    out.extend_from_slice(&[0, 0]);
    out.extend_from_slice(&count.to_be_bytes());
    out.extend_from_slice(&[0, 0, 0, 0, 0, 0]);
    for (name, qtype) in questions.iter().take(usize::from(count)) {
        push_name(&mut out, name);
        out.extend_from_slice(&qtype.to_be_bytes());
        out.extend_from_slice(&CLASS_IN.to_be_bytes());
    }
    out
}

/// The question every round starts with.
pub fn services_query(id: u16) -> Vec<u8> {
    query(
        id,
        &[(labels(SMB_TYPE), TYPE_PTR), (labels(SFTP_TYPE), TYPE_PTR)],
    )
}

fn u16_at(msg: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes([*msg.get(at)?, *msg.get(at + 1)?]))
}

/// Read the name at `pos`; returns it and the position after it in the record.
/// Pointers must point before the labels that led to them, so they cannot loop.
fn read_name(msg: &[u8], pos: usize) -> Option<(Name, usize)> {
    let mut name = Vec::new();
    let mut bytes = 0usize;
    let mut hops = 0usize;
    let mut at = pos;
    let mut floor = pos;
    let mut end = None;
    loop {
        let len = *msg.get(at)?;
        match len & 0xC0 {
            0x00 if len == 0 => {
                return Some((name, end.unwrap_or(at + 1)));
            }
            0x00 => {
                let l = usize::from(len);
                let label = msg.get(at + 1..at + 1 + l)?;
                bytes += l + 1;
                if bytes > MAX_NAME_BYTES || name.len() >= MAX_LABELS {
                    return None;
                }
                name.push(String::from_utf8_lossy(label).into_owned());
                at += 1 + l;
            }
            0xC0 => {
                let target = usize::from(u16_at(msg, at)? & 0x3FFF);
                end.get_or_insert(at + 2);
                hops += 1;
                if hops > MAX_HOPS || target >= floor {
                    return None;
                }
                floor = target;
                at = target;
            }
            _ => return None,
        }
    }
}

/// The PTR, SRV, A and AAAA records of a reply to query `id`; other types are skipped.
/// `None` when the datagram is not a successful response to that query. A malformed record
/// ends the list; the records before it are kept.
pub fn parse(msg: &[u8], id: u16) -> Option<Vec<Record>> {
    if msg.len() > MAX_DATAGRAM || u16_at(msg, 0)? != id {
        return None;
    }
    let flags = u16_at(msg, 2)?;
    let response = flags & 0x8000 != 0;
    let opcode = (flags >> 11) & 0xF;
    let rcode = flags & 0xF;
    if !response || opcode != 0 || rcode != 0 {
        return None;
    }
    let questions = usize::from(u16_at(msg, 4)?);
    let records = [6, 8, 10]
        .iter()
        .map(|at| u16_at(msg, *at).map(usize::from))
        .sum::<Option<usize>>()?;
    let mut pos = 12;
    for _ in 0..questions.min(MAX_RECORDS) {
        let (_, next) = read_name(msg, pos)?;
        pos = next + 4;
    }
    let mut out = Vec::new();
    for _ in 0..records.min(MAX_RECORDS) {
        let Some((record, next)) = read_record(msg, pos) else {
            break;
        };
        pos = next;
        if let Some(r) = record {
            out.push(r);
        }
    }
    Some(out)
}

/// One resource record at `pos`: `Some(None)` for a record skipped by type, class or TTL.
fn read_record(msg: &[u8], pos: usize) -> Option<(Option<Record>, usize)> {
    let (name, at) = read_name(msg, pos)?;
    let rtype = u16_at(msg, at)?;
    // The top bit of the class is mDNS's cache-flush flag.
    let class = u16_at(msg, at + 2)? & 0x7FFF;
    let ttl = u32::from_be_bytes([
        *msg.get(at + 4)?,
        *msg.get(at + 5)?,
        *msg.get(at + 6)?,
        *msg.get(at + 7)?,
    ]);
    let len = usize::from(u16_at(msg, at + 8)?);
    let start = at + 10;
    let rdata = msg.get(start..start + len)?;
    let next = start + len;
    // TTL 0 is a goodbye: the record is going away.
    if class != CLASS_IN || ttl == 0 {
        return Some((None, next));
    }
    let data = match rtype {
        TYPE_PTR => Data::Ptr(read_name(msg, start)?.0),
        TYPE_SRV => Data::Srv {
            port: u16_at(rdata, 4)?,
            target: read_name(msg, start + 6)?.0,
        },
        TYPE_A => {
            let b: [u8; 4] = rdata.try_into().ok()?;
            Data::Addr(IpAddr::V4(Ipv4Addr::from(b)))
        }
        TYPE_AAAA => {
            let b: [u8; 16] = rdata.try_into().ok()?;
            Data::Addr(IpAddr::V6(Ipv6Addr::from(b)))
        }
        _ => return Some((None, next)),
    };
    Some((Some(Record { name, data }), next))
}

/// A service instance named completely by the records of one round.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    /// The instance's full name with a trailing dot, as the `mdns-sd` listener names it.
    pub key: String,
    /// The instance label, shown in the Network folder.
    pub name: String,
    pub service: Service,
    pub port: u16,
    /// IPv4 first.
    pub addrs: Vec<IpAddr>,
}

/// What `records` name: complete instances, plus the questions still open
/// (an instance without its SRV record, a host without an address).
pub fn resolve(records: &[Record]) -> (Vec<Found>, Vec<(Name, u16)>) {
    let mut found = Vec::new();
    let mut open: Vec<(Name, u16)> = Vec::new();
    let mut ask = |name: &Name, qtype: u16| {
        if open.len() < MAX_FOLLOW_UPS
            && !open.iter().any(|(n, t)| *t == qtype && same_name(n, name))
        {
            open.push((name.clone(), qtype));
        }
    };
    for (ty, service) in [(SMB_TYPE, Service::Smb), (SFTP_TYPE, Service::Sftp)] {
        let ty = labels(ty);
        let instances = records.iter().filter_map(|r| match &r.data {
            Data::Ptr(target) if same_name(&r.name, &ty) => Some(target),
            _ => None,
        });
        for instance in instances {
            // `<label>.<type>`: anything else is not an instance of this type.
            let Some((label, rest)) = instance.split_first() else {
                continue;
            };
            if !same_name(rest, &ty) || found.iter().any(|f: &Found| f.key == key_of(instance)) {
                continue;
            }
            let srv = records.iter().find_map(|r| match &r.data {
                Data::Srv { port, target } if same_name(&r.name, instance) => Some((*port, target)),
                _ => None,
            });
            let Some((port, target)) = srv else {
                ask(instance, TYPE_SRV);
                continue;
            };
            let mut addrs: Vec<IpAddr> = records
                .iter()
                .filter_map(|r| match r.data {
                    Data::Addr(ip) if same_name(&r.name, target) => Some(ip),
                    _ => None,
                })
                .collect();
            if addrs.is_empty() {
                ask(target, TYPE_A);
                continue;
            }
            addrs.sort_by_key(IpAddr::is_ipv6);
            addrs.dedup();
            found.push(Found {
                key: key_of(instance),
                name: label.clone(),
                service,
                port,
                addrs,
            });
        }
    }
    (found, open)
}

fn key_of(instance: &[String]) -> String {
    format!("{}.", instance.join("."))
}

/// When rounds are due: the Network folder's listings mark it visible.
#[derive(Clone, Debug, Default)]
pub struct Activity(Arc<Mutex<ActivityState>>);

#[derive(Debug, Default)]
struct ActivityState {
    last_listed: Option<Instant>,
    shown_since: Option<Instant>,
    last_round: Option<Instant>,
    forced: bool,
}

impl Activity {
    /// The Network folder was listed at `now`.
    pub fn listed(&self, now: Instant) {
        if let Ok(mut s) = self.0.lock() {
            let fresh = s
                .last_listed
                .is_none_or(|t| now.saturating_duration_since(t) > VISIBLE_GAP);
            if fresh {
                s.shown_since = Some(now);
            }
            s.last_listed = Some(now);
        }
    }

    /// Ask again at the next chance, whether a pane shows the folder or not.
    pub fn force(&self) {
        if let Ok(mut s) = self.0.lock() {
            s.forced = true;
        }
    }

    /// Whether a round should start at `now`: forced, or a pane shows the folder and it
    /// has not been asked since the pane showed it or for [`INTERVAL`].
    pub fn due(&self, now: Instant) -> bool {
        let Ok(s) = self.0.lock() else { return false };
        if s.forced {
            return true;
        }
        let visible = s
            .last_listed
            .is_some_and(|t| now.saturating_duration_since(t) <= VISIBLE_GAP);
        visible
            && match (s.last_round, s.shown_since) {
                (None, _) => true,
                (Some(r), shown) => {
                    shown.is_some_and(|v| r < v) || now.saturating_duration_since(r) >= INTERVAL
                }
            }
    }

    /// A round starts at `now`.
    pub fn started(&self, now: Instant) {
        if let Ok(mut s) = self.0.lock() {
            s.last_round = Some(now);
            s.forced = false;
        }
    }
}

/// Run rounds whenever [`Activity::due`], until the owning folder is dropped.
pub fn run(hosts: HostList, activity: Activity) {
    while !hosts.orphaned() {
        let now = Instant::now();
        if activity.due(now) {
            activity.started(now);
            if let Err(e) = round(&hosts) {
                log::debug!("mdns questions: {e}");
                hosts.trace().changed(REPORT, TraceLevel::Warn, || {
                    format!("Direct mDNS questions could not be sent: {e}")
                });
            }
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

struct Iface {
    socket: UdpSocket,
    name: String,
    ip: Ipv4Addr,
    mask: Ipv4Addr,
}

/// The name of the repeating report of each round.
const REPORT: &str = "mdns-ask";

/// `name 192.168.0.12/24` for each interface: which networks a round covered.
pub(crate) fn describe(ifaces: impl IntoIterator<Item = (String, Ipv4Addr, Ipv4Addr)>) -> String {
    let parts: Vec<String> = ifaces
        .into_iter()
        .map(|(name, ip, mask)| {
            let bits = u32::from(mask).count_ones();
            let name: String = name.chars().filter(|c| !c.is_control()).take(40).collect();
            format!("{name} {ip}/{bits}")
        })
        .collect();
    parts.join(", ")
}

/// Sender addresses as a short list, at most [`MAX_LISTED`] of them.
pub(crate) fn list_ips(ips: &[IpAddr]) -> String {
    let mut parts: Vec<String> = ips
        .iter()
        .take(MAX_LISTED)
        .map(|ip| ip.to_string())
        .collect();
    if ips.len() > MAX_LISTED {
        parts.push(format!("and {} more", ips.len() - MAX_LISTED));
    }
    parts.join(", ")
}

const MAX_LISTED: usize = 16;

/// Whether `from` is on the interface's own subnet (RFC 6762 §11: only on-link answers).
pub fn on_link(from: IpAddr, ip: Ipv4Addr, mask: Ipv4Addr) -> bool {
    let IpAddr::V4(from) = from else { return false };
    let m = u32::from(mask);
    m != 0 && u32::from(from) & m == u32::from(ip) & m
}

fn bind_on(ip: Ipv4Addr) -> std::io::Result<UdpSocket> {
    use socket2::{Domain, Protocol, Socket, Type};
    let s = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    s.bind(&SocketAddr::from((ip, 0)).into())?;
    s.set_multicast_if_v4(&ip)?;
    s.set_multicast_ttl_v4(255)?;
    s.set_read_timeout(Some(Duration::from_millis(50)))?;
    Ok(s.into())
}

fn interfaces() -> std::io::Result<Vec<Iface>> {
    let mut out = Vec::new();
    for iface in if_addrs::get_if_addrs()? {
        if let if_addrs::IfAddr::V4(v4) = &iface.addr
            && !v4.ip.is_loopback()
            && !v4.ip.is_link_local()
            && out.len() < MAX_IFACES
            && let Ok(socket) = bind_on(v4.ip)
        {
            out.push(Iface {
                socket,
                name: iface.name.clone(),
                ip: v4.ip,
                mask: v4.netmask,
            });
        }
    }
    if out.is_empty() {
        return Err(std::io::Error::other("no usable network interface"));
    }
    Ok(out)
}

/// Remember `ip` once, up to a bound (a hostile network can answer from many addresses).
fn note(list: &mut Vec<IpAddr>, ip: IpAddr) {
    if !list.contains(&ip) && list.len() < MAX_LISTED + 1 {
        list.push(ip);
    }
}

fn fresh_id() -> u16 {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    (nanos ^ (nanos >> 16)) as u16
}

/// One round: ask on every interface, listen, ask once more for what is still open, and
/// put every completely named instance into `hosts`.
pub fn round(hosts: &HostList) -> std::io::Result<()> {
    round_on(&interfaces()?, hosts);
    Ok(())
}

fn round_on(ifaces: &[Iface], hosts: &HostList) {
    let id = fresh_id();
    let group = SocketAddr::from((GROUP, PORT));
    let first = services_query(id);
    for i in ifaces {
        let _ = i.socket.send_to(&first, group);
    }
    let start = Instant::now();
    let mut resent = false;
    let mut pool: Vec<Record> = Vec::new();
    let mut buf = vec![0u8; MAX_DATAGRAM];
    let mut answered: Vec<IpAddr> = Vec::new();
    let mut off_link: Vec<IpAddr> = Vec::new();
    while start.elapsed() < LISTEN {
        // Each read below waits at most 50 ms, so a closed folder is noticed soon.
        if hosts.orphaned() {
            return;
        }
        if !resent && start.elapsed() >= RESEND {
            resent = true;
            let (_, open) = resolve(&pool);
            let mut again = vec![(labels(SMB_TYPE), TYPE_PTR), (labels(SFTP_TYPE), TYPE_PTR)];
            again.extend(open);
            let packet = query(id, &again);
            for i in ifaces {
                let _ = i.socket.send_to(&packet, group);
            }
        }
        for i in ifaces {
            let Ok((n, from)) = i.socket.recv_from(&mut buf) else {
                continue;
            };
            if from.port() != PORT || !on_link(from.ip(), i.ip, i.mask) {
                note(&mut off_link, from.ip());
                continue;
            }
            let Some(records) = buf.get(..n).and_then(|d| parse(d, id)) else {
                continue;
            };
            note(&mut answered, from.ip());
            let room = MAX_POOL.saturating_sub(pool.len());
            pool.extend(records.into_iter().take(room));
        }
    }
    let (found, _) = resolve(&pool);
    hosts.trace().changed(REPORT, TraceLevel::Info, || {
        let on = describe(ifaces.iter().map(|i| (i.name.clone(), i.ip, i.mask)));
        let mut line = if answered.is_empty() {
            format!("Direct mDNS questions on {on}: no answers")
        } else {
            let mut names: Vec<&str> = found.iter().map(|f| f.name.as_str()).collect();
            names.sort_unstable();
            names.dedup();
            format!(
                "Direct mDNS questions on {on}: answers from {} naming {}",
                list_ips(&answered),
                if names.is_empty() {
                    "nothing usable".to_string()
                } else {
                    names.join(", ")
                }
            )
        };
        if !off_link.is_empty() {
            line.push_str(&format!(
                "; ignored replies from outside these networks: {}",
                list_ips(&off_link)
            ));
        }
        line
    });
    for f in found {
        for addr in &f.addrs {
            if hosts.upsert_queried(&f.key, &f.name, *addr, f.service, f.port) {
                break;
            }
        }
    }
    hosts.query_round_done();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A NAS's answer to [`services_query`] (captured 2026-12-19, address changed to
    /// 10.0.0.50): both services, TXT records, one compressed A record, id 0xbeef.
    const NAS_REPLY: &str = concat!(
        "beef84000002000700000000045f736d62045f746370056c6f63616c00000c0001095f736674702d737368",
        "c011000c0001c021000c00010000000a0006036e6173c021c03d001000010000000a000100c03d00210001",
        "0000000a000c000000000016036e6173c016c062000100010000000a00040a000032c00c000c0001000000",
        "0a0006036e6173c00cc084001000010000000a000100c084002100010000000a00080000000001bdc062"
    );

    fn hex(s: &str) -> Vec<u8> {
        s.as_bytes()
            .chunks(2)
            .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
            .collect()
    }

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    fn name(s: &str) -> Name {
        labels(s)
    }

    /// A response header with id 0xbeef and `n` answers, no questions.
    fn header(n: u16) -> Vec<u8> {
        let mut m = vec![0xbe, 0xef, 0x84, 0x00, 0, 0];
        m.extend_from_slice(&n.to_be_bytes());
        m.extend_from_slice(&[0, 0, 0, 0]);
        m
    }

    #[test]
    fn the_nas_answer_names_both_services() {
        let records = parse(&hex(NAS_REPLY), 0xbeef).unwrap();
        let (found, open) = resolve(&records);
        assert!(open.is_empty());
        assert_eq!(
            found,
            vec![
                Found {
                    key: "nas._smb._tcp.local.".into(),
                    name: "nas".into(),
                    service: Service::Smb,
                    port: 445,
                    addrs: vec![ip("10.0.0.50")],
                },
                Found {
                    key: "nas._sftp-ssh._tcp.local.".into(),
                    name: "nas".into(),
                    service: Service::Sftp,
                    port: 22,
                    addrs: vec![ip("10.0.0.50")],
                },
            ]
        );
    }

    #[test]
    fn the_query_is_what_the_nas_answered() {
        let q = services_query(0xbeef);
        // Header + the two questions as the NAS echoed them, before compression.
        assert_eq!(&q[..12], &hex("beef00000002000000000000")[..]);
        assert!(q.windows(5).any(|w| w == b"\x04_smb"));
        assert!(q.windows(10).any(|w| w == b"\x09_sftp-ssh"));
        assert_eq!(q.len(), 12 + 21 + 26);
    }

    #[test]
    fn an_answer_to_another_query_or_not_an_answer_is_ignored() {
        let reply = hex(NAS_REPLY);
        assert!(parse(&reply, 0x1234).is_none(), "other id");
        let mut question = reply.clone();
        question[2] &= 0x7F;
        assert!(parse(&question, 0xbeef).is_none(), "QR bit clear");
        let mut failed = reply.clone();
        failed[3] |= 0x03;
        assert!(parse(&failed, 0xbeef).is_none(), "NXDOMAIN");
        assert!(parse(&[], 0xbeef).is_none());
        assert!(parse(&reply[..11], 0xbeef).is_none());
        let mut huge = reply;
        huge.resize(MAX_DATAGRAM + 1, 0);
        assert!(parse(&huge, 0xbeef).is_none(), "over the size cap");
    }

    #[test]
    fn missing_srv_or_address_becomes_a_follow_up_question() {
        let records = vec![
            Record {
                name: name(SMB_TYPE),
                data: Data::Ptr(name("box._smb._tcp.local")),
            },
            Record {
                name: name(SFTP_TYPE),
                data: Data::Ptr(name("box._sftp-ssh._tcp.local")),
            },
            Record {
                name: name("box._sftp-ssh._tcp.local"),
                data: Data::Srv {
                    port: 2222,
                    target: name("box.local"),
                },
            },
        ];
        let (found, open) = resolve(&records);
        assert!(found.is_empty());
        assert_eq!(
            open,
            vec![
                (name("box._smb._tcp.local"), TYPE_SRV),
                (name("box.local"), TYPE_A)
            ]
        );
    }

    #[test]
    fn names_match_without_case_and_ipv4_comes_first() {
        let records = vec![
            Record {
                name: name("_SMB._TCP.LOCAL"),
                data: Data::Ptr(name("Box._smb._tcp.local")),
            },
            Record {
                name: name("box._SMB._tcp.local"),
                data: Data::Srv {
                    port: 445,
                    target: name("BOX.local"),
                },
            },
            Record {
                name: name("box.local"),
                data: Data::Addr(ip("2001:db8::5")),
            },
            Record {
                name: name("box.LOCAL"),
                data: Data::Addr(ip("10.0.0.5")),
            },
        ];
        let (found, _) = resolve(&records);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].name, "Box");
        assert_eq!(found[0].addrs, vec![ip("10.0.0.5"), ip("2001:db8::5")]);
    }

    #[test]
    fn a_ptr_outside_the_service_type_is_not_an_instance() {
        let records = vec![Record {
            name: name(SMB_TYPE),
            data: Data::Ptr(name("evil.example.com")),
        }];
        let (found, open) = resolve(&records);
        assert!(found.is_empty() && open.is_empty());
    }

    #[test]
    fn compression_loops_and_forward_pointers_are_rejected() {
        // Answer name is a pointer to itself.
        let mut m = header(1);
        m.extend_from_slice(&[0xC0, 12, 0, 1, 0, 1, 0, 0, 0, 10, 0, 4, 10, 0, 0, 1]);
        assert_eq!(parse(&m, 0xbeef), Some(vec![]));
        // A pointer forward, past itself.
        let mut m = header(1);
        m.extend_from_slice(&[0xC0, 20, 0, 1, 0, 1, 0, 0, 0, 10, 0, 4, 10, 0, 0, 1]);
        assert_eq!(parse(&m, 0xbeef), Some(vec![]));
        // Two names pointing at each other: the second hop goes forward again.
        let mut m = header(1);
        m.extend_from_slice(&[1, b'a', 0xC0, 12]);
        assert_eq!(read_name(&m, 12), None);
        // Reserved label type 0x40.
        assert_eq!(read_name(&[0x40, 0], 0), None);
    }

    #[test]
    fn oversized_names_and_lengths_past_the_end_stop_the_list() {
        let mut long = Vec::new();
        for _ in 0..5 {
            long.push(63);
            long.extend(std::iter::repeat_n(b'x', 63));
        }
        long.push(0);
        assert_eq!(read_name(&long, 0), None, "over 255 bytes");
        let many: Vec<u8> = std::iter::repeat_n([1u8, b'a'], 129)
            .flatten()
            .chain([0])
            .collect();
        assert_eq!(read_name(&many, 0), None, "over 128 labels");
        // A record whose RDLENGTH runs past the datagram, after a good one.
        let mut m = header(2);
        m.extend_from_slice(&[1, b'h', 0, 0, 1, 0, 1, 0, 0, 0, 10, 0, 4, 10, 0, 0, 1]);
        m.extend_from_slice(&[1, b'h', 0, 0, 1, 0, 1, 0, 0, 0, 10, 0xFF, 0xFF, 1]);
        let records = parse(&m, 0xbeef).unwrap();
        assert_eq!(
            records,
            vec![Record {
                name: name("h"),
                data: Data::Addr(ip("10.0.0.1")),
            }]
        );
    }

    #[test]
    fn record_counts_are_capped_and_goodbyes_skipped() {
        let mut m = header(10_000);
        for i in 0..(MAX_RECORDS + 10) {
            m.extend_from_slice(&[1, b'h', 0, 0, 1, 0, 1, 0, 0, 0, 10, 0, 4, 10, 0, 0]);
            m.push((i % 250) as u8 + 1);
        }
        assert_eq!(parse(&m, 0xbeef).unwrap().len(), MAX_RECORDS);
        let mut bye = header(1);
        bye.extend_from_slice(&[1, b'h', 0, 0, 1, 0x80, 1, 0, 0, 0, 0, 0, 4, 10, 0, 0, 1]);
        assert_eq!(parse(&bye, 0xbeef), Some(vec![]), "TTL 0");
        let mut wrong_len = header(1);
        wrong_len.extend_from_slice(&[1, b'h', 0, 0, 1, 0, 1, 0, 0, 0, 10, 0, 3, 10, 0, 0]);
        assert_eq!(parse(&wrong_len, 0xbeef), Some(vec![]), "A with 3 bytes");
    }

    #[test]
    fn random_bytes_never_panic() {
        let mut seed = 0x2545_f491_u32;
        let base = hex(NAS_REPLY);
        for _ in 0..20_000 {
            let mut m = base.clone();
            for _ in 0..4 {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                let at = seed as usize % m.len();
                m[at] = (seed >> 8) as u8;
            }
            seed ^= seed << 13;
            m.truncate(seed as usize % (m.len() + 1));
            if let Some(records) = parse(&m, 0xbeef) {
                assert!(records.len() <= MAX_RECORDS);
                let _ = resolve(&records);
            }
        }
    }

    #[test]
    fn only_on_link_senders_count() {
        let ip4 = |s: &str| s.parse::<Ipv4Addr>().unwrap();
        let (me, mask) = (ip4("192.168.0.128"), ip4("255.255.255.0"));
        assert!(on_link(ip("192.168.0.50"), me, mask));
        assert!(!on_link(ip("192.168.1.50"), me, mask));
        assert!(!on_link(ip("8.8.8.8"), me, mask));
        assert!(!on_link(ip("2001:db8::1"), me, mask));
        assert!(!on_link(ip("192.168.0.50"), me, ip4("0.0.0.0")));
    }

    #[test]
    fn rounds_run_when_a_pane_shows_the_folder_and_every_interval() {
        let a = Activity::default();
        let t0 = Instant::now();
        // The engine lists the folder every 500 ms while a pane shows it.
        let shown = |from: Duration, to: Duration| {
            let mut t = from;
            while t <= to {
                a.listed(t0 + t);
                t += Duration::from_millis(500);
            }
        };
        assert!(!a.due(t0), "never listed");
        a.listed(t0);
        assert!(a.due(t0), "just shown");
        a.started(t0);
        let later = t0 + Duration::from_secs(10);
        shown(Duration::ZERO, Duration::from_secs(10));
        assert!(!a.due(later), "shown all along, asked 10 s ago");
        let much_later = t0 + INTERVAL;
        shown(Duration::from_secs(10), INTERVAL);
        assert!(a.due(much_later), "interval passed");
        a.started(much_later);
        // The pane goes away for a minute: nothing is due, then showing it asks at once.
        let gone = much_later + Duration::from_secs(60);
        assert!(!a.due(gone));
        a.listed(gone);
        assert!(a.due(gone));
        a.started(gone);
        a.force();
        assert!(a.due(gone + Duration::from_secs(1)), "forced");
    }

    /// The folder closes while a round listens: its thread ends with it and reports nothing.
    #[test]
    fn a_round_ends_when_its_folder_closes() {
        let ip = Ipv4Addr::LOCALHOST;
        let ifaces = vec![Iface {
            socket: bind_on(ip).unwrap(),
            name: "lo".into(),
            ip,
            mask: Ipv4Addr::new(255, 0, 0, 0),
        }];
        let hosts = HostList::new();
        let theirs = hosts.clone();
        let round = std::thread::spawn(move || round_on(&ifaces, &theirs));
        std::thread::sleep(Duration::from_millis(100));
        assert!(!round.is_finished(), "it listens while the folder is open");
        let closed = Instant::now();
        hosts.stop();
        round.join().unwrap();
        assert!(closed.elapsed() < LISTEN / 2, "{:?}", closed.elapsed());
        assert_eq!(
            hosts.query_rounds(),
            0,
            "an ended round is not a finished one"
        );
    }
}
