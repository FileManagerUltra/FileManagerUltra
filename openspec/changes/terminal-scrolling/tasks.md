## 1. Shared scroll helpers

- [x] 1.1 Move the editor's `scroll_thumb` and thumb geometry (`thumb_top`) to a shared module (`crate::kit` or `theme`), keep the editor using it, editor snapshots unchanged
- [x] 1.2 Extract the edge-scroll speed curve (`EDGE_ZONE`, 240 pt/s → 10×) into one shared helper used by the editor, the preview's `select_edge_scroll` and the terminal; keep `selection_drag_scrolls_near_and_past_the_edges_only` green

## 2. Lead row in the snapshot (fm-term)

- [x] 2.1 Add a vendored `vt100` accessor for one retained history row by index (no offset toggling); document it in `vendor/FM-VENDORED.md`
- [x] 2.2 `Snapshot` gains `lead: Vec<Cell>` and `lead_wrapped: bool` (the row above the view; empty at the top of history and on the alternate screen)
- [x] 2.3 Tests: lead row matches the row shown after scrolling one more line; empty at the top of history, on the alternate screen and with no history; survives reflow

## 3. Scroll position with a fraction (ui)

- [x] 3.1 Per-pane `frac` in egui temp memory and `scroll_by_px(s, pane, px, line_h)`: carries whole lines into `terminal_scroll`, clamps at the live screen and the oldest row
- [x] 3.2 Reset `frac` on typing, paste, Shift+PageUp/PageDown, `term.clear_scrollback`, resize and restart
- [x] 3.3 Paint with the shift: grid translated by `frac * line_h`, lead row above, clipped to the pane; cursor, selection, links and box drawing shifted too
- [x] 3.4 `cell_at`/`buffer_cell` account for the shift, including the lead row (selection, double/triple click, links); application mouse reports keep unshifted grid coordinates
- [x] 3.5 Unit tests: `scroll_by_px` carry and clamping at both ends; hit-testing at frac 0, 0.5 and on the lead row

## 4. Wheel speed and acceleration

- [x] 4.1 Prefs: `terminal_scroll_speed_pct` (50–300, default 100) and `terminal_wheel_acceleration` (default true) with serde defaults, clamped getters, `prefs.set` validation
- [x] 4.2 Engine tests: valid values persist; 10, 301, 1.5, "fast" and "yes" return `Err` and keep the previous values; hand-edited out-of-range values clamp
- [x] 4.3 Preferences › Terminal: slider for scroll speed, checkbox for wheel acceleration (both themes); nothing in the pane header, context menu or shortcuts
- [x] 4.4 Read raw `MouseWheel` events: `Point` → pixels × speed, applied directly; `Line` → 3 lines × speed × acceleration into a pending distance eased over ~100 ms; `Page` → one screen; repaint only while pending
- [x] 4.5 Acceleration state: +0.5 per same-direction notch within 120 ms, cap 4×, reset on pause or direction change; never for `Point`
- [x] 4.6 Unit tests: slow trackpad deltas accumulate; one notch = 3 lines at 100 % and 6 at 200 %; acceleration ramps, caps at 4× and resets; off = constant; application-mouse wheel path unchanged (`application_wheel_is_fractional_bounded_and_shift_bypasses_it` stays green)

## 5. Scroll bar

- [x] 5.1 Track on the right edge, floating over padding/last column; shown only with history and not on the alternate screen; thumb size/position from `offset + frac`, min 24 pt
- [x] 5.2 Interaction registered over the grid: drag keeps the grab offset, track click centres the thumb; no selection change, no `term.mouse` report, also with application mouse reporting on
- [x] 5.3 Move the "scrollback -N (type to return)" label left of the bar
- [x] 5.4 Tests: dragging the handle sets the expected offset; a press on the bar leaves the selection untouched and sends no mouse report; bar hidden on the alternate screen and without history
- [x] 5.5 `egui_kittest` snapshots, dark and light: bar at rest mid-history, hovered bar, partly scrolled view (frac 0.5)

## 6. Accelerating edge scroll while selecting

- [x] 6.1 Replace the 1-line/50 ms timer with the shared speed curve fed into `scroll_by_px` each frame while a selection drag is within/past the edge; `request_repaint()` while active; stop at the history limits and on release
- [x] 6.2 Update the selection head after each scroll step from `drag_pos` (pointer held still or outside the window)
- [x] 6.3 Tests: speed grows with distance past the edge and is 0 away from it; a drag held past the top for N frames scrolls and extends the selection; anchor unchanged; selection copy spans all rows

## 7. Screen-reader accessibility

- [x] 7.1 Terminal area node: `Role::Terminal`, label "Terminal" plus folder when known
- [x] 7.2 Scroll bar node: `Role::ScrollBar`, vertical, value/min/max in lines, label "Terminal history", `controls` the terminal; no node when the bar is hidden
- [x] 7.3 Handle AccessKit `ScrollUp`, `ScrollDown` and `SetValue` (clamped) via `scroll_by_px`
- [x] 7.4 Preferences › Terminal: slider and checkbox carry their labels and values in the tree, keyboard operable
- [x] 7.5 `egui_kittest` tests: roles, labels, value/min/max at top, middle and live screen; action requests scroll and update the value; no bar node on the alternate screen; Preferences controls found by label
- [ ] 7.6 Manual check with Orca (and Narrator/VoiceOver when available); add the steps to the manual checks in `docs/development.md`

## 8. Windows

- [x] 8.1 Wheel classification by whole vs fractional steps; unit tests for 1.0, 3.0, 0.25, −0.1 and mixed sequences (fractional input never accelerates)
- [x] 8.2 Snapshot/geometry tests at `pixels_per_point` 1.25 and 1.5: half-line offset without seams, crisp handle
- [x] 8.3 Run clippy and the `fm-ui`/`fm-term`/`fm-engine` tests on Windows (Windows desktop session when reachable, otherwise CI) Checked manually by the user on Windows, 2026-12-20.
- [x] 8.4 Manual check on Windows 11: notched mouse wheel, precision touchpad, high-resolution wheel if available, 125 %/150 % scaling, selection past the window edge, PowerShell and cmd with long output; add the steps to `docs/development.md` Checked 2026-12-20 on Windows 10 22H2 at 200 % display scaling (terminal zoom up to 400 % also fine), build 4: all passed; not on Windows 11 or at 100/125/150 %, no oh-my-posh, WSL mc/btop not installed (user accepted).

## 9. Docs and wrap-up

- [x] 9.1 Update `docs/architecture.md` if the shared scroll helpers or `Snapshot` change is worth a line
- [x] 9.2 `CHANGELOG.md` under `[Unreleased]` → Added: terminal scroll bar, smooth scrolling, scroll speed and wheel acceleration settings; Changed: selecting past the edge scrolls faster the further you drag
- [x] 9.3 `cargo test -p fm-term -p fm-engine -p fm-ui --lib --tests`, snapshots, `cargo clippy` for those crates with `-D warnings`, `cargo xtask layers`, `cargo xtask brand-check`, `cargo fmt --all -- --check`
- [x] 9.4 Try it in the app: long `seq 1 100000` output, select across thousands of lines, trackpad and mouse wheel, vim/less (no bar), mc with Shift
- [ ] 9.5 Append to `log/devlog.md`; archive with the archive workflow (syncs the delta into `openspec/specs/terminal-pane/spec.md`)
