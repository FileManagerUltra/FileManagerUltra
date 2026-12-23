## Context

A Content pane's source is `ContentSource` in `fm-layout` (`Follow`, `Pane(id)`, `Editor(id)`). `fm-ui/src/content.rs::source_picker` shows it as a combo box ("Active pane", numbered Files panes, "Live: <name>"), and `fm-ui/src/pane.rs::number_overlay` paints a big number on each Files pane while that list is open. Following focus already reaches Git panes (`Layout::content_git_source` uses `focus.last_git`), but a Git pane cannot be pinned. The Git pane has its own lock toggle (`git.pin`). In Edit mode, `Session::editor_follow` loads a newly followed file in Edit mode when the buffer is clean, and `editor_holds` keeps a dirty buffer on its file but calls `editor_leave`, which autosaves or prompts.

## Goals / Non-Goals

**Goals:**
- One pin toggle replaces the source combo box; pinning keeps what is shown now, Files or Git pane.
- Show the source by outlining it on hover; drop the number overlay.
- Edit mode: dirty ⇒ quietly held (implied pin, no prompt); clean ⇒ a source move returns to the preview.
- The Git pane's lock becomes the same pin.

**Non-Goals:**
- Changing the *Autosave on focus loss* default (open decision for the user).
- Pinning a pane other than the one currently shown (focus it first, then pin).
- New persisted state: the pin is the existing `ContentSource`.

## Decisions

**D1 – The pin is `ContentSource`, no new state.** Unpinned = `Follow`; pinned = `Pane(id)` (Files or Git) or `Editor(id)` (live preview). Clicking the pin while unpinned dispatches `pane.content.source {source: <shown pane>}`, where the shown pane is `content_git_source(pane)` if any, else `content_target(pane)`; clicking while pinned dispatches `{source: "focus"}`. Workspaces and old state files keep working unchanged. Alternative (a separate `pinned: bool` beside `Follow`) was rejected: two fields that can disagree.

**D2 – Layout resolves a Git pin.** `content_git_source` returns the pinned id when `Pane(id)` names a Git pane (and `last_git` only for `Follow`); `content_target` returns `None` for a Content pane pinned to a Git pane, so commands that look for "the Content pane showing Files pane X" never pick it. `close`/`relabel` already reset or renumber `Pane(id)` for any kind.

**D3 – The implied pin is derived, never stored.** The UI draws it when `Session::editor(pane)` exists and `holds()` is true: pin glyph pressed, with a muted "held" style, disabled (`on_disabled_hover_text`), and the accessible description "Held on this file: unsaved changes…". The real `ContentSource` is untouched, which is what makes "pinning is always manual" true by construction.

**D4 – Edit mode on a source move.**
- `editor_holds`: keep returning `true` for a holding doc, but stop calling `editor_leave` and stop setting `declined` on a move; only record `followed`. No autosave, no prompt.
- `editor_follow` (clean doc, real move to a different URI): call `editor_close(pane)` (back to preview) instead of `editor_load`; `advance_slot` then previews the new subject on the same frame's poll. A move back to `doc.uri` keeps Edit mode (existing check). The first subject seen still only arms following.
- Because `followed` is updated while held, a move made while dirty is not replayed after Save; the next move is.
Alternative (prompt on dirty move, as today) was rejected by the user.

**D5 – Hover outline and source mark.** The Content header stores the shown pane id in `ctx` temp data (`pv-source-hover`, pass number like `source_open_id` today) while the pin is hovered; `pane.rs` outlines that pane with `tokens.accent` (the stroke `border_grip` uses). A pane that is the pinned source of any Content pane draws a small pin glyph in its header (tooltip "Pinned by Content pane: <subject>"). `number_overlay` and `source_open_id` are removed.

**D6 – Glyphs.** `kit::Glyph::Pin` (pressed) and `Glyph::Unpin` (outline) are painted like the other glyphs; the Git pane swaps `Lock`/`Unlock` for them and `Lock`/`Unlock` are dropped if nothing else uses them.

**D7 – Accessibility.** The pin uses `kit::icon_toggle` with `WidgetInfo` role `ToggleButton`, `selected` = pinned, name per spec ("Pinned to Files: <path>", "Pinned to Git: <repo>", "Live preview of <name>", "Follows focus, now <kind>: <title>"). Checked with Orca.

## Risks / Trade-offs

- [Users who pinned "Pane 3" from across the layout lose that shortcut] → focus it, then pin; the hover outline shows what will be pinned.
- [Live preview was discoverable from the picker] → it stays on the editor toolbar (Live) and in File › Editor.
- [Autosave on: a dirty source move no longer autosaves] → in practice the buffer is already saved by the focus change that moved the source; only an explicit save failure leaves it held, which the implied pin now shows.
- [Clean move leaving Edit mode surprises someone browsing files to edit them] → F4 re-enters Edit mode on the new file; this is the behaviour asked for.

## Migration Plan

No data migration: `ContentSource` is unchanged on disk. Snapshot baselines of Content and Git pane headers are regenerated.

## Open Questions

- Keep *Autosave on focus loss* on by default? (User is reconsidering; separate change.)
