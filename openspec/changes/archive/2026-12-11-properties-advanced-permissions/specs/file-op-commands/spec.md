## ADDED Requirements

### Requirement: Properties Advanced panel
Clicking the Permissions row in Properties (one full-width button showing the item's saved mode, or on Windows its owner, and a chevron) SHALL open a panel to the right of the dialog, and clicking it again or the panel's hide button SHALL close it; the dialog SHALL grow to the right and return to its earlier size when the panel closes. The panel SHALL show, as the location allows: the mode as edited, the permission grid with setuid/setgid/sticky, the Owner and Group with a way to change them, an "Also apply to everything inside" checkbox for folders (off by default), and Apply and Revert, enabled only while something is changed. The row and the panel SHALL show the new values once a change is saved. Where something cannot be changed, the panel SHALL say why in plain words.

#### Scenario: Linux folder
- **WHEN** the user opens Properties on a local folder they own and clicks Permissions
- **THEN** the panel opens to the right with the grid, an Owner list, a Group list of their groups, and the recursive checkbox

#### Scenario: SMB file
- **WHEN** the user opens the panel for a file on an SMB share
- **THEN** owner and group are shown read-only with the reason

### Requirement: Change owner and group
`file.chown {owner?, group?, sources?, recursive?, elevate?}` SHALL change the owner and/or group of the items as a file job (numeric ids on Unix and SFTP; an account name or SID on Windows), never following symlinks, recursively when asked, reporting per-item failures and stoppable with Cancel. `file.chmod` SHALL accept `recursive`, giving files execute bits only if they were executable before (like `chmod`'s capital `X`). Bad parameters SHALL return `Err`.

#### Scenario: Bad chown params
- **WHEN** `file.chown` is dispatched with no owner and no group, or an owner that is neither a number nor a name
- **THEN** it returns an error and nothing changes

#### Scenario: Recursive group change
- **WHEN** the user sets group `staff` on a folder with "Also apply to everything inside"
- **THEN** every item below gets group `staff`, symlinks themselves are changed but not followed, and progress shows in the jobs panel
