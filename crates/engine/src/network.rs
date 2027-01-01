//! The Network folder: opening it, and the "Authentication Required" sign-in for hosts
//! found there (capability `network-browsing`).
//!
//! Passwords are only ever held as `SecretString`s in memory; nothing here touches disk.

use std::collections::HashMap;
use std::time::Duration;

use fm_fs_sftp::{AuthMethod, ConnectParams};
use fm_fs_smb::{ConnectParams as SmbParams, SecretString};
use fm_layout::{PaneId, TreeState};
use fm_vfs::{FmError, Scheme, VfsUri};

use crate::remote::{ConnState, SftpPrompt, conn_key, is_login_refused};
use crate::session::Session;

pub const DEFAULT_DOMAIN: &str = "WORKGROUP";

/// The open sign-in popup.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoginPrompt {
    /// Where the user was headed; the connect lands there.
    pub uri: VfsUri,
    pub host: String,
    pub port: Option<u16>,
    /// Why the previous attempt failed, shown inside the popup.
    pub error: Option<String>,
    pub user: String,
    pub domain: String,
    /// The focused pane was on `uri`, so it should follow the connect.
    pub navigate: bool,
    /// Connect to Server: the popup also asks for the host, port, share and encryption.
    pub manual: bool,
}

/// The extra fields of a manual connect.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Manual {
    pub host: String,
    pub port: Option<u16>,
    pub share: String,
    pub require_encryption: bool,
}

/// How long a typed password may be kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Remember {
    /// Use it for this connect only.
    Forget,
    /// Keep it in memory until the app quits (never written to disk).
    Session,
}

impl Remember {
    fn parse(s: &str) -> Option<Self> {
        match s {
            "forget" => Some(Self::Forget),
            "session" => Some(Self::Session),
            _ => None,
        }
    }
}

struct Cred {
    user: String,
    domain: Option<String>,
    password: SecretString,
}

/// Logins remembered "until you quit", per `host[:port]`.
#[derive(Default)]
pub struct CredCache(HashMap<String, Cred>);

impl std::fmt::Debug for CredCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CredCache")
            .field("hosts", &self.0.len())
            .finish_non_exhaustive()
    }
}

fn cache_key(host: &str, port: Option<u16>) -> String {
    match port {
        Some(p) => format!("{}:{p}", host.to_lowercase()),
        None => host.to_lowercase(),
    }
}

impl CredCache {
    fn put(&mut self, p: &SmbParams) {
        self.0.insert(
            cache_key(&p.host, p.port),
            Cred {
                user: p.user.clone(),
                domain: p.domain.clone(),
                password: p.password.clone(),
            },
        );
    }

    pub fn forget(&mut self, host: &str, port: Option<u16>) {
        self.0.remove(&cache_key(host, port));
    }

    pub fn contains(&self, host: &str, port: Option<u16>) -> bool {
        self.0.contains_key(&cache_key(host, port))
    }

    fn params(&self, host: &str, port: Option<u16>, timeout: Duration) -> Option<SmbParams> {
        let c = self.0.get(&cache_key(host, port))?;
        Some(SmbParams {
            host: host.to_string(),
            port,
            share: String::new(),
            user: c.user.clone(),
            domain: c.domain.clone(),
            password: c.password.clone(),
            timeout,
            require_encryption: false,
            anonymous_uri: true,
        })
    }
}

impl Session {
    pub(crate) fn sftp_retry_prompt(
        &self,
        params: &ConnectParams,
        navigate: bool,
        landing: Option<VfsUri>,
    ) -> SftpPrompt {
        let profile = self.prefs.profiles.iter().find(|p| {
            p.protocol == crate::prefs::Protocol::Sftp
                && p.host == params.host
                && p.port == params.port
                && p.user == params.user
        });
        SftpPrompt {
            landing,
            navigate,
            host: params.host.clone(),
            port: Some(params.port),
            user: params.user.clone(),
            key_path: match &params.auth {
                AuthMethod::Key { path, .. } => path.to_string_lossy().into_owned(),
                AuthMethod::Password(_) => String::new(),
            },
            start_dir: params.start_dir.clone().unwrap_or_default(),
            save_as: profile.map(|p| p.name.clone()).unwrap_or_default(),
            ..SftpPrompt::default()
        }
    }

    fn smb_timeout(&self) -> Duration {
        Duration::from_secs(self.prefs.remote_timeout_secs.clamp(1, 600))
    }

