## Why

On 2026-12-30 five US agencies asked industry to move quickly away from elliptic curves other than P-384 and P-521 (P-256 and Ed25519 are named), and NIST deprecated curves under 384 bits. Our SFTP connections, HTTPS requests and PDF signatures use them. SFTP traffic recorded today could be read later, so key exchange comes first.

## What Changes

- SFTP offers every post-quantum key exchange the SSH library has, including the one of OpenSSH 9.0-9.8 servers, which we do not offer today.
- Without a post-quantum method, SFTP prefers P-384, P-521 and large Diffie-Hellman groups over Curve25519.
- New servers are asked for a post-quantum host key first. Servers already trusted are asked for the saved key type first, so nobody gets a false "host key changed".
- The app shows whether an SFTP connection is protected against quantum computers.
- New preference "Require post-quantum encryption" for SFTP, off by default.
- Old servers that can only prove their identity with SHA-1 still work, as the last choice, after a warning in plain language.
- Questions during connecting leave the user two minutes to read and answer; today the connection gives up after 15 seconds.
- HTTPS (update check, FFmpeg download, Markdown images) tries post-quantum key exchange first.
- The confirmation after signing a PDF and the signatures panel say when a certificate uses P-256, which is being phased out. Signing keeps working.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `security`: order of key exchange and host keys, no silent downgrade, HTTPS preference.
- `remote-connections`: protection status, the new preference and the warning for outdated servers.
- `pdf-signing`: note for P-256 certificates.

## Impact

`fm-fs-sftp`, `fm-engine`, `fm-ui`, `fm-pdf`. One new dependency through a `russh` feature (`kex-sntrup`) and a `rustls` feature (`prefer-post-quantum`).

Not affected: SMB (password login, symmetric signing and encryption) and saved files. Not ours to change: the ADB key (Android accepts only RSA-2048; ours lives in memory for one session), the certificates of GitHub and Apple, and users' own SSH keys.
