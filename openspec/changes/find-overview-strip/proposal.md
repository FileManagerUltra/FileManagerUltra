## Why

The diff's change overview strip shows at a glance where the changes and Find matches are in the
whole file and lets you click there. The other places with Find (the Content preview and the
editor) only show the match you are on and a count, so a long file gives no sense of where the
other matches are.

## What Changes

- One shared **overview strip** widget (moved out of the diff): a narrow strip beside the scroll
  bar standing for the whole scrollable content, with coloured marks, ticks, the visible part
  shaded, click or drag to scroll there, an AccessKit name and a tooltip. The diff keeps its
  current look and behaviour on top of it.
- **Content preview** (text, code, structured data, Markdown, sources): while Find is open
  with matches, the strip shows a tick per match (one per pixel row), the current match in the
  accent colour, placed where each match is drawn; in long unwrapped text only the rows in
  sight are drawn, so the others are placed by the row pitch. PDF Find follows later (its
  highlights take another path). The log view's search filters records, so it has no strip. With Find closed the strip
  is hidden, so previews look as they do now.
- **Editor**: the same strip while Find is open, from the editor's own matches, updated as the
  text is edited; later it can also carry unsaved-change and diagnostic marks.
- The strip's name says what it shows ("Find overview: 42 matches").

## Capabilities

### New Capabilities

(none)

### Modified Capabilities

- `content-pane`: Find matches on an overview strip.
- `text-editor`: Find matches on an overview strip.

## Impact

- `crates/ui`: `diff_overview.rs` split into a generic `overview_strip.rs` (marks as content
  y-ranges, view, ticks, click target) plus the diff adapter; adapters in `content.rs`
  (text/structured/Markdown/PDF scroll areas) and `editor.rs`.
- Engine: none expected; match lists already exist (`content_find_cmds`, editor find).
- Snapshots with Find open change.
- Terminal Find (and its strip) is a separate change: `terminal-find`.
