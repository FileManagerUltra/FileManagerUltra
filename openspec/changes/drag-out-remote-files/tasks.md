# Tasks

## 1. Shared

- [x] 1.1 `fm-dragout`: `Offer` with remote items; checks on names, count and size (D1)
- [x] 1.2 `fm-engine`: make an `Offer` from a drag payload on MTP, SFTP and SMB; reading holds the server like a file job (D5)
- [x] 1.3 `fm-app`: start the OS drag for remote items; Copy only, also with Shift (Windows; the other platforms keep the notice until their part is done)

## 2. Windows

- [x] 2.1 Proof on a PC: `Read` off the window's thread, window usable during a copy (D2)
- [x] 2.2 `fm-winout`: descriptors and contents, asynchronous operation, lifetime of OLE
- [x] 2.3 AGENTS.md golden rule 2: what `unsafe` in `ole.rs` now covers
- [ ] 2.4 Test with Explorer, the desktop, a browser and a mail program; files over 4 GB on a phone say why they fail

## 3. Linux

- [x] 3.1 Proof on GNOME: when Nautilus and `ding` ask for the list, and how long they wait (D3)
- [x] 3.2 `fm-wayland`: answer after the staging job; linger from the answer
- [x] 3.3 `fm-dragout` (X11): the same
- [x] 3.4 Staging job: free space, cancel, failure, clean-up

## 4. Folders

- [x] 4.1 Windows: relative names in the descriptors, listed after the drop
- [x] 4.2 Linux: whole folders through the same job

## 5. macOS (`unsafe` approved by the user 2027-01-02)

- [x] 5.1 Crate with a drag source: local files and file promises
- [ ] 5.2 Test on a Mac

## 6. Finish

- [ ] 6.1 CHANGELOG, docs/architecture.md (drag & drop contract), user test on the three platforms
