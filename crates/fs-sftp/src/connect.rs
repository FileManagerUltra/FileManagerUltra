//! Connecting: TCP + SSH handshake, host-key check, authentication, SFTP subsystem.
//!
//! Every error message is built from fixed strings plus host/user — never from the
//! password, a passphrase, or a library error that might echo input.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use fm_vfs::{Authority, FmError};
use russh::client;
use russh::keys::{HashAlg, PrivateKeyWithHashAlg, PublicKeyOrCertificate};
use russh_sftp::client::{RawSftpSession, SftpSession};
use secrecy::{ExposeSecret, SecretString};

use crate::algorithms;
use crate::fs::SftpFs;
use crate::rt;
use crate::trace::Trace;
use crate::waits::Waits;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);

/// Shorter limit for a test binary of its own, so it need not sit out the real one.
#[cfg(feature = "test-server")]
static TEST_LIMIT: std::sync::OnceLock<Duration> = std::sync::OnceLock::new();

#[cfg(feature = "test-server")]
#[doc(hidden)]
pub fn set_connect_limit_for_tests(limit: Duration) {
    let _ = TEST_LIMIT.set(limit);
}

fn connect_limit() -> Duration {
    #[cfg(feature = "test-server")]
    if let Some(limit) = TEST_LIMIT.get() {
        return *limit;
    }
    CONNECT_TIMEOUT
}

const NO_POST_QUANTUM: &str = "This server has no post-quantum encryption, which is required in Preferences > Connections. Update the server, or turn that setting off";
const MAX_FIELD_BYTES: usize = 1024;

/// How to prove who we are. Secrets live in zeroizing types and are never printed.
pub enum AuthMethod {
    Password(SecretString),
    Key {
        path: PathBuf,
        passphrase: Option<SecretString>,
    },
}

impl std::fmt::Debug for AuthMethod {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Password(_) => f.write_str("AuthMethod::Password(..)"),
            Self::Key { path, .. } => write!(f, "AuthMethod::Key({})", path.display()),
        }
    }
}

impl Clone for AuthMethod {
    fn clone(&self) -> Self {
        match self {
            Self::Password(p) => Self::Password(SecretString::from(p.expose_secret().to_string())),
            Self::Key { path, passphrase } => Self::Key {
                path: path.clone(),
                passphrase: passphrase
                    .as_ref()
                    .map(|p| SecretString::from(p.expose_secret().to_string())),
            },
        }
    }
}

/// Everything needed to open one connection.
#[derive(Debug, Clone)]
pub struct ConnectParams {
    pub host: String,
    pub port: u16,
    pub user: String,
    pub auth: AuthMethod,
    /// Directory to open first; `None` = the server's default (home).
    pub start_dir: Option<String>,
    /// Refuse servers without a post-quantum key exchange (before any login).
    pub require_post_quantum: bool,
}

/// How a connection is protected, as negotiated in the SSH handshake.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Protection {
    /// The key exchange holds against a quantum computer.
    pub post_quantum: bool,
    /// Name of the key exchange method.
    pub key_exchange: String,
    /// The server proved its identity with a SHA-1 signature.
    pub outdated_identity: bool,
}

impl ConnectParams {
    /// The registry/URI authority; the default port is left implicit.
    pub fn authority(&self) -> Authority {
        Authority {
            user: Some(self.user.clone()),
            host: self.host.clone(),
            port: if self.port == 22 {
                None
            } else {
                Some(self.port)
            },
        }
    }

    pub fn validate(&self) -> Result<(), FmError> {
        let bad = |what: &str| FmError::InvalidParams(format!("sftp {what} is invalid"));
        let field_ok = |s: &str| {
            !s.is_empty()
                && s.len() <= MAX_FIELD_BYTES
                && !s.chars().any(|c| c.is_control() || c == '/' || c == '@')
                && !s.contains(char::is_whitespace)
        };
        if !field_ok(&self.host) {
            return Err(bad("host"));
        }
        if self.user.is_empty()
            || self.user.len() > MAX_FIELD_BYTES
            || self.user.chars().any(|c| c.is_control() || c == '/')
        {
            return Err(bad("user name"));
        }
        if self.port == 0 {
            return Err(bad("port"));
        }
        if let Some(dir) = &self.start_dir
            && (dir.len() > fm_vfs::MAX_PATH_BYTES || dir.chars().any(|c| c.is_control()))
        {
            return Err(bad("start directory"));
        }
        Ok(())
    }
}

