//! The Attributes and Access sections of the Properties window, in plain words: what the
//! Windows attributes mean for this item, what the user may do with it (asked from the
//! operating system on the Properties thread) and, on Windows, who has access.
//! Read-only over the session.

use egui::{RichText, Ui};
use fm_vfs::{AccessEntry, AccessInfo, AccessLevel, AppliesTo, WellKnown, YourAccess};

use crate::kit::Glyph;
use crate::theme::Tokens;

/// Widest the explanations grow before wrapping, in multiples of the font size.
const TEXT_EMS: f32 = 30.0;

/// One "what you can do" line.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Can {
    pub right: Right,
    pub what: &'static str,
    pub allowed: Option<bool>,
}

/// A kind of right, each with its own icon and colour so it is known without reading.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Right {
    Read,
    Change,
    Delete,
    /// Change who has access (full control).
    Admin,
}

impl Right {
    fn glyph(self) -> Glyph {
        match self {
            Self::Read => Glyph::Eye,
            Self::Change => Glyph::Pencil,
            Self::Delete => Glyph::Trash,
            Self::Admin => Glyph::Key,
        }
    }

    fn colour(self, tokens: &Tokens) -> egui::Color32 {
        match self {
            Self::Read => tokens.access_read,
            Self::Change => tokens.access_change,
            Self::Delete => tokens.access_delete,
            Self::Admin => tokens.access_admin,
        }
    }

    /// The icon for a rule's level; `None` for special combinations.
    pub(crate) fn of_level(level: AccessLevel) -> Option<Self> {
        match level {
            AccessLevel::FullControl => Some(Self::Admin),
            AccessLevel::Modify | AccessLevel::Write => Some(Self::Change),
            AccessLevel::ReadExecute | AccessLevel::Read => Some(Self::Read),
            AccessLevel::Special => None,
        }
    }
}

/// A right's icon in its colour, the size of a line of text.
fn right_icon(ui: &mut Ui, tokens: &Tokens, glyph: Glyph, colour: egui::Color32) {
    let size = tokens.font_size * 1.15;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
    crate::kit::paint(ui.painter(), glyph, rect.center(), size, colour);
}

/// `What you can do with folder Screenshots`.
pub(crate) fn can_heading(name: &str, folder: bool) -> String {
    let kind = if folder { "folder" } else { "file" };
    format!("What you can do with {kind} {name}")
}

/// What the user may do, worded for a file or a folder.
pub(crate) fn can_lines(you: &YourAccess, folder: bool, windows_rules: bool) -> Vec<Can> {
    let mut out = vec![
        Can {
            right: Right::Read,
            what: if folder {
                "See what is inside"
            } else {
                "Open and read it"
            },
            allowed: you.read,
        },
        Can {
            right: Right::Change,
            what: if folder {
                "Add or change items in it"
            } else {
                "Change it"
            },
            allowed: you.change,
        },
        Can {
            right: Right::Delete,
            what: "Delete it",
            allowed: you.delete,
        },
    ];
    out.push(Can {
        right: Right::Admin,
        what: if windows_rules {
            "Change who has access"
        } else {
            "Change its permissions"
        },
        allowed: you.permissions,
    });
    out
}

/// Why changing is not allowed, when it is not.
pub(crate) fn why_not(
    you: &YourAccess,
    file_read_only: bool,
    windows_rules: bool,
) -> Option<&'static str> {
    if you.change != Some(false) && you.delete != Some(false) {
        return None;
    }
    Some(if file_read_only && you.change == Some(false) {
        "It cannot be changed because its Read-only mark is on (see Attributes). Turn the \
mark off first, for example in Explorer's Properties."
    } else if windows_rules {
        "Its security settings do not allow this for your account. The owner or an \
administrator can change that in Explorer (Properties, Security)."
    } else {
        "Its permissions do not allow this for your account. Its owner can change them."
    })
}

