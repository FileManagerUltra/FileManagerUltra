//! Connection time limits, in a test binary of its own because the limit is process-wide.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use std::time::{Duration, Instant};

use fm_fs_sftp::testserver::TestServer;
use fm_fs_sftp::{
    AuthMethod, ConnectParams, HostKeyInfo, HostKeyVerdict, HostKeyVerifier, SecretString, connect,
    set_connect_limit_for_tests,
};

const LIMIT: Duration = Duration::from_secs(1);

/// Trusts the server after `0`, like a user who reads the question first.
struct Slow(Duration);
impl HostKeyVerifier for Slow {
    fn verify(&self, _: &HostKeyInfo) -> HostKeyVerdict {
        std::thread::sleep(self.0);
        HostKeyVerdict::Trust
    }
}

fn params(port: u16) -> ConnectParams {
    ConnectParams {
        host: "127.0.0.1".into(),
        port,
        user: "alice".into(),
        auth: AuthMethod::Password(SecretString::from("pw")),
        start_dir: None,
        require_post_quantum: false,
    }
}

#[test]
fn a_slow_answer_does_not_run_into_the_connection_limit() {
    set_connect_limit_for_tests(LIMIT);
    let dir = tempfile::tempdir().unwrap();
    let server = TestServer::start(dir.path(), "alice", "pw").unwrap();
    // Past both the handshake limit and the overall one (twice as long).
    connect(&params(server.port()), Arc::new(Slow(LIMIT * 3))).unwrap();
}

/// Accepts the TCP connection and then says nothing.
#[test]
fn a_silent_server_still_times_out() {
    set_connect_limit_for_tests(LIMIT);
    let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let started = Instant::now();
    let port = silent.local_addr().unwrap().port();
    let err = connect(&params(port), Arc::new(Slow(Duration::ZERO))).unwrap_err();
    assert!(err.to_string().contains("timed out"), "{err}");
    assert!(started.elapsed() < LIMIT * 4);
}