    /// Point `pane` at the Network folder (tree rooted there).
    pub fn open_network(&mut self, pane: PaneId) -> Result<(), FmError> {
        let net = VfsUri::network();
        let state = self
            .layout
            .state_mut(pane)
            .ok_or_else(|| FmError::NotFound(format!("pane {pane}")))?;
        state.tree = TreeState::new(net.clone());
        state.navigate(net.clone());
        self.refresh_read(net).map(|_| ())
    }

    /// A read of an unconnected `sftp://` address signs in: silently with a password kept for
    /// this run, otherwise through the connect popup. `true` when handled.
    pub(crate) fn needs_sftp_login(&mut self, uri: &VfsUri) -> bool {
        let navigate = self
            .layout
            .state(self.layout.focused())
            .is_some_and(|st| st.location == *uri);
        self.needs_sftp_login_to(uri, navigate)
    }

    pub(crate) fn needs_sftp_login_to(&mut self, uri: &VfsUri, navigate: bool) -> bool {
        if uri.scheme() != Scheme::Sftp || self.backends.get_for(uri).is_some() {
            return false;
        }
        let auth = uri.authority();
        if self.remote.sftp_prompt.is_some()
            || matches!(
                self.remote.state(Scheme::Sftp, auth),
                Some(ConnState::Connecting)
            )
        {
            return true;
        }
        let port = auth.port.unwrap_or(22);
        let user = auth.user.clone().unwrap_or_default();
        let profile = self
            .prefs
            .profiles
            .iter()
            .find(|p| {
                p.protocol == crate::prefs::Protocol::Sftp
                    && p.host == auth.host
                    && p.port == port
                    && (user.is_empty() || p.user == user)
            })
            .cloned();
        let user = profile.as_ref().map_or(user, |p| p.user.clone());
        let start_dir = profile.as_ref().and_then(|p| p.start_dir.clone());
        let key_path = profile.as_ref().and_then(|p| p.key_path.clone());
        if let Some(password) = self
            .remote
            .sftp_creds
            .get(&sftp_cred_key(&user, &auth.host, port))
        {
            let params = ConnectParams {
                host: auth.host.clone(),
                port,
                user,
                auth: AuthMethod::Password(password.clone()),
                start_dir,
                require_post_quantum: false, // set when connecting
            };
            let mut retry = self.sftp_retry_prompt(&params, navigate, Some(uri.clone()));
            if let Err(err) = self.connect_sftp_to(params, navigate, Some(uri.clone())) {
                retry.error = Some(err.to_string());
                self.remote.sftp_prompt = Some(retry);
            }
            return true;
        }
        self.remote.sftp_prompt = Some(SftpPrompt {
            landing: Some(uri.clone()),
            navigate,
            host: auth.host.clone(),
            port: auth.port,
            user,
            key_path: key_path.unwrap_or_default(),
            start_dir: start_dir.unwrap_or_default(),
            save_as: profile.map(|p| p.name).unwrap_or_default(),
            editing: false,
            error: None,
        });
        true
    }

    /// Open the SFTP connect popup empty (Connect…).
    pub fn open_sftp_connect(&mut self) {
        self.remote.sftp_prompt = Some(SftpPrompt {
            navigate: true,
            ..SftpPrompt::default()
        });
    }

    /// Open the popup for a new saved server, its name filled in as the first free
    /// "Connection N" (the Servers folder's add button).
    pub fn add_server(&mut self) {
        let name = next_server_name(self.prefs.profiles.iter().map(|p| p.name.as_str()));
        self.remote.sftp_prompt = Some(SftpPrompt {
            navigate: true,
            save_as: name,
            ..SftpPrompt::default()
        });
    }

    /// Open the popup filled from the saved server `name` (Edit).
    pub fn edit_server(&mut self, name: &str) -> Result<(), FmError> {
        let p = self
            .prefs
            .profiles
            .iter()
            .find(|p| p.name == name && p.protocol == crate::prefs::Protocol::Sftp)
            .cloned()
            .ok_or_else(|| FmError::NotFound(format!("saved server {name}")))?;
        self.remote.sftp_prompt = Some(SftpPrompt {
            landing: None,
            navigate: true,
            host: p.host,
            port: (p.port != 22).then_some(p.port),
            user: p.user,
            key_path: p.key_path.unwrap_or_default(),
            start_dir: p.start_dir.unwrap_or_default(),
            save_as: p.name,
            editing: true,
            error: None,
        });
        Ok(())
    }

    /// Popup answer "Cancel": a folder that asked for the login goes back to closed.
    pub fn cancel_sftp_prompt(&mut self) {
        if let Some(landing) = self.remote.sftp_prompt.take().and_then(|p| p.landing) {
            self.abandon(&landing);
        }
    }

