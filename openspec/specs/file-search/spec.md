# file-search Specification

## Purpose
Find files below a folder by name and/or content without blocking the UI.
## Requirements
### Requirement: Find Files searches names and content in the background
`search.open {root?}` (Ctrl+F in a Files pane) SHALL open the Find Files window for the focused folder; `search.open_everywhere` (Ctrl+Shift+F) SHALL open it for the whole computer (`/` on Linux and macOS, every drive on Windows). `search.start {name|content, root?, hidden?}` SHALL walk the tree on background threads: `name` is a substring or a `* ? [a-z]` pattern (alternatives split by `;`), `content` is a case-insensitive text match; at least one is required. Hidden entries are skipped unless asked. `search.stop` cancels; closing the window (`search.close`) cancels too. Results stream in while the walk runs.

#### Scenario: Pattern search
- **WHEN** the user searches `/home/alice` for `*.txt; *.bin`
- **THEN** both matching files are listed with size and folder, and the status shows the number of matches and folders/files searched

#### Scenario: Search everywhere
- **WHEN** the user presses Ctrl+Shift+F and searches for `notes.txt`
- **THEN** every local drive is searched, and kernel or system pseudo-folders such as `/proc`, `/sys` and `/dev` are not entered

### Requirement: Search is bounded and safe
The walker SHALL NOT follow symlinks, SHALL stop at 10 000 results or depth 64, SHALL skip files whose first 8 KiB contain a NUL when matching content, and SHALL read at most 64 MiB per file. Local folders, SFTP servers and SMB shares SHALL be searchable; SFTP and SMB use one walker thread of their own, never a job lane, so a hung server blocks only that search. The Network and Servers folders and an SMB server root (which lists shares, not files) SHALL be refused with a message saying to open a share or server first. Local searches SHALL use at most 8 threads and SHALL NOT read metadata of entries that do not match.

#### Scenario: Symlink loop and binary files
- **WHEN** a tree contains a symlink cycle and binary files and a content search runs
- **THEN** the symlink is not followed and binary files are skipped
- **AND** the search ends once 10 000 results are found

#### Scenario: Search an SMB share
- **WHEN** the user searches `smb://nas/media` for `*.mkv`
- **THEN** matching files in the share and its subfolders are listed, as for an SFTP folder

#### Scenario: Nothing to search
- **WHEN** the user starts a search in the Network folder or at `smb://nas/`
- **THEN** no search starts and the message says to open a share (or server) to search it

### Requirement: Results lead back to the file
Double-clicking a file result SHALL open it with its default application; Show in Files (`file.reveal {uri}`) SHALL navigate the Files pane focused last to the parent and select the item, opening a new Files pane beside the focused pane when the workspace has none; Copy Path SHALL copy its path.

#### Scenario: Show in Files
- **WHEN** the user chooses Show in Files on a result
- **THEN** a Files pane navigates to the parent folder and selects the item

#### Scenario: Show in Files without a Files pane
- **WHEN** the workspace holds only a terminal and the user chooses Show in Files on a result
- **THEN** a new Files pane opens beside the terminal at the parent folder with the item selected, and the terminal stays

### Requirement: Searches run in the background like jobs
A running search SHALL be minimisable to the Activity panel (`search.minimize`), where it shows its query, matches found and folders searched, with buttons to show the window again (`search.restore`) and to stop it. The status bar's job text SHALL include a running search. Minimising SHALL NOT stop or slow the search.

#### Scenario: Minimise and come back
- **WHEN** the user minimises a running search, keeps working and then chooses Show in the Activity panel
- **THEN** the search kept running and the window shows all results found so far

### Requirement: Recent searches can be re-used
The last 20 searches (folder, name, text and hidden setting; newest first, without duplicates) SHALL be remembered across restarts and offered in the Find Files window, where choosing one fills the form and `search.history.run {index}` runs it; `search.history.clear` forgets them. Stored values SHALL be capped like search parameters and SHALL never contain credentials.

#### Scenario: Re-run a search
- **WHEN** the user picks yesterday's `*.pdf` search in `/home/alice/Documents` from Recent
- **THEN** the form is filled with it and the search runs again

