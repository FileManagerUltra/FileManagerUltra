## ADDED Requirements

### Requirement: Attributes column marks customized folders
The Attributes column SHALL show a folder's read-only flag as `C` (customized folder) instead of `R`, and its tooltip SHALL say the folder itself is not read-only. Sorting SHALL still use the raw attribute bits.

#### Scenario: Screenshots folder
- **WHEN** a Windows folder with the read-only flag and no other flags is listed
- **THEN** its Attributes cell reads `C---` and the tooltip says it is a customized folder whose contents can still be changed
