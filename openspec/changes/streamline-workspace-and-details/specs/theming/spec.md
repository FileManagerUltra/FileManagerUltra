## ADDED Requirements

### Requirement: Neutral surfaces and distinguishable state
The shell SHALL use neutral charcoal surfaces in dark mode and white listings with pale grey navigation in light mode. Theme tokens SHALL distinguish surfaces with subtle separators, not nested outlines. The user's accent SHALL drive the workspace underline, active pane stripe, focus, links, checked controls, progress and tinted selection. It SHALL NOT recolour file-type icons, syntax, warnings, errors or the dedicated editing indicator. A change of accent SHALL update open panes and dialogs without changing layout or resetting user settings.

#### Scenario: Compare focused and selected panes
- **WHEN** Files, Git and Media each have a selection and focus moves from Files to Git
- **THEN** only Git has the active header stripe, every selection remains identifiable, and the keyboard cursor has a separate focus outline

#### Scenario: Light accent
- **WHEN** a user chooses amber on a white background
- **THEN** foreground variants or contrasting backing surfaces preserve at least 4.5:1 text and icon contrast and 3:1 focus and control boundaries without changing the saved accent

### Requirement: Typography and interaction
The UI SHALL use proportional labels and filenames, tabular digits for aligned numeric columns, and monospace for code, terminals and permission strings. Primary controls SHALL have accessible names, focus indication, keyboard equivalents and explicit checked, selected or expanded state as applicable. A lower-priority icon revealed on hover SHALL also be reachable by keyboard without shifting existing targets. High contrast and larger text SHALL preserve action access.

#### Scenario: Keyboard-only navigation
- **WHEN** a user tabs through a narrow pane with enlarged text
- **THEN** controls do not overlap, focus is visible and no action depends on hover or colour alone

## MODIFIED Requirements

### Requirement: Readable accent text
Custom accent preferences SHALL be saved unchanged. On screen, accent-coloured text and icons SHALL have at least 4.5:1 contrast against normal, panel and hover surfaces in both themes, and focus borders, control boundaries, underlines and stripes at least 3:1; a colour that falls short SHALL be adjusted toward the theme's foreground only as far as needed. Places, Bookmarks and Devices headings SHALL use the normal text colour with visibly heavier or spaced lettering for small-size readability.

#### Scenario: Pale custom accent in the light theme
- **WHEN** the user chooses a pale accent and uses the light theme
- **THEN** accent links and focus borders use a darker readable variant of it
- **AND** the saved accent stays as chosen and is used unadjusted where it is readable, such as in the dark theme
