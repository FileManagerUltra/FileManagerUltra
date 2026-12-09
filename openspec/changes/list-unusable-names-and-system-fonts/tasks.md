## 1. Unusable names

- [x] 1.1 `fm-vfs`: `EntryMeta::unusable`, `Unusable`, `escaped_name` with tests (control, bidi, invalid UTF-8, backslash, caps)
- [x] 1.2 `fm-fs-local`: list control-character and non-UTF-8 names flagged, label escaped, metadata from the real file; tempdir test
- [x] 1.3 `fm-engine`: `selection_uris` skips unusable rows (commands, drag); property reads and the Content preview skip them; test
- [x] 1.4 `fm-ui`: no context menu, drag, drop or open on unusable rows; notice and tooltip explain; symlink targets escaped

## 2. System fallback fonts

- [x] 2.1 `fm-engine::system_fonts`: per-OS candidates, first readable font per group, size cap, magic check, background loader; tests
- [x] 2.2 `fm-ui::markdown_fonts::set_system_fallbacks`: append to every family and rebuild once
- [x] 2.3 `fm-app`: start the loader at startup, poll per frame, hand over once

## 3. Finish

- [x] 3.1 Visual check with the hostile fixtures (escaped names listed) and with fallback fonts (CJK title renders)
- [x] 3.2 CHANGELOG, devlog, the checks of AGENTS.md §4