/// A friendly name for an access rule's account; `true` when it is the user running the app.
pub(crate) fn who(entry: &AccessEntry, me: Option<(&str, &str)>) -> (String, bool) {
    if let Some(known) = entry.well_known {
        let text = match known {
            WellKnown::Everyone => "Everyone",
            WellKnown::System => "Windows itself (SYSTEM)",
            WellKnown::Administrators => "Administrators of this PC",
            WellKnown::Users => "All users of this PC",
            WellKnown::AuthenticatedUsers => "Everyone who signs in",
            WellKnown::CreatorOwner => "Whoever creates an item here",
            WellKnown::TrustedInstaller => "Windows Update (TrustedInstaller)",
        };
        return (text.to_string(), false);
    }
    let (domain, name) = entry
        .who
        .split_once('\\')
        .unwrap_or(("", entry.who.as_str()));
    let mine = me.is_some_and(|(my_domain, my_name)| {
        name.eq_ignore_ascii_case(my_name)
            && (domain.is_empty() || domain.eq_ignore_ascii_case(my_domain))
    });
    let shown = if mine {
        format!("You ({name})")
    } else {
        name.to_string()
    };
    (shown, mine)
}

/// The level of a rule in words.
pub(crate) fn level_words(level: AccessLevel) -> &'static str {
    match level {
        AccessLevel::FullControl => "Full control: everything, including who has access",
        AccessLevel::Modify => "Change: open, change and delete",
        AccessLevel::ReadExecute => "Open: read and run programs",
        AccessLevel::Read => "Read only",
        AccessLevel::Write => "Write only",
        AccessLevel::Special => "Some rights (special)",
    }
}

/// The rights in a mask as a short phrase: `delete it`, `read or change it`…
pub(crate) fn rights_words(mask: u32) -> String {
    use fm_vfs::access::rights;
    let m = rights::map_generic(mask);
    if AccessLevel::of(m) == AccessLevel::FullControl {
        return "do anything with it".to_string();
    }
    let parts: Vec<&str> = [
        (rights::READ_DATA, "read"),
        (rights::WRITE_DATA | rights::APPEND_DATA, "change"),
        (rights::EXECUTE, "run"),
        (rights::DELETE, "delete"),
        (rights::WRITE_DAC, "change who has access to"),
        (rights::WRITE_OWNER, "take over"),
    ]
    .into_iter()
    .filter(|(bits, _)| m & bits != 0)
    .map(|(_, w)| w)
    .collect();
    match parts.as_slice() {
        [] => "use some special rights on it".to_string(),
        [one] => format!("{one} it"),
        [rest @ .., last] => format!("{} or {last} it", rest.join(", ")),
    }
}

/// Where a folder's rule applies, when it is not the usual "this folder and everything in it".
pub(crate) fn scope_words(applies: AppliesTo) -> Option<&'static str> {
    match applies {
        AppliesTo::ThisSubfoldersAndFiles => None,
        AppliesTo::ThisOnly => Some("this folder only, not what is inside"),
        AppliesTo::ThisAndSubfolders => Some("this folder and its subfolders, not files"),
        AppliesTo::ThisAndFiles => Some("this folder and its files, not subfolders"),
        AppliesTo::SubfoldersAndFilesOnly => Some("only to what is inside, not the folder"),
        AppliesTo::SubfoldersOnly => Some("only to subfolders inside"),
        AppliesTo::FilesOnly => Some("only to files inside"),
    }
}

/// The account running the app (`DOMAIN`, `name`), to mark "You" in the rules.
fn me() -> Option<(String, String)> {
    let name = std::env::var("USERNAME").ok()?;
    let domain = std::env::var("USERDOMAIN").unwrap_or_default();
    Some((domain, name))
}

fn mark(ui: &mut Ui, tokens: &Tokens, allowed: Option<bool>) {
    let size = tokens.font_size;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
    match allowed {
        Some(true) => crate::kit::paint(
            ui.painter(),
            Glyph::Check,
            rect.center(),
            size,
            tokens.success,
        ),
        Some(false) => crate::kit::paint(
            ui.painter(),
            Glyph::Cross,
            rect.center(),
            size,
            tokens.error,
        ),
        None => {
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                "?",
                egui::FontId::proportional(size),
                tokens.text_muted,
            );
        }
    }
}

fn wrapped(ui: &mut Ui, text: impl Into<String>, color: egui::Color32) {
    ui.add(egui::Label::new(RichText::new(text).color(color)).wrap());
}

