## Decisions

**1. Record what moved, not where the folder went.** `OpReport::merged` lists files (from, to,
whether one was replaced) whose original is gone, and folders (from, to, whether the move made
it). A file is listed only after its original was removed, so a cancelled or failed move lists
exactly what an undo has to return. Both passes of a move add to the same list.

*Alternative: refuse to undo a merged move.* Safe, but takes away an undo that can be done right.

**2. One record.** A move of several items can be part merged, part whole. `UndoRecord::Moved`
holds both, so it stays one undo step.

**3. Check first, then act.** As for every record: if a moved file is gone from the destination,
or something is in the way at the source, the undo fails and changes nothing. After that, a file
that cannot go back is listed as failed and the others go on.

**4. Between disks** a file goes back by copy, verify, remove, like the move itself; never by
overwriting. Its attributes follow the same preference as a move.

**5. Folders.** Missing source folders are made first, parents first. Afterwards the folders the
move made are removed deepest first, only when empty.

**6. Bounded.** The undo stack holds at most 200,000 merged files over all records; the oldest
records go first. The newest record always stays.

## Risks / Trade-offs

- [Something new stands at the source] → nothing is overwritten; the undo refuses.
- [Large merges use memory] → the bound above.
