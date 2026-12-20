//! The Windows firewall suggestion in the Activity panel: what screen readers get and what
//! the buttons dispatch. A fake Windows side stands in, so this runs on every platform and
//! never asks for administrator rights.
#![allow(clippy::expect_used, clippy::unwrap_used)]

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use egui::accesskit::{Live, Role};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use fm_discovery::{HostList, NetworkFs, Service};
use fm_engine::Session;
use fm_engine::firewall::{FirewallRunner, FirewallState, NetProfile, Outcome, Profile};
use fm_ui::Tokens;
use fm_vfs::VfsUri;

#[derive(Debug)]
struct Fake {
    profile: Profile,
    calls: Mutex<Vec<String>>,
}

impl FirewallRunner for Fake {
    fn profiles(&self) -> Result<Vec<NetProfile>, String> {
        Ok(vec![NetProfile {
            if_index: 16,
            network: "SecuDrome 2".into(),
            profile: self.profile,
        }])
    }
    fn make_private(&self, i: u32) -> Outcome {
        self.calls.lock().unwrap().push(format!("make_private {i}"));
        Outcome::Cancelled
    }
    fn allow_private(&self, _: &Path) -> Outcome {
        self.calls.lock().unwrap().push("allow_private".into());
        Outcome::Cancelled
    }
}

/// A Network pane whose notice is up for a network of `profile`.
fn notice(profile: Profile) -> (Harness<'static, Session>, Arc<Fake>) {
    let fake = Arc::new(Fake {
        profile,
        calls: Mutex::default(),
    });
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
    let mut session = Session::default();
    session.registry = Session::new().expect("session").registry;
    session
        .backends
        .register_network(Arc::new(NetworkFs::fixed(hosts)));
    session
        .firewall
        .use_runner(Arc::clone(&fake) as Arc<dyn FirewallRunner>, true);
    let net = VfsUri::network();
    {
        let st = session.layout.state_mut(1).expect("pane");
        st.kind = fm_layout::PaneKind::Network;
        st.tree = fm_layout::TreeState::new(net.clone());
        st.navigate(net.clone());
    }
    session.submit_read(net).expect("read");
    let deadline = Instant::now() + Duration::from_secs(10);
    while !matches!(session.firewall.state(), FirewallState::Blocked(_)) {
        session.poll();
        assert!(
            Instant::now() < deadline,
            "no notice: {:?}",
            session.firewall.state()
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    let tokens = Tokens::dark();
    let mut harness = Harness::builder()
        .with_size(egui::vec2(900.0, 520.0))
        .build_ui_state(
            move |ui, s: &mut Session| {
                fm_ui::theme::apply_to(ui.ctx(), &tokens);
                let _ = fm_ui::pane::show(ui, s, 1, &tokens);
                fm_ui::jobs::show(ui.ctx(), s, &tokens);
                fm_ui::firewall_card::confirm_dialog(ui.ctx(), s, &tokens);
            },
            session,
        );
    harness.run_steps(3);
    (harness, fake)
}

fn settle(h: &mut Harness<'static, Session>, mut done: impl FnMut(&Session) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !done(h.state()) {
        h.state_mut().poll();
        h.run_steps(1);
        assert!(
            Instant::now() < deadline,
            "stuck: {:?}",
            h.state().firewall.state()
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    h.run_steps(2);
}

#[test]
fn the_notice_is_a_named_polite_live_group_with_named_buttons() {
    let (harness, _) = notice(Profile::Public);
    let text = fm_ui::firewall_card::message(
        harness.state().firewall.shown().unwrap(),
        harness.state().firewall.coverage(),
    );
    assert!(
        text.contains("“SecuDrome 2”") && text.contains("every 30 seconds"),
        "{text}"
    );
    let group = harness
        .get_all_by_role(Role::Group)
        .find(|n| n.accesskit_node().label().as_deref() == Some(text.as_str()))
        .expect("suggestion group named by its text");
    assert_eq!(group.accesskit_node().live(), Live::Polite);
    harness.get_by_label("Make this network private…");
    harness.get_by_label("Not now");
    // In the Activity panel, which opened by itself; the status bar says so too.
    harness.get_by_label("Suggestion");
    assert_eq!(fm_ui::jobs::indicator_text(harness.state()), "Suggestion");
}

#[test]
fn closing_the_panel_keeps_the_suggestion_for_later() {
    let (mut h, _) = notice(Profile::Public);
    h.get_by_label("Close window").click();
    h.run_steps(3);
    assert!(
        h.query_by_label("Make this network private…").is_none(),
        "panel closed"
    );
    assert!(h.state().firewall.shown().is_some(), "still suggested");
    assert_eq!(fm_ui::jobs::indicator_text(h.state()), "Suggestion");
}

#[test]
fn make_private_confirms_first_and_cancel_keeps_everything() {
    let (mut h, fake) = notice(Profile::Public);
    h.get_by_label("Make this network private…").click();
    h.run_steps(3);
    assert!(matches!(
        h.state().firewall.state(),
        FirewallState::Confirming(_)
    ));
    // The dialog asks, naming the network, and describes the risk to screen readers.
    let question = h.get_by_label("Make “SecuDrome 2” a private network?");
    let described = question.accesskit_node().description().unwrap_or_default();
    assert!(
        described.contains("only for your own home or work network"),
        "{described}"
    );
    h.get_by_label("Cancel").click();
    h.run_steps(3);
    assert!(matches!(
        h.state().firewall.state(),
        FirewallState::Blocked(_)
    ));
    assert!(
        fake.calls.lock().unwrap().is_empty(),
        "nothing asked of Windows"
    );

    // Confirming asks Windows; the fake declines, so the banner says so and stays.
    h.get_by_label("Make this network private…").click();
    h.run_steps(3);
    h.get_by_label("Make Private").click();
    h.run_steps(1);
    settle(&mut h, |s| {
        matches!(s.firewall.state(), FirewallState::Failed(..))
    });
    assert_eq!(*fake.calls.lock().unwrap(), ["make_private 16"]);
    let shown = h
        .get_all_by_role(Role::Group)
        .filter_map(|n| n.accesskit_node().label())
        .any(|l| l.contains("administrator approval"));
    assert!(shown, "the failure is part of the announced text");
}

#[test]
fn escape_closes_the_confirmation_like_cancel() {
    let (mut h, fake) = notice(Profile::Public);
    h.get_by_label("Make this network private…").click();
    h.run_steps(3);
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    assert!(matches!(
        h.state().firewall.state(),
        FirewallState::Blocked(_)
    ));
    assert!(fake.calls.lock().unwrap().is_empty());
}

#[test]
fn a_private_network_offers_allow_and_not_now_hides_the_notice() {
    let (mut h, fake) = notice(Profile::Private);
    assert!(h.query_by_label("Make this network private…").is_none());
    h.get_by_label("Allow on private networks").click();
    h.run_steps(1);
    settle(&mut h, |s| {
        matches!(s.firewall.state(), FirewallState::Failed(..))
    });
    assert_eq!(*fake.calls.lock().unwrap(), ["allow_private"]);
    h.get_by_label("Not now").click();
    h.run_steps(3);
    assert_eq!(h.state().firewall.state(), &FirewallState::Dismissed);
    assert!(
        h.query_by_label("Not now").is_none(),
        "the suggestion is gone"
    );
}

#[test]
fn a_domain_network_only_explains() {
    let (h, _) = notice(Profile::Domain);
    assert!(h.query_by_label("Make this network private…").is_none());
    assert!(h.query_by_label("Allow on private networks").is_none());
    h.get_by_label("Not now");
}
