## ADDED Requirements

### Requirement: Selection inspector
Content SHALL follow its linked Files pane unless pinned, retaining existing pin and editor safeguards. For a single file it SHALL offer Preview and Information with a compact type, size and available dimensions line. Information SHALL show read-only properties, timestamps, access and available type-specific metadata. Folder selections, including `.`, SHALL show a folder summary rather than a thumbnail browser. Multiple items SHALL offer a combined summary without removing existing multi-file preview actions. A selected volume SHALL show capacity and usage when known.

#### Scenario: Browse without changing the gallery root
- **WHEN** a user selects a nested image in Files
- **THEN** the linked preview shows that file, its relative folder and Show in Files, while a separately pinned inspector stays unchanged

#### Scenario: Mixed selection
- **WHEN** a folder and individual files are selected
- **THEN** the inspector identifies the selection count, distinguishes pending totals from final values and does not double-count explicitly selected descendants of a selected folder

### Requirement: Shared folder analysis
Content and Properties SHALL share compatible in-flight and cached summary data without sharing selection state. The key SHALL distinguish location and backend, hidden policy, scope and counting rules. Keep existing bounds, freshness labels, explicit refresh, mount exclusions and symlink accounting. Include subfolders in an inspector SHALL control summary scope only. Totals SHALL distinguish files, folders, other entries and bytes. The sortable subfolder table SHALL include proportional bars, readable sizes and counts. File statistics SHALL expose average, largest, newest and oldest with paths and reveal actions. File types SHALL group counts and bytes. Selecting a subfolder for inspection SHALL NOT change the linked Files location until an explicit navigation action.

#### Scenario: Shared scan with two consumers
- **WHEN** Properties requests the same recursive summary as an active Content scan and Content then follows another folder
- **THEN** the first scan continues for Properties without duplicate work and its result cannot replace the new preview

#### Scenario: Incomplete scan
- **WHEN** a folder is unreadable or a scan is stopped
- **THEN** the summary identifies the incomplete scope and offers a retry instead of reporting an empty folder
