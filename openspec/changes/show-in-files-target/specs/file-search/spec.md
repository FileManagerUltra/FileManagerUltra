## MODIFIED Requirements

### Requirement: Results lead back to the file
Double-clicking a file result SHALL open it with its default application; Show in Files (`file.reveal {uri}`) SHALL navigate the Files pane focused last to the parent and select the item, opening a new Files pane beside the focused pane when the workspace has none; Copy Path SHALL copy its path.

#### Scenario: Show in Files
- **WHEN** the user chooses Show in Files on a result
- **THEN** a Files pane navigates to the parent folder and selects the item

#### Scenario: Show in Files without a Files pane
- **WHEN** the workspace holds only a terminal and the user chooses Show in Files on a result
- **THEN** a new Files pane opens beside the terminal at the parent folder with the item selected, and the terminal stays

### Requirement: Results are actionable in place
Each found item SHALL show Open, Show in Files and Copy Path icon buttons (Show in Files is the target icon) before its name (one line per item, with its Folder, Size and Modified columns), and a right-click menu with Open, Open With…, Show in Files, Copy Path, Copy Name and Properties acting on that item. The window title bar SHALL carry Minimize and Close buttons, and Minimize SHALL be available whether or not a search is running. Show in Files SHALL scroll the Files pane so the item sits in the middle of the list where the folder is long enough.

#### Scenario: Reveal a result
- **WHEN** the user clicks the Show in Files icon on a result deep in a long folder
- **THEN** the Files pane selects the item and scrolls it to the middle of the list
