# Changelog

All notable changes to FileManagerUltra are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- SFTP connections are protected against future quantum computers with many more servers, including those with OpenSSH 9.0 to 9.8. Hover over Disconnect in a pane's header to see how a connection is protected.
- Preferences > Connections > Require post-quantum encryption refuses SFTP servers without that protection. It is off by default, because many older servers do not support it yet.
- A warning in plain words when an SFTP server can only prove its identity in an outdated way, before your password is sent. You can still connect, and are not asked again for that server.
- After signing a PDF, and in its signatures list, a note tells you when the certificate uses P-256, which is being phased out.
- Phone panes refresh by themselves: a photo taken or a file deleted on the phone shows without F5: at once when the phone reports the change, otherwise within a few seconds. The Refresh interval in Preferences applies to phones too. Checks wait while you copy, move or delete on the phone, and a pane of a locked phone opens once you unlock it.
- A pane of a phone that is set to charge only opens by itself once you choose File transfer on the phone. It also opens again after the phone was unplugged for a moment or used by another program.
- The folder tree shows the phone you are browsing, under its own name, and returns to your local folders when you leave it.
- Windows and Linux: drag files and folders from a phone or an SFTP or SMB server to the desktop, the file manager or another program. They are read when you drop them, and always copied, so they also stay where they were. On Linux they are first copied to a temporary folder, with progress and Cancel in the jobs panel, because programs there need files on this computer. Links and special files inside a folder are left out, and the app says so.
- macOS: drag files and folders out of the window to Finder, the desktop or another program, also from a phone or an SFTP or SMB server. Those are written straight to where you drop them, with progress and Cancel in the jobs panel. Programs that only take files already on the Mac refuse them.

### Changed

- Checking for updates, installing FFmpeg and loading pictures in Markdown use post-quantum encryption when the other side supports it.

### Fixed

- Connecting to a new SFTP server no longer gives up after 15 seconds while you are still comparing its fingerprint; you now have two minutes.
- A phone is faster to browse with a Content pane open: Content no longer asks the phone for the same folder again, no longer downloads a photo twice to show it, and stops reading a file once you move on to another.
- Counting a folder on a server or phone shows the folder's own files and folders first, instead of nothing until the first subfolder is counted.
- The target button (Show in Files) now also points out the folder you selected in the file list: the tree scrolls to it and outlines it. It does not open it.
- Leaving a large phone folder while it is still loading no longer keeps the next folder waiting until all of it is loaded, and thumbnails on a phone let your own actions go first.
- Counting subfolders on a phone no longer keeps you waiting for long. Opening a folder or file goes first, and the count goes on afterwards where it was. The count is now complete instead of stopping at a limit.

### Security

- SFTP: updated the SSH library. A server that changes its host key during a session is now refused, and a malicious server can no longer make the app use more and more memory.

## [0.7.0] - 2026-12-31

### Added

- A target button finds your place again. In a Files pane's header it brings the current folder into view in the tree and scrolls to the selected item. In a Content pane's header it shows the file, or the thumbnail you selected, in the Files pane, with its folder open in the tree, and in a Git pane's header it does so for the selected file. Ctrl+Shift+L does the same.
- Thumbnails is a fourth view of a Files pane, so selecting, copying, dragging and deleting work there as in the other views. Include subfolders shows the pictures of every folder below, optionally grouped by folder. Choose a tile size and sort by name, size, modified date, type or date taken.
- Photos on a phone show the phone's own small previews in Thumbnails view, now also HEIC photos. The photos themselves are not downloaded for it.
- Content can switch between Preview and Information, also for several selected items together.
- Properties and Information show what you may do with a file or folder on an SFTP server: open, change, delete and change its permissions. What the server does not reveal is shown as "could not check".
- Click a folder in a Files pane's path to go there; "…" lists the folders that do not fit. Click the last name or press Ctrl+L to type a path.
- Hide or show the sidebar of a Files pane with the button at its bottom left, or with F9.
- Column presets for Details: Standard, Developer, Photography, Music and Documents.
- Move a Details column by dragging its header, or with Move left and Move right in the column chooser.
- Each Files pane can have its own row height (View > Density), or follow Preferences.
- Pin workspace tabs to keep them at the front, duplicate a workspace, or close all other tabs: right-click a tab or press Shift+F10 on it. Double-click a tab to rename it. The list of tabs that do not fit can be searched.
- Git, Terminal and Jobs open below the panes from the status bar. They are closed when the app starts; each workspace remembers how tall they were. The terminal there starts in your home folder.
- Keep the panel below the panes open in all workspaces, with the same terminal running, with the paperclip button at its top right.
- Find Files shows the selected file below the results when you search for text, with line numbers, colours and all matches marked. Go through them with the arrow buttons or F3 and Shift+F3. Drag the line above it to change its height, or hide it with the eye button.
- Open in Content, in Find Files, shows the selected file in a Content pane at the match you are looking at, with Find open on the text you searched for.
- Find Files shows how many matches each file has when you search for text, and can sort by it.
- In the results of Find Files, Up, Down, Page Up, Page Down, Home and End move the selection and Enter opens the file.
- The keyboard cursor in a file list has its own outline, separate from the selection.

### Changed

- Calmer look: neutral charcoal in dark, white lists with pale grey navigation in light, and quiet separators.
- Labels and file names use the Noto Sans font, which is easier to read; sizes and dates still line up. Code, terminals and permissions keep a fixed-width font.
- Your accent colour now marks the active pane, focus, links, ticks and selections, and is made darker or lighter on screen where needed to stay readable.
- Properties is one window with tabs: General, Storage, Permissions, and details for pictures, media and documents. It keeps its size, and Close and what you may do with the item stay in view. Storage shows which subfolders take the most room, with statistics and file types.
- Properties and Content share one folder count instead of scanning twice.
- Counting a folder on a server or phone waits while you copy, move or delete there, or open a folder or file, and then goes on where it was. Such a copy is no longer slowed down by the count. While a job runs, Properties and Content say that counting is paused.
- Content counts a folder on an SFTP or SMB server completely when subfolders are included, with running totals and a Stop button. It used to give up after 4 seconds or 2,000 subfolders.
- Item count, selection and free space are shown below each Files pane instead of in the window's bottom bar.
- The Activity button is now the Jobs button at the left of the status bar.
- Jobs and messages are rows over the full width instead of coloured cards: what runs comes first, with its progress and buttons at the right, and results only mention skipped or failed items when there are any.
- In a low Files pane, Places and Bookmarks get more room above the folder tree, and opening Bookmarks scrolls them into view.
- The view button of a Files pane has moved from the column headings to the pane's header, with a menu beside it to pick a view or density directly. In a narrow pane, or with minimal headers, it stays above the list. Saved Content panes with thumbnails open as Files panes in Thumbnails view.
- Files without a date come last, whichever way you sort by date.
- Synchronize Folders: Guided setup has a Hide window button once you start keeping folders in sync. The sync goes on in the background, and Jobs opens the window again.
- When you browse for a folder, for example as the source or target in Synchronize Folders, and create a new one there, it opens by itself, so Choose folder picks it.
- Workspace tabs are flat, with a line under the active one. The close button shows when you point at a tab or reach it with the keyboard, and tabs that do not fit are listed under "N more", so the active tab is always in view.
- Details view: choose columns in a searchable panel that stays open while you tick several. Open it with the small arrow after the last heading, by right-clicking the header, or with View > View mode > Choose Columns. The rows no longer have vertical lines.
- Pane headers are calmer. Close is always in the top right corner, with the pane type and the "…" menu beside it, in every pane. The target, maximize, view and zoom buttons show in the active pane, and in another pane when you point at its header or reach it with the keyboard. A changed zoom always stays visible. The new "…" menu lists every pane action in words.
- A Files pane's header has an Up button and, where there is room, a Find Files button.
- While a file is being copied, its unfinished copy is now called after the file, for example `video.mkv.part`, instead of a hidden name such as `.fmpart-19386-2`. A `.part` file of your own with that name is left alone; the copy then uses `video.mkv.2.part`.
- Find Files: the button on a result that shows it in the Files pane is now the same target icon instead of a folder, and is called "Show in Files".
- Find Files is calmer: the form takes two lines, and Open, Show in Files and Copy Path are below the list, for the result you select, instead of on every row. Names get the room. Double-clicking and the right-click menu work as before.
- Synchronize Folders: Guided setup shows its seven steps in a numbered list at the left, the two folders are below each other with Swap folders between them, and Next says where it goes. Guided setup and Advanced are now tabs, with Open saved at the right.
- Git pane: the folder button on rows moved to the pane's header as the target. Double-clicking a file and the right-click menu still show it in the Files pane.
- Git pane: the pin and Refresh are now together at the left of the toolbar, so a long branch name no longer pushes them away. The pin is in the same spot in a Content pane.

### Removed

- The thumbnail grid in the Content pane: use Thumbnails view in a Files pane.

### Fixed

- Windows: files dragged in from Explorer go to the pane, folder or terminal you drop them on. They went to the active pane instead.
- Folder totals of a Linux server over SFTP no longer include `/proc`, which could add 128 TB of kernel memory that is not on any disk. `/sys`, `/dev` and `/run` are left out too, as they are on your own computer.
- Find Files from the top folder of a Linux server over SFTP skips `/proc`, `/sys`, `/dev` and `/run`, like a search of your own computer. Search in such a folder itself to look there anyway.
- Keeping folders in sync: when changes wait for your approval, for example because everything in a folder would be deleted, the Synchronize Folders window now opens, says why and has an Apply changes button. Before, there was no way to approve them without stopping the sync.
- Find Files keeps its buttons on screen in a small window or with large text.
- The Find Files window can be made smaller and larger; the list follows its height. Its form is lower, so there is more room for the results.
- Synchronizing asks about deletes only when everything in a folder would be deleted, as when a drive is not connected, or when the deletes are permanent. It no longer asks when more than half would be deleted.
- Jobs shows two turning arrows for folders that are kept in sync, and an orange mark when they need you.
- Showing an item in the Files pane now also brings its folder into view in the tree when the pane was already in that folder, and always uses the Files pane you used last. It also clears a quick filter that could hide the item.
- Files dragged in from another application reach the terminal under the pointer again. After switching workspaces or closing a pane, the drop could go to a pane that was no longer on screen.
- The buttons of the playlist no longer fall outside a very narrow Media pane.
- The selected file stays in view when the row height changes.
- Preferences and the folder sync windows keep their buttons in place with larger or taller text.

### Security

- Linux: updated the library behind media keys and screen reader support, so that other programs cannot make the app run out of memory through it.

## [0.6.1] - 2026-12-28

### Added

- Find in the terminal: Ctrl+F searches everything the terminal still holds, with *Match case*, *Whole words* and regular expressions. Matches are highlighted and marked on a strip beside the terminal. Ctrl+F no longer reaches the shell or the program running in it.
- Line spacing, in Preferences › Appearance: 100 to 200 %, with sample lines. It applies at once to file lists, the folder tree, the other panels, tables, previews, Markdown, diffs and the Console, and what is at the top of a view stays there. Density still sets how compact lists are; line spacing adds to it. The terminal and the editor can follow it with *Same as application* or keep their own.
- Double-click the zoom percentage in a pane's header to go back to 100 %.

### Changed

