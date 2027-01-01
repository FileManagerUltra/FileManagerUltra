//! Against a real OpenSSH server, to check that we agree with an implementation that is not
//! our own library. Ignored by default; start a server and run:
//!
//! `FM_SSHD=127.0.0.1:2222 FM_SSHD_USER=alice FM_SSHD_PASSWORD=… cargo test -p fm-fs-sftp
//! --test openssh -- --ignored --nocapture`
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io::{Read, Write};
use std::sync::Arc;
use std::time::Instant;

use fm_fs_sftp::{
    AuthMethod, ConnectParams, HostKeyInfo, HostKeyVerdict, HostKeyVerifier, SecretString, connect,
};
use fm_vfs::{Vfs, VfsUri, WriteOpts};

/// Trusts the server; `0` is the key type on file.
struct Trust(Option<String>);
impl HostKeyVerifier for Trust {
    fn verify(&self, info: &HostKeyInfo) -> HostKeyVerdict {
        println!("  host key {}", info.algorithm);
        if let Some(saved) = &self.0 {
            println!("  (on file: {saved})");
        }
        HostKeyVerdict::Trust
    }
    fn saved_algorithm(&self, _: &str, _: u16) -> Option<String> {
        self.0.clone()
    }
    fn accept_outdated(&self, _: &HostKeyInfo) -> HostKeyVerdict {
        println!("  outdated (SHA-1)");
        HostKeyVerdict::Trust
    }
}

#[test]
#[ignore = "needs an OpenSSH server (FM_SSHD)"]
fn a_real_openssh_server_works() {
    for addr in std::env::var("FM_SSHD").expect("FM_SSHD").split(',') {
        let (host, port) = addr.split_once(':').expect("host:port");
        let mut params = ConnectParams {
            host: host.into(),
            port: port.parse().unwrap(),
            user: std::env::var("FM_SSHD_USER").expect("FM_SSHD_USER"),
            auth: AuthMethod::Password(SecretString::from(
                std::env::var("FM_SSHD_PASSWORD").expect("FM_SSHD_PASSWORD"),
            )),
            start_dir: None,
            require_post_quantum: false,
        };
        println!("{addr}");
        for saved in [
            None,
            Some("ssh-ed25519".to_string()),
            Some("ssh-rsa".into()),
        ] {
            let started = Instant::now();
            let fs = connect(&params, Arc::new(Trust(saved))).unwrap();
            println!("  {:?} in {:?}", fs.protection(), started.elapsed());
            let uri = VfsUri::parse(&format!("{}/fm-test.bin", fs.start_uri().unwrap())).unwrap();
            let data = vec![7u8; 300_000];
            let mut w = fs.open_write(&uri, WriteOpts::default()).unwrap();
            w.write_all(&data).unwrap();
            w.flush().unwrap();
            drop(w);
            let mut back = Vec::new();
            fs.open_read(&uri).unwrap().read_to_end(&mut back).unwrap();
            assert!(back == data);
            fs.remove(&uri).unwrap();
        }
        params.require_post_quantum = true;
        match connect(&params, Arc::new(Trust(None))) {
            Ok(fs) => assert!(fs.protection().post_quantum),
            Err(e) => println!("  required: {e}"),
        }
    }
}
