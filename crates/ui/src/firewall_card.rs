//! The Windows firewall suggestion in the Activity panel and its "Make this network
//! private?" confirmation (`network-browsing` spec, "Firewall notice (Windows)"). Both only
//! read `Session::firewall` and dispatch `network.firewall.*` commands.

use egui::accesskit::{Live, Role};
use egui::{Context, Id, Ui};
use fm_engine::Session;
use fm_engine::firewall::{Coverage, FirewallState, NetProfile, Profile};
use serde_json::Value;

use crate::kit::Glyph;
use crate::theme::Tokens;

/// Whether the Activity panel has a firewall suggestion to show.
pub fn available(s: &Session) -> bool {
    s.firewall.shown().is_some()
}

/// The suggestion's message for `p` (also its accessible name). `coverage` `Unknown`: the
/// rules could not be read, so the firewall only may be the cause.
pub fn message(p: &NetProfile, coverage: Option<Coverage>) -> String {
    let unsure = matches!(coverage, None | Some(Coverage::Unknown));
    let base = match (p.profile, unsure) {
        (Profile::Public, false) => format!(
            "Windows treats “{}” as a public network, and its firewall blocks devices \
             announcing themselves to this app there.",
            p.network
        ),
        (Profile::Public, true) => format!(
            "Windows treats “{}” as a public network, so its firewall may block devices \
             announcing themselves.",
            p.network
        ),
        (Profile::Private, false) => "Windows Firewall blocks devices announcing themselves \
             to this app on private networks."
            .to_string(),
        (Profile::Private, true) => "Windows Firewall may block devices announcing \
             themselves to this app on private networks."
            .to_string(),
        (Profile::Domain, _) => "Your organisation manages this network's firewall, which \
             may block devices announcing themselves."
            .to_string(),
    };
    format!("{base} The app still asks for them every 30 seconds.")
}

/// The Suggestion card, while the firewall check has one.
pub fn show(ui: &mut Ui, s: &mut Session, tokens: &Tokens) {
    use crate::activity_card::{self as card, Tone};
    let Some(p) = s.firewall.shown().cloned() else {
        return;
    };
    let busy = matches!(s.firewall.state(), FirewallState::Changing(_));
    let failure = match s.firewall.state() {
        FirewallState::Failed(_, why) => Some(why.clone()),
        _ => None,
    };
    let mut text = message(&p, s.firewall.coverage());
    let mut dispatch: Option<&'static str> = None;
    let response = ui
        .scope(|ui| {
            card::card(ui, tokens, Tone::Info, "Suggestion", None, |ui| {
                card::text(ui, tokens, &text);
                if let Some(why) = &failure {
                    card::detail(ui, tokens, why, Some(tokens.error));
                }
                if busy {
                    ui.horizontal(|ui| {
                        let size = ui.spacing().interact_size.y;
                        let (rect, _) =
                            ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
                        crate::spinner::Spinner::new().paint_at(ui, rect);
                        ui.label(tokens.muted("Waiting for Windows…"));
                    });
                    return;
                }
                card::buttons(ui, |ui| {
                    match p.profile {
                        Profile::Public => {
                            if card::primary(ui, tokens, "Make this network private…", true)
                                .on_hover_text(
                                    "Asks Windows for administrator approval to treat this \
                                     network as private",
                                )
                                .clicked()
                            {
                                dispatch = Some("network.firewall.make_private");
                            }
                        }
                        Profile::Private => {
                            if card::primary(ui, tokens, "Allow on private networks", true)
                                .on_hover_text(
                                    "Asks Windows for administrator approval to let this app \
                                     receive announcements on private networks",
                                )
                                .clicked()
                            {
                                dispatch = Some("network.firewall.allow_private");
                            }
                        }
                        Profile::Domain => {}
                    }
                    card::end(ui, |ui| {
                        if card::quiet(ui, tokens, "Not now")
                            .on_hover_text("Hide this suggestion until the app starts again")
                            .clicked()
                        {
                            dispatch = Some("network.firewall.dismiss");
                        }
                    });
                });
            })
        })
        .response;
    if let Some(why) = &failure {
        text = format!("{text} {why}");
    }
    // A named group that screen readers announce when it appears or changes.
    let _ = ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_role(Role::Group);
        node.set_label(text);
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
