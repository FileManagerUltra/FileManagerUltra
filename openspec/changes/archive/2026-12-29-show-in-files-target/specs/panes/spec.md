## ADDED Requirements

### Requirement: Target button in the header
Files panes (also SFTP and Network panes), Content panes and Git panes SHALL show a target icon (a crosshair) between the zoom button and the pane type selector that dispatches `pane.reveal` for that pane. It SHALL be at least 24×24 points, keyboard reachable, drawn muted at rest like the other header icons, disabled while a Content pane shows nothing or a Git pane has no row selected, and left out of minimal pane headers and of headers too narrow to hold it beside the title. For screen readers it SHALL be a button named "Show current folder in the tree" in Files panes and "Show in Files" in Content and Git panes. Other pane kinds SHALL NOT show it.

#### Scenario: A narrow pane
- **WHEN** a Content pane is 360 points wide
- **THEN** its header shows no target, nothing overlaps, and Ctrl+Shift+L still works

#### Scenario: Minimal headers
- **WHEN** Pane headers is set to Minimal
- **THEN** no header shows the target and Ctrl+Shift+L still works

### Requirement: The pin has one place
Panes that can be pinned (Content and Git) SHALL show their pin as the first control at the left of their toolbar.

#### Scenario: Git and Content pane
- **WHEN** a Git pane and a Content pane are open
- **THEN** both show their pin at the left end of the row below the header
