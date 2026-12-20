## 1. Discovery log

- [x] 1.1 `Trace` in `fm-discovery`: sink set once, nothing formatted without it, per-report dedup, length cap
- [x] 1.2 Log first sightings per host, service and path; listener interfaces, errors and goodbyes; each round of direct questions and WS-Discovery when its result changes
- [x] 1.3 Engine: `network` Console source; discovery lines (with detail) reach the Console; firewall profile reads are logged

## 2. Probe

- [x] 2.1 `NetworkFs::probe`: one at a time, forces direct questions, a fresh browse and a WS-Discovery probe, reports within 12 s
- [x] 2.2 `network.probe` command, View menu item and Console header button; fuzz-safe (no PowerShell under unit tests)
- [x] 2.3 Tests: first-sighting log, report contents, dedup, command opens the Console, bad params refused; Console snapshots re-recorded

- [x] 2.4 During a probe, the mDNS library's debug records reach the Console (15 s, 300 lines, never the diagnostics file); repeated listener lines are deduplicated; hosts known only by address read "A host at …"

## 3. Check on Windows

- [x] 3.1 Install the CI build on the Windows PC, open Network, run Probe Network, and read which path found the NAS (user)
