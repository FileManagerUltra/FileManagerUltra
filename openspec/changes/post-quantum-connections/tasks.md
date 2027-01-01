## 1. SFTP key exchange

- [x] 1.1 Enable `kex-sntrup`; run `cargo deny check` and review `sntrup-kem` (release candidate): panics and bounds on hostile server data, `unsafe`.
- [x] 1.2 Key exchange order of design 1. Test against the in-process server with ML-KEM, sntrup761 and Curve25519 only; test that strict key exchange and the extension markers stay in the list.
- [x] 1.3 Status on `SftpFs`, updated on rekey. Test known, classical and unknown names.

## 2. Host keys

- [x] 2.1 Saved algorithm from the verifier and the orders of design 2 and 3. Test a new server, a trusted Ed25519 server that gains ML-DSA, trusted RSA, an unknown stored name and a changed key.
- [x] 2.2 Check that ML-DSA host keys fit the known-hosts field limit (4096 bytes) and survive saving and loading.
- [x] 2.3 Warning for SHA-1 signatures (design 8): command for the answer with malformed-parameter tests, remembered per server, old known-hosts files still load. Test that no login reaches the server before the answer or after Cancel, and that SHA-256/512 gives no warning.
- [x] 2.4 Leave the waiting time for an answer out of the connection limits (design 9); test a late answer and a silent server.
- [x] 2.5 Warning dialog: focus on Cancel, Esc, technical details, large text, screen reader; snapshots in both themes.

## 3. Preference and status

- [x] 3.1 `sftp_require_post_quantum` and command `prefs.sftp.post_quantum`; malformed parameters return `Err`; old preference files load with it off.
- [x] 3.2 Require on connect and reconnect; clear message. Test that no login request reaches the server.
- [x] 3.3 Checkbox in Preferences > Connections and the status in the connection details, with names and values for screen readers. Snapshots in both themes.

## 4. HTTPS and PDF

- [x] 4.1 `prefer-post-quantum` for rustls, with a test on the first default group.
- [x] 4.2 P-256 note when signing and verifying, with tests for P-256, P-384 and RSA.

## 5. Finish

- [x] 5.1a Real OpenSSH in Docker (`tests/openssh.rs`, ignored by default), connect time including login: 10.0 uses ML-KEM (about 105 ms), 9.2 sntrup761 (about 130 ms), 9.2 limited to Curve25519 about 110 ms and refused when post-quantum is required, 9.2 limited to `ssh-rsa` gives the SHA-1 question.
- [ ] 5.1b Try it on a real NAS.
- [ ] 5.2 Check the new texts with Orca.
- [x] 5.3 Tests, clippy, fmt, layers, brand-check, deny, machete; `CHANGELOG.md`, `docs/architecture.md`, `log/devlog.md`.
