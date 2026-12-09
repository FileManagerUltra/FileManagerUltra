## ADDED Requirements

### Requirement: Nothing hides from the listing and nothing acts on the wrong path
A file SHALL NOT be left out of a local listing because of its name. A row flagged unusable SHALL have no context menu, SHALL NOT start a drag or accept a drop, SHALL NOT be previewed or have its contents read for columns, and SHALL be left out of the targets of every selection-based command; opening it SHALL put an explanation in the message log, and its tooltip SHALL say that it cannot be opened, copied or changed here and should be renamed from a terminal.

#### Scenario: A selection with an unusable row
- **WHEN** `ok.txt` and a file named with a line break are selected and Copy Path runs
- **THEN** only `ok.txt`'s path is copied

#### Scenario: Opening an unusable row
- **WHEN** the user double-clicks a row whose name is not valid UTF-8
- **THEN** nothing is opened and the message log explains that the name is not valid text