### Requirement: Results are actionable in place
Each found item SHALL show Open, Show in Files and Copy Path icon buttons (Show in Files is the target icon) before its name (one line per item, with its Folder, Size and Modified columns), and a right-click menu with Open, Open With…, Show in Files, Copy Path, Copy Name and Properties acting on that item. The window title bar SHALL carry Minimize and Close buttons, and Minimize SHALL be available whether or not a search is running. Show in Files SHALL scroll the Files pane so the item sits in the middle of the list where the folder is long enough.

#### Scenario: Reveal a result
- **WHEN** the user clicks the Show in Files icon on a result deep in a long folder
- **THEN** the Files pane selects the item and scrolls it to the middle of the list

### Requirement: Results sort and filter like a file list
The results SHALL be listed one per line under a column header: Name, Folder, Size and Modified. Clicking Name, Size or Modified (`search.sort {key: "name"|"size"|"modified"|"found", dir?}`) SHALL sort the results by that column with folders first, as in a Files pane (names in natural order); clicking the sorted column again SHALL reverse it, and the header SHALL show the direction with the Files pane's arrow. Until a column is chosen, results stay in the order they were found. A filter field (`search.filter {text}`) SHALL list only the results whose name matches, with the Files pane quick filter's rules (case-insensitive text, `* ? [a-z]`, alternatives split by `;`); the status SHALL then read "M of N matches", and an empty list SHALL say that no results match the filter. Sorting and filtering SHALL work on the results in memory, never search again, and SHALL keep up while a search is still running (a sorted list is re-sorted at most every 300 ms). A new search SHALL keep the sort and clear the filter. A selected result SHALL stay selected when the list is re-sorted. For screen readers, the sortable headers SHALL be buttons named "Sort by Name/Size/Modified" whose description says the current direction, the filter field SHALL be named "Filter results", and each result SHALL be named by its file name with its folder, size and date as description.

#### Scenario: Biggest files first
- **WHEN** a search for `*.mkv` has found 300 files and the user clicks Size twice
- **THEN** the largest file is listed first and the Size header shows a downward arrow

#### Scenario: Narrow the results
- **WHEN** the user types `*2024*` in the filter field
- **THEN** only results with 2024 in their name are listed and the status reads "12 of 300 matches"

### Requirement: The search folder is shown and typed in the system's form
The Find Files folder field SHALL show the search folder in its display form (see `path-display`): Search everywhere shows `This PC` on Windows and `/` on Linux and macOS. `search.start {root}` SHALL accept the same absolute forms as the location bar (display forms, `This PC`, a bare drive such as `D:`, `~`, UNC paths, `smb://` and `sftp://` addresses) and reject relative text with an error.

Typing in the folder field (or pressing Down there) SHALL open the same suggestion list as a Files pane's location bar: the sub-folders of the folder typed so far whose names start with the typed text, then recent locations, taken from folders already read and never blocking (an unread folder is read in the background and the list fills in). Up/Down SHALL move the highlight, Tab SHALL complete to the longest shared start or highlight the next suggestion, Enter or a click SHALL take the highlighted one (a folder keeps the list open on its sub-folders), and Esc SHALL close the list without closing the window; Enter with nothing highlighted starts the search as before.

#### Scenario: Complete the folder
- **WHEN** the user types `/home/alice/Do` in the folder field and presses Enter on the highlighted `/home/alice/Documents/`
- **THEN** the field reads `/home/alice/Documents/`, the list shows its sub-folders, and no search has started

#### Scenario: Search everywhere on Windows
- **WHEN** the user presses Ctrl+Shift+F on Windows
- **THEN** the folder field reads `This PC`, not `file:///`

#### Scenario: Folder field on Windows
- **WHEN** the user opens Find Files in `C:\Users\alice` on Windows
- **THEN** the folder field reads `C:\Users\alice`, and typing `D:` searches the D: drive

#### Scenario: Relative folder text
- **WHEN** `search.start` gets `{"root": "Documents", "name": "x"}`
- **THEN** it returns an error and no search starts

