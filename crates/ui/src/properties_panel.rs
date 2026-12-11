//! The Properties side panel: permission bits, owner and group, shown next to the main
//! column when the Permissions line is clicked. It edits an [`Edit`] (kept by the window
//! between frames) and returns what to apply; the window dispatches `file.chmod` /
//! `file.chown`. What the panel offers depends on the location ([`Location`]):
//!
//! - this computer (Linux, macOS): every user and group to choose from; a change the
//!   user may not make alone is applied "as administrator" (the system asks for a password);
//! - SFTP: the server's users and groups (its account files, else the names its listings
//!   show), or any number typed in the picker's filter; the server decides what is allowed;
//! - Windows: the owner only (take it, give it to Administrators, or type an account);
//! - a network share (SMB): owner and group shown, not changed.

use egui::{RichText, Ui};
use fm_vfs::{AccessInfo, Account, OwnerChange, Principal, Principals};

use crate::theme::Tokens;

/// The rwx grid in display order: (label, owner/group/other bit triples).
const CLASSES: [(&str, u32); 3] = [("Owner", 6), ("Group", 3), ("Others", 0)];
const SPECIAL: [(&str, u32, &str); 3] = [
    ("setuid", 0o4000, "Run as the file's owner"),
    (
        "setgid",
        0o2000,
        "Run as the file's group; new files inherit a folder's group",
    ),
    (
        "sticky",
        0o1000,
        "In a folder, only owners may delete their files",
    ),
];
/// Most names a picker lists at once (the filter narrows the rest).
const MAX_SHOWN: usize = 2_000;

/// Where the item lives, for what the panel can change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Location {
    /// This computer, Linux or macOS.
    Unix,
    /// This computer, Windows: owner only, by account name.
    Windows,
    /// An SFTP server: owner and group by number.
    Sftp,
    /// Shown, never changed (SMB, archives…).
    ReadOnly,
}

/// What the user has changed in the panel and not applied yet (kept between frames).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Edit {
    /// The items this edit belongs to (a new selection starts a new edit).
    pub key: String,
    pub mode: Option<u32>,
    /// The mode `mode` started from: while they are equal (untouched), the edit follows
    /// the item, so a saved change shows up.
    pub base_mode: Option<u32>,
    pub owner: Option<Principal>,
    pub group: Option<Principal>,
    /// Typed owner/group (SFTP numbers, a Windows account).
    pub owner_text: String,
    pub group_text: String,
    /// Also apply to everything inside the folder.
    pub recursive: bool,
    /// The user saw the "you give your ownership away" warning and still wants it.
    pub confirmed: bool,
    pub filter: String,
}

/// The item as it is now.
#[derive(Clone, Copy, Debug)]
pub struct Current<'a> {
    pub mode: Option<u32>,
    pub owner: Option<&'a Account>,
    pub group: Option<&'a Account>,
    pub folder: bool,
    pub location: Location,
    pub access: Option<&'a AccessInfo>,
    pub principals: Option<&'a Principals>,
}

/// What Apply should dispatch.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Request {
    pub mode: Option<u32>,
    pub owner: OwnerChange,
    pub recursive: bool,
    /// Ask for administrator rights (local Linux/macOS only).
    pub elevate: bool,
}

impl Edit {
    /// Whether anything differs from `now`.
    pub fn changed(&self, now: &Current<'_>) -> bool {
        !self.request(now).is_empty()
    }

    /// The pending changes as one request (owner/group only where they differ).
    pub fn request(&self, now: &Current<'_>) -> Request {
        let mode = self.mode.filter(|m| Some(*m) != now.mode);
        let differs = |want: &Option<Principal>, have: Option<&Account>| {
            want.clone().filter(|p| !same(p, have))
        };
        let owner = OwnerChange {
            owner: differs(&self.owner, now.owner),
            group: differs(&self.group, now.group),
        };
        let mut request = Request {
            mode,
            owner,
            recursive: self.recursive && now.folder,
            elevate: false,
        };
        request.elevate = needs_admin(&request, now);
        request
    }
}

