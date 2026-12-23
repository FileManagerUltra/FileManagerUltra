## Context

`terminal-screen-reader` adds eframe's AccessKit bridge and, for the terminal, a live-region
announcer (`fm-engine/term_a11y_cmds.rs`) published by `fm-ui/terminal_a11y.rs`. egui already gives
every standard widget a role and name, and several custom widgets add `widget_info`. The listing is
different: rows are painted with the painter and registered with `ui.interact`; the keyboard cursor
(`listing.focused_row`) and selection are app state handled by `listing.rs` only while
`pane_focused`, not egui focus. A probe of the tree shows the gaps listed in the proposal.

Constraints: no `unsafe`, no UI-thread I/O, colours from tokens, everything a command. Nothing may
cost frame time while no assistive technology is connected (`ctx.accesskit_node_builder(..)` returns
`None` then; guard formatting with it).

## Goals / Non-Goals

**Goals:** a screen-reader user can browse, select, open, copy, rename and delete files, use the
tree and Places, and answer every dialog, without sight, on Orca, NVDA, Narrator and VoiceOver.

**Non-Goals:** drag and drop (every action also has a command and shortcut); Content, Media, Git and
Sync panes and the editor (their own changes); speech settings or verbosity beyond one on/off pref;
a high-contrast theme.

## Decisions

**1. The listing is a list with an active descendant.** `listing.rs` creates one container node
(`Role::ListBox`, multi-selectable, label "<folder> files") over the rows, makes it an egui focusable
widget while its pane holds keyboard focus (so AccessKit focus lands on it), and sets
`active_descendant` to the cursor row's node. Rows keep `Role::ListItem`; each gets `selected`,
`position_in_set` (index in the sorted order + 1), `size_of_set` (`order.len()`), a label (name
without the trailing slash; control characters replaced as on screen) and a description built by one
pure function `row_description(entry, view, columns, mark)` (kind, size, modified, type, Git, unusable
reason, Details columns). *Alternative: give each row egui focus.* Rejected: arrows are app-level, a
focus per row would fight `focus_nav` and Tab order, and a virtualized list has too many stops.
*Alternative: announce each cursor move through the live region.* Rejected as primary (it bypasses the
screen reader's own navigation and braille), but acceptable fallback if a spike shows an AT ignores
`active_descendant` (open question 1).

**2. A generic announcer.** The terminal `Announcer` is split: the queue/quiet-period/merge/cap/
dedupe core moves to `fm-engine/announce.rs` (`Session::announce(text, Politeness)` and
`Session::take_announcements()`), and the terminal keeps its row logic on top. Sources call
`announce` where events already happen: `Session::poll` when a directory read lands for the focused
pane (name + count, "empty folder", or the `FmError` text), when the selection set changes (debounced
in the queue: "N selected" or the one name), in the job completion path (`fileops` result summaries
already feed the Console), and wherever `notice`/`info` are set (wrapped in two setters so no caller
changes). The UI publishes everything from one `fm-ui/a11y.rs::live_region` called once per frame
from `fm-app`: `Role::Status` + `Live::Polite`, plus a second `Role::Alert` + `Live::Assertive` node
for errors. It reuses the terminal's one-frame-then-empty trick. The pref
`announce_file_changes` (default on) is checked in `announce`; dialog errors and terminal text bypass
it. Cost: `announce` formats only when `Session.a11y_active` is true (set by the UI each frame from
`accesskit_node_builder`), so there is no work without a screen reader.

**3. Dialogs through one helper.** `fm-ui/a11y.rs::dialog(ctx, window_id, title, description)` sets
`Role::Dialog`, `modal`, the label and description on the window's node (egui's `Window` is
`Role::Window`; `accesskit_node_builder(window_id, ..)` may override the role). `dialog_style::window`
calls it (`panel_at` does not: Activity and the Equalizer are panels, not modal), so every dialog gets it from the shared builder (including Preferences, Properties, SFTP,
password prompts). Opening requests focus on the first field or default button once
(`dialog_style::raise_on_open` already marks the open frame), and closing records the previous focus
id (`Memory::focused()` at open) and restores it. Fields use `labelled_by(caption)`; the audit adds the
missing ones (New folder, New file, Rename, Select pattern, Destination, Playlist, Compress). Errors
go through `a11y::field_error(ui, response, text)`: `Invalid::True`, `error_message` pointing to a
`Role::Alert`-less label node, and an assertive announcement on first show or change. Confirmation
descriptions come from the same strings the dialog draws plus the count/name.
*Alternative: per-dialog code.* Rejected: ~25 dialogs, drift guaranteed.

**4. Tree, Places, header, chrome.** `tree.rs` rows become `Role::TreeItem` with `level`, `expanded`,
`selected` and a name without leading blanks (indent is drawn, not typed); the tree container is
`Role::Tree` with active descendant like the listing. Places become a `Role::List` of `ListItem`s.
Column headers use `Role::ColumnHeader` with `sort_direction`; the current/parent rows get labels. The
status bar's count and selection labels are exposed as one `Role::Status`-free group
("120 items, 3 selected, 12 GB free"). The breadcrumbs become a `Role::Navigation` of buttons. egui
menu buttons already have roles; the audit verifies context-menu items are `MenuItem`s with
shortcut text in the description and fixes what is not.

**5. Tests.** A shared kittest helper `a11y_dump(&Harness)` (test-only) lists role, name, state; tests
assert by role and name as the spec requires. Engine tests cover announcer rules (merge, cap, dedupe,
pref off, no work when inactive) without egui.

## Risks / Trade-offs

- [Screen readers differ on `active_descendant` and on live regions] → spike first (task 1) with Orca;
  fallback is announcing the cursor row through the live region while the list holds focus.
- [Making the list an egui focus target changes Tab order and Esc behaviour] → the list takes focus
  only when the pane already has app focus; `focus_nav` tests and the existing keyboard tests must
  keep passing; Tab leaves the list as before.
- [Large folders: only drawn rows are nodes, so a screen reader cannot review the whole list] →
  `size_of_set` and `position_in_set` carry the position; review commands move with scrolling.
- [Chatty announcements] → quiet period, merge, caps, the pref; selection announces counts not names.
- [Per-frame cost with AT on] → rows are built only for drawn rows; descriptions cached per
  (entry id, view, column set) in `frame_cache` and rebuilt on change.
- [Dialog focus restore targets a widget that no longer exists] → fall back to the pane's list.

## Open Questions

1. Does Orca on X11/Wayland, NVDA and Narrator follow `active_descendant` on egui's AccessKit tree?
   (Spike in task 1; manual only, cannot be settled here.)
2. Should folder announcements include the sort order and filter ("filtered: 4 of 120")? Proposed:
   yes for an active quick filter, no for sort.
