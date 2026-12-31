//! The Content pane's inspector: the row that switches a file or selection between Preview
//! and Information, and the Information itself. A folder has no such row: its summary is
//! what the pane shows.

use std::sync::Arc;

use egui::{RichText, Ui};
use fm_content::Content;
use fm_engine::Session;
use fm_engine::content_cmds::{Body, ContentSlot};
use fm_engine::inspection::Summary;
use fm_layout::{PaneId, PaneKind};
use fm_vfs::VfsUri;
use serde_json::{Value, json};

use crate::kit::Glyph;
use crate::listing::human_size;
use crate::properties_general::{self, Facts};
use crate::summary_view::{self, Act, View};
use crate::tab_strip::{self, TabItem};
use crate::theme::Tokens;

type Action = (&'static str, Value);

/// `PNG · 2.4 MiB · 1920 × 1080`: what is known of the shown file, or how many are selected.
fn compact(s: &Session, pane: PaneId, slot: &ContentSlot) -> String {
    if slot.subjects().len() > 1 {
        let count = s
            .content_inspection(pane)
            .map_or(slot.subjects().len(), |i| i.items.len());
        return format!("{} items", summary_view::group_digits(count as u64));
    }
    let Some(entry) = slot.single_subject() else {
        return String::new();
    };
    let mut parts = vec![if entry.is_symlink() {
        "Symbolic link".to_string()
    } else {
        s.type_name(entry).into_owned()
    }];
    parts.extend(entry.size.map(human_size));
    if let Body::Static(content) = slot.body()
        && let Some((w, h)) = dimensions(content)
    {
        parts.push(format!("{w} × {h}"));
    }
    parts.join(" · ")
}

fn dimensions(content: &Content) -> Option<(u32, u32)> {
    match content {
        Content::Image(image) => Some(image.original),
        Content::Svg(svg) => svg.image.as_ref().ok().map(|image| image.original),
        Content::Meta(meta) => meta.video.as_ref().map(|v| (v.width, v.height)),
        _ => None,
    }
}

/// The folder of the shown file below the folder of the Files pane it comes from
/// (`2024/Holiday`), when the file is nested in it.
fn nested_in(s: &Session, slot: &ContentSlot) -> Option<String> {
    let entry = slot.single_subject()?;
    let files = s.layout.state(slot.target()?)?;
    if files.kind != PaneKind::Files {
        return None;
    }
    below(&files.location, &entry.uri)
}

fn below(folder: &VfsUri, item: &VfsUri) -> Option<String> {
    let parent = item.parent()?;
    if !folder.is_ancestor_of(&parent) {
        return None;
    }
    let mut names = Vec::new();
    let mut at = parent;
    while at != *folder {
        names.push(at.file_name()?.to_string());
        at = at.parent()?;
    }
    names.reverse();
    Some(names.join("/"))
}

/// The row under the pane's header. Nothing for a folder, an editor or a comparison.
pub(crate) fn row(
    ui: &mut Ui,
    s: &Session,
    pane: PaneId,
    tokens: &Tokens,
    actions: &mut Vec<Action>,
) {
    if !s.content_has_views(pane) {
        return;
    }
    let Some(slot) = s.content_slot(pane) else {
        return;
    };
    let information = slot.pane().information;
    ui.horizontal_wrapped(|ui| {
        let tabs = [
            TabItem::new(false, "Preview"),
            TabItem::new(true, "Information"),
        ];
        if let Some(on) = tab_strip::show(ui, tokens, information, &tabs) {
            let view = if on { "information" } else { "preview" };
            actions.push(("content.view", json!({ "view": view, "pane": pane })));
        }
        crate::dialog_style::hint(ui, tokens, compact(s, pane, slot));
        if let Some(folder) = nested_in(s, slot)
            && let Some(entry) = slot.single_subject()
        {
            ui.add(
                egui::Label::new(RichText::new(format!("in {folder}")).color(tokens.text_muted))
                    .truncate(),
            )
            .on_hover_text(fm_engine::item_cmds::display_path(&entry.uri));
            let show = tab_strip::quiet_icon(ui, tokens, Glyph::Target, "Show in Files");
            if show.clicked() {
                actions.push(("file.reveal", json!({ "uri": entry.uri.to_string() })));
            }
        }
    });
}

/// Whether the pane shows Information instead of its preview.
pub(crate) fn shows_information(s: &Session, pane: PaneId) -> bool {
    s.content_has_views(pane)
        && s.content_slot(pane)
            .is_some_and(|slot| slot.pane().information)
}

/// What is known about the shown file or selection.
pub(crate) fn information(
    ui: &mut Ui,
    s: &Session,
    pane: PaneId,
    tokens: &Tokens,
    actions: &mut Vec<Action>,
) {
    let Some(inspection) = s.content_inspection(pane) else {
        ui.centered_and_justified(|ui| ui.add(crate::spinner::Spinner::new()));
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(50));
        return;
    };
    let facts = Facts::of(s, inspection);
    page(ui, tokens, |ui| {
        properties_general::show(ui, tokens, &facts, facts.items.len() == 1);
        for details in facts.info.details.iter() {
            ui.add_space(tokens.padding);
            crate::dialog_style::section_heading(
                ui,
                tokens,
                fm_engine::props_cmds::Tab::Details(details.kind).label(),
            );
            properties_general::details(ui, tokens, details);
        }
        if facts.items.len() > 1 {
            ui.add_space(tokens.padding);
            let summary = inspection.summary();
            let act = summary_view::show(
                ui,
                tokens,
                &View {
                    id: egui::Id::NULL.with(("fm-inspector", pane)),
                    summary: summary.as_ref(),
                    recursive: inspection.recursive,
                    counting: !facts.info.counted,
                    paused: facts.paused,
                    failed: facts.info.failed.as_deref(),
                    several: true,
                },
            );
            actions.extend(act.map(|act| action(pane, act)));
        }
    });
    if facts.items.len() > fm_engine::content_multi::MAX_SOURCES {
        // A long selection is only looked at now and then: see a change without other input.
        ui.ctx()
            .request_repaint_after(fm_engine::inspect_cmds::COMPARE_EVERY);
    }
    if !facts.info.done {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(200));
    }
}

