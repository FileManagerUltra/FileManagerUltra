//! The General page: what an item is, where it is, how big it is, how full its drive is, and
//! for one item its attributes and access in plain words. Read-only. Properties shows it on
//! its first page, a Content pane as Information.

use egui::{RichText, Sense, Stroke, Ui, vec2};
use fm_engine::Session;
use fm_engine::devices::{Volume, display_label};
use fm_engine::inspection::{Inspection, PropsInfo};
use fm_engine::item_cmds::display_path;
use fm_engine::props::Details;
use fm_engine::props_cmds::Tab;
use fm_vfs::{Entry, EntryKind, VfsUri};

use crate::copy_label::CopyLabel;
use crate::filetype::{self, Kind};
use crate::listing::{format_mtime, human_size};
use crate::summary_view::{counted, group_digits};
use crate::theme::Tokens;

/// Everything the page shows, read from the session before drawing.
pub(crate) struct Facts {
    pub items: Vec<VfsUri>,
    /// Selected items inside another selected folder, counted with that folder.
    pub nested: usize,
    pub entry: Option<Entry>,
    /// The item is this drive.
    pub volume: Option<Volume>,
    /// The name of the drive the item is on.
    pub on_volume: Option<String>,
    /// What kind of item it is, in words.
    pub kind: String,
    pub info: PropsInfo,
    /// Counting waits for a file job on the same server.
    pub paused: bool,
}

impl Facts {
    pub fn of(s: &Session, inspection: &Inspection) -> Self {
        let entry = s.inspected_entry(inspection);
        let on_volume = inspection
            .single()
            .filter(|_| inspection.volume.is_none())
            .and_then(|one| s.volumes.volume_for(one))
            .map(|v| v.name);
        let kind = match entry.as_ref().map(|e| (&e.kind, e)) {
            Some((EntryKind::Dir, _)) => "Folder".to_string(),
            Some((EntryKind::Symlink { .. }, _)) => "Symbolic link".to_string(),
            Some((_, e)) => s.type_name(e).into_owned(),
            None => String::new(),
        };
        let info = inspection.info();
        let paused = !info.counted && inspection.items.iter().any(|item| s.scans_paused(item));
        Self {
            items: inspection.items.clone(),
            nested: inspection.nested,
            entry,
            volume: inspection.volume.clone(),
            on_volume,
            kind,
            info,
            paused,
        }
    }

    /// There is an Access section to show.
    pub fn has_access(&self) -> bool {
        self.items.len() == 1 && self.info.missing.is_none() && self.info.access.is_some()
    }

    pub fn is_folder(&self) -> bool {
        self.entry
            .as_ref()
            .is_some_and(|e| e.kind == EntryKind::Dir)
    }
}

/// The name of an item: its own, or the path of a root.
pub(crate) fn name_of(uri: &VfsUri) -> String {
    uri.file_name()
        .filter(|n| !n.is_empty())
        .map_or_else(|| display_path(uri), str::to_owned)
}

/// The colour of a kind of item.
pub(crate) fn kind_colour(tokens: &Tokens, kind: Kind) -> egui::Color32 {
    tokens.kind.of(kind)
}

/// The whole page. `numbers`: with the sizes; not where a summary with the same totals follows.
pub(crate) fn show(ui: &mut Ui, tokens: &Tokens, facts: &Facts, numbers: bool) {
    about(ui, tokens, facts, numbers);
    access(ui, tokens, facts);
}

/// Who may do what with the one item, when that is known.
pub(crate) fn access(ui: &mut Ui, tokens: &Tokens, facts: &Facts) {
    if let ([item], Some(access)) = (facts.items.as_slice(), &facts.info.access)
        && facts.info.missing.is_none()
    {
        let bits = facts.entry.as_ref().and_then(|e| e.meta.attributes);
        let folder = facts.is_folder();
        crate::properties_access::access(ui, tokens, access, &name_of(item), folder, bits);
    }
}

