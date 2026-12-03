## Why

Paths are often copied from elsewhere (a terminal, an error message, chat, "Copy as
path" in another file manager) and they usually point at a *file*. Pasted into the
location bar, such a path currently tries to open the file as a folder and fails. Users
expect to land in the file's folder with the file selected, as `file.reveal` already
does from Find Files.

## What Changes

- Committing a typed or pasted path that names a **file** (not a folder) SHALL open its
  containing folder in the pane and select and scroll to that file, instead of
  reporting "not a directory". Folders behave exactly as before.
- Pasted text is **cleaned up** before resolving: surrounding whitespace and line
  breaks, one pair of surrounding quotes (`"C:\a b\c.txt"`, as "Copy as path" produces)
  and a `file://` prefix are removed. Only the first line is used if several are pasted.
- No blocking I/O: the pane navigates to the typed location as today; when its read
  fails with "not a directory", the engine moves the pane to the parent folder and
  selects the file. A path that really does not exist still shows the usual error.
- Works for every backend that reports "not a directory" (local, SMB, archives,
  SFTP when the server says so). The location bar's edit field gets its usual
  completions; nothing about its look changes.
- Out of scope: pasting while the bar is not being edited (Ctrl+V keeps pasting files),
  multiple paths, line/column suffixes (`file.rs:42`).

## Capabilities

### New Capabilities

### Modified Capabilities
- `path-display`: typed and pasted text is normalised, and a path naming a file leads to its folder with the file selected

## Impact

- `fm-engine`: `goto_cmds.rs` (normalise text, remember a pending file-goto for the pane), `session.rs` read-failure handling. No UI, layout, dependency or layering change.
