## Context

Today `Ctrl+Shift+E` / `Ctrl+Shift+O` (`pane.split.horizontal` / `.vertical`, `engine/src/pane_cmds.rs`) split the focused pane, and the new pane keeps the focused pane's kind (Media and Preview turn into Files). To get a different kind you then use the header selector (`pane.kind.set`). `Ctrl+Tab` / `Ctrl+Shift+Tab` are chord-handled in `apps/fm-app/src/menu.rs` (`count_and_consume_key`, dispatching `workspace.next` / `.prev` with `hold: true`). In `recent` order, a held walk ends with `workspace.walk_end` when Ctrl is released (`Session::workspaces.walking()`).

The user wants PhpStorm's Switcher feel, on `Ctrl+Shift+Tab` only, and picking a type must always be able to add a pane, never just focus one.

## Goals / Non-Goals

**Goals:**
- One gesture plus one letter opens a new pane of any kind, beside the focused pane.
- The popup teaches itself: letters and icons are visible, and the mouse works too.
- Zero change for people who don't use it, except for the freed `Ctrl+Shift+Tab`.

**Non-Goals:**
- Focusing individual existing panes from the switcher (workspaces yes, panes no).
- User-configurable letters or kind order.
- A general command palette.

## Decisions

1. **The popup is modal and does not depend on held keys.** Unlike PhpStorm, releasing the modifiers neither closes it nor picks a row. You can press the chord, let go and then press `T`. Letters also work while Ctrl/Shift are still held (`Ctrl+Shift+T` inside the popup is read as `T`), so the fast path is a single hand movement. *Alternative:* commit on release, as PhpStorm does. Rejected: there is no "current" item worth committing on release, and a hold requirement punishes slow readers, which runs against the accessibility-first stance.

2. **The switcher consumes all keys while open.** This removes any clash with global chords such as `Ctrl+Shift+T` or `Ctrl+Shift+G`. Inside the popup these keys mean "pick row", and the visible hints make that obvious. Global chords keep their meaning everywhere else.

3. **Letters, not digits.** There are 8 kinds, and mnemonic letters can be learned by heart. Trash uses `B` (bin), because `T` is Terminal and `R` does not suggest Trash. Order: Files, Terminal, Preview, SFTP, Network, Trash, Media, Git (the selector's order). Smb is never listed (legacy).

4. **`pane.open {kind, axis?}` is a new command; split and set-kind stay as they are.** It reuses `layout.split` and then the `pane.kind.set` code path on the new pane (factored into a shared function), so start-up behaviour is the same. Media: if a Media pane exists, it focuses that pane before splitting, so no pane is created and then removed. *Alternative:* a `kind` param on `pane.split.*`. Rejected: overloads a command bound to a shortcut, and the menu needs per-kind entries anyway.

5. **The UI picks the axis.** The engine has no pixel sizes, so the switcher reads the focused pane's rect from the frame and passes `axis` (wider than tall → horizontal). The command defaults to horizontal when `axis` is missing, so scripts and menu entries work.

6. **Switcher state lives on `Session`** (`pane_switcher: Option<SwitcherState { column, selected }>`), opened by command `pane.switcher` and closed by the UI. This keeps the "everything is a command" rule (it's bindable and in the menu) and makes the open state testable without egui. The widget lives in `fm-ui/src/pane_switcher.rs` and returns an action (`Open(kind) | SwitchWorkspace(index) | NewWorkspace | Move | Close`). `fm-app` turns that action into dispatches.

7. **Chord routing in `menu.rs`:** the existing loop checks Shift first. New rule: if `session.workspaces.walking()`, `Ctrl+Shift+Tab` dispatches `workspace.prev {hold: true}` as before. Otherwise it dispatches `pane.switcher`, or moves the selection when the switcher is already open. `workspace.prev` drops `shortcut: Some("Ctrl+Shift+Tab")`, so menus and keymap listings stop advertising it.

8. **The right column holds the workspaces, in tab order and numbered by digit.** Tab order (not recent order) keeps the digits identical to Ctrl+1…9/0, so one numbering works everywhere and the Ctrl+Tab walk stays the recent-order tool. Letters on the left and digits on the right never collide, so both columns answer to keys without first moving between columns. Switching goes through the existing `workspace.switch`. A final "New Workspace" row (`W`, or `+`) dispatches `workspace.new`. `W` is not a pane-type letter, and the letter table test also guards it, so it never collides with a pane type. The pane-kind icons per workspace come from each tab's stored layout (`Session::workspaces.tabs`), read-only, with no I/O. *Alternative:* recent order, like PhpStorm's recent files. Rejected, because the digits would then shift around.

## Risks / Trade-offs

- [Cycle-order users lose their Previous Workspace shortcut] → it stays in the Workspace menu. Note it in the CHANGELOG under Changed, and offer `Ctrl+PageUp` later if anyone asks.
- [Muscle memory: `Ctrl+Shift+Tab` used to switch workspace] → the popup is harmless (Escape closes it) and makes the new meaning visible immediately.
- [Key swallowing could hide a key the user meant for the pane] → the popup only opens on an explicit chord and closes on Escape or a click outside. A snapshot and a test cover that a swallowed key never reaches a terminal.
- [Letter clashes as kinds are added] → assignments live in one table next to `PaneKind`. A unit test asserts the letters are unique and that every selectable kind has one.

## Migration Plan

No data migration: saved workspaces and prefs are unchanged. Rollback means restoring the `workspace.prev` shortcut and removing the routing branch.

## Open Questions

- Could the workspace rows later expand to show their panes, so a single pane can be focused directly? Left out of this change.
