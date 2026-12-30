## MODIFIED Requirements

### Requirement: Saved profiles
A sync profile SHALL store: name, left and right URIs, mode, comparison method and tolerance, filters, symlink policy, attribute policy, delete policy, conflict rule, watch settings. Profiles SHALL be created, saved, renamed, duplicated and deleted through `sync.profile.*` commands and persisted in preferences.

#### Scenario: Round trip
- **WHEN** a profile is saved and the app restarts
- **THEN** the profile loads with identical settings

#### Scenario: Unknown fields
- **WHEN** a profile file contains unknown or missing fields
- **THEN** it loads with defaults for the missing ones and does not crash

### Requirement: Auto-apply is conservative
Auto-apply SHALL execute only a plan with no open conflicts, no permanent deletes and no tripped deletion safeguard; otherwise it SHALL keep the plan for review, say once that approval is needed (not as an error) and go on watching. When it starts to wait, Synchronize Folders SHALL open on Review for that sync, unless another sync is open in it; closed again, it SHALL NOT open for the same wait. While it waits, Review SHALL start with "Action required" and give the reason, with the number of items that would be deleted, and offer Apply changes, which SHALL ask the same question about deletes as any other run; the entry in Jobs SHALL give the reason and lead to Review. An open question about deletes SHALL close when a new compare changes what it was about. A conflict the user chose an action for (`sync.set_action`, including Skip) is no longer open. Such a choice SHALL be remembered for the sync, with both sides' kind, size and modified time, and applied again by every later compare (a Keep in sync pass or Compare again) while both sides are unchanged; when either side changes the choice SHALL lapse and the conflict SHALL be open again. Choices are forgotten when the folders, mode or filters change. Choosing an action while keeping in sync SHALL start a pass after the usual quiet time.

#### Scenario: A conflict decided while keeping in sync
- **WHEN** keeping in sync holds back a conflict and the user sets its action to copy to the right
- **THEN** the next pass applies the copy, and if the file changes on either side first, the conflict is shown for review again

#### Scenario: Conflict appears
- **WHEN** a watched change creates a conflict
- **THEN** nothing is auto-applied and the profile shows a pending-review state

#### Scenario: Everything seems gone
- **WHEN** the source of a mirror kept in sync turns up empty
- **THEN** nothing is deleted, Review says that ALL items in the target would be deleted, with their number, and asks to check the folders, and after Apply changes and the confirmation it is deleted and the folders stay in sync
