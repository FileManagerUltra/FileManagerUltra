//! The Console: a bottom panel listing what the app did (see `fm_engine::console`), and the
//! small status-bar button that shows it. Read-only over the session; every action
//! dispatches a command id.
//!
//! Rows are fixed-height and virtualized: an entry is one row, an expanded entry adds one
//! row per detail line. The flattened row list is rebuilt only when the log, the filter or
//! the expanded set changes, never per frame.

use std::collections::HashSet;
use std::sync::Arc;

use egui::{Id, RichText, Ui};
use fm_engine::Session;
use fm_engine::console::{Entry, Filter, Level, Source};
use serde_json::json;

use crate::kit::{self, Glyph};
use crate::theme::Tokens;

/// The detail row of an entry; `HEAD` marks the entry's own row.
const HEAD: u32 = u32::MAX;

#[derive(Clone)]
struct View {
    /// What the rows were built from.
    key: (u64, usize, Filter, u64),
    rows: Arc<Vec<(u64, u32)>>,
}

fn expanded_id() -> Id {
    Id::NULL.with("fm-console-expanded")
}

fn view_id() -> Id {
    Id::NULL.with("fm-console-view")
}

fn save_id() -> Id {
    Id::NULL.with("fm-console-save-path")
}

fn level_color(level: Level, tokens: &Tokens) -> egui::Color32 {
    match level {
        Level::Debug | Level::Info => tokens.text_muted,
        Level::Warn => tokens.warning,
        Level::Error => tokens.error,
    }
}

/// The always-present, unobtrusive button at the right of the status bar: a small terminal
/// window with a `>_` prompt.
pub fn status_button(ui: &mut Ui, s: &mut Session, tokens: &Tokens) {
    let open = s.console.open;
    let side = tokens.font_size + 6.0;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(side, side), egui::Sense::click());
    let color = if open || response.hovered() {
        tokens.accent_text
    } else {
        tokens.text_muted
    };
    let stroke = egui::Stroke::new(1.3, color);
    let painter = ui.painter();
    let frame = rect.shrink2(egui::vec2(3.0, 4.5));
    painter.rect_stroke(frame, 2.0, stroke, egui::StrokeKind::Inside);
    let (w, h) = (frame.width(), frame.height());
    let tip = frame.left_center() + egui::vec2(w * 0.42, 0.0);
    let top = tip + egui::vec2(-w * 0.18, -h * 0.2);
    let bottom = tip + egui::vec2(-w * 0.18, h * 0.2);
    painter.line_segment([top, tip], stroke);
    painter.line_segment([tip, bottom], stroke);
    let y = frame.center().y + h * 0.2;
    painter.line_segment(
        [
            egui::pos2(frame.left() + w * 0.5, y),
            egui::pos2(frame.left() + w * 0.78, y),
        ],
        stroke,
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Console"));
    if response
        .on_hover_text("Console: what the app did, for the curious (Ctrl+Shift+J)")
        .clicked()
    {
        s.dispatch_or_notice("console.toggle", &serde_json::Value::Null);
    }
}

/// Height of the panel when first opened.
pub const DEFAULT_HEIGHT: f32 = 220.0;

/// The panel body. The caller places it in a bottom panel shown while `s.console.open`.
pub fn panel(ui: &mut Ui, s: &mut Session, tokens: &Tokens) {
    header(ui, s, tokens);
    save_bar(ui, s);
    ui.separator();
    body(ui, s, tokens);
}

