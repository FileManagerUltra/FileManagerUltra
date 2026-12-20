## 1. Platform bridge

- [x] 1.1 (Dependencies approved by the user 2026-12-11.) Add `"accesskit"` to the workspace eframe features; `cargo check`, `cargo deny check`; record the decision in AGENTS.md §7
- [ ] 1.2 Re-diff vendored `egui-winit` with the feature on; build Linux and Windows (wgpu) targets
- [ ] 1.3 Spike: with Orca (X11 and Wayland), Narrator and VoiceOver, confirm the window, a button and a live-region label change are spoken; note results in `docs/development.md`
- [ ] 1.4 Check frame time with no screen reader running is unchanged (tree not built)
- [ ] 1.5 Re-verify the existing screen-reader claims in `docs/development.md` (pane zoom button etc.) and fix or flag what fails

## 2. Absolute rows in fm-term

- [x] 2.1 Vendored `vt100` grid: `rows_scrolled_total` counter (saturating `u64`), exposed through `Emulator`; document in `vendor/FM-VENDORED.md`
- [x] 2.2 Read text of an absolute row range (screen or retained history), with soft-wrap joins; evicted rows reported as a count
- [x] 2.3 Tests: counter with and without full history, after reflow, alternate screen; range text matches `text_between`

## 3. Announcement queue (engine)

- [x] 3.1 Per-terminal state: `announced_through`, submitted command row (recorded when `term.input` sends a line end), pending text, last output, timing
- [x] 3.2 In `Session::poll()`: debounce (150 ms quiet / 500 ms max), skip the command row and cursor row, sanitise, cap (1 000 chars, "and N more lines"), rate limit (2/s), pending buffer ≤ 64 KiB; nothing on the alternate screen or when the preference is off
- [x] 3.3 Sanitiser: drop C0/C1 controls, bidi overrides/isolates and marks; unit and proptest tests
- [x] 3.4 `terminal_announce_output` preference with serde default and `prefs.set` validation; tests (non-boolean → `Err`, unchanged)
- [x] 3.5 `term.read_output {pane?}` in `engine/src/term_a11y_cmds.rs`, added to `specs()`; Terminal menu entry, no shortcut; "No output" case; fuzz/graceful-failure tests (Files pane, wrong-typed pane → `Err`)
- [x] 3.6 Exit: queue "Process exited (code N)" when the shell exits and the pane stays
- [x] 3.7 Tests: `ls`-like output announced once without the command line; progress bar with `\r` read once complete; 100 000 lines → ≤ 2 announcements/s, each ≤ 1 000 chars; alternate screen silent; preference off silent

## 4. Terminal nodes (ui)

- [x] 4.1 Terminal node: `Role::Terminal`, label "Terminal, <folder>", focus follows egui focus
- [x] 4.2 Text runs per visible row (value, character lengths/positions/widths, word starts, bounds), wrapped rows joined, wide chars as one character; built only when the tree is active
- [x] 4.3 Caret at the cursor; visible selection as the text selection
- [x] 4.4 Live-region child (`Role::Status`, `Live::Polite`) fed from the engine's pending announcement, focused terminal only; two regions taking turns, text kept until the next announcement (Windows readers fetch it after the event)
- [x] 4.5 Exit banner: Restart button reachable by Tab with its name
- [x] 4.6 Preferences › Terminal: "Announce new output" checkbox (labelled, keyboard operable); not in the pane header or context menu
- [x] 4.7 `egui_kittest` tests: terminal role/label; run text per row incl. wrapped and wide characters; caret position; selection; live-region text after output; nothing on the alternate screen; exit announcement; Preferences checkbox by label

## 5. Windows

- [ ] 5.1 Spike on Windows 11 with NVDA and Narrator: window and controls announced, terminal text reviewable, live-region announcement spoken; record results (and JAWS if available)
- [ ] 5.2 ConPTY: re-arm `announced_through` after resizes and skip rows equal to their last announcement; tests with recorded ConPTY output of PowerShell (PSReadLine), cmd and WSL: no repeats after resize/clear, command echo skipped
- [ ] 5.3 `cfg(windows)` smoke test: run `cmd /c echo` in a real ConPTY terminal and check one announcement
- [ ] 5.4 Build, clippy and tests on Windows (wgpu target; Windows desktop session when reachable, otherwise CI)
- [ ] 5.5 Add Windows steps (NVDA, Narrator) to the manual checks in `docs/development.md`

## 6. Docs and wrap-up

- [x] 6.1 `docs/development.md`: manual screen-reader checks (Orca, Narrator, VoiceOver) for the terminal: read prompt, review by word/line, select, run `ls`, flood, htop, `term.read_output`, exit
- [x] 6.2 `docs/architecture.md`: accessibility bridge and the terminal's accessibility nodes
- [x] 6.3 `CHANGELOG.md` `[Unreleased]`: Added: screen-reader support (whole app), terminal readable by screen readers with new output announced, "Read last output"
- [x] 6.4 `cargo test -p fm-term -p fm-engine -p fm-ui --lib --tests`, snapshots; clippy `-D warnings` on those crates and `fm-app`; `cargo xtask layers`; `cargo xtask brand-check`; `cargo fmt --all -- --check`; `cargo deny check`
- [ ] 6.5 Manual run with Orca on Linux, and NVDA and Narrator on Windows
- [ ] 6.6 Append to `log/devlog.md`; archive (syncs `accessibility`, `terminal-pane` and `security` deltas)
