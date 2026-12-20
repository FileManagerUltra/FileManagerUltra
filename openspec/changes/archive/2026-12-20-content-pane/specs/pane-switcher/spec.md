## MODIFIED Requirements

### Requirement: Pane type list
The switcher SHALL list every pane kind offered by the pane kind selector, in this order and with these letters: Files `F`, Terminal `T`, Content `C`, SFTP `S`, Network `N`, Trash `B`, Media `M`, Git `G`. Each row SHALL show its letter, the kind's icon and its label. A kind that already has a pane in the current workspace SHALL show a marker. Below the list, the folder of the focused pane SHALL be shown. Colours come from theme tokens, and the popup SHALL render correctly in dark and light and at every UI zoom.

#### Scenario: Rows and markers
- **WHEN** the workspace has a Files pane and a Terminal pane and the switcher opens
- **THEN** it shows eight rows with letters F, T, C, S, N, B, M, G, and only Files and Terminal carry the marker
