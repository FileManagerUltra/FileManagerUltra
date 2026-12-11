//! The Properties window: what the selection is, how big it is (counted live on a background
//! walk) and, for one item, its Windows attributes and access in plain words
//! (`properties_access`). The Permissions line opens a side panel (`properties_panel`)
//! with the permission bits, owner and group; applying dispatches `file.chmod` and
//! `file.chown`, closing dispatches `file.properties.close`.

use egui::{Context, Id, RichText};
use fm_engine::Session;
use fm_engine::item_cmds::display_path;
use fm_vfs::{Account, EntryKind, Scheme};
use serde_json::json;

use crate::properties_panel::{Current, Edit, Location, Request};

use crate::listing::{format_mtime, human_size};
use crate::theme::Tokens;

/// Permission bits as `rwxr-xr-x`, with setuid/setgid/sticky as `s`/`S` and `t`/`T`
/// (the same string as the Details view).
pub fn mode_string(mode: u32) -> String {
    crate::listing_details::permission_string(mode)
}

fn edit_id() -> Id {
    Id::NULL.with("fm-properties-edit")
}

fn panel_id() -> Id {
    Id::NULL.with("fm-properties-panel")
}

fn window_id() -> Id {
    Id::NULL.with("fm-properties")
}

/// Frames the window keeps its left edge after the panel opens or closes, so it grows and
/// shrinks to the right instead of around its centre.
const PIN_FRAMES: u8 = 6;

/// Where the item lives, for what the side panel offers.
fn location(uri: &fm_vfs::VfsUri) -> Location {
    match uri.scheme() {
        Scheme::File if cfg!(windows) => Location::Windows,
        Scheme::File => Location::Unix,
        Scheme::Sftp => Location::Sftp,
        _ => Location::ReadOnly,
    }
}

