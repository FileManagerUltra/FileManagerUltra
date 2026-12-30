# Workspace, browsing and inspection redesign

## Context

Start with [tasks.md](tasks.md). Implement one phase at a time. Each phase ends with a working application and its own checks. The `specs/` deltas define behaviour. Mockups illustrate hierarchy and spacing, not exact labels, counts, icons or fixed split ratios. In particular, never omit the Files target because a screenshot lacks it.

Keep the folder tree in each Files pane's sidebar, not in the Name column. Switching between List, Regular, Details and Thumbnails changes only the listing and its controls. Preserve the sidebar's width, visibility, expanded folders and scroll position.

### Browsing with a preview

![Flat numbered tabs above a file browser and View.php preview](mocks/workspace.png)

Look at the strip above the panes: the underline identifies the active workspace without making every tab look like a button. Places and Bookmarks remain separate from workspace switching.

### Comparing file properties

![Details listing with View.php selected and the searchable Columns panel open](mocks/details.png)

Follow the selected row from its name to its owner. The row highlight spans the table but stops before the chooser. Closing Columns gives that width back to the listing.

### Folder Properties

![General and Storage tabs of the same folder Properties dialog](mocks/folder-properties.png)

These are two states of one dialog. Open **General** with `Alt+Enter`, keep the dialog size stable across tabs and keep inspecting the original selection even when the Files selection changes.

- **General:** Show the folder name, copyable location, type, modification time, total size, file and folder counts, and volume usage. Below Volume, keep the existing read-only **Access** section. Show what the current user can do in plain language: see what is inside, add or change items, delete the folder, and change its permissions. Use the existing file-specific labels for files.
- **Storage:** Offer Include subfolders and Refresh. Show sortable subfolders with proportional size bars, percentages and file counts. Keep File statistics and File types collapsed initially.
- **Permissions:** Reserve this tab for extended permissions and editing. Where supported, show symbolic and octal modes, the owner/group/others permission matrix, special bits, owner and group selectors, recursive application, and Apply/Revert controls.

Reuse the Content pane's folder summary when the folder and scan scope match, rather than scanning twice. Keep the Files footer limited to basic counts, selection size and free space.

### Recursive thumbnails in Files

Both galleries keep **Pictures > Holiday** selected in the Files sidebar. Changing how photos are grouped leaves the tree untouched. Keep **Include subfolders** visible beside the view selector, even when the toolbar wraps. It applies to this Files pane independently of tree expansion. Content previews the selected file rather than hosting the gallery.

![Flat gallery with Include subfolders checked, scan progress and Stop](mocks/thumbnails-flat.png)

**Group: None** combines photos across folders. Show results as they arrive, with a running count and Stop. Show the selected file's relative folder in Preview so identical names are distinguishable.

![Folder groups with Provence expanded, Paris collapsed and a linked preview](mocks/thumbnails-grouped.png)

**Group: Folder** shows collapsible relative paths and item counts. Changing grouping keeps the same selection and scan scope. Collapsing a group hides its photos without excluding that folder from the scan.

### Files pane headers

![Two Files panes with separate paths, trees, lists and status lines](mocks/dual-files.png)

Give every Files pane a target, also when narrow or using Minimal headers. Like the view button, maximize and zoom it shows in the active pane, on header hover and on keyboard focus (user decision after trying it, 2026-12-30). Reserve its space before fitting the path, and never move it into overflow. The target reveals the current folder in that pane's own tree, not the last focused tree.

`Back  Forward  Up  |  Pictures / Screenshots  |  ⌖  Search  Details ▾  …`

### Six-pane workspace

Compare the active Files pane with the selections in Git and Media. These examples explore how to distinguish keyboard focus from selections in other panes.

![Dark workspace with Files, Preview, Git, two terminals and Media](mocks/six-pane-dark.png)

![Light theme with the same six panes](mocks/six-pane-light.png)

![Six panes with recursive thumbnails and linked preview](mocks/six-pane-gallery.png)

![Six panes with the Details chooser in Files](mocks/six-pane-details.png)

Use these as density tests. Keep Files full-height, Preview over Git, two independent terminals stacked and Media full-height **in this fixture only**. The AI session is a terminal, not a new pane type. Switching Files views must not change split ratios, terminal sessions, playlist position, Git selection or unrelated pins.

Keep persistent state visible. Reveal secondary actions on header hover or keyboard focus without moving hit targets. For Content and Git keep the pin first in the toolbar; the following sketches show information priority, not physical pin placement.

```text
Inactive   Preview   screenshot.jpg    Pinned   44%   ...
Focused    Preview   screenshot.jpg    Pinned   Show in Files   44%   Maximize   ...
```

### Accent colours

Compare the active tab underline, selected row and checked columns against neutral surfaces. The swatches illustrate user preferences, not fixed theme values.

![Dark Details view in blue, teal, violet, orange, rose and amber](mocks/accents-dark.png)

![Light Details view with the same six accents](mocks/accents-light.png)

## Goals / Non-Goals

**Goals:** Keep frequent actions local, preserve independent browsing contexts and let the user inspect a selection without losing their place.

**Non-goals:** No vertical workspace rail, fixed pane arrangement, inline folder tree, third expandable summary in Files, global selected-pane toolbar or redesign of file-operation semantics.

## Decisions

