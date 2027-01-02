## MODIFIED Requirements

### Requirement: Dragging local files out to other applications
When an in-app drag of local files leaves the window with the primary button held, the application SHALL continue it as a native OS drag carrying those files, on Linux (X11 and native Wayland), Windows and macOS, so other applications can receive them. The payload SHALL contain only absolute local paths, capped in count, and SHALL NOT stage, copy or delete any file. The drag SHALL offer the receiver only Copy, so the files stay where they are by default; when Shift is held as the drag leaves the window it SHALL also offer Move (where the platform's drag source supports it: native Wayland, Windows and macOS), and a receiver that moves the files does so itself. A failure SHALL surface as a notice and never as a crash. On platforms without a drag source the application SHALL report that dragging out is not supported.

#### Scenario: Drop files into another Windows application
- **WHEN** the user drags selected local files out of a pane on Windows and releases over a window that accepts file drops
- **THEN** that application receives the files, the files stay where they are, and the status bar reports "Dropped files into another application"

#### Scenario: Cancel the OS drag
- **WHEN** the user presses Escape during the OS drag, or releases over a window that takes no files
- **THEN** nothing is dropped, no failure notice is shown, and the next click in the window works normally

#### Scenario: Unsupported platform
- **WHEN** a drag leaves the window on a platform without a drag source
- **THEN** the application shows a "not supported" notice and does not crash

## ADDED Requirements

### Requirement: Dragging files out of a phone or server
Files on a phone, SFTP or SMB server SHALL be dragged out like local files. Their contents SHALL be read only after the drop, SHALL be offered as Copy only, also with Shift held, and SHALL NOT be removed from the phone or server. The window SHALL stay usable while a receiver that supports it takes the files. Background counts on that phone or server SHALL wait meanwhile. Where the receiver needs files with a path, the application SHALL first copy them to a private temporary folder as a job with progress and Cancel, and SHALL hand over only complete files. Where the receiver names a place for each item (macOS), the application SHALL write it there as such a job, SHALL NOT replace an existing file, and SHALL leave nothing behind of an item that fails or is cancelled. A failure SHALL surface as a notice that names the file.

Folders SHALL be handed over with everything in them, and SHALL be listed only after the drop and without blocking the window. Links and special files inside them SHALL be left out, and a notice SHALL say how many. A folder that cannot be listed completely SHALL fail as a whole.

#### Scenario: Photos from a phone to the desktop
- **WHEN** the user drags three photos from a phone pane and drops them on the desktop
- **THEN** the desktop holds the three photos under their own names, and the phone still has them

#### Scenario: Folder from a phone
- **WHEN** the user drags a folder with photos and subfolders from a phone and drops it on the desktop
- **THEN** the desktop holds the folder with the same photos and subfolders, empty ones too, and the window stayed usable while it was listed

#### Scenario: Drag given up
- **WHEN** the user drags a file from a phone out of the window and presses Escape
- **THEN** nothing was read from the phone and no temporary file is left

#### Scenario: Phone unplugged during the copy
- **WHEN** the phone is unplugged while the dropped files are being copied
- **THEN** a notice names the file that failed, and no partial file is handed over as complete
