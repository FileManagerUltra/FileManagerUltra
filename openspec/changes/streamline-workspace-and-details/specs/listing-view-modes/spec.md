## MODIFIED Requirements

### Requirement: Each Files pane has a view mode
Every Files pane SHALL persist List, Regular, Details or Thumbnails independently, including in named workspaces. New panes and pre-mode layouts SHALL use the default preference. Switching SHALL reuse current directory data without re-reading it, preserve sort, selection and focused entry where representable, and keep the cursor visible. Only requested recursion may require an additional walk. When leaving a recursive gallery, descendant-only selections SHALL NOT become targets of commands in the root listing. Keep them as transient gallery state until the root or selection changes.

#### Scenario: Old state files load in the default mode
- **WHEN** a layout predates view modes and the default is Regular
- **THEN** restored Files panes use Regular

#### Scenario: Switching keeps the selection and focus
- **WHEN** three entries are selected with the cursor on the 150th entry and the user switches from Regular to List or non-recursive Thumbnails
- **THEN** selection and cursor remain visible at the same entries without a directory job

#### Scenario: Saved workspaces keep each pane's mode
- **WHEN** a user saves a List pane beside a Thumbnails pane and changes the preference before restoring
- **THEN** both modes restore as saved

### Requirement: The default view mode is a preference
Preferences > Files SHALL offer List, Regular, Details and Thumbnails through `prefs.listing.view {mode}` accepting `list`, `regular`, `details`, `thumbnails`. Regular SHALL remain the factory and unknown-on-disk fallback. Invalid commands SHALL return `Err` without mutation. Preference changes SHALL affect only subsequently created panes.

#### Scenario: New panes follow the preference
- **WHEN** the default becomes Thumbnails and the user creates another Files pane
- **THEN** only the new pane adopts Thumbnails

#### Scenario: Bad preference params
- **WHEN** the mode is `grid`
- **THEN** the command fails without changing the preference

### Requirement: View mode commands, menu flyout and shortcuts
`view.mode.list`, `view.mode.regular`, `view.mode.details`, `view.mode.thumbnails` and `view.mode.cycle` SHALL accept `{pane?}`, default to focused Files and reject invalid parameters or unsupported pane kinds without mutation. The View > View mode radio group SHALL mark the active mode and show bound shortcuts, followed by Next view mode. Cycle order SHALL be List, Regular, Details, Thumbnails, List. Retain Ctrl+F1/F2/F3 for the first three; Thumbnails and cycle SHALL be bindable without stealing existing bindings.

#### Scenario: Choose from the flyout
- **WHEN** Thumbnails is chosen
- **THEN** that pane changes and the flyout marks Thumbnails

#### Scenario: Shortcut in a Files pane
- **WHEN** Ctrl+F1 is pressed in Thumbnails
- **THEN** the pane switches to List

#### Scenario: Flyout with a terminal focused
- **WHEN** a terminal is focused
- **THEN** the flyout is disabled

#### Scenario: Bad params
- **WHEN** an invalid pane ID is dispatched
- **THEN** an error is returned and all panes keep their mode

### Requirement: A header toggle button cycles the mode
Each Files pane in use (active, or its header hovered or reached by keyboard) SHALL show exactly one keyboard-accessible view-mode button in every mode: in the pane header, among the icons at its right end, or at the right end of the listing header where the pane header is too narrow or Minimal. Its main action SHALL cycle that pane on click, Enter or Space, updating its icon immediately. A separate dropdown affordance SHALL select directly and offer Density. The tooltip SHALL identify current and next modes and shortcuts. Use theme tokens including high contrast.

#### Scenario: Click the toggle in Regular
- **WHEN** the user cycles Regular
- **THEN** the pane shows Details

#### Scenario: One view button
- **WHEN** a Files pane with Full headers is made narrower until the view button no longer fits in its header
- **THEN** the button appears in the listing header instead, and never in both

#### Scenario: Click the toggle in Details
- **WHEN** the user cycles Details twice
- **THEN** the first click shows Thumbnails and the second List

## ADDED Requirements

### Requirement: Pane density override
Each Files pane SHALL offer Inherit, Compact, Standard and Comfortable with Inherit as the backward-compatible default. Target unscaled row heights are 22, 28 and 36 logical points, increased as needed for font metrics, line spacing and accessible controls. Persist overrides per pane. Density SHALL NOT change thumbnail resolution or sibling layouts.

#### Scenario: Pane override
- **WHEN** the left pane is Compact, the right inherits and global density changes
- **THEN** only the right pane follows the new density and both keep their focused entry in view
