# path-picker Specification

## Purpose
A non-blocking picker window, driven by commands, for choosing a folder or file on any backend on behalf of another command or dialog.
## Requirements
### Requirement: Path picker
The app SHALL provide a picker window, driven only by `picker.*` commands, that lists a folder of any backend without blocking the UI, lets the user go up, type a location, enter folders and select an entry, and returns the chosen folder or file to the requester identified by a purpose string.

#### Scenario: Choosing a folder
- **WHEN** `picker.open` is dispatched with kind `folder` and the user presses "Choose this folder"
- **THEN** the selected folder (or the folder being viewed when none is selected) is returned and the picker closes

#### Scenario: Choosing a file
- **WHEN** kind is `file` and the user selects a file and presses "Choose file"
- **THEN** that file is returned; accepting with no file or with a folder selected is refused with an actionable message

#### Scenario: Unreadable or vanished folder
- **WHEN** the listed folder cannot be read
- **THEN** the message is shown in the picker and the user can still go up or type another location

#### Scenario: Hostile params
- **WHEN** any `picker.*` command gets malformed params
- **THEN** it returns an error and never panics

#### Scenario: Sync folders
- **WHEN** the picker is opened for the purpose `sync.left` or `sync.right` and accepted
- **THEN** the engine sets that folder on the open sync profile

### Requirement: New folder in the picker
`picker.mkdir` SHALL create a folder in the folder being listed. When the picker chooses a folder, it SHALL open the new folder as soon as it exists, so that "Choose folder" returns it. Until then the picker SHALL say that the folder is being created and SHALL NOT return the parent in its place. The line that says what will be chosen SHALL be announced politely to screen readers when it changes.

#### Scenario: A new folder as sync source or target
- **WHEN** the user creates a folder in the picker opened for `sync.left` or `sync.right` and presses "Choose folder"
- **THEN** the new folder is set on that side

#### Scenario: The user went on
- **WHEN** the user opens or selects another folder before the new folder exists
- **THEN** the picker stays with what the user chose

#### Scenario: The folder cannot be created
- **WHEN** creating the folder fails or is cancelled
- **THEN** the picker stays in the folder it was listing and the error is reported

#### Scenario: Choosing a file
- **WHEN** the picker chooses a file and a folder is created in it
- **THEN** the picker stays in the folder it was listing

### Requirement: Places sidebar
The picker SHALL show a sidebar with Places, Bookmarks, Devices, Computer (File system / This PC; on Windows followed by each drive, named with its label as in the file list, such as "Backup (D:)") and Network (Network, Servers, each saved SFTP server). Empty sections are hidden. The folder list SHALL show an entry's label where it has one, so drives read "Backup (D:)" rather than "D:".

#### Scenario: Drives under This PC
- **WHEN** the picker opens on Windows
- **THEN** Computer lists This PC followed by each drive with its label, and the drive list of This PC shows the same names

#### Scenario: Network is browsable but not choosable
- **WHEN** the user opens Network or Servers
- **THEN** the entries are listed and "Choose folder" is disabled there

#### Scenario: Unconnected server
- **WHEN** the user opens a saved SFTP/SMB server that is not connected
- **THEN** the sign-in popup opens over the picker and, once connected, the picker lists the server

