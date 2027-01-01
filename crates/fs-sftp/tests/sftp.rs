//! Round trips against the in-process SFTP server (offline, unix only).
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::borrow::Cow;
use std::io::{Read, Write};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use fm_fs_sftp::testserver::{TestServer, client_key};
use fm_fs_sftp::{
    AuthMethod, ConnectParams, HostKeyInfo, HostKeyVerdict, HostKeyVerifier, SecretString, SftpFs,
    Trace, connect, connect_traced, is_transport_error,
};
use fm_vfs::{EntryKind, FmError, Vfs, VfsUri, WriteOpts};
use russh::keys::ssh_key::Algorithm;
use russh::keys::{HashAlg, PrivateKey};
use russh::{Preferred, kex};

struct TrustAll;
impl HostKeyVerifier for TrustAll {
    fn verify(&self, _: &HostKeyInfo) -> HostKeyVerdict {
        HostKeyVerdict::Trust
    }
}

fn params(server: &TestServer, password: &str) -> ConnectParams {
    ConnectParams {
        host: "127.0.0.1".into(),
        port: server.port(),
        user: server.user.clone(),
        auth: AuthMethod::Password(SecretString::from(password.to_string())),
        start_dir: None,
        require_post_quantum: false,
    }
}

fn setup() -> (tempfile::TempDir, TestServer, SftpFs) {
    let dir = tempfile::tempdir().unwrap();
    let server = TestServer::start(dir.path(), "alice", "s3cret").unwrap();
    let fs = connect(&params(&server, "s3cret"), Arc::new(TrustAll)).unwrap();
    (dir, server, fs)
}

fn uri(fs: &SftpFs, path: &str) -> VfsUri {
    VfsUri::parse(&format!("sftp://{}{path}", fs.authority())).unwrap()
}

#[test]
fn round_trip() {
    let (_dir, _server, fs) = setup();
    assert_eq!(fs.start_uri().unwrap().path_str(), "/");
    let file = uri(&fs, "/a.txt");
    {
        let mut w = fs.open_write(&file, WriteOpts::default()).unwrap();
        w.write_all(b"hello world").unwrap();
        w.flush().unwrap();
    }
    let list = fs.read_dir(&uri(&fs, "/")).unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].name, "a.txt");
    assert_eq!(list[0].size, Some(11));
    assert!(list[0].modified.is_some());
    assert_eq!(fs.stat(&file).unwrap().kind, EntryKind::File);

    let mut got = String::new();
    fs.open_read(&file)
        .unwrap()
        .read_to_string(&mut got)
        .unwrap();
    assert_eq!(got, "hello world");

    let moved = uri(&fs, "/b.txt");
    fs.rename(&file, &moved).unwrap();
    assert!(matches!(fs.stat(&file), Err(FmError::NotFound(_))));
    fs.remove(&moved).unwrap();
    assert!(fs.read_dir(&uri(&fs, "/")).unwrap().is_empty());
}

#[test]
fn directories_symlinks_and_conflicts() {
    let (dir, _server, fs) = setup();
    let sub = uri(&fs, "/sub");
    fs.create_dir(&sub).unwrap();
    assert!(matches!(
        fs.create_dir(&sub),
        Err(FmError::AlreadyExists(_))
    ));
    assert!(fs.stat(&sub).unwrap().is_dir());

    let link = uri(&fs, "/link");
    fs.create_symlink("sub", &link).unwrap();
    let e = fs.stat(&link).unwrap();
    assert_eq!(
        e.kind,
        EntryKind::Symlink {
            target: "sub".into()
        }
    );
    assert!(e.link_to_dir);
    assert_eq!(
        std::fs::read_link(dir.path().join("link"))
            .unwrap()
            .to_str(),
        Some("sub")
    );

    std::fs::write(dir.path().join("sub/x"), b"1").unwrap();
    assert!(matches!(fs.remove(&sub), Err(FmError::NotEmpty(_))));
    let target = uri(&fs, "/sub2");
    fs.create_dir(&target).unwrap();
    assert!(matches!(
        fs.rename(&sub, &target),
        Err(FmError::AlreadyExists(_))
    ));
    fs.remove(&link).unwrap();
}

