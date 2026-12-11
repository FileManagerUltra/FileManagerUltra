## ADDED Requirements

### Requirement: Properties Advanced panel
Clicking the Permissions line in Properties SHALL open an Advanced panel to the right of the dialog and clicking it again SHALL close it. The panel SHALL show, as the location allows: the permission grid with setuid/setgid/sticky, the Owner and Group with a way to change them, an "Also apply to everything inside" checkbox for folders (off by default), Apply and Revert, and the changed dot with its explanation only while something is changed. Where something cannot be changed, the panel SHALL say why in plain words.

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