/// A server key presented during the handshake.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostKeyInfo {
    pub host: String,
    pub port: u16,
    pub algorithm: String,
    /// `SHA256:<base64>` as printed by OpenSSH.
    pub fingerprint: String,
    /// OpenSSH public-key line (`ssh-ed25519 AAAA…`), for the known-hosts file.
    pub openssh: String,
}

/// Answer from the host-key policy. `Reject` carries an actionable message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostKeyVerdict {
    Trust,
    Reject(String),
}

/// Decides whether to trust a server key. Called from a blocking-friendly thread, so an
/// implementation may wait for the user.
pub trait HostKeyVerifier: Send + Sync {
    fn verify(&self, info: &HostKeyInfo) -> HostKeyVerdict;

    /// The type of the key on file for this server (`ssh-ed25519`), so it is asked for first.
    fn saved_algorithm(&self, _host: &str, _port: u16) -> Option<String> {
        None
    }

    /// The server (whose key passed [`Self::verify`]) can prove its identity only with a
    /// SHA-1 signature. Asked before any login; refused unless an implementation agrees.
    fn accept_outdated(&self, _info: &HostKeyInfo) -> HostKeyVerdict {
        HostKeyVerdict::Reject("the server uses outdated security".into())
    }
}

/// Trusts nothing: the safe default for tests that must not connect.
pub struct RejectAll;

impl HostKeyVerifier for RejectAll {
    fn verify(&self, _: &HostKeyInfo) -> HostKeyVerdict {
        HostKeyVerdict::Reject("host key not trusted".into())
    }
}

pub(crate) struct Handler {
    host: String,
    port: u16,
    verifier: Arc<dyn HostKeyVerifier>,
    rejection: Arc<Mutex<Option<String>>>,
    trace: Trace,
    waits: Arc<Waits>,
    /// The key of this connection, once verified.
    host_key: Option<HostKeyInfo>,
    /// Set by the first key exchange and kept current by later ones.
    protection: Arc<Mutex<Option<Protection>>>,
}

impl client::Handler for Handler {
    type Error = russh::Error;

    async fn auth_banner(
        &mut self,
        banner: &str,
        _session: &mut client::Session,
    ) -> Result<(), Self::Error> {
        self.trace.emit(|| {
            let text: String = banner.trim().chars().take(500).collect();
            format!("server banner: {text}")
        });
        Ok(())
    }

    async fn kex_done(
        &mut self,
        _shared_secret: Option<&[u8]>,
        names: &russh::Names,
        _session: &mut client::Session,
    ) -> Result<(), Self::Error> {
        self.trace.emit(|| {
            format!(
                "key exchange done: kex {}, host key {}, cipher {}/{}, mac {}/{}, compression {:?}/{:?}",
                names.kex.as_ref(),
                names.key,
                names.client_cipher.as_ref(),
                names.server_cipher.as_ref(),
                names.client_mac.as_ref(),
                names.server_mac.as_ref(),
                names.client_compression,
                names.server_compression,
            )
        });
        let now = Protection {
            post_quantum: algorithms::is_post_quantum(names.kex.as_ref()),
            key_exchange: names.kex.as_ref().to_string(),
            outdated_identity: algorithms::is_outdated_signature(&names.key),
        };
        let before = self.protection.lock().ok().and_then(|p| p.clone());
        let accepted = before.as_ref().is_some_and(|p| p.outdated_identity);
        if now.outdated_identity && !accepted {
            // Only the first exchange may ask; a later one must not get weaker.
            if before.is_some() {
                self.note("the server switched to outdated security");
                return Err(russh::Error::UnknownKey);
            }
            let Some(info) = self.host_key.clone() else {
                return Err(russh::Error::UnknownKey);
            };
            if !self.ask(move |v| v.accept_outdated(&info)).await {
                return Err(russh::Error::UnknownKey);
            }
        }
        if let Ok(mut slot) = self.protection.lock() {
            *slot = Some(now);
        }
        Ok(())
    }