#[test]
fn resume_offset_yields_the_tail() {
    let (dir, _server, fs) = setup();
    std::fs::write(dir.path().join("t"), b"0123456789").unwrap();
    let mut got = String::new();
    fs.open_read_at(&uri(&fs, "/t"), 5)
        .unwrap()
        .read_to_string(&mut got)
        .unwrap();
    assert_eq!(got, "56789");
}

#[test]
fn large_file_streams_intact() {
    let (_dir, _server, fs) = setup();
    let data: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
    let file = uri(&fs, "/big");
    let mut w = fs.open_write(&file, WriteOpts::default()).unwrap();
    w.write_all(&data).unwrap();
    w.flush().unwrap();
    drop(w);
    let mut got = Vec::new();
    fs.open_read(&file).unwrap().read_to_end(&mut got).unwrap();
    assert_eq!(got, data);
    assert_eq!(fs.stat(&file).unwrap().size, Some(300_000));
}

#[test]
fn errors_are_typed() {
    let (dir, server, fs) = setup();
    assert!(matches!(
        fs.read_dir(&uri(&fs, "/missing")),
        Err(FmError::NotFound(_))
    ));
    std::fs::write(dir.path().join("f"), b"x").unwrap();
    server.faults.deny_open.store(true, Ordering::Relaxed);
    assert!(matches!(
        fs.open_read(&uri(&fs, "/f")),
        Err(FmError::PermissionDenied(_))
    ));
    server.faults.deny_open.store(false, Ordering::Relaxed);
    // The session stays usable after a refused call.
    assert!(fs.open_read(&uri(&fs, "/f")).is_ok());
    // A uri for another server is refused, not misrouted.
    let other = VfsUri::parse("sftp://bob@elsewhere/x").unwrap();
    assert!(fs.stat(&other).is_err());
}

#[test]
fn hostile_listing_is_filtered_and_capped() {
    let dir = tempfile::tempdir().unwrap();
    let server = TestServer::start(dir.path(), "alice", "pw").unwrap();
    let make = |cap: usize| {
        connect(&params(&server, "pw"), Arc::new(TrustAll)).map(|f| f.with_max_entries(cap))
    };
    server.faults.hostile_entries.store(50, Ordering::Relaxed);

    let fs = make(1000).unwrap();
    let list = fs.read_dir(&uri(&fs, "/")).unwrap();
    assert!(list.iter().all(|e| !e.name.contains('/')));
    assert_eq!(
        list.len(),
        51,
        "50 bogus + the u64::MAX entry; bad name dropped"
    );
    let huge = list.iter().find(|e| e.name == "huge").unwrap();
    assert_eq!(huge.size, Some(u64::MAX));

    let tight = make(10).unwrap();
    let err = tight.read_dir(&uri(&tight, "/")).unwrap_err();
    assert!(err.to_string().contains("too large"), "{err}");
}

#[test]
fn space_is_none_without_the_extension() {
    let (_dir, _server, fs) = setup();
    assert_eq!(fs.space(&uri(&fs, "/")).unwrap(), None);
}

#[test]
fn key_authentication() {
    let dir = tempfile::tempdir().unwrap();
    let server = TestServer::start(dir.path(), "alice", "pw").unwrap();
    let keyfile = dir.path().join("id");
    let pem = client_key()
        .to_openssh(russh::keys::ssh_key::LineEnding::LF)
        .unwrap();
    std::fs::write(&keyfile, pem.as_bytes()).unwrap();
    let mut p = params(&server, "");
    p.auth = AuthMethod::Key {
        path: keyfile,
        passphrase: None,
    };
    let fs = connect(&p, Arc::new(TrustAll)).unwrap();
    assert!(fs.read_dir(&uri(&fs, "/")).is_ok());
}

#[test]
fn host_key_verifier_sees_the_fingerprint_and_can_refuse() {
    let dir = tempfile::tempdir().unwrap();
    let server = TestServer::start(dir.path(), "alice", "pw").unwrap();
    struct Spy(Mutex<Option<HostKeyInfo>>);
    impl HostKeyVerifier for Spy {
        fn verify(&self, info: &HostKeyInfo) -> HostKeyVerdict {
            *self.0.lock().unwrap() = Some(info.clone());
            HostKeyVerdict::Reject("host key was not accepted".into())
        }
    }
    let spy = Arc::new(Spy(Mutex::new(None)));
    let err = connect(&params(&server, "pw"), spy.clone()).unwrap_err();
    assert!(
        err.to_string().contains("host key was not accepted"),
        "{err}"
    );
    let seen = spy.0.lock().unwrap().clone().unwrap();
    assert_eq!(
        seen.fingerprint,
        server.host_public.fingerprint(HashAlg::Sha256).to_string()
    );
    assert!(seen.fingerprint.starts_with("SHA256:"));
    assert!(seen.openssh.starts_with("ssh-ed25519 "));
}

