## Why

Repeated controls compete with filenames in dense workspaces. Browsing thumbnails currently requires a Content pane, and inspecting storage and permissions competes with previewing the selection. Separate browsing in Files from inspection in Content and Properties without losing independent pane layouts.

## What Changes

One change, delivered in [six phases](tasks.md). Read the [design and visual references](design.md) alongside each delta.

1. Neutral light/dark surfaces, accessible accents, focus and selection.
2. Numbered workspace tabs, independent sidebars, paths and pane controls.
3. Readable Details rows and a searchable multi-toggle column chooser.
4. **BREAKING**: move directory galleries from Content to Files, including recursive browsing. Convert old gallery panes in place. Keep old commands as compatibility routes.
5. Shared summaries, Preview/Information and fixed-selection tabbed Properties.
6. Column presets and ordering, per-pane density and a collapsible tool dock.

The [Find Files and Synchronize Folders change](../simplify-find-and-sync-dialogs/design.md) owns those two dialogs. Integrate their visual conventions; do not implement their changes twice.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `theming`: colours, typography and interaction states.
- `workspaces`: tab interactions, overflow, migration and tool dock.
- `panes`: independent sidebars, contextual controls and persistent Files targets.
- `navigation`: breadcrumbs and distinct folder versus item reveal.
- `listing-columns`: Details styling and multi-step column selection.
- `listing-view-modes`: fourth mode, defaults, cycle, density and view transitions.
- `content-thumbnails`: grid ownership, recursive scope, selection, work scheduling and compatibility.
- `content-pane`: inspection, metadata and folder summaries.
- `file-op-commands`: General, Storage, type-specific information and Permissions.

## Impact

Touches layout persistence, session and command routing, thumbnail and summary workers, native widgets, application menus, accessibility, documentation and snapshots. Extend state compatibly. No new UI runtime, remote thumbnail downloads or replacement file-operation pipeline. The target command is already in the base specs.
