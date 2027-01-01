## Context

`fm-fs-sftp` uses russh 0.67 with `Preferred::DEFAULT`. That offers one post-quantum exchange (`mlkem768x25519-sha256`), then Curve25519. ML-DSA host keys come last, after Ed25519 and P-256. The negotiated names reach only the connection trace. In SSH the client's order decides. `known_hosts.json` keeps one key per `host:port`, with its algorithm. rustls offers `X25519MLKEM768` last.

DSA, IKE groups 22-24 and pairing-based curves, the most urgent group in the statement, are not in the build.

## Goals / Non-Goals

**Goals:** post-quantum key exchange wherever the server can; visible when it cannot; no lockouts and no false alarms by default.

**Non-Goals:** own cryptography; post-quantum PDF signatures (other readers could not check them); changing SMB; replacing trusted host keys automatically.

## Decisions

1. **Key exchange order**: `mlkem768x25519`, `mlkem1024nistp384`, `mlkem768nistp256`, `sntrup761x25519` (both names), then `ecdh-nistp384`, `ecdh-nistp521`, DH groups 16, 18, 17, 15, group exchange, 14, and Curve25519 last. The SSH extension markers, strict key exchange included, stay in the list. sntrup761 is not a NIST standard, but as a hybrid it is never weaker than the X25519 it replaces. Alternative: leave it out; then OpenSSH 9.0-9.8 servers get no post-quantum protection.
2. **Host key order for a new server**: ML-DSA-87/P-384, ML-DSA-44/Ed25519, P-384, P-521, RSA SHA-512, RSA SHA-256, Ed25519, P-256, RSA SHA-1.
3. **Host key order for a trusted server**: the saved algorithm first, then decision 2. The verifier trait gets a method that returns the saved algorithm, read before the handshake. RSA is stored as `ssh-rsa` and maps to all RSA signature variants, strongest first. An unknown stored name falls back to decision 2. A different key is still refused. To move to a stronger key the user forgets the host and connects again.
4. **Status** is an enum on `SftpFs` (post-quantum or classical, plus the algorithm name), set in `kex_done`, kept by `Connection` and read by the UI. An unknown name counts as classical. A rekey updates it.
5. **Require** sends only the post-quantum names, so the handshake itself fails and no password is sent. `NoCommonAlgo` for key exchange becomes a message naming the preference.
6. **HTTPS**: enable `prefer-post-quantum` on `rustls` in the workspace, which reaches reqwest through feature unification. The direct dependency is there only for the feature, so cargo-machete needs an ignore entry. A test checks the first default group, so an update cannot drop it unnoticed.
7. **PDF**: a separate note, not the existing `weak` flag: P-256 signatures are not known to be broken. The key type is known only once the password has opened the certificate, which happens while signing, so the note is part of the confirmation and not of the Digital tab.
8. **SHA-1 host keys** stay as the last choice (user decision, 2027-01-01) with a warning. What counts is the negotiated signature, not the key: an `ssh-rsa` key signed with SHA-256 or SHA-512 gives no warning. That is known in `kex_done`, which runs before any login, so the wait for the answer happens there, like the host key question, and Cancel ends the handshake. For a new server the warning follows the host key question. Continuing is stored in that server's known-hosts record as an optional field, so older files still load. Forgetting the host clears it. Alternative: a passing notice; rejected, because the password would already have been sent.

   Text, title "This server uses outdated security":

   > **nas.local** is using an old way to prove its identity. Someone on your network could pretend to be this server and see your password and files.
   >
   > This often happens with older devices. Installing the latest updates on the server usually fixes it.
   >
   > If you trust this network, for example at home, you can still connect.

   Buttons: **Cancel** (default, also Esc) and **Connect anyway**. Under "Technical details": `ssh-rsa (SHA-1)`.
9. **Time to answer**: today the 15 s handshake limit (and the 30 s overall limit) also runs while the host key question is open, although the question itself allows 120 s. Time spent waiting for the user no longer counts toward either limit; network time still does.

## Risks / Trade-offs

- [Larger handshakes stall on a broken middlebox] → connect errors stay as they are; test on a real NAS.
- [P-384 and DH group 16 are slower than Curve25519 on small NAS devices] → only at connect and rekey; measure it.
- [`sntrup-kem`, needed for sntrup761, is a release candidate (RustCrypto, MIT or Apache-2.0)] → reviewed 2027-01-01: russh pins `=0.1.0-rc.0` with `force-scalar`, so none of its `unsafe` SIMD code is compiled on any platform; lengths from the server are checked in russh and again in the crate, and decoding uses bounds-checked code only. The two fixes of rc.1 concern the ARM SIMD code and other parameter sets, not sntrup761. It is used only mixed with X25519, so a flaw in its mathematics leaves today's protection.
- [Users read "not post-quantum" as "unsafe"] → neutral wording, no warning colour.
