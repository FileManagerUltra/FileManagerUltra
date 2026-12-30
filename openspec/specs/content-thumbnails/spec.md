# content-thumbnails Specification

## Purpose
TBD - created by archiving change thumbnails-and-open. Update Purpose after archive.
## Requirements
### Requirement: Folders get a thumbnail grid
Files SHALL host the only thumbnail grid. Content SHALL inspect the selected file or summarize the folder. Local images SHALL use downscaled previews, videos poster frames, and PDFs their first page in original colours within existing limits. Unrenderable, encrypted or unsupported entries SHALL use name tiles without password prompts. The size slider and minus/plus SHALL select 160, 256 and 512 pixel edges. Each tile SHALL expose its full name and relative path on hover and to assistive technology.

#### Scenario: A folder of images
- **WHEN** a Files pane enters Thumbnails and selects an image
- **THEN** the linked Content pane previews that image rather than opening a second grid

#### Scenario: Size presets
- **WHEN** the legacy size command is invoked without a size on a Files grid
- **THEN** it cycles small, medium, large, small and requests visible tiles at the new size

#### Scenario: A folder of PDFs
- **WHEN** readable and encrypted PDFs are visible
- **THEN** readable first pages appear and locked PDFs remain name tiles without prompting

### Requirement: Only the visible window is requested
The grid SHALL tell the engine which entry window is on screen (`content.thumbs.visible {first, count}`) and the engine SHALL queue those entries plus at most one extra screenful after and before them, newest window superseding older requests for that pane. Request parameters are bounded (count ≤ 10 000).

#### Scenario: Scrolling a large folder
- **WHEN** the user scrolls from the first to the fortieth screen of a 10 000-image folder
- **THEN** thumbnails for entries that are no longer visible are not queued and stale requests for that pane are cancelled, so the UI never waits on off-screen decoding

### Requirement: Thumbnail work is off the UI thread
Thumbnails SHALL be produced by a dedicated small worker pool (never the file-job lanes and never the UI thread), with decode failures, panics and unsupported formats contained as a name tile. A newer request for the same pane supersedes an older one; a hidden or closed pane's work is cancelled.

#### Scenario: Fast scroll
- **WHEN** the user drags the grid scrollbar across a folder of 2 000 images
- **THEN** frames keep painting and only the tiles that come to rest are decoded (intermediate windows are cancelled or skipped)

### Requirement: Cache is bounded and regenerable
Thumbnails SHALL be cached in memory in a byte-capped LRU (128 MiB by default, configurable from 32 to 2048 MiB) and on disk as PNG files in the platform cache directory (`<cache>/thumbs`), trimmed to 256 MiB on first use, keyed by uri + mtime + size + edge and versioned so a format change invalidates old files. `content.thumbs.clear_cache` SHALL drop both memory and disk copies and re-request the visible window. A stale mtime/size SHALL miss the cache rather than show an outdated thumbnail.

#### Scenario: Cache size cap
- **WHEN** the disk cache exceeds 256 MiB
- **THEN** it is trimmed to the cap on next use and the newest files are kept

#### Scenario: Edited file
- **WHEN** a cached image is modified on disk and previewed again
- **THEN** the thumbnail is regenerated (the cache key includes mtime and size)

#### Scenario: Memory cache default
- **WHEN** the preferences do not set `thumb_memory_mib`
- **THEN** decoded thumbnails use at most 128 MiB of memory, the least recently drawn going first

### Requirement: Thumbnails are local-only
Only local `file://` entries SHALL be decoded. Phone (`mtp://`) photos and videos SHALL show the small preview the phone itself supplies, HEIC included, and a name tile when it has none; the file SHALL NOT be read for it. Other remote Files panes in Thumbnails mode SHALL display name tiles. Every remote pane SHALL explain which of previews and recursive gallery controls are unavailable. No remote body reads or recursive walks SHALL be triggered by entering this mode. Content folder summaries SHALL remain available. Keep existing rendering limits and worker isolation.

#### Scenario: Remote folder
- **WHEN** a saved gallery opens an SFTP or SMB location
- **THEN** the listing remains usable without downloading files or recursively enumerating the share

#### Scenario: Photos on a phone
- **WHEN** a Files pane shows a phone folder with photos in Thumbnails
- **THEN** photos with a preview on the phone show it, the others show name tiles, no photo is downloaded and Include subfolders stays unavailable

