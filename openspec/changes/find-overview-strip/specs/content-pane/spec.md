## ADDED Requirements

### Requirement: Find matches show on an overview strip
While Find is open in a Content pane preview and has matches, the preview SHALL show an overview strip beside its vertical scroll bar, standing for the whole scrollable content, with a thin tick in the text colour at every match (one per pixel row) and a taller tick in the accent colour at the current match, and the visible part shaded. Ticks SHALL sit where each match is drawn (text, code, structured data, Markdown, document sources); in views that draw only the rows in sight, matches out of sight SHALL be placed by the row pitch. A click or drag on the strip SHALL scroll so that spot is centred. With Find closed or without matches the strip SHALL NOT be shown. The strip SHALL expose a name with the number of matches to assistive technologies and show a tooltip.

#### Scenario: Matches spread over a long log
- **WHEN** Find matches lines near the top, middle and end of a long text preview
- **THEN** the strip shows ticks near its top, middle and bottom, the current one in the accent colour

#### Scenario: Find closed
- **WHEN** Find is closed
- **THEN** no strip is shown and the preview keeps its full width
