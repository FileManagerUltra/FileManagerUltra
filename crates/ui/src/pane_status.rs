//! The line below a Files pane: the button that hides or shows its sidebar, how many items
//! the folder has, what is selected and the free space, each as far as the room goes
//! (capability `panes`). It only uses what the pane already knows: it never counts a folder.

use std::hash::{Hash, Hasher};

use egui::{Rect, Sense, Ui, pos2, vec2};
use fm_engine::Session;
use fm_layout::{ListingState, PaneId};
use fm_vfs::Entry;

use crate::theme::{MIN_TARGET, Tokens};

/// Between the parts of the line.
const GAP: f32 = 16.0;

/// Height of the line under a pane body `available` high; 0 when the list needs that room.
pub(crate) fn height(ui: &Ui, available: f32) -> f32 {
    let line = ui.spacing().interact_size.y.max(MIN_TARGET);
    if available < line * 4.0 { 0.0 } else { line }
}

/// Number of selected files whose size is known, and that size.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Known {
    files: usize,
    bytes: u64,
}

fn known_size(entries: &[Entry], listing: &ListingState) -> Known {
    let mut known = Known::default();
    for entry in entries {
        if let Some(size) = entry.size
            && !entry.is_dir_like()
            && listing.is_selected(&entry.name)
        {
            known.files += 1;
            known.bytes = known.bytes.saturating_add(size);
        }
    }
    known
}

/// [`known_size`], worked out again only when the folder or the selection changed.
fn selection_size(
    ui: &Ui,
    pane: PaneId,
    folder: (&fm_vfs::VfsUri, u64),
    entries: &[Entry],
    listing: &ListingState,
) -> Known {
    let mut hasher = std::hash::DefaultHasher::new();
    // The location and the revision of its listing: a refresh counts again.
    folder.hash(&mut hasher);
    listing.selection().for_each(|name| name.hash(&mut hasher));
    let key = hasher.finish();
    let id = egui::Id::NULL.with(("fm-selection-size", pane));
    if let Some((_, known)) = ui
        .data(|d| d.get_temp::<(u64, Known)>(id))
        .filter(|(at, _)| *at == key)
    {
        return known;
    }
    let known = known_size(entries, listing);
    ui.data_mut(|d| d.insert_temp(id, (key, known)));
    known
}

/// "3 selected · 4.2 MiB"; a folder's size is not known here, so then it says for how many
/// files the size is.
fn selected_label(selected: usize, known: Known) -> String {
    let size = crate::listing::human_size(known.bytes);
    match known.files {
        0 => format!("{selected} selected"),
        n if n == selected => format!("{selected} selected · {size}"),
        1 => format!("{selected} selected · {size} in 1 file"),
        n => format!("{selected} selected · {size} in {n} files"),
    }
}

/// Draw the line, `height` high (see [`height`]).
pub(crate) fn show(ui: &mut Ui, s: &mut Session, pane: PaneId, tokens: &Tokens, height: f32) {
    let Some(state) = s.layout.state(pane) else {
        return;
    };
    let location = state.location.clone();
    let shown = !state.sidebar_hidden;
    let (count, selected) = match s.gallery_selected_size(pane) {
        // Files of the subfolders too, selected by their whole path.
        Some((n, files, bytes)) => {
            let count = s.gallery_view(pane).map(|view| {
                let files = if view.files == 1 { "file" } else { "files" };
                let folders = if view.folders == 1 {
                    "folder"
                } else {
                    "folders"
                };
                format!("{} {files} in {} {folders}", view.files, view.folders)
            });
            let selected = (n > 0).then(|| selected_label(n, Known { files, bytes }));
            (count, selected)
        }
        None => {
            let view = s.pane_view(pane);
            let count = view.as_ref().map(|(_, ix)| match ix.order.len() {
                1 => "1 item".to_string(),
                n => format!("{n} items"),
            });
            let selected = view.as_ref().and_then(|(entries, ix)| {
                let folder = (&location, ix.revision);
                let listing = &s.layout.state(pane)?.listing;
                let n = listing.selected_count();
                let known = || selection_size(ui, pane, folder, entries, listing);
                (n > 0).then(|| selected_label(n, known()))
            });
            (count, selected)
        }
    };
    let free = s.free_space(&location).map(|space| {
        let left = crate::listing::human_size(space.available);
        let total = crate::listing::human_size(space.total);
        [format!("{left} free of {total}"), format!("{left} free")]
    });

    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    ui.painter().hline(
        rect.x_range(),
        rect.top(),
        egui::Stroke::new(1.0, tokens.border),
    );
    let mut line = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    let ui = &mut line;
    if sidebar_button(ui, tokens, shown).clicked() {
        s.dispatch_or_notice("pane.sidebar", &serde_json::json!({ "pane": pane }));
    }
    ui.spacing_mut().item_spacing.x = GAP;
    let width = |ui: &Ui, text: &str| {
        ui.painter()
            .layout_no_wrap(text.to_owned(), tokens.font(), tokens.text)
            .size()
            .x
    };
    let mut room = ui.available_width() - GAP / 2.0;
    // What is selected matters most, then the count, then the free space.
    let selected_width = selected.as_ref().map_or(0.0, |t| width(ui, t) + GAP);
    room -= selected_width;
    let count = count.filter(|t| {
        let needs = width(ui, t) + GAP;
        let fits = selected.is_none() || needs <= room;
        if fits {
            room -= needs;
        }
        fits
    });
    let free = free.and_then(|texts| texts.into_iter().find(|t| width(ui, t) <= room));
    if let Some(count) = count {
        ui.add(egui::Label::new(tokens.muted(count)).truncate());
    }
    if let Some(selected) = selected {
        let text = egui::RichText::new(selected)
            .font(tokens.font())
            .color(tokens.text);
        ui.add(egui::Label::new(text).truncate());
    }
    if let Some(free) = free {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_space(GAP / 2.0);
            ui.label(tokens.muted(free));
        });
    }
}

/// Hides or shows the sidebar: a pane with its left column filled while the sidebar is there.
fn sidebar_button(ui: &mut Ui, tokens: &Tokens, shown: bool) -> egui::Response {
    let tip = if shown {
        "Hide the sidebar (F9)"
    } else {
        "Show the sidebar (F9)"
    };
    let response = crate::pane::header_icon_with(ui, tokens, tip, false, |painter, at, color| {
        let frame = Rect::from_center_size(at, vec2(15.0, 12.0));
        painter.rect_stroke(
            frame,
            2.0,
            egui::Stroke::new(1.3, color),
            egui::StrokeKind::Inside,
        );
        let x = frame.left() + 5.0;
        if shown {
            painter.rect_filled(
                Rect::from_min_max(frame.min, pos2(x, frame.bottom())),
                2.0,
                color,
            );
        } else {
            painter.vline(x, frame.y_range(), egui::Stroke::new(1.3, color));
        }
    });
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, shown, "Sidebar"));
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_selection_says_what_its_size_covers() {
        let known = |files, bytes| Known { files, bytes };
        assert_eq!(selected_label(2, known(0, 0)), "2 selected");
        assert_eq!(selected_label(2, known(2, 2048)), "2 selected · 2.0 KiB");
        assert_eq!(
            selected_label(3, known(1, 2048)),
            "3 selected · 2.0 KiB in 1 file"
        );
        assert_eq!(
            selected_label(3, known(2, 2048)),
            "3 selected · 2.0 KiB in 2 files"
        );
    }
}
