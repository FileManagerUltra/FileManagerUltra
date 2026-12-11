## Why

The Permissions section of Properties is cramped as a fold under Access, and owners and
groups can only be seen (Details columns) but never changed. Users want one place to see
and change permissions, owner and group, behaving the same on every kind of location as
far as the platform allows, and explaining plainly where it does not.

## What Changes

- **A side panel instead of a fold.** Clicking the Permissions line in Properties opens an
  "Advanced" panel to the right of the dialog (and closes it again); the main column keeps
  the summary line (bold mode, changed dot). The panel holds everything editable.
- **Linux, macOS, SFTP:** the rwx grid and setuid/setgid/sticky (tooltips), plus **Owner**
  and **Group** pickers listing known users and groups (names with ids). Locally, a group
  you belong to can be chosen directly; changing the owner (or the group to one you are not
  in, or permissions of an item you do not own) **offers to elevate**: the system asks for
  an administrator password (polkit `pkexec` on Linux, the macOS administrator prompt) and
  only `chown`/`chmod` runs with those rights. On SFTP the server decides; a refusal is
  explained.
- **Windows:** the panel shows the **Owner** and lets you set it to yourself ("Take
  ownership"), to Administrators, or to another account typed by name (checked before
  applying). Windows' group is shown as information only. Access rules stay read-only
  (Explorer edits them). Without the needed privilege the refusal is explained (run as
  administrator).
- **SMB shares:** owner, group and "Who has access" are now read from the share and shown
  (read-only), with names where they can be resolved and the account id otherwise.
- **Folders:** an "Also apply to everything inside" checkbox (off by default) applies the
  change to the whole tree as a cancellable job with progress; symlinks are never followed.
- Everything is a command: `file.chown` (new), `file.chmod` (gains `recursive`), both with
  bad-parameter tests.

## Capabilities

### Modified Capabilities

- `file-op-commands`: the Advanced panel, `file.chown`, recursive `file.chmod`.
- `local-backend`: list users/groups; change owner/group; elevated change.
- `sftp-backend`: owner/group change by id; principal names from listings.
- `smb-backend`: read owner, group and DACL from the share.
- `security`: elevation rules (no shell, fixed binaries, numeric ids, never cached).

## Impact

`fm-vfs` (principal list types, owner change request), `fm-winsec` (owner by account
name: `LookupAccountNameW`, `SetNamedSecurityInfoW` owner only), `fm-fs-local`,
`fm-fs-sftp`, `fm-fs-smb`, `fm-ops`/`fm-engine` (chown job, recursion, elevation runner),
`fm-ui` (side panel). No new dependencies.