    /// A read of `uri` found no backend. For a user-less `smb://` host this signs in: with a
    /// remembered login straight away, otherwise through the popup. `true` when handled.
    pub(crate) fn needs_login(&mut self, uri: &VfsUri) -> bool {
        let navigate = self
            .layout
            .state(self.layout.focused())
            .is_some_and(|st| st.location == *uri);
        self.needs_login_to(uri, navigate)
    }

    /// [`Self::needs_login`] with the landing choice made by the caller: `navigate` opens
    /// `uri` in the focused pane once connected (`nav.open` keeps the pane where it is until
    /// then, as for SFTP).
    pub(crate) fn needs_login_to(&mut self, uri: &VfsUri, navigate: bool) -> bool {
        let auth = uri.authority();
        if uri.scheme() != Scheme::Smb || self.backends.get_for(uri).is_some() {
            return false;
        }
        if self.remote.login_prompt.is_some()
            || matches!(
                self.remote.state(Scheme::Smb, auth),
                Some(ConnState::Connecting)
            )
        {
            return true;
        }
        if auth.user.is_none()
            && let Some(params) =
                self.remote
                    .creds
                    .params(&auth.host, auth.port, self.smb_timeout())
        {
            if let Err(err) = self.connect_smb_to(params, navigate, Some(uri.clone())) {
                self.notice = Some(err.to_string());
            }
            return true;
        }
        self.remote.login_prompt = Some(LoginPrompt {
            uri: uri.clone(),
            host: auth.host.clone(),
            port: auth.port,
            error: None,
            user: auth.user.clone().unwrap_or_default(),
            domain: DEFAULT_DOMAIN.to_string(),
            navigate,
            manual: false,
        });
        true
    }

    /// Open the popup for a server that was not discovered (Connect to Server).
    pub fn open_manual_login(&mut self) {
        self.remote.login_prompt = Some(LoginPrompt {
            uri: VfsUri::network(),
            host: String::new(),
            port: None,
            error: None,
            user: String::new(),
            domain: DEFAULT_DOMAIN.to_string(),
            navigate: true,
            manual: true,
        });
    }

    /// Submit the popup. A bad login keeps the popup open.
    pub fn submit_login(
        &mut self,
        user: String,
        password: String,
        domain: Option<String>,
        remember: Remember,
        manual: Option<Manual>,
    ) -> Result<(), FmError> {
        let prompt = self
            .remote
            .login_prompt
            .clone()
            .ok_or_else(|| FmError::NotFound("sign-in prompt".to_string()))?;
        let (host, port, share, require_encryption, landing) = if prompt.manual {
            let mut m =
                manual.ok_or_else(|| FmError::InvalidParams("host is required".to_string()))?;
            m.host = fm_fs_smb::normalize_host(&m.host)?;
            let shown_port = m.port.map(|p| format!(":{p}")).unwrap_or_default();
            let landing = VfsUri::parse(&format!("smb://{}{shown_port}/{}", m.host, m.share))
                .map_err(|_| FmError::InvalidParams("invalid host or share".to_string()))?;
            (m.host, m.port, m.share, m.require_encryption, landing)
        } else {
            (
                prompt.host.clone(),
                prompt.port,
                String::new(),
                false,
                prompt.uri.clone(),
            )
        };
        let params = SmbParams {
            host,
            port,
            share,
            user,
            domain: domain.filter(|d| !d.is_empty()),
            password: SecretString::from(password),
            timeout: self.smb_timeout(),
            require_encryption,
            // A typed `smb://user@host/` keeps its user in the address.
            anonymous_uri: landing.authority().user.is_none(),
        };
        params.validate()?;
        if remember == Remember::Session {
            self.remote.creds.put(&params);
        }
        self.remote.login_prompt = None;
        self.connect_smb_to(params, prompt.navigate, Some(landing))
            .map(|_| ())
    }

    /// Close the popup without connecting; the node the user opened goes back to closed.
    pub fn cancel_login(&mut self) {
        if let Some(prompt) = self.remote.login_prompt.take() {
            self.abandon(&prompt.uri);
        }
    }

    fn abandon(&mut self, uri: &VfsUri) {
        let mut roots = Vec::new();
        for state in self.layout.states.values_mut() {
            state.tree.collapse(uri);
            if state.location == *uri {
                let root = state.tree.root.clone();
                if matches!(root.scheme(), Scheme::Network | Scheme::Servers) {
                    state.navigate(root.clone());
                    roots.push(root);
                } else {
                    state.go_back();
                }
            }
        }
        for root in roots {
            if let Err(err) = self.ensure_read(root) {
                self.notice = Some(err.to_string());
            }
        }
    }