fn header(ui: &mut Ui, s: &mut Session, tokens: &Tokens) {
    ui.horizontal(|ui| {
        ui.label(RichText::new("Console").strong().font(tokens.font()));
        let filter = s.console.filter.clone();
        let source_text = filter.source.map_or("All sources", Source::as_str);
        let mut source = filter.source;
        egui::ComboBox::from_id_salt("console-source")
            .selected_text(source_text)
            .width(110.0)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut source, None, "All sources");
                for each in Source::ALL {
                    ui.selectable_value(&mut source, Some(each), each.as_str());
                }
            })
            .response
            .widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::ComboBox, true, "Filter by source")
            });
        let level_text = match filter.min_level {
            None | Some(Level::Debug) => "All, with technical details",
            Some(Level::Info) => "Hide technical details",
            Some(Level::Warn) => "Warnings and errors",
            Some(Level::Error) => "Errors only",
        };
        let mut level = filter.min_level.filter(|l| *l != Level::Debug);
        egui::ComboBox::from_id_salt("console-level")
            .selected_text(level_text)
            .width(190.0)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut level, None, "All, with technical details");
                ui.selectable_value(&mut level, Some(Level::Info), "Hide technical details");
                ui.selectable_value(&mut level, Some(Level::Warn), "Warnings and errors");
                ui.selectable_value(&mut level, Some(Level::Error), "Errors only");
            })
            .response
            .widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::ComboBox, true, "Filter by level")
            });
        let mut text = filter.text.clone();
        let edit = ui.add(
            egui::TextEdit::singleline(&mut text)
                .hint_text("Filter text")
                .desired_width(140.0),
        );
        ui.label(tokens.muted(format!("{} entries", s.console.len())));
        edit.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Filter console text")
        });
        if source != filter.source {
            let value = source.map_or("all", Source::as_str);
            s.dispatch_or_notice("console.filter.set", &json!({ "source": value }));
        }
        if level != filter.min_level.filter(|l| *l != Level::Debug) {
            let value = level.map_or("all", Level::as_str);
            s.dispatch_or_notice("console.filter.set", &json!({ "level": value }));
        }
        if text != filter.text {
            s.dispatch_or_notice("console.filter.set", &json!({ "text": text }));
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if kit::icon_only(ui, true, Glyph::Cross, "Hide the console").clicked() {
                s.dispatch_or_notice("console.toggle", &serde_json::Value::Null);
            }
            let any = !s.console.is_empty();
            if kit::button_enabled(ui, any, Glyph::Trash, "Clear", "Remove every entry").clicked() {
                s.dispatch_or_notice("console.clear", &serde_json::Value::Null);
            }
            if kit::button_enabled(
                ui,
                any,
                Glyph::Save,
                "Save…",
                "Save the listed lines to a file",
            )
            .clicked()
            {
                let start = fm_engine::workspace::home_location()
                    .local_path()
                    .map(|p| p.join("console.log").to_string_lossy().into_owned())
                    .unwrap_or_default();
                ui.data_mut(|d| d.insert_temp(save_id(), start));
            }
            if kit::button_enabled(
                ui,
                any,
                Glyph::Copy,
                "Copy",
                "Copy the listed lines as text",
            )
            .clicked()
            {
                s.dispatch_or_notice("console.copy", &json!({"scope": "visible"}));
            }
            let can_probe = s.backends.network().is_some();
            if kit::icon_only(
                ui,
                can_probe,
                Glyph::Search,
                "Probe network: ask the local network for hosts now and log what each \
                 discovery path hears",
            )
            .clicked()
            {
                s.dispatch_or_notice("network.probe", &serde_json::Value::Null);
            }
        });
    });
}

/// Path row for Save: there is no native file dialog, so type or edit the path.
fn save_bar(ui: &mut Ui, s: &mut Session) {
    let Some(mut path) = ui.data(|d| d.get_temp::<String>(save_id())) else {
        return;
    };
    let mut close = false;
    ui.horizontal(|ui| {
        ui.label("Save to");
        let edit = ui.add(egui::TextEdit::singleline(&mut path).desired_width(360.0));
        let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let go =
            kit::primary(ui, true, Glyph::Save, "Save", "Write the file (owner-only)").clicked();
        if go || enter {
            s.dispatch_or_notice("console.save", &json!({"path": path.trim()}));
            close = true;
        }
        if kit::cancel(ui, "Cancel", "Close this bar without saving").clicked() {
            close = true;
        }
    });
    if close {
        ui.data_mut(|d| d.remove_temp::<String>(save_id()));
    } else {
        ui.data_mut(|d| d.insert_temp(save_id(), path));
    }
}

fn rows_for(ui: &Ui, s: &Session, expanded: &HashSet<u64>, version: u64) -> Arc<Vec<(u64, u32)>> {
    let key = (
        s.console.rev(),
        s.console.len(),
        s.console.filter.clone(),
        version,
    );
    if let Some(view) = ui.data(|d| d.get_temp::<View>(view_id()))
        && view.key == key
    {
        return view.rows;
    }
    let mut rows = Vec::new();
    for e in s.console.visible() {
        rows.push((e.id, HEAD));
        if expanded.contains(&e.id)
            && let Some(detail) = &e.detail
        {
            for i in 0..detail.lines().count() {
                rows.push((e.id, i as u32));
            }
        }
    }
    let rows = Arc::new(rows);
    ui.data_mut(|d| {
        d.insert_temp(
            view_id(),
            View {
                key,
                rows: rows.clone(),
            },
        )
    });
    rows
}

