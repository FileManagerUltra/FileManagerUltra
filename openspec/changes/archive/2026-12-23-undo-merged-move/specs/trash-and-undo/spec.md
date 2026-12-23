## ADDED Requirements

### Requirement: Undoing a merged move returns only what was moved
When a move wrote into a folder or over a file that existed already, `edit.undo` SHALL return only the items that move took from the source, to their original folders and names, on the same or another device. Items that were in the destination before, or were added since, SHALL stay there. Folders the move made SHALL be removed only when empty. When a moved file had replaced another, the undo SHALL say that the replaced file cannot be brought back. If a moved file is gone from the destination, or its place at the source is taken, the undo SHALL fail and change nothing.

#### Scenario: Files that were there stay
- **WHEN** `/src/photos` with `moved.jpg` is moved onto `/dst/photos` with `there-before.jpg`, and the user undoes it
- **THEN** `/src/photos` holds only `moved.jpg` and `/dst/photos` holds only `there-before.jpg`

#### Scenario: A skipped file
- **WHEN** a merged move skipped one of two files and the user undoes it
- **THEN** the moved file goes back beside the skipped one, and the existing file is unchanged

#### Scenario: A replaced file
- **WHEN** a merged move overwrote a file and the user undoes it
- **THEN** the moved file goes back and the undo lists that the file it replaced cannot be brought back

#### Scenario: The source place is taken
- **WHEN** a new file has the name of a moved one at the source and the user undoes the move
- **THEN** the undo fails with an error and nothing changes