    /// A Network-folder connect failed: a refused login asks again (with the reason),
    /// anything else gives the node up and lets the caller show the error.
    pub(crate) fn network_login_failed(&mut self, landing: VfsUri, err: &FmError, navigate: bool) {
        if landing.scheme() != Scheme::Smb {
            self.abandon(&landing);
            return;
        }
        let auth = landing.authority().clone();
        let key = conn_key(Scheme::Smb, &auth);
        let (user, domain) = self
            .remote
            .connections()
            .find(|(k, _)| *k == key)
            .and_then(|(_, c)| c.smb_login())
            .map(|p| (p.user.clone(), p.domain.clone()))
            .unwrap_or_default();
        self.remote.creds.forget(&auth.host, auth.port);
        if is_login_refused(Scheme::Smb, err) {
            self.remote.login_prompt = Some(LoginPrompt {
                uri: landing,
                host: auth.host,
                port: auth.port,
                error: Some("Login failed. Check the user name, domain and password.".to_string()),
                user,
                domain: domain.unwrap_or_else(|| DEFAULT_DOMAIN.to_string()),
                navigate,
                manual: false,
            });
        } else {
            self.abandon(&landing);
        }
    }
}

/// Key of the run-only SFTP password cache.
pub(crate) fn sftp_cred_key(user: &str, host: &str, port: u16) -> String {
    format!("{user}@{host}:{port}")
}

use crate::file_cmds::object;
use crate::registry::{CommandSpec, Params};

/// `network.open` — show the Network folder in the focused pane.
pub fn open() -> CommandSpec {
    CommandSpec {
        id: "network.open",
        label: "Network",
        menu: &["File", "Network"],
        shortcut: None,
        params: "none",
        enabled: |_s| true,
        run: |s, _p: &Params| {
            let pane = s.layout.focused();
            if let Some(state) = s.layout.state_mut(pane)
                && !state.kind.is_files()
            {
                state.kind = fm_layout::PaneKind::Network;
            }
            s.open_network(pane)
        },
    }
}

/// `network.connect.dialog` — ask for a server by name (Connect to Server).
pub fn connect_dialog() -> CommandSpec {
    CommandSpec {
        id: "network.connect.dialog",
        label: "Connect to SMB Server…",
        menu: &["File", "Connect to SMB Server…"],
        shortcut: None,
        params: "none",
        enabled: |_s| true,
        run: |s, _p: &Params| {
            s.open_manual_login();
            Ok(())
        },
    }
}

/// `network.login` — answer the Authentication Required popup.
pub fn login() -> CommandSpec {
    CommandSpec {
        id: "network.login",
        label: "Connect",
        menu: &["File", "Network", "Connect"],
        shortcut: None,
        params: "user, password, domain?, remember?: \"forget\"|\"session\"; manual prompt: host, port?, share?, require_encryption?",
        enabled: |s| s.remote.login_prompt.is_some(),
        run: |s, params: &Params| {
            let map = object(params)?
                .ok_or_else(|| FmError::InvalidParams("user and password required".to_string()))?;
            let text = |key: &str| match map.get(key) {
                None | Some(Params::Null) => Ok(None),
                Some(v) => v
                    .as_str()
                    .map(|t| Some(t.to_string()))
                    .ok_or_else(|| FmError::InvalidParams(format!("{key} must be a string"))),
            };
            let user = text("user")?
                .ok_or_else(|| FmError::InvalidParams("user is required".to_string()))?;
            let password = text("password")?
                .ok_or_else(|| FmError::InvalidParams("password is required".to_string()))?;
            let remember = match text("remember")? {
                None => Remember::Forget,
                Some(r) => Remember::parse(&r).ok_or_else(|| {
                    FmError::InvalidParams("remember must be forget or session".to_string())
                })?,
            };
            let manual = match text("host")? {
                None => None,
                Some(host) => Some(Manual {
                    host,
                    port: match map.get("port") {
                        None | Some(Params::Null) => None,
                        Some(v) => Some(
                            v.as_u64()
                                .and_then(|p| u16::try_from(p).ok())
                                .filter(|p| *p != 0)
                                .ok_or_else(|| {
                                    FmError::InvalidParams("port must be 1-65535".to_string())
                                })?,
                        ),
                    },
                    share: text("share")?.unwrap_or_default(),
                    require_encryption: map
                        .get("require_encryption")
                        .and_then(Params::as_bool)
                        .unwrap_or(false),
                }),
            };
            s.submit_login(user, password, text("domain")?, remember, manual)
        },
    }
}

