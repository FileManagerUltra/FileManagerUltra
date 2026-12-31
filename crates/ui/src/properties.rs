//! The Properties window: one selection on a few pages. General says what it is, how big and
//! who may do what (`properties_general`), Storage what takes the room (`summary_view`),
//! Permissions changes the permission bits, owner and group (`properties_panel`), and a file
//! has pages for the metadata inside it. The window keeps its size on every page and never
//! follows the Files pane; applying dispatches `file.chmod` and `file.chown` for the items it
//! was opened on.

use egui::{Context, Id};
use fm_engine::Session;
use fm_engine::props_cmds::Tab;
use fm_vfs::Account;
use fm_vfs::Scheme;
use serde_json::json;

use crate::properties_general::Facts;
use crate::properties_panel::{Current, Edit, Location, Request};
use crate::summary_view::{Act, View};
use crate::tab_strip::TabItem;
use crate::theme::Tokens;

/// The room for a page, in multiples of the font size.
const PAGE_EMS: egui::Vec2 = egui::vec2(38.0, 38.0);

/// Permission bits as `rwxr-xr-x`, with setuid/setgid/sticky as `s`/`S` and `t`/`T`
/// (the same string as the Details view).
pub fn mode_string(mode: u32) -> String {
    crate::listing_details::permission_string(mode)
}

fn edit_id() -> Id {
    Id::NULL.with("fm-properties-edit")
}

fn window_id() -> Id {
    Id::NULL.with("fm-properties")
}

/// Where the item lives, for what the Permissions page offers.
fn location(uri: &fm_vfs::VfsUri) -> Location {
    match uri.scheme() {
        Scheme::File if cfg!(windows) => Location::Windows,
        Scheme::File => Location::Unix,
        Scheme::Sftp => Location::Sftp,
        _ => Location::ReadOnly,
    }
}

/// The page's size: the same for every page, smaller only on a small screen. `chrome` is what
/// the window needs around it.
fn page_size(screen: egui::Vec2, tokens: &Tokens) -> egui::Vec2 {
    let chrome = egui::vec2(
        tokens.padding * 6.0 + 16.0,
        tokens.font_size * 7.0 + tokens.padding * 12.0 + 60.0,
    );
    (PAGE_EMS * tokens.font_size)
        .min(screen - chrome)
        .max(egui::vec2(200.0, 80.0))
}

