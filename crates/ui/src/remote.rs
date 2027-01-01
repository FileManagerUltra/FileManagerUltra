//! Remote-connection widgets: the Connect to Server dialog, the host-key confirmation,
//! the changed-key card, the pane badge and stale banner, and the free-space label.
//! Pure views over `Session::remote`; every action is a command (`remote.*`).

use egui::{Context, Id, Key, RichText, TextEdit, Ui};
use serde_json::{Value, json};

use fm_engine::Session;
use fm_engine::remote::ConnState;
use fm_layout::PaneId;

use crate::notice_banner::NoticeBanner;
use crate::theme::Tokens;

/// Ask whether to trust an unknown host key (trust on first use).
pub fn host_key_dialog(ctx: &Context, s: &mut Session, tokens: &Tokens) {
    let window = Id::NULL.with("fm-hostkey-dialog");
    let Some(info) = s.remote.pending_host_key() else {
        crate::dialog_style::raise_on_open(ctx, window, false);
        return;
    };
    crate::dialog_style::raise_on_open(ctx, window, true);
    let mut answer = None;
    if crate::dialog_style::escape(ctx, window) {
        answer = Some(false);
    }
    let mut open = true;
    crate::dialog_style::sign_in_window(ctx, tokens, window, "Unknown host key", &mut open)
                .show(ctx, |ui| {
            crate::dialog_style::apply(ui, tokens);
            ui.label(format!(
                "The authenticity of {}:{} can't be established.",
                info.host, info.port
            ));
            ui.add_space(tokens.padding);
            crate::dialog_style::hint(ui, tokens, format!("Key type: {}", info.algorithm));
            ui.label(RichText::new(&info.fingerprint).monospace().strong());
            ui.add_space(tokens.padding);
            ui.label("Compare the fingerprint with one you know to be correct. Trusting it saves the key, and a later change will be refused.");
            ui.add_space(tokens.padding);
            ui.horizontal(|ui| {
                if crate::kit::primary(
                    ui,
                    true,
                    crate::kit::Glyph::Shield,
                    "Trust and continue",
                    "Save this host key as trusted and connect",
                )
                .clicked()
                {
                    answer = Some(true);
                }
                if crate::kit::cancel(ui, "Cancel", "Do not connect to this host (Esc)").clicked() {
                    answer = Some(false);
                }
            });
        });
    if !open {
        answer = Some(false);
    }
    if let Some(accept) = answer {
        s.dispatch_or_notice("remote.hostkey.answer", &json!({"accept": accept}));
    }
}

/// The warning about a server that can prove its identity only with SHA-1, in words for
/// people who do not know the term. Cancel has the keyboard; nothing was sent yet.
pub fn outdated_dialog(ctx: &Context, s: &mut Session, tokens: &Tokens) {
    let window = Id::NULL.with("fm-outdated-dialog");
    let focused = window.with("focused");
    let Some(info) = s.remote.pending_outdated() else {
        crate::dialog_style::raise_on_open(ctx, window, false);
        ctx.data_mut(|d| d.remove::<bool>(focused));
        return;
    };
    crate::dialog_style::raise_on_open(ctx, window, true);
    let mut answer = crate::dialog_style::escape(ctx, window).then_some(false);
    let mut open = true;
    crate::dialog_style::sign_in_window(
        ctx,
        tokens,
        window,
        "This server uses outdated security",
        &mut open,
    )
    .show(ctx, |ui| {
        crate::dialog_style::apply(ui, tokens);
        let paragraphs = [
            format!(
                "{} is using an old way to prove its identity. Someone on your network could \
                 pretend to be this server and see your password and files.",
                info.host
            ),
            "This often happens with older devices. Installing the latest updates on the \
             server usually fixes it."
                .to_string(),
            "If you trust this network, for example at home, you can still connect.".to_string(),
        ];
        for text in &paragraphs {
            ui.label(text);
        }
        ui.add_space(tokens.padding);
        ui.horizontal_wrapped(|ui| {
            let cancel = crate::kit::cancel(ui, "Cancel", "Do not connect to this server (Esc)");
            // The focused button carries the whole warning, so a screen reader says it.
            cancel.widget_info(|| {
                egui::WidgetInfo::labeled(
                    egui::Role::Button,
                    true,
                    format!(
                        "Cancel. This server uses outdated security. {}",
                        paragraphs.join(" ")
                    ),
                )
            });
            if !ctx.data(|d| d.get_temp::<bool>(focused)).unwrap_or(false) {
                cancel.request_focus();
                ctx.data_mut(|d| d.insert_temp(focused, true));
            }
            if cancel.clicked() {
                answer = Some(false);
            }
            if crate::kit::button(
                ui,
                crate::kit::Glyph::Unlock,
                "Connect anyway",
                "Connect, and do not ask again for this server",
            )
            .clicked()
            {
                answer = Some(true);
            }
        });
        ui.collapsing("Technical details", |ui| {
            crate::dialog_style::hint(
                ui,
                tokens,
                format!("Host key signature: {} (SHA-1)", info.algorithm),
            );
        });
    });
    if !open {
        answer = Some(false);
    }
    if let Some(accept) = answer {
        s.dispatch_or_notice("remote.outdated.answer", &json!({"accept": accept}));
    }
}

