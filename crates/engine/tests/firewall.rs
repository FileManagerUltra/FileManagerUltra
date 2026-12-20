#![allow(clippy::unwrap_used, clippy::expect_used)]
//! The Windows firewall notice, driven through commands with a fake Windows side, so it
//! runs (and never asks for administrator rights) on every platform.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use fm_discovery::{HostList, NetworkFs, Service};
use fm_engine::Session;
use fm_engine::firewall::{
    Check, Coverage, FirewallRunner, FirewallState, NetProfile, Outcome, Profile, ProfileFirewall,
    Rule, Rules,
};
use serde_json::json;

#[derive(Debug, Default)]
struct Fake {
    profiles: Mutex<Vec<NetProfile>>,
    /// The firewall's view; `None`: unreadable.
    rules: Mutex<Option<Rules>>,
    outcome: Mutex<Option<Outcome>>,
    calls: Mutex<Vec<String>>,
}

impl FirewallRunner for Fake {
    fn profiles(&self) -> Result<Vec<NetProfile>, String> {
        self.calls.lock().unwrap().push("profiles".into());
        Ok(self.profiles.lock().unwrap().clone())
    }
    fn check(&self) -> Result<Check, String> {
        Ok(Check {
            networks: self.profiles()?,
            rules: self.rules.lock().unwrap().clone(),
        })
    }
    fn make_private(&self, if_index: u32) -> Outcome {
        self.calls
            .lock()
            .unwrap()
            .push(format!("make_private {if_index}"));
        self.outcome
            .lock()
            .unwrap()
            .clone()
            .unwrap_or(Outcome::Done)
    }
    fn allow_private(&self, program: &Path) -> Outcome {
        let own = std::env::current_exe().unwrap();
        assert_eq!(program, own, "only this program's own path");
        self.calls.lock().unwrap().push("allow_private".into());
        self.outcome
            .lock()
            .unwrap()
            .clone()
            .unwrap_or(Outcome::Done)
    }
}

fn profile(profile: Profile) -> NetProfile {
    NetProfile {
        if_index: 16,
        network: "SecuDrome 2".into(),
        profile,
    }
}

/// A Session whose Network folder holds a host only direct questions found, after two
/// rounds: announcements look blocked.
fn blocked_session(fake: &Arc<Fake>, active: bool) -> (Session, HostList) {
    let hosts = HostList::new();
    hosts.upsert_queried(
        "nas._smb._tcp.local.",
        "nas",
        "10.0.0.50".parse().unwrap(),
        Service::Smb,
        445,
    );
    hosts.query_round_done();
    hosts.query_round_done();
    let mut s = Session::new().unwrap();
    s.backends
        .register_network(Arc::new(NetworkFs::fixed(hosts.clone())));
    s.firewall
        .use_runner(Arc::clone(fake) as Arc<dyn FirewallRunner>, active);
    (s, hosts)
}

