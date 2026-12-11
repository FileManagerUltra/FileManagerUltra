## Decisions

1. **What you can do is asked, not computed.** Windows group membership, UAC-filtered
   tokens, deny entries and the read-only attribute all count, so the app does not
   evaluate ACLs itself. On Windows it opens a handle with exactly the right in question
   (`GENERIC_READ`, `GENERIC_WRITE` / add-file for folders, `DELETE`, `WRITE_DAC`),
   sharing everything, with `FILE_FLAG_BACKUP_SEMANTICS` for folders, through safe
   `std::os::windows::fs::OpenOptionsExt`, and closes it at once. Opening never changes
   content or times. On Unix `access(2)` (via `rustix`) answers read/write; delete is the
   parent's write+search permission, unknown when the parent is sticky.
2. **Who has access is parsed in safe code.** The self-relative descriptor `fm-winsec`
   already reads is walked in `acl.rs` (bounds-checked, at most 64 entries), only
   allow/deny ACEs are kept, others are counted as "special". Account names come from one
   new `LookupAccountSidW` call in `sd.rs` over a SID validated in safe code; an unknown
   SID shows as `S-1-…`. Well-known SIDs (Everyone, SYSTEM, Administrators, Users,
   Authenticated Users, CREATOR OWNER, TrustedInstaller) get friendly words by SID, so the
   text does not depend on the Windows language.
3. **Levels mirror Explorer's columns.** Generic rights are mapped to file rights first,
   then the mask is the highest of Full control ⊃ Modify ⊃ Read & run ⊃ Read, else Write,
   else Special.
4. **Off the UI thread.** The Properties background thread reads `access` for a single
   item after `stat`; the UI only renders `PropsInfo::access`.
5. **`C` for folders** is display only; sorting still uses the raw bits.
