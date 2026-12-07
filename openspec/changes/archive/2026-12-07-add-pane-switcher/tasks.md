## 1. Engine: pane.open

- [x] 1.1 Reuse `pane.kind.set`'s logic for the new pane (done by calling its `run` on the new pane id; no refactor needed)
- [x] 1.2 Add `pane.open {kind, axis?}` in a new `engine/src/pane_open_cmds.rs`: Media focuses the existing pane first; otherwise split the focused pane along `axis` (default horizontal), apply the kind to the new pane, focus it
- [x] 1.3 Register `specs()` in `commands.rs`; add the Panes ▸ New Pane ▸ <kind> menu entries (one per selectable kind)
- [x] 1.4 Tests: second terminal leaves the first shell running; vertical axis; Media exists → no new pane; new Files pane starts at the focused local folder or home; malformed params (non-object, missing/unknown kind, bad axis) → `Err`, layout unchanged; fuzz suite passes

## 2. Engine: switcher state and shortcuts

- [x] 2.1 Add a kind→letter/label table next to `PaneKind` (F T P S N B M G, selector order, no Smb), with a test for unique letters (none of them `W`) and full coverage of selectable kinds
- [x] 2.2 Add `Session::pane_switcher: Option<SwitcherState>` and the `pane.switcher` command (menu Panes ▸ Pane Switcher…, shortcut `Ctrl+Shift+Tab`); bad params → `Err`
- [x] 2.3 Remove the `Ctrl+Shift+Tab` shortcut from `workspace.prev` (the command and menu entry stay)

## 3. UI: switcher popup

- [x] 3.1 `fm-ui/src/pane_switcher.rs`: modal popup with rows (letter, kind icon, label, marker for kinds already in the workspace), the focused pane's folder in the footer, and theme tokens only; returns `Open(kind) | SwitchWorkspace(index) | NewWorkspace | Move | Close`
- [x] 3.2 Right column: open workspaces in tab order with digit (1–9, 0; none past ten), name, pane-kind icons and an active marker, ending with a "New Workspace" row (plus icon, `W`); returns `SwitchWorkspace(index)` / `NewWorkspace`
- [x] 3.3 Keys: letters, digits, `W`/`+` with or without modifiers, Up/Down, Left/Right (column), Tab/Shift+Tab, Ctrl+Tab/Ctrl+Shift+Tab, Home/End, Enter, Escape; every other key is consumed. Click a row → open; click outside or window focus lost → close; releasing modifiers does nothing
- [x] 3.4 Snapshots (with 1 and 3 workspaces, New Workspace row visible) in dark and light, plus one at 1.5× zoom (the app has no high-contrast app theme yet; only the editor has one); tests that unrelated keys and text are swallowed, and an app test that Ctrl+Shift+Tab from a terminal opens the switcher

## 4. App wiring

- [x] 4.1 `menu.rs` chord loop: during a walk, `Ctrl+Shift+Tab` → `workspace.prev {hold:true}`; otherwise open the switcher, or move its selection when already open. Keep dialog/text-field exclusions
- [x] 4.2 Turn the popup action into `pane.open {kind, axis}` (axis from the focused pane's rect, wider → horizontal) or `workspace.switch` / `workspace.new`; close the switcher state afterwards
- [x] 4.3 Tests: pressing 3 in the switcher activates workspace 3; pressing W adds and activates a workspace; Ctrl+Shift+Tab inside a held walk steps back; outside a walk it opens the switcher; works from a focused terminal with nothing sent to the shell

## 5. Docs and finish

- [x] 5.1 CHANGELOG `[Unreleased]`: Added (Pane Switcher on Ctrl+Shift+Tab: open a new pane of any type, switch workspace or add one; Panes ▸ New Pane menu) and Changed (Ctrl+Shift+Tab no longer goes to the previous workspace outside a Ctrl+Tab walk)
- [x] 5.2 Update the shortcut lists in `docs/` and the in-app shortcut overview, if any mention Ctrl+Shift+Tab
- [x] 5.3 Run the AGENTS.md §4 checks for the touched crates (one crate at a time, `CARGO_BUILD_JOBS=1`), and append to `log/devlog.md`