/// Render the window while `s.properties` is open. Call once per frame.
pub fn show(ctx: &Context, s: &mut Session, tokens: &Tokens) {
    let Some(props) = s.properties.as_ref() else {
        ctx.data_mut(|d| d.remove_temp::<Edit>(edit_id()));
        return;
    };
    let facts = Facts::of(s, &props.inspection);
    let entry = facts.entry.as_ref();
    let info = &facts.info;
    let tabs = props.tabs(entry);
    let tab = props.tab(entry);
    let recursive = props.recursive;
    let summary = (tab == Tab::Storage)
        .then(|| props.inspection.summary())
        .flatten();
    let key = facts
        .items
        .iter()
        .map(|u| u.to_string())
        .collect::<Vec<_>>()
        .join("\n");
    let current = entry.and_then(|e| e.permissions).map(|m| m & 0o7777);
    let mut edit = ctx
        .data_mut(|d| d.get_temp::<Edit>(edit_id()))
        .filter(|e| e.key == key)
        .unwrap_or_else(|| Edit {
            key: key.clone(),
            mode: current,
            base_mode: current,
            ..Edit::default()
        });
    // An untouched edit follows the item: a mode read later (the stat arrives after the
    // first frame) or a change that was saved shows up.
    if edit.mode == edit.base_mode && edit.base_mode != current {
        edit.mode = current;
        edit.base_mode = current;
    }
    // The owner and group as the backend reports them, else from the listing entry.
    let from_entry = |name: &Option<std::sync::Arc<str>>, id: Option<u32>| {
        (name.is_some() || id.is_some()).then(|| Account {
            name: name.as_deref().map(str::to_string),
            id,
            sid: None,
        })
    };
    let owner = info
        .access
        .as_ref()
        .and_then(|a| a.owner.clone())
        .or_else(|| entry.and_then(|e| from_entry(&e.meta.owner, e.meta.uid)));
    let group = info
        .access
        .as_ref()
        .and_then(|a| a.group.clone())
        .or_else(|| entry.and_then(|e| from_entry(&e.meta.group, e.meta.gid)));
    let now = Current {
        mode: current,
        owner: owner.as_ref(),
        group: group.as_ref(),
        folder: facts.is_folder(),
        location: match facts.items.as_slice() {
            [one] => location(one),
            _ => Location::ReadOnly,
        },
        access: info.access.as_ref(),
        principals: info.principals.as_deref(),
    };
    let pending = edit.changed(&now);
    let items: Vec<TabItem<'_, Tab>> = tabs
        .iter()
        .map(|tab| TabItem {
            note: (*tab == Tab::Permissions && pending).then_some("Changes not applied yet"),
            ..TabItem::new(*tab, tab.label())
        })
        .collect();

    let mut open = true;
    let mut close = false;
    let mut apply = None;
    let mut picked = None;
    let mut act = None;
    let page = page_size(ctx.content_rect().size(), tokens);
    let window =
        crate::dialog_style::window(ctx, tokens, window_id(), "Properties", &mut open).auto_sized();
    window.show(ctx, |ui| {
        crate::dialog_style::apply(ui, tokens);
        ui.set_width(page.x);
        picked = crate::tab_strip::show(ui, tokens, tab, &items);
        ui.separator();
        // Every page gets the same room and scrolls inside it, so Close stays where it is. A
        // child of its own, not a scope: a wide row must not stretch the window.
        let (rect, _) = ui.allocate_exact_size(page, egui::Sense::hover());
        {
            // What you may do with the item has its own place at the bottom of General, outside
            // the part that scrolls, unless the screen is too small for both.
            let below_id = Id::NULL.with(("fm-properties-access", &key));
            let below = ctx.data(|d| d.get_temp::<f32>(below_id)).unwrap_or(0.0);
            let pinned = tab == Tab::General && facts.has_access() && below <= page.y * 0.5;
            let mut rect = rect;
            if pinned {
                let mut place = rect;
                place.min.y = rect.bottom() - below;
                rect.max.y = place.top() - tokens.padding;
                // Not drawn until its height is known.
                let builder = egui::UiBuilder::new().max_rect(place);
                let builder = if below > 0.0 {
                    builder
                } else {
                    builder.invisible()
                };
                let ui = &mut ui.new_child(builder);
                ui.set_max_width((page.x - tokens.padding * 2.0 - 8.0).max(160.0));
                crate::properties_general::access(ui, tokens, &facts);
                let height = ui.min_rect().height();
                if (height - below).abs() > 0.5 {
                    ctx.data_mut(|d| d.insert_temp(below_id, height));
                    ctx.request_repaint();
                }
            }
            let ui = &mut ui.new_child(egui::UiBuilder::new().max_rect(rect));
            egui::ScrollArea::vertical()
                .id_salt(("fm-properties-page", &key, tab))
                .auto_shrink(false)
                .max_height(rect.height())
                .show(ui, |ui| {
                    // Clear of the scroll bar.
                    ui.set_max_width((page.x - tokens.padding * 2.0 - 8.0).max(160.0));
                    match tab {
                        Tab::General if pinned => {
                            crate::properties_general::about(ui, tokens, &facts, true);
                        }
                        Tab::General => crate::properties_general::show(ui, tokens, &facts, true),
                        Tab::Storage => {
                            act = crate::summary_view::show(
                                ui,
                                tokens,
                                &View {
                                    id: Id::NULL.with(("fm-properties-summary", &key)),
                                    summary: summary.as_ref(),
                                    recursive,
                                    counting: !info.counted,
                                    paused: facts.paused,
                                    failed: info.failed.as_deref(),
                                    several: facts.items.len() > 1,
                                },
                            );
                        }
                        Tab::Permissions => {
                            apply = crate::properties_panel::show(
                                ui,
                                tokens,
                                &now,
                                &mut edit,
                                info.missing.is_some(),
                            );
                        }
                        Tab::Details(kind) => {
                            if let Some(d) = info.details.iter().find(|d| d.kind == kind) {
                                crate::properties_general::details(ui, tokens, d);
                            }
                        }
                    }
                });
        }
        ui.separator();
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
            if crate::kit::cancel(ui, "Close", "Close the properties window (Esc)").clicked() {
                close = true;
            }
        });
    });
    if crate::dialog_style::escape(ctx, window_id()) {
        close = true;
    }
    if let Some(request) = apply.filter(|_| open && !close) {
        let sources: Vec<String> = facts.items.iter().map(|u| u.to_string()).collect();
        dispatch(s, &request, &sources);
        // Applied: the dialog shows the new values once they are read back.
        edit = Edit {
            key,
            ..Edit::default()
        };
    }
    ctx.data_mut(|d| d.insert_temp(edit_id(), edit));
    if let Some(tab) = picked {
        s.dispatch_or_notice("file.properties.tab", &json!({ "tab": tab.id() }));
    }
    if let Some(act) = act {
        let (id, params) = match act {
            Act::Recursive(on) => ("file.properties.recursive", json!({ "value": on })),
            Act::Refresh => ("file.properties.refresh", json!({})),
            Act::Stop => ("file.properties.stop", json!({})),
            Act::Show(uri) => ("file.reveal", json!({ "uri": uri.to_string() })),
        };
        s.dispatch_or_notice(id, &params);
    }
    if close || !open {
        s.dispatch_or_notice("file.properties.close", &serde_json::Value::Null);
    }
}

/// Dispatch what Apply asked for: the mode and the owner as separate jobs.
fn dispatch(s: &mut Session, request: &Request, sources: &[String]) {
    if let Some(mode) = request.mode {
        s.dispatch_or_notice(
            "file.chmod",
            &json!({
                "mode": format!("{mode:o}"),
                "sources": sources,
                "recursive": request.recursive,
                "elevate": request.elevate,
            }),
        );
    }
    if !request.owner.is_empty() {
        let part = |p: &Option<fm_vfs::Principal>| match p {
            Some(fm_vfs::Principal::Id(id)) => json!(id),
            Some(fm_vfs::Principal::Account(name)) => json!(name),
            None => serde_json::Value::Null,
        };
        s.dispatch_or_notice(
            "file.chown",
            &json!({
                "owner": part(&request.owner.owner),
                "group": part(&request.owner.group),
                "sources": sources,
                "recursive": request.recursive,
                "elevate": request.elevate,
            }),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modes_render_like_ls() {
        assert_eq!(mode_string(0o755), "rwxr-xr-x");
        assert_eq!(mode_string(0o640), "rw-r-----");
        assert_eq!(mode_string(0), "---------");
        assert_eq!(mode_string(0o4755), "rwsr-xr-x");
        assert_eq!(mode_string(0o2644), "rw-r-Sr--");
        assert_eq!(mode_string(0o1777), "rwxrwxrwt");
    }
}
