## Why

On Windows the app showed a folder such as `Pictures\Screenshots` as `R---` (read-only)
while every file inside could be changed, and Properties said only "Permissions are not
available here." Windows ignores the read-only flag on folders: Explorer sets it to mark a
customized folder (a `desktop.ini` with a localized name or icon). Users could not tell
from the app whether they may change, delete or share an item, nor why not.

## What Changes

- **Attributes column:** a folder's read-only flag is shown as `C` (customized folder),
  with a tooltip saying it does not make the folder read-only.
- **Properties → Attributes:** for items with Windows attributes (local Windows, SMB),
  Read-only, Hidden, System and Archive are spelled out in plain words, with the folder
  meaning of Read-only explained.
- **Properties → Access:** for one local item, "What you can do" (open, change, delete or
  rename, change who has access) asked from the operating system, with the reason when a
  change is not allowed (the read-only mark, or the item's security settings). On Windows
  also "Who has access": each user or group with its level in words (Full control, Modify,
  Read & run, Read, Write, Special), whether it comes from the folder above, and what it
  applies to; and a note when the item does not take its access from the folder above.
- Read-only: nothing here changes attributes or access; Explorer remains the place to
  edit Windows security.

## Capabilities

### Modified Capabilities

- `file-op-commands`: Properties shows Attributes and Access.
- `file-listing`: the Attributes column marks customized folders.
- `local-backend`: a new `Vfs::access` read (current user's rights; Windows DACL entries).
- `security`: access probes never modify an item; descriptor parsing is bounded.

## Impact

`fm-vfs` (access types), `fm-winsec` (safe DACL parser, SID name lookup), `fm-fs-local`
(`access` on Unix and Windows), `fm-engine` (Properties thread reads it), `fm-ui`
(Properties sections, Attributes column).