/// The page without its Access section.
pub(crate) fn about(ui: &mut Ui, tokens: &Tokens, facts: &Facts, numbers: bool) {
    let info = &facts.info;
    heading(ui, tokens, facts);
    ui.add_space(tokens.padding);
    if let Some(why) = &info.missing {
        ui.add(
            egui::Label::new(
                RichText::new(format!(
                    "This item could not be read any more, it may have been moved or deleted: {why}"
                ))
                .color(tokens.error),
            )
            .wrap(),
        );
    }
    if numbers {
        rule(ui, tokens);
        sizes(ui, tokens, facts);
    }
    if info.space.is_some() || facts.volume.is_some() {
        rule(ui, tokens);
        volume(ui, tokens, facts);
    }
    if facts.items.len() != 1 {
        return;
    }
    let folder = facts.is_folder();
    let bits = facts.entry.as_ref().and_then(|e| e.meta.attributes);
    if info.missing.is_some() || (bits.is_none() && info.access.is_none()) {
        return;
    }
    ui.add_space(tokens.padding);
    if let Some(bits) = bits {
        crate::properties_access::attributes(ui, tokens, bits, folder);
    }
}

/// The metadata read from inside a file, one section per kind.
pub(crate) fn details(ui: &mut Ui, tokens: &Tokens, details: &Details) {
    rows(
        ui,
        tokens,
        Tab::Details(details.kind).label(),
        details.rows.iter().map(|(k, v)| (k.as_str(), v.as_str())),
    );
}

/// Label and value pairs; a long value wraps.
fn rows<'a>(
    ui: &mut Ui,
    tokens: &Tokens,
    id: &str,
    rows: impl Iterator<Item = (&'a str, &'a str)>,
) {
    let label_w = (ui.available_width() * 0.32).clamp(60.0, tokens.font_size * 11.0);
    egui::Grid::new(("fm-facts", id))
        .num_columns(2)
        .spacing([tokens.padding * 2.0, tokens.padding])
        .max_col_width((ui.available_width() - label_w - tokens.padding * 2.0).max(40.0))
        .show(ui, |ui| {
            for (label, value) in rows {
                ui.scope(|ui| {
                    ui.set_max_width(label_w);
                    ui.add(egui::Label::new(RichText::new(label).color(tokens.text_muted)).wrap());
                });
                ui.add(egui::Label::new(RichText::new(value).color(tokens.text)).wrap());
                ui.end_row();
            }
        });
}

/// The large icon with the name, location, kind and time.
fn heading(ui: &mut Ui, tokens: &Tokens, facts: &Facts) {
    let side = tokens.font_size * 4.0;
    let kind = match facts.items.as_slice() {
        [one] if !facts.is_folder() && facts.volume.is_none() => {
            filetype::kind_of_name(one.file_name().unwrap_or_default())
        }
        _ => Kind::Folder,
    };
    ui.horizontal_top(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(side, side), Sense::hover());
        filetype::paint(
            ui.painter(),
            kind,
            rect.center(),
            side * 0.85,
            kind_colour(tokens, kind),
        );
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = tokens.padding * 0.75;
            let title = match facts.items.as_slice() {
                [one] => name_of(one),
                many => format!("{} items selected", group_digits(many.len() as u64)),
            };
            ui.add(
                egui::Label::new(
                    RichText::new(title)
                        .size(tokens.font_size * 1.3)
                        .strong()
                        .color(tokens.text),
                )
                .wrap(),
            );
            let location = match facts.items.as_slice() {
                [one] => one.parent().map(|parent| ("Location", parent, one.clone())),
                many => common_folder(many).map(|folder| ("Location", folder.clone(), folder)),
            };
            if let Some((label, folder, copy)) = location {
                let path = display_path(&folder);
                let full = display_path(&copy);
                line(ui, tokens, label, |ui| {
                    // The path gives way to the button, which keeps its place after it.
                    let side = crate::theme::MIN_TARGET.max(tokens.font_size * 1.7);
                    let room = ui.available_width() - side - ui.spacing().item_spacing.x;
                    ui.scope(|ui| {
                        ui.set_max_width(room.max(20.0));
                        CopyLabel::new(RichText::new(&path).color(tokens.text), &path, "location")
                            .show(ui);
                    });
                    let button = crate::tab_strip::quiet_icon(
                        ui,
                        tokens,
                        crate::kit::Glyph::Copy,
                        &format!("Copy the path {full}"),
                    );
                    if button.clicked() {
                        ui.ctx().copy_text(full.clone());
                    }
                });
            }
            let text = |ui: &mut Ui, label: &str, value: String| {
                line(ui, tokens, label, |ui| {
                    ui.add(egui::Label::new(RichText::new(value).color(tokens.text)).wrap());
                });
            };
            if let Some(drive) = &facts.volume {
                text(ui, "Drive", display_label(&drive.name));
                if !drive.filesystem.is_empty() {
                    text(ui, "Filesystem", display_label(&drive.filesystem));
                }
            } else if !facts.kind.is_empty() {
                text(ui, "Kind", facts.kind.clone());
            }
            if let Some(entry) = &facts.entry {
                if let Some(target) = link_target(entry) {
                    text(ui, "Points to", target);
                }
                if let Some(at) = entry.modified {
                    text(ui, "Modified", format_mtime(at));
                }
                if let Some(at) = entry.meta.created {
                    text(ui, "Created", format_mtime(at));
                }
            }
            if facts.nested > 0 {
                crate::dialog_style::hint(
                    ui,
                    tokens,
                    format!(
                        "{} inside another selected folder, counted once",
                        counted(facts.nested as u64, "item is", "items are")
                    ),
                );
            }
        });
    });
}

