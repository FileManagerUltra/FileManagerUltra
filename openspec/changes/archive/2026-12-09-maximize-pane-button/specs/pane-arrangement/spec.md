## REMOVED Requirements

### Requirement: Zoom
**Reason**: Renamed to Maximize to avoid confusion with the pane's text zoom.
**Migration**: Use `pane.maximize` (same shortcut, Ctrl+Shift+X).

## ADDED Requirements

### Requirement: Maximize
`pane.maximize {pane?}` SHALL toggle showing only one pane at full size: the given `pane`, which is focused first, or the focused pane. Other panes keep their state and running terminals. Closing or moving the maximized pane, or focusing another pane, ends it. Every pane header, whatever the pane type, SHALL show a maximize/restore button between the pane type picker and the close button that runs `pane.maximize` for its pane; it is hidden while there is only one pane, its icon changes while the pane is maximized, and it is a toggle button named "Maximize pane" whose pressed state says whether the pane is maximized. Sessions saved before the rename SHALL keep their maximized pane.

#### Scenario: Maximize and restore
- **WHEN** `pane.maximize` runs twice
- **THEN** the layout is identical to before and no terminal was restarted

#### Scenario: Header button on an unfocused pane
- **WHEN** two panes are open, the left one is focused and the user clicks the right pane's maximize button
- **THEN** the right pane is focused and shown alone, and its button shows as pressed with the restore icon

#### Scenario: One pane
- **WHEN** only one pane is open
- **THEN** its header has no maximize button and `pane.maximize` returns an error