/// The summary of the folder a pane shows.
pub(crate) fn folder(
    ui: &mut Ui,
    s: &Session,
    pane: PaneId,
    tokens: &Tokens,
    folder: &VfsUri,
    content: &Arc<Content>,
    actions: &mut Vec<Action>,
) {
    // The totals are read from the document as it is; only the entry list stays behind.
    let key = egui::Id::NULL.with(("fm-inspector-folder", pane));
    type Kept = Option<(Arc<Content>, Summary)>;
    let kept: Kept = ui.data(|d| d.get_temp::<Kept>(key)).flatten();
    let summary = match kept {
        Some((of, summary)) if Arc::ptr_eq(&of, content) => Some(summary),
        _ => match &**content {
            Content::Dir(doc) => {
                let summary = Summary::of_folder(folder.clone(), Arc::new(doc.without_items()));
                ui.data_mut(|d| {
                    d.insert_temp::<Kept>(key, Some((content.clone(), summary.clone())));
                });
                Some(summary)
            }
            _ => None,
        },
    };
    let failed = match &**content {
        Content::Error(why) => Some(why.as_str()),
        _ => None,
    };
    let counting = summary.as_ref().is_some_and(|s| s.doc.scanning);
    page(ui, tokens, |ui| {
        crate::dialog_style::section_heading(ui, tokens, "Folder summary");
        let act = summary_view::show(
            ui,
            tokens,
            &View {
                id: egui::Id::NULL.with(("fm-inspector", pane, folder)),
                summary: summary.as_ref(),
                recursive: s.prefs.recursive_content,
                counting,
                paused: counting && s.scans_paused(folder),
                failed,
                several: false,
            },
        );
        actions.extend(act.map(|act| action(pane, act)));
    });
}

fn action(pane: PaneId, act: Act) -> Action {
    match act {
        Act::Recursive(on) => ("prefs.content.recursive", json!({ "value": on })),
        Act::Refresh => ("content.rescan", json!({ "pane": pane })),
        Act::Stop => ("content.scan.stop", json!({ "pane": pane })),
        Act::Show(uri) => ("file.reveal", json!({ "uri": uri.to_string() })),
    }
}

/// The dialog's look with a margin, at the pane's own text size.
fn page(ui: &mut Ui, tokens: &Tokens, body: impl FnOnce(&mut Ui)) {
    ui.scope(|ui| {
        crate::dialog_style::apply(ui, tokens);
        ui.spacing_mut().interact_size.y = tokens.font_size + 12.0;
        ui.spacing_mut().item_spacing.y = tokens.padding.max(6.0);
        egui::Frame::NONE
            .inner_margin(tokens.padding)
            .show(ui, body);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_file_deeper_than_the_listed_folder_names_its_folder() {
        let uri = |p: &str| VfsUri::parse(p).expect("uri");
        assert_eq!(below(&uri("/p"), &uri("/p/a.png")), None);
        assert_eq!(
            below(&uri("/p"), &uri("/p/2024/Holiday/a.png")).as_deref(),
            Some("2024/Holiday")
        );
        assert_eq!(below(&uri("/p"), &uri("/q/b/a.png")), None);
        assert_eq!(below(&uri("/"), &uri("/q/a.png")).as_deref(), Some("q"));
    }
}