    async fn check_server_key(
        &mut self,
        key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        let PublicKeyOrCertificate::PublicKey { key, .. } = key else {
            self.note("host certificates are not supported");
            self.trace
                .emit(|| "host key: a certificate was offered, which is not supported".into());
            return Ok(false);
        };
        let info = HostKeyInfo {
            host: self.host.clone(),
            port: self.port,
            algorithm: key.algorithm().to_string(),
            fingerprint: key.fingerprint(HashAlg::Sha256).to_string(),
            openssh: key.to_openssh().unwrap_or_default(),
        };
        self.trace
            .emit(|| format!("host key offered: {} {}", info.algorithm, info.fingerprint));
        self.host_key = Some(info.clone());
        Ok(self.ask(move |v| v.verify(&info)).await)
    }
}

impl Handler {
    /// Put a question to the verifier, which may wait for the user.
    async fn ask(
        &self,
        question: impl FnOnce(&dyn HostKeyVerifier) -> HostKeyVerdict + Send + 'static,
    ) -> bool {
        let verifier = self.verifier.clone();
        let waiting = self.waits.begin();
        let verdict = tokio::task::spawn_blocking(move || question(verifier.as_ref()))
            .await
            .unwrap_or_else(|_| HostKeyVerdict::Reject("host key check failed".into()));
        drop(waiting);
        match verdict {
            HostKeyVerdict::Trust => {
                self.trace.emit(|| "host key accepted".into());
                true
            }
            HostKeyVerdict::Reject(why) => {
                self.trace.emit(|| format!("host key rejected: {why}"));
                self.note(&why);
                false
            }
        }
    }

    fn note(&self, why: &str) {
        if let Ok(mut slot) = self.rejection.lock() {
            *slot = Some(why.to_string());
        }
    }
}

/// Open a connection (blocking; run on the `sftp` lane).
/// `~` and `~/…` mean the home folder, as in a shell.
fn expand_home(path: &std::path::Path) -> PathBuf {
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"));
    match (path.strip_prefix("~"), home) {
        (Ok(rest), Some(home)) => PathBuf::from(home).join(rest),
        _ => path.to_path_buf(),
    }
}

/// `~` / `~/x` against the remote home; any other path is used as given.
fn expand_remote_home(dir: &str, home: &str) -> String {
    match dir.strip_prefix('~') {
        Some("") => home.to_string(),
        Some(rest) if rest.starts_with('/') => format!("{}{rest}", home.trim_end_matches('/')),
        _ => dir.to_string(),
    }
}

pub fn connect(
    params: &ConnectParams,
    verifier: Arc<dyn HostKeyVerifier>,
) -> Result<SftpFs, FmError> {
    connect_traced(params, verifier, Trace::default())
}

/// [`connect`] that also reports the handshake, authentication and every later SFTP
/// request of the returned connection to `trace`.
pub fn connect_traced(
    params: &ConnectParams,
    verifier: Arc<dyn HostKeyVerifier>,
    trace: Trace,
) -> Result<SftpFs, FmError> {
    let started = Instant::now();
    trace.emit(|| {
        let auth = match &params.auth {
            AuthMethod::Password(_) => "password".to_string(),
            AuthMethod::Key { path, .. } => format!("public key {}", path.display()),
        };
        format!(
            "connecting to {}:{} as {} (auth: {auth})",
            params.host, params.port, params.user
        )
    });
    let result = connect_inner(params, verifier, trace.clone());
    trace.emit(|| match &result {
        Ok(_) => format!("connected in {} ms", started.elapsed().as_millis()),
        Err(e) => format!(
            "connection failed after {} ms: {e}",
            started.elapsed().as_millis()
        ),
    });
    result
}