/// Order-independent fingerprint of the expanded set, part of the row cache key. Plain XOR
/// collides (collapsing 3 while 3 and 4 are open looks like 4 alone), so ids are mixed first.
fn expansion_version(expanded: &HashSet<u64>) -> u64 {
    expanded.iter().fold(expanded.len() as u64, |acc, id| {
        let mut x = id.wrapping_add(0x9E37_79B9_7F4A_7C15);
        x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        acc.wrapping_add(x ^ (x >> 31))
    })
}

fn body(ui: &mut Ui, s: &mut Session, tokens: &Tokens) {
    let mut expanded: HashSet<u64> = ui
        .data(|d| d.get_temp::<HashSet<u64>>(expanded_id()))
        .unwrap_or_default();
    let version = expansion_version(&expanded);
    let rows = rows_for(ui, s, &expanded, version);
    let font = egui::FontId::monospace((tokens.font_size - 1.0).max(9.0));
    let row_height = tokens.text_row(ui, &font);
    let mut toggled = None;
    let mut copy = None;
    if rows.is_empty() {
        let text = if s.console.is_empty() {
            "Nothing has happened yet. File jobs, syncs and connections are listed here."
        } else {
            "No entries match the filter."
        };
        ui.label(tokens.muted(text));
        // Fill the panel so it keeps its size and stays resizable while empty.
        ui.allocate_space(ui.available_size());
        return;
    }
    let tz = s.file_time_zone.clone();
    ui.spacing_mut().item_spacing.y = 0.0;
    let place = Id::NULL.with("console-top-row");
    let area = egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .stick_to_bottom(true);
    let output = crate::scrollkit::keep_top_row(ui, area, place, row_height).show_rows(
        ui,
        row_height,
        rows.len(),
        |ui, range| {
            for &(id, line) in rows.get(range).unwrap_or_default() {
                let Some(entry) = s.console.get(id) else {
                    continue;
                };
                let response = if line == HEAD {
                    head_row(
                        ui,
                        entry,
                        expanded.contains(&id),
                        row_height,
                        &font,
                        &tz,
                        tokens,
                    )
                } else {
                    detail_row(ui, entry, line, row_height, &font, tokens)
                };
                if line == HEAD && entry.detail.is_some() && response.clicked() {
                    toggled = Some(id);
                }
                response.context_menu(|ui| {
                    if ui.button("Copy entry").clicked() {
                        copy = Some(id);
                        ui.close();
                    }
                });
            }
        },
    );
    crate::scrollkit::remember_top_row(ui, place, row_height, &output);
    if let Some(id) = toggled
        && !expanded.remove(&id)
    {
        expanded.insert(id);
    }
    if toggled.is_some() {
        ui.data_mut(|d| d.insert_temp(expanded_id(), expanded));
    }
    if let Some(id) = copy {
        s.dispatch_or_notice("console.copy", &json!({"scope": "entry", "id": id}));
    }
}

fn head_row(
    ui: &mut Ui,
    e: &Entry,
    open: bool,
    height: f32,
    font: &egui::FontId,
    tz: &jiff::tz::TimeZone,
    tokens: &Tokens,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), height),
        egui::Sense::click(),
    );
    if response.hovered() {
        ui.painter().rect_filled(rect, 0.0, tokens.hover_bg);
    }
    let painter = ui.painter();
    let mut x = rect.left() + 4.0;
    let mid = rect.center().y;
    let put = |text: String, color: egui::Color32, x: &mut f32| {
        let galley = painter.layout_no_wrap(text, font.clone(), color);
        let w = galley.size().x;
        painter.galley(egui::pos2(*x, mid - galley.size().y / 2.0), galley, color);
        *x += w + 10.0;
    };
    let marker = match (&e.detail, open) {
        (None, _) => " ",
        (Some(_), false) => "▸",
        (Some(_), true) => "▾",
    };
    put(marker.to_string(), tokens.text_muted, &mut x);
    let at =
        e.at.to_zoned_datetime(tz.clone())
            .strftime("%H:%M:%S")
            .to_string();
    put(at, tokens.text_muted, &mut x);
    put(
        format!("{:<5}", e.level.as_str()),
        level_color(e.level, tokens),
        &mut x,
    );
    put(
        format!("{:<5}", e.source.as_str()),
        tokens.accent_text,
        &mut x,
    );
    let clip = ui.painter().with_clip_rect(rect);
    let galley = clip.layout_no_wrap(e.text.clone(), font.clone(), tokens.text);
    clip.galley(
        egui::pos2(x, mid - galley.size().y / 2.0),
        galley,
        tokens.text,
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &e.text));
    response
}

