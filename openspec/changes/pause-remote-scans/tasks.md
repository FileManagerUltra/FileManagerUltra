## 1. Confirm

- [ ] 1.1 On the reported server, compare the MB/s in the Console for the same file with and without a folder count running; note both numbers here

## 2. Engine

- [ ] 2.1 `server_traffic`: record per server, guards, 1 s linger, wait that ends on cancel; unit tests including a panic while holding a guard
- [ ] 2.2 File operations hold guards for source and destination, released while parked on a decision
- [ ] 2.3 Folder listings the user opened and file reads hold a guard; polling does not
- [ ] 2.4 `SummaryHub`: wait between folders, one scan per server, waiting scans leave local places free, paused time left out of the scan time
- [ ] 2.5 Gallery walk waits between folders
- [ ] 2.6 Tests with a gated in-memory server: every scenario of the spec

## 3. UI

- [ ] 3.1 Paused text in Properties, Information and Thumbnails, with its accessible text; snapshots in both themes

## 4. Wrap-up

- [ ] 4.1 `docs/architecture.md` (concurrency), `CHANGELOG.md`, `log/devlog.md`
- [ ] 4.2 Tests, clippy, fmt, layers, brand-check
- [ ] 4.3 By hand on Windows: repeat 1.1 with the change; Orca reads the paused text
