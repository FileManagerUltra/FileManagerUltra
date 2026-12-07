## ADDED Requirements

### Requirement: Opening a new pane of a kind
`pane.open {kind, axis?}` SHALL split the focused pane (`axis`: `"horizontal"` = right, `"vertical"` = down; default horizontal) and give the new pane the requested kind, then focus it. It SHALL accept the same kind names as `pane.kind.set` and SHALL work even when a pane of that kind already exists, except for `media`: when a Media pane exists, it focuses that pane and adds nothing. The new pane SHALL start exactly as a fresh pane switched to that kind with `pane.kind.set` would; a new Files pane opens at the focused pane's local folder, or at home. The menu SHALL offer Panes ▸ New Pane ▸ <kind> for every kind, each dispatching `pane.open`.

#### Scenario: New terminal beside a terminal
- **WHEN** a Terminal pane is focused and `pane.open {"kind":"terminal"}` runs
- **THEN** there are two Terminal panes, the new one on the right is focused, and the first shell is untouched

#### Scenario: Down
- **WHEN** `pane.open {"kind":"git","axis":"vertical"}` runs
- **THEN** a Git pane opens below the focused pane

#### Scenario: Media exists
- **WHEN** a Media pane exists and `pane.open {"kind":"media"}` runs
- **THEN** the pane count is unchanged and the Media pane is focused

#### Scenario: Bad params
- **WHEN** `pane.open` receives non-object params, a missing or unknown `kind`, or an `axis` other than `"horizontal"`/`"vertical"`
- **THEN** it returns an error and the layout is unchanged