#[test]
fn failed_connects_never_leak_the_secret() {
    let dir = tempfile::tempdir().unwrap();
    let server = TestServer::start(dir.path(), "alice", "right").unwrap();
    let canary = "hunter2-canary";
    let mut errors = Vec::new();

    // Wrong password.
    errors.push(connect(&params(&server, canary), Arc::new(TrustAll)).unwrap_err());
    // Refused host key.
    struct No;
    impl HostKeyVerifier for No {
        fn verify(&self, _: &HostKeyInfo) -> HostKeyVerdict {
            HostKeyVerdict::Reject("nope".into())
        }
    }
    errors.push(connect(&params(&server, canary), Arc::new(No)).unwrap_err());
    // Nothing listening.
    let mut dead = params(&server, canary);
    dead.port = 1;
    errors.push(connect(&dead, Arc::new(TrustAll)).unwrap_err());
    // Invalid params, and an unusable key file with the canary as passphrase.
    let mut bad = params(&server, canary);
    bad.host = "bad host".into();
    errors.push(connect(&bad, Arc::new(TrustAll)).unwrap_err());
    let mut key = params(&server, canary);
    key.auth = AuthMethod::Key {
        path: dir.path().join("missing"),
        passphrase: Some(SecretString::from(canary.to_string())),
    };
    errors.push(connect(&key, Arc::new(TrustAll)).unwrap_err());

    for e in &errors {
        let shown = format!("{e} | {e:?}");
        assert!(!shown.contains(canary), "leaked: {shown}");
    }
    assert!(matches!(errors[0], FmError::PermissionDenied(_)));
    let dbg = format!("{:?}", params(&server, canary));
    assert!(!dbg.contains(canary), "ConnectParams Debug leaked: {dbg}");
}

#[test]
fn dropped_connection_is_a_transport_error() {
    let (_dir, server, fs) = setup();
    assert!(fs.is_alive());
    server.faults.kill_connections();
    let err = (0..50)
        .find_map(|_| {
            std::thread::sleep(Duration::from_millis(100));
            fs.read_dir(&uri(&fs, "/")).err()
        })
        .expect("listing should fail once the link is gone");
    assert!(is_transport_error(&err), "{err:?}");
    assert!(!fs.is_alive());
}

#[test]
fn calling_from_inside_a_runtime_is_an_error_not_a_deadlock() {
    let (_dir, _server, fs) = setup();
    let u = uri(&fs, "/");
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let err = rt.block_on(async { fs.read_dir(&u) }).unwrap_err();
    assert!(err.to_string().contains("async runtime"), "{err}");
}

#[test]
fn a_slow_server_delays_only_the_calling_thread() {
    let (dir, server, fs) = setup();
    std::fs::write(dir.path().join("f"), b"abc").unwrap();
    server.faults.read_delay_ms.store(300, Ordering::Relaxed);
    let started = std::time::Instant::now();
    let mut got = String::new();
    fs.open_read(&uri(&fs, "/f"))
        .unwrap()
        .read_to_string(&mut got)
        .unwrap();
    assert_eq!(got, "abc");
    assert!(started.elapsed() >= Duration::from_millis(300));
}

#[test]
fn ppk_keys_get_an_actionable_error() {
    let dir = tempfile::tempdir().unwrap();
    let server = TestServer::start(dir.path(), "alice", "pw").unwrap();
    let mut p = params(&server, "");
    p.auth = AuthMethod::Key {
        path: dir.path().join("id.PPK"),
        passphrase: None,
    };
    let err = connect(&p, Arc::new(TrustAll)).unwrap_err();
    assert!(err.to_string().contains("Export OpenSSH key"), "{err}");
}

