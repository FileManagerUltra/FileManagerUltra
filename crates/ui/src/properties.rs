//! The Properties window: what the selection is, how big it is (counted live on a background
//! walk) and, for one item, its Windows attributes and access in plain words
//! (`properties_access`) and, on a backend that supports it, its permissions. Applying
//! permissions dispatches `file.chmod`; closing dispatches `file.properties.close`.

use egui::{Context, Id, RichText};
use fm_engine::Session;
use fm_engine::item_cmds::display_path;
use fm_vfs::EntryKind;
use serde_json::json;

use crate::listing::{format_mtime, human_size};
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

/// Permission bits as `rwxr-xr-x`, with setuid/setgid/sticky as `s`/`S` and `t`/`T`
/// (the same string as the Details view).
pub fn mode_string(mode: u32) -> String {
    crate::listing_details::permission_string(mode)
}

fn edit_id() -> Id {
    Id::NULL.with("fm-properties-mode")
}

/// Render the window while `s.properties` is open. Call once per frame.
pub fn show(ctx: &Context, s: &mut Session, tokens: &Tokens) {
    let Some(props) = s.properties.as_ref() else {
        ctx.data_mut(|d| d.remove_temp::<(String, u32)>(edit_id()));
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
    let mut edited = ctx
        .data_mut(|d| d.get_temp::<(String, u32)>(edit_id()))
        .filter(|(k, _)| *k == key)
        .map(|(_, m)| m)
        .or(current);
    if !info.done {
        ctx.request_repaint_after(std::time::Duration::from_millis(100));
    }
    let mut open = true;
    let mut close = false;
    let mut apply = None;
    crate::dialog_style::window(ctx, tokens, "Properties", &mut open)
        .id(Id::NULL.with("fm-properties"))
        .show(ctx, |ui| {
            crate::dialog_style::apply(ui, tokens);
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
            if let Some(mode) = edited.as_mut() {
                ui.add_space(tokens.padding);
                // Folded by default: the summary line says it all for most people. The
                // arrow already shows what belongs to it, so no indent line.
                ui.visuals_mut().indent_has_left_vline = false;
                let changed = Some(*mode) != current;
                let fold = egui::collapsing_header::CollapsingState::load_with_default_open(
                    ui.ctx(),
                    ui.make_persistent_id("fm-properties-perms-fold"),
                    false,
                );
                let clicked = std::cell::Cell::new(false);
                let mut header = fold.show_header(ui, |ui| {
                    // The words toggle the fold too, not only the arrow.
                    let words = ui.add(
                        egui::Label::new(RichText::new("Permissions").color(tokens.text))
                            .sense(egui::Sense::click()),
                    );
                    let value = ui.add(
                        egui::Label::new(
                            RichText::new(format!("{}  ({:04o})", mode_string(*mode), *mode))
                                .strong()
                                .color(tokens.text),
                        )
                        .sense(egui::Sense::click()),
                    );
                    if words.clicked() || value.clicked() {
                        clicked.set(true);
                    }
                    // The slot is always there, so the dot never resizes the window.
                    changed_dot(ui, tokens, changed);
                });
                if clicked.get() {
                    header.toggle();
                }
                header.body(|ui| {
                    permissions(ui, tokens, mode);
                    ui.horizontal(|ui| {
                        let changed = Some(*mode) != current;
                        if crate::kit::primary(
                            ui,
                            changed,
                            crate::kit::Glyph::Check,
                            "Apply",
                            "Change the permissions",
                        )
                        .clicked()
                        {
                            apply = Some(*mode);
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
                            *mode = current.unwrap_or(*mode);
                        }
                    });
                    // Shown only while something is changed; its space stays so the window
                    // does not jump when it appears.
                    let changed = Some(*mode) != current;
                    ui.horizontal(|ui| {
                        if !changed {
                            ui.set_invisible();
                        }
                        changed_dot(ui, tokens, true);
                        crate::dialog_style::hint(ui, tokens, "Changed, not applied yet");
                    });
                });
            } else if items.len() == 1 && info.access.is_none() {
                crate::dialog_style::hint(ui, tokens, "Permissions are not available here.");
            }
            ui.separator();
            ui.horizontal(|ui| {
                if crate::kit::cancel(ui, "Close", "Close the properties window (Esc)").clicked() {
                    close = true;
                }
            });
        });
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        close = true;
    }
    ctx.data_mut(|d| match edited {
        Some(m) => {
            d.insert_temp(edit_id(), (key.clone(), m));
        }
        None => {
            d.remove_temp::<(String, u32)>(edit_id());
        }
    });
    if let Some(mode) = apply.filter(|_| open && !close) {
        let sources: Vec<String> = items.iter().map(|u| u.to_string()).collect();
        s.dispatch_or_notice(
            "file.chmod",
            &json!({"mode": format!("{mode:o}"), "sources": sources}),
        );
    }
    if close || !open {
        s.dispatch_or_notice("file.properties.close", &serde_json::Value::Null);
    }
}

/// The "changed, not applied" dot (the app's unsaved-changes dot); its space is taken
/// even when hidden so nothing shifts when it appears.
fn changed_dot(ui: &mut egui::Ui, tokens: &Tokens, shown: bool) {
    let side = 10.0 * tokens.zoom;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(side, side), egui::Sense::hover());
    if shown {
        ui.painter()
            .circle_filled(rect.center(), side * 0.32, tokens.warning);
        response.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::accesskit::Role::Label,
                true,
                "Changed, not applied yet",
            )
        });
        response.on_hover_text("Changed, not applied yet");
    }
}

/// The rwx checkbox grid and the special bits, editing `mode`.
fn permissions(ui: &mut egui::Ui, tokens: &Tokens, mode: &mut u32) {
    egui::Grid::new("fm-properties-perms")
        .num_columns(4)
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
