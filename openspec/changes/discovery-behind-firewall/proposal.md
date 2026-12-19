## Why

On Windows the Network folder can stay empty while Explorer shows the user's NAS. A
user hit this on 2026-12-19 (Windows 11, home Wi-Fi marked **Public**, NAS at
192.168.0.50). mDNS answers arrive as multicast to UDP 5353. Windows Defender Firewall
counts them as unsolicited inbound traffic and drops them whenever the app is not
allowed on the network's profile. That happens on every network Windows marks Public
unless the user ticked Public, and on Private networks when they did not tick Private.
Windows asks only once and the app cannot bring the question back. Reading the
firewall rules needs administrator rights, so the app cannot even tell what is wrong.

A WS-Discovery fix (probe for `wsdp:Device`, use the sender of a ProbeMatch without
`XAddrs`) already makes Samba NAS boxes show up behind the firewall, but only as a
bare IP address and only for SMB. Devices that announce themselves only over mDNS
(Macs, Linux machines running Avahi, SFTP services, many NAS models) stay missing.

## What Changes

- **Discovery works behind the firewall, on every platform.** Besides the existing
  mDNS listener, the app sends mDNS questions for `_smb._tcp` and `_sftp-ssh._tcp`
  from an ordinary (non-5353) port on each local interface: "legacy unicast",
  RFC 6762 §6.7. Responders answer such questions directly to the sender. The
  firewall lets that answer in as a reply to the app's own query, and it carries
  everything needed: instance name, host name, port and addresses. Hosts found this
  way are listed with their real names. The questions are repeated while a Network
  pane is visible (right away, then every 30 s), next to WS-Discovery.
- **Blocked announcements are detected without reading rules.** On Windows, when a
  host answers the direct questions but the mDNS listener has not reported it after
  two rounds, the app concludes that multicast answers are blocked.
- **A banner explains it and offers the fix (Windows only).** It appears in the
  Network pane when announcements are blocked:
  - on a network Windows marks **Public**: it names the network and offers
    **Make this network private…** (`network.firewall.make_private`). A confirmation
    says to do this only for your own home or work network; then Windows asks for
    administrator approval and the network's profile becomes Private;
  - on a **Private** network: it offers **Allow on private networks**
    (`network.firewall.allow_private`), which after administrator approval switches
    this program's inbound block rules on the Private profile to allow;
  - **Not now** (`network.firewall.dismiss`) hides it for the session.

  After a change the app checks again and re-queries discovery. Without a change,
  devices still show through the direct questions; only devices that just came
  online take up to 30 s to appear.
- macOS and Linux get the direct questions too (useful behind their own firewalls),
  but no banner, and the firewall commands are disabled.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `network-browsing`: new requirements "Discovery behind a firewall" (unicast mDNS
  questions, merged with announcements) and "Firewall notice (Windows)" (detection,
  banner, the two fixes, outcomes, accessibility).
- `security`: new requirements for the unicast mDNS parser (bounded, hostile replies,
  on-link senders only) and for the elevated Windows changes (user-initiated, fixed
  scripts, only an integer interface index or the program's own path inserted,
  network names from Windows shown sanitised and never put into a script).

## Impact

- `fm-discovery`: new `mdns_unicast` module (query builder, bounded DNS reply parser
  for PTR/SRV/TXT-skip/A/AAAA with name compression, per-interface sockets like
  `wsd.rs`), merged into `HostList` under the same keys the mDNS listener uses, so a
  host is listed once. New `NetworkFs::requery()`.
- `fm-engine`: `firewall` module (state, detection input from discovery, Windows-only
  PowerShell runner for the network profile and for the elevated changes), new
  `firewall_cmds.rs` with three commands, fuzz coverage.
- `fm-ui`: banner in the Network pane (`NoticeBanner`), confirmation for
  "Make this network private…", AccessKit, dark/light snapshots.
- No new dependencies, no `unsafe`: PowerShell is run the way
  `engine/src/devices/platform.rs` already does; elevation via
  `Start-Process -Verb RunAs`.
- Docs: `docs/architecture.md` (network discovery), `docs/development.md` (manual
  Windows check), `CHANGELOG.md`.