/// `network.login.cancel` — dismiss the popup.
pub fn cancel() -> CommandSpec {
    CommandSpec {
        id: "network.login.cancel",
        label: "Cancel",
        menu: &["File", "Network", "Cancel"],
        shortcut: None,
        params: "none",
        enabled: |s| s.remote.login_prompt.is_some(),
        run: |s, _p: &Params| {
            s.cancel_login();
            Ok(())
        },
    }
}

pub fn specs() -> Vec<CommandSpec> {
    vec![open(), connect_dialog(), login(), cancel()]
}

/// The first "Connection N" (N from 1) no saved server is called, names compared without
/// regard to case.
pub fn next_server_name<'a>(taken: impl Iterator<Item = &'a str>) -> String {
    let taken: std::collections::HashSet<String> = taken.map(str::to_lowercase).collect();
    (1..=taken.len() + 1)
        .map(|n| format!("Connection {n}"))
        .find(|name| !taken.contains(&name.to_lowercase()))
        .unwrap_or_else(|| format!("Connection {}", taken.len() + 1))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used, clippy::unwrap_used)]
    use super::*;
    use crate::dircache::DirState;
    use fm_testkit::MemFs;
    use serde_json::json;
    use std::sync::Arc;

    #[test]
    fn new_server_names_take_the_first_free_number() {
        assert_eq!(next_server_name([].into_iter()), "Connection 1");
        assert_eq!(
            next_server_name(["nas", "connection 1", "Connection 3"].into_iter()),
            "Connection 2"
        );
        assert_eq!(
            next_server_name(["Connection 1", "Connection 2"].into_iter()),
            "Connection 3"
        );
    }

    #[test]
    fn adding_a_server_opens_the_popup_with_a_free_name() {
        let mut s = Session::new().expect("session");
        s.prefs.profiles.push(crate::prefs::Profile {
            protocol: crate::prefs::Protocol::Sftp,
            name: "Connection 1".into(),
            host: "nas".into(),
            port: 22,
            user: "me".into(),
            key_path: None,
            start_dir: None,
            domain: None,
            share: None,
        });
        s.dispatch("servers.add", &json!({})).expect("add");
        let prompt = s.remote.sftp_prompt.as_ref().expect("popup");
        assert_eq!(prompt.save_as, "Connection 2");
        assert!(!prompt.editing, "a new server, not an edit");
        assert!(prompt.host.is_empty());
    }

    fn wait(s: &mut Session, mut done: impl FnMut(&Session) -> bool) {
        for _ in 0..400 {
            s.poll();
            if done(s) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("timed out");
    }

    fn listed(s: &Session, uri: &VfsUri) -> Vec<String> {
        match s.dirs.state(uri) {
            DirState::Ready { entries, .. } => entries.iter().map(|e| e.uri.to_string()).collect(),
            _ => Vec::new(),
        }
    }

    /// `\\192.168.0.5` typed in a Network pane: discovery never announced the host, yet
    /// it must appear under the Network tree root so the tree can show where you are.
    #[test]
    fn a_host_typed_by_address_joins_the_network_tree() {
        let mut s = Session::new().expect("session");
        s.backends
            .register_network(Arc::new(fm_discovery::NetworkFs::fixed(
                fm_discovery::HostList::new(),
            )));
        let share = VfsUri::parse("smb://192.168.0.5/media").expect("uri");
        let fs = MemFs::new().with_scheme(Scheme::Smb);
        fs.mkdirs(&share.join("films").expect("uri")).expect("dir");
        s.backends.register_at(share.authority(), Arc::new(fs));
        let pane = s.layout.focused();
        s.open_network(pane).expect("network");
        let net = VfsUri::network();
        wait(&mut s, |s| {
            matches!(s.dirs.state(&net), DirState::Ready { .. })
        });
        assert!(listed(&s, &net).is_empty());

        s.dispatch("nav.goto", &json!(null)).expect("edit");
        s.dispatch(
            "nav.goto.commit",
            &json!({"path": "\\\\192.168.0.5\\media"}),
        )
        .expect("go");
        let host = VfsUri::parse("smb://192.168.0.5/").expect("uri");
        wait(&mut s, |s| listed(s, &net).contains(&host.to_string()));
        let state = s.layout.state(pane).expect("pane");
        assert_eq!(state.location, share);
        assert_eq!(state.tree.root, net);
        assert!(
            state.tree.is_expanded(&host),
            "the host row opens to the share"
        );
    }
}
