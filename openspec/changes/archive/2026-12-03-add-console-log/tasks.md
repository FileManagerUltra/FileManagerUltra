## 1. Core log

- [x] 1.1 `engine/src/console.rs`: `Source`, `Level`, `Entry`, bounded `ConsoleLog` with push/truncate/redact, filter and text-search helpers; tests (cap, truncation, redaction fixtures)
- [x] 1.2 Add `ConsoleLog` to `Session`
- [x] 1.3 `engine/src/console_cmds.rs`: `console.toggle/clear/copy/save/filter.set`, register in `commands.rs`, graceful-failure and fuzz tests

## 2. Feeding the log

- [x] 2.1 File jobs: write per-item outcome on finish/fail/cancel in `fileops`
- [x] 2.2 Sync: start, summary, per-item detail, live-sync runs and watcher start/stop in `sync_hub`
- [x] 2.3 SFTP/SMB: connect/disconnect/failure and per-file transfer outcome
- [x] 2.4 Cap-and-summarise large runs (200 items of detail); test a 50 000-item run stays bounded and that entries exist while the panel was never opened

## 3. UI

- [x] 3.1 Console bottom panel: virtualized rows, expand detail, source/level/text filters, follow tail, copy/save/clear
- [x] 3.2 Always-present small status-bar button; View menu entry and shortcut in `fm-app`
- [x] 3.3 `egui_kittest` snapshots in dark and light

## 4. Wrap up

- [x] 4.1 Update `docs/architecture.md`, `docs/roadmap.md`, `CHANGELOG.md` (Added)
- [x] 4.2 clippy `-D warnings`, `cargo xtask layers`, `cargo xtask brand-check`, `cargo fmt --check`, devlog entry
