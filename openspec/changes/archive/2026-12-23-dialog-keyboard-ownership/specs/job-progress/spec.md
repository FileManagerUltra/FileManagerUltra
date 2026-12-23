## ADDED Requirements

### Requirement: Job questions wait for open dialogs
A question from a running job (an existing file, a yes/no question or an archive password) SHALL NOT open while another dialog is open, and SHALL open by itself once none is. Until it is answered, the status bar and the job's entry in the Activity panel SHALL say "Waiting for your answer", also to screen readers. Choosing that text SHALL show the question at once. Host-key and sign-in dialogs SHALL NOT wait.

#### Scenario: Question while Preferences is open
- **WHEN** a copy finds an existing file while Preferences is open and the user presses Esc
- **THEN** Preferences closes, the copy is not cancelled, and "File exists" opens

#### Scenario: Show it now
- **WHEN** a question is waiting behind an open dialog and the user clicks "Waiting for your answer"
- **THEN** the question opens on top of that dialog

#### Scenario: Nothing is waiting
- **WHEN** the command that shows a waiting question runs while no job waits
- **THEN** it returns an error and nothing changes