fn detail_row(
    ui: &mut Ui,
    e: &Entry,
    line: u32,
    height: f32,
    font: &egui::FontId,
    tokens: &Tokens,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), height),
        egui::Sense::click(),
    );
    let text = e
        .detail
        .as_deref()
        .and_then(|d| d.lines().nth(line as usize))
        .unwrap_or_default();
    let clip = ui.painter().with_clip_rect(rect);
    let (label, color, rest) = split_verb(text, tokens);
    let mut x = rect.left() + 40.0;
    for (part, color) in [(label, color), (rest, tokens.text_muted)] {
        if part.is_empty() {
            continue;
        }
        let galley = clip.layout_no_wrap(part.to_string(), font.clone(), color);
        let w = galley.size().x;
        clip.galley(
            egui::pos2(x, rect.center().y - galley.size().y / 2.0),
            galley,
            color,
        );
        x += w;
    }
    response
}

/// The verb an item line starts with ("copied", "replaced existing", "failed"…), coloured
/// by what it means, and the rest of the line.
fn split_verb<'a>(line: &'a str, tokens: &Tokens) -> (&'a str, egui::Color32, &'a str) {
    const VERBS: [&str; 11] = [
        "folder created",
        "replaced",
        "kept both",
        "copied",
        "created",
        "moved",
        "skipped",
        "left out",
        "trashed",
        "deleted",
        "failed",
    ];
    for verb in VERBS {
        if let Some(rest) = line.strip_prefix(verb) {
            let color = match verb {
                "copied" | "created" | "folder created" | "moved" => tokens.success,
                "replaced" | "kept both" => tokens.accent_text,
                "skipped" | "left out" | "trashed" | "deleted" => tokens.warning,
                _ => tokens.error,
            };
            return (line.get(..verb.len()).unwrap_or_default(), color, rest);
        }
    }
    ("", tokens.text_muted, line)
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable as _;

    fn session() -> Session {
        let mut s = Session::new().expect("session");
        s.console.info(
            Source::Job,
            "Copy 3 items to out: 3 done, 0 skipped, 0 failed",
        );
        s.console.push(
            Source::Sftp,
            Level::Error,
            "Could not connect to sftp://me@host: host key changed",
            Some("line one\nline two".into()),
        );
        s
    }

    #[test]
    fn the_button_toggles_and_the_panel_lists_entries() {
        let mut harness = Harness::builder()
            .with_size(egui::vec2(700.0, 320.0))
            .build_ui_state(
                |ui, s: &mut Session| {
                    let tokens = Tokens::dark();
                    status_button(ui, s, &tokens);
                    if s.console.open {
                        panel(ui, s, &tokens);
                    }
                },
                session(),
            );
        harness.run();
        assert!(!harness.state().console.open);
        harness.get_by_label("Console").click();
        harness.run();
        assert!(harness.state().console.open);
        harness.get_by_label_contains("host key changed");
        // A click opens the detail of an entry that has one.
        harness.get_by_label_contains("host key changed").click();
        harness.run();
        if let Some(button) = harness.get_all_by_label("Console").next() {
            button.click();
        }
        harness.run();
        assert!(!harness.state().console.open);
    }

    #[test]
    fn different_expanded_sets_have_different_versions() {
        let set = |ids: &[u64]| ids.iter().copied().collect::<HashSet<u64>>();
        assert_ne!(
            expansion_version(&set(&[3, 4])),
            expansion_version(&set(&[4]))
        );
        assert_ne!(
            expansion_version(&set(&[3, 4])),
            expansion_version(&set(&[3]))
        );
        assert_eq!(
            expansion_version(&set(&[3, 4])),
            expansion_version(&set(&[4, 3]))
        );
    }

    #[test]
    fn item_lines_split_into_a_coloured_verb_and_the_rest() {
        let t = Tokens::dark();
        let (label, color, rest) = split_verb("replaced existing /a/b", &t);
        assert_eq!((label, rest), ("replaced", " existing /a/b"));
        assert_eq!(color, t.accent_text);
        assert_eq!(split_verb("failed /x: denied", &t).1, t.error);
        assert_eq!(split_verb("from /a/b", &t).0, "");
    }

    #[test]
    fn the_filter_hides_other_entries() {
        let mut s = session();
        s.dispatch("console.filter.set", &json!({"source": "sftp"}))
            .expect("filter");
        let harness = Harness::builder()
            .with_size(egui::vec2(700.0, 320.0))
            .build_ui_state(|ui, s: &mut Session| panel(ui, s, &Tokens::light()), s);
        assert!(
            harness
                .query_by_label_contains("host key changed")
                .is_some()
        );
        assert!(harness.query_by_label_contains("Copy 3 items").is_none());
    }
}