/// The Attributes section for an item with Windows attribute bits.
pub fn attributes(ui: &mut Ui, tokens: &Tokens, bits: u32, folder: bool) {
    crate::dialog_style::section_heading(ui, tokens, "Attributes");
    ui.scope(|ui| {
        ui.set_max_width(tokens.font_size * TEXT_EMS);
        for line in crate::win_attrs::lines(bits, folder) {
            let answer = if line.on { "Yes" } else { "No" };
            ui.label(
                RichText::new(format!("{}: {answer}", line.label))
                    .strong()
                    .color(tokens.text),
            );
            wrapped(ui, line.explain, tokens.text_muted);
            ui.add_space(tokens.padding);
        }
    });
}

/// The Access section: what you can do, why not, and (Windows) who has access.
pub fn access(
    ui: &mut Ui,
    tokens: &Tokens,
    info: &AccessInfo,
    name: &str,
    folder: bool,
    attribute_bits: Option<u32>,
) {
    // Rules, inheritance or a null DACL are only reported on Windows.
    let windows_rules =
        !info.entries.is_empty() || info.inherits.is_some() || info.open_to_everyone;
    crate::dialog_style::section_heading(ui, tokens, "Access");
    ui.scope(|ui| {
        ui.set_max_width(tokens.font_size * TEXT_EMS);
        crate::dialog_style::hint(ui, tokens, can_heading(name, folder));
        for can in can_lines(&info.you, folder, windows_rules) {
            ui.horizontal(|ui| {
                mark(ui, tokens, can.allowed);
                right_icon(ui, tokens, can.right.glyph(), can.right.colour(tokens));
                let suffix = match can.allowed {
                    Some(true) => "",
                    Some(false) => "  (not allowed)",
                    None => "  (could not check)",
                };
                ui.label(RichText::new(format!("{}{suffix}", can.what)).color(tokens.text));
            });
        }
        let read_only = attribute_bits.is_some_and(|b| crate::win_attrs::file_read_only(b, folder));
        if let Some(why) = why_not(&info.you, read_only, windows_rules) {
            wrapped(ui, why, tokens.warning);
        }
        if !windows_rules {
            return;
        }
        ui.add_space(tokens.padding);
        crate::dialog_style::hint(ui, tokens, "Who has access");
        if info.open_to_everyone {
            wrapped(
                ui,
                "This item has no access rules, so everyone can do everything with it.",
                tokens.warning,
            );
        }
        let me = me();
        let me = me.as_ref().map(|(d, n)| (d.as_str(), n.as_str()));
        for entry in &info.entries {
            let (name, mine) = who(entry, me);
            let name = RichText::new(name).strong().color(tokens.text);
            ui.label(name).on_hover_text(if mine {
                format!("{} (the account running this app)", entry.who)
            } else {
                entry.who.clone()
            });
            ui.horizontal(|ui| {
                if entry.allow {
                    let (glyph, colour) = match Right::of_level(entry.level()) {
                        Some(right) => (right.glyph(), right.colour(tokens)),
                        None => (Glyph::Shield, tokens.text_muted),
                    };
                    right_icon(ui, tokens, glyph, colour);
                    wrapped(ui, level_words(entry.level()), tokens.text);
                } else {
                    right_icon(ui, tokens, Glyph::Lock, tokens.error);
                    wrapped(
                        ui,
                        format!("Not allowed to {}", rights_words(entry.mask)),
                        tokens.error,
                    );
                }
            });
            let mut detail = vec![if entry.inherited() {
                "from the folder above"
            } else {
                "set on this item"
            }];
            if folder && let Some(scope) = scope_words(entry.applies_to()) {
                detail.push(scope);
            }
            crate::dialog_style::hint(ui, tokens, detail.join(" · "));
            ui.add_space(tokens.padding);
        }
        if info.more_entries > 0 {
            crate::dialog_style::hint(
                ui,
                tokens,
                format!(
                    "{} more rules are not shown (see Explorer's Security tab)",
                    info.more_entries
                ),
            );
        }
        if info.inherits == Some(false) {
            wrapped(
                ui,
                "This item does not take its access from the folder above; its rules were \
set on it directly.",
                tokens.text_muted,
            );
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(who: &str, well_known: Option<WellKnown>) -> AccessEntry {
        AccessEntry {
            who: who.into(),
            well_known,
            allow: true,
            mask: 0x001F_01FF,
            flags: 0x13,
        }
    }

    #[test]
    fn folders_and_files_are_worded_differently() {
        let you = YourAccess {
            read: Some(true),
            change: Some(false),
            delete: None,
            permissions: Some(true),
        };
        assert_eq!(
            can_heading("Screenshots", true),
            "What you can do with folder Screenshots"
        );
        assert_eq!(
            can_heading("notes.txt", false),
            "What you can do with file notes.txt"
        );
        let folder = can_lines(&you, true, true);
        assert_eq!(folder[0].what, "See what is inside");
        assert_eq!(folder[1].what, "Add or change items in it");
        assert_eq!(folder[3].what, "Change who has access");
        let file = can_lines(&you, false, false);
        assert_eq!(file[0].what, "Open and read it");
        assert_eq!(file[1].allowed, Some(false));
        assert_eq!(file[3].what, "Change its permissions");
    }

    #[test]
    fn the_reason_names_the_read_only_mark_first() {
        let you = YourAccess {
            change: Some(false),
            ..YourAccess::default()
        };
        assert!(why_not(&you, true, true).is_some_and(|w| w.contains("Read-only mark")));
        assert!(why_not(&you, false, true).is_some_and(|w| w.contains("security settings")));
        assert!(why_not(&you, false, false).is_some_and(|w| w.contains("permissions")));
        let fine = YourAccess {
            change: Some(true),
            delete: Some(true),
            ..YourAccess::default()
        };
        assert_eq!(why_not(&fine, true, true), None);
    }

    #[test]
    fn accounts_get_friendly_names_and_you_are_marked() {
        let me = Some(("SecuDrome", "Secutor"));
        assert_eq!(
            who(&entry("NT AUTHORITY\\SYSTEM", Some(WellKnown::System)), me),
            ("Windows itself (SYSTEM)".to_string(), false)
        );
        assert_eq!(
            who(&entry("SECUDROME\\secutor", None), me),
            ("You (secutor)".to_string(), true)
        );
        assert_eq!(
            who(&entry("OTHER\\Secutor", None), me),
            ("Secutor".to_string(), false)
        );
        assert_eq!(
            who(&entry("S-1-5-21-1-2-3-500", None), me),
            ("S-1-5-21-1-2-3-500".to_string(), false)
        );
    }

    #[test]
    fn every_right_has_its_own_icon_and_colour() {
        let you = YourAccess::default();
        let rights: Vec<Right> = can_lines(&you, false, true)
            .iter()
            .map(|c| c.right)
            .collect();
        assert_eq!(
            rights,
            vec![Right::Read, Right::Change, Right::Delete, Right::Admin]
        );
        let t = Tokens::dark();
        for (i, a) in rights.iter().enumerate() {
            for b in rights.iter().skip(i + 1) {
                assert_ne!(a.glyph(), b.glyph());
                assert_ne!(a.colour(&t), b.colour(&t));
            }
        }
        assert_eq!(
            Right::of_level(AccessLevel::FullControl),
            Some(Right::Admin)
        );
        assert_eq!(Right::of_level(AccessLevel::Read), Some(Right::Read));
        assert_eq!(Right::of_level(AccessLevel::Special), None);
    }

    #[test]
    fn the_usual_scope_is_not_mentioned() {
        assert_eq!(scope_words(AppliesTo::ThisSubfoldersAndFiles), None);
        assert!(scope_words(AppliesTo::FilesOnly).is_some());
        assert_eq!(rights_words(0x0001_0000), "delete it");
        assert_eq!(rights_words(0x0001_0003), "read, change or delete it");
        assert_eq!(rights_words(0x1000_0000), "do anything with it");
        assert_eq!(rights_words(0x0010_0000), "use some special rights on it");
        assert_eq!(
            level_words(AccessLevel::FullControl),
            "Full control: everything, including who has access"
        );
    }
}
