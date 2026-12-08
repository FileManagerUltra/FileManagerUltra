## ADDED Requirements

### Requirement: Mode label in the header
The header of a Content pane SHALL start with a mode label, an icon and a word, followed by the pane's subject (file name, folder name, or the selected names), with the full path in the tooltip. The mode SHALL follow from the pane's state, checked in this order:

| Mode | When |
|---|---|
| *Editing* | the editor holds the file and takes typing |
| *Read-only* | the editor holds the file but cannot change it (read-only or blocked) |
| *Compare* | the Diff view, Compare With or the picture compare is shown |
| *Live log* | log mode follows the file as it grows |
| *N files* (e.g. *3 files*) | the subject is a multiple selection |
| *Folder* | the subject is a folder (details or thumbnail grid) |
| *Preview* | anything else: a file rendered read-only |

With nothing selected the label is absent and the title reads "Nothing selected". Only *Editing* SHALL be coloured: a filled chip with a pencil in the editing colour, with the pane's editing frame. Every other mode SHALL be a muted chip from theme tokens. The label SHALL only inform; modes are switched with the existing controls (F4, the Preview / Diff buttons, log mode). It SHALL render correctly in dark, light and high-contrast schemes and at every pane zoom; in a narrow pane the subject truncates before the label.

#### Scenario: Preview
- **WHEN** a Content pane shows `README.md` rendered
- **THEN** its header reads *Preview* followed by `README.md`

#### Scenario: Diff
- **WHEN** the Diff view of `git_panel.rs` is shown
- **THEN** the header reads *Compare* followed by `git_panel.rs`

#### Scenario: Folder
- **WHEN** the subject is the folder `Photos` shown as a thumbnail grid
- **THEN** the header reads *Folder* followed by `Photos/`

#### Scenario: Multiple selection
- **WHEN** three files are selected
- **THEN** the header reads *3 files* followed by their names

#### Scenario: Selection wins over folder
- **WHEN** three entries, one of them a folder, are selected
- **THEN** the header reads *3 files*, not *Folder*

#### Scenario: Read-only editor
- **WHEN** the editor holds a file that cannot be changed and a diff exists for it
- **THEN** the header reads *Read-only* in a muted chip, not *Compare*

#### Scenario: Editing wins
- **WHEN** a file with a diff is opened in Edit mode
- **THEN** the header reads *Editing* in the editing colour, not *Compare*