impl Request {
    pub fn is_empty(&self) -> bool {
        self.mode.is_none() && self.owner.is_empty()
    }

    /// Why Apply cannot run as asked, in words for the panel.
    pub fn blocked(&self, now: &Current<'_>) -> Option<&'static str> {
        if self.elevate && self.recursive && self.mode.is_some() {
            return Some(
                "Permissions inside a folder are not changed with administrator rights. \
                 Untick \u{201c}Also apply to everything inside\u{201d}, or change only the owner.",
            );
        }
        if self.elevate && now.location != Location::Unix {
            return Some("You may not make this change here.");
        }
        None
    }
}

/// Whether `p` names the account `have`.
fn same(p: &Principal, have: Option<&Account>) -> bool {
    let Some(have) = have else {
        return false;
    };
    match p {
        Principal::Id(id) => have.id == Some(*id),
        Principal::Account(name) => {
            have.name
                .as_deref()
                .is_some_and(|n| n.eq_ignore_ascii_case(name))
                || have.sid.as_deref() == Some(name.as_str())
        }
    }
}

/// Whether the change needs administrator rights on this computer (Linux/macOS): root
/// may do anything; others may change the mode and the group (to one of their own groups)
/// of what they own, and never the owner.
pub fn needs_admin(request: &Request, now: &Current<'_>) -> bool {
    if now.location != Location::Unix || request.is_empty() {
        return false;
    }
    let Some(principals) = now.principals else {
        return false;
    };
    if principals.admin {
        return false;
    }
    let mine = match (principals.me, now.owner.and_then(|o| o.id)) {
        (Some(me), Some(owner)) => me == owner,
        _ => now.access.and_then(|a| a.you.permissions).unwrap_or(true),
    };
    let group_ok = match &request.owner.group {
        None => true,
        Some(Principal::Id(gid)) => principals.my_groups.contains(gid),
        Some(Principal::Account(_)) => false,
    };
    request.owner.owner.is_some() || !mine || !group_ok
}

/// Whether applying `request` takes the ownership away from the user running the app.
pub fn gives_away(request: &Request, now: &Current<'_>) -> bool {
    let Some(new) = &request.owner.owner else {
        return false;
    };
    let Some(principals) = now.principals else {
        return false;
    };
    let mine_now = match (principals.me, now.owner) {
        (Some(me), Some(owner)) if owner.id.is_some() => owner.id == Some(me),
        (_, Some(owner)) => match (&principals.me_name, &owner.name) {
            (Some(me), Some(name)) => me.eq_ignore_ascii_case(name),
            _ => false,
        },
        _ => false,
    };
    let to_me = match (new, principals.me, &principals.me_name) {
        (Principal::Id(id), Some(me), _) => *id == me,
        (Principal::Account(name), _, Some(me)) => name.eq_ignore_ascii_case(me),
        _ => false,
    };
    mine_now && !to_me
}

/// What the panel asks of the window this frame.
#[derive(Debug, Default)]
pub struct Shown {
    /// Apply was pressed: dispatch this.
    pub apply: Option<Request>,
    /// The hide chevron was pressed.
    pub hide: bool,
}

/// Show the panel as a card: a header with the edited mode and a hide button, then the
/// permission bits, owner and group, and Apply/Revert.
/// `align_bottom`: a screen y the card stretches down to when it is shorter (the main
/// column's Permissions row), so both columns end on one line.
pub fn show(
    ui: &mut Ui,
    tokens: &Tokens,
    now: &Current<'_>,
    edit: &mut Edit,
    align_bottom: Option<f32>,
) -> Shown {
    let mut shown = Shown::default();
    egui::Frame::new()
        .fill(tokens.bg)
        .stroke(egui::Stroke::new(tokens.border_width, tokens.border))
        .corner_radius(tokens.corner_radius)
        .inner_margin(egui::Margin::same((tokens.padding * 2.0) as i8))
        .show(ui, |ui| {
            // A fixed width: in a window sized to its content, the right-aligned hide button
            // and the section lines would otherwise take the whole screen.
            let rules = now
                .access
                .filter(|a| crate::properties_access::has_rules(a));
            ui.set_width(tokens.font_size * if rules.is_some() { 32.0 } else { 24.0 });
            if header(ui, tokens, edit, rules.is_some()) {
                shown.hide = true;
            }
            ui.add_space(tokens.padding);
            shown.apply = body(ui, tokens, now, edit);
            if let Some(access) = rules {
                ui.add_space(tokens.padding);
                crate::properties_access::who_has_access(ui, tokens, access, now.folder);
            }
            if let Some(bottom) = align_bottom {
                // The gap down to the row's bottom (inside the card's margin). Not
                // `set_min_height`: that measures from the content's end, not its top.
                let margin = tokens.padding * 2.0 + tokens.border_width;
                // `add_space` also adds the usual spacing between items.
                let gap = bottom - margin - ui.min_rect().bottom() - ui.spacing().item_spacing.y;
                if gap > 0.0 {
                    ui.add_space(gap);
                }
            }
        });
    shown
}

/// Title, the mode as edited and the hide button.
/// Returns whether hide was pressed.
fn header(ui: &mut Ui, tokens: &Tokens, edit: &Edit, rules: bool) -> bool {
    let mut hide = false;
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(match (edit.mode.is_some(), rules) {
                (true, _) => "Permissions",
                (false, true) => "Ownership and access",
                (false, false) => "Ownership",
            })
            .size(tokens.font_size + 2.0)
            .strong()
            .color(tokens.text),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            hide = chevron_button(ui, tokens, "Hide the permissions, owner and group").clicked();
        });
    });
    if let Some(mode) = edit.mode {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!(
                    "{}  {mode:04o}",
                    crate::properties::mode_string(mode)
                ))
                .monospace()
                .size(tokens.font_size + 4.0)
                .strong()
                .color(tokens.text),
            );
        });
    }
    hide
}

