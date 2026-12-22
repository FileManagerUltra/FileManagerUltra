## Context

`ContentSlot` (`engine/src/content_cmds.rs`) spreads its render state over `key`, `pending`, `token`, `stale`, `scan`, `live`, `subject(s)` and `body`. Disk files go through `advance_slot` and `start_render`; live previews go through `live_preview_tick` and `start_live_render` with their own debounce and "already shown" check. Both write `subject`, `token` and `body`, but only the disk path writes `key`.

Terms (Content slot, shown source, editor snapshot, pane setting, file setting) are defined in `GLOSSARY.md`.

Bugs, each reproduced by a test in `engine/src/content_slot/tests.rs` (2026-12-22; B6 and B7 turned up while fixing B3):

| # | Symptom | Cause |
|---|---|---|
| B1 | Copy all in a live preview gives the saved file | `copy_file_text` always uses the disk backend |
| B2 | Changing delimiter or header in a live CSV preview parses the saved file | `rerender_table` uses the disk backend; `drain_contents` opens rows from the snapshot |
| B3 | A pinned live preview keeps discarded text after the editor closes unsaved | the old `key` still matches, so nothing renders |
| B4 | A restored workspace loses Pretty | the first render has no earlier subject and resets it |
| B5 | A restored workspace loses Wrap "off" | only `wrap == Some(true)` is saved |
| B6 | The same as B3 for a log, which B3's cause alone does not explain | a log already on screen for the same uri is never rendered again |
| B7 | A live preview misses edits after the editor reads the file again | buffer versions start over, so another text can have the version already shown |

## Goals / Non-Goals

**Goals:** one owner of the render state; one render path; one lookup for the shown bytes; render rules testable without threads or sleeps.

**Non-Goals:** faster rendering; changing what any preview looks like; merging the `content_*_cmds.rs` files; the inner state of log, video, audio and PDF views; candidates 2 (Find) and 3 (follow decision) of the architecture review.

## Decisions

- **D1 Shown source.** A slot's source is either disk entries (with the recursive and hidden-files settings that affect them) or an editor snapshot. The snapshot carries its own read-only `Vfs`, as `SnapshotVfs` does today. One lookup returns the `Vfs` and entry behind what is on screen; copy, table re-reads, a sharper picture decode and loading part of a large file use it. Alternative: keep two paths and fix B1-B3 one by one; rejected, because each new reader would have to remember the live case.
- **D2 One identity check.** "Is this still current" compares source identities. For disk: uri, modification time, size and the two settings, as today. For a snapshot: uri, buffer version and which opening of the editor it came from, because versions start over when a file is opened again. A disk identity never equals a snapshot identity, which removes B3.
- **D3 The slot decides, the session acts.** The slot is told what happened (source is now X, something changed on disk, reload, render again with other options, a result arrived) with the current time, and answers with nothing or one render request. It does no I/O and starts no threads. The session runs the request on the right lane or thread and hands the result back; the slot rejects results of superseded requests.
- **D4 Timing is kept.** Disk selections keep their 120 ms debounce; snapshots keep theirs (at once for a new file, then 250 ms plus 100 ms per MiB). Both live in the slot. Snapshots over 8 MiB keep their message (raised to 64 MiB on 2026-12-22 after use: a 16 MB CSV previewed fine until it was edited; an unedited larger text shows the file on disk). The editor's rope is cloned only when a render is due, and written out on the render thread.
- **D5 Keep the old view.** Rendering the same file again keeps the old view on screen until the new one arrives, also when switching between a file and its snapshot. Multi-file previews keep "updates available" and never replace themselves.
- **D6 Settings by group.** Pane settings are never touched by a source change. File settings are stored with the uri they are for and reset when the shown file is another one. A file and its snapshot have the same uri, so nothing resets between them. For several files the first one counts, as today. An empty selection resets file settings, as today.
- **D7 Restoring file settings.** A workspace saves the uri with the file settings. After a restore they wait, through an empty or still loading listing, for the first file shown; if it is another file they are dropped. Wrap is saved as on, off or "follow the preference".
- **D8 Workspace format.** New fields are optional with defaults, so `FORMAT_VERSION` stays 1. Old `pretty` and `wrap` fields without a file are ignored. Magnification is not stored (user decision): a restored pane starts at 100%.
- **D9 File settings are not a set-up change.** Workspace comparison leaves them out. Otherwise selecting another file would mark a workspace unsaved, against "Navigating is no change". Consequence: toggling Wrap or Pretty alone no longer prompts to save a workspace.
- **D10 Where it lives.** A new module `engine/src/content_slot.rs` holds the slot, its source, settings and tests. Commands stay in their `*_cmds.rs` files (AGENTS.md section 5). Player, PDF, log and Find state stay in the slot behind accessors and are otherwise unchanged.
- **D11 Test helper.** Tests that set `slot.body` by hand use one test-only constructor that takes the content and its entry, so the fields can be private. UI integration tests are another crate and need it through a dev-only feature of `fm-engine`, not a public production function.

## Risks / Trade-offs

- [The busiest engine file changes] → five steps, each leaving the tree green after step 1; keep other work on `content_cmds.rs` short meanwhile.
- [The bug tests fail until steps 2 and 3] → they are committed together with their fixes, so every commit is green.
- [Repaint rate: `busy()` drives polling] → test that a settled slot, disk or live, is not busy.
- [Wrap no longer sticks to the pane] → intended; the Wrap preference covers "always wrap". Named in the changelog.
- [Private fields break many tests at once] → the helper (D11) lands before the fields close.

## Migration Plan

No data migration. An older version ignores the new workspace fields. Steps 1-3 can ship without 4-5 if needed.
