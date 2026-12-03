## 1. Engine

- [x] 1.1 `normalise_typed` (first line, trim, one quote pair, `file://`); table tests
- [x] 1.2 Pending file-goto marker set by `nav.goto.commit`; on a "not a directory" read failure of that target, navigate the pane to the parent (replacing the dead history entry) and set `listing.reveal`; clear the marker on any other navigation
- [x] 1.3 Tests on temp dirs: file path, missing path (no move), folder (unchanged), path with spaces and quotes, file in an archive, back returns to the original folder
- [x] 1.4 Graceful-failure test: empty or oversized pasted text returns Err and changes nothing

## 2. Wrap up

- [x] 2.1 `CHANGELOG.md` (Added: paste a file path to jump to it)
- [ ] 2.2 clippy `-D warnings`, `cargo xtask layers`, `cargo fmt --check`, devlog entry
