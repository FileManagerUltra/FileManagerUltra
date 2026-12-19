## Context

Discovery today (`crates/discovery`):
- `mdns.rs`: an `mdns_sd::ServiceDaemon` bound to UDP 5353 browses `_smb._tcp` and
  `_sftp-ssh._tcp`. Answers to its queries, and unsolicited announcements, arrive as
  multicast to 224.0.0.251:5353 (or ff02::fb).
- `wsd.rs`: a WS-Discovery Probe from an ephemeral port per IPv4 interface. ProbeMatch
  replies come back as unicast to that port. Since the fix on `deps/smb-0.13` it probes
  for `wsdp:Device` and takes the sender when `XAddrs` is missing.
- Results go into `HostList`, keyed per instance (`nas._smb._tcp.local.`) or
  `ws:<ip>`, capped and sanitised.

Windows Defender Firewall allows unicast replies to the app's own multicast queries:
"AllowUnicastResponseToMulticast", on by default for about 3 s after the query. It
drops multicast traffic arriving at 5353 unless an inbound allow rule for the
program covers the active profile. Measured on the user's network: WS-Discovery
unicast replies and legacy-unicast mDNS replies (sent from an ephemeral port) both
arrive; the app's 5353 listener gets nothing.

`Get-NetConnectionProfile` works without administrator rights. `Get-NetFirewallRule`
and `Get-NetFirewallApplicationFilter` returned "Access is denied" in a normal
shell on that machine, so the app cannot read its own rules.

## Goals / Non-Goals

**Goals:**
- Devices that answer mDNS appear with their real names on Windows, whatever the
  firewall and network profile, with no admin prompt and no settings change.
- When announcements are blocked, say why in the Network pane and offer the right
  fix for the network type, each behind a click, a confirmation where it matters, and
  Windows' own administrator prompt.
- Never block the UI; everything user-visible goes through commands.

**Non-Goals:**
- Allowing the app on Public networks: that would open it on every café network.
- Domain networks and rules or profiles managed by group policy: reported, not changed.
- Third-party firewalls; macOS's Local Network privacy prompt (separate mechanism).
- Replacing `mdns-sd`: it stays for announcements and goodbyes where multicast works.

## Decisions

### 1. Legacy-unicast mDNS questions (RFC 6762 §6.7)

Per local interface (IPv4 first; IPv6 link-local excluded like `wsd.rs`), one UDP
socket bound to `(iface_ip, 0)` with `IP_MULTICAST_IF` set and TTL 255. It sends one
DNS query (id random, QU bit clear, no EDNS) with two PTR questions:
`_smb._tcp.local` and `_sftp-ssh._tcp.local`. Because the source port is not 5353,
responders answer by unicast to the sender, echoing the query id, with the PTR
answers and usually SRV, TXT and A/AAAA as additional records. For a PTR that comes
without its SRV or address, the app sends one follow-up unicast query for the SRV or
A record to the same group, still from the ephemeral port.

Rounds: when a Network pane becomes visible, then every 30 s while one stays
visible, each round listening 2 s and sending twice (UDP is lossy); the second send
also asks the follow-up questions. Visibility comes from the folder's own listings:
the engine re-reads `network:///` every 500 ms while a pane shows it, so a gap of
more than 2 s means it was hidden (`mdns_unicast::Activity`). The rounds run on their
own thread (`fm-mdns-ask`), not WS-Discovery's, so `wsd.rs` stays untouched.

Alternative: open a firewall hole or ask for admin on start. Rejected: it needs
elevation for something an ordinary query already gets.

Alternative: use `mdns-sd` for these queries. Its parser is private
(`dns_parser` is not exported) and it always sends from 5353. A small parser of our
own is acceptable; `netbios.rs` already parses NBSTAT replies by hand.

### 2. The parser

`mdns_unicast::parse(datagram, query_id) -> Vec<Record>`: header, questions skipped,
answers + authority + additional read for PTR, SRV, A and AAAA; everything else
skipped by its RDLENGTH. Bounds: datagram ≤ 9000 bytes; at most 64 records; names at
most 255 bytes and 128 labels; compression pointers must point backwards and are
followed at most 32 times; every read via `get()`. Replies with the wrong id, a
QR bit of 0, or a source port other than 5353 are ignored. Replies from an address
outside the interface's own subnet are ignored too (RFC 6762 §11: only on-link
answers count). Instance and host names go through the existing `HostList`
sanitising (control characters stripped, length cap).

### 3. Merging and detection

Hosts from unicast answers use the same key as the listener
(`<instance>._smb._tcp.local.`), so a host is listed once whichever path saw it
first. `HostList` gets a per-host `seen_by: { listener, unicast, wsd }` bit set. A WSD
entry `ws:<ip>` is replaced when an mDNS path names the same address. That matches
what happens today when mDNS wins.

