## ADDED Requirements

### Requirement: App events are announced through a live region
The application SHALL announce, politely and through one live region that is present only while an
assistive technology is connected: a folder being opened (its name and item count, "empty folder",
or the reason it could not be read), a change of the selection (the count, or the name when one item
is selected), the completion or failure of a file job (what was done and how many items, or the
error), and every notice or status message shown to the user. Announcements SHALL be queued by the
engine, merged when they arrive within a short quiet period so a burst is read once, capped in
length, and never repeat one already read. A text SHALL stay in the region for one frame so an
identical later text is spoken again. Preferences › General › Screen reader › "Announce file panel
changes" SHALL turn them off; announcements of errors in dialogs and the terminal's own
announcements are not affected.

#### Scenario: Opening a folder
- **WHEN** a screen-reader user opens a folder with 120 items
- **THEN** "docs, 120 items" is announced once, and "docs, empty folder" for an empty one

#### Scenario: A read failure
- **WHEN** a folder cannot be read
- **THEN** the error message is announced, not only drawn in the listing

#### Scenario: A burst of selection changes
- **WHEN** the user holds Shift+Down and selects 40 items in a second
- **THEN** one announcement "40 selected" follows shortly after the keys stop

#### Scenario: A finished copy
- **WHEN** a copy of 3 items finishes
- **THEN** "Copied 3 items" is announced, and a failed copy announces its error

#### Scenario: Announcements off
- **WHEN** "Announce file panel changes" is off
- **THEN** none of these are announced, and the listing, tree and dialogs are still fully readable

#### Scenario: No screen reader
- **WHEN** no assistive technology is running
- **THEN** no live region is built and no announcement text is formatted for the UI

### Requirement: Dialogs are accessible dialogs
Every dialog SHALL expose a modal `Dialog` role named by its title and described by its message; this
covers confirmations, name prompts, conflicts, destinations, properties, preferences, SFTP and
password prompts.
Every field SHALL be named by its visible caption and every button by its label. A validation or
operation error SHALL be linked to its field (invalid, with the error text) and announced assertively
when it first appears or changes. When a dialog opens, keyboard focus SHALL move to its first field
(or its default button when it has none) and the dialog's title and message SHALL be announced;
when it closes, focus SHALL return to the pane or control that opened it. Tab SHALL stay inside the
dialog.

#### Scenario: Opening New folder
- **WHEN** New folder opens
- **THEN** the screen reader announces "New folder, dialog", focus is in the name field named "Name",
  and Tab cycles through the field, OK and Cancel only

#### Scenario: Invalid name
- **WHEN** the user types a name that is not valid
- **THEN** the field is marked invalid with the reason and the reason is announced once

#### Scenario: Confirming a delete
- **WHEN** Delete asks for confirmation of 3 items
- **THEN** the dialog description says what will be deleted (the count and, for one item, its name)

#### Scenario: Closing
- **WHEN** a dialog closes
- **THEN** focus is back on the pane that was active, and the cursor row is announced