/// A small borderless ‹ button (the panel's hide control), highlighted on hover.
fn chevron_button(ui: &mut Ui, tokens: &Tokens, tip: &str) -> egui::Response {
    let side = ui.spacing().interact_size.y;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(side, side), egui::Sense::click());
    let hovered = response.hovered();
    if hovered {
        ui.painter()
            .rect_filled(rect, tokens.corner_radius, tokens.hover_bg);
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let c = rect.center();
    let h = 4.0 * tokens.zoom;
    let color = if hovered {
        tokens.text
    } else {
        tokens.text_muted
    };
    let stroke = egui::Stroke::new(1.6 * tokens.zoom, color);
    ui.painter().line_segment(
        [c + egui::vec2(h / 2.0, -h), c + egui::vec2(-h / 2.0, 0.0)],
        stroke,
    );
    ui.painter().line_segment(
        [c + egui::vec2(-h / 2.0, 0.0), c + egui::vec2(h / 2.0, h)],
        stroke,
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::Button, true, tip));
    response.on_hover_text(tip)
}

/// Everything below the header; returns the request when Apply was pressed.
fn body(ui: &mut Ui, tokens: &Tokens, now: &Current<'_>, edit: &mut Edit) -> Option<Request> {
    // Windows items have no permission bits: no empty section for them.
    if let Some(mode) = edit.mode.as_mut() {
        ui.add_space(tokens.padding);
        permissions(ui, tokens, mode);
        ui.add_space(tokens.padding);
    }
    if now.location != Location::Windows {
        crate::dialog_style::section_heading(ui, tokens, "Owner and group");
    }
    owners(ui, tokens, now, edit);
    if now.folder && now.location != Location::ReadOnly {
        ui.add_space(tokens.padding);
        ui.checkbox(&mut edit.recursive, "Also apply to everything inside")
            .on_hover_text(
                "Change every file and folder inside too. Files only keep or get \
                 \u{201c}Execute\u{201d} if they were programs already.",
            );
    }
    if now.location == Location::ReadOnly {
        return None;
    }
    let request = edit.request(now);
    let changed = !request.is_empty();
    if !changed {
        edit.confirmed = false;
    }
    let blocked = request.blocked(now);
    let warn_give_away = gives_away(&request, now) && !edit.confirmed;
    ui.add_space(tokens.padding);
    if let Some(why) = blocked {
        ui.label(RichText::new(why).color(tokens.warning));
    } else if request.elevate {
        crate::dialog_style::hint(
            ui,
            tokens,
            "Only an administrator may make this change: the system will ask for a password.",
        );
    }
    if warn_give_away {
        ui.label(
            RichText::new("You will no longer own this, and may not be able to change it back.")
                .color(tokens.warning),
        );
    }
    let mut out = None;
    ui.horizontal(|ui| {
        let (label, tip) = match (warn_give_away, request.elevate) {
            (true, _) => ("Give away…", "Make someone else the owner"),
            (false, true) => (
                "Apply as administrator…",
                "Apply the changes with administrator rights",
            ),
            (false, false) => ("Apply", "Apply the changes"),
        };
        let glyph = if request.elevate {
            crate::kit::Glyph::Shield
        } else {
            crate::kit::Glyph::Check
        };
        if crate::kit::primary(ui, changed && blocked.is_none(), glyph, label, tip).clicked() {
            if warn_give_away {
                edit.confirmed = true;
            } else {
                out = Some(request.clone());
            }
        }
        if crate::kit::button_enabled(
            ui,
            changed,
            crate::kit::Glyph::Reset,
            "Revert",
            "Undo the unapplied changes",
        )
        .clicked()
        {
            *edit = Edit {
                key: std::mem::take(&mut edit.key),
                mode: now.mode,
                base_mode: now.mode,
                ..Edit::default()
            };
        }
    });
    out
}