fn pump(s: &mut Session, what: &str, mut done: impl FnMut(&Session) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        s.poll();
        if done(s) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {what}: {:?}",
            s.firewall.state()
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn calls(fake: &Fake) -> Vec<String> {
    fake.calls.lock().unwrap().clone()
}

#[test]
fn nothing_happens_until_a_pane_shows_the_network_folder() {
    let fake = Arc::new(Fake::default());
    *fake.profiles.lock().unwrap() = vec![profile(Profile::Public)];
    let (mut s, _) = blocked_session(&fake, true);
    for _ in 0..5 {
        s.poll();
    }
    assert_eq!(s.firewall.state(), &FirewallState::Idle);
    assert!(calls(&fake).is_empty());
}

#[test]
fn a_public_network_is_made_private_after_confirmation() {
    let fake = Arc::new(Fake::default());
    *fake.profiles.lock().unwrap() = vec![profile(Profile::Public)];
    let (mut s, _) = blocked_session(&fake, true);
    s.dispatch("network.open", &json!(null)).unwrap();
    pump(&mut s, "the notice", |s| {
        matches!(s.firewall.state(), FirewallState::Blocked(_))
    });
    assert_eq!(s.firewall.shown(), Some(&profile(Profile::Public)));
    // The allow command is for Private networks only.
    assert!(
        s.dispatch("network.firewall.allow_private", &json!(null))
            .is_err()
    );

    s.dispatch("network.firewall.make_private", &json!(null))
        .unwrap();
    assert!(matches!(s.firewall.state(), FirewallState::Confirming(_)));
    s.dispatch("network.firewall.cancel", &json!(null)).unwrap();
    assert!(matches!(s.firewall.state(), FirewallState::Blocked(_)));
    assert_eq!(calls(&fake), ["profiles"], "cancel asks Windows nothing");

    s.dispatch("network.firewall.make_private", &json!({}))
        .unwrap();
    s.dispatch("network.firewall.make_private", &json!(null))
        .unwrap();
    assert!(matches!(s.firewall.state(), FirewallState::Changing(_)));
    assert!(s.is_busy());
    pump(&mut s, "the change", |s| {
        matches!(s.firewall.state(), FirewallState::Quiet(_))
    });
    assert_eq!(calls(&fake), ["profiles", "make_private 16"]);
    assert!(s.firewall.shown().is_none(), "the banner goes away");
    assert!(
        s.info
            .as_ref()
            .is_some_and(|(t, _)| t.contains("SecuDrome 2"))
    );
}

#[test]
fn a_declined_administrator_prompt_changes_nothing_and_says_so() {
    let fake = Arc::new(Fake::default());
    *fake.profiles.lock().unwrap() = vec![profile(Profile::Public)];
    *fake.outcome.lock().unwrap() = Some(Outcome::Cancelled);
    let (mut s, _) = blocked_session(&fake, true);
    s.dispatch("network.open", &json!(null)).unwrap();
    pump(&mut s, "the notice", |s| {
        matches!(s.firewall.state(), FirewallState::Blocked(_))
    });
    s.dispatch("network.firewall.make_private", &json!(null))
        .unwrap();
    s.dispatch("network.firewall.make_private", &json!(null))
        .unwrap();
    pump(&mut s, "the outcome", |s| {
        matches!(s.firewall.state(), FirewallState::Failed(..))
    });
    let FirewallState::Failed(_, why) = s.firewall.state() else {
        panic!("not failed: {:?}", s.firewall.state());
    };
    assert!(why.contains("administrator approval"), "{why}");
    // The banner stays and offers the fix again.
    assert!(s.firewall.shown().is_some());
    s.dispatch("network.firewall.make_private", &json!(null))
        .unwrap();
    assert!(matches!(s.firewall.state(), FirewallState::Confirming(_)));
}

#[test]
fn a_private_network_allows_this_program_and_failures_give_the_manual_steps() {
    let fake = Arc::new(Fake::default());
    *fake.profiles.lock().unwrap() = vec![profile(Profile::Private)];
    *fake.outcome.lock().unwrap() = Some(Outcome::Failed("Open Windows Security".into()));
    let (mut s, _) = blocked_session(&fake, true);
    s.dispatch("network.open", &json!(null)).unwrap();
    pump(&mut s, "the notice", |s| {
        matches!(s.firewall.state(), FirewallState::Blocked(_))
    });
    assert!(
        s.dispatch("network.firewall.make_private", &json!(null))
            .is_err()
    );
    s.dispatch("network.firewall.allow_private", &json!(null))
        .unwrap();
    pump(&mut s, "the outcome", |s| {
        matches!(s.firewall.state(), FirewallState::Failed(..))
    });
    assert_eq!(calls(&fake), ["profiles", "allow_private"]);
    *fake.outcome.lock().unwrap() = Some(Outcome::Done);
    s.dispatch("network.firewall.allow_private", &json!(null))
        .unwrap();
    pump(&mut s, "the change", |s| {
        matches!(s.firewall.state(), FirewallState::Quiet(_))
    });
}

#[test]
fn a_domain_network_only_explains() {
    let fake = Arc::new(Fake::default());
    *fake.profiles.lock().unwrap() = vec![profile(Profile::Domain)];
    let (mut s, _) = blocked_session(&fake, true);
    s.dispatch("network.open", &json!(null)).unwrap();
    pump(&mut s, "the notice", |s| {
        matches!(s.firewall.state(), FirewallState::Blocked(_))
    });
    for id in [
        "network.firewall.make_private",
        "network.firewall.allow_private",
    ] {
        assert!(s.dispatch(id, &json!(null)).is_err(), "{id}");
    }
    s.dispatch("network.firewall.dismiss", &json!(null))
        .unwrap();
    assert_eq!(s.firewall.state(), &FirewallState::Dismissed);
    for _ in 0..5 {
        s.poll();
    }
    assert_eq!(
        s.firewall.state(),
        &FirewallState::Dismissed,
        "not now: not again this session"
    );
    assert_eq!(calls(&fake), ["profiles"]);
}

#[test]
fn no_notice_when_the_listener_heard_the_host() {
    let fake = Arc::new(Fake::default());
    *fake.profiles.lock().unwrap() = vec![profile(Profile::Public)];
    let (mut s, hosts) = blocked_session(&fake, true);
    hosts.upsert(
        "nas._smb._tcp.local.",
        "nas",
        "10.0.0.50".parse().unwrap(),
        Service::Smb,
        445,
    );
    s.dispatch("network.open", &json!(null)).unwrap();
    for _ in 0..10 {
        s.poll();
    }
    assert_eq!(s.firewall.state(), &FirewallState::Idle);
    assert!(calls(&fake).is_empty());
}

#[test]
fn off_windows_there_is_no_notice_and_the_commands_say_why() {
    let fake = Arc::new(Fake::default());
    *fake.profiles.lock().unwrap() = vec![profile(Profile::Public)];
    let (mut s, _) = blocked_session(&fake, false);
    s.dispatch("network.open", &json!(null)).unwrap();
    for _ in 0..10 {
        s.poll();
    }
    assert_eq!(s.firewall.state(), &FirewallState::Idle);
    for id in [
        "network.firewall.make_private",
        "network.firewall.allow_private",
        "network.firewall.cancel",
        "network.firewall.dismiss",
    ] {
        let err = s.dispatch(id, &json!(null)).unwrap_err().to_string();
        assert!(err.contains("only available on Windows"), "{id}: {err}");
    }
    assert!(calls(&fake).is_empty());
}

#[test]
fn parameters_are_refused_and_change_nothing() {
    let fake = Arc::new(Fake::default());
    *fake.profiles.lock().unwrap() = vec![profile(Profile::Public)];
    let (mut s, _) = blocked_session(&fake, true);
    s.dispatch("network.open", &json!(null)).unwrap();
    pump(&mut s, "the notice", |s| {
        matches!(s.firewall.state(), FirewallState::Blocked(_))
    });
    for id in [
        "network.firewall.make_private",
        "network.firewall.allow_private",
        "network.firewall.cancel",
        "network.firewall.dismiss",
    ] {
        for bad in [
            json!({"if_index": 1}),
            json!({"program": "C:\\evil.exe"}),
            json!({"rule": "x"}),
            json!(1),
            json!("x"),
            json!([]),
        ] {
            assert!(s.dispatch(id, &bad).is_err(), "{id} {bad}");
        }
    }
    assert!(matches!(s.firewall.state(), FirewallState::Blocked(_)));
    assert_eq!(calls(&fake), ["profiles"]);
}

/// The firewall on for every profile, with this program's rules `rules`.
fn firewall(rules: Vec<Rule>) -> Rules {
    Rules {
        profiles: [Profile::Domain, Profile::Private, Profile::Public]
            .into_iter()
            .map(|profile| ProfileFirewall {
                profile,
                enabled: true,
                block_all: false,
                default_allow: false,
            })
            .collect(),
        rules,
    }
}

fn udp_allow(profiles: u32) -> Rule {
    Rule {
        enabled: true,
        allow: true,
        own: true,
        protocol: 17,
        ports: "*".into(),
        profiles,
    }
}

fn console_text(s: &Session) -> String {
    s.console
        .entries()
        .map(|e| e.text.to_string())
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn rules_that_let_the_app_in_suggest_nothing_and_the_console_says_why() {
    let fake = Arc::new(Fake::default());
    *fake.profiles.lock().unwrap() = vec![profile(Profile::Private)];
    *fake.rules.lock().unwrap() = Some(firewall(vec![udp_allow(6)]));
    let (mut s, _) = blocked_session(&fake, true);
    s.dispatch("network.open", &json!(null)).unwrap();
    pump(&mut s, "the check", |s| {
        matches!(s.firewall.state(), FirewallState::Quiet(_))
    });
    assert!(s.firewall.shown().is_none(), "no suggestion");
    assert_eq!(s.firewall.coverage(), Some(Coverage::Allowed));
    let log = console_text(&s);
    assert!(log.contains("missing for another reason"), "{log}");
    assert!(log.contains("1 inbound rule(s) for this program"), "{log}");
    assert_eq!(calls(&fake), ["profiles"]);
}

#[test]
fn a_network_the_rules_miss_gets_the_suggestion() {
    let fake = Arc::new(Fake::default());
    // Allowed on Private only, but the network is Public.
    *fake.profiles.lock().unwrap() = vec![profile(Profile::Public)];
    *fake.rules.lock().unwrap() = Some(firewall(vec![udp_allow(2)]));
    let (mut s, _) = blocked_session(&fake, true);
    s.dispatch("network.open", &json!(null)).unwrap();
    pump(&mut s, "the suggestion", |s| {
        matches!(s.firewall.state(), FirewallState::Blocked(_))
    });
    assert_eq!(s.firewall.coverage(), Some(Coverage::Blocked));
    assert!(s.firewall.shown().is_some());
}

#[test]
fn a_firewall_that_is_off_suggests_nothing() {
    let fake = Arc::new(Fake::default());
    *fake.profiles.lock().unwrap() = vec![profile(Profile::Public)];
    let mut rules = firewall(vec![]);
    for p in &mut rules.profiles {
        p.enabled = false;
    }
    *fake.rules.lock().unwrap() = Some(rules);
    let (mut s, _) = blocked_session(&fake, true);
    s.dispatch("network.open", &json!(null)).unwrap();
    pump(&mut s, "the check", |s| {
        matches!(s.firewall.state(), FirewallState::Quiet(_))
    });
    assert_eq!(s.firewall.coverage(), Some(Coverage::Off));
    assert!(s.firewall.shown().is_none());
}