/// Input of the Authentication Required popup, reseeded whenever the prompt changes.
#[derive(Clone, Default)]
struct LoginForm {
    seed: Option<fm_engine::network::LoginPrompt>,
    user: String,
    domain: String,
    password: String,
    remember: bool,
    focus_pending: bool,
    host: String,
    port: String,
    share: String,
    require_encryption: bool,
    profile: String,
    save_as: String,
}

/// The "Authentication Required" popup for a Network-folder host; answers with
/// `network.login` / `network.login.cancel`.
pub fn login_dialog(ctx: &Context, s: &mut Session, tokens: &Tokens) {
    let id = Id::NULL.with("fm-login-dialog");
    let Some(prompt) = s.remote.login_prompt.clone() else {
        crate::dialog_style::raise_on_open(ctx, id.with("window"), false);
        return;
    };
    crate::dialog_style::raise_on_open(ctx, id.with("window"), true);
    let mut form: LoginForm = ctx.data(|d| d.get_temp(id)).unwrap_or_default();
    if form.seed.as_ref() != Some(&prompt) {
        form = LoginForm {
            seed: Some(prompt.clone()),
            user: prompt.user.clone(),
            domain: prompt.domain.clone(),
            password: String::new(),
            remember: false,
            focus_pending: true,
            require_encryption: s.prefs.smb_require_encryption,
            ..LoginForm::default()
        };
    }
    let mut connect = false;
    let mut cancel = crate::dialog_style::escape(ctx, id.with("window"));
    let title = if prompt.manual {
        "Connect to SMB Server"
    } else {
        "Authentication Required"
    };
    let mut open = true;
    crate::dialog_style::sign_in_window(ctx, tokens, id.with("window"), title, &mut open).show(
        ctx,
        |ui| {
            crate::dialog_style::apply(ui, tokens);
            crate::dialog_style::body(ui, |ui| {
                if !prompt.manual {
                    ui.label(format!("Enter your credentials for {}.", prompt.host));
                }
                if let Some(error) = &prompt.error {
                    ui.label(RichText::new(error).color(tokens.error));
                }
                ui.add_space(tokens.padding);
                let smb_profiles: Vec<_> = s
                    .prefs
                    .profiles
                    .iter()
                    .filter(|p| p.protocol == fm_engine::prefs::Protocol::Smb)
                    .collect();
                if prompt.manual && !smb_profiles.is_empty() {
                    egui::ComboBox::from_label("Profile")
                        .selected_text(if form.profile.is_empty() {
                            "(none)"
                        } else {
                            form.profile.as_str()
                        })
                        .show_ui(ui, |ui| {
                            for p in smb_profiles {
                                if ui
                                    .selectable_label(form.profile == p.name, &p.name)
                                    .on_hover_text("Fill in the form from this saved connection")
                                    .clicked()
                                {
                                    form.profile = p.name.clone();
                                    form.save_as = p.name.clone();
                                    form.host = p.host.clone();
                                    form.port = p.port.to_string();
                                    form.share = p.share.clone().unwrap_or_default();
                                    form.user = p.user.clone();
                                    form.domain = p.domain.clone().unwrap_or_default();
                                    form.password.clear();
                                }
                            }
                        });
                    ui.add_space(tokens.padding);
                }
                egui::Grid::new(id.with("grid"))
                    .num_columns(2)
                    .spacing([tokens.padding, tokens.padding / 2.0])
                    .show(ui, |ui| {
                        if prompt.manual {
                            let label = ui.label("Host");
                            let host = ui
                                .add(
                                    TextEdit::singleline(&mut form.host)
                                        .hint_text(r"server or \\server")
                                        .desired_width(220.0),
                                )
                                .labelled_by(label.id);
                            if form.focus_pending {
                                host.request_focus();
                                form.focus_pending = false;
                            }
                            ui.end_row();
                            let label = ui.label("Port");
                            ui.add(
                                TextEdit::singleline(&mut form.port)
                                    .hint_text("445")
                                    .desired_width(220.0),
                            )
                            .labelled_by(label.id);
                            ui.end_row();
                            let label = ui.label("Share");
                            ui.add(
                                TextEdit::singleline(&mut form.share)
                                    .hint_text("optional")
                                    .desired_width(220.0),
                            )
                            .labelled_by(label.id);
                            ui.end_row();
                        }
                        let label = ui.label("Username");
                        let user = ui
                            .add(TextEdit::singleline(&mut form.user).desired_width(220.0))
                            .labelled_by(label.id);
                        if form.focus_pending {
                            user.request_focus();
                            form.focus_pending = false;
                        }
                        ui.end_row();
                        let label = ui.label("Domain");
                        ui.add(TextEdit::singleline(&mut form.domain).desired_width(220.0))
                            .labelled_by(label.id);
                        ui.end_row();
                        let label = ui.label("Password");
                        let pw = ui
                            .add(
                                TextEdit::singleline(&mut form.password)
                                    .password(true)
                                    .desired_width(220.0),
                            )
                            .labelled_by(label.id);
                        if pw.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                            connect = true;
                        }
                        ui.end_row();
                    });
                ui.add_space(tokens.padding);
                ui.radio_value(&mut form.remember, false, "Forget password immediately");
                ui.radio_value(&mut form.remember, true, "Remember password until you quit");
                if prompt.manual {
                    ui.checkbox(&mut form.require_encryption, "Require encryption");
                    ui.horizontal(|ui| {
                        let label = ui.label("Save as profile");
                        ui.add(
                            TextEdit::singleline(&mut form.save_as)
                                .hint_text("optional")
                                .desired_width(160.0),
                        )
                        .labelled_by(label.id);
                    });
                }
            });
            ui.add_space(tokens.padding);
            ui.horizontal(|ui| {
                if crate::kit::cancel(ui, "Cancel", "Close without connecting (Esc)").clicked() {
                    cancel = true;
                }
                let ready = !form.user.is_empty() && (!prompt.manual || !form.host.is_empty());
                if crate::kit::primary(
                    ui,
                    ready,
                    crate::kit::Glyph::Plug,
                    "Connect",
                    "Connect to the share with these details (Enter)",
                )
                .clicked()
                {
                    connect = true;
                }
            });
        },
    );
    if cancel || !open {
        ctx.data_mut(|d| d.remove::<LoginForm>(id));
        s.dispatch_or_notice("network.login.cancel", &Value::Null);
    } else if connect && !form.user.is_empty() && (!prompt.manual || !form.host.is_empty()) {
        let mut params = json!({
            "user": form.user,
            "password": form.password,
            "domain": form.domain,
            "remember": if form.remember { "session" } else { "forget" },
        });
        if prompt.manual
            && let Some(map) = params.as_object_mut()
        {
            map.insert("host".into(), json!(form.host.trim()));
            map.insert("share".into(), json!(form.share.trim()));
            map.insert("require_encryption".into(), json!(form.require_encryption));
            if !form.port.trim().is_empty() {
                // A non-number is passed through as a string so the command rejects it.
                let port = form
                    .port
                    .trim()
                    .parse::<u64>()
                    .map_or(json!(form.port), |p| json!(p));
                map.insert("port".into(), port);
            }
            if !form.save_as.trim().is_empty() {
                let mut save = json!({
                    "protocol": "smb",
                    "name": form.save_as.trim(),
                    "host": form.host.trim(),
                    "user": form.user,
                    "domain": form.domain,
                    "share": form.share.trim(),
                });
                if let (Some(m), Ok(p)) = (save.as_object_mut(), form.port.trim().parse::<u64>()) {
                    m.insert("port".into(), json!(p));
                }
                s.dispatch_or_notice("remote.profile.save", &save);
            }
        }
        ctx.data_mut(|d| d.remove::<LoginForm>(id));
        s.dispatch_or_notice("network.login", &params);
    } else {
        ctx.data_mut(|d| d.insert_temp(id, form));
    }
}