/// Render the window while `s.properties` is open. Call once per frame.
pub fn show(ctx: &Context, s: &mut Session, tokens: &Tokens) {
    let Some(props) = s.properties.as_ref() else {
        ctx.data_mut(|d| {
            d.remove_temp::<Edit>(edit_id());
            d.remove_temp::<bool>(panel_id());
        });
        return;
    };
    let items = props.items.clone();
    let volume = props.volume.clone();
    let info = props.info();
    // The drive a single item is on, for the free-space line (cached; no I/O here).
    let on_volume = match items.as_slice() {
        [one] if volume.is_none() => s.volumes.volume_for(one).map(|v| v.name),
        _ => None,
    };
    let entry = s.properties_entry();
    let key = items
        .iter()
        .map(|u| u.to_string())
        .collect::<Vec<_>>()
        .join("\n");
    let current = entry
        .as_ref()
        .and_then(|e| e.permissions)
        .map(|m| m & 0o7777);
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
        .or_else(|| {
            entry
                .as_ref()
                .and_then(|e| from_entry(&e.meta.owner, e.meta.uid))
        });
    let group = info
        .access
        .as_ref()
        .and_then(|a| a.group.clone())
        .or_else(|| {
            entry
                .as_ref()
                .and_then(|e| from_entry(&e.meta.group, e.meta.gid))
        });
    let single = match items.as_slice() {
        [one] => Some(one.clone()),
        _ => None,
    };
    let now = Current {
        mode: current,
        owner: owner.as_ref(),
        group: group.as_ref(),
        folder: entry.as_ref().is_some_and(|e| e.kind == EntryKind::Dir),
        location: single.as_ref().map_or(Location::ReadOnly, location),
        access: info.access.as_ref(),
        principals: info.principals.as_deref(),
    };
    // The panel needs one item and something to show.
    let rules = info
        .access
        .as_ref()
        .is_some_and(crate::properties_access::has_rules);
    let can_panel =
        single.is_some() && (current.is_some() || owner.is_some() || group.is_some() || rules);
    let mut panel = can_panel
        && ctx
            .data_mut(|d| d.get_temp::<bool>(panel_id()))
            .unwrap_or(false);
    let toggled = std::cell::Cell::new(false);
    let pin = ctx.data_mut(|d| d.get_temp::<(f32, u8)>(panel_id().with("pin")));
    let pinned_at = pin.and_then(|(left, _)| {
        let state = egui::AreaState::load(ctx, window_id())?;
        let size = state.size?;
        ((state.rect().left() - left).abs() > 0.5)
            .then(|| egui::pos2(left + size.x / 2.0, state.rect().center().y))
    });
    let mut open = true;
    let mut close = false;
    let mut apply = None;
    // Sized to its content every frame, so hiding the panel shrinks it back.
    let window = crate::dialog_style::window(ctx, tokens, "Properties", &mut open)
        .id(window_id())
        .auto_sized();
    // Written into the stored state: a title-bar-dragged window ignores `current_pos`.
    if let Some(pos) = pinned_at
        && let Some(mut state) = egui::AreaState::load(ctx, window_id())
    {
        state.pivot_pos = Some(pos);
        let layer = egui::LayerId::new(egui::Order::Middle, window_id());
        ctx.memory_mut(|m| m.areas_mut().set_state(layer, state));
    }
    // The main column has a fixed width (scaled with the text), open panel or not: measured
    // widths would follow the window, which only grows (dividers fill what they are given).
    let main_width = tokens.font_size * 26.0;
    let mut hide_panel = false;
    // Where the Permissions row ends: the panel card ends there too, for balance.
    let row_bottom = std::cell::Cell::new(None::<f32>);
    let shown = window.show(ctx, |ui| {
        crate::dialog_style::apply(ui, tokens);
        let mut main = |ui: &mut egui::Ui| {
            egui::Grid::new("fm-properties-grid")
                .num_columns(2)
                .spacing([tokens.padding * 3.0, tokens.padding])
                .show(ui, |ui| {
                    let row = |ui: &mut egui::Ui, label: &str, value: String| {
                        crate::dialog_style::hint(ui, tokens, label);
                        ui.add(egui::Label::new(RichText::new(value).color(tokens.text)).wrap());
                        ui.end_row();
                    };
                    match items.as_slice() {
                        [one] => {
                            row(ui, "Name", one.file_name().unwrap_or("/").to_string());
                            let parent = one.parent().map(|p| display_path(&p)).unwrap_or_default();
                            row(ui, "Location", parent);
                            if let Some(e) = &entry {
                                let kind = match e.kind {
                                    EntryKind::Dir => "Folder",
                                    EntryKind::File => "File",
                                    EntryKind::Symlink { .. } => "Symbolic link",
                                    _ => "Other",
                                };
                                row(ui, "Kind", kind.to_string());
                                if let Some(m) = e.modified {
                                    row(ui, "Modified", format_mtime(m));
                                }
                            }
                        }
                        many => {
                            row(ui, "Items", format!("{} selected", many.len()));
                            if let Some(parent) = many.first().and_then(|u| u.parent()) {
                                row(ui, "Location", display_path(&parent));
                            }
                        }
                    }
                    let more = if info.done { "" } else { "…" };
                    let mut size = format!("{}{more}", human_size(info.bytes));
                    if info.bytes >= 1024 {
                        size.push_str(&format!(" ({} bytes)", group_digits(info.bytes)));
                    }
                    if let Some(v) = &volume {
                        // A drive: its own size is the used space; nothing was counted.
                        row(ui, "Drive", fm_engine::devices::display_label(&v.name));
                        if !v.filesystem.is_empty() {
                            row(
                                ui,
                                "Filesystem",
                                fm_engine::devices::display_label(&v.filesystem),
                            );
                        }
                        if let Some(total) = v.total {
                            row(ui, "Capacity", human_size(total));
                        }
                        row(ui, "Used", size);
                        if let Some(free) = v.free {
                            row(ui, "Free", human_size(free));
                        }
                    } else {
                        row(ui, "Size", size);
                        if let Some(space) = info.space {
                            let mut free = format!(
                                "{} free of {}",
                                human_size(space.available),
                                human_size(space.total)
                            );
                            if let Some(name) = &on_volume {
                                free.push_str(&format!(
                                    " on {}",
                                    fm_engine::devices::display_label(name)
                                ));
                            }
                            row(ui, "Free space", free);
                        }
                    }
                    let is_single_file = info.dirs == 0 && info.files == 1;
                    if volume.is_none() && !is_single_file {
                        row(
                            ui,
                            "Contains",
                            format!(
                                "{}, {}{more}",
                                counted(info.files, "file", "files"),
                                counted(info.dirs, "folder", "folders")
                            ),
                        );
                    }
                    if info.unreadable > 0 {
                        crate::dialog_style::hint(ui, tokens, "Unreadable");
                        ui.label(
                            RichText::new(format!("{} folders could not be read", info.unreadable))
                                .color(tokens.warning),
                        );
                        ui.end_row();
                    }
                });
            if let Some((free, total)) = volume
                .as_ref()
                .and_then(|v| v.free.zip(v.total))
                .filter(|(_, total)| *total > 0)
            {
                let used = total.saturating_sub(free);
                ui.add(
                    crate::progress_meter::ProgressMeter::of(used, total)
                        .text(format!("{} used", human_size(used))),
                );
            }
            if let Some(note) = &info.note {
                ui.label(RichText::new(note).color(tokens.warning));
            }
            if info.truncated {
                ui.label(RichText::new("Stopped counting: too many items").color(tokens.warning));
            }
            let folder = entry.as_ref().is_some_and(|e| e.kind == EntryKind::Dir);
            let bits = entry.as_ref().and_then(|e| e.meta.attributes);
            if items.len() == 1 && (bits.is_some() || info.access.is_some()) {
                crate::dialog_style::body(ui, |ui| {
                    if let Some(bits) = bits {
                        crate::properties_access::attributes(ui, tokens, bits, folder);
                    }
                    if let Some(access) = &info.access {
                        let name = items.first().and_then(|u| u.file_name()).unwrap_or("/");
                        crate::properties_access::access(ui, tokens, access, name, folder, bits);
                    }
                });
            }
            if can_panel {
                ui.add_space(tokens.padding);
                let (clicked, bottom) = permissions_row(ui, tokens, &now, panel);
                if clicked {
                    toggled.set(true);
                }
                row_bottom.set(Some(bottom));
            } else if items.len() == 1 && info.access.is_none() {
                crate::dialog_style::hint(ui, tokens, "Permissions are not available here.");
            }
            ui.separator();
            ui.horizontal(|ui| {
                if crate::kit::cancel(ui, "Close", "Close the properties window (Esc)").clicked() {
                    close = true;
                }
            });
        };
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(main_width);
                main(ui);
            });
            if panel {
                ui.add_space(tokens.padding * 2.0);
                ui.vertical(|ui| {
                    let out = crate::properties_panel::show(
                        ui,
                        tokens,
                        &now,
                        &mut edit,
                        row_bottom.get(),
                    );
                    apply = out.apply;
                    hide_panel = out.hide;
                });
            }
        });
    });
    if hide_panel {
        toggled.set(true);
    }
    if toggled.get() {
        panel = !panel;
        // Keep the left edge where it is while the window grows or shrinks.
        if let Some(rect) = shown.as_ref().map(|r| r.response.rect) {
            ctx.data_mut(|d| d.insert_temp(panel_id().with("pin"), (rect.left(), PIN_FRAMES)));
        }
    } else if let Some((left, frames)) = pin {
        ctx.data_mut(|d| match frames.checked_sub(1).filter(|f| *f > 0) {
            Some(f) => {
                d.insert_temp(panel_id().with("pin"), (left, f));
            }
            None => {
                d.remove_temp::<(f32, u8)>(panel_id().with("pin"));
            }
        });
    }
    if toggled.get() || pin.is_some() {
        ctx.request_repaint();
    }
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        close = true;
    }
    if let Some(request) = apply.filter(|_| open && !close) {
        let sources: Vec<String> = items.iter().map(|u| u.to_string()).collect();
        dispatch(s, &request, &sources);
        // Applied: the dialog shows the new values once they are read back.
        edit = Edit {
            key,
            ..Edit::default()
        };
    }
    ctx.data_mut(|d| {
        d.insert_temp(edit_id(), edit);
        d.insert_temp(panel_id(), panel);
    });
    if close || !open {
        s.dispatch_or_notice("file.properties.close", &serde_json::Value::Null);
    }
}

