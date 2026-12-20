## Why

The Files pane has one layout: a name column plus Size, Modified and Type. In a folder with hundreds of short names (camera dumps like `P1140379.JPG`) most of the pane is empty, and when you need more than four facts about your files (permissions, owner, when a photo was taken, which camera) you have to open Properties one file at a time. Classic dual-pane managers (Total Commander's Brief and Full views with custom columns) solve both with switchable view modes.

## What Changes

- Every Files pane gets a **view mode**, saved per pane with the workspace (also in saved workspaces). New panes start in a **default view mode** set under Preferences › Files (Regular out of the box):
  - **List**: only names, flowing in columns top to bottom, then left to right, with horizontal scrolling. Fits many times more entries on screen.
  - **Regular**: the current layout, unchanged.
  - **Details**: Regular plus extra columns. By default Permissions, Owner and Group; the user can add or remove columns from a header menu offering as many file properties as possible: times, attributes, link target, image dimensions, EXIF (date taken, camera, lens, exposure, ISO, focal length, GPS…), audio tags (title, artist, album, duration, bitrate…) and PDF info (pages, title, author).
- The listing header is in every mode. In List view it holds a **sort dropdown button** (sort key, direction, folders first) instead of column headers. Every mode has a **toggle button** in the header that cycles List → Regular → Details, its icon showing the current mode.
- New commands for each mode, a cycle, the Details column set and widths, and the default-view preference; a **View › View mode flyout** with the three modes as radio items plus Next view mode; shortcuts Ctrl+F1 / Ctrl+F2 / Ctrl+F3.
- Keyboard, selection, drag and drop, type-to-find, the filter, git marks and the `.`/`..` rows work in every mode. In List view, Left/Right jump a column and Page keys move a screenful of columns.
- Listing entries carry more of what the backends already know cheaply (created, accessed, owner, group, Windows attribute flags). Properties that cost extra work (content-derived metadata, Windows owner) are filled lazily for visible rows only, off the UI thread, and cached.
- A new pure-Rust EXIF dependency (`kamadak-exif`, BSD-2-Clause, already an allowed licence).

## Capabilities

### New Capabilities
- `listing-view-modes`: the three modes, switching (commands, View menu flyout, shortcuts, header toggle), per-pane persistence, the default-view preference, the List view layout and navigation, and the sort dropdown.
- `listing-columns`: the Details column catalogue, the column chooser and widths, which backend supplies which property, lazy property filling and caching, and sorting by any column.

### Modified Capabilities
- `file-listing`: the columns requirement now depends on the mode; keyboard and page-key navigation gain the List view's column-wise movement.
- `app-shell`: Preferences › Files gains the Default view choice row.
- `security`: file property extraction (EXIF, audio tags, PDF info) is untrusted input: bounded reads, parse caps, time budget, sanitized strings.

## Impact

- `fm-vfs`: `Entry` gains optional `created`, `accessed`, `uid`, `gid`, `owner`, `group`, `attributes` fields (all `None` = unknown, serde-defaulted).
- Backends: `fm-fs-local` (Unix ids and names from the metadata it already reads; Windows times and attribute flags), `fm-fs-sftp` (uid/gid, names from `longname`), `fm-fs-smb` (times and attribute flags it already receives).
- `fm-content`: EXIF and image-dimension readers; `fm-media`: audio tag/duration probe; `fm-pdf`: page count and info dictionary.
- `fm-layout`: `ListingView`, Details column set and widths, horizontal scroll in `PaneState`/`ListingState` (state files from before load in the preferred default view).
- `fm-engine`: `view_mode_cmds.rs`, a bounded property pool and cache (like thumbnails), sorting by extended keys.
- `fm-ui`: `listing.rs` split into a shared row/cell layer and per-mode layouts; column chooser; sort dropdown; header toggle button; snapshots in dark and light for all three modes.
- `fm-engine` prefs: `default_view` field and `prefs.listing.view`; `fm-ui` Preferences › Files choice row.
- `fm-app`: View › View mode flyout and the shortcuts.
- `Cargo.toml`/`deny.toml`: `kamadak-exif` (licence already allowed).
