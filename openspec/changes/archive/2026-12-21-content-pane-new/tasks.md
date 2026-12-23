## 1. Engine

- [x] 1.1 `view.content.toggle`: always split the focused pane into a new Content pane, clear `maximized`, keep focus on the origin; label "New Content Pane"
- [x] 1.2 From an Edit-mode Content pane the new pane follows that editor live; otherwise it follows focus; the clone never carries Edit mode
- [x] 1.3 Tests: from Files (follows, focus stays), twice gives two panes and closes none, from an editor (live preview, pin reads "Live preview of …"), while maximized (restored), bad params still Err

## 2. Wiring and docs

- [x] 2.1 Update tests that closed panes through the toggle; menu label and shortcut list show "New Content Pane" with Ctrl+Shift+P
- [x] 2.2 `docs/architecture.md`, CHANGELOG, devlog

## 3. Follow editors, hover badge

- [x] 3.1 `fm-layout`: `Focus.last_editor`, `content_editor_source`; Git/Files yield to it; `content_shown` first; close/remap/setup_only; layout test
- [x] 3.2 Engine pump uses the resolved editor; leaving a live view re-renders from disk; explicit-only revert in `live_preview_tick`; test: unpin keeps following, typing renders, pin re-pins to `Editor`
- [x] 3.3 UI: pin label "Follows focus, now live preview of …"; pin mark for `Editor` pins; large pin badge on hover; snapshot `content_pin_hover_{dark,light}`
- [ ] 3.4 Orca: the pin names in follow-editor state
