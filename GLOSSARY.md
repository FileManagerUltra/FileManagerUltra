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
