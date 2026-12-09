## Why

With the maximize button added, the pane header holds a magnifier, the type picker, maximize and close, and in Files panes back/forward too. It starts to feel busy. Most of those buttons have a key or menu entry, and some people would rather not see them.

## What Changes

- Header icons (zoom magnifier, maximize/restore, close) are drawn in the muted text colour at rest and in full colour while hovered, focused or active (a zoomed pane, a maximized pane). The muted colour keeps at least 4.5:1 contrast in both themes.
- The close button becomes a drawn X in a 24×24 target, the same size and weight as the maximize icon (it was a small "×" character).
- The maximize icon is four corner brackets (the Media pane's fullscreen icon); restore turns them inward.
- New: `Close Pane` gets the shortcut Ctrl+Shift+W (it was menu-only).
- New preference, Preferences › Appearance › **Pane headers: Full / Minimal** (below Density) (`minimal_pane_headers`, off by default): hides the zoom magnifier, maximize, close and back/forward buttons; keys, the mouse wheel and the menus still reach them. The pane title and type picker stay.

## Capabilities

### Modified Capabilities
- `panes`: close button look and shortcut; header icons are quiet; minimal headers.
- `pane-arrangement`: maximize button look; hidden with minimal headers.

## Impact

- `crates/ui` (`pane.rs`, `media_icons.rs`, `preferences.rs`), `crates/engine` (`prefs.rs`, `display_prefs_cmds.rs`, `pane_cmds.rs`), `apps/fm-app` (shortcut table). No new dependencies.
