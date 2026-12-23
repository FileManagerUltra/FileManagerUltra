## Context

`view.content.toggle` opens a Content pane beside the focused pane when none exists and otherwise closes the first Content pane in the tree (or turns a lone Content pane back into Files). `editor.open_live_preview` reuses a follower or another non-editing Content pane before splitting.

## Decisions

- **D1 Always open.** The command splits the focused pane horizontally (ratio 0.55, as today) and makes the new pane a Content pane. No search for an existing one: the user asked for another pane.
- **D2 Source by origin.** Origin is a Content pane in Edit mode whose editor can be a live source (`live_source_ok`) → `ContentSource::Editor(origin)`. Anything else → `Follow`. The split clones pane state, so `edit` and the cloned source are reset explicitly; the new pane never starts in Edit mode.
- **D3 Focus and maximize.** Focus returns to the origin (as both commands do today). `layout.maximized` is cleared first, like `content.open`, so the new pane is visible.
- **D4 Keep the id.** `view.content.toggle` stays as the id (shortcut overrides and the control channel refer to it); only the label changes to "New Content Pane". The menu path stays under View.
- **D5 `editor.open_live_preview` unchanged.** The toolbar's Live button still reuses an existing follower; only the chord always opens. Both share the split-and-set-source helper.

- **D6 Editors join follow-focus.** `Focus.last_editor` is set when a Content pane in Edit mode (and not itself a live preview) is focused, and cleared when a Files or Git pane is focused; it is serialized with `#[serde(default)]`. `Layout::content_editor_source` resolves `Editor(id)` or, for a `Follow` pane not in Edit mode, `last_editor`; Git and Files sources yield to it. `content_shown` puts it first, so the pin pins it (`pane.content.source` already turns an editor id into `Editor(id)`). The pump runs the live tick for any resolved editor; a pane that stops following an editor drops its live state and renders from disk.
- **D7 Hover badge.** The hover outline gains a rounded `accent_text` badge with the Pin glyph in the surface colour, sized 40% of the pane's short side (40–140 px), on the Foreground layer like the outline.

## Risks / Trade-offs

- An ordinary unpinned preview beside an editor switches to the live view when the user clicks into the editor. It shows the same file, with unsaved text.


- One-key close is gone: Ctrl+Shift+W or the pane's close button closes. Repeated presses add splits; that is the request.
