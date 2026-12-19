//! The Windows firewall notice in the Network pane and its "Make this network private?"
//! confirmation (`network-browsing` spec, "Firewall notice (Windows)"). Both only read
//! `Session::firewall` and dispatch `network.firewall.*` commands.

use egui::accesskit::{Live, Role};
use egui::{Context, Id, Ui};
use fm_engine::Session;
use fm_engine::firewall::{FirewallState, NetProfile, Profile};
use serde_json::Value;

use crate::kit::Glyph;
use crate::theme::Tokens;

/// The banner's message for `p` (also its accessible name).
pub fn message(p: &NetProfile) -> String {
    let base = match p.profile {
        Profile::Public => format!(
            "Windows treats “{}” as a public network, so it blocks devices announcing \
             themselves.",
            p.network
        ),
        Profile::Private => {
            "Windows Firewall blocks devices announcing themselves to this app on private \
             networks."
                .to_string()
        }
        Profile::Domain => "Your organisation manages this network's firewall, so devices \
             announcing themselves are blocked."
            .to_string(),
    };
    format!("{base} The app still asks for them every 30 seconds.")
}

/// The banner above the Network listing, while the notice has something to say.
pub fn show(ui: &mut Ui, s: &mut Session, tokens: &Tokens) {
    let Some(p) = s.firewall.shown().cloned() else {
        return;
    };
    let busy = matches!(s.firewall.state(), FirewallState::Changing(_));
    let failure = match s.firewall.state() {
        FirewallState::Failed(_, why) => Some(why.clone()),
        _ => None,
    };
    let mut text = message(&p);
    if let Some(why) = &failure {
        text = format!("{text} {why}");
    }
    let mut dispatch: Option<&'static str> = None;
    let response =
        crate::notice_banner::NoticeBanner::new(tokens, tokens.warning, &text).show(ui, |ui| {
            if busy {
                // On its own row, where the buttons were: the spinner stays with its words.
                ui.end_row();
                let size = ui.spacing().interact_size.y;
                let (rect, _) =
                    ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
                crate::spinner::Spinner::new().paint_at(ui, rect);
                ui.label(tokens.muted("Waiting for Windows…"));
                return;
            }
            match p.profile {
                Profile::Public => {
                    if crate::kit::button(
                        ui,
                        Glyph::Shield,
                        "Make this network private…",
                        "Asks Windows for administrator approval to treat this network as \
                         private",
                    )
                    .clicked()
                    {
                        dispatch = Some("network.firewall.make_private");
                    }
                }
                Profile::Private => {
                    if crate::kit::button(
                        ui,
                        Glyph::Shield,
                        "Allow on private networks",
                        "Asks Windows for administrator approval to let this app receive \
                         announcements on private networks",
                    )
                    .clicked()
                    {
                        dispatch = Some("network.firewall.allow_private");
                    }
                }
                Profile::Domain => {}
            }
            if crate::kit::button(
                ui,
                Glyph::Cross,
                "Not now",
                "Hide this notice until the app starts again",
            )
            .clicked()
            {
                dispatch = Some("network.firewall.dismiss");
            }
        });
    // A named group that screen readers announce when it appears or changes.
    let label = text.clone();
    let _ = ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_role(Role::Group);
        node.set_label(label);
        node.set_live(Live::Polite);
        if busy {
            node.set_busy();
        }
    });
    if let Some(id) = dispatch {
        s.dispatch_or_notice(id, &Value::Null);
    }
}

/// The confirmation before a network is made private.
pub fn confirm_dialog(ctx: &Context, s: &mut Session, tokens: &Tokens) {
    let id = Id::NULL.with("fm-firewall-confirm");
    let FirewallState::Confirming(p) = s.firewall.state().clone() else {
        crate::dialog_style::raise_on_open(ctx, id.with("window"), false);
        return;
    };
    crate::dialog_style::raise_on_open(ctx, id.with("window"), true);
    let question = format!("Make “{}” a private network?", p.network);
    let warning = "Do this only for your own home or work network: devices on it can then \
                   find this PC. Windows will ask for administrator approval.";
    let mut open = true;
    let mut answer: Option<&'static str> = None;
    if crate::dialog_style::close_on_escape(ctx, &mut open) {
        answer = Some("network.firewall.cancel");
    }
    crate::dialog_style::window(ctx, tokens, "Make Network Private", &mut open)
        .id(id.with("window"))
        .show(ctx, |ui| {
            crate::dialog_style::apply(ui, tokens);
            crate::dialog_style::body(ui, |ui| {
                let q = ui.label(egui::RichText::new(&question).font(tokens.font()));
                crate::dialog_style::hint(ui, tokens, warning);
                let description = format!("{question} {warning}");
                let _ = ui.ctx().accesskit_node_builder(q.id, |node| {
                    node.set_description(description);
                });
                ui.add_space(tokens.padding);
                ui.horizontal(|ui| {
                    if crate::kit::primary(
                        ui,
                        true,
                        Glyph::Shield,
                        "Make Private",
                        "Ask Windows for administrator approval and make this network private",
                    )
                    .clicked()
                    {
                        answer = Some("network.firewall.make_private");
                    }
                    if crate::kit::button(
                        ui,
                        Glyph::Cross,
                        "Cancel",
                        "Keep the network as it is (Esc)",
                    )
                    .clicked()
                    {
                        answer = Some("network.firewall.cancel");
                    }
                });
            });
        });
    if !open && answer.is_none() {
        answer = Some("network.firewall.cancel");
    }
    if let Some(id) = answer {
        s.dispatch_or_notice(id, &Value::Null);
    }
}
