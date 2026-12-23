## ADDED Requirements

### Requirement: Quitting with unanswered files
Quitting while a job waits for answers SHALL list that job and its number of files in the same prompt as other running work. Quit anyway SHALL leave those files alone, and a move SHALL keep their originals.

#### Scenario: Quit anyway
- **WHEN** a move waits for answers about 2 files and the user chooses Quit anyway
- **THEN** the app quits, both existing files are unchanged and both originals are still at the source
