# Drag files from phones and servers out of the window

## Why

Files on the computer can be dragged to the desktop or another program; files on a phone or server cannot, and the app only says so. People expect it to work (user, 2027-01-02, trying a phone on Windows), on every platform.

Other programs expect files with a path on this computer. A phone or server has none to give, so the contents have to be handed over when the user drops.

## What Changes

- Files on a phone (MTP), SFTP or SMB server can be dragged out of the window and dropped on the desktop, a file manager or another program.
- Nothing is read from the phone or server while dragging, only after the drop. Such a drag only offers Copy, so nothing is ever removed from the phone or server.
- **Windows:** the files are offered as contents, as mail programs do with attachments. Explorer writes them and shows its own progress.
- **Linux (Wayland and X11):** after the drop the app copies the files to a private temporary folder, as a normal job with progress and Cancel, and then hands over their paths.
- **macOS:** dragging out does not exist there yet, for local files either. It is added for both, with file promises. This needs a new crate with `unsafe` (Objective-C), which needs the user's approval first.
- Files first, then folders.

## Capabilities

### Modified Capabilities

- `drag-and-drop`: remote items can be dragged out, as copies.
- `security`: limits on names, sizes and temporary copies handed to other programs.

## Impact

- `fm-dragout` (what a drag offers), `fm-winout` (more `unsafe` in `ole.rs`, approved by the user 2027-01-02; AGENTS.md golden rule 2 is updated with it), `fm-wayland`, `fm-engine` (the staging job), `fm-app` (`dragout.rs`), later a crate for macOS.
- No new dependencies on Windows and Linux.
- Not in scope: moving files off a phone by dragging, and items inside archives.
