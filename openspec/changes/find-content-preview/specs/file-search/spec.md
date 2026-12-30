## ADDED Requirements

### Requirement: Text searches show the number of matches
A search with text in Containing SHALL list one row per matching file with a Matches column, sortable like the other columns, giving the number of matches that do not overlap. Counting SHALL stop at 1000 per file or at the 64 MiB read limit, and the number SHALL then end in "+". A search without text SHALL NOT have the column. For screen readers the number SHALL be part of the row's description.

#### Scenario: Several matches in one file
- **WHEN** the user searches for `code` and a file has it on lines 11 and 53 and twice on line 69
- **THEN** the file is listed once with 4 in Matches

#### Scenario: Most matches first
- **WHEN** the user clicks Matches until its arrow points down
- **THEN** the file with the most matches is on top and the selected file stays selected

#### Scenario: Name search
- **WHEN** the user searches for `*.pdf` without text
- **THEN** the list has Name, Folder, Size and Modified as before, and there is no preview

### Requirement: Preview of the selected file
In a text search Find Files SHALL show the selected file below the list, with line numbers and code colours, scrolled to its first match, with all matches marked and the current one set apart by more than colour. Its heading SHALL give the file's name, folder and the current match ("2 of 14"), with Previous and Next, which go round within the file. Loading SHALL never block the window or a job lane, and only the latest selection SHALL be shown. A file that cannot be shown SHALL give the reason in the preview, and one shown in part SHALL say so. File text SHALL be shown as plain text and SHALL never be logged. The border between list and preview SHALL be adjustable and the preview SHALL be hideable; both SHALL be remembered. Where the room is too low, the preview SHALL be left out before the list or the buttons.

#### Scenario: Step through the matches
- **WHEN** a file with 4 matches is selected and the user chooses Next twice
- **THEN** the third match is marked as current and in view, and the heading reads "3 of 4"

#### Scenario: Quick selection
- **WHEN** the user presses Down three times quickly in the list
- **THEN** the preview ends on the third file and never returns to an earlier one

#### Scenario: Slow server
- **WHEN** the selected file is on a server that does not answer
- **THEN** the preview shows that it is loading, and the list, the search and file jobs keep working

#### Scenario: File deleted after the search
- **WHEN** the user selects a file that no longer exists
- **THEN** the preview says so and the other rows still work

### Requirement: Open a match in a Content pane
Find Files SHALL offer Open in Content for the selected file, below the list and in its right-click menu. It SHALL show the file in the Files pane and in the Content pane that follows it, or in a new one beside it when there is none. After a text search Find SHALL be open there with the searched text and with the match of the preview as the current one, without taking the keyboard from Find Files. It SHALL accept only results of the search. Folders SHALL NOT offer it.

#### Scenario: Third match
- **WHEN** the preview is on the third of 4 matches and the user chooses Open in Content
- **THEN** a Content pane shows the file with the third match current and in view, and its Find says so

#### Scenario: Used again
- **WHEN** the user chooses it for another result
- **THEN** the same Content pane shows that file
