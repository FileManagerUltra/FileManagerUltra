## Decisions

0. **The Servers page is shown as `sftp://`, the Network page as `smb://`** (user decision), on
   Windows too. Only the display form changes; `servers:///` and `network:///` stay in workspaces and bookmarks, and are still accepted.
   What follows the prefix is an address: a saved name is a name (user decision). Suggestions are
   therefore addresses, with the name beside them; typing the start of a name still finds them.

1. **Only the two server lists.** They hold servers and nothing else, so relative text has one
   meaning. In a folder, `nas` may be a sub-folder or a new typo; guessing would start network
   traffic for a mistyped name.
2. **The page decides the protocol.** Servers lists SFTP, Network lists SMB. A full `sftp://` or
   `smb://` address still picks its own.
3. **Resolved on commit only.** Completion runs on every key press and must not see half an address
   as a server, so `resolve_typed` is unchanged and `resolve_committed` asks first.
4. **Listed servers win.** Without a prefix, the whole text is compared with the listed names (with and without
   "(found on network)" or "(File Sharing)"), then the host with the listed addresses. A saved
   server brings its user along, so an open connection is reused. A typed user or port must agree.
   Only the list in memory is read.
5. **Hosts are checked.** Letters, digits, `-`, `_` and `.`; a password in the address stays an
   error, and the error never repeats the text. IPv6 addresses are not supported by `VfsUri` and
   are refused.
6. **Look before asking** (user decision). `reach.rs` looks the name up and opens a TCP connection on
   a thread of its own; `poll()` applies the answer. A lookup cannot be interrupted, so it is given up
   on after 8 s and at most four run at once; beyond that the check is skipped. Rows of saved servers
   still open their window at once.
7. **Names on the local network.** Many systems find `nas` only as `nas.local`, while the app shows it
   as `nas`. An announced name therefore leads to the announced address, and an unknown short name is
   tried again with `.local`.
8. **Accessibility.** The address field had no name; it is now "Address". The connection windows keep theirs; the error
   is a notice, which is already announced.
