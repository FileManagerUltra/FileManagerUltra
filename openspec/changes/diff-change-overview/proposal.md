## Why

A long diff (a lock file with hundreds of changes) shows only a screenful at a time. Nothing
says where the other changes are, how they are spread over the file or how far the current
view is from them, so finding your way means stepping through Next Change one by one.

## What Changes

- A text diff with changes SHALL show a narrow **change overview** strip at the right, beside
  the scroll bar, standing for the whole file: a mark for every change block where it sits in
  the file, coloured as added, removed or changed with the Git status colours, the current
  change outlined in the accent colour, and the visible part shaded.
- While Find is open, each match adds a thin tick on the strip, the current one in the accent
  colour.
- A click or drag on the strip SHALL scroll the diff so that spot is centred.
- Scrolling by hand past the current change makes the change in view current (outline,
  "Change N of M", and where Next/Previous go on from), without moving the view; a new
  command `content.diff.current` sets it.
- It follows the layout: side by side and unified, wrapped or not. Identical files, binary files
  and picture comparisons show no strip.
- Screen readers get the strip's name and the number of changes; Next/Previous Change stay the
  keyboard way to step through them.

## Capabilities

### New Capabilities

(none)

### Modified Capabilities

- `git-diff`: adds the change overview strip.

## Impact

- `crates/ui`: new `diff_overview.rs` (marks, strip drawing, click to scroll); `diff.rs` keeps
  the strip's room and takes its scroll requests. Engine: new command `content.diff.current` (set the current change, no jump).
- Diff snapshots change (the strip and the narrower body).