fn link_target(entry: &Entry) -> Option<String> {
    match &entry.kind {
        EntryKind::Symlink { target } if !target.is_empty() => Some(target.clone()),
        _ => None,
    }
}

/// The deepest folder that holds all of `items`.
fn common_folder(items: &[VfsUri]) -> Option<VfsUri> {
    let mut folder = items.first()?.parent()?;
    for item in items {
        while !folder.is_ancestor_of(item) {
            folder = folder.parent()?;
        }
    }
    Some(folder)
}

/// A label with what `value` draws beside it.
fn line(ui: &mut Ui, tokens: &Tokens, label: &str, value: impl FnOnce(&mut Ui)) {
    // Set before the row starts: it takes its least height from this.
    ui.spacing_mut().interact_size.y = tokens.font_size + 4.0;
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(
            vec2(tokens.font_size * 5.5, tokens.font_size + 4.0),
            Sense::hover(),
        );
        let mut place = ui.new_child(egui::UiBuilder::new().max_rect(rect));
        place.add(
            egui::Label::new(RichText::new(label).color(tokens.text_muted))
                .wrap_mode(egui::TextWrapMode::Extend),
        );
        value(ui);
    });
}

fn rule(ui: &mut Ui, tokens: &Tokens) {
    let (rect, _) = ui.allocate_exact_size(
        vec2(ui.available_width(), tokens.padding * 1.5),
        Sense::hover(),
    );
    ui.painter().hline(
        rect.x_range(),
        rect.center().y,
        Stroke::new(tokens.border_width, tokens.border),
    );
}

/// The big numbers: total size, and for folders and selections what is inside.
fn sizes(ui: &mut Ui, tokens: &Tokens, facts: &Facts) {
    let info = &facts.info;
    let more = if info.counted { "" } else { "…" };
    let several = facts.items.len() > 1;
    let size = (
        if facts.volume.is_some() {
            "Used"
        } else if several || facts.is_folder() {
            "Total size"
        } else {
            "Size"
        },
        format!("{}{more}", human_size(info.bytes)),
        format!("{} bytes", group_digits(info.bytes)),
    );
    if let Some(why) = &info.failed {
        if info.missing.is_none() {
            ui.add(
                egui::Label::new(
                    RichText::new(format!("The size is not known: {why}")).color(tokens.warning),
                )
                .wrap(),
            );
        }
        return;
    }
    let mut numbers = Vec::new();
    // A folder that cannot be counted here shows no zero.
    if info.note.is_none() {
        numbers.push(size);
    }
    if info.note.is_none() && facts.volume.is_none() && (several || facts.is_folder()) {
        let count = |n: u64| (format!("{}{more}", group_digits(n)), String::new());
        for (label, n) in [("Files", info.files), ("Folders", info.dirs)] {
            let (shown, tip) = count(n);
            numbers.push((label, shown, tip));
        }
        if info.other > 0 {
            let (shown, tip) = count(info.other);
            numbers.push(("Other", shown, tip));
        }
    }
    big_numbers(ui, tokens, &numbers);
    if facts.paused {
        crate::dialog_style::hint(ui, tokens, crate::summary_view::PAUSED);
    }
    if !info.counted {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(200));
    }
    if let Some(note) = &info.note {
        crate::dialog_style::hint(ui, tokens, note.clone());
    }
    let warn = |ui: &mut Ui, text: String| {
        ui.add(egui::Label::new(RichText::new(text).color(tokens.warning)).wrap());
    };
    if info.stopped {
        warn(ui, "Stopped counting: these are the totals so far.".into());
    }
    if info.unreadable > 0 {
        warn(
            ui,
            format!(
                "{} could not be read and is not in the totals.",
                counted(info.unreadable, "item", "items")
            ),
        );
    }
    if info.truncated {
        warn(ui, "Stopped counting: there are too many items.".into());
    }
}

