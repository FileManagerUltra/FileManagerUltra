## Why

The Type column in the Files pane only says `Dir`, `File`, `Link` or `Other`, so for nearly every row it reads `File`. The app already knows better: Preferences › Content holds an ordered, user-editable list of file types with filename patterns. Showing those types makes the column, and sorting by it, useful.

## What Changes

- The Type column names a file's Content type in the singular (`Image`, `Log`, `Markdown`, `PDF`, …), using the patterns and priority order from Preferences › Content.
- A file that matches no type shows its extension in capitals (`RS`, `ZIP`, `DOCX`), or `File` without a usable one.
- Folders stay `Dir`, links `Link`, other entries `Other`; later parts of a split archive keep saying which part they are.
- **Behaviour:** sorting by Type groups files by that type, then by name. It used to separate only folders, files and links.
- Changing the patterns or their order in Preferences updates the column and the order at once.

Out of scope: file icons (they keep their own fixed extension list), a preference to turn this off, new content types, the type text in Properties, and recognising files by their content.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `listing-columns`: what the Type column shows and how it sorts.

## Impact

- `fm-engine`: type text from the content rules (`content_types.rs`), compiled rules kept on the session, Type sort in `Session::view_index` and in the Content pane's multi-file order (`content_multi.rs`).
- `fm-ui`: Regular and Details cells, fitted widths (`listing.rs`, `listing_details.rs`); snapshots with a Type column change.
- `fm-layout`: no change; its `SortKey::Type` stays the fallback.
- No new command, preference, dependency or file format change. No I/O: only names are looked at.
- `CHANGELOG.md`, `docs/architecture.md`.
