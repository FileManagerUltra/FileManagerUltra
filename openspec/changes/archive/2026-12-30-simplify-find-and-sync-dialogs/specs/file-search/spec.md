## MODIFIED Requirements

### Requirement: Results are actionable in place
Find Files SHALL show Name, Folder, Size and Modified with one row per result, without repeated action buttons. A single keyboard-accessible footer SHALL offer Open, Show in Files (target icon) and Copy Path for the selected result. Selection SHALL follow the result address through sorting and incoming matches, clear on a new search and never enable actions for a result absent from the filtered list. Right-click SHALL offer Open, Open With…, Show in Files, Copy Path, Copy Name and Properties for the clicked item. The title bar SHALL offer Minimize and Close even during search. Show in Files SHALL center the revealed item where the folder is long enough.

#### Scenario: Reveal a result
- **WHEN** the user selects a result deep in a long folder, re-sorts and invokes Show in Files
- **THEN** the Files pane selects that same item and scrolls it to the middle of the list

#### Scenario: No matching selection
- **WHEN** no result is selected or a filter excludes the selected result
- **THEN** all three footer actions are disabled and dispatch nothing

#### Scenario: Different context target
- **WHEN** the user selects one result and chooses Copy Path from another result's context menu
- **THEN** the clipboard receives the second result's path
