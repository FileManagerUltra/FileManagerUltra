## ADDED Requirements

### Requirement: Editor Find matches show on an overview strip
While the editor's Find bar is open and has matches, the editor SHALL show an overview strip beside its vertical scroll bar with a tick per match and the current match in the accent colour, following edits, folding and wrapping, with the visible part shaded. A click or drag on the strip SHALL scroll there without moving the caret. With Find closed the strip SHALL NOT be shown. The strip SHALL expose a name with the number of matches to assistive technologies.

#### Scenario: Matches follow edits
- **WHEN** Find is open and the user inserts lines above a match
- **THEN** that match's tick moves down accordingly

#### Scenario: Click to look without losing the caret
- **WHEN** the user clicks the strip near its end
- **THEN** the editor scrolls there and the caret stays where it was
