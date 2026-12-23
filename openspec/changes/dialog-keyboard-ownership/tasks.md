## 1. Show the bugs first

- [x] 1.1 `dialog_interaction` test: a Files pane with "File exists" open; Enter opens nothing, Delete starts nothing (both failed on the old code)
- [x] 1.2 Test: Preferences and "File exists" both open; one Esc closes only one of them (both failed on the old code)

## 2. Dialogs and panels

- [x] 2.1 `dialog_style`: build a dialog or a panel with a fixed id; keep the open dialogs in opening order, per frame
- [x] 2.2 One question for panes and shortcuts: does a dialog have the keyboard
- [x] 2.3 Esc and Enter go to the top dialog only and are consumed; none in the frame it appears
- [x] 2.4 Unit tests: order, closing, a frame with two passes, nested chooser, a panel never takes keys

## 3. Move every window over

- [x] 3.1 `dialogs.rs`, `archive_bar.rs`, `archive_lock.rs`, `compress_dialog.rs`
- [x] 3.2 Preferences, About, Licences, Properties, Find Files, Open With, Compare With, picker
- [x] 3.3 Remote sign-in and host-key windows, SFTP prompt, firewall confirmation, FFmpeg prompt
- [x] 3.4 Synchronize Folders with its own confirmations; log time range, PDF signing, editor prompt
- [x] 3.5 Pane Switcher as a dialog; Activity and Equalizer as panels
- [x] 3.6 Guards in listing, thumbnails, content, PDF, terminal, media, Git pane and `menu.rs` use the one question; remove the old predicates

## 4. Job questions wait

- [x] 4.1 Conflict, yes/no and archive-password questions open only when no dialog is open
- [x] 4.2 "Waiting for your answer" in the status bar and on the job's Activity card, with an accessible name
- [x] 4.3 Command that shows a waiting question; bad params and no waiting question return `Err`
- [x] 4.4 Tests: the question stays hidden while Preferences is open and appears after it closes; the click shows it at once

## 5. Every dialog

- [x] 5.1 Table-driven test over every dialog: Enter, Delete, Esc and typing never reach the Files pane behind it
- [x] 5.2 The same for a terminal pane: no byte reaches the shell

## 6. Wrap-up

- [x] 6.1 `docs/architecture.md` (Dialog presentation) and `docs/style-guide.md`: dialogs and panels
- [x] 6.2 `files-screen-reader`: task 5.1 and design 3 apply to dialogs, not panels
- [x] 6.3 CHANGELOG `[Unreleased]`: Fixed (keys behind dialogs, Esc), Changed (Synchronize Folders, waiting questions)
- [x] 6.4 Clippy, `cargo xtask layers`, `cargo xtask brand-check`, fmt; `log/devlog.md` entry