- All text views now have the same line spacing, 130 %. Diffs are roomier than before; the Console, code blocks in Markdown and hex views are tighter. The editor goes from 145 % to 130 % unless you had changed it: turn off *Same as application* in Preferences › Editor to get 145 % back. Rows in the folder tree are slightly higher, the same as in the file list.
- Files pane: the Type column says what a file is (Image, Log, Markdown, PDF, …), using the file types and patterns from Preferences › Content. Files of no listed type show their extension, such as RS or ZIP. Sorting by Type groups files the same way.
- Live preview works for files up to 64 MB (was 8 MB). A larger file shows as it is on disk until you edit it, and again once you save.
- Content pane: when the shown file changes on disk, the old view stays until the new one is ready, instead of a loading indicator in between.
- Content pane: Wrap set by hand now holds for the shown file only, like Pretty and the source view. Another file follows the Wrap preference again (Preferences), so turn that on to always wrap.
- Wrap and Pretty no longer mark a workspace as unsaved.
- Content pane: a pin replaces the source list. Unpinned, the Content pane shows whatever Files or Git pane you last focused; click the pin to keep it on that pane, click again to follow focus. A Content pane can now be pinned to a Git pane: it then keeps showing the diff of the change selected there. Hovering the pin outlines the pane it shows, and a pane something is pinned to has a small pin in its header. The numbers over the panes are gone.
- Editing in a Content pane: when the file shown beside it changes and your edits are saved, the pane goes back to the preview of the new file instead of opening it for editing. While edits are unsaved, the pane stays on the file without asking, and its pin shows it is held until you save or discard.
- The Git pane's lock is now a pin, like the Content pane's.
- Ctrl+Shift+P (View › New Content Pane) now always opens another Content pane next to the one you are in, and no longer closes one; close a pane with Ctrl+Shift+W. Pressed while editing a file, the new pane shows a live preview of what you type.
- Content panes that follow focus now also follow the editor: click into a file you are editing and unpinned Content panes show what you type, live; click their pin to keep them on that editor. An unpinned live preview can now be pinned back to its editor.
- Hovering a Content pane's pin shows a large pin on the pane it will be pinned to.
- Recursive folder summaries that take more than a moment (a quarter of a second) are kept until you close the app, for up to 1024 folders: selecting the folder again shows the last scan at once, with when it was made. When something changes inside, the summary says so instead of scanning the whole folder again; the button at the end of the Subfolders line scans again.
- With *Autosave on focus loss* off, clicking another pane or file no longer asks to save: the editor keeps your unsaved edits. You are still asked when you close the pane, leave Edit mode or quit.
- Copying or moving no longer stops at the first file that already exists: everything else is copied first, then you are asked about the existing files together ("1 of 3"). Other copies can run in the meantime. *Later* (Esc) closes the question so you can keep working; click "Waiting for your answer" to come back to it. *Leave the rest* leaves the remaining files as they are; a move keeps their originals. If a file changed while you were deciding, it is not overwritten: a separate question says that it changed and shows its old and new size and time.
- A question from a running copy, move or extraction no longer opens over a dialog you are using. The status bar and the Activity panel say "Waiting for your answer"; click that to answer right away, or the question opens once you close the dialog.
- Synchronize Folders now keeps the keyboard while it is open, like other dialogs. Minimize it to use pane shortcuts.
- Location bar on the Servers and Network pages: type just a server's name, IP address or domain name, for example `nas`, `192.168.0.50` or `me@files.example.com:2222`, and the connection window opens with it filled in. A server in the list opens by its name. These pages now read `sftp://` and `smb://` instead of `servers:///` and `network:///`, and the suggestions show each server's address with its name beside it. If the server cannot be reached, you are told why instead of being asked for a password.
- Diffs work for text files up to 32 MB and 1,000,000 lines (was 2 MB and 100,000).
- Find in a diff now has *Whole words* and *Regular expression*, like the preview, and steps through every match instead of stopping at 10,000. An invalid pattern is explained in the Find bar, in one line.

### Fixed

- Screen readers now say the result of a Find, with the whole word that was found ("ldapsearch, 2 of 6", "No matches"), in the terminal, previews, diffs and the editor. Orca often said only "Searching…". The search field also tells how to go to the next and previous match.
- Find: clicking an arrow or an option keeps the keyboard in the search field, so Enter goes on to the next match. In a terminal the shell got the keyboard.
- Find: Tab and Shift+Tab now reach every option and button of the search bar in a terminal, and Space or Enter presses them. The shell took the keyboard back at once. In previews, Tab from an option no longer swaps the panes.
- Screen readers no longer call buttons such as Close, Edit and the Find arrows "not pressed", and now do say whether Shuffle and the on/off options of diffs, pictures and tables are on.
- The Find button above a diff now lights up while Find is open there, and a second click closes it.
- Windows: moving files and folders to another folder on the same disk is now immediate. Everything was copied and then deleted, which took as long as a copy. Dragging to a folder on the same disk now moves, as on Linux and macOS; it used to copy. Hold Ctrl to copy.
- Windows: a video or song that is playing in a preview or the Media pane can now be deleted, moved and renamed. Playback stops first; before, Windows refused because the file was in use.
- The message about a wrong terminal line spacing named the wrong range; it is 75 to 200 %.
- The current Find match is easier to read in light themes.
- Rename: the name is selected when the dialog opens, so you can type the new one right away. For a file the extension is left out of the selection; Ctrl+A selects everything.
- Undoing a move that merged a folder into an existing one now returns only the files that were moved. It took the whole folder back, including files that were in the destination before. If the move had overwritten a file, a message says that one cannot be restored.
- A merged move in which you skipped some files can now be undone too; Undo reversed the action before it instead.
- Network search stops right away when the folder that started it closes; it could go on for another two seconds.
- Moving a file and choosing *Keep both* now checks the new copy before removing the original; it looked at the file that was already there, so the move could fail, and undo could move the wrong file back.
- Keys pressed while a dialog is open no longer reach the pane behind it: Enter on "File exists" could open the selected file, and Delete could ask to delete it.
- One press of Esc now closes only the dialog opened last. It could cancel a running copy and close Preferences at the same time.
- Leaving an archive that is still opening now stops reading it right away on slow shares too; it could go on for many seconds.
- Screen readers no longer read out the rest of a pasted terminal command that wraps onto a second row.
- Two panes showing the same kind of content (such as two CSV files) no longer mix up their toolbar menus and scroll positions.
- Content pane: moving away from a folder that is still being scanned and quickly back no longer leaves its summary unfinished.
- Opening a saved workspace on the same file keeps Pretty, the source view and Wrap turned off; they were lost. Settings saved by earlier versions are not carried over.
- Live preview: changing the file type patterns in Preferences now updates it at once, like other previews.
- Live preview: copying all text now copies the unsaved text you see, not the saved file.
- Live preview of a CSV file: choosing another delimiter or header no longer switches the table to the saved file.
- A pinned live preview goes back to the saved file when you leave the editor without saving, instead of keeping the discarded text, and no longer misses edits made after the editor read the file again.
- Recursive folder summaries no longer count symlinks at their target's size, which made `/` look like 128 TiB (from `/dev/core`), and no longer walk into other filesystems mounted below the folder (`/proc`, `/dev`, USB disks); the summary says how many such folders it left out.
- Undoing every change in the editor now clears the unsaved-changes marker, so you are no longer asked to save a file that is back as it was.
- Copying all text of a file preview fills the clipboard as soon as the file is read, and the trash shows its contents as soon as they are listed. Both could take up to two seconds longer when you did not move the mouse.
- Find in a very large diff no longer holds up the app while you type: it searches in the background, and an outdated search stops when you change the query.

## [0.6.0] - 2026-12-20

### Added

- Console: a new "network" source shows how the Network folder finds devices: which network connections it listens on, which way each device was found (its own announcement, a direct question or WS-Discovery), and who answered each round. View › Probe Network (or the magnifier in the Console) asks the network right away and writes one report with every device, how it was found, and whether announcements get through. While a probe runs, the Console also shows what the network library itself receives.
- Windows: when the firewall blocks devices announcing themselves (as on a Wi-Fi set to Public), the Activity panel suggests the fix: make your home network private, or allow the app on private networks. Windows asks for administrator approval first; "Not now" hides the suggestion until the app starts again. The app checks its own firewall rules first: when they already let it in, nothing is suggested, and the Console explains that something else (the network adapter, its driver or the router) is dropping the announcements.
- The install guide has a troubleshooting section for devices missing from the Network folder: how to use Probe Network, what the firewall suggestion means, and what to do when a Wi-Fi driver or the router drops device announcements.
- Terminal: the pointer is a text cursor where you can select text, and a right-click opens a menu with Copy and Paste. While a program such as htop or vim uses the mouse, the right-click stays the program's; hold Shift to select or to open the menu.
- Find Files: the Look in field suggests folders as you type, like the location bar. Use Tab or the arrow keys and Enter to pick one, and Esc to hide the list.
- Find Files results now look and work like a file list: one line per result with Name, Folder, Size and Modified columns. Click a column header to sort, and click it again to reverse the order. A filter field narrows the results by name.
- Saved servers has a + button, like Bookmarks: it opens Connect to Server for a new server, with a name such as "Connection 1" already filled in.
- Phones: a phone plugged in over USB with File transfer on shows in Devices by name, with its storages as folders. Browse, copy both ways, create folders, rename, move and delete as on any other drive; photo thumbnails come from the phone itself, so the grid does not download whole photos. A locked phone asks you to unlock it. Photos saved as HEIC show their thumbnail too. Tested on Linux and Windows; on macOS phones are untested so far and may be taken by the system's photo import (Image Capture, Photos) first, in which case the app shows the phone as held by another program. Changes made on the phone itself show after a refresh (F5).
- Phones: optional fast transfers over USB debugging. Turn on USB debugging in the phone's Developer options, then tick "Fast transfers (USB debugging)" on the phone in Devices (right-click, or Go > Devices); the phone asks to allow this computer each time the app starts. Its main storage then lists and copies over USB debugging; everything else keeps using File transfer, and so does everything whenever USB debugging is unavailable. On Windows, files over 4 GB on a phone can only be copied this way: Windows' own phone access stops on them, so the app says so instead of trying. Browsing the phone stays fast while a large file copies, and copies to and from the phone at the same time share the connection evenly. While the phone is still waiting for you to allow this computer, a file over 4 GB says so instead of telling you to turn fast transfers on. Tapping Allow too late no longer leaves fast transfers stuck the next time without asking. With fast transfers on, deleting a folder removes it on the phone in one step instead of file by file, and unplugging during a copy says the phone was disconnected. Without fast transfers, copying many photos to a phone is twice as fast, deleting a folder on it about ten times as fast, and large folders list about twice as fast. When another program has the phone open, the message names it (for example GNOME Files) and says how to use the phone anyway: with fast transfers on, its main storage now works beside the desktop's own phone access. Previewing a photo over 4 MB on a phone no longer leaves the phone unresponsive until it is plugged in again. A phone set to charge only with USB debugging on now shows up and works with fast transfers. A phone that stops responding is reconnected automatically the next time you use it. A phone's Dismount button, which never worked, is now Release: it closes the app's connection so you can unplug the phone or use it elsewhere, and gives it back to GNOME Files if the app took it from there. A released phone stays closed until you open it again yourself, so thumbnails and previews no longer take it back, and releasing no longer waits for them. The Console (source "phone") shows when a phone's File transfer and fast-transfer connections open, fail, drop, are reset or released. On GNOME, opening the phone in the app now takes it over from Files (as if you ejected it there), so it no longer needs to be freed by hand. It never does so while Files is copying to or from the phone.
- Screen readers can read terminals: the terminal's text can be reviewed by character, word and line, and new output is announced when a command finishes (not the command you typed). Preferences › Terminal › Screen reader turns the announcements off, and Terminal › Read Last Output repeats the latest output. Buttons, menus and dialogs are named for screen readers too. The file list is not fully readable yet: moving through files with the arrow keys is not announced; that follows in a later version.
- Diffs can wrap long lines: the Wrap button in the Content pane's toolbar now works for diffs too, side by side and in one column. A wrapped line continues below with a small arrow in the line-number column, both sides of a row stay level, and copying gives back the original line. Preferences › Content › Wrap long lines sets the default for diffs as well.
- Diffs show where the changes are: a narrow strip beside the scroll bar stands for the whole file, with a mark for every change (green added, red removed, yellow changed), the current change outlined, the visible part shaded and, while Find is open, a tick at every match. Click or drag on it to go there. When you scroll past the current change, the change you scrolled to becomes current, so Next Change goes on from where you are.
- Find in a text, code or Markdown preview and in the editor shows where all matches are: a narrow strip beside the scroll bar has a tick for every match, the current one highlighted. Click or drag on it to look there (in the editor the cursor stays where it is).
- The Git pane can be filtered like the Files pane: start typing in it (or use View › Filter Listing) to show only the changes whose path matches, for example `ui`, `*.rs` or `docs/*`. Esc clears it. Checking a whole group or folder only checks what is shown; files you checked earlier stay checked while hidden, and the pane says how many, so a commit never leaves them out by surprise.
- Quitting, closing a terminal pane or closing a workspace tab asks first while a program is still running in a terminal (a build, a server, an editor), just like quitting does for running copies and live syncs; on Linux the program is named. Choose Keep running to stay, or Quit anyway / Close anyway. (Not on Windows yet.)

### Changed

