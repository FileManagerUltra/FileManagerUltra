## ADDED Requirements

### Requirement: Waiting jobs say what they need
A job with set-aside files SHALL show how many need an answer in the status bar and on its Activity entry, both while the other items are copied and after. It SHALL stay one entry with one summary and one undo step for everything it did, and SHALL NOT be dismissable until its files are answered or left alone.

#### Scenario: Count during the copy
- **WHEN** a running copy has set 3 files aside
- **THEN** its Activity entry shows its progress and "3 files need your answer"

#### Scenario: One undo
- **WHEN** a copy finishes after its set-aside files were answered with Keep both, and the user undoes it
- **THEN** the files from before and after the answers are removed in one step

## MODIFIED Requirements

### Requirement: Job questions wait for open dialogs
A question from a running job (an existing file, a yes/no question or an archive password) SHALL NOT open while another dialog is open, and SHALL open by itself once none is. Until it is answered, the status bar and the job's entry in the Activity panel SHALL say "Waiting for your answer", also to screen readers. Choosing that text SHALL show the question at once. Host-key and sign-in dialogs SHALL NOT wait. The question about set-aside files SHALL offer Later, with a tooltip that says how to come back to it; Later, Escape and closing the window SHALL hide it without an answer, keep the answers already given and return the keyboard to the panes. It SHALL then open again only when the user asks for it.

#### Scenario: Question while Preferences is open
- **WHEN** a copy finds an existing file while Preferences is open and the user presses Esc
- **THEN** Preferences closes, the copy is not cancelled, and "File exists" opens

#### Scenario: Show it now
- **WHEN** a question is waiting behind an open dialog and the user clicks "Waiting for your answer"
- **THEN** the question opens on top of that dialog

#### Scenario: Nothing is waiting
- **WHEN** the command that shows a waiting question runs while no job waits
- **THEN** it returns an error and nothing changes

#### Scenario: Answer later
- **WHEN** a copy asks about the second of three existing files and the user chooses Later
- **THEN** the question closes, no file is written, keys reach the panes again, and the status bar says 2 files wait

#### Scenario: Back to the question
- **WHEN** the user then clicks "Waiting for your answer"
- **THEN** the question opens at "2 of 3"
