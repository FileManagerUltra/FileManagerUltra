## Why

Ctrl+Shift+P (`view.content.toggle`) toggles: with any Content pane open it closes the first one it finds, wherever it is. With pins and several Content panes that is surprising, and pressed while editing it can close the very pane holding unsaved edits. Closing a pane already has Ctrl+Shift+W.

## What Changes

- **BREAKING (behaviour):** Ctrl+Shift+P always opens a new Content pane to the right of the focused pane; it never closes one. Focus stays where it was. The menu entry becomes View › New Content Pane.
- Pressed in a Content pane in Edit mode, the new pane is a live preview of that editor (pinned to it, as `editor.open_live_preview` makes), so "show me what I'm writing" is one chord.
- Pressed anywhere else, the new pane follows focus, as before.
- A maximized pane is restored so the new pane is visible.
- An unpinned Content pane also follows editors: after the user focuses a Content pane in Edit mode, unpinned Content panes show its text live, and their pin pins to it. This fixes that an unpinned live preview could not be pinned back to its editor.
- Hovering a Content pin paints a large pin badge in the middle of the pane it shows (where the pane numbers used to be), besides the outline; editors with a pinned live preview get the small pin mark in their header.
- The command id `view.content.toggle` is kept so saved shortcut overrides, scripts and the control channel keep working.

## Capabilities

### Modified Capabilities

- `pane-types`: "Content pane shortcut is unchanged" now opens, never closes.
- `content-pane`: the "Bad or stale target" scenario no longer speaks of a toggle; following focus includes editors; the pin hover paints a large pin.
- `text-editor`: "Live preview source" adds Ctrl+Shift+P from an editor.

## Impact

- `crates/engine/src/content_cmds.rs` (`toggle`, pump), `editor_live.rs` (shared split helper), tests that opened and closed through the toggle.
- `fm-layout` focus bookkeeping (`last_editor`, `content_editor_source`); `fm-ui` pin label, pin mark and hover overlay.
- Menu label, shortcut list, `docs/architecture.md`, CHANGELOG.