- The default accent colour is blue (#5cb2ff) in both the dark and the light theme, instead of gold and red. Text, outlines and buttons in the accent stay readable in both themes. If you picked an accent colour yourself, it stays as it is; Preferences › Appearance › Accent changes it.
- SFTP servers found on your network now appear in the SFTP pane, after your saved servers, instead of as "Remote Login" entries in the Network folder. The Network folder lists file shares only. The SFTP pane's "Saved servers" list is now called "Servers".
- Synchronize: compare reads both folders at the same time, and within each folder reads several sub-folders at once (8 on a network share, 4 on a local disk), so large and network folders are scanned several times faster. Changing filters, the mode or the direction, or adding an item to the ignore list, updates the list from the last scan in moments instead of reading both folders again. Compare again still reads them anew. After Synchronize now, the list shows what is left straight away (the files that failed, or were not reached when you stopped it) instead of scanning both folders again.
- Whole words in Find now treats `_` and punctuation as word breaks, so `OPTS` is found in `JAVA_OPTS` and `$OPTS`. This applies in previews, large files and Edit mode.
- The Find bar in previews and diffs now looks and works like the editor's: toggle buttons for Aa, W and .*, a "2 of 6" count, arrow buttons and a close button on the right. The editor also shows which match the cursor is on.
- Clicking the Find button in a preview or in the editor while Find is open closes it again.
- A slow or timed-out Devices scan (often a disk spinning up) is no longer reported in Activity; it is written to the console instead. Other Devices errors still show in Activity.
- Preferences › Terminal › Line spacing now goes down to 75 %, for rows tighter than the font's own line height. Letters that reach into the next line stay whole.
- A modified file selected in a Files pane now opens in the preview instead of the diff. Click Diff to compare it, and the following files stay in Diff. A change selected in the Git pane still opens as a diff.
- Git pane: the button that keeps the pane on one repository shows an open lock while it follows the Files panes and a closed lock while it stays on this repository, and its tooltip says which.

### Fixed

- The status bar says "1 item" instead of "1 items", in file panes and in the trash.
- Network: devices that announce themselves over mDNS (most NAS boxes, Macs, Linux machines) now show by name in the Network folder even when their announcements do not arrive: when a firewall blocks them, as Windows does on a network set to Public, or when the Wi-Fi adapter's driver or the router drops them. The app now also asks for them directly, when the Network folder opens and every 30 seconds while it is shown.
- Network: a NAS running Samba (most home NAS boxes) now shows in the Network folder on Windows, also when the Wi-Fi is set to Public. Before, the app asked in a way such a NAS does not answer, and dropped the answer it did give.
- Dialogs move back to the middle of the window when the window changes size (another screen, maximize, restore), and the Activity panel back to its corner.
- The Console lists every failed file of a sync run or file job, first and in full: only the list of copied files is shortened, never the failures. A large job whose items were listed one by one repeats its failures at the end. When the Activity panel shows only the first 100 failures, it says how many more there are and that the Console lists them all.
- The folder chooser (used by Synchronize and other dialogs) lists the drives under This PC on Windows and names them with their labels, such as "Backup (D:)", instead of only "D:".
- Find works in the Source view of a CSV or other table file. It used to say Find is unavailable there.
- Text in a preview, a table, a log, a hex view and the editor no longer runs under the scroll bar on the right, wrapped or not. With Find open, the scroll bar shows again beside the strip of matches instead of being covered by it. A hex view keeps 16 bytes per line in a narrow pane and scrolls sideways.
- The editor scrolls through a file that is one very long line when wrapped, smoothly, however large the line; the scroll bar and the cursor follow inside the line.
- Typing in a terminal while a long command runs (such as a build) no longer fails with "input queue full": what you type waits until the command or shell reads it.
- Greyed-out toolbar buttons (such as Wrap where there is nothing to wrap) show their tooltip again, explaining why they are off.
- Git pane: a folder's checkbox in the Ignored group shows whether the files in it are checked.
- Files larger than 1 GiB show the part around where you are, with the file's own line numbers. Find searches the whole file, and going to a match elsewhere loads the part around it.
- A large text or data file shows its beginning right away while the rest loads.
- Text and data previews show files up to 1 GiB whole instead of the first megabyte, and stay smooth when wrapped. A file with a line too long for one row wraps by itself; once Pretty has laid it out in short lines, it wraps only when Wrap is on. Pretty view now works for files up to 16 MiB.
- Text and data previews no longer cut lines longer than 4,000 characters: such a line is shown whole, over several rows, with its line number on the first row and a dot on the others.
- Find in a preview reaches every match: past the first 10,000, Next and Previous go on through the rest, the count shows the exact total, and the overview strip marks all of them. A match is also found where a very long line is split over rows.
- Copying all text from a preview (Select All, then Copy) copies the whole file. It used to copy only what the preview holds: the first 1 MiB, with lines longer than 4,000 characters cut off. A file over 64 MiB is refused with a message instead of being copied in part.
- In a short Git pane the list of changes no longer runs over Amend and the commit message: the message box gives up lines so two rows of changes stay visible, and the list scrolls in the room it has.
- Dragging a selection in a diff past the right edge of a side scrolls sideways to follow it, and dragging back over the line numbers scrolls back.

## [0.5.0] - 2026-12-11

### Added

- Preferences › Terminal › Line spacing sets how roomy terminal rows are (100–200 %, default 130 %) for every terminal.
- Terminals have a scroll bar on the right edge when there is history: drag the handle or click the track. Scrolling with the mouse wheel or a touchpad is now smooth, line by line and below. Preferences › Terminal sets the scroll speed (50–300 %) and whether quick wheel turns accelerate. The bar is announced to screen readers as "Terminal history".
- Properties can change who owns a file or folder. On Linux and macOS choose the owner and group from a list; a change only an administrator may make is applied with "Apply as administrator…", and the system asks for your password. On SFTP servers choose from the server's users and groups (or type a number the server does not name). On Windows take ownership, give it to Administrators, or type an account name. For a folder you can also apply the change to everything inside it; files only stay or become programs (Execute) if they already were. You are warned before you give away your own ownership.
- Properties shows the owner, the group and who has access for files on network shares (SMB).
- Properties explains, in plain words, what you can do with an item: open it, change it, delete it and change who has access, with the reason when something is not allowed (the Read-only mark, or the item's permissions or security settings). On Windows it also lists who has access (for example "Administrators of this PC: Full control"), whether that comes from the folder above, and the item's attributes (Read-only, Hidden, System, Archive) with what each means. Each kind of right has its own coloured icon (eye: open, pencil: change, bin: delete, key: who has access) so you can see it at a glance.
- Git pane: an Ignore button (and Add to .gitignore when you right-click an unversioned file or folder) adds it to the nearest .gitignore file, creating one in the repository root if there is none, so git stops listing it.
- Details view: point at the Permissions or Attributes header to see what each letter means, and at a cell to have it spelled out (for example "Owner: read, write · Group: read" or "Read-only, Archive").
- Git pane: an Add button (and Add to Git when you right-click an unversioned file or folder) puts new files under version control without staging them, so they move to Changes and you stage them when you are ready.
- Every pane has a maximize button in its header, next to the close button: it shows that pane alone and brings the others back when you click it again (Ctrl+Shift+X does the same).
- Preferences › Appearance › Pane headers › Minimal hides the zoom, maximize, close and back/forward buttons in pane headers, for a calmer look; their shortcuts and menu entries keep working.
- In List view, drag a column edge to make all columns wider or narrower for the folder you are in; double-click the edge to fit the names again.
- Reopen a workspace tab you closed by accident: Ctrl+Alt+W, Workspace › Reopen closed, or right-click a tab or the + button. The last ten closed tabs come back where they were.
- While you drag a workspace tab, a bar shows where it will land.
- Files panes have three views: List (names only, in columns you scroll sideways), Regular (as before) and Details (extra columns such as permissions, owner and group). Switch with View → View mode, with the button at the right of the column header, or with Ctrl+F1, Ctrl+F2 and Ctrl+F3. Each pane keeps its own view, also in saved workspaces; Preferences → Files sets the view new panes start in.
- Details view: right-click the column header to choose from over 50 columns: times, permissions, owner and attributes, image size, photo details (date taken, camera, lens, exposure, aperture, ISO, GPS), music tags (artist, album, track, duration, bitrate) and PDF info (pages, title, author). Drag a column's edge to resize it, double-click it to fit, and click any column to sort by it. Photo, music and PDF details are read from local files in the background. Columns widen to fit their values, and a value that is still too long shows in full when you point at it.
- Git pane: point at a file or folder row and click the folder button at its end to jump to it in the Files pane. Right-click a row to copy its name, its path from the repository root or its full path, and press Ctrl+C to copy the selected file (paste it into a folder, or paste its path as text).
- Text in Chinese, Japanese, Korean and many other scripts now shows in file names and previews when a suitable font is installed on your computer (such as Noto Sans CJK), instead of boxes.

### Changed

- Selecting text in a terminal past its top or bottom edge scrolls faster the further you drag.
- Terminal rows are slightly roomier, and the box, double-line, heavy and block characters that programs such as mc and btop draw now join without gaps at any line spacing and display scaling.
- Properties is shorter: what you can do with an item is shown two by two, and on Windows (and network shares) the list of who has access moved into the panel of the Owner line. Each access rule takes one line (who, what they may do and, for a folder, where it applies), grouped into rules set on the item and rules from the folder above, and a rule Windows stores twice for a folder (once for the folder, once for what is inside) is shown once.
- Properties: click the Permissions line (for example "Permissions rwxr-xr-x (0755)") to open a panel beside the window with the permission checkboxes, the owner and the group.
- Properties shows setuid, setgid and sticky in the permission letters (s, S, t, T), like the Details view.
- Properties counts "1 file" and "1 folder" instead of "1 files" and "1 folders".
- Revert, Reset and Clear buttons show a clearer undo arrow.
- Dialogs center themselves again when the app window changes size, for example after moving it to a smaller screen, instead of staying pushed against an edge.
- Details view on Windows: a folder's read-only flag now shows as C (customized folder). Windows sets it on folders with their own name or icon, such as Pictures and Screenshots; it never made the folder read-only.
- Details view on Windows shows Attributes (read-only, hidden, system, archive) instead of the Permissions column, which Windows files do not have. Panes still on the old default switch over by themselves; Permissions stays available for SFTP folders in the column chooser.
- "Zoom Pane" in the Panes menu is now called "Maximize Pane", so it is no longer confused with zooming a pane's text. The shortcut is still Ctrl+Shift+X.
- The close button in pane headers is larger and easier to hit, and Ctrl+Shift+W now closes the focused pane.
- Pane header icons are drawn in a quieter colour until you point at them.
- Files you drag from the app into another application are copied there; the receiving application no longer moves them by default. Hold Shift while dragging out of the window to move them instead (Linux on Wayland and Windows).
- The Preview pane is now called the Content pane, and the Pane Switcher picks it with C. Ctrl+Shift+P still opens and closes it, and saved workspaces, settings and shortcuts keep working.
- The Content pane's header starts with a label that says what the pane is doing (Editing, Read-only, Compare, Live log, a number of files, Folder or Preview), followed by the file or folder it shows.
- Pane headers name what the pane holds instead of repeating the pane type: a terminal shows its current folder, the Git pane its repository and the Media pane the current track.
- View menu: the submenu with the Content pane's zoom, find, thumbnail, video and log controls is now called "Content Controls", so it is no longer confused with the "Content" entry that opens and closes the pane.

### Fixed

- An archive that was still being opened when you left it now always stops being read, also when you had entered it while a file job was running or the address bar was open.
- Leaving a compressed tar archive (.tar.gz, .tar.xz…) while it is still being opened stops reading it at once, instead of after the next few hundred files or a large file inside it.
- Content pane: choosing a numbered pane in the source list ("Pane 1", "Pane 2") works again; before, the choice was ignored and the pane kept following focus.
- Details view: double-clicking the line after a column fits that column to its values again, as in Regular view; before, the click sorted the column instead.
- Details view: dragging the line between two columns now resizes like Regular view: the line stays under the pointer, the columns on either side give and take width, and Name keeps its size, also when the columns are wider than the pane. The edge between Name and the first column now shows a line too.
- Terminal: a long link that a program such as a chat assistant wrapped onto the next line itself now opens in full when you Ctrl+click it, instead of stopping at the end of the first line.
- Git pane: the diff of a changed file with nothing staged labelled its older side "staged", which read as the newer copy; it now says HEAD.
- On Linux with Wayland, files dragged out of the app (for example onto the desktop) no longer wait until you move the mouse back over the window before they arrive.
- Files dragged in from another application onto a folder now land in that folder, in every view. Before, they always went into the folder the pane showed.
- Files whose names contain a line break or other control character no longer go missing from the listing, and names that are not valid text no longer point at the wrong file. Such files are shown with the odd characters written out (like `\n`), and the app refuses to act on them, explaining that you can rename them from a terminal.
- A file you do not have permission to change (a read-only file, someone else's file, a read-only drive) now opens in the editor as Read-only. Before, it could be edited and saving silently replaced it.
- Switching a file between preview and Edit mode (F4) keeps your place: the editor opens at the line the preview was scrolled to, and the preview comes back where the editor was.

## [0.4.6] - 2026-12-08

### Added

- Preferences → Text: "Wrap long lines" sets the default for previews, like the editor's setting. A pane's own Word Wrap toggle still overrides it.
- Git pane: a file moved or renamed outside git now shows as one renamed row with the path it came from, instead of a deleted file plus a new one. Stage records the move in git, Roll Back moves the file back, and its diff shows only what changed in the move.
- RTF documents preview as formatted documents: headings, bold and italic text, lists, tables laid out as in the document (column widths, merged cells, borders), the letterhead and footer of the first page, links and pictures, in any code page. Pictures load as you scroll to them, and a picture that cannot be shown says why. Source shows the RTF itself. Nothing in a document (objects, linked pictures, field codes) is ever opened or fetched.

### Fixed

- Selecting text in a preview with the mouse keeps following the pointer when it moves fast, leaves the pane or passes empty space, instead of stopping at the last text it touched.
- The editor scrolls sideways when a selection is dragged past its edge, and no longer jumps sideways when you triple-click or click a long line.
- The editor's scroll bar reaches the bottom at the end of the file, keeps scrolling when the pointer leaves the window while dragging, and the last line no longer hides behind the horizontal scroll bar.
- Dragging any scroll bar (editor, preview, lists) keeps scrolling when the pointer leaves the window.
- A preview selection can start on the empty space beside the text, and a triple-click no longer scrolls the preview sideways.
- In the editor, a triple-click selects the whole line, and dragging after a double- or triple-click extends the selection by words or lines, as in the preview.
- Turning word wrap on or off in the editor or a preview keeps the line in the middle of the view in place instead of jumping to the top.
- Renaming a folder selected in the tree no longer fails with "not found", and a pane showing a renamed or moved folder (or a folder inside it) follows it to its new name.

## [0.4.5] - 2026-12-07

### Added

- The Switcher (Ctrl+Shift+Tab): press a letter to open a new pane of that type beside the one you are in (T for a terminal, G for Git, F for files…), even when one is already open, so a second terminal is two keystrokes away. Its right column lists your workspaces: press a number to switch to one, or W to add one. The arrow keys, Enter and the mouse work too.
- Panes → New Pane opens a pane of a chosen type beside the focused one.
- Git pane: switch branches. Click the branch name to search your recent, local and remote branches and switch to one; type a new name to create a branch. Uncommitted changes that fit the other branch come along. If they would be overwritten, the pane names the files and offers to stash them, switch, and put them back; nothing is ever discarded. Files that conflict when your changes come back are listed under a new Conflicts group (and your changes are kept in the stash too) until you resolve and stage them.
- Git pane: while a commit or push runs, you see what is running, for how long, and the latest line git or a hook (tests, linters, signing) printed; everything it prints appears live in the Console. A Cancel button stops it, including anything the hooks started.
- Diff: pictures (PNG, JPEG, WebP, GIF, SVG and more) are compared visually: side by side, with a swipe divider, or as a map of changed pixels. SVGs can switch to the text diff of their source.
- Diff: picture comparison can show a transparency checkerboard behind the pictures, toggled from the mode bar; side by side now draws both pictures at the same zoom.
- Git pane: an Ignored group (folded until you open it) lists the files git ignores, each with the rule that ignores it and where that rule is. Staging an ignored file first explains which rule ignores it and why such files are usually left out, and lets you stage it anyway.
- Terminal: double-click selects a word, triple-click (or double-clicking the selected word again) selects the line. Ctrl+C copies when text is selected; pressing it again, or with nothing selected, sends the interrupt.

### Changed

- Ctrl+Shift+Tab now opens the Switcher instead of going to the previous workspace tab. While you hold Ctrl after Ctrl+Tab, Shift+Tab still steps back; with the left-to-right tab order, Workspace → Previous goes left.
- Diff: photos up to 64 megapixels (and files up to 64 MiB) can be compared; the pixel difference is only worked out when you open the Difference mode, so side by side opens fast.
- In the Git pane a long branch name is shortened instead of pushing the buttons out of view; hover it to see the full name, right-click → Copy branch name to copy it.
- Clicking the folder you are already in, in the tree, now puts the cursor on the folder itself, so the Preview shows the folder instead of a file that was selected in it.
- The Git pane now lists every file inside unversioned folders instead of a single folder row, and each status scan of the tree is logged in the Console's technical details.

### Fixed

- Editor: a mouse selection now starts at the character where you pressed the button, so the first letter is no longer left out (for example at the start of a line).
- Editor: dragging a selection to or past the top or bottom of the editor scrolls it, faster the further out you go, and keeps scrolling while you hold the mouse still.
- Editor: a selection keeps following the mouse after you drag it outside the window and back in.
- Files ignored by your personal git ignore file (such as `~/.config/git/ignore`) now show as ignored in the file list and the Git pane, as they do for git itself, instead of as new files that git then refused to stage.
- Editor: scrolling all the way down stops with the last line at the bottom of the view, instead of scrolling on until it is alone at the top.
- Preview: a selection no longer disappears when you drag it past the edge and the place where it started scrolls out of view (text, code, Markdown and log previews).
- A text selection stays inside the area where you started it: dragging past the top of the preview no longer selects the location bars and pane headers.
- A file open in the editor now reloads when the Git pane rolls it back (or a branch switch changes it), also when it sits in a folder no pane is showing.

## [0.4.4] - 2026-12-04

### Added

- A Git pane (View → Git, Ctrl+Shift+G) like the commit window of an IDE: your changes grouped as Staged, Changes and Unversioned Files, with checkboxes per file or folder, Stage, Unstage and Roll Back buttons, a commit message box, Commit and Commit and Push, and an Amend option that warns when the last commit was already pushed. Selecting a row shows its diff in the Preview, double-clicking reveals it in the file list. It follows the repository of the folder you browse, or stays on one you pin. Everything runs through your own `git`, so hooks, signing and credentials work as in a terminal, and each command is logged in the Console.
- A Console for the curious: the small terminal icon in the status bar (or Ctrl+Shift+J) opens a log of what the app did — every file copied, moved, replaced, skipped, trashed or deleted (live while the job runs, with your answers to "file exists" questions), folder syncs including live sync, and SFTP connections down to the SSH handshake, host key, login and each SFTP request with its timing. Each job's summary names what happened (copied, replaced, skipped…) and the lines inside are colour-labelled. Filter by source, level or text; hide the technical lines with one choice; copy or save the log. Passwords never appear in it.
- Paste the path of a file into the location bar to open its folder with that file selected. Quotes and `file://` around a pasted path are ignored.

### Changed

- Esc in the text editor now returns to the preview (it still closes the find bar first, and asks about unsaved changes).

### Fixed

- Selecting from the first letter of a line in the editor no longer highlights the end of the previous line too.
- The last line of the source view is no longer hidden behind the horizontal scrollbar.
- Dragging the vertical scrollbar in the source view no longer scrolls the text sideways.

## [0.4.3] - 2026-12-02

### Added

- A failed copy, move or delete in the Activity panel now has a Retry button that runs only the items that failed again.
- Comparing two files can swap the sides, so the newer file sits on the right with its additions in green.
- The compare view can save the diff as a .patch file (Save icon in the compare bar), placed next to the compared file.
- CSV tables: select blocks of cells by dragging, Shift+click or Shift+arrows, whole rows by clicking the row numbers, whole columns with Ctrl+click on a header, or everything with Ctrl+A. Copy the selection with Ctrl+C, or from the right-click menu from a "Copy selection as" flyout as CSV, a Markdown table, an HTML table, a Jira or Confluence table, or tab-separated text, with or without column names.

### Changed

- The CSV/table view bars are tidier: compact delimiter and header pickers, icon buttons with tooltips for Record, Regex and Add condition, and grouped sections with separators.
- The compare view names each file above its own column (red for the left, green for the right), and the empty space beside added or removed lines is no longer red. The compare bar now uses clear icon buttons with tooltips, and the file headers are separate cards marked OLD and NEW, with a swap button between them.

### Fixed

- Compare stays switched on when you switch to another workspace and back.
- Text in the compare view can be selected like in a text file (drag, double-click a word, triple-click a line, Shift+click, Ctrl+A; the line numbers select whole lines) and copied with Ctrl+C or the right-click menu.
- The log filter row no longer shows above the compare view.

## [0.4.2] - 2026-12-01

### Changed

- Panes that lose focus are no longer dimmed.
- Dark mode is a little darker and light mode a little whiter.
- Every dialog (About, Licences, Equalizer, Find…) now closes with Esc.
- Thumbnail rows only grow as tall as their own names need, and section headings in the sidebar are slightly spaced out.
- A new look, "Sumi & Washi": a night-indigo dark theme with gold accents, and a warm paper light theme with ink-black text and a vermilion accent.
- Buttons now carry a small drawn icon next to their label, and the main action of a dialog is highlighted.
- Every button now explains what it does when you hover over it.
- Thumbnail tiles show the whole file name, wrapped over several lines; "Compact thumbnail names" in Preferences cuts them to one line again.
- Thumbnail tiles without a preview now show a large colour-coded file-type icon with the extension below it.
- Files show colour-coded icons by type, selected rows are soft ink-wash pills, the active pane has a bold accent stripe while the other pane fades back, and sidebar sections have small-caps headings.
- Sidebar section headings ("Places", "Bookmarks") are larger and easier to read.
- The Activity panel is now uniform: every card has the same width (long names are shortened), a cross in the same corner dismisses it, and one "Clear all" removes all finished jobs, messages and reports while running work continues.

### Fixed

- Copying text from the terminal no longer inserts line breaks where a long line was only wrapped by the window width.
- The editor could crash when keys were typed in quick succession (for example a quote and Enter together) while syntax colouring was still catching up.
- An archive with unsaved changes is now also marked in the folder tree (orange name, a dot and a tooltip with the number of changes), not only in the file list.

## [0.4.0] - 2026-11-27

### Added

- Archives open like folders: press Enter or double-click a zip, tar, tar.gz, tar.bz2, tar.xz, tar.zst or 7z file to see what is inside, preview files and copy them out, also when the archive is on a network share, on an SFTP server or inside another archive. Backspace leaves the archive with the cursor on it. Archives and everything inside them are shown in a shade of your accent colour (a bit lighter in the dark theme, a bit darker in the light theme), and archive files have a small box icon. A single compressed file such as `access.log.gz` opens as a folder holding that file. Its preview stays the log itself. Encrypted zip and 7z archives ask for their password in the pane; it is kept only while the archive is open. To open archives with their application instead, turn off Preferences › Files › "Enter browses inside archives"; the right-click menu always offers both. Changing files inside archives comes later.
- Zip, tar and 7z archives can be changed like folders: copy or move files in, make folders, rename and delete. Nothing is written until you press Save in the bar above the listing; Discard drops the changes, and "Save as copy…" writes the changed archive to another folder. Saving leaves the original untouched until the new archive has been written and checked, refuses to overwrite an archive another program changed meanwhile, keeps encrypted archives encrypted, and copies unchanged zip entries without recompressing them. Split archives stay read-only for now.
- Zip and 7z archives can get a password, a new password or have theirs removed (File › Archive › Set Password…). The new password is typed twice and applied when the archive is saved; zip uses AES-256, and 7z can hide the file names too.
- Encrypted files inside an archive show a small padlock. Previewing one asks for the password right in the preview, and the file appears once it is given. Extracting or opening from an encrypted archive asks for the password first and then carries on by itself. After three wrong passwords in a row it stops asking; choose Forget Password or close the archive to try again.
- RAR archives open like folders when 7-Zip or unrar is installed (or chosen in Preferences › Files › RAR program), including RAR sets split into volumes (`data.part1.rar`, … or `data.rar`, `data.r00`, …) and encrypted RAR files. Without one of those programs, entering a RAR says what to install. RAR files on network shares and SFTP servers are copied to a private temporary folder first.
- ISO disc images open like folders too, with their long names (Rock Ridge or Joliet), also from network shares and SFTP servers and without mounting anything. To have the system mount an ISO instead, use "Open with Default App" in the right-click menu (or turn off Preferences › Files › "Enter browses inside archives").
- Split archives open as one: press Enter on any part of `backup.7z.001`, `.002`, … (any format), or on a zip split into `site.z01`, `site.z02`, …, `site.zip`, and you see the whole archive. Extract Here on any part extracts everything. If a part is missing you are told which one ("Part 4 of backup.7z is missing"). All parts are shown in the archive colour, and later parts show their number in the Type column.
- Split archives (`name.7z.001`, `.002`, … and the same for zip, tar and others) can now be changed and saved: the new parts keep the original part size, the old ones are replaced only once the new ones are complete, and a save that fails leaves them as they were. If a save is interrupted, File › Archive › Restore Previous Version puts the old parts back (or Delete Backup Parts keeps the new ones); the pane offers both. A copy of a split archive is saved as one file. Spanned zips (`.z01`) and RAR sets stay read-only.
- Extract and compress from the right-click menu. On an archive: "Extract Here" puts its contents in a new folder named after it (`site (2)` when `site` exists), "Extract To…" lets you pick the folder. On any selection of files and folders: "Add to name.zip" and "Add to name.7z" create an archive next to it straight away, and "Compress To…" lets you choose the name, the format (zip, 7z, tar.gz, tar.xz, tar.bz2 or tar), the compression level, a password (AES-256 for zip and 7z, with 7z optionally hiding the file names too) and whether to cut the archive into parts of a given size (`name.zip.001`, `.002`, …). Both run as jobs with progress and Cancel, also to and from network shares and SFTP servers.
- Add to an existing archive: right-click files and folders and choose "Add to archive…" to pick a zip, tar or 7z file, or drag them onto an archive file in a listing or in the folder tree. Everything is added in one job, existing names ask whether to replace them, and the archive is saved at the end (or only changed, when it already had unsaved changes). Encrypted archives ask for their password first.
- Join parts: right-click `backup.7z.001` (or any numbered part) and choose "Join Parts" to write one `backup.7z` next to them. A missing part is named, an existing file asks before it is replaced, and the parts are kept. Moving files out of an archive that can be changed removes them from it when you Save; an archive that is read-only (a spanned zip, a RAR or one with backup parts) offers Copy only, and F6 or Shift-drag out of it explains why.
- Right-clicking a file has one Archive submenu: for an archive it holds Browse Inside, Extract Here, Extract To…, Join Parts and Open with Default App, plus the commands of File › Archive (Save, Save as Copy, Discard, Show Changes, passwords, Close Archive) for that archive once you have browsed it; for any file or folder it holds Add to Archive and Compress To….
- An archive with unsaved changes stays visible when you go back to its folder: its name and icon turn orange with a dot, and the tooltip says how many changes are waiting. Show Archive Changes from there opens the list in a window with Save, Save as Copy and Discard.
- Selecting an archive file in the Preview pane shows what is inside without opening it: format, compression methods, number of files and folders, packed and unpacked size, encryption, duplicate names and the top-level entries.
- Archives you open also show in the folder tree, as a folder in that colour, sorted by name among the other folders, with their folders below them. They stay there after you leave them; right-click an archive in the tree and choose "Close Archive" to take it out again (a pane still inside it goes back to the archive's folder). To have every archive file in the tree expand like a folder, turn on Preferences › Files › "Show all archives as folders in the tree".
- Type or paste a path that goes through an archive into the address bar, such as `/home/me/site.zip/www` or `C:\Users\me\backup.7z\docs`, and the pane opens that folder inside the archive, also for archives inside archives. While typing, archive files are suggested like folders and completion continues inside them.
- Folders inside archives are remembered across restarts: workspaces, tabs, history and bookmarks that point into an archive open there again. Archives you have not looked at for ten minutes free their memory (a password you gave is kept until you close the archive).
- Big archives show what has been read so far while they are still opening: a large compressed tar or a RAR read through unrar lists its folders as entries are found (also in the folder tree), with a "Still reading… N entries" note, instead of waiting for the whole archive. 7-Zip prints its RAR listing only at the end, so that case shows "Opening… N s".
- Reading many files from a large `.tar.gz`, `.tar.xz`, `.tar.bz2` or `.tar.zst` is much faster: from the second file on, the archive is unpacked once to a private temporary copy and read from there. Temporary copies of all open archives together (this one, and RAR files from servers) stay under one limit, set in Preferences › Files (4 GB unless you change it), and never take more than 80 % of the free disk space; when a copy does not fit, files are still read, just more slowly. Copies are deleted when the archive is closed.
- Other file types that are really archives, such as comic books (`.cbz`) or e-books (`.epub`), can open like folders too: add them under Preferences › Files › "Also open as archives", for example `cbz=zip, epub=zip`.
- Extracting an archive that claims to unpack to more than 1 GB at over 1000 times its own size now asks first ("This can be a decompression bomb meant to fill the disk. Extract anyway?"). Cancel leaves nothing behind.
- Copies, moves and extractions list the items they leave out, with the reason, in the Activity panel: device files, FIFOs and sockets, links in an archive that point at files outside it, and names no folder can hold. One such item no longer stops the whole job.
- Inside a disc image, a RAR archive or another archive that cannot be changed, New Folder, Rename, Delete, Cut and Paste are greyed out, and hovering them says why ("ISO images are read-only"). They used to stay clickable and fail.
- When a RAR archive cannot be opened because 7-Zip or unrar is missing, the pane now says what to install and offers Try again, Choose program… and Open with Default App. A file whose contents do not match its archive name offers Back and Open with Default App, and an archive nested more than eight archives deep says so in the pane and points you to the archive file to copy out.
- File › Archive › Forget Password drops the passwords you typed for the open archive.
- A workspace tab showing an archive with unsaved changes is marked with a dot, like a tab with unsaved workspace changes.
- Opening a disk image (ISO, IMG, DMG, VHD) from the file manager now takes the pane into it as soon as the system has mounted it, with a short "disc.iso is mounted as …" message. Opening an image that is already mounted goes straight to it instead of mounting it a second time.
- Edit text files right in the Preview pane: press F4 (or the Edit button, or just double-click a text file) to switch the preview to an editor, and F4 or Preview to switch back. It has line numbers, syntax colouring for Rust, TOML, JSON, YAML, Markdown, shell, Python, JavaScript/TypeScript, C/C++, Go, Java, HTML/CSS, XML, SQL and PHP, find and replace (with regular expressions), Go to Line (Ctrl+G), undo and redo, auto-indent, Tab/Shift+Tab to indent, Ctrl+/ to comment lines, Alt+Up/Down to move lines and bracket matching. Very large files (up to 1 GB) open and scroll smoothly, files on network shares and SFTP servers work the same as local ones, and the file's encoding and line endings are kept when you save.
- Edits are saved automatically when you leave the editor: click another pane, switch to another application, open another file or close the pane. Turn this off in Preferences › Editor and you are asked instead. A file that was changed by another program is never overwritten without asking: you choose Reload, Overwrite or Save As. If the file changes on disk while you have no unsaved edits, the editor reloads it in place.
- Preferences › Editor chooses, per kind of file (text, code, markup, settings, logs), whether opening it uses the built-in editor or your external editor, and sets the number of undo steps, line wrapping, line numbers and syntax colouring. Open in External Editor is always in the right-click menu and the editor's toolbar.
- The editor folds code: click the arrow next to a line number, or press Ctrl+Shift+[ and Ctrl+Shift+] to fold and unfold the block at the cursor (Fold All and Unfold All are in the right-click menu). Folded blocks show "… N lines", open again when you search or jump into them, and are remembered with your workspace. Brackets are coloured by how deeply they are nested, and a bracket without a partner shows in red; turn this off in Preferences › Editor.
- The editor has a cleaner look: icon buttons in its toolbar and find bar, more space between lines (adjustable in Preferences › Editor, 100–200 %), comments in italics and line numbers on the editor's own background. Preferences › Editor offers three colour schemes for code, each in a dark and a light version that follow the app's theme: App colours, Warm (soft grey with orange keywords and green strings) and High contrast (at least 7:1 for every colour, for people with low vision). Code in the Preview pane uses the same scheme and the same colouring rules, so a file looks the same when you switch to editing, and large code files show their preview several times faster.
- Preferences › Editor and Preferences › Media list "Opening files" as a tidy table: each kind of file with example extensions, and a two-part switch (Built-in editor | External editor, Media pane | Default app) lined up in one column. Screen readers announce each choice with its row, for example "Video: Media pane".
- One toolbar for every preview and for the editor: Wrap, Find and the Edit/Preview switch always sit at the same place at the right (greyed out where they don't apply), and each view's own tools (Source, Pretty, Diff, zoom, rotation, page controls, Live preview, Go to line…) are icons with tooltips beside them, folding into a menu when the pane is narrow. In logs, Find opens the search and filters; Diff is now a toggle that a second click turns off.
- Scrolling in previews and the editor is smoother, both move the same distance per wheel turn, and their scroll bars are slim handles that widen under the pointer. Preferences › Preview › Scroll speed (50–300 %) sets how far one turn of the wheel goes.
- Live preview: the editor's Live button opens a second Preview pane that shows your unsaved text rendered (Markdown, HTML, SVG, diagrams, tables and more) a moment after you stop typing, without saving. Any Preview pane can also pick an editor from its source menu ("Live: notes.md").

### Changed

- Editing a file now looks clearly different from viewing it: the editor is framed in orange, its header shows an orange "Editing" badge with a pencil, and the status bar has an orange edge. A read-only file shows "Viewing" without the frame.
- Double-clicking a program on this computer (`.exe`, `.msi`, an AppImage…) starts it at once, like Explorer does. Scripts (`.bat`, `.ps1`, `.sh`, `.py`…) and programs on a network share still ask Run, Open or Edit; the setting is now called "Ask before running a script".
- Double-clicking any text file now opens it in the built-in editor (unless that kind is set to the external editor), also files with unusual or no extensions, in plain-text mode when there is no syntax colouring for it. A file that turns out not to be text still opens in its default application.
- Backup copies such as `notes.md.bak-20261123b`, `notes.md.bak`, `notes.md.orig` or `notes.md~` are treated like the file they were made from: they open in the editor with the right colouring, and preview like the original.
- Double-clicking a script asks Run, Open, Edit or Cancel: Edit opens it in the built-in editor without running it (offered only for files the editor can open, not for binaries). "Open as document" is now just "Open".
- Quitting or closing asks one question at most: unsaved workspaces, filled-in PDFs, archives with unsaved changes and work still running are listed together in one prompt with Save, Don't save and Cancel, instead of one prompt after another.

### Fixed

- Close Archive on an archive with unsaved changes now asks whether to save or discard them first (or cancel), instead of failing with a message in Activity.
- While a large archive is still opening, you can open and browse other archives; before, they waited until the first one was done.
- Save as copy of an archive split into parts (`name.7z.001`, …) now writes the copy in parts of the same size, instead of one large file.
- Pressing Enter in the Delete permanently dialog now deletes, as the dialog suggests; before, Enter went to the file list behind it and opened the selected file (an archive was entered instead of deleted). Panes no longer react to keys while any dialog is open.
- The password field of an encrypted archive keeps the keyboard when you click it, so you can type and paste the password, also when two panes (for example a file list and the Preview pane) ask for the same archive at once.
- Older web pages, PHP scripts and other text saved in a Western code page (Windows-1252 or ISO-8859-1) now preview as text with syntax colouring and correct accented letters, instead of as a hex dump.
- The Edit button in the Preview pane now works for tables (CSV, TSV), logs and changed files shown with their Git diff, like F4 already did; it was greyed out there.
- A wrong password for an encrypted 7z archive is now always reported as a wrong password, instead of now and then as a damaged archive.
- Leaving a large archive while it is still being opened (a big `.tar.gz` or RAR set) now really stops reading it, as the pane says; entering it again starts over. An archive opened only by expanding it in the folder tree keeps being read.
- The path above a file list can be selected straight away by dragging over it, also when the drag starts in the empty space after it, and Ctrl+C copies the selected text (not the selected files). A plain click still opens the path for typing.
- In the terminal, Ctrl+click on a web link that wraps onto the next lines now opens the whole link (and underlines every line of it), not just the part on the first line.
- Git colours and marks in the folder tree no longer start blinking after you have browsed or expanded many folders for a while, and the diff in the Preview pane stops flipping on and off with them.
- Selecting text with the mouse (for example in the terminal) no longer stops when the pointer leaves the window; it carries on and resumes when the pointer comes back.
- On Windows, opening or reading a RAR archive no longer flashes a command window.
- Opening a large RAR archive made up of many volumes no longer freezes the window: the pane shows how long it has been opening, and leaving the folder stops it. Big sets are also given more time to be read (up to an hour) instead of failing after two minutes.
- Dropping files on an archive that is open in the folder tree now adds them as unsaved changes (with the Save / Discard bar, and a warning when you close) instead of saving the archive straight away.
- Audio and video inside an archive now play in the Media pane when you double-click them (if Preferences › Media is set to the Media pane) and when you drag them onto it, like the "Play in Media" menu item already did.
- A repository folder now shows the modified marker when a file directly in its root is edited, not only when a file in a subfolder is.
- On Windows, zip archives made from files on an SFTP or SMB server (or re-saved after editing an archive) now keep the files' Unix permissions, such as the executable bit, instead of losing them.
- The folder chooser no longer changes height when the line naming the chosen folder is long; a long path is shortened with an ellipsis and shown in full on hover.
- Copying, moving or extracting symbolic links to a place that cannot hold them (an SMB share, or Windows without Developer Mode or administrator rights) no longer ends with errors: each link is listed as left out with the reason, everything else is copied, and a move keeps those links where they were. On Windows the reason now explains that Developer Mode or administrator rights are needed, instead of "A required privilege is not held by the client".
- Git colours and markers in a file list no longer vanish for a moment when you come back to the window after it has been idle for a while.
- Extracting a hostile archive cannot write outside the new folder: names with `..`, absolute paths and drive letters stay inside it, nothing is written through a link, device files and FIFOs are left out, and setuid/setgid bits are never kept. A file in an archive that turns out larger than its header says stops with an error and leaves no partial file.
- Closing an archive and opening it again reads it afresh instead of showing what it held before.
- Entering a password for an archive that two panes show at once no longer leaves one of them stuck loading.
- When the destination disk fills up, a copy, move or extraction now stops right away with "not enough free space for … free some space or choose another folder" instead of failing on every remaining file.
- On Windows, files from network servers or archives whose names Windows cannot store (such as `a:b`, `CON` or `name.`) are saved as `a_b`, `CON_` and `name_` instead of failing or ending up as a hidden stream of another file.
- Disk images the system mounted, such as an ISO opened with its default application, can now be dismounted from Places › Devices. On Linux they were refused as possibly belonging to VeraCrypt; on Windows they were not listed at all. VeraCrypt volumes are still left to VeraCrypt.
- CSV and TSV tables: with a filter on, row numbers of 1,000 and up are shown in full instead of losing their first digit (",856" instead of "1,856").
- Synchronize Folders (Advanced): after ticking Keep in sync and comparing, the settings summary above the list now says "keep in sync on" instead of "off" while the window waits for you to press Start syncing.

## [0.3.2] - 2026-11-23

### Added

- Click and drag a picture in the Preview pane to move around in it when it is larger than the pane, for example at 100% or zoomed in. The pointer shows a hand while this is possible.
- Hold Ctrl and turn the mouse wheel over a pane to zoom that pane in or out, one step per notch; a trackpad pinch works too. It zooms the pane under the pointer, also when it is not the active one, just like the zoom button in the pane's header.
- CSV and TSV files open as a table in the Preview pane, with a fixed header row, row numbers and columns you can resize. Click a column header to sort (Shift+click adds a second or third column); numbers sort by value. Filter rows by text in all columns or one, optionally as a regular expression, and add conditions such as "greater than" or "is empty" from a column's menu. The Record panel shows the selected row with every value in full, which helps with long descriptions. Copy a cell, a row or the column names, go to a row number, and hide columns you don't need. The delimiter and header row are detected automatically and can be changed in the toolbar. Large files open straight away and keep loading in the background, so files of several gigabytes stay quick, also on network shares and SFTP. The file's text is one click away.

### Changed

- The Signatures panel explains why a signature is broken. A PDF that was merged with other PDFs or re-saved by another program after signing now says so, and shows how much of the current file the signature covers, instead of calling the signature malformed. Broken signatures still show who signed and when, self-signed certificates are marked as such, and the certificate details include its subject and validity period.

### Fixed

- Synchronize Folders: an action you choose for a conflict while "Keep in sync" is on is now carried out by the next pass, instead of being forgotten and the conflict shown again. Your choice also survives Compare again, as long as neither file changes; if one does, the conflict comes back for you to decide.
- Selecting text with the mouse in a Markdown preview or a file's text now scrolls when you drag to the edge, so you can select lines, code blocks and tables that run past the right side of the pane. Hold the pointer past the edge and the view keeps moving; the further out, the faster.
- Terminal panes in a saved workspace reopen in the folder they were in when you saved, on every platform. On Windows the app now also knows when you change folders in a PowerShell or Command Prompt terminal, so splitting or restarting a terminal follows you there too.
- Photos larger than 2048 pixels are sharp at 100% and when zoomed in, instead of an enlarged, blurry copy of the smaller version made for Fit. The full-size picture loads in the background the first time you need it (up to 8192 pixels on the longest side).
- Zooming a pane, terminal or preview all the way out and back in now returns to exactly 100%; before, it could end up at 104%.
- Workspace tabs now reopen in the order you dragged them into; before, they came back in the order they were first saved.
- The Open With window no longer grows taller than the screen on systems with many installed applications; the list scrolls inside the window and the Open and Cancel buttons stay in view.
- The Synchronize Folders window no longer grows past the edge of the app window on small screens or with large text, which could leave its title bar, Minimize and Close out of reach. When the window cannot fit, its contents scroll and the list gets smaller, so the Back, Next and Start buttons stay in view.
- Opening a folder you have no permission to read no longer also adds a "Live refresh is unavailable" error to the Activity panel; the Files pane already says access was denied.

## [0.3.1] - 2026-11-20

### Added

- Files panes have Back and Forward arrows before the path, and the mouse's back and forward buttons work over any Files pane. History lasts until you quit or close the pane.
- PDFs open in the Preview pane: pages scroll continuously, with page numbers and labels, bookmarks, working links, Find, text selection and copy. Pages can fit the width, fit the page or show at 100%, and can be shown as dark pages or in high contrast for easier reading (the file itself is not changed). Password-protected PDFs ask for the password, which is kept only while the document is shown. Folder thumbnails show the first page of PDFs.
- Fill & Sign for PDFs, from the Fill & Sign button at the top right of the pages: large on forms (it shows how many fields they have), on other PDFs a coloured Fill & Sign button at the right end of the preview bar, always visible, so nothing covers the pages. It opens a column of coloured action buttons below it (Signature, Place, Remember, Reset, Save copy, Save as, Replace, Discard), which you can fold away by clicking Fill & Sign again: fill in form fields (text, checkboxes, radio buttons, lists), add a drawn, typed or image signature and place it on a page or in a signature field, or sign digitally with a certificate file (.p12/.pfx). Nothing is written until you save: Save copy puts "… (filled).pdf" or "… (signed).pdf" next to the original, or use Save as or Replace original (refused if the file changed meanwhile). Quitting or closing the pane with unsaved changes asks first. Signatures you make can be remembered on this computer. Forms that rely on scripts (for example calculated totals) suggest using a PDF application.
- Signed PDFs show whether their signatures are intact, changed after signing or broken, with signer, time and reason, in a Signatures panel. The signature state also shows as a square on the pages straight away (green when intact, amber when changed after signing, red when broken); clicking it opens the panel.
- The "Unsaved workspace changes" question has a "Don't ask again" checkbox: tick it and your Save or Don't save answer is used from then on when quitting or closing a tab. Change it back under Preferences › Workspaces › Unsaved changes.

### Changed

- PDFs no longer show the Diff button, which only made sense for text.
- The Preview pane shows the file name in its header (the full path when you hover it), so the bar below has room for the buttons.
- Third-party licences have their own window, Help ▸ Third-party Licences (also reachable from About), so About stays short. The list now includes the fonts and character maps the PDF viewer uses.
- Only changes to a workspace's set-up (panes, splits, sort, column widths, zoom and such) count as unsaved. Going to other folders, selecting files or expanding the tree no longer does: a workspace reopens at the folders you saved it with, unless Auto-save is on.
- Back/forward history is no longer saved with workspaces.

### Fixed

- Stopping a Find Files search that also looks inside files now takes effect at once, instead of finishing the folder it was in first.
- Saved workspaces no longer count as changed right after opening, so quitting without touching anything no longer asks to save them.
- Closing the last tab opens your default workspace again, as intended.
- Synchronize Folders: after resizing the window the list no longer slowly shrinks, and on a small screen the window now fits instead of running off the top and bottom.
- Synchronize Folders (Advanced): pressing Change settings with a row selected no longer makes the window grow off screen; the row's details return when you hide the settings.
- Synchronize Folders: turning on Keep in sync no longer puts a red card in the Activity panel while the window waits for you to press Start syncing. If you minimize the window at that point, the card now says it is waiting for Start syncing instead of looking like an error.
- Synchronize Folders: the Start button of Keep in sync no longer disappears after switching between Guided setup and Advanced, or after pressing Stop syncing; the review said the folders already match even when there were changes.

## [0.3.0] - 2026-11-19

### Added
- Synchronize Folders (File menu, starting from the folder you have highlighted): compare two folders (local, network share or SFTP), review what would be copied or deleted, change any item's action, then synchronize. Choose Update (copy new and newer files), Mirror (make one folder identical to the other) or Two-way (changes go both ways, conflicts are left for you). Deletes that cannot be undone ask for confirmation first. A target folder that does not exist yet is created by the first sync. The window can be minimized to the Activity panel with a status in the status bar (also when you close it while "Keep in sync" is on), and the grid can be sorted by name, size, modified time or action. Profiles can be saved, and "Keep in sync" first compares and asks you to confirm what it will do, then re-compares and applies safe changes while the app is open (conflicts and deletes wait for your review); it can be stopped from the Activity panel, and folders are shown as normal OS paths. A new sync starts in a guided setup that asks a few questions (folders, goal, deleting, comparing, what to ignore, keep in sync) and ends with a review of the changes before anything happens; an Advanced view offers every option at once, and both explain what each button does. Both views show the same choices (changing one updates the other), use the same icons and colors, and have a button to swap the two folders; the guided setup saves the profile on the last step and shows the source and target folders above the list of changes. Deletes that cannot be undone ask in their own warning dialog. While syncing, the window and the Activity panel show the amount done, speed, elapsed and remaining time. In Advanced, "Keep in sync" now ends in "Start syncing" and a "Minimize to Activity panel" button.
- The Browse… chooser has a sidebar with your places, bookmarks, devices, the file system (This PC on Windows), Network and Saved servers for faster browsing; picking a server that is not connected yet opens its sign-in dialog right from the chooser.
- Browse… buttons choose a folder or file from a list (local, network share or SFTP) instead of typing it: on both sync folders, the copy/move destination and the subtitle and playlist dialogs.

### Changed
- Quitting while a copy, move, delete or folder sync is still running asks first ("Keep running" or "Quit anyway"). Closing the window with its close button now asks the same questions as File ▸ Quit, including about unsaved workspaces.
- macOS: the disk image and the app are now signed with an Apple Developer ID and notarized by Apple, so they open without Gatekeeper warnings or quarantine workarounds. The app has a new identifier (`com.filemanagerultra.mac`), so macOS asks once more for folder permissions you granted before; settings are kept.
- The folder chooser is tidier: Up, New folder and a new Show hidden button are icon buttons with tooltips, the path box lines up with them, and the places list runs the full height.
- Synchronize Folders: the action filter in the list is cleared whenever you start a new comparison.
- Synchronize Folders: the Advanced view now matches the guided setup: Save and Synchronize buttons look the same and sit below the list (Synchronize last), and the comparison summary sits in the same always-visible footer with the expand button.
- Synchronize Folders: the "Name and save this sync" card has a large save illustration so it stands out.
- Synchronize Folders: a "Cancel scan" button next to the scanning progress stops a long comparison.
- Synchronize Folders: the action menu of an item explains each choice (Skip, Do nothing and the rest) in a tooltip and offers "Add to ignore list", which adds the file or folder to the sync's ignore list (the "Leave out" step) and compares again.
- Synchronize Folders: the Action column has a filter (funnel icon) to show only items that will be copied either way, deleted on either side or skipped, the Action column shows clear icons (copy either way, delete on either side, skip, no action, identical, conflict) instead of text, with the same icons and labels in its menus, and the table's "Expand" button is now a square icon next to the comparison result.
- The last step of the guided sync setup no longer shows the purple notice; the comparison result (and any permanent-delete warning) now sits in its own bar below the list, where it can't be scrolled out of view.
- The SFTP key file "Browse…" uses the same file chooser as everywhere else; choosers opened from a connect dialog open as separate windows stacked in order.
- The Browse… chooser is smaller and denser, and has a New folder button to create a folder where you are browsing.
- The sync list is now a folder tree: click a folder to fold or unfold it (it shows how many files are inside and what will happen to them), long names are shortened in the middle, hovering a row shows its full path, and clicking a row shows the full left and right paths below the list.
- Folder sync: a folder's menu applies a choice (copy, skip, delete…) to everything inside it, “Expand table” opens the list of changes in a large window (Esc closes it first), and after a comparison the Advanced settings fold into one line (“Change settings” brings them back) so the list gets more room.
- The Advanced folder sync view now follows the same order as the guided setup (folders, goal, deleting, compare by, leave out, keep in sync) on one page, in a window the same size as the guided setup, with Synchronize in the far corner.

### Fixed
- Copying or synchronizing many files to an SFTP server no longer fails part-way with "Invalid file handle" on servers that use binary file handles (such as asyncssh-based ones); every file now arrives.
- A preferences file with one missing or mistyped setting (for example after editing it by hand) no longer resets every setting to its default; only that setting falls back.
- Ctrl+R in a Preview pane no longer shows an "unsupported" error; it refreshes the folder the preview is showing.
- Synchronize Folders now starts from the folder you selected (or the current folder), not the one the cursor happens to rest on.
- The large "Changes" window now fills its whole table, and opening it from the guided setup no longer crashes the app.
- Switching a pane (for example a preview pane restored from an earlier session) to a Files pane no longer pops up an uncancellable connection dialog for a server you are not connected to; it opens the folder selected in the other pane.

## [0.2.4] - 2026-11-16

### Added
- Drive details everywhere: selecting a drive (such as C: in This PC) or any other volume root shows its name, filesystem, capacity, free space and a usage bar in the Preview pane, and Properties of a drive shows the same right away instead of counting every file on it. Properties of any other item shows how much space is free on the drive or server it is on.
- Bookmarks and places on a network share (SMB) or SFTP server open in a Network or SFTP pane of their own (an open one is reused, otherwise one opens beside the current pane), so the Files pane you clicked in keeps its folder and tree. Signing in, when needed, happens for that pane.
- Mermaid diagrams in Markdown: ```` ```mermaid ```` code blocks in the Preview are drawn as diagrams (flowcharts, sequence, class, state, ER, Gantt, pie, journey, timeline, git graph and mind map) in the app's colours, so they follow dark/light and your accent and stay readable. They are drawn offline and redrawn sharp when you zoom. A diagram that cannot be drawn stays a code block with the reason above it. Each diagram has buttons to copy its source, copy it as a picture (to paste into a document or chat), and show its code instead of the drawing. Turn it off in Preferences ▸ Preview ▸ Draw Mermaid diagrams; Preferences ▸ Advanced ▸ Clear diagram cache draws every diagram again.
- Help ▸ About has a cleaner layout and lists the third-party parts that come with their own licence (the reading font and the diagram layout engine); View licence shows the full text.
- Find Files now searches network shares (SMB), by name and by content, like SFTP servers and local folders. Properties now shows the size and number of items of folders on network shares too. In the Network folder or on a server that lists its shares, Find Files tells you to open a share first.

### Changed
- Folder sync has an “Open saved” button next to square Guided setup and Advanced buttons with icons, and the wizard's last step keeps the Start button in the far corner, away from Back.
- The sync wizard has a clear header for each question, outlined folder boxes, the same pattern list as Preferences for “Leave out”, and one fixed size so Back and Next never move between steps.
- Dialogs are roomier and easier to read: larger text, taller buttons and list rows, clearly outlined buttons and input fields, and better contrast in the dark theme. The folder chooser is larger to match.
- Ctrl+Shift+= / Ctrl+Shift+- / Ctrl+Shift+0 now always zoom the whole app, also when a terminal or Preview has focus, so the keys do the same everywhere. To zoom only one terminal or Preview, use the zoom button in its header (a Preview also keeps Ctrl+= / Ctrl+- / Ctrl+0).
- The built-in audio decoder is updated. Damaged or deliberately malformed audio files are handled more safely, MP3 files that only carry old-style (ID3v1) or APE tags now show their title and artist, and some variable-bitrate MP3s report their correct length.
- Drives in This PC are shown as Windows writes them (`C:`, `Data (D:)`), without a trailing slash.
- Paths are shown the way your system writes them, everywhere: on Windows `C:\Users\you`, `\\server\share\folder` and This PC instead of `file:///C:/…`, on Linux and macOS `/home/you`. This covers the location bar, recent locations, Find Files (including Search everywhere), bookmark names, tooltips, Properties, Copy Path and the Copy/Move destination. SFTP folders always read `sftp://user@host/folder`. Any path the app shows can be typed or pasted back; on Windows a `\\server\share` path uses the app's own connection to that server when one is open.

### Fixed
- Playing audio or video no longer makes the app redraw about 30 times a second in the background. A 25 fps video now draws about 25 frames a second, and with the player hidden or the window minimized the app wakes only a few times a second, which saves power on laptops.
- Clicking the folder path in a pane's location bar starts editing it. Before, only a click beside the text worked.
- A new terminal starts where you were working: splitting a terminal opens the new one in that terminal's folder (on Linux even after a `cd`), otherwise it uses the active pane's folder or the last folder you used in any workspace, instead of an old folder the pane once showed. Restart Shell keeps the folder.
- Opening a bookmark (or another saved location) on an SMB share that isn't connected now asks you to sign in and then opens it, instead of failing with "no backend registered for this location".
- Bookmarks of a whole server are no longer named by their raw address (`smb://192.168.0.50/`).

## [0.2.3] - 2026-11-15

### Added
- Every pane has its own zoom: click the zoom button (a magnifying glass with a plus) next to the pane type in the pane's header for zoom in, the percentage (click to reset) and zoom out. Files, Network, SFTP, Trash and Media panes get larger or smaller text and rows (in the Media pane the player buttons, seek bar and playlist too); other panes and the rest of the window keep their size, and the zoom is saved with the workspace. While a pane is zoomed, its button shows the percentage. The button works from the keyboard too (Tab to it, Enter to open, Escape to close), has large click targets and is labelled for screen readers.
- Each terminal has its own zoom (the header zoom button, or Ctrl+Shift+= / Ctrl+Shift+- / Ctrl+Shift+0 while it has focus); other terminals keep their size.
- Ctrl+Tab and Ctrl+Shift+Tab switch between workspace tabs, also from a terminal. By default the first press returns to the tab you used before; keep Ctrl held and press Tab again to go further back. Preferences > Workspaces can switch to plain left-to-right order instead.
- The status bar shows the playing time (elapsed / total) next to its media controls, so you can see where playback is with the Media pane closed or another workspace in front.
- A diagnostic log for bug reports: turn on Preferences > Advanced > Troubleshooting > Write diagnostic log. Once a second it records the app's memory use (including graphics memory) and what it was doing, such as playing video or opening panes. It never records file names, folder names, server names or passwords. Open log folder (also in the Help menu) shows the logs; each session's log stops at 64 MiB, and the last 20 are kept.
- About shows which build you are running, so test builds can be told apart.

### Changed
- In a terminal, Ctrl+Shift+Tab now switches to the previous workspace tab instead of swapping panes; use the Panes menu to swap panes from a terminal.
- Playing video redraws the window at the video's own frame rate instead of 60 times a second, and not at all while the player is hidden or the window is minimized, which saves power.
- Thumbnails now keep at most 128 MiB in memory by default (was 192 MiB). Change it in Preferences > Advanced > Thumbnails if you browse very large picture folders.
- Loading spinners (folder sizes, previews, searches, jobs) redraw about 15 times a second instead of at the screen's refresh rate, which saves power while something loads.
- While idle the window no longer redraws several times every two seconds while checking for new drives; it redraws only when the check is done.
- Windows: the app's settings folder in `AppData\Roaming` is now called `FileManagerUltra`, the same as its folder in `AppData\Local`. An existing `filemanagerultra` folder is renamed when the app starts; your settings, workspaces and playlists stay.

### Fixed
- Show in Folder (from Find Files or the playlist) no longer fails in a workspace without a Files pane, such as one holding only a terminal; it opens a Files pane beside it.
- Ctrl+Shift+1 now switches to the first workspace tab, like Ctrl+Shift+2 to 9 already did, and Ctrl plus a digit works on keyboard layouts that need Shift for digits.
- Windows: File > Open With… did not open; it now shows Windows' own "How do you want to open this file?" dialog.
- Windows with an NVIDIA graphics card: the app's memory no longer grows while its window is visible (about 1 MB a second while playing video or moving the mouse over it, up to many gigabytes over a long session). The window is now drawn with Direct3D 12 instead of OpenGL, so changing the driver's "Threaded optimization" setting is no longer needed. If Direct3D cannot start (older or basic graphics cards), the app uses OpenGL and says so once; on a computer without a usable graphics card at all it still opens, drawing in software. Preferences > Advanced > Troubleshooting > Renderer switches between Direct3D and OpenGL (after a restart).
- Seeking or restarting a video keeps its picture buffer on the graphics card instead of making a new one each time.

## [0.2.2] - 2026-11-13

### Added
- Camera RAW photos (DNG, CR2, NEF, ARW, ORF, PEF and similar) are shown in Preview and as folder thumbnails, using the preview picture the camera stored inside them. Copy Image copies that picture.
- Pictures in Preview have Rotate left and Rotate right buttons. Only the view turns; the file is not changed, and the next picture starts upright.
- Right-click a playlist row and pick Show in folder to open its folder in a Files pane with the file selected. A playlist folder made from a folder on disk offers Go to folder on disk.
- SVG files are shown as pictures in Preview, including their text, with Fit and 100% and a choice of background behind transparent parts (checkered, white, black or 50% grey, remembered). Turn off Preview in the header to read the SVG source (with Pretty and Wrap). SVG is a new type in Preferences > Preview > File types; existing settings pick it up automatically.
- SVG drawings, including compressed `.svgz` files, show as pictures in folder thumbnails, over the same background.
- Picture-based subtitles from Blu-ray rips (PGS) and DVDs (VobSub) can now be shown in the Media pane. They follow the subtitle Size and Distance from bottom settings; switching them keeps the sound playing.
- Interlaced video, such as DVDs and TV recordings, is deinterlaced automatically, so moving edges no longer show comb lines. This applies to playback, poster frames and thumbnails; other videos are not changed.
- Videos are decoded on the graphics card where possible (VA-API on Linux, Direct3D 11 on Windows, VideoToolbox on macOS), which uses less power and plays large videos more smoothly. If the graphics card cannot decode a video, it plays in software without interruption. Turn it off in Preferences > Media > Playback; the player's menu shows which one is used.
- Preferences can be used with the keyboard alone. Tab moves through the topic list, the topic's settings and Close, and stays inside the window. Up and Down in the topic list, or Ctrl+Tab and Ctrl+Shift+Tab anywhere, switch topics. Choices such as theme, accent colour and density are a single Tab stop whose options you pick with the arrow keys. The focused control is ringed and scrolls into view.
- In Preferences > Preview > File types, the arrow keys work in both lists: Up and Down move through types or patterns; Tab, Shift+Tab, Left and Right switch between the two lists.

### Changed
- Media fullscreen (F, or a double-click on the video) now fills the whole screen instead of only the app window. Leaving it puts the window back as it was.
- Renaming a workspace tab or a bookmark starts with the current name selected, so typing replaces it.
- Dropping a file on the Media player that is already in the playlist no longer adds it a second time: its row is selected and it starts playing (a file that is already playing just keeps playing).
- Text in SVG images inside Markdown documents is now drawn.
- Preferences > Preview > File types is easier to use: pick a type in the list on the left to see its filename patterns on the right, then add (+), remove (−) or edit (pencil, a second click, or F2) them in place. Up and down arrows change which type is checked first. In Preferences, Esc in a text field now leaves the field first instead of closing the window.
- The subtitle Font and Edge style in Preferences > Media are now option rows instead of dropdowns, so every choice is visible at once.

### Fixed
- Closing a workspace, a pane or the Media pane now gives back the memory its pictures, video frames and thumbnails used.
- Playing a video no longer makes the app's memory use grow steadily on Windows: each new frame now reuses the same picture on the graphics card instead of making a new one.
- Photos from phones and cameras are shown upright in Preview, folder thumbnails and Markdown documents, following the orientation the camera stored. Thumbnails made earlier are redrawn.
- Videos filmed upright on a phone no longer play stretched sideways: they are shown upright and tall, as on the phone.
- Arrow keys pressed in Preferences no longer also move the cursor in the file list or folder thumbnails behind it.

### Security
- An SVG (in Preview or as an image in a Markdown document) can no longer make the app read other files from your computer through image references.

## [0.2.1] - 2026-11-12

### Added
- Audio plays faster or slower (0.5× to 3×) without changing pitch, from the Speed menu or the < and > keys, with or without ffmpeg. Each audiobook remembers its own speed; other files share one speed per session.
- Media keys and the system's media controls work with the Media pane: the play/pause, next, previous and stop keys, the GNOME/KDE media widget, the Windows media overlay and macOS Now Playing, with title, artist, album, cover art and position.

### Fixed
- Playing a file while the current item is in a locked playlist folder no longer puts the file inside that folder; it now goes right after it.
- Esc closes the player's right-click menu again, and the arrow keys move through it instead of seeking or changing the volume.
- Videos in a folder (documentary episodes, DVD parts) are no longer treated as an audiobook: earlier episodes are not marked as played, and each video resumes where you stopped it.
- Dropping files or rows on the upper half of a playlist row now puts them above it; before, they always landed below.
- A dropped folder, such as an audiobook or a series, now lands where you drop it in the playlist, as its own playlist folder; before, it was always added at the end.
- Deleting the folder you are looking at (for example from the folder tree) now shows the next highlighted folder, or the parent folder, instead of a "not found" error.
- Splitting a Preview pane now opens a file pane next to it instead of a second preview, and no longer shows the SFTP login when no SFTP pane is open.
- Linux: the `.deb` package now declares what it needs (including the ALSA sound library), so installing it with apt pulls in anything missing instead of failing to start.

## [0.2.0] - 2026-11-12

### Added
- A Media pane that plays local audio and video: a playlist with seeking, volume, mute, shuffle and repeat, a now-playing display with artwork, title and clock, and an Options menu with the equalizer, sleep timer, A-B loop, speed, tracks and gapless playback. Playback can continue after the pane closes or when you switch workspace; starting playback in Preview pauses it.
- Video in Media: sound, seeking, frame-by-frame stepping while paused, speed from 0.5× to 3× with the pitch kept, a choice of audio track, the first frame shown before you press play, a video area you can resize, and fullscreen (F, double-click or the Fullscreen button; Esc leaves; controls hide after 3 seconds). F11 makes the window fullscreen.
- Audio and video files can play inside the file manager on double-click: choose "Play in Media pane" under Preferences → Media → Opening files (separately for audio and video). The first time a media file opens in another app, a short tip offers this once.
- Right-click the player (video, cover or now-playing area) for a menu with play/pause, tracks, subtitles, equalizer, speed, loop, sleep timer, fullscreen and Show in folder.
- Drop files or folders on the player to play them right away, or on the playlist to add them exactly where the line shows; nothing is copied or moved, and folders are added in natural filename order. Added files are selected and scrolled into view. Adding never interrupts what is playing; "Start playing when items are added" in Preferences → Media makes an idle player start.
- Files and Preview offer Play, Play next, Add to queue and Play folder for audio and video. Play inserts after the current item and starts it without discarding the playlist; playing from Preview continues at its current position.
- Play audio and video from SFTP and SMB: the file is downloaded to a private temporary folder first, with progress shown, and removed afterwards.
- Many formats: WMA, Opus, APE, WavPack, AIFF, AC-3, DTS, Matroska audio and more, using ffmpeg when the built-in decoder can't read them.
- DVD disc images (`.iso`) play as one continuous film straight from the image, with no mounting or copying; images that aren't DVD-Video are refused. DVD video (`.VOB`) and Blu-ray/camcorder `.m2ts`/`.mts` files play too, and dropping a DVD folder adds the film's parts in order as one playlist folder named after the disc. Copy-protected discs can't play.
- Subtitles in Media and fullscreen: subtitle files next to the video (such as `movie.en.srt`) are found automatically, and embedded tracks, SRT, WebVTT and ASS/SSA files can be shown. Load another file from the Subtitles menu, and shift subtitles in 0.1 s steps with the menu or the G and H keys. The chosen language carries over to the next video.
- Preferences → Media → Subtitles sets how subtitles look for every format: size, position, font, bold, text colour and opacity, a background box, outline or shadow, and letter and line spacing. Presets such as High contrast and Yellow on black are one click away, and a live preview shows the contrast ratio with a warning when text would be hard to read. Picture-based subtitles (Blu-ray, DVD) are not shown yet.
- Audiobooks: `.m4b` files, files tagged "Audiobook", folders of mp3s under a folder called "Audio Books" or named "Chapter…"/"Part…", and anything you mark with "Treat as audiobook" get Back/Forward skip buttons (15 s / 30 s, adjustable), previous/next chapter, a chapter list, bookmarks, and a seek bar, clock and progress that span the whole book, even across many files. Playing a book or video again continues where you stopped (rewound a few seconds). Rows show a dot for a remembered position and a check mark when played or finished; mark books finished or unfinished from the menu, and clear everything remembered from Preferences.
- Playlist folders: make your own ("New folder" button or right-click menu), drag rows or files onto a folder to add them, drag a row out to ungroup, and rename, delete or lock folders (a padlock stops accidental drops). Adding a folder tree, such as a series of audiobooks, gives each folder with audio its own locked playlist folder named after its path. A folder plays as a playlist inside the playlist, and adding it again or choosing "Resume play" continues where you left off.
- The playlist selects rows like the file list: Shift+arrows, Home/End and Page Up/Down extend the selection, Shift-click and Ctrl-click work the same way, and Delete removes all selected rows.
- Import M3U, M3U8 and PLS playlists, or save the playlist as M3U8. Unsafe links, missing files and unsupported entries are skipped with a message.
- The playlist, playback settings and the current position return after restarting (paused); missing files are skipped with a message.
- Gapless playback between consecutive local tracks (can be switched off), a ten-band equalizer in its own window with built-in and saved presets and an automatic preamp against clipping, an A-B loop, and a sleep timer that fades out before pausing.
- Keyboard controls in Media (Space/K, J/L, arrows, 0–9, Home/End, M, N/P, comma/period, < and >); the Keys menu lists them, and Preview audio and video get the basic transport keys.
- While Media plays (or is paused mid-item), the status bar shows Previous, Play/Pause and Next buttons and a speaker with a volume slider, next to the Activity button.
- Preview plays audio files with Play/Pause, seeking, volume, mute, tags and embedded cover art (autoplay is optional and off by default), and Preview videos now play with sound and synchronized picture. Both use the same controls as the Media pane.
- On Windows, Preferences → Media can download ffmpeg (needed for video): a pinned version, checked against a built-in SHA-256 checksum before it is installed; a copy already on your computer is always used first. When ffmpeg is missing, a dialog offers the download or explains how to install it yourself.
- Find Files: every result has Open, Show in Folder and Copy Path buttons and a right-click menu with Open With, Copy Name and Properties; a running search can be minimised to the Activity panel and keeps going; the last 20 searches are kept under Recent.

### Changed
- The Jobs panel is now called Activity: it holds running jobs, messages, tips, update notices and minimised searches. Each one is a clearly marked card (blue for information, red for errors) with its main action highlighted.
- Find Files moved to Ctrl+F (search the current folder) and Ctrl+Shift+F (search all local drives, skipping system folders such as `/proc`); Alt+F7 is gone. In Preview, Ctrl+F still finds text inside the preview. Log Live tail no longer has a shortcut; use its button or menu.
- Find Files is much faster on local drives (about 9× for name searches and 8× for content searches on a large folder tree) and has a cleaner layout: the name field comes first, results show name, size and folder on two lines, and the window has Minimize and Close buttons.
- Typing in the file listing now opens the quick filter and keeps typing there, instead of jumping to the location bar (use the location bar or Ctrl+L for paths).
- Video in the Preview pane sits in a fixed area (three quarters of the pane), so switching between videos no longer makes the player jump or flicker, and the controls always stay in view.
- Opening a file that is playing in the Preview pane (double-click, Enter or Play) pauses the preview, so it doesn't keep playing alongside the other player.
- In a diff, Previous/Next change and Find bring the result to the middle of the view, and the current change and Find match are clearly outlined. The diff's Find bar uses Previous/Next buttons like the Preview's.
- Show in Folder scrolls the folder so the item sits in the middle of the list.
- Copy and move progress ("Copy 1 item to Videos · 44%") now sits at the right of the status bar, next to the Activity button.

### Fixed
- Git markers in the file list now clear after a commit, including commits made through a pre-commit hook; before, staged files could stay marked as changed.
- Informational messages, such as "Opening … in your default browser", are no longer labelled as errors.
- Selecting another image in the Preview pane sometimes kept showing the previous image, stretched to the new image's shape.
- Widescreen videos stored with non-square pixels (many DVD and broadcast files) are no longer squeezed to 4:3 in Preview.
- A server opened by address in the Network pane (such as `\\192.168.0.5` or `smb://192.168.0.5`) now shows in the folder tree, even when it doesn't announce itself on the network.
- Windows: Go to Path completes folders with backslashes (`C:\Users\Documents\`) instead of mixing in forward slashes.
- Shift+Arrow keyboard selection keeps its starting row instead of sliding after two files.
- Ctrl-clicking an item to deselect it no longer leaves it looking selected.
- Symbolic links that point to folders (such as `bin` -> `usr/bin`) now show in the folder tree.
- Folders no longer get stuck on "Loading…" while a large copy or move is running, and they show new items during the copy instead of only after it.

## [0.1.3] - 2026-11-09

### Changed

- Sorting by name (and type) is now natural: `f2` comes before `f10`, numbers inside names compare by value.

### Fixed

- Ctrl+click (Cmd+click on macOS) now opens links in the terminal pane even when the running program, such as Copilot CLI, captures the mouse. Opening a link shows a short "Opening … in your default browser" message.
- Copying from a program in the Terminal pane that uses its own selection, such as Copilot CLI, now reaches the system clipboard (only from the focused pane).
- Typing a Windows-style network address such as `\\192.168.0.50` or `\\nas\media\Movies` in the path bar now connects to that server over SMB (on Windows this applies in network panes; file panes keep using Windows' own network access).
- Shift-click now adds to the selection: clicking below it extends from its first file, clicking above it extends from its last file, instead of replacing it.
- The window no longer freezes while a sleeping hard disk spins up when a folder on it is open (at start-up or later): the window stays movable and responsive while the folder loads.

## [0.1.2] - 2026-11-08

### Added

- Drag files out of a pane and drop them into Explorer, a browser upload field or a mail/chat window on Windows. Press Escape to cancel.

### Changed

- Errors and warnings no longer appear in the status bar. They open the jobs panel for five seconds (it stays open while the pointer is over it), and a new icon at the bottom right of the status bar reopens it to show recent messages.
- Scrolling with the mouse wheel is faster in the preview panel (thumbnails and documents).

### Fixed

- On Windows, a folder that cannot be watched (for example an inaccessible profile folder) no longer shows a "Live refresh is unavailable" warning; it is simply refreshed periodically.

## [0.1.1] - 2026-11-06

Beta release.

### Added

- Right-click an image (in the file list, a thumbnail or the image preview) and choose **Copy Image** to put the original, full-size picture on the clipboard, ready to paste into a browser or editor. Also in the Edit menu.
- Drag files out of a pane and drop them into a browser (upload fields), chat or mail window on Linux. Works with browsers running natively on Wayland as well as X11, and the app now runs natively on Wayland sessions (set `FM_X11=1` to force XWayland); the window position is no longer restored there. macOS and Windows are not supported yet.
- The Markdown preview shows images (PNG, JPEG, GIF, WebP, BMP, ICO, SVG), including inside tables. Relative images next to the document load automatically; remote (http/https) images load only when you enable "Load remote images in Markdown" in Preferences > Preview.
- The Markdown preview understands the common HTML in READMEs: centered headings and paragraphs, `<br>`, links, sized images, `<picture>` (showing the dark or light image for the current theme) and `<table>` grids. Scripts, styles and unknown tags are never run or shown.

### Fixed

- A pane could be pushed under the status bar when its neighbour's content (such as a thumbnail grid) did not fit.

### Security

- Remote Markdown images are off by default, never contact private or local addresses, and are limited in size and time.

## [0.1.0] - 2026-11-04

First public release (beta).

### Added

- Web links in the terminal open in your browser with Ctrl+click (Cmd+click on macOS).
- Links in the Markdown preview are clickable. Web and mail links open externally; relative links such as `docs/install.md` open the folder in a Files pane and select the file.
- Markdown files can be viewed as source: the "Preview" toolbar button toggles between the rendered document and the highlighted text (also in the View menu).
- Preview source picker numbers the file panes.
- Thumbnail view can be sorted by name, modified date or type. With subfolders included, files are grouped under a heading per subfolder (switchable to one flat list) and folder tiles are no longer shown.

### Changed

- FileManagerUltra is now licensed under the Apache License 2.0 (previously MIT).
- The log filter bar is shown by default when previewing a log.
- The Diff toolbar shows a single "Diff" toggle for every file except Markdown, instead of a Preview/Diff pair whose Preview button did nothing.

### Fixed

- Thumbnail view in the preview no longer lists hidden files and folders while "Show hidden files" is off.
- Toggling hidden files keeps the cursor on the same file instead of jumping to the top.
- Light theme no longer shows dark bars around the panels.
- The whole path bar, not just the text, can be clicked to edit the path.
- Folders created outside the app (for example by `git clone` in a terminal) now appear in the file tree right away, also under tree folders that are not the pane's current folder.
- Restored workspaces show the folder tree from the filesystem root again, instead of starting at the home folder.
- A failed automatic update check no longer shows an error bar at startup; a manual check explains when GitHub is rate limiting requests.

### Removed

- macOS Intel (x64) release builds; Apple has deprecated the platform.

### Documentation

- macOS install notes: clear the quarantine flag on the downloaded `.dmg` (`xattr -d com.apple.quarantine`), as the app is not yet signed or notarized.

[Unreleased]: https://github.com/FileManagerUltra/FileManagerUltra/compare/v0.7.0...HEAD
[0.7.0]: https://github.com/FileManagerUltra/FileManagerUltra/compare/v0.6.1...v0.7.0
[0.6.1]: https://github.com/FileManagerUltra/FileManagerUltra/compare/v0.6.0...v0.6.1
[0.6.0]: https://github.com/FileManagerUltra/FileManagerUltra/compare/v0.5.0...v0.6.0
[0.5.0]: https://github.com/FileManagerUltra/FileManagerUltra/compare/v0.4.6...v0.5.0
[0.4.6]: https://github.com/FileManagerUltra/FileManagerUltra/compare/v0.4.5...v0.4.6
[0.4.5]: https://github.com/FileManagerUltra/FileManagerUltra/compare/v0.4.4...v0.4.5
[0.4.4]: https://github.com/FileManagerUltra/FileManagerUltra/compare/v0.4.3...v0.4.4
[0.4.3]: https://github.com/FileManagerUltra/FileManagerUltra/compare/v0.4.2...v0.4.3
[0.4.2]: https://github.com/FileManagerUltra/FileManagerUltra/compare/v0.4.0...v0.4.2
[0.4.0]: https://github.com/FileManagerUltra/FileManagerUltra/compare/v0.3.2...v0.4.0
[0.3.2]: https://github.com/FileManagerUltra/FileManagerUltra/compare/v0.3.1...v0.3.2
[0.3.1]: https://github.com/FileManagerUltra/FileManagerUltra/compare/v0.3.0...v0.3.1
[0.3.0]: https://github.com/FileManagerUltra/FileManagerUltra/compare/v0.2.4...v0.3.0
[0.2.4]: https://github.com/FileManagerUltra/FileManagerUltra/compare/v0.2.3...v0.2.4
[0.2.3]: https://github.com/FileManagerUltra/FileManagerUltra/compare/v0.2.2...v0.2.3
[0.2.2]: https://github.com/FileManagerUltra/FileManagerUltra/compare/v0.2.1...v0.2.2
[0.2.1]: https://github.com/FileManagerUltra/FileManagerUltra/compare/v0.2.0...v0.2.1
[0.2.0]: https://github.com/FileManagerUltra/FileManagerUltra/compare/v0.1.3...v0.2.0
[0.1.3]: https://github.com/FileManagerUltra/FileManagerUltra/compare/v0.1.2...v0.1.3
[0.1.2]: https://github.com/FileManagerUltra/FileManagerUltra/compare/v0.1.1...v0.1.2
[0.1.1]: https://github.com/FileManagerUltra/FileManagerUltra/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/FileManagerUltra/FileManagerUltra/releases/tag/v0.1.0
