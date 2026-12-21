## 1. Layout and engine: Git panes as pinned sources

- [x] 1.1 `fm-layout`: `content_git_source` returns a `Pane(id)` that names a Git pane; `content_target` returns `None` for a pane pinned to a Git pane; update `ContentSource` docs; layout tests (pin, focus elsewhere, close)
- [x] 1.2 `fm-engine`: `pane.content.source` accepts Git panes, refuses other kinds; integration test (pin Git, Terminal refused) and fuzz still green
- [x] 1.3 `Session` helper `content_shown_source(pane) -> Option<PaneId>` (Git source, else Files target, else editor) used by the pin

## 2. Edit mode on a source move

- [x] 2.1 `editor_holds`: hold a dirty/saving/conflicted doc without `editor_leave` (no autosave, no prompt); record `followed` only
- [x] 2.2 `editor_follow`: on a clean move to another file, close the editor (preview the new file) instead of loading it in Edit mode; pinned and unpinned alike; a move back to the edited file keeps Edit mode
- [x] 2.3 Tests: dirty move holds quietly (no prompt, autosave off and on); clean move previews; pinned clean move previews and stays pinned; save then move previews; move made while held is not replayed

## 3. UI: pin toggle, outline, source mark

- [x] 3.1 `kit::Glyph::Pin`/`Unpin` painted glyphs (dark, light, high contrast)
- [x] 3.2 Replace `source_picker` with the pin toggle: dispatch per design D1, implied pin per D3, disabled with nothing to pin
- [x] 3.3 Hover outline of the shown pane (D5); pin mark in the header of a pinned source pane; remove `number_overlay` and `source_open_id`
- [x] 3.4 Git pane: lock → pin glyph and tooltips
- [ ] 3.5 AccessKit: toggle role, names and pressed state for both pins; implied pin disabled with its reason; Orca check
- [x] 3.6 Snapshots: Content header (unpinned, pinned Files, pinned Git, live, implied pin) and Git pane header; regenerate affected baselines

## 4. Wrap-up

- [x] 4.1 `CHANGELOG.md` (Changed: pin replaces the source list, Git panes can be pinned, Edit mode returns to the preview / holds unsaved edits quietly; Git lock is now a pin)
- [x] 4.2 Gate: tests, clippy, layers, brand-check, fmt; devlog entry