1. **Keep one tab strip.** Reserve space for creation and overflow, then fit a contiguous run containing the active tab. Use actual workspace order for digits, not visible position. Reserve the close target before hover so labels never jump. Preserve dirty indicators, keyboard switching and drag insertion feedback.
2. **Use alignment instead of a body grid.** Retain header resize handles, pinned Name, sorting and synchronized horizontal scrolling. Use semantic theme tokens in both themes. Distinguish focus from selection. Preserve the current virtualized row geometry, including navigation rows.
3. **Open one chooser in the invoking pane.** The Columns button and header context action open the same control. Focus search; match catalogue labels without reading files. For example, search for “date taken”, toggle it, then search for “camera” without closing. Clearing search restores grouped browsing. Escape closes without undoing applied changes.
4. **Keep state local.** Use registered commands for opening controls and existing `workspace.switch` and `view.details.columns` for changes. Keep search, focus and open state transient, keyed to the originating workspace and pane. Dismiss on workspace or view change or pane removal.

### Implementation map

| Phase | Starting points | Boundary |
| --- | --- | --- |
| 1 | `crates/ui/src/theme.rs`, `dialog_style.rs`, `preferences.rs` | Extend existing tokens; no literal widget colours. |
| 2 | `workspaces.rs`, `pane.rs`, `locationbar.rs`, `places.rs`, engine `reveal_cmds.rs` | Bind actions to pane IDs, not a stale focus snapshot. |
| 3 | `listing.rs`, `listing_details.rs` | Keep measurement, hit tests, virtual rows and pinned Name in one geometry calculation. |
| 4 | `content.rs` (`thumb_grid`, `thumb_toolbar`), `fm-content` arrangement, `fm-layout` pane state, engine thumbnail commands | Move the grid host, not the decoder. Do not keep a hidden Content pane as a proxy. |
| 5 | `content.rs`, `properties.rs`, `properties_access.rs`, `properties_panel.rs` | Share read-only data, not a mutable selection or permission draft. |
| 6 | `listing_details.rs`, layout preferences, application shell and jobs UI | Restore independent choices; the dock has its own Git and Terminal, also beside ones in panes. |

UI filenames above are relative to `crates/ui/src`. Route every new action through a typed, validated engine command, register it in `commands.rs`, document menu location and enablement and wire shortcuts through `fm-app`. Reuse existing IDs where semantics match. Invalid IDs, malformed payloads and unsupported contexts must leave state intact. Keep egui in UI and filesystem access off the UI thread.

### Persistence and transition rules

| Owner | Persist | Never persist as layout |
| --- | --- | --- |
| Preferences | Theme, accent, global density, default Files mode | Temporary preview of an appearance choice |
| Workspace | Splits, dock configuration, existing saved tab setup | Running processes, task progress, transient popups |
| Files pane | Mode, sidebar width/visibility, columns in order with widths, density override, thumbnail edge/sort/group/recursive flag | Decoded tiles, scan results, selection, pending requests |
| Inspector | Existing pin/zoom settings | Properties target, unsaved permission edits, summary worker handles |

Apply existing saved versus auto-save rules to navigation. Normalize old state before comparing it with the saved baseline. Migrate both startup and named layouts on read; write only through the normal save path. Never rewrite the only copy during parsing. Restore scroll by entry identity plus viewport offset, not a row number that changes after sorting.

### Gallery handoff

Build the Files grid against the existing directory snapshot before removing Content controls. Keep a separate recursive result set tagged with workspace, pane, root, hidden policy and generation. A changed root, scope, refresh or cancellation invalidates older batches. Only `Session::poll()` applies current results. Decode visible tiles, not all discovered files. If focus leaves the viewport, keep keyboard and selection state independent of recycled rows.

For an old Content gallery, resolve its saved displayed folder before replacing the pane, otherwise use its saved linked Files folder, then the normal safe startup folder with a notice if neither resolves. Preserve the split leaf and ID. Clear only the obsolete gallery-follow link. Never convert a normal preview merely because it has remembered thumbnail settings. Test restore twice.

### Inspection and summary data

Key shared summary work by backend/location, recursive scope, hidden policy and counting semantics. Do not reuse a non-recursive count for a recursive request or silently equate different symlink/mount policies. Share matching in-flight work; releasing one consumer must not cancel another's request. Keep existing bounded cache and freshness rules. Display progress, partial results, skipped folders and retryable failures explicitly. General's volume percentage is used capacity; Storage's bars divide each subtree's bytes by the scanned total, not device capacity. Unknown totals and zero bytes need no percentage.

### Dialog integration

Use the [Find Files and Synchronize Folders brief](../simplify-find-and-sync-dialogs/design.md) for the [search footer](../simplify-find-and-sync-dialogs/mocks/find.png) and [guided steps](../simplify-find-and-sync-dialogs/mocks/sync.png). Review shared colours, spacing, focus and narrow windows against both. That change owns their actions, steps and acceptance tests.

## Risks / Trade-offs

- **Narrow splits:** If docking would leave less than the minimum automatic Name width (160 logical pixels), overlay the chooser within the pane. Never resize siblings or overwrite stored widths.
- **Hidden controls:** Reveal the close button of a workspace tab on keyboard focus as well as hover; a pane's close button is always visible. Give overflow, search and checkboxes accessible names and expose selected/checked state.
- **Accidental metadata work:** Filtering the chooser must not enable columns. Only accepted column changes feed the existing bounded visible-row loader.
