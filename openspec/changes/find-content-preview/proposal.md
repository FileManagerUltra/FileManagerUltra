## Why

A search for text inside files only says which files match. To see where, each file has to be opened. The user asked for a file view below the results, as in PhpStorm's Find in Files.

## What Changes

- In a search with text in Containing, a preview below the list shows the selected file, coloured as code, scrolled to its first match, with every match marked.
- Previous and Next step through the matches in that file.
- The result list keeps one row per file and gets a Matches column with the number of matches.
- The border between list and preview can be dragged, and the preview can be hidden.
- A search by name alone stays as it is, without the preview and the extra column.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `file-search`: number of matches per file, the preview and their limits.

## Impact

`fm-engine` (count matches; a preview of its own), `fm-ui` (Find Files). No new dependencies. Build on `simplify-find-and-sync-dialogs`, which changes the same window; archive that first.