/// The rwx checkbox grid and the special bits, editing `mode`.
fn permissions(ui: &mut Ui, tokens: &Tokens, mode: &mut u32) {
    egui::Grid::new("fm-properties-perms")
        .num_columns(4)
        .min_col_width(tokens.font_size * 4.0)
        .spacing([tokens.padding * 2.0, tokens.padding * 1.5])
        .show(ui, |ui| {
            ui.label("");
            for h in ["Read", "Write", "Execute"] {
                crate::dialog_style::hint(ui, tokens, h);
            }
            ui.end_row();
            for (label, shift) in CLASSES {
                ui.label(label);
                for (bit, right) in [(4u32, "read"), (2, "write"), (1, "execute")] {
                    let mask = bit << shift;
                    let mut on = *mode & mask != 0;
                    let name = format!("{label}: {right}");
                    let response = ui.add(egui::Checkbox::without_text(&mut on));
                    response.widget_info(|| {
                        egui::WidgetInfo::selected(egui::accesskit::Role::CheckBox, true, on, &name)
                    });
                    if response.on_hover_text(&name).changed() {
                        *mode = if on { *mode | mask } else { *mode & !mask };
                    }
                }
                ui.end_row();
            }
        });
    ui.horizontal(|ui| {
        for (label, mask, tip) in SPECIAL {
            let mut on = *mode & mask != 0;
            if ui.checkbox(&mut on, label).on_hover_text(tip).changed() {
                *mode = if on { *mode | mask } else { *mode & !mask };
            }
        }
    });
}

