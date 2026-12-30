## MODIFIED Requirements

### Requirement: Deletion safeguards
Execution SHALL require explicit confirmation when the plan contains permanent deletes, when everything in one of the folders would be deleted, or when the source scan is empty and the target is not. A share of the items, however large, and a whole subfolder SHALL NOT require it (user decision, 2026-12-30). Auto-apply SHALL never bypass these checks.

A target folder that does not exist SHALL be treated as empty by compare and SHALL be created (with its parents) by the first run that copies into it. A missing source folder (Update, Mirror) or both folders missing SHALL be an error, and the source SHALL never be created.

#### Scenario: Unmounted source
- **WHEN** a mirror source lists zero entries and the target has 1000
- **THEN** the run stops with a confirmation-required result and deletes nothing

#### Scenario: Most of a folder
- **WHEN** 3 of the 4 items in the source of a mirror are deleted and deletes go to the trash
- **THEN** the run deletes those 3 from the target without a question
