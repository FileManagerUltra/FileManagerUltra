## ADDED Requirements

### Requirement: Waiting jobs say what they need
A job with set-aside files SHALL show how many need an answer in the status bar and on its Activity entry, both while the other items are copied and after. It SHALL stay one entry with one summary and one undo step for everything it did, and SHALL NOT be dismissable until its files are answered or left alone.

#### Scenario: Count during the copy
- **WHEN** a running copy has set 3 files aside
- **THEN** its Activity entry shows its progress and "3 files need your answer"

#### Scenario: One undo
- **WHEN** a copy finishes after its set-aside files were answered with Keep both, and the user undoes it
- **THEN** the files from before and after the answers are removed in one step
