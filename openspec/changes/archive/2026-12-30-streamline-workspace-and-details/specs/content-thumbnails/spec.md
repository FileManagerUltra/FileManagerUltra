## MODIFIED Requirements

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

### Requirement: Thumbnails are local-only
Only local `file://` entries SHALL be decoded. Phone (`mtp://`) photos and videos SHALL show the small preview the phone itself supplies, HEIC included, and a name tile when it has none; the file SHALL NOT be read for it. Other remote Files panes in Thumbnails mode SHALL display name tiles. Every remote pane SHALL explain which of previews and recursive gallery controls are unavailable. No remote body reads or recursive walks SHALL be triggered by entering this mode. Content folder summaries SHALL remain available. Keep existing rendering limits and worker isolation.

#### Scenario: Remote folder
- **WHEN** a saved gallery opens an SFTP or SMB location
- **THEN** the listing remains usable without downloading files or recursively enumerating the share

#### Scenario: Photos on a phone
- **WHEN** a Files pane shows a phone folder with photos in Thumbnails
- **THEN** photos with a preview on the phone show it, the others show name tiles, no photo is downloaded and Include subfolders stays unavailable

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

## ADDED Requirements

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
