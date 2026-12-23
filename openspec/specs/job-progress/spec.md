# job-progress Specification

## Purpose
TBD - created by archiving change dnd-and-file-ops. Update Purpose after archive.
## Requirements
### Requirement: Jobs report progress
Mutating jobs SHALL emit events (`Progress { done, total, current }`, `Conflict`, `Finished(report)`, `Failed(err)`) through the existing job queue, and `Session::poll` SHALL expose running jobs with their latest progress without blocking.

#### Scenario: Progress is monotonic
- **WHEN** a multi-file copy runs
- **THEN** `done` never decreases and ends equal to `total` on success

#### Scenario: Poll never blocks
- **WHEN** a slow backend is mid-copy
- **THEN** `Session::poll` returns immediately with the last known progress

### Requirement: Jobs can be cancelled
`job.cancel` SHALL set the job's cooperative cancel flag; the pipeline SHALL check it between buffers and between items and finish with a cancelled report, leaving no temp files.

#### Scenario: Cancel mid-file
- **WHEN** a large copy is cancelled after some bytes
- **THEN** the temp destination is removed and the job ends `Cancelled`

### Requirement: Finished jobs refresh the view
On completion the engine SHALL invalidate the `DirCache` entries of every touched directory so affected panes re-read once.

#### Scenario: Listing updates after copy
- **WHEN** a copy into the other pane's directory finishes
- **THEN** that pane's listing shows the new items without manual refresh

### Requirement: Activity panel
The app SHALL show running and recently finished jobs (label, progress bar, cancel button, error/report summary) in a panel titled "Activity", using theme tokens in both palettes. The status-bar icon that toggles it SHALL have the tooltip "Activity: jobs and recent messages" and the accessibility label "Activity". User-facing text and docs SHALL call it the Activity panel.

#### Scenario: Visible progress
- **WHEN** a job is running
- **THEN** the status bar shows a count and the Activity panel shows its bar and cancel button

#### Scenario: Failures stay visible
- **WHEN** a job finishes with failed items
- **THEN** the panel keeps the report with per-item errors until dismissed

#### Scenario: New name
- **WHEN** the user hovers the status-bar icon or opens the panel
- **THEN** the tooltip and the panel title say "Activity", and no user-visible text still calls it "Jobs"

### Requirement: Recent messages in the Activity panel
Command failures and warnings SHALL be kept in a bounded log of recent messages shown in the Activity panel, not in the status bar. A new message SHALL open the panel and close it again after 5 seconds unless the pointer is over it or the user opened it explicitly. An always-visible status-bar icon SHALL toggle the panel, and `messages.clear` SHALL empty the log. A message MAY carry up to three actions, each a button label plus a command id with params. Clicking one SHALL dispatch that command through the registry, exactly as a menu item would, and failures SHALL be reported as ordinary messages. Action params SHALL be validated by the command, never trusted because they came from a message.

#### Scenario: A failure appears in the panel
- **WHEN** a command fails
- **THEN** the Activity panel opens with the message and closes by itself after 5 seconds

#### Scenario: Messages stay reachable
- **WHEN** the panel has closed
- **THEN** clicking the status-bar icon shows the recent messages again

#### Scenario: A message with actions
- **WHEN** a message with a "Play in Media pane" action is shown and the user clicks that button
- **THEN** the action's command is dispatched by id and the message's buttons no longer act a second time

### Requirement: Jobs can ask a yes/no question
A running file job MAY park on a yes/no question (such as extracting an archive with a decompression-bomb ratio). The question SHALL be shown as a dialog with Continue and Cancel; answering goes through `job.answer {job, go}`, which is enabled only while a job waits on a question and rejects malformed params. Cancel, Escape, closing the dialog or cancelling the job SHALL answer no, and the job then ends as cancelled.

#### Scenario: Declining a question
- **WHEN** an Extract job asks whether to continue and the user presses Cancel
- **THEN** `job.answer {go: false}` is dispatched, the job ends as Cancelled and nothing it would have written exists

#### Scenario: Left-out items in the Activity panel
- **WHEN** a finished job left items out
- **THEN** its card lists each one as "Left out <path>: <reason>" below any failures

### Requirement: Finished jobs write to the Console
When a file job ends (finished, failed or cancelled) the engine SHALL append a Console entry whose detail lists the outcome of each top-level item (created, moved, trashed, left out) and every failure with its reason, using the job's final report. Progress ticks SHALL NOT be logged.

#### Scenario: Cancelled job
- **WHEN** a large copy is cancelled after two of five files
- **THEN** one `job` entry reports it cancelled with two copied and the rest not started

### Requirement: Suggestions in the Activity panel
The Activity panel SHALL show suggestions from the app (currently the Windows firewall suggestion, `network-browsing`) as cards headed "Suggestion", after update notices and before messages, in the shared card style. A new suggestion SHALL open the panel once; closing the panel SHALL not dismiss it, and the status-bar indicator SHALL read "Suggestion" while one is shown and nothing more important is. Acting on or dismissing a suggestion SHALL remove its card.

#### Scenario: Suggestion appears
- **WHEN** the firewall suggestion appears while no file job runs
- **THEN** the Activity panel opens with the Suggestion card and the status-bar indicator reads "Suggestion"

#### Scenario: Panel closed, suggestion kept
- **WHEN** the user closes the Activity panel without acting on the suggestion
- **THEN** the panel stays closed, and the status-bar icon reopens it with the card still there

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

### Requirement: Waiting jobs say what they need
A job with set-aside files SHALL show how many need an answer in the status bar and on its Activity entry, both while the other items are copied and after. It SHALL stay one entry with one summary and one undo step for everything it did, and SHALL NOT be dismissable until its files are answered or left alone.

#### Scenario: Count during the copy
- **WHEN** a running copy has set 3 files aside
- **THEN** its Activity entry shows its progress and "3 files need your answer"

#### Scenario: One undo
- **WHEN** a copy finishes after its set-aside files were answered with Keep both, and the user undoes it
- **THEN** the files from before and after the answers are removed in one step