### Requirement: The grid is keyboard-navigable
When the grid has keyboard focus, arrows move one tile / one row, PageUp/PageDown move a screenful, Home/End jump to the first/last tile; the focused tile is painted with the selection token and scrolling is minimal (only when the cursor leaves the viewport). Each command SHALL exist in the registry with bad-param tests.

#### Scenario: Arrow through the grid
- **WHEN** the grid holds focus and the user presses Right then Down
- **THEN** the focus ring moves to the next and then the next-row tile and the source Files pane's keyboard handling does not steal the keys

#### Scenario: Bad window params
- **WHEN** `content.thumbs.visible` receives negative numbers or a count above 10 000
- **THEN** it returns `Err(InvalidParams)` and requests nothing

### Requirement: Thumbnail commands
`view.mode.thumbnails` SHALL select the Files grid. The existing `content.thumbs.toggle`, `content.thumbs.size` and `content.thumbs.visible` SHALL route to an explicit or focused Files pane, never silently modify another pane and reject unsupported targets. Toggle SHALL return to the previous non-gallery mode or Regular. Preserve `content.thumbs.clear_cache` and existing cache limits. Register size, sort, grouping, recursion, group collapse and Stop with documented parameters, enablement and keyboard access. Recursion SHALL be bindable.

#### Scenario: No Content pane
- **WHEN** a Files pane invokes the legacy thumbnail toggle
- **THEN** it switches in place without creating a Content pane

### Requirement: The grid selects and acts like the Files pane
The grid SHALL use full entry URIs for focus, anchor, selection, drag payloads and commands. Click selects, Ctrl/Cmd-click toggles, Shift extends, right-click preserves an existing selection or selects the clicked item, Enter/double-click opens, Ctrl+A selects visible-scope results. Arrows, Home/End and paging SHALL select the cursor item, Shift extending. Copy, move, rename, trash, delete, Properties and drag-and-drop SHALL use the same Files command paths, confirmations and destination rules as other views. New items SHALL be created in the current root. A hidden selection SHALL NOT silently enter an operation.

#### Scenario: Delete from the grid
- **WHEN** two subfolders each contain `a.jpg` but only one is selected and Delete or F8 is pressed
- **THEN** the normal confirmation targets only the selected URI

#### Scenario: Multi-folder drag
- **WHEN** selected tiles from different subfolders are dragged into another pane
- **THEN** all selected URIs reach the existing conflict workflow exactly once

### Requirement: A folder preview follows changes inside it
After a job or refresh affecting the grid root or a scanned descendant, Files SHALL refresh in place, retaining surviving selection, cursor and scroll anchor. Stale results SHALL NOT overwrite a newer location or scan.

#### Scenario: Create inside a previewed folder
- **WHEN** a folder is created inside the gallery root
- **THEN** it appears without displacing the cursor from a surviving entry

### Requirement: Recursive gallery controls and scope
Files SHALL keep a labelled Include subfolders toggle at the right end of the listing header, visible without opening a menu even in narrow panes. Wrap controls instead of hiding it. Persist recursion, size, sorting and grouping per pane and workspace. Preserve existing sort and group options and offer Name, Size, Modified and Date taken sorting, with missing dates last and relative path as tie-breaker. Group None SHALL merge results; Folder SHALL use collapsible relative paths with counts. Changing grouping or sorting SHALL NOT walk the tree again or change sidebar expansion. The grid SHALL respect hidden and quick-filter rules. Collapsing a group SHALL keep its contents in the scan and exclude hidden items from operations.

#### Scenario: Independent recursion
- **WHEN** a user enables recursion in the left of two Files panes, then collapses France in the sidebar
- **THEN** only the left gallery includes descendants and France photos remain available

#### Scenario: Toggle grouping
- **WHEN** a selected Provence photo switches from flat to folder grouping
- **THEN** its group is open, its selection and preview remain and the root does not change

### Requirement: Progressive cancellable gallery scan
Discovery SHALL be bounded and off the UI thread, avoid following directory symlinks, reuse existing traversal limits and publish incremental batches with counts, progress and Stop. Show partial, stopped, skipped or failed status rather than claiming completion. Stop SHALL retain discovered results; Refresh SHALL restart. Closing, navigating or changing scope SHALL invalidate previous work. Decode only visible tiles plus the existing bounded look-ahead.

#### Scenario: Cancel and navigate
- **WHEN** scanning a large tree is stopped and the user moves to another folder
- **THEN** the UI stays responsive and no late tiles from the first tree appear

