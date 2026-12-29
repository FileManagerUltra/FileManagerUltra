## Why

An unfinished copy shows in the listing as `.fmpart-19386-2`. Nothing tells which file it is, and with hidden files off it does not show at all.

## What Changes

- The unfinished copy of `video.mkv` is called `video.mkv.part`, on every backend.
- A file that already has that name is never used or overwritten; the copy takes `video.mkv.2.part` and so on.
- Synchronize Folders skips the partial files of copies running in the app, not every `*.part`.

## Capabilities

### Modified Capabilities

- `file-operations`: how a partial file is named.

## Impact

`fm-ops` (copy, move and write pipelines) and the `fm-sync` scan.
