## Context

Builds on `explain-access-and-attributes` (Access section, `Vfs::access`, DACL parser).
`Vfs::set_attrs` already applies `AttrGroup::Owner` on local Unix (`lchown`), Windows
(descriptor) and SFTP (`SETSTAT` uid/gid); SMB reads no security info yet, but the `smb`
crate offers `query_security_info`.

## Decisions

1. **Panel layout.** The Properties window gets a second column, shown while the panel is
   open; the window grows to the right (it is re-centred only on screen-size changes, so
   it does not jump). The Permissions line in the main column becomes a toggle with a ▸/◂
   arrow. The panel has its own Apply/Revert, the changed dot and its footer (shown only
   while changed, space kept).
2. **Principals.** New `Vfs::principals(uri) -> Option<Principals>` (users, groups, the
   current user's groups, whether the current user is root/admin), read off the UI thread
   on the Properties thread and capped (16 384 each, as the name cache). Linux: `/etc/passwd`
   and `/etc/group` (existing cache). macOS: `dscl . -list /Users UniqueID` and
   `/Groups PrimaryGroupID` run without a shell, bounded output. SFTP: names seen in the
   current listing (from longnames) plus a numeric field. Windows: no list; an account name
   field resolved with `LookupAccountNameW` before applying.
3. **Changing.** `file.chown {owner?, group?, sources?, recursive?, elevate?}`; owner/group
   are numeric ids on Unix/SFTP (names resolved in the UI from the list), `DOMAIN\name` or
   a SID string on Windows. Runs as a file job (`OpRequest::Chown`) on the item's lane;
   `recursive` walks with the existing bounded walker, never following symlinks (`lchown`),
   reports per-item failures and can be cancelled. Recursive `chmod` follows `chmod`'s capital `X`:
   folders get the mode as chosen, files get its execute bits only if they were executable
   for anyone before, so plain files do not become programs.
4. **Elevation (local Linux/macOS only, opt-in per apply).** Offered when the plain attempt
   is refused (EPERM) or will be (owner change while not root). The app runs exactly one
   fixed binary, never a shell string it built:
   - Linux: `/usr/bin/pkexec /usr/bin/chown [-R] -h -- UID:GID /abs/path` (or
     `/usr/bin/chmod [-R] -- MODE /abs/path`); absent `pkexec` → explained, no fallback.
   - macOS: `/usr/bin/osascript` with a fixed script `on run argv … do shell script
     "/usr/sbin/chown -h " & quoted form of (item 1 of argv) & " " & quoted form of (item 2
     of argv) with administrator privileges`, the ids and path passed as `argv`.
   Ids are numeric (no names reach the elevated command), the path is absolute and
   canonical, `--` ends options, nothing is cached between applies, and the password never
   passes through the app (the system dialog asks). Elevated recursive mode changes are not
   offered (only owner/group recursion), because `chmod -R` has no safe equivalent of that rule
   for numeric modes.
5. **Windows owner.** New `fm_winsec::set_owner(path, sid)` (`SetNamedSecurityInfoW`,
   `OWNER_SECURITY_INFORMATION` only) and `fm_winsec::lookup_account(name) -> sid`
   (`LookupAccountNameW`), both in `sd.rs` with `SAFETY:` comments; it enables
   `SeTakeOwnershipPrivilege`/`SeRestorePrivilege` only if the token already holds them
   (elevated session), never asks for elevation. Taking ownership needs `WRITE_OWNER`.
6. **SMB.** `query_security_info(OWNER|GROUP|DACL)` on the `smb` lane after `stat`, into
   `AccessInfo` (rules, inheritance) plus owner/group SIDs; names: well-known SIDs locally,
   `LookupAccountSidW` when the client runs on Windows, else the SID string. Read-only.

## Risks

- Elevation is the most sensitive path: argument injection is impossible by construction
  (no shell on Linux, `quoted form of` on macOS) and is fuzzed with hostile file names.
- Locking yourself out: changing the owner away from yourself asks for confirmation.