/// The owner and group rows for the location.
fn owners(ui: &mut Ui, tokens: &Tokens, now: &Current<'_>, edit: &mut Edit) {
    let shown = |a: Option<&Account>| a.map(Account::shown).filter(|s| !s.is_empty());
    let unknown = || "unknown".to_string();
    egui::Grid::new("fm-properties-owners")
        .num_columns(2)
        .spacing([tokens.padding * 2.0, tokens.padding])
        .show(ui, |ui| match (now.location, now.principals) {
            (Location::Unix | Location::Sftp, Some(principals)) => {
                crate::dialog_style::hint(ui, tokens, "Owner");
                picker(
                    ui,
                    "Owner",
                    &principals.users,
                    now.owner,
                    &mut edit.owner,
                    &mut edit.filter,
                );
                ui.end_row();
                crate::dialog_style::hint(ui, tokens, "Group");
                picker(
                    ui,
                    "Group",
                    &principals.groups,
                    now.group,
                    &mut edit.group,
                    &mut edit.filter,
                );
                ui.end_row();
            }
            (Location::Sftp | Location::Unix, _) => {
                for (label, have, text, want) in [
                    ("Owner", now.owner, &mut edit.owner_text, &mut edit.owner),
                    ("Group", now.group, &mut edit.group_text, &mut edit.group),
                ] {
                    crate::dialog_style::hint(ui, tokens, label);
                    number(ui, tokens, label, have, text, want);
                    ui.end_row();
                }
            }
            // The Windows group is rarely meaningful (often "None"): not shown.
            (Location::Windows, _) => {
                crate::dialog_style::hint(ui, tokens, "Owner");
                ui.label(shown(now.owner).unwrap_or_else(unknown));
                ui.end_row();
            }
            (Location::ReadOnly, _) => {
                crate::dialog_style::hint(ui, tokens, "Owner");
                ui.label(shown(now.owner).unwrap_or_else(unknown));
                ui.end_row();
                crate::dialog_style::hint(ui, tokens, "Group");
                ui.label(shown(now.group).unwrap_or_else(unknown));
                ui.end_row();
            }
        });
    if now.location == Location::Windows {
        windows_owner(ui, tokens, now, edit);
    }
    if now.location == Location::ReadOnly {
        crate::dialog_style::hint(ui, tokens, "The owner is managed by the server here.");
    }
    if now.location == Location::Sftp {
        crate::dialog_style::hint(ui, tokens, "The server decides which changes you may make.");
    }
    if now.principals.is_some_and(|p| p.truncated) {
        crate::dialog_style::hint(
            ui,
            tokens,
            "Not every account is listed: there are too many.",
        );
    }
}

/// A drop-down of accounts with a filter; `want` is the chosen id (None: unchanged).
fn picker(
    ui: &mut Ui,
    label: &str,
    list: &[(u32, String)],
    have: Option<&Account>,
    want: &mut Option<Principal>,
    filter: &mut String,
) {
    let chosen = match want {
        Some(Principal::Id(id)) => Some(*id),
        _ => have.and_then(|a| a.id),
    };
    let text = chosen
        .map(|id| {
            list.iter()
                .find(|(i, _)| *i == id)
                .map_or_else(|| id.to_string(), |(_, n)| format!("{n} ({id})"))
        })
        .unwrap_or_else(|| "unknown".into());
    let mut chose = false;
    let inner = egui::ComboBox::from_id_salt(("fm-properties-picker", label))
        .selected_text(text.clone())
        .width(ui.spacing().interact_size.x * 4.0)
        .show_ui(ui, |ui| {
            ui.horizontal(|ui| {
                let caption = ui.label("Filter");
                ui.add(
                    egui::TextEdit::singleline(filter)
                        .hint_text("name or number")
                        .desired_width(f32::INFINITY),
                )
                .labelled_by(caption.id);
            });
            let needle = filter.to_lowercase();
            for (id, name) in list
                .iter()
                .filter(|(id, name)| {
                    needle.is_empty()
                        || name.to_lowercase().contains(&needle)
                        || id.to_string() == needle
                })
                .take(MAX_SHOWN)
            {
                if ui
                    .add(egui::Button::selectable(
                        chosen == Some(*id),
                        format!("{name} ({id})"),
                    ))
                    .clicked()
                {
                    *want = Some(Principal::Id(*id));
                    chose = true;
                }
            }
            // An id the list does not name (a server that hides its accounts).
            if let Ok(id) = needle.trim().parse::<u32>()
                && !list.iter().any(|(i, _)| *i == id)
                && ui
                    .add(egui::Button::selectable(false, format!("Use number {id}")))
                    .clicked()
            {
                *want = Some(Principal::Id(id));
                chose = true;
            }
        });
    // A choice clears the filter, so the picker opens with the whole list next time.
    if chose {
        filter.clear();
    }
    inner.response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::accesskit::Role::ComboBox,
            true,
            format!("{label}: {text}"),
        )
    });
}