/// Numbers side by side with a divider between them, or below each other when they do not fit.
fn big_numbers(ui: &mut Ui, tokens: &Tokens, numbers: &[(&str, String, String)]) {
    let font = egui::FontId::proportional(tokens.font_size * 1.6);
    let gap = tokens.padding * 3.0;
    let widest = numbers
        .iter()
        .map(|(label, value, _)| {
            let width = |text: &str, font: egui::FontId| {
                ui.painter()
                    .layout_no_wrap(text.to_owned(), font, tokens.text)
                    .size()
                    .x
            };
            width(value, font.clone()).max(width(label, tokens.font()))
        })
        .fold(0.0, f32::max);
    let one = |ui: &mut Ui, (label, value, tip): &(&str, String, String)| {
        ui.spacing_mut().item_spacing.y = 2.0;
        crate::dialog_style::hint(ui, tokens, *label);
        let shown = ui.label(
            RichText::new(value)
                .font(font.clone())
                .strong()
                .color(tokens.text),
        );
        if !tip.is_empty() {
            shown.on_hover_text(tip);
        }
    };
    let column = ui.available_width() / numbers.len().max(1) as f32;
    if numbers.len() > 1 && widest + gap * 2.0 <= column {
        let out = ui.columns(numbers.len(), |columns| {
            for (i, (ui, number)) in columns.iter_mut().zip(numbers).enumerate() {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    ui.add_space(if i == 0 { 0.0 } else { gap });
                    ui.vertical(|ui| one(ui, number));
                });
            }
            columns.iter().map(|ui| ui.min_rect()).collect::<Vec<_>>()
        });
        for rect in out.iter().skip(1) {
            ui.painter().vline(
                rect.left() + gap / 2.0,
                rect.y_range(),
                Stroke::new(tokens.border_width, tokens.border),
            );
        }
    } else {
        for number in numbers {
            ui.vertical(|ui| one(ui, number));
        }
    }
}

/// How full the drive is: a bar with its percentage and the free space in words.
fn volume(ui: &mut Ui, tokens: &Tokens, facts: &Facts) {
    let name = match &facts.volume {
        Some(drive) => Some(&drive.name),
        None => facts.on_volume.as_ref(),
    };
    let title = match name {
        Some(name) if facts.volume.is_none() => format!("Volume {}", display_label(name)),
        _ => "Volume".to_string(),
    };
    let Some(space) = facts.info.space.filter(|space| space.total > 0) else {
        ui.add(egui::Label::new(RichText::new(title).strong().color(tokens.text)).wrap());
        crate::dialog_style::hint(ui, tokens, "How full it is is not known.");
        return;
    };
    let used = space.total.saturating_sub(space.available);
    let share = crate::summary_view::percent(used, space.total).unwrap_or_default();
    ui.add(
        egui::Label::new(
            RichText::new(format!("{title}, {share} used"))
                .strong()
                .color(tokens.text),
        )
        .wrap(),
    );
    ui.add(crate::progress_meter::ProgressMeter::of(used, space.total));
    ui.label(
        RichText::new(format!(
            "{} free of {}",
            human_size(space.available),
            human_size(space.total)
        ))
        .color(tokens.text),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn items_from_different_folders_share_the_one_above_them() {
        let uris = |list: &[&str]| -> Vec<VfsUri> {
            list.iter()
                .map(|u| VfsUri::parse(u).expect("uri"))
                .collect()
        };
        let common = |list: &[&str]| common_folder(&uris(list)).map(|u| u.to_string());
        assert_eq!(common(&["/a/b/c", "/a/d"]).as_deref(), Some("file:///a"));
        assert_eq!(common(&["/a/b", "/a/c"]).as_deref(), Some("file:///a"));
        assert_eq!(common(&["/x", "/y"]).as_deref(), Some("file:///"));
        assert_eq!(common(&["/x", "sftp://h/y"]), None);
    }
}
