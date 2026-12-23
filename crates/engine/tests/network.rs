#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Network folder + sign-in popup, driven through commands only.

use std::sync::Arc;
use std::time::{Duration, Instant};

use fm_discovery::{HostList, NetworkFs, Service};
use fm_engine::console::Source;
use fm_engine::reach::Unreachable;
use fm_engine::{DirState, Session};
use fm_layout::PaneKind;
use fm_vfs::{Scheme, VfsUri};
use serde_json::json;

fn pump(s: &mut Session, what: &str, mut done: impl FnMut(&mut Session) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        s.poll();
        if done(s) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn session() -> Session {
    let hosts = HostList::new();
    // Port 1 on loopback refuses at once, so a connect fails fast without a server.
    hosts.upsert("a", "nas", "10.9.9.9".parse().unwrap(), Service::Smb, 445);
    hosts.upsert("b", "pi", "10.9.9.8".parse().unwrap(), Service::Sftp, 22);
    let mut s = Session::new().unwrap();
    s.backends
        .register_network(Arc::new(NetworkFs::fixed(hosts)));
    // No test asks the network whether a typed server is there.
    s.reach.set_probe(|_, _| Ok(()));
    s
}

/// Wait for the answer whether the typed server is there.
fn answered(s: &mut Session) {
    pump(s, "the server check", |s| !s.reach.is_busy());
}

fn smb_host() -> VfsUri {
    VfsUri::parse("smb://10.9.9.9/").unwrap()
}

#[test]
fn network_open_roots_the_tree_and_lists_hosts() {
    let mut s = session();
    s.dispatch("network.open", &json!(null)).unwrap();
    let pane = s.layout.focused();
    let st = s.layout.state(pane).unwrap();
    assert_eq!(st.location, VfsUri::network());
    assert_eq!(st.tree.root, VfsUri::network());
    pump(&mut s, "network listing", |s| {
        s.dirs.state(&VfsUri::network()).is_ready()
    });
    let DirState::Ready { entries, .. } = s.dirs.state(&VfsUri::network()) else {
        panic!("not ready");
    };
    let names: Vec<_> = entries.iter().map(|e| e.name.clone()).collect();
    // `pi` offers only SFTP: the SFTP pane lists it, not the Network folder.
    assert_eq!(names, ["nas (File Sharing)"]);
}

#[test]
fn pane_kind_network_works_and_is_read_only() {
    let mut s = session();
    s.dispatch("pane.kind.set", &json!({"kind": "network"}))
        .unwrap();
    let pane = s.layout.focused();
    assert_ne!(s.layout.state(pane).unwrap().kind, PaneKind::Sftp);
    assert!(s.dispatch("nav.mkdir", &json!({"name": "x"})).is_err());
}

#[test]
fn opening_an_unconnected_host_asks_for_a_login_not_an_error() {
    let mut s = session();
    s.dispatch("network.open", &json!(null)).unwrap();
    let uri = smb_host();
    s.ensure_read(uri.clone()).unwrap();
    let prompt = s.remote.login_prompt.clone().expect("popup");
    assert_eq!(prompt.host, "10.9.9.9");
    assert_eq!(prompt.domain, "WORKGROUP");
    assert!(prompt.error.is_none());
    assert!(s.notice.is_none());
    // Asking again while the popup is open does not stack another.
    s.ensure_read(uri).unwrap();
    assert!(s.remote.login_prompt.is_some());
}

#[test]
fn cancel_closes_the_popup_and_collapses_the_host() {
    let mut s = session();
    s.dispatch("network.open", &json!(null)).unwrap();
    let uri = smb_host();
    let pane = s.layout.focused();
    s.layout.state_mut(pane).unwrap().tree.expand(uri.clone());
    s.ensure_read(uri.clone()).unwrap();
    s.dispatch("network.login.cancel", &json!(null)).unwrap();
    assert!(s.remote.login_prompt.is_none());
    assert!(!s.layout.state(pane).unwrap().tree.is_expanded(&uri));
}

#[test]
fn login_command_rejects_bad_params_and_keeps_the_popup() {
    let mut s = session();
    assert!(
        s.dispatch("network.login", &json!({"user": "a", "password": "b"}))
            .is_err()
    );
    s.ensure_read(smb_host()).unwrap();
    for bad in [
        json!(null),
        json!({}),
        json!({"user": "a"}),
        json!({"user": "", "password": "x"}),
        json!({"user": "a", "password": "x", "remember": "forever"}),
        json!({"user": 7, "password": "x"}),
        json!({"user": "a\nb", "password": "x"}),
    ] {
        assert!(s.dispatch("network.login", &bad).is_err(), "{bad}");
        assert!(s.remote.login_prompt.is_some(), "{bad}");
    }
}

#[test]
fn manual_unc_login_uses_the_bare_host_for_navigation_and_credentials() {
    let mut s = session();
    s.dispatch("network.connect.dialog", &json!(null)).unwrap();
    s.dispatch(
        "network.login",
        &json!({
            "host": r"\\127.0.0.1",
            "port": 1,
            "user": "alice",
            "password": "test-secret",
            "remember": "session"
        }),
    )
    .unwrap();
    assert!(s.remote.login_prompt.is_none());
    assert!(s.remote.remembers_login("127.0.0.1", Some(1)));
    let server = VfsUri::parse("smb://127.0.0.1:1/").unwrap();
    assert_eq!(
        s.remote.state(Scheme::Smb, server.authority()),
        Some(&fm_engine::remote::ConnState::Connecting)
    );
}

#[test]
fn invalid_unc_path_keeps_manual_login_open_and_profiles_store_normalized_hosts() {
    let mut s = session();
    s.dispatch("network.connect.dialog", &json!(null)).unwrap();
    assert!(
        s.dispatch(
            "network.login",
            &json!({"host": r"\\nas\share", "user": "alice", "password": "test-secret"})
        )
        .is_err()
    );
    assert!(s.remote.login_prompt.is_some());
    s.dispatch(
            "remote.profile.save",
            &json!({"protocol": "smb", "name": "UNC server", "host": r"\\192.168.0.50\", "user": "alice"})
        ).unwrap();
    let profile = s
        .prefs
        .profiles
        .iter()
        .find(|p| p.name == "UNC server")
        .unwrap();
    assert_eq!(profile.host, "192.168.0.50");
    s.dispatch("network.login.cancel", &json!(null)).unwrap();
}

#[test]
fn a_failed_connect_closes_the_popup_and_reports() {
    let mut s = session();
    let uri = VfsUri::parse("smb://127.0.0.1:1/").unwrap();
    s.ensure_read(uri).unwrap();
    s.dispatch(
        "network.login",
        &json!({"user": "alice", "password": "s3cret", "remember": "session"}),
    )
    .unwrap();
    assert!(s.remote.login_prompt.is_none());
    pump(&mut s, "failed connect", |s| {
        s.notice.is_some() || s.remote.login_prompt.is_some()
    });
    assert!(
        s.remote.login_prompt.is_none(),
        "unreachable is not a bad login"
    );
    let notice = s.notice.clone().unwrap_or_default();
    assert!(!notice.contains("s3cret"), "{notice}");
    assert!(
        !s.remote.remembers_login("127.0.0.1", Some(1)),
        "failures forget the login"
    );
}

#[test]
fn typed_smb_host_opens_the_popup() {
    let mut s = session();
    s.dispatch("nav.goto", &json!(null)).unwrap();
    s.dispatch("nav.goto.commit", &json!({"path": "smb://10.9.9.9/"}))
        .unwrap();
    answered(&mut s);
    let prompt = s.remote.login_prompt.clone().expect("popup");
    assert_eq!(prompt.host, "10.9.9.9");
    assert!(prompt.navigate, "the focused pane is on the host");
    s.dispatch("network.login.cancel", &json!(null)).unwrap();
    let pane = s.layout.focused();
    assert_ne!(s.layout.state(pane).unwrap().location.scheme(), Scheme::Smb);
}

#[test]
fn urls_with_a_user_open_the_popup_prefilled() {
    let mut s = session();
    s.ensure_read(VfsUri::parse("smb://alice@10.9.9.9/").unwrap())
        .ok();
    let prompt = s.remote.login_prompt.clone().expect("popup");
    assert_eq!(prompt.user, "alice");
    assert!(!prompt.manual);
}

#[test]
fn an_sftp_address_asks_in_the_popup_and_cancel_goes_back() {
    let mut s = session();
    s.dispatch("network.open", &json!(null)).unwrap();
    let host = VfsUri::parse("sftp://10.9.9.8/").unwrap();
    s.ensure_read(host.clone()).unwrap();
    let pane = s.layout.focused();
    assert_ne!(s.layout.state(pane).unwrap().kind, PaneKind::Sftp);
    let prompt = s.remote.sftp_prompt.clone().expect("popup");
    assert_eq!(prompt.host, "10.9.9.8");
    assert_eq!(prompt.landing, Some(host));
    s.dispatch("remote.connect.cancel", &json!(null)).unwrap();
    assert!(s.remote.sftp_prompt.is_none());
    assert_eq!(s.layout.state(pane).unwrap().location, VfsUri::network());
}

fn saved_server(s: &mut Session) {
    s.dispatch(
        "remote.profile.save",
        &json!({"name": "nas", "host": "10.9.9.7", "user": "bob", "port": 2222, "start_dir": "/data"}),
    )
    .unwrap();
}

#[test]
fn an_sftp_pane_without_a_connection_lists_the_saved_servers() {
    let mut s = session();
    saved_server(&mut s);
    let pane = s.layout.focused();
    s.dispatch("pane.kind.set", &json!({"kind": "sftp"}))
        .unwrap();
    let st = s.layout.state(pane).unwrap();
    assert_eq!(st.kind, PaneKind::Sftp);
    assert_eq!(st.location, VfsUri::servers());
    assert_eq!(st.tree.root, VfsUri::servers());
    for _ in 0..200 {
        s.poll();
        if matches!(s.dirs.state(&VfsUri::servers()), DirState::Ready { .. }) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let entries = s.dirs.entries(&VfsUri::servers()).expect("listed");
    let names: Vec<_> = entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["nas", "pi (found on network)"]);
    assert_eq!(entries[0].uri.to_string(), "sftp://bob@10.9.9.7:2222/");
}

#[test]
fn opening_a_saved_server_prefills_the_popup_and_edit_never_carries_a_password() {
    let mut s = session();
    saved_server(&mut s);
    s.ensure_read(VfsUri::parse("sftp://bob@10.9.9.7:2222/").unwrap())
        .ok();
    let p = s.remote.sftp_prompt.clone().expect("popup");
    assert_eq!(
        (p.user.as_str(), p.start_dir.as_str(), p.save_as.as_str()),
        ("bob", "/data", "nas")
    );
    s.dispatch("remote.connect.cancel", &json!(null)).unwrap();
    s.dispatch("servers.edit", &json!({"name": "nas"})).unwrap();
    let p = s.remote.sftp_prompt.clone().expect("popup");
    assert!(p.editing && p.landing.is_none());
    assert_eq!(p.port, Some(2222));
    assert!(
        s.dispatch("servers.edit", &json!({"name": "nope"}))
            .is_err()
    );
    assert!(s.dispatch("servers.edit", &json!({})).is_err());
    assert!(s.dispatch("servers.edit", &json!(null)).is_err());
}

#[test]
fn leaving_the_network_pane_restores_a_root_rooted_local_tree() {
    let mut s = session();
    s.dispatch("network.open", &json!(null)).unwrap();
    s.dispatch("pane.kind.set", &json!({"kind": "files"}))
        .unwrap();
    let st = s.layout.state(s.layout.focused()).unwrap();
    assert_eq!(st.kind, PaneKind::Files);
    assert_eq!(st.tree.root, VfsUri::root_file());
    assert_eq!(st.location.scheme(), Scheme::File);
}

#[test]
fn network_folder_refreshes_when_hosts_appear_later() {
    let hosts = HostList::new();
    let mut s = Session::new().unwrap();
    s.backends
        .register(Arc::new(NetworkFs::fixed(hosts.clone())));
    s.dispatch("network.open", &json!(null)).unwrap();
    pump(&mut s, "first listing", |s| {
        s.dirs.state(&VfsUri::network()).is_ready()
    });
    hosts.upsert("a", "nas", "10.9.9.9".parse().unwrap(), Service::Smb, 445);
    pump(&mut s, "refresh", |s| {
        matches!(s.dirs.state(&VfsUri::network()),
            DirState::Ready { entries, .. } if entries.len() == 1)
    });
}

#[test]
fn a_failed_sftp_connect_keeps_the_popup_open_with_the_error() {
    let mut s = session();
    s.ensure_read(VfsUri::parse("sftp://127.0.0.1:1/").unwrap())
        .unwrap();
    assert!(s.remote.sftp_prompt.is_some());
    s.dispatch(
        "remote.connect",
        &json!({"host": "127.0.0.1", "port": 1, "user": "alice", "password": "s3cret"}),
    )
    .unwrap();
    pump(&mut s, "failed connect", |s| {
        s.remote
            .sftp_prompt
            .as_ref()
            .is_some_and(|p| p.error.is_some())
    });
    let error = s.remote.sftp_prompt.clone().and_then(|p| p.error).unwrap();
    assert!(!error.contains("s3cret"), "{error}");
    assert!(s.notice.is_none(), "the error lives in the popup");
}

#[test]
fn a_failed_remembered_sftp_connect_opens_a_prefilled_retry_dialog() {
    let mut s = session();
    s.dispatch(
        "remote.profile.save",
        &json!({
            "name": "local nas", "host": "127.0.0.1", "port": 1,
            "user": "alice", "start_dir": "/data"
        }),
    )
    .unwrap();
    s.dispatch("remote.connect.dialog", &json!(null)).unwrap();
    s.dispatch(
        "remote.connect",
        &json!({
            "host": "127.0.0.1", "port": 1, "user": "alice",
            "password": "private-password", "remember": true
        }),
    )
    .unwrap();
    pump(&mut s, "first failure", |s| !s.remote.is_connecting());
    s.dispatch("remote.connect.cancel", &json!(null)).unwrap();
    s.notice = None;
    let uri = VfsUri::parse("sftp://alice@127.0.0.1:1/").unwrap();
    assert!(s.dispatch_or_notice("nav.open", &json!(uri.to_string())));
    assert!(
        s.notice.is_none(),
        "opening a disconnected server is not unsupported"
    );
    assert!(
        s.remote.sftp_prompt.is_none(),
        "remembered connect starts silently"
    );
    pump(&mut s, "retry dialog", |s| s.remote.sftp_prompt.is_some());
    let prompt = s.remote.sftp_prompt.as_ref().unwrap();
    assert_eq!(prompt.host, "127.0.0.1");
    assert_eq!(prompt.port, Some(1));
    assert_eq!(prompt.user, "alice");
    assert_eq!(prompt.start_dir, "/data");
    assert_eq!(prompt.save_as, "local nas");
    assert_eq!(prompt.landing.as_ref(), Some(&uri));
    assert!(prompt.navigate);
    let error = prompt.error.as_ref().expect("error in dialog");
    assert!(error.contains("network or VPN"), "{error}");
    assert!(!error.contains("private-password"));
    assert!(
        s.notice.is_none(),
        "connection failure is not status-bar-only"
    );
}

#[test]
fn opening_a_saved_server_row_opens_login_without_a_backend_error() {
    let mut s = session();
    saved_server(&mut s);
    s.dispatch("pane.kind.set", &json!({"kind": "sftp"}))
        .unwrap();
    let before = s.layout.state(s.layout.focused()).unwrap().location.clone();
    let uri = VfsUri::parse("sftp://bob@10.9.9.7:2222/").unwrap();
    assert!(s.dispatch_or_notice("nav.open", &json!(uri.to_string())));
    assert!(s.notice.is_none());
    let prompt = s.remote.sftp_prompt.as_ref().expect("login dialog");
    assert_eq!(prompt.save_as, "nas");
    assert_eq!(prompt.start_dir, "/data");
    assert!(prompt.navigate);
    assert_eq!(s.layout.state(s.layout.focused()).unwrap().location, before);
}

#[test]
fn cancelling_an_explicit_sftp_connect_does_not_reopen_the_dialog_on_failure() {
    let mut s = session();
    s.dispatch("remote.connect.dialog", &json!(null)).unwrap();
    s.dispatch(
        "remote.connect",
        &json!({
            "host": "127.0.0.1", "port": 1, "user": "alice", "password": "secret"
        }),
    )
    .unwrap();
    s.dispatch("remote.connect.cancel", &json!(null)).unwrap();
    pump(&mut s, "cancelled dialog failure", |s| {
        !s.remote.is_connecting()
    });
    assert!(s.remote.sftp_prompt.is_none());
    assert!(
        s.notice.is_some(),
        "cancelled attempts still report failure"
    );
}

fn save_server(s: &mut Session, name: &str, host: &str, port: u16) {
    s.dispatch(
        "remote.profile.save",
        &json!({"name": name, "host": host, "user": "me", "port": port}),
    )
    .unwrap();
}

fn go(s: &mut Session, text: &str) -> Result<(), fm_vfs::FmError> {
    s.dispatch("nav.goto", &json!(null)).unwrap();
    s.dispatch("nav.goto.commit", &json!({ "path": text }))?;
    answered(s);
    Ok(())
}

#[test]
fn a_server_typed_on_the_servers_page_opens_the_connection_window() {
    for (typed, host, user, port, folder) in [
        ("192.168.0.50", "192.168.0.50", "", None, "/"),
        ("servers:///192.168.0.50/", "192.168.0.50", "", None, "/"),
        ("sftp://192.168.0.50", "192.168.0.50", "", None, "/"),
        ("somewhere", "somewhere", "", None, "/"),
        ("files.example.com", "files.example.com", "", None, "/"),
        ("me@box:2222/srv/www", "box", "me", Some(2222), "/srv/www"),
    ] {
        let mut s = session();
        let pane = s.layout.focused();
        s.open_servers(pane).unwrap();
        go(&mut s, typed).unwrap();
        let prompt = s.remote.sftp_prompt.clone().expect(typed);
        assert_eq!(
            (prompt.host.as_str(), prompt.user.as_str(), prompt.port),
            (host, user, port),
            "{typed}"
        );
        assert!(prompt.navigate, "{typed}: opens here once connected");
        assert_eq!(prompt.landing.unwrap().path_str(), folder, "{typed}");
        assert!(s.path_edit.is_none(), "{typed}");
        s.dispatch("remote.connect.cancel", &json!(null)).unwrap();
        assert_eq!(
            s.layout.state(pane).unwrap().location,
            VfsUri::servers(),
            "{typed}: Cancel goes back to the list"
        );
    }
}

#[test]
fn a_listed_server_is_found_by_name_and_by_address() {
    for typed in [
        "office",
        "Office",
        "sftp://10.1.1.1:2200",
        "10.1.1.1:2200",
        "me@10.1.1.1:2200",
    ] {
        let mut s = session();
        save_server(&mut s, "Office", "10.1.1.1", 2200);
        let pane = s.layout.focused();
        s.open_servers(pane).unwrap();
        go(&mut s, typed).unwrap();
        let prompt = s.remote.sftp_prompt.clone().expect(typed);
        assert_eq!(prompt.save_as, "Office", "{typed}");
        assert_eq!((prompt.user.as_str(), prompt.port), ("me", Some(2200)));
    }
}

#[test]
fn a_server_typed_on_the_network_page_opens_the_smb_sign_in() {
    for (typed, host) in [
        ("10.0.0.7", "10.0.0.7"),
        ("network:///10.0.0.7", "10.0.0.7"),
        ("smb://10.0.0.7", "10.0.0.7"),
        ("smb://nas", "10.9.9.9"),
        ("smb://nas.local/", "10.9.9.9"),
        ("smb://other", "other"),
        ("NAS", "10.9.9.9"),
    ] {
        let mut s = session();
        s.dispatch("network.open", &json!(null)).unwrap();
        pump(&mut s, "network listing", |s| {
            s.dirs.state(&VfsUri::network()).is_ready()
        });
        go(&mut s, typed).unwrap();
        assert_eq!(s.remote.login_prompt.clone().expect(typed).host, host);
        assert!(s.remote.sftp_prompt.is_none(), "{typed}");
    }
}

#[test]
fn text_that_is_no_server_keeps_the_editor_open() {
    let mut s = session();
    let pane = s.layout.focused();
    s.open_servers(pane).unwrap();
    for bad in [
        "my server",
        "sftp://my server",
        "me:hunter2@box",
        "box:99999",
        "fe80::1",
        "@box",
        "---",
        "box\u{7}",
    ] {
        let err = go(&mut s, bad).expect_err(bad).to_string();
        assert!(!err.contains("hunter2"), "{err}");
        assert!(s.path_edit.is_some(), "{bad}: the text can be corrected");
        assert!(s.remote.sftp_prompt.is_none(), "{bad}");
        assert_eq!(s.layout.state(pane).unwrap().location, VfsUri::servers());
    }
}

/// Only the server lists read a bare name as a server, and typing alone never connects.
#[test]
fn folders_keep_reading_names_as_folders_and_completion_does_not_connect() {
    let mut s = session();
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir(root.path().join("nas")).unwrap();
    let pane = s.layout.focused();
    let here = VfsUri::parse(&root.path().to_string_lossy()).unwrap();
    s.layout.state_mut(pane).unwrap().navigate(here.clone());
    go(&mut s, "nas").unwrap();
    assert!(s.remote.sftp_prompt.is_none() && s.remote.login_prompt.is_none());
    assert_eq!(
        s.layout.state(pane).unwrap().location,
        here.join("nas").unwrap()
    );

    s.open_servers(pane).unwrap();
    s.dispatch("nav.goto", &json!({"text": "10.1.1.1/srv"}))
        .unwrap();
    s.refresh_suggestions();
    s.poll();
    assert!(s.remote.sftp_prompt.is_none(), "nothing was committed");
}

/// The Servers page reads `sftp://`: an address is typed right after it, and its suggestions
/// lead to the listed servers.
#[test]
fn the_servers_page_is_shown_as_sftp_and_its_suggestions_open() {
    let mut s = session();
    save_server(&mut s, "Youwe FS", "10.1.1.1", 22);
    let pane = s.layout.focused();
    s.open_servers(pane).unwrap();
    pump(&mut s, "servers listing", |s| {
        s.dirs.state(&VfsUri::servers()).is_ready()
    });
    s.dispatch("nav.goto", &json!(null)).unwrap();
    assert_eq!(s.path_edit.as_ref().unwrap().text, "sftp://");
    s.path_edit.as_mut().unwrap().set_text("sftp://you".into());
    s.refresh_suggestions();
    let first = s.path_edit.as_ref().unwrap().suggestions[0].clone();
    let offered = first.text;
    assert_eq!(
        offered, "sftp://me@10.1.1.1/",
        "an address, not the saved name"
    );
    assert_eq!(first.name.as_deref(), Some("Youwe FS"));
    s.dispatch(
        "nav.goto.commit",
        &json!({ "path": format!("{offered}srv/www") }),
    )
    .unwrap();
    answered(&mut s);
    let prompt = s.remote.sftp_prompt.clone().expect("window");
    assert_eq!(
        (prompt.save_as.as_str(), prompt.host.as_str()),
        ("Youwe FS", "10.1.1.1")
    );
    assert_eq!(prompt.landing.unwrap().path_str(), "/srv/www");
    s.dispatch("remote.connect.cancel", &json!(null)).unwrap();

    // The prefix alone is the page itself, from any folder.
    s.layout
        .state_mut(pane)
        .unwrap()
        .navigate(VfsUri::root_file());
    go(&mut s, "sftp://").unwrap();
    assert_eq!(s.layout.state(pane).unwrap().location, VfsUri::servers());
}

/// A saved name is no address: after `sftp://` it is read as a host.
#[test]
fn a_saved_name_after_the_prefix_is_a_host_name() {
    for typed in ["sftp://office", "servers:///office"] {
        let mut s = session();
        save_server(&mut s, "Office", "10.1.1.1", 22);
        let pane = s.layout.focused();
        s.open_servers(pane).unwrap();
        go(&mut s, typed).unwrap();
        let prompt = s.remote.sftp_prompt.clone().expect(typed);
        assert_eq!(
            (prompt.host.as_str(), prompt.save_as.as_str()),
            ("office", "")
        );
    }
}

#[test]
fn the_network_page_is_shown_as_smb_and_suggests_addresses() {
    let mut s = session();
    let pane = s.layout.focused();
    s.dispatch("network.open", &json!(null)).unwrap();
    pump(&mut s, "network listing", |s| {
        s.dirs.state(&VfsUri::network()).is_ready()
    });
    s.dispatch("nav.goto", &json!(null)).unwrap();
    assert_eq!(s.path_edit.as_ref().unwrap().text, "smb://");
    s.path_edit.as_mut().unwrap().set_text("smb://na".into());
    s.refresh_suggestions();
    let first = s.path_edit.as_ref().unwrap().suggestions[0].clone();
    let address = if cfg!(windows) {
        "\\\\10.9.9.9\\"
    } else {
        "smb://10.9.9.9/"
    };
    assert_eq!(first.text, address);
    assert_eq!(first.name.as_deref(), Some("nas (File Sharing)"));
    s.dispatch("nav.goto.commit", &json!({ "path": first.text }))
        .unwrap();
    answered(&mut s);
    assert_eq!(s.remote.login_prompt.clone().unwrap().host, "10.9.9.9");
    s.dispatch("network.login.cancel", &json!(null)).unwrap();

    s.layout
        .state_mut(pane)
        .unwrap()
        .navigate(VfsUri::root_file());
    go(&mut s, "smb://").unwrap();
    assert_eq!(s.layout.state(pane).unwrap().location, VfsUri::network());
}

/// No sign-in window for a server that is not there: the pane stays, the address can be
/// corrected and the message says what is wrong.
#[test]
fn an_unreachable_server_is_reported_instead_of_asking_to_sign_in() {
    for (why, says) in [
        (Unreachable::UnknownName, "No server named"),
        (Unreachable::Refused, "port 445"),
        (Unreachable::NoAnswer, "does not answer"),
    ] {
        let mut s = session();
        s.reach.set_probe(move |_, _| Err(why));
        s.dispatch("network.open", &json!(null)).unwrap();
        go(&mut s, "smb://unknown123").unwrap();
        assert!(s.remote.login_prompt.is_none(), "{why:?}");
        assert!(s.notice.is_none(), "it is said under the address");
        assert_eq!(s.path_edit.as_ref().unwrap().text, "smb://unknown123");
        let edit = s.path_edit.as_mut().unwrap();
        let problem = edit.problem().expect("a message");
        assert!(
            problem.contains(says) && problem.contains("unknown123"),
            "{problem}"
        );
        edit.text.push('4');
        assert_eq!(edit.problem(), None, "another address");
        let pane = s.layout.focused();
        assert_eq!(s.layout.state(pane).unwrap().location, VfsUri::network());
    }
}

/// The app goes on while a server is looked for, and Esc or editing the address ends it.
#[test]
fn looking_for_a_server_does_not_block_and_can_be_stopped() {
    for edited in [true, false] {
        let mut s = session();
        let (go_on, wait) = std::sync::mpsc::channel::<()>();
        let wait = std::sync::Mutex::new(wait);
        s.reach.set_probe(move |_, _| {
            let _ = wait.lock().unwrap().recv();
            Ok(())
        });
        let pane = s.layout.focused();
        s.open_servers(pane).unwrap();
        s.dispatch("nav.goto", &json!(null)).unwrap();
        s.dispatch("nav.goto.commit", &json!({"path": "slowbox"}))
            .unwrap();
        s.poll();
        assert!(s.reach.is_busy() && s.remote.sftp_prompt.is_none());
        assert!(s.info.as_ref().unwrap().0.contains("slowbox"));
        if edited {
            s.path_edit.as_mut().unwrap().set_text("sftp://o".into());
        } else {
            s.dispatch("nav.goto.cancel", &json!(null)).unwrap();
        }
        s.poll();
        assert!(!s.reach.is_busy());
        let last = s.console.entries().last().unwrap().text.clone();
        assert_eq!(last, "Stopped looking for slowbox");
        go_on.send(()).unwrap();
        std::thread::sleep(Duration::from_millis(50));
        s.poll();
        assert!(
            s.remote.sftp_prompt.is_none(),
            "no window for a dropped address"
        );
        assert_eq!(s.layout.state(pane).unwrap().location, VfsUri::servers());
    }
}

/// A name only the local network knows: the window opens for `name.local`.
#[test]
fn a_short_name_found_as_local_is_signed_in_to_by_that_name() {
    let mut s = session();
    s.reach.set_probe(|host, _| match host {
        "box.local" => Ok(()),
        _ => Err(Unreachable::UnknownName),
    });
    save_server(&mut s, "Work", "box.local", 22);
    let pane = s.layout.focused();
    s.open_servers(pane).unwrap();
    go(&mut s, "sftp://other").unwrap();
    assert!(s.remote.sftp_prompt.is_none());
    s.dispatch("nav.goto.cancel", &json!(null)).unwrap();
    go(&mut s, "sftp://box/srv").unwrap();
    let prompt = s.remote.sftp_prompt.clone().expect("window");
    assert_eq!(
        (prompt.host.as_str(), prompt.save_as.as_str()),
        ("box.local", "Work"),
        "the saved server with that address"
    );
}

/// `pi` announces itself at 10.9.9.8. Its name leads there, and to the server saved with that
/// address, although the page then hides the announced row.
#[test]
fn an_announced_name_works_for_sftp_and_finds_the_saved_server() {
    for saved in [false, true] {
        for typed in ["sftp://pi", "sftp://pi.local/", "PI"] {
            let mut s = session();
            if saved {
                save_server(&mut s, "Attic", "10.9.9.8", 22);
            }
            let pane = s.layout.focused();
            s.open_servers(pane).unwrap();
            go(&mut s, typed).unwrap();
            let prompt = s.remote.sftp_prompt.clone().expect(typed);
            let user = if saved { "me" } else { "" };
            assert_eq!(
                (prompt.host.as_str(), prompt.user.as_str()),
                ("10.9.9.8", user),
                "{typed}, saved: {saved}"
            );
        }
    }
}

#[test]
fn the_console_tells_what_was_looked_for_and_what_came_of_it() {
    let lines = |s: &Session| -> Vec<String> {
        s.console
            .entries()
            .filter(|e| matches!(e.source, Source::Sftp | Source::Smb))
            .map(|e| e.text.clone())
            .collect()
    };
    let mut s = session();
    s.reach.set_probe(|host, _| match host {
        "box.local" => Ok(()),
        "off.example" => Err(Unreachable::NoAnswer),
        _ => Err(Unreachable::UnknownName),
    });
    let pane = s.layout.focused();
    s.open_servers(pane).unwrap();
    go(&mut s, "smb://unknown123").unwrap();
    go(&mut s, "sftp://me@off.example:2222").unwrap();
    go(&mut s, "sftp://box").unwrap();
    let said = lines(&s);
    for (line, start) in said.iter().zip([
        "Looking for unknown123 (port 445)",
        "unknown123 not found, nor unknown123.local (",
        "Looking for off.example (port 2222)",
        "off.example does not answer on port 2222 (",
        "Looking for box (port 22)",
        "box found as box.local, answers on port 22 (",
    ]) {
        assert!(line.starts_with(start), "{line}");
    }
    assert_eq!(said.len(), 6, "{said:?}");
}
