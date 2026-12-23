## Why

Moving a folder onto one with the same name merges the two. Undo then renamed the whole merged
folder back, so files that were in the destination before ended up at the source, and the undo
reported success. Only the pair "source folder → destination folder" was remembered.

A merged move in which a file was skipped recorded nothing at all, so Undo reversed the action
before it instead.

## What Changes

- A move into something that exists already remembers each file it moved and each folder it made.
- Undo returns exactly those files, puts back the folders they came from, and removes folders the
  move made once they are empty. Files that were there before stay, also those added later.
- A file that replaced another one goes back; the replaced one cannot be restored, and the undo
  says so for each such file.
- A partly skipped or partly failed merged move can be undone for the part that was moved.
- Files moved with Keep both go back under their old name, also between disks.

Unchanged: a move to a place that was free is still undone in one step, as a whole.

## Capabilities

### New Capabilities

(none)

### Modified Capabilities

- `trash-and-undo`: what undoing a merged move does.

## Impact

- `crates/ops`: `transfer.rs`, `aside.rs`, `ctx.rs`, `undo.rs`.
- `crates/engine`: `fileops.rs` (what an undo touches and reports).