fn connect_inner(
    params: &ConnectParams,
    verifier: Arc<dyn HostKeyVerifier>,
    trace: Trace,
) -> Result<SftpFs, FmError> {
    params.validate()?;
    // Read the key before touching the network so a bad path fails fast.
    let key = match &params.auth {
        AuthMethod::Key { path, passphrase } => {
            if path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("ppk"))
            {
                return Err(FmError::backend(
                    "sftp",
                    "PuTTY .ppk keys are not supported; in PuTTYgen use Conversions > Export OpenSSH key",
                ));
            }
            let path = expand_home(path);
            let loaded = russh::keys::load_secret_key(
                &path,
                passphrase.as_ref().map(|p| p.expose_secret()),
            )
            .map_err(|_| {
                FmError::backend(
                    "sftp",
                    "cannot use the private key (unreadable, unsupported, or wrong passphrase)",
                )
            })?;
            Some(Arc::new(loaded))
        }
        AuthMethod::Password(_) => None,
    };
    let waits = Arc::new(Waits::default());
    let fut = connect_async(params, verifier, key, trace, waits.clone());
    match rt::block_on(async { waits.limit(connect_limit() * 2, fut).await })? {
        Some(result) => result,
        None => Err(FmError::backend(
            "sftp",
            format!(
                "Connection to {}:{} timed out. Check the server address, network or VPN, and firewall.",
                params.host, params.port
            ),
        )),
    }
}

async fn connect_async(
    params: &ConnectParams,
    verifier: Arc<dyn HostKeyVerifier>,
    key: Option<Arc<russh::keys::PrivateKey>>,
    trace: Trace,
    waits: Arc<Waits>,
) -> Result<SftpFs, FmError> {
    let host = params.host.as_str();
    let fail = |what: &str| FmError::backend("sftp", format!("{what} ({}@{host})", params.user));
    let rejection = Arc::new(Mutex::new(None));
    let protection = Arc::new(Mutex::new(None));
    let saved = verifier.saved_algorithm(&params.host, params.port);
    let handler = Handler {
        host: params.host.clone(),
        port: params.port,
        verifier,
        rejection: rejection.clone(),
        trace: trace.clone(),
        waits: waits.clone(),
        host_key: None,
        protection: protection.clone(),
    };
    let mut config = client::Config::default();
    config.keepalive_interval = Some(rt::keepalive_interval());
    config.keepalive_max = 3;
    // Request/reply traffic: Nagle + delayed ACK would add ~40 ms per round trip.
    config.nodelay = true;
    config.preferred = algorithms::preferred(saved.as_deref(), params.require_post_quantum);
    let addr = (params.host.clone(), params.port);
    let phase = Instant::now();
    trace.emit(|| {
        format!(
            "TCP connect and SSH handshake with {}:{}",
            params.host, params.port
        )
    });
    let connecting = client::connect(Arc::new(config), addr, handler);
    let mut session = match waits.limit(connect_limit(), connecting).await {
        Some(Ok(s)) => s,
        Some(Err(russh::Error::NoCommonAlgo {
            kind: russh::AlgorithmKind::Kex,
            ..
        })) if params.require_post_quantum => return Err(fail(NO_POST_QUANTUM)),
        Some(Err(_)) => {
            let why = rejection.lock().ok().and_then(|mut r| r.take());
            return Err(match why {
                Some(why) => FmError::backend("sftp", why),
                None => fail(
                    "Cannot reach the SFTP server. Check the server address, network or VPN, and firewall",
                ),
            });
        }
        None => {
            return Err(fail(
                "Connection timed out. Check the server address, network or VPN, and firewall",
            ));
        }
    };

    trace.emit(|| {
        format!(
            "SSH transport up in {} ms (keepalive {} s, TCP_NODELAY)",
            phase.elapsed().as_millis(),
            rt::keepalive_interval().as_secs()
        )
    });
    let phase = Instant::now();
    let user = params.user.clone();
    trace.emit(|| match &params.auth {
        AuthMethod::Password(_) => "SSH_MSG_USERAUTH_REQUEST: password".to_string(),
        AuthMethod::Key { .. } => "SSH_MSG_USERAUTH_REQUEST: publickey".to_string(),
    });
    let authed = match (&params.auth, key) {
        (AuthMethod::Password(pw), _) => session
            .authenticate_password(user, pw.expose_secret())
            .await
            .map(|r| r.success()),
        (AuthMethod::Key { .. }, Some(key)) => {
            let hash = session
                .best_supported_rsa_hash()
                .await
                .ok()
                .flatten()
                .flatten();
            session
                .authenticate_publickey(user, PrivateKeyWithHashAlg::new(key, hash))
                .await
                .map(|r| r.success())
        }
        (AuthMethod::Key { .. }, None) => Ok(false),
    };
    trace.emit(|| match &authed {
        Ok(true) => format!(
            "SSH_MSG_USERAUTH_SUCCESS after {} ms",
            phase.elapsed().as_millis()
        ),
        Ok(false) => "SSH_MSG_USERAUTH_FAILURE".to_string(),
        Err(_) => "authentication could not complete".to_string(),
    });
    match authed {
        Ok(true) => {}
        Ok(false) => {
            return Err(FmError::PermissionDenied(format!(
                "authentication failed for {}@{host}",
                params.user
            )));
        }
        Err(_) => return Err(fail("authentication could not complete")),
    }

    let cfg = russh_sftp::client::Config::default();
    trace.emit(|| {
        "SSH_MSG_CHANNEL_OPEN session, subsystem sftp (2 channels: files, directories)".into()
    });
    let sftp = SftpSession::new_with_config(open_sftp(&session, &fail).await?, cfg.clone())
        .await
        .map_err(|_| fail("sftp handshake failed"))?;
    let dir = RawSftpSession::new_with_config(open_sftp(&session, &fail).await?, cfg);
    let version = dir
        .init()
        .await
        .map_err(|_| fail("sftp handshake failed"))?;
    trace.emit(|| {
        let mut extensions: Vec<&str> = version.extensions.keys().map(String::as_str).collect();
        extensions.sort_unstable();
        format!(
            "SSH_FXP_INIT → SSH_FXP_VERSION {}, extensions: {}",
            version.version,
            if extensions.is_empty() {
                "none".to_string()
            } else {
                extensions.join(", ")
            }
        )
    });

    // The server's default folder is the home folder; `~` and `~/x` are resolved against it
    // because the SFTP protocol knows no tilde.
    let default = sftp
        .canonicalize(".")
        .await
        .map_err(|_| fail("cannot resolve the start directory"))?;
    let start = match params.start_dir.as_deref().map(str::trim) {
        None | Some("") => default.clone(),
        Some(dir) => expand_remote_home(dir, &default),
    };
    let home = sftp.canonicalize(&start).await.unwrap_or(default);
    trace.emit(|| format!("SSH_FXP_REALPATH {start} → {home}"));

    Ok(SftpFs::from_parts(
        session,
        sftp,
        dir,
        params.authority(),
        home,
        trace,
        protection,
    ))
}

