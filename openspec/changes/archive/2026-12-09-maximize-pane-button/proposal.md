## Why

Showing only one pane (`pane.zoom`, Ctrl+Shift+X) can only be found through the Panes menu or the shortcut. The pane header is where people look for it, next to the close button. The name also clashes with the header's magnifier, which zooms the pane's text: two different "zooms" side by side.

## What Changes

- New: every pane header (all pane types) gets a maximize/restore button between the pane type picker and the close button. It is hidden while there is only one pane.
- **BREAKING (ids only)**: `pane.zoom` is renamed `pane.maximize` ("Maximize Pane", Panes › Maximize); the shortcut stays Ctrl+Shift+X. The command accepts an optional `pane` so the header button maximizes its own pane. Shortcuts are not user-customisable, so nothing saved refers to the old id.
- Internals follow: `Layout.zoomed` → `Layout.maximized` (read under the old name, so saved sessions keep their maximized pane), `toggle_zoom` → `toggle_maximize`.

## Capabilities

### Modified Capabilities
- `pane-arrangement`: "Zoom" becomes "Maximize", with the header button and the optional `pane` parameter.
- `diagnostics`: the shortcut example names `pane.maximize`.

## Impact

- `crates/layout`, `crates/engine` (`arrange_cmds.rs`, users of the field), `crates/ui` (`pane.rs` header, two painted icons), `apps/fm-app` (menu/shortcut tables). No new dependencies.