`NetworkFs::announcements_blocked()`: true when at least one host has `unicast` and
not `listener` after two completed unicast rounds since the listener started. That
is the detection; no rule is read. The engine polls it only on Windows.
`NetworkFs::requery()` forces a round of direct questions at the next chance (the
listener's sockets stay open, so it hears announcements again by itself once the
firewall lets them in).

### 4. Network profile and the banner state

On Windows, once a block is detected, the engine runs one PowerShell command off the
UI thread (hidden window, `-NoProfile -NonInteractive`):
`Get-NetConnectionProfile | Select-Object InterfaceIndex, Name, Category (as text) |
ConvertTo-Json`, output capped at 64 KiB. It picks a Public network first (the usual
home network marked Public), then Private, then Domain; matching the interface that
received the answers was dropped as needless (one connected network is the norm).
Checked on Windows 11 / PowerShell 5.1: `{"InterfaceIndex":16,"Name":"…","Category":"Public"}`.
State on the Session:
`FirewallState { Idle, Checking, Blocked(NetProfile), Confirming(NetProfile),
Changing(NetProfile), Failed(NetProfile, String), Quiet(until), Dismissed }`. `Quiet`
follows a successful change for 45 s (the listener catches up after `requery()`, which
also restarts the `mdns-sd` browse so a fresh multicast question goes out) and a failed
or empty profile read for 5 minutes; after it, detection may run again.
`network` is sanitised (control and bidi characters stripped, 64 chars) and used only
for display.

### 5. The two fixes: elevated, fixed scripts

Both use `Start-Process powershell.exe -Verb RunAs -Wait -PassThru -WindowStyle
Hidden -ArgumentList '-NoProfile','-NonInteractive','-EncodedCommand',<base64>` from
a worker thread. The elevated script is a constant with exactly one inserted value,
encoded as UTF-16LE base64, so no quoting layer applies:

- `network.firewall.make_private` (profile Public): the value is `if_index`, a `u32`
  formatted as digits. The script checks that this interface's profile is still
  `Public` and not domain-managed, then runs
  `Set-NetConnectionProfile -InterfaceIndex <n> -NetworkCategory Private`. A UI
  confirmation comes first: "Make “<network>” a private network? Do this only for
  your own home or work network: devices on it can then find this PC." Buttons:
  Make Private (a second `network.firewall.make_private`) and Cancel
  (`network.firewall.cancel`, back to the banner).
- `network.firewall.allow_private` (profile Private): the value is the program's
  path from `current_exe()`, as a PowerShell single-quoted literal (`'` doubled). For
  each local-store inbound rule of this program with `Action Block` whose profiles
  include Private: if Private is the only profile, set `-Action Allow`; otherwise
  remove Private from it and add one inbound allow rule for the program on Private,
  named from `fm-brand`. Block rules win over allow rules, which is why the script
  edits them instead of only adding an allow rule.

Outcomes: exit 0 → re-check profile, `requery()`, and re-run detection after the next
round; UAC cancelled → `Failed("Windows did not get administrator approval; nothing
was changed")`; anything else → `Failed` with the manual steps for that case
(Settings → Network & internet → Wi-Fi → network → Private; or Windows Security →
Firewall & network protection → Allow an app through firewall → tick Private).
Messages never include script text.

### 6. Banner

`NoticeBanner` in the warning colour above the Network listing, Windows only, in
state Blocked/Confirming/Changing/Failed:
- Public: "Windows treats “<network>” as a public network, so it blocks devices
  announcing themselves. The app still asks for them every 30 seconds." Buttons:
  **Make this network private…**, **Not now**.
- Private: "Windows Firewall blocks devices announcing themselves to this app on
  private networks. The app still asks for them every 30 seconds." Buttons:
  **Allow on private networks**, **Not now**.
- Domain: text only ("Your organisation manages this network's firewall").
- Changing: spinner + "Waiting for Windows…" in place of the first button.

AccessKit: a group named by its text and marked as a polite live region; buttons
named as shown; busy while Changing; the confirmation is a dialog with its question
as the description.

## Risks / Trade-offs

- [Responders that ignore legacy unicast] → `mdns-sd` and WSD still run; Avahi,
  macOS mDNSResponder and Samba boxes answer legacy unicast (measured: NAS, Apple TV,
  Chromecast, Pi-hole on the user's network).
- [AllowUnicastResponseToMulticast turned off by policy] → no answers either way;
  no banner (detection needs a unicast answer); same as today.
- [Multicast traffic: two queries every 30 s per interface] → tiny, and only while
  a Network pane is visible.
- [Spoofed answers on the LAN] → on-link source check, query id, caps, and hosts are
  only a list of names to connect to; connecting still authenticates (SMB/SFTP host
  keys).
- [Make Private on a network that is not the user's] → explicit confirmation naming
  the network with the warning; never offered for Domain networks.
- [PowerShell restricted (Constrained Language Mode)] → profile read fails → state
  Unknown → no banner; discovery itself is unaffected.

## Open Questions

- Should **Not now** be remembered per network name across restarts? Proposed: per
  session, so a later fix is noticed and a lasting problem is not hidden for good.