/// A number field (SFTP): empty keeps the current value.
fn number(
    ui: &mut Ui,
    tokens: &Tokens,
    label: &str,
    have: Option<&Account>,
    text: &mut String,
    want: &mut Option<Principal>,
) {
    ui.horizontal(|ui| {
        let current = have.map(Account::shown).filter(|s| !s.is_empty());
        let response = ui.add(
            egui::TextEdit::singleline(text)
                .hint_text(current.clone().unwrap_or_else(|| "number".into()))
                .desired_width(ui.spacing().interact_size.x * 2.0),
        );
        response.widget_info(|| {
            egui::WidgetInfo::text_edit(
                true,
                current.clone().unwrap_or_default(),
                text.as_str(),
                label,
            )
        });
        let trimmed = text.trim();
        *want = trimmed.parse().ok().map(Principal::Id);
        if !trimmed.is_empty() && want.is_none() {
            ui.label(RichText::new("a number").color(tokens.warning));
        }
    });
}

/// Windows: shortcuts for taking ownership or giving it to Administrators, or a typed
/// account name.
fn windows_owner(ui: &mut Ui, tokens: &Tokens, now: &Current<'_>, edit: &mut Edit) {
    ui.add_space(tokens.padding / 2.0);
    ui.horizontal(|ui| {
        let me = now.principals.and_then(|p| p.me_name.clone());
        if let Some(me) = me
            && crate::kit::button(
                ui,
                crate::kit::Glyph::Key,
                "Take ownership",
                "Make yourself the owner",
            )
            .clicked()
        {
            edit.owner_text = me;
        }
        if crate::kit::button(
            ui,
            crate::kit::Glyph::Shield,
            "Administrators",
            "Make the Administrators group the owner",
        )
        .clicked()
        {
            edit.owner_text = "BUILTIN\\Administrators".into();
        }
    });
    ui.horizontal(|ui| {
        let caption = ui.label(RichText::new("New owner").color(tokens.text_muted));
        ui.add(
            egui::TextEdit::singleline(&mut edit.owner_text)
                .hint_text("or type an account name")
                .desired_width(f32::INFINITY),
        )
        .labelled_by(caption.id)
        .on_hover_text("For example DOMAIN\\name, or a name on this PC");
    });
    let typed = edit.owner_text.trim();
    edit.owner = (!typed.is_empty()).then(|| Principal::Account(typed.to_string()));
    if !typed.is_empty() {
        crate::dialog_style::hint(
            ui,
            tokens,
            "Changing the owner may need the app to run as administrator.",
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account(id: u32, name: &str) -> Account {
        Account {
            name: Some(name.into()),
            id: Some(id),
            sid: None,
        }
    }

    fn principals(me: u32, admin: bool) -> Principals {
        Principals {
            me: Some(me),
            admin,
            my_groups: vec![100, 200],
            me_name: Some("me".into()),
            ..Principals::default()
        }
    }

    fn now<'a>(owner: &'a Account, group: &'a Account, p: &'a Principals) -> Current<'a> {
        Current {
            mode: Some(0o644),
            owner: Some(owner),
            group: Some(group),
            folder: true,
            location: Location::Unix,
            access: None,
            principals: Some(p),
        }
    }

    #[test]
    fn an_edit_back_to_the_current_value_is_no_change() {
        let (o, g, p) = (
            account(1000, "me"),
            account(100, "staff"),
            principals(1000, false),
        );
        let now = now(&o, &g, &p);
        let edit = Edit {
            mode: Some(0o644),
            owner: Some(Principal::Id(1000)),
            group: Some(Principal::Id(100)),
            ..Edit::default()
        };
        assert!(!edit.changed(&now));
        let edit = Edit {
            mode: Some(0o600),
            ..edit
        };
        assert_eq!(edit.request(&now).mode, Some(0o600));
        assert!(edit.request(&now).owner.is_empty());
    }

    #[test]
    fn administrator_rights_only_when_the_user_may_not() {
        let (o, g, p) = (
            account(1000, "me"),
            account(100, "staff"),
            principals(1000, false),
        );
        let now = now(&o, &g, &p);
        let ask = |edit: Edit| edit.request(&now).elevate;
        assert!(!ask(Edit {
            mode: Some(0o600),
            ..Edit::default()
        }));
        assert!(
            !ask(Edit {
                group: Some(Principal::Id(200)),
                ..Edit::default()
            }),
            "one of my own groups"
        );
        assert!(
            ask(Edit {
                group: Some(Principal::Id(300)),
                ..Edit::default()
            }),
            "someone else's group"
        );
        assert!(ask(Edit {
            owner: Some(Principal::Id(0)),
            ..Edit::default()
        }));
        // Not mine: even the mode needs rights.
        let root = account(0, "root");
        let theirs = Current {
            owner: Some(&root),
            ..now
        };
        assert!(
            Edit {
                mode: Some(0o600),
                ..Edit::default()
            }
            .request(&theirs)
            .elevate
        );
        // Root never asks.
        let rootp = principals(0, true);
        let as_root = Current {
            principals: Some(&rootp),
            ..theirs
        };
        assert!(
            !Edit {
                owner: Some(Principal::Id(5)),
                ..Edit::default()
            }
            .request(&as_root)
            .elevate
        );
    }

    #[test]
    fn recursive_modes_are_not_changed_as_administrator() {
        let (o, g, p) = (
            account(0, "root"),
            account(0, "root"),
            principals(1000, false),
        );
        let now = now(&o, &g, &p);
        let edit = Edit {
            mode: Some(0o600),
            recursive: true,
            ..Edit::default()
        };
        let request = edit.request(&now);
        assert!(request.elevate && request.recursive);
        assert!(request.blocked(&now).is_some());
        let owner_only = Edit {
            owner: Some(Principal::Id(1000)),
            recursive: true,
            ..Edit::default()
        };
        assert!(owner_only.request(&now).blocked(&now).is_none());
    }

    #[test]
    fn giving_my_ownership_away_is_noticed() {
        let (o, g, p) = (
            account(1000, "me"),
            account(100, "staff"),
            principals(1000, false),
        );
        let now = now(&o, &g, &p);
        let to = |p: Principal| {
            gives_away(
                &Edit {
                    owner: Some(p),
                    ..Edit::default()
                }
                .request(&now),
                &now,
            )
        };
        assert!(to(Principal::Id(0)));
        assert!(!to(Principal::Id(1000)));
        // Windows: by name.
        let mine = Account {
            name: Some("PC\\me".into()),
            id: None,
            sid: None,
        };
        let win = Principals {
            me_name: Some("pc\\ME".into()),
            ..Principals::default()
        };
        let now = Current {
            owner: Some(&mine),
            location: Location::Windows,
            principals: Some(&win),
            ..now
        };
        let request = |name: &str| Request {
            owner: OwnerChange {
                owner: Some(Principal::Account(name.into())),
                group: None,
            },
            ..Request::default()
        };
        assert!(gives_away(&request("BUILTIN\\Administrators"), &now));
        assert!(!gives_away(&request("PC\\me"), &now));
    }

    #[test]
    fn read_only_locations_never_elevate() {
        let (o, g, p) = (
            account(0, "root"),
            account(0, "root"),
            principals(1000, false),
        );
        let now = Current {
            location: Location::Sftp,
            ..now(&o, &g, &p)
        };
        let edit = Edit {
            owner: Some(Principal::Id(5)),
            ..Edit::default()
        };
        assert!(!edit.request(&now).elevate);
    }
}
