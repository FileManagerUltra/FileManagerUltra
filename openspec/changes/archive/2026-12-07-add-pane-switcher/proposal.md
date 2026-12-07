## Why

Opening a pane of a particular type takes two steps today: split (`Ctrl+Shift+E` / `Ctrl+Shift+O`, which copies the focused pane's type), then change the type in the header selector. A second terminal or another Files pane beside a Git pane should take one quick, discoverable gesture, without another chord to memorise.

## What Changes

- New **Pane Switcher** popup on `Ctrl+Shift+Tab`, modelled on PhpStorm's Switcher: a list of pane types, each with an icon and a mnemonic letter (F Files, T Terminal, P Preview, S SFTP, N Network, B Trash, M Media, G Git). Pressing a letter, or picking with the arrows, Enter or the mouse, opens a **new** pane of that type next to the focused pane, even when one of that type is already open. Media remains the one exception: there is only ever one Media pane, so choosing it focuses the existing one.
- The switcher's right column lists the **open workspaces** in tab order, numbered `1`–`9`/`0` like Ctrl+1…9/0, with small icons of the panes each holds. Pressing a digit, or picking with the arrows (Left/Right switches column), Enter or the mouse, switches to that workspace. Its last row, **New Workspace** (`W` or `+`), creates one, as Ctrl+T does.
- New command `pane.open {kind, axis?}`: splits the focused pane and gives the new pane the requested type. The switcher and a new **Panes ▸ New Pane ▸ …** submenu both dispatch it.
- **BREAKING (shortcut):** `Ctrl+Shift+Tab` no longer runs `workspace.prev` on its own. In the default `recent` order, Shift+Tab still steps back while a `Ctrl+Tab` walk is in progress (Ctrl held). In `cycle` order, Previous Workspace stays available from the Workspace menu but has no shortcut.

## Capabilities

### New Capabilities
- `pane-switcher`: the `Ctrl+Shift+Tab` popup: pane types (letters) on the left, open workspaces (digits) on the right, keyboard and mouse behaviour, layout and theming.

### Modified Capabilities
- `pane-types`: adds `pane.open`, which opens a new pane of a given kind (the Media single-pane rule still applies).
- `workspaces`: `Ctrl+Shift+Tab` is no longer bound to `workspace.prev`, except as the step back inside a held `Ctrl+Tab` walk.
- `terminal-pane`: `Ctrl+Shift+Tab` in a focused terminal opens the switcher rather than changing workspace; it is still never sent to the shell.

## Impact

- `crates/engine`: new `pane.open` command (in `pane_cmds.rs` or a new module), switcher-open state on `Session`, a change to the shortcut on `workspace.prev`, fuzz coverage.
- `crates/ui`: new switcher popup widget, with snapshots in dark and light.
- `apps/fm-app`: the Ctrl+Tab chord handling in `menu.rs` (opening the switcher vs. a step back in a walk), and the menu entries.
- Specs: new `pane-switcher`; deltas for `pane-types`, `workspaces` and `terminal-pane`. `CHANGELOG.md` gets an Added and a Changed entry.
- No new dependencies.
