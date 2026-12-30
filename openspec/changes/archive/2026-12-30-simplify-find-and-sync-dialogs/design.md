# Implementation brief: Find Files and Synchronize Folders

## Context

Work through [tasks.md](tasks.md) in order. The two images show layout, not literal dimensions, colours or data. Follow the delta specs for behaviour. Implement each dialog independently, not the surrounding workspace.

## Goals / Non-Goals

Keep filenames readable and the current sync step obvious. Use `crates/ui/src/dialog_style.rs`, existing widgets, semantic theme tokens and the user's text size. Prefer labelled controls, thin separators, visible keyboard focus and a stable footer. Use the same layout in light and dark. Do not build a dialog framework, change the global palette, add dependencies, change saved profiles or modify search/sync engines.

## Decisions

### 1. Find Files

![Search form, results and one action bar](mocks/find.png)

In `crates/ui/src/search.rs`, start with `show`. Preserve window identity, title controls, folder completion, Recent, keyboard shortcuts, live progress, Stop and error messages. Do not add a new picker just because the image shows a folder glyph.

1. Put Name and Look in on the first line. Put Containing, Include hidden, Recent and Search/Stop on the second. At narrow widths stack fields in reading order and wrap actions.
2. Put `status_line` left and Filter results right above the list. Reserve footer space before laying out the scroll area. Keep header and `result_row` geometry in sync; reclaim the old action slots in `Widths`/`columns` for Name. Keep row virtualization, sortable headings, accessible descriptions and selection highlight.
3. Move the three actions to one fixed footer. Reuse the draft's `selected` address, not a row index or displayed path. Resolve against current filtered results even when scrolled offscreen. Do not clone every entry each frame. A new search clears selection. A filtered-out selection cannot be acted on.
4. Reuse existing dispatch: `file.open {uri}` for files, `file.reveal {uri}` for folders and Show in Files, `file.copy_path {sources: [uri]}` for Copy Path. Keep the target glyph by Show in Files. Never fall back to the active Files pane's selection. Preserve row-specific context menus. Remove unused row button drawing and hit tests, not the menu handlers.

### 2. Synchronize Folders

![Guided setup with step list, stacked paths and navigation](mocks/sync.png)

In `crates/ui/src/sync.rs`, present Guided setup and Advanced as mode tabs, with Open saved at right. Reuse existing mode handlers, saved profile menu and enablement rules. Do not redesign Advanced or the comparison grid.

In `crates/ui/src/sync_wizard.rs`:

1. Replace the horizontal `steps_bar` with a left list. Show Folders, Goal, Deleting, Compare by, Leave out, Keep in sync and Review. Derive the highlight from the existing step; do not create a second state machine or allow skipping validation. Preserve existing navigation permissions.
2. Replace the boxed `header_band` with a heading and concise help. In `folders`, stack First folder (left) and Second folder (right), each with its existing Browse control. Place Swap folders between them. Keep path editing, validation, prefill, swap and picker behaviour. Explain when missing folders will be created.
3. Keep Back and Next at bottom right. Name the destination, e.g. “Next: Goal”. Preserve the final review actions and confirmations exactly. Show “Nothing changes until you click Start” during setup. Never start a sync from a navigation control.
4. If the rail and usable form cannot fit, replace the rail with “Step N of 7: Title”. Keep navigation reachable while the body scrolls. Check `body_min` and `fixed_body` for clipping at larger text sizes.

## Risks / Trade-offs

Footer actions cost a click compared with per-row icons. Double-click and the row menu retain direct access. Test with duplicate names in different folders. For sync, verify with temporary folders only; no test should require starting a real sync. If the checkout lacks `show-in-files-target`, report the missing prerequisite rather than reimplementing it.
