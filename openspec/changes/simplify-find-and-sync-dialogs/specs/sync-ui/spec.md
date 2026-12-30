## ADDED Requirements

### Requirement: Guided setup navigation
Synchronize Folders SHALL expose Guided setup and Advanced as mode tabs with a separate Open saved action. Guided setup SHALL show a numbered list of seven steps with the current step identified by name and number. The form SHALL stack both labelled paths, each with Browse, with Swap folders between them. Back and destination-labelled Next SHALL respect existing validation. Navigation SHALL NOT initiate synchronization or bypass confirmation.

#### Scenario: Edit folder pair
- **WHEN** the user swaps two distinct paths, advances to Goal and returns with Back
- **THEN** both paths retain their swapped positions and Folders is current

#### Scenario: Invalid input
- **WHEN** a required folder is blank
- **THEN** the user cannot advance past Folders via Next or the step list

#### Scenario: Narrow window
- **WHEN** the step list would crowd out the form
- **THEN** a compact step number, total and title replace it and navigation remains reachable

### Requirement: Folders kept in sync are recognisable in Jobs
A sync that is kept going SHALL have its own mark in Jobs: two arrows that turn slowly, and faster while it compares or copies. While changes wait for the user's approval it SHALL have the waiting mark instead. The words SHALL say the same.

#### Scenario: Nothing to do
- **WHEN** two folders are kept in sync and match
- **THEN** Jobs shows the turning arrows and "Up to date"