async fn open_sftp(
    session: &client::Handle<Handler>,
    fail: &impl Fn(&str) -> FmError,
) -> Result<impl tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static, FmError> {
    let channel = session
        .channel_open_session()
        .await
        .map_err(|_| fail("cannot open a channel"))?;
    channel
        .request_subsystem(true, "sftp")
        .await
        .map_err(|_| fail("the server refused the sftp subsystem"))?;
    Ok(channel.into_stream())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_tilde_resolves_against_the_remote_home() {
        assert_eq!(expand_remote_home("~", "/home/a"), "/home/a");
        assert_eq!(expand_remote_home("~/src", "/home/a"), "/home/a/src");
        assert_eq!(expand_remote_home("~/src", "/"), "/src");
        assert_eq!(expand_remote_home("/srv", "/home/a"), "/srv");
        assert_eq!(expand_remote_home("~bob", "/home/a"), "~bob");
        assert_eq!(expand_remote_home("rel", "/home/a"), "rel");
    }

    #[test]
    fn tilde_means_home_and_other_paths_are_untouched() {
        let abs = std::path::Path::new("/etc/key");
        assert_eq!(expand_home(abs), abs);
        let expanded = expand_home(std::path::Path::new("~/.ssh/id_rsa"));
        assert!(expanded.ends_with(".ssh/id_rsa"));
        if std::env::var_os("HOME").is_some() {
            assert!(!expanded.starts_with("~"));
        }
    }
}
