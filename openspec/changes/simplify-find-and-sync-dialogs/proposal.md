## Why

Repeated action icons squeeze search results. In guided sync, a crowded progress strip competes with two short path fields.

## What Changes

- Replace per-result buttons with one selection toolbar, retaining row menus and double-click.
- Give guided sync a numbered step list, stacked paths and consistent navigation.
- Use existing native controls and themes. See [design and mockups](design.md).

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `file-search`: action placement and selection safety.
- `sync-ui`: guided setup presentation and navigation.

## Impact

Scope: `fm-ui`, affected snapshots and user documentation. Build on `show-in-files-target`; archive it first because both modify the same search requirement. No dependency on `streamline-workspace-and-details`.