/// A card for a refused, changed host key. Stays until dismissed.
pub fn host_key_alert(ctx: &Context, s: &mut Session, tokens: &Tokens) {
    let window = Id::NULL.with("fm-hostkey-alert");
    let Some(message) = s.remote.host_key_alert.clone() else {
        crate::dialog_style::raise_on_open(ctx, window, false);
        return;
    };
    crate::dialog_style::raise_on_open(ctx, window, true);
    let mut dismiss = crate::dialog_style::escape(ctx, window);
    let mut open = true;
    crate::dialog_style::sign_in_window(ctx, tokens, window, "Host key changed", &mut open).show(
        ctx,
        |ui| {
            crate::dialog_style::apply(ui, tokens);
            ui.label(
                RichText::new("The server's identity changed")
                    .color(tokens.error)
                    .strong(),
            );
            ui.add_space(tokens.padding);
            ui.label(message);
            ui.add_space(tokens.padding);
            crate::dialog_style::hint(
                ui,
                tokens,
                "Nothing was sent to the server. If you expected this change, forget the \
                 host in Preferences (Trusted hosts) and connect again.",
            );
            ui.add_space(tokens.padding);
            if crate::kit::cancel(ui, "Close", "Dismiss this warning without connecting").clicked()
            {
                dismiss = true;
            }
        },
    );
    if dismiss || !open {
        s.remote.host_key_alert = None;
    }
}

