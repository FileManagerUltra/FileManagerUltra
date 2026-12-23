## Why

What a Content pane shows is decided by a dozen public fields of `ContentSlot` that many engine modules set by hand, and files on disk and an editor's unsaved text take two separate render paths. Code that needs the shown bytes guesses where they come from. Reading the code suggests several bugs with that one cause: copying from a live preview copies the saved file, a CSV live preview re-reads the disk when its delimiter changes, a pinned live preview can keep discarded text, and a restored workspace loses Pretty and Wrap "off".

## What Changes

- A Content slot always knows its **shown source**: disk entries, or a snapshot of an editor's unsaved text. Rendering, copying and table re-reads all use it.
- **Behaviour:** copying all text from a live preview copies the text on screen, unsaved changes included, instead of the saved file.
- View settings split into two groups with one rule each:
  - **Pane settings** (zoom mode, magnification, thumbnails) stay when another file is shown. A workspace restores zoom mode and thumbnails; magnification is not stored, as today.
  - **File settings** (Pretty, Markdown source view, Wrap) hold for the shown file. On another file Pretty and source view turn off.
- **BREAKING (behaviour):** Wrap set by hand no longer carries over to the next file; it returns to the Wrap preference.
- A workspace restores file settings only when the pane opens on the same file, including Wrap "off". They no longer mark a workspace as unsaved, since they change by selecting another file.
- Internally the slot decides when to render, without I/O, in one module with private fields; the session runs the jobs.

Out of scope: the inner state of log tailing, video, audio and PDF views; the Find session; the choice of which pane a Content pane follows.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `content-pane`: one shown source for rendering, copy and tables; pane and file settings; Wrap holds for one file; a live preview drops discarded text.
- `workspaces`: file settings do not count as unsaved changes.

## Impact

- `fm-engine`: `content_cmds.rs`, `editor_live.rs`, `content_text_copy.rs`, `content_text_cmds.rs`, `content_find_far.rs`, `content_prefs_cmds.rs`, `archive_cmds.rs`, `pdf_view_cmds.rs`, `workspace.rs`, and the tests that build slots by hand.
- `fm-ui`: reads the slot through accessors; no visual change intended.
- Workspace files gain optional fields. Older files still open; a Pretty or Wrap saved without its file is ignored.
- No new command, dependency or crate.
- `GLOSSARY.md` (new), `docs/architecture.md`, `CHANGELOG.md`.