/// The Permissions row in the main column: the item's saved mode (or owner) and a chevron. The whole row is one button that opens
/// or closes the side panel. Returns whether it was clicked, and where the row ends.
fn permissions_row(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    now: &Current<'_>,
    open: bool,
) -> (bool, f32) {
    // Unix-like items: the mode (monospace, like the Details view); Windows: the owner.
    let (label, summary, mono) = match now.mode {
        Some(mode) => (
            "Permissions",
            format!("{}  ({mode:04o})", mode_string(mode)),
            true,
        ),
        None => (
            "Owner",
            now.owner
                .map(Account::shown)
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "unknown".into()),
            false,
        ),
    };
    let tip = if open {
        "Hide the permissions, owner and group"
    } else {
        "Show and change the permissions, owner and group"
    };
    let pad = tokens.padding;
    let height = ui.spacing().interact_size.y + pad * 2.0;
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), height),
        egui::Sense::click(),
    );
    let fill = if open {
        tokens.selection_bg
    } else if response.hovered() {
        tokens.hover_bg
    } else {
        tokens.bg
    };
    let painter = ui.painter();
    let radius = tokens.corner_radius;
    painter.rect(
        rect,
        radius,
        fill,
        egui::Stroke::new(tokens.border_width, tokens.border),
        egui::StrokeKind::Inside,
    );
    let text = if open {
        tokens.selection_text
    } else {
        tokens.text
    };
    let muted = if open {
        tokens.selection_text
    } else {
        tokens.text_muted
    };
    let font = egui::FontId::proportional(tokens.font_size);
    let left = rect.left() + pad * 2.0;
    let words = painter.text(
        egui::pos2(left, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        font,
        muted,
    );
    painter.text(
        egui::pos2(words.right() + pad * 2.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        &summary,
        if mono {
            egui::FontId::monospace(tokens.font_size)
        } else {
            egui::FontId::proportional(tokens.font_size)
        },
        text,
    );
    // A chevron at the end: › to open, ‹ to close.
    let c = egui::pos2(rect.right() - pad * 3.0, rect.center().y);
    let h = 4.0 * tokens.zoom;
    let dir = if open { -1.0 } else { 1.0 };
    let stroke = egui::Stroke::new(
        1.6 * tokens.zoom,
        if response.hovered() { text } else { muted },
    );
    painter.line_segment(
        [
            c + egui::vec2(-dir * h / 2.0, -h),
            c + egui::vec2(dir * h / 2.0, 0.0),
        ],
        stroke,
    );
    painter.line_segment(
        [
            c + egui::vec2(dir * h / 2.0, 0.0),
            c + egui::vec2(-dir * h / 2.0, h),
        ],
        stroke,
    );
    let name = format!("{label} {summary}");
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::accesskit::Role::Button, true, open, &name)
    });
    let response = response.on_hover_text(tip);
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    (response.clicked(), rect.bottom())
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

/// `1 file`, `2,048 files`.
fn counted(n: u64, one: &str, many: &str) -> String {
    format!("{} {}", group_digits(n), if n == 1 { one } else { many })
}

/// `1234567` → `1,234,567`.
fn group_digits(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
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

    #[test]
    fn counts_use_the_singular_for_one() {
        assert_eq!(counted(1, "folder", "folders"), "1 folder");
        assert_eq!(counted(0, "file", "files"), "0 files");
        assert_eq!(counted(2048, "file", "files"), "2,048 files");
    }

    #[test]
    fn digits_are_grouped_in_thousands() {
        assert_eq!(group_digits(0), "0");
        assert_eq!(group_digits(999), "999");
        assert_eq!(group_digits(1000), "1,000");
        assert_eq!(group_digits(1234567), "1,234,567");
    }
}
