## ADDED Requirements

### Requirement: Suggestions in the Activity panel
The Activity panel SHALL show suggestions from the app (currently the Windows firewall suggestion, `network-browsing`) as cards headed "Suggestion", after update notices and before messages, in the shared card style. A new suggestion SHALL open the panel once; closing the panel SHALL not dismiss it, and the status-bar indicator SHALL read "Suggestion" while one is shown and nothing more important is. Acting on or dismissing a suggestion SHALL remove its card.

#### Scenario: Suggestion appears
- **WHEN** the firewall suggestion appears while no file job runs
- **THEN** the Activity panel opens with the Suggestion card and the status-bar indicator reads "Suggestion"

#### Scenario: Panel closed, suggestion kept
- **WHEN** the user closes the Activity panel without acting on the suggestion
- **THEN** the panel stays closed, and the status-bar icon reopens it with the card still there