#[test]
fn set_permissions_changes_the_remote_mode() {
    use std::os::unix::fs::PermissionsExt;
    let (dir, _server, fs) = setup();
    std::fs::write(dir.path().join("p.sh"), b"x").unwrap();
    fs.set_permissions(&uri(&fs, "/p.sh"), 0o750).unwrap();
    let mode = std::fs::metadata(dir.path().join("p.sh"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o7777, 0o750);
    assert_eq!(
        fs.stat(&uri(&fs, "/p.sh")).unwrap().permissions,
        Some(0o750)
    );
}

#[test]
fn principals_come_from_account_files_and_listings() {
    use std::os::unix::fs::MetadataExt;
    let (dir, _server, fs) = setup();
    let me = std::fs::metadata(dir.path()).unwrap().uid();
    std::fs::create_dir(dir.path().join("etc")).unwrap();
    std::fs::write(
        dir.path().join("etc/passwd"),
        "root:x:0:0:root:/root:/bin/sh\nzed:x:4242:4242::/:/bin/sh\n",
    )
    .unwrap();
    std::fs::write(dir.path().join("etc/group"), "zedgrp:x:4242:\n").unwrap();
    let root = uri(&fs, "/");
    fs.read_dir(&root).unwrap();
    let p = fs.principals(&root).unwrap().expect("principals");
    assert_eq!(p.user_name(4242), Some("zed"), "from /etc/passwd");
    assert_eq!(p.group_name(4242), Some("zedgrp"), "from /etc/group");
    assert_eq!(p.user_name(me), Some("tester"), "from the listing");
    assert_eq!(p.me, Some(me));

    // A server that hides its account files: the listing names still count.
    std::fs::remove_dir_all(dir.path().join("etc")).unwrap();
    let p = fs.principals(&root).unwrap().expect("principals");
    assert_eq!(p.user_name(4242), None);
    assert_eq!(p.user_name(me), Some("tester"));
}

/// Capability `file-op-commands`: Properties and Information tell what you may do on a server.
#[test]
fn access_follows_the_permissions_without_touching_the_item() {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let (dir, _server, fs) = setup();
    if std::fs::metadata(dir.path()).unwrap().uid() == 0 {
        return; // Root may do everything.
    }
    let chmod = |path: &str, mode: u32| {
        let path = dir.path().join(path);
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
    };
    std::fs::create_dir(dir.path().join("sub")).unwrap();
    std::fs::write(dir.path().join("sub/dump.sql.gz"), b"x").unwrap();
    let file = uri(&fs, "/sub/dump.sql.gz");
    let you = |of: &VfsUri| fs.access(of).unwrap().expect("known").you;
    chmod("sub/dump.sql.gz", 0o660);
    let before = std::fs::metadata(dir.path().join("sub/dump.sql.gz")).unwrap();
    let all = you(&file);
    assert_eq!(
        [all.read, all.change, all.delete, all.permissions],
        [Some(true); 4]
    );
    let after = std::fs::metadata(dir.path().join("sub/dump.sql.gz")).unwrap();
    assert_eq!(
        (after.mtime_nsec(), after.atime_nsec(), after.ctime_nsec()),
        (
            before.mtime_nsec(),
            before.atime_nsec(),
            before.ctime_nsec()
        )
    );
    chmod("sub/dump.sql.gz", 0o440);
    chmod("sub", 0o555);
    let less = you(&file);
    assert_eq!((less.read, less.change), (Some(true), Some(false)));
    assert_eq!((less.delete, less.permissions), (Some(false), Some(true)));
    assert_eq!(you(&uri(&fs, "/sub")).change, Some(false));
    chmod("sub", 0o755);
    assert!(fs.access(&uri(&fs, "/gone")).is_err());
}

#[test]
fn set_owner_changes_the_group_and_keeps_the_owner() {
    use std::os::unix::fs::MetadataExt;
    let (dir, _server, fs) = setup();
    let file = dir.path().join("o.txt");
    std::fs::write(&file, b"x").unwrap();
    let before = std::fs::metadata(&file).unwrap();
    // The test runs as a normal user: its own group is the one change that is always allowed.
    let change = fm_vfs::OwnerChange {
        owner: None,
        group: Some(fm_vfs::Principal::Id(before.gid())),
    };
    fs.set_owner(&uri(&fs, "/o.txt"), &change).unwrap();
    let after = std::fs::metadata(&file).unwrap();
    assert_eq!((after.uid(), after.gid()), (before.uid(), before.gid()));
    let names = fm_vfs::OwnerChange {
        owner: Some(fm_vfs::Principal::Account("alice".into())),
        group: None,
    };
    assert!(fs.set_owner(&uri(&fs, "/o.txt"), &names).is_err());
    if before.uid() != 0 {
        let to_root = fm_vfs::OwnerChange {
            owner: Some(fm_vfs::Principal::Id(0)),
            group: None,
        };
        assert!(
            fs.set_owner(&uri(&fs, "/o.txt"), &to_root).is_err(),
            "server refuses"
        );
    }
}

#[test]
fn set_attrs_round_trips_times_and_mode_and_reports_the_rest() {
    use fm_vfs::{AttrFailKind, AttrGroup, AttrSet, Attrs};
    use std::time::{Duration, UNIX_EPOCH};
    let (dir, _server, fs) = setup();
    std::fs::write(dir.path().join("a.txt"), b"x").unwrap();
    let u = uri(&fs, "/a.txt");
    let want = Attrs {
        mtime: Some(UNIX_EPOCH + Duration::from_secs(1_600_000_000)),
        atime: Some(UNIX_EPOCH + Duration::from_secs(1_600_000_500)),
        mode: Some(0o640),
        btime: Some(UNIX_EPOCH),
        ..Attrs::default()
    };
    let report = fs.set_attrs(&u, &want, AttrSet::ALL).unwrap();
    assert!(report.failed_group(AttrGroup::Mtime).is_none());
    assert!(report.failed_group(AttrGroup::Mode).is_none());
    let f = report.failed_group(AttrGroup::Btime).unwrap();
    assert_eq!(f.kind, AttrFailKind::Unsupported);
    let got = fs.stat_full(&u).unwrap();
    assert_eq!(got.mtime, want.mtime);
    assert_eq!(got.atime, want.atime);
    assert_eq!(got.mode, Some(0o640));
    assert!(fs.attr_caps(&u).write.contains(AttrGroup::Owner));
}

#[test]
fn set_attrs_on_a_missing_file_is_an_error() {
    use fm_vfs::{AttrSet, Attrs};
    let (_dir, _server, fs) = setup();
    let want = Attrs {
        mode: Some(0o600),
        ..Attrs::default()
    };
    assert!(
        fs.set_attrs(&uri(&fs, "/nope"), &want, AttrSet::ALL)
            .is_err()
    );
}

/// asyncssh hands out 4-byte big-endian handles; number 128 is `00 00 00 80`. The handle must
/// go back to the server byte for byte (a lossy UTF-8 decode made every handle with a byte of
/// 0x80 or more "Invalid file handle", failing 128 of every 256 files).
#[test]
fn a_non_utf8_handle_is_sent_back_unchanged() {
    use bytes::Bytes;
    use russh_sftp::protocol::{Close, Handle, Packet};
    // A HANDLE reply as asyncssh writes it, after the packet length the stream reader takes:
    // type 102, id 7, handle length 4, then the handle.
    let body: Vec<u8> = [
        vec![102u8],
        7u32.to_be_bytes().to_vec(),
        4u32.to_be_bytes().to_vec(),
    ]
    .concat()
    .into_iter()
    .chain([0u8, 0, 0, 0x80])
    .collect();
    let mut bytes = Bytes::from(body);
    let Packet::Handle(Handle { handle, .. }) = Packet::try_from(&mut bytes).unwrap() else {
        panic!("not a handle reply");
    };
    let close = Bytes::try_from(Packet::Close(Close { id: 8, handle })).unwrap();
    // length, type 4 (CLOSE), id 8, then the handle: length 4 and the same four bytes.
    assert_eq!(
        close.get(9..).unwrap(),
        [0u8, 0, 0, 4, 0, 0, 0, 0x80].as_slice(),
        "{close:?}"
    );
}

/// Hundreds of files in a row through handles that cross 0x80, 0x100 and 0x180.
#[test]
fn many_files_in_a_row_use_every_handle() {
    let (dir, _server, fs) = setup();
    for n in 0..300 {
        let file = uri(&fs, &format!("/f{n:03}.bin"));
        let mut w = fs.open_write(&file, WriteOpts::default()).unwrap();
        w.write_all(&[u8::try_from(n % 251).unwrap(); 2048])
            .unwrap();
        w.flush().unwrap();
    }
    let count = std::fs::read_dir(dir.path()).unwrap().count();
    assert_eq!(count, 300);
    for n in [0usize, 127, 128, 200, 255, 256, 299] {
        let mut r = fs.open_read(&uri(&fs, &format!("/f{n:03}.bin"))).unwrap();
        let mut got = Vec::new();
        r.read_to_end(&mut got).unwrap();
        assert_eq!(got, vec![u8::try_from(n % 251).unwrap(); 2048], "file {n}");
    }
}

#[test]
fn the_trace_shows_the_handshake_and_each_request_without_secrets() {
    let dir = tempfile::tempdir().unwrap();
    let server = TestServer::start(dir.path(), "alice", "s3cret").unwrap();
    let lines = Arc::new(Mutex::new(Vec::<String>::new()));
    let sink = lines.clone();
    let trace = Trace::new(move |line| sink.lock().unwrap().push(line));
    let fs = connect_traced(&params(&server, "s3cret"), Arc::new(TrustAll), trace).unwrap();

    let file = uri(&fs, "/t.txt");
    {
        let mut w = fs.open_write(&file, WriteOpts::default()).unwrap();
        w.write_all(b"12345").unwrap();
    }
    fs.stat(&file).unwrap();
    assert!(fs.stat(&uri(&fs, "/missing")).is_err());
    drop(fs.open_read(&file).unwrap());

    let all = lines.lock().unwrap().join("\n");
    for expected in [
        "connecting to 127.0.0.1:",
        "key exchange done: kex ",
        "host key offered: ",
        "host key accepted",
        "SSH_MSG_USERAUTH_SUCCESS",
        "SSH_FXP_INIT → SSH_FXP_VERSION",
        "SSH_FXP_REALPATH",
        "connected in ",
        "SSH_FXP_OPEN write, create, truncate /t.txt → handle opened",
        "SSH_FXP_CLOSE /t.txt: 5 bytes written",
        "SSH_FXP_LSTAT /t.txt → File, 5 bytes",
        "SSH_FXP_LSTAT /missing → error:",
        "SSH_FXP_CLOSE /t.txt: 0 bytes read",
    ] {
        assert!(all.contains(expected), "missing `{expected}` in:\n{all}");
    }
    assert!(!all.contains("s3cret"));
}

// ---- key exchange, host key types and outdated servers ----

/// Trusts the server; `outdated` decides about SHA-1.
#[derive(Default)]
struct Policy {
    saved: Option<&'static str>,
    outdated: bool,
    asked: AtomicUsize,
    seen: Mutex<Option<HostKeyInfo>>,
}

impl HostKeyVerifier for Policy {
    fn verify(&self, info: &HostKeyInfo) -> HostKeyVerdict {
        *self.seen.lock().unwrap() = Some(info.clone());
        HostKeyVerdict::Trust
    }
    fn saved_algorithm(&self, _: &str, _: u16) -> Option<String> {
        self.saved.map(str::to_string)
    }
    fn accept_outdated(&self, _: &HostKeyInfo) -> HostKeyVerdict {
        self.asked.fetch_add(1, Ordering::SeqCst);
        if self.outdated {
            HostKeyVerdict::Trust
        } else {
            HostKeyVerdict::Reject("declined".into())
        }
    }
}

fn kex_only(names: &[kex::Name]) -> Preferred {
    Preferred {
        kex: Cow::Owned(names.to_vec()),
        ..Preferred::DEFAULT
    }
}

fn key(algorithm: Algorithm) -> PrivateKey {
    PrivateKey::random(&mut russh::keys::key::safe_rng(), algorithm).unwrap()
}

fn rsa_server(hash: Option<HashAlg>) -> (tempfile::TempDir, TestServer) {
    let dir = tempfile::tempdir().unwrap();
    let preferred = Preferred {
        key: Cow::Owned(vec![Algorithm::Rsa { hash }]),
        ..Preferred::DEFAULT
    };
    let keys = vec![key(Algorithm::Rsa { hash: None })];
    let server = TestServer::start_with(dir.path(), "alice", "pw", keys, preferred).unwrap();
    (dir, server)
}

#[test]
fn the_strongest_common_key_exchange_is_used_and_reported() {
    for (offered, used, post_quantum) in [
        (
            vec![kex::CURVE25519, kex::MLKEM768X25519_SHA256],
            "mlkem768x25519-sha256",
            true,
        ),
        // OpenSSH 9.0 to 9.8.
        (
            vec![kex::CURVE25519, kex::SNTRUP761X25519_SHA512_OPENSSH],
            "sntrup761x25519-sha512@openssh.com",
            true,
        ),
        (
            vec![kex::CURVE25519, kex::ECDH_SHA2_NISTP384],
            "ecdh-sha2-nistp384",
            false,
        ),
        (vec![kex::CURVE25519], "curve25519-sha256", false),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let keys = vec![fm_fs_sftp::testserver::host_key()];
        let server =
            TestServer::start_with(dir.path(), "alice", "pw", keys, kex_only(&offered)).unwrap();
        let fs = connect(&params(&server, "pw"), Arc::new(TrustAll)).unwrap();
        let p = fs.protection();
        assert_eq!(p.key_exchange, used);
        assert_eq!(p.post_quantum, post_quantum, "{used}");
        assert!(!p.outdated_identity);
        assert!(fs.read_dir(&uri(&fs, "/")).is_ok());
    }
}

#[test]
fn required_post_quantum_fails_before_any_login() {
    let dir = tempfile::tempdir().unwrap();
    let keys = vec![fm_fs_sftp::testserver::host_key()];
    let server = TestServer::start_with(
        dir.path(),
        "alice",
        "pw",
        keys,
        kex_only(&[kex::CURVE25519]),
    )
    .unwrap();
    let mut p = params(&server, "pw");
    p.require_post_quantum = true;
    let err = connect(&p, Arc::new(TrustAll)).unwrap_err().to_string();
    assert!(err.contains("post-quantum"), "{err}");
    assert!(err.contains("Preferences"), "{err}");
    assert_eq!(server.faults.logins.load(Ordering::SeqCst), 0);

    // A current server is fine with the same setting.
    let modern = TestServer::start(dir.path(), "alice", "pw").unwrap();
    let mut p = params(&modern, "pw");
    p.require_post_quantum = true;
    assert!(
        connect(&p, Arc::new(TrustAll))
            .unwrap()
            .protection()
            .post_quantum
    );
}

#[test]
fn a_trusted_server_that_gains_a_stronger_key_keeps_the_trusted_one() {
    let dir = tempfile::tempdir().unwrap();
    let keys = vec![
        fm_fs_sftp::testserver::host_key(),
        key(Algorithm::MlDsa44Ed25519),
    ];
    let server =
        TestServer::start_with(dir.path(), "alice", "pw", keys, Preferred::DEFAULT).unwrap();
    for (saved, expected) in [
        (Some("ssh-ed25519"), "ssh-ed25519".to_string()),
        (None, Algorithm::MlDsa44Ed25519.as_str().to_string()),
    ] {
        let policy = Arc::new(Policy {
            saved,
            ..Policy::default()
        });
        connect(&params(&server, "pw"), policy.clone()).unwrap();
        let seen = policy.seen.lock().unwrap().clone().unwrap();
        assert_eq!(seen.algorithm, expected);
    }
}

#[test]
fn an_rsa_key_with_a_modern_signature_asks_nothing() {
    let (_dir, server) = rsa_server(Some(HashAlg::Sha256));
    let policy = Arc::new(Policy::default());
    let fs = connect(&params(&server, "pw"), policy.clone()).unwrap();
    assert!(!fs.protection().outdated_identity);
    assert_eq!(policy.asked.load(Ordering::SeqCst), 0);
}

#[test]
fn a_sha1_server_is_refused_or_accepted_before_the_login() {
    let (_dir, server) = rsa_server(None);
    let no = Arc::new(Policy::default());
    let err = connect(&params(&server, "pw"), no.clone()).unwrap_err();
    assert!(err.to_string().contains("declined"), "{err}");
    assert_eq!(no.asked.load(Ordering::SeqCst), 1);
    // A policy that says nothing about it refuses too.
    assert!(connect(&params(&server, "pw"), Arc::new(TrustAll)).is_err());
    assert_eq!(server.faults.logins.load(Ordering::SeqCst), 0);

    let yes = Arc::new(Policy {
        outdated: true,
        ..Policy::default()
    });
    let fs = connect(&params(&server, "pw"), yes.clone()).unwrap();
    assert!(fs.protection().outdated_identity);
    assert_eq!(yes.asked.load(Ordering::SeqCst), 1);
    assert_eq!(server.faults.logins.load(Ordering::SeqCst), 1);
}
