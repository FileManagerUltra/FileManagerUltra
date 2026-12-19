## 1. Direct mDNS questions (fm-discovery)

- [x] 1.1 `mdns_unicast` query builder: random id, two PTR questions (`_smb._tcp.local`, `_sftp-ssh._tcp.local`), follow-up SRV/A query for an instance answered without them
- [x] 1.2 Bounded reply parser (PTR, SRV, A, AAAA; others skipped; compression backwards only, ≤32 hops; ≤9000 bytes, ≤64 records, name ≤255 bytes/128 labels); tests with the captured replies from the user's NAS, an Apple TV and a Chromecast, plus hostile cases (loop, forward pointer, overlong, truncated, 10 000 records, wrong id, QR=0)
- [x] 1.3 Per-interface sockets (ephemeral port, `IP_MULTICAST_IF`, TTL 255); accept only source port 5353 from an on-link address with the right id; rounds when a Network pane becomes visible and every 30 s while visible, on the WS-Discovery thread
- [x] 1.4 `HostList`: same keys as the listener, `seen_by` bits (listener/unicast/wsd), `ws:<ip>` replaced when mDNS names the address; tests for listed-once and replacement
- [x] 1.5 `NetworkFs::requery()` and `announcements_blocked()` (unicast-only host after two rounds); tests with a fixed host list
- [x] 1.6 Live check from Linux against the LAN (temporary, not committed): NAS 192.168.0.50 found by name with SMB and SFTP

## 2. Engine: firewall state and commands (Windows)

- [x] 2.1 `engine/src/firewall.rs`: state enum, detection polled from discovery on Windows only, profile read (`Get-NetConnectionProfile` JSON, 64 KiB cap, hidden PowerShell), interface-index mapping, sanitised network name; parse tests incl. garbage/oversized → Unknown
- [x] 2.2 Elevated runner: fixed scripts with one placeholder, `ps_literal()`, UTF-16LE base64, `Start-Process -Verb RunAs -Wait -PassThru`; tests that only the index/path changes and hostile values stay literal
- [x] 2.3 `engine/src/firewall_cmds.rs`: `network.firewall.make_private` (→ Confirming, then Changing on confirm), `network.firewall.allow_private`, `network.firewall.cancel`, `network.firewall.dismiss`; params must be null/empty; disabled off Windows and in the wrong state; register in `commands.rs`; fuzz + bad-params tests
- [x] 2.4 Outcome mapping with an injected runner: success → re-check + requery; UAC cancel → Failed(no approval); other → Failed(manual steps for that case)

## 3. UI: banner and confirmation

- [x] 3.1 Network pane banner (Public / Private / Domain / Changing / Failed variants), buttons dispatching the commands; confirmation dialog for Make private
- [x] 3.2 AccessKit: named group, polite live region, busy while Changing, dialog description; UI test for roles/names and dispatched ids
- [x] 3.3 Snapshots dark + light: `pane_network_firewall_{public,private_failed,changing,confirm}_{dark,light}` (the confirmation is drawn over the pane)

## 4. Docs and gate

- [x] 4.1 `docs/architecture.md` network discovery (three paths, detection, elevation), `docs/development.md` manual Windows check, `CHANGELOG.md` Added/Fixed lines
- [x] 4.2 Gate: discovery/engine/ui tests, clippy (engine also for `x86_64-pc-windows-msvc`), layers, brand-check, fmt; Windows CI run (the Windows-target clippy ran in CI, `clippy (windows-latest)`; Windows tests passed in runs 50495001545 and 50513018865)
- [x] 4.2a Scripts checked on Windows 11 / PowerShell 5.1 (2026-12-19, read-only): profile query runs and parses; all four scripts parse; encoded command round-trips; quoted path literal correct
- [ ] 4.3 Manual check on Windows (user): Public Wi-Fi → NAS by name without changes → banner → Make private → UAC → banner gone; UAC cancel; Not now; Narrator/NVDA reads banner and dialog