/// Whether `pane` has a connection to show ([`badge`]).
pub(crate) fn connected(s: &Session, pane: PaneId) -> bool {
    pane_state(s, pane).is_some()
}

/// The pane's remote authority and its state, if the pane shows a remote location.
fn pane_state(s: &Session, pane: PaneId) -> Option<(String, ConnState)> {
    let loc = &s.layout.state(pane)?.location;
    let state = s.remote.state(loc.scheme(), loc.authority())?.clone();
    Some((loc.authority().to_string(), state))
}

/// How a ready pane's connection is protected, as a sentence part; empty when unknown.
fn security(s: &Session, pane: PaneId) -> String {
    let Some(conn) = s.layout.state(pane).and_then(|p| {
        s.remote
            .connection(p.location.scheme(), p.location.authority())
    }) else {
        return String::new();
    };
    match conn.smb_encrypted() {
        Some(true) => return " (encrypted)".to_string(),
        Some(false) => return " (signed)".to_string(),
        None => {}
    }
    conn.sftp_protection()
        .map(|p| protection_text(&p))
        .unwrap_or_default()
}

fn protection_text(p: &fm_engine::remote::Protection) -> String {
    let mut text = if p.post_quantum {
        format!(
            " (encrypted, also against future quantum computers: {})",
            p.key_exchange
        )
    } else {
        format!(
            " (encrypted, but not post-quantum: {}. Updating the server can add that)",
            p.key_exchange
        )
    };
    if p.outdated_identity {
        text.push_str(". This server uses outdated security to prove its identity");
    }
    text
}

