## Decisions

1. **Only the two server lists.** They hold servers and nothing else, so relative text has one
   meaning. In a folder, `nas` may be a sub-folder or a new typo; guessing would start network
   traffic for a mistyped name.
2. **The page decides the protocol.** Servers lists SFTP, Network lists SMB. A full `sftp://` or
   `smb://` address still picks its own.
3. **Resolved on commit only.** Completion runs on every key press and must not see half an address
   as a server, so `resolve_typed` is unchanged and `resolve_committed` asks first.
4. **Listed servers win.** The whole text is compared with the listed names (with and without
   "(found on network)" or "(File Sharing)"), then the host with the listed addresses. A saved
   server brings its user along, so an open connection is reused. A typed user or port must agree.
   Only the list in memory is read.
5. **Hosts are checked.** Letters, digits, `-`, `_` and `.`; a password in the address stays an
   error, and the error never repeats the text. IPv6 addresses are not supported by `VfsUri` and
   are refused.
6. **Accessibility.** The editor and the connection windows keep their roles and names; the error
   is a notice, which is already announced.
