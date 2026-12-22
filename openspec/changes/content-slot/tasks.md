## 1. Reproduce the bugs

- [ ] 1.1 Failing engine tests for B1-B5 (design, Context): copy all in a live preview; delimiter change in a live CSV preview; editor closed without saving under a pinned preview that showed the file from disk before; Pretty and Wrap "off" through a workspace restore and the first render
- [ ] 1.2 Strike any that does not fail from `design.md` and `proposal.md`, and keep its test

## 2. Shown source

- [ ] 2.1 `content_slot.rs`: the shown source (disk entries or editor snapshot) and one lookup for the `Vfs` and entry on screen
- [ ] 2.2 Copy, table re-reads, opening table rows, sharper picture decode and loading part of a large file use the lookup
- [ ] 2.3 Source identity for both kinds, including which opening of the editor a snapshot came from; the live path records it
- [ ] 2.4 Tests: B1-B3 pass; copying a saved file still reads the whole file from disk; over 64 MiB is still refused

## 3. View settings

- [ ] 3.1 Pane settings and file settings as two groups; file settings carry their uri and reset on another file, live previews included; Wrap falls back to the preference
- [ ] 3.2 Workspace: save source view and Wrap on/off/unset, with the file's uri; restore file settings only on the same file, waiting through an empty listing; magnification is not saved
- [ ] 3.3 Leave file settings out of the unsaved-changes comparison
- [ ] 3.4 Tests: B4 and B5 pass; another file drops restored settings; an old workspace file opens; a restored pane is at 100%; magnifying, toggling Wrap or selecting another file does not mark a workspace unsaved, thumbnails and zoom mode do
- [ ] 3.5 UI test: the Wrap button's state follows the preference again after another file is selected

## 4. One render path

- [ ] 4.1 The slot takes events and the current time and returns nothing or one render request; debounce, tokens, staleness, scan cancellation and "updates available" move inside
- [ ] 4.2 Live previews go through it; remove `LiveState` bookkeeping and `start_live_render`
- [ ] 4.3 Folder changes, content preferences, archive passwords, `content.reload`, `content.rescan`, table options and `pane.content.source` report what happened instead of setting `stale`, `key` or `pending`
- [ ] 4.4 Table-driven tests without threads or sleeps: new selection, quick moves within the debounce, change on disk, disk to snapshot and back, results of superseded requests, several files with updates, empty selection, a kept folder scan
- [ ] 4.5 Test: a settled slot is not busy, for a disk file and for a live preview

## 5. Close it off

- [ ] 5.1 Test helper that builds a slot from content and its entry; move the hand-built slots in `fm-engine` and `fm-ui` tests to it
- [ ] 5.2 Make the slot's fields private; `fm-ui` and the command modules use accessors
- [ ] 5.3 Remove tests the table in 4.4 makes redundant, keeping an end-to-end test per kind of source

## 6. Finish

- [ ] 6.1 `docs/architecture.md`, `GLOSSARY.md`, `CHANGELOG.md` (copy from live previews, Wrap per file, restored settings)
- [ ] 6.2 By hand: live preview of Markdown and CSV while typing, closing without saving, workspace restore; compare a large folder's scan and the idle repaint rate with before
- [ ] 6.3 `fm-engine` and `fm-ui` tests, clippy, `cargo xtask layers`, `cargo xtask brand-check`, fmt, `log/devlog.md` entry