/// Connection badge for a pane header. `focused` headers sit on the accent colour.
pub fn badge(ui: &mut Ui, s: &mut Session, pane: PaneId, tokens: &Tokens, focused: bool) {
    let Some((who, state)) = pane_state(s, pane) else {
        return;
    };
    let security = security(s, pane);
    let (tip, colour) = match &state {
        ConnState::Ready => (
            format!("Connected to {who}{security}. Click to disconnect"),
            tokens.success,
        ),
        ConnState::Connecting => (
            format!("Connecting to {who}. Click to cancel"),
            tokens.warning,
        ),
        ConnState::Failed(why) => (format!("{why}. Click to disconnect"), tokens.error),
    };
    let rich = RichText::new("Disconnect")
        .font(tokens.font())
        .color(colour);
    let rich = if focused { rich.strong() } else { rich };
    let mut disconnect = false;
    ui.scope(|ui| {
        ui.visuals_mut().widgets.inactive.weak_bg_fill = Default::default();
        ui.visuals_mut().widgets.inactive.bg_stroke = egui::Stroke::new(1.0, colour);
        let button = ui.button(rich).on_hover_text(&tip);
        // A tooltip is not read aloud; the description is.
        ui.ctx()
            .accesskit_node_builder(button.id, |node| node.set_description(tip.as_str()));
        disconnect = button.clicked();
    });
    if disconnect {
        let _ = s.layout.focus_pane(pane);
        s.dispatch_or_notice("remote.disconnect", &Value::Null);
    }
}

/// Banner under a stale pane's header with a Reconnect action.
pub fn stale_banner(ui: &mut Ui, s: &mut Session, pane: PaneId, tokens: &Tokens) {
    let Some((who, state)) = pane_state(s, pane) else {
        return;
    };
    let ConnState::Failed(why) = state else {
        return;
    };
    let can_reconnect = s
        .layout
        .state(pane)
        .and_then(|p| {
            s.remote
                .connection(p.location.scheme(), p.location.authority())
        })
        .is_some_and(|c| c.can_reconnect());
    let message = format!("{who} is offline — showing the last listing");
    let mut reconnect = false;
    let mut disconnect = false;
    NoticeBanner::new(tokens, tokens.error, &message)
        .tooltip(why)
        .show(ui, |ui| {
            reconnect = can_reconnect
                && crate::kit::button(
                    ui,
                    crate::kit::Glyph::Refresh,
                    "Reconnect",
                    "Try to connect to this server again",
                )
                .clicked();
            disconnect = crate::kit::button(
                ui,
                crate::kit::Glyph::Unplug,
                "Disconnect",
                "Drop the connection and leave this pane's listing as it is",
            )
            .clicked();
        });
    if reconnect {
        let _ = s.layout.focus_pane(pane);
        s.dispatch_or_notice("remote.reconnect", &Value::Null);
    }
    if disconnect {
        let _ = s.layout.focus_pane(pane);
        s.dispatch_or_notice("remote.disconnect", &Value::Null);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fm_layout::PaneKind;
    use fm_vfs::VfsUri;

    #[test]
    fn protection_is_described_without_alarm() {
        let mut p = fm_engine::remote::Protection {
            post_quantum: true,
            key_exchange: "mlkem768x25519-sha256".into(),
            outdated_identity: false,
        };
        assert!(protection_text(&p).contains("quantum computers: mlkem768x25519-sha256"));
        p.post_quantum = false;
        p.key_exchange = "curve25519-sha256".into();
        let text = protection_text(&p);
        assert!(text.contains("encrypted, but not post-quantum: curve25519-sha256"));
        assert!(!text.contains("outdated"));
        p.outdated_identity = true;
        assert!(protection_text(&p).contains("outdated security"));
    }

    #[test]
    fn a_restored_sftp_pane_without_a_connection_shows_saved_servers() {
        let mut s = Session::default();
        let pane = s.layout.focused();
        let uri = VfsUri::parse("sftp://alice@nas.local/home/alice").expect("uri");
        if let Some(st) = s.layout.state_mut(pane) {
            st.kind = PaneKind::Sftp;
            st.location = uri;
        }
        s.poll();
        let st = s.layout.state(pane).expect("pane");
        assert_eq!(st.location, VfsUri::servers());
        assert_eq!(st.tree.root, VfsUri::servers());
    }
}
