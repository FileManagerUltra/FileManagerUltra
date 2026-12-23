# Glossary

Names for the concepts in this codebase. Behaviour is specified in `openspec/specs/`.

- **Content slot**: what one Content pane shows, and the state that decides when it is
  rendered again. One per Content pane.
- **Shown source**: where the bytes a Content slot shows come from: *disk entries* (one or
  more files or a folder) or an *editor snapshot*. Copy, table re-reads and rendering all
  use the shown source.
- **Editor snapshot**: the text of an editor at one moment, unsaved changes included. A live
  preview is a Content slot whose shown source is an editor snapshot.
- **Pane setting**: a view setting of a Content slot that stays when another file is shown:
  zoom mode, magnification, thumbnails. A workspace restores them, except magnification, which
  starts at 100%.
- **File setting**: a view setting that holds for the shown file only: Pretty, Markdown source
  view, wrap. On another file Pretty and source view turn off, and wrap follows the preference
  again. A workspace restores file settings only when the pane opens on the same file. A file
  and its editor snapshot are the same file.
- **Set-aside file**: a file a copy, move or duplicate did not write because its destination
  exists. The job goes on with the rest and asks about its set-aside files at the end; a move
  keeps their originals until then.
- **Dialog**: a window that asks something or holds a form. While one is open it has the
  keyboard: no key reaches the panes. Find Files, Properties and Synchronize Folders are
  dialogs.
- **Panel**: a floating window that is open beside the work and leaves the keyboard to the
  panes, except while one of its own fields is being typed in. The Activity panel and the
  Equalizer are panels.
