//! Content pane body: renders the engine's `Body` for the file under the cursor.
//! The UI only draws; every action is dispatched as a command (`content.*`).

use std::sync::Arc;

use egui::text::LayoutJob;
use egui::{FontId, Id, RichText, ScrollArea, Sense, TextFormat, Ui, vec2};
use fm_content::arrange::ThumbSort;
use fm_content::log::{Level, LogDoc, LogRecord};
use fm_content::{Content, DirDoc, HexDoc, ImageDoc, MetaDoc, Span, StructDoc, SvgDoc, TextDoc};
use fm_engine::Session;
use fm_engine::content_cmds::{Body, LogView, PreviewTop, Zoom};
use fm_engine::content_mode::ContentMode;
use fm_engine::prefs::SvgBackground;
use fm_layout::{ContentSource, PaneId, PaneKind};
use serde_json::{Value, json};

use crate::kit::{self, Glyph};
use crate::scrollkit::{keep_top_row, remember_top_row};
use crate::theme::Tokens;

#[path = "content_find.rs"]
mod find;
#[path = "content_keep.rs"]
mod keep;
#[path = "content_markdown.rs"]
mod markdown;
#[path = "content_mermaid.rs"]
pub mod mermaid_ui;
mod pdf;
mod pdf_sign;
#[path = "content_table.rs"]
mod table;
#[path = "content_time.rs"]
mod time;

type Action = (&'static str, Value);

/// Per-pane text fields of the log filter bar.
#[derive(Clone)]
struct LogUi {
    filters_open: bool,
    query: String,
    regex: bool,
    time: Option<time::TimePicker>,
}

impl Default for LogUi {
    fn default() -> Self {
        Self {
            filters_open: true,
            query: String::new(),
            regex: false,
            time: None,
        }
    }
}

fn mono(tokens: &Tokens) -> FontId {
    FontId::monospace(tokens.font_size)
}

/// What the Content pane shows (thumbnails, pages) is much taller than a listing row, so egui's default
/// wheel step feels slow there; `speed` is the user's Scroll speed (1.0 = 100 %).
fn boost_wheel(ui: &Ui, speed: f32) {
    let hovered = ui.rect_contains_pointer(ui.max_rect());
    if hovered {
        ui.input_mut(|i| {
            if !i.modifiers.command {
                i.smooth_scroll_delta *= crate::theme::WHEEL_BOOST * speed;
            }
        });
    }
}

/// Render the Content pane body.
pub fn show(ui: &mut Ui, s: &mut Session, pane: PaneId, tokens: &Tokens) -> Option<fm_vfs::VfsUri> {
    // Edit mode replaces the rendered body (capability `text-editor`).
    if crate::editor::show(ui, s, pane, tokens) {
        return None;
    }
    take_reveal(ui, s, pane);
    boost_wheel(ui, s.prefs.scroll_speed());
    ui.style_mut().spacing.scroll = crate::theme::scroll_style();
    fm_engine::content_find_cmds::prepare(s, pane);
    let find_keyboard = s.layout.focused() == pane
        && !crate::dialog_style::dialog_open(ui.ctx())
        && ui.is_enabled()
        && ui.ctx().memory(|m| m.is_above_modal_layer(ui.layer_id()))
        && !ui.any_popup_open();
    if find_keyboard {
        if s.content_slot(pane)
            .is_some_and(|slot| slot.table().is_some() && !slot.file().source)
            && ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::F))
        {
            table::focus_filter(ui, pane);
        }
        for (modifiers, key, id) in [
            (egui::Modifiers::COMMAND, egui::Key::F, "content.find.open"),
            (
                egui::Modifiers::SHIFT,
                egui::Key::F3,
                "content.find.previous",
            ),
            (egui::Modifiers::NONE, egui::Key::F3, "content.find.next"),
        ] {
            if s.command_enabled(id) && ui.input_mut(|i| i.consume_key(modifiers, key)) {
                s.dispatch_or_notice(id, &json!({"pane": pane}));
            }
        }
        if (s.content_slot(pane).is_some_and(|slot| slot.find().open)
            || s.diffs_find(pane)
                .is_some_and(|f| f.open && s.pane_diff(pane).is_some_and(|d| d.active)))
            && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            s.dispatch_or_notice("content.find.close", &json!({"pane": pane}));
            if s.content_slot(pane)
                .is_some_and(|slot| matches!(slot.body(), Body::Log(_)))
            {
                ui.data_mut(|d| {
                    let id = Id::NULL.with(("pv-logui", pane));
                    if let Some(mut state) = d.get_temp::<LogUi>(id) {
                        state.filters_open = false;
                        d.insert_temp(id, state);
                    }
                });
            }
            ui.memory_mut(|m| {
                if let Some(id) = m.focused() {
                    m.surrender_focus(id);
                }
            });
        }
    }
    let keyboard = s.layout.focused() == pane
        && !crate::dialog_style::dialog_open(ui.ctx())
        && !ui.ctx().text_edit_focused()
        && ui.is_enabled()
        && ui.ctx().memory(|m| m.is_above_modal_layer(ui.layer_id()))
        && !ui.any_popup_open();
    if keyboard {
        for (key, id) in [
            (egui::Key::Plus, "content.scale.in"),
            (egui::Key::Equals, "content.scale.in"),
            (egui::Key::Minus, "content.scale.out"),
            (egui::Key::Num0, "content.scale.reset"),
        ] {
            if ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, key)) {
                s.dispatch_or_notice(id, &json!({ "pane": pane }));
            }
        }
        if ui.input(|i| {
            i.pointer.any_pressed()
                && i.pointer
                    .interact_pos()
                    .is_some_and(|p| ui.available_rect_before_wrap().contains(p))
        }) && ui
            .ctx()
            .pointer_hover_pos()
            .and_then(|p| ui.ctx().layer_id_at(p))
            .is_none_or(|layer| layer == ui.layer_id())
        {
            s.content_text_selection = None;
        }
        if fm_engine::content_text_cmds::selected(s, pane)
            && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            s.content_text_selection = None;
        }
        if s.command_enabled("content.text.select_all")
            && ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::A))
        {
            s.dispatch_or_notice("content.text.select_all", &Value::Null);
        }
        if fm_engine::content_text_cmds::selected(s, pane) {
            let copy = ui.input_mut(|i| {
                let mut copy = false;
                i.events.retain(|event| {
                    if matches!(event, egui::Event::Copy) {
                        copy = true;
                        false
                    } else {
                        true
                    }
                });
                i.consume_key(egui::Modifiers::COMMAND, egui::Key::C) || copy
            });
            if copy {
                s.dispatch_or_notice("content.text.copy", &Value::Null);
                ui.ctx().request_repaint();
            }
        }
    }
    ui.data_mut(|d| {
        d.insert_temp(
            Id::NULL.with("pv-all-selected"),
            fm_engine::content_text_cmds::selected(s, pane),
        )
    });
    let mut actions: Vec<Action> = Vec::new();
    let mut open: Option<fm_vfs::VfsUri> = None;
    let mut published: Option<fm_engine::file_cmds::GridSelection> = None;
    toolbar(ui, s, pane, tokens, &mut actions);
    pdf_sign::dialog(ui.ctx(), s, pane, tokens, &mut actions);
    // The Find bar draws its own rule below it.
    let find_shown = find::bar(ui, s, pane, tokens, &mut actions);
    find::begin(ui, s, pane);
    if !find_shown {
        ui.separator();
    }
    let can_page = s.layout.focused() == pane
        && !crate::dialog_style::dialog_open(ui.ctx())
        && ui.is_enabled()
        && ui.ctx().memory(|m| m.is_above_modal_layer(ui.layer_id()))
        && !ui.ctx().text_edit_focused()
        && !crate::find_bar::owns_keyboard(ui.ctx())
        && !ui.any_popup_open()
        && !ui.ctx().egui_is_using_pointer()
        && !ui
            .data(|d| d.get_temp::<LogUi>(Id::NULL.with(("pv-logui", pane))))
            .is_some_and(|st| st.time.is_some());
    ui.data_mut(|d| {
        d.insert_temp(Id::NULL.with("pv-can-page"), can_page);
        d.insert_temp(Id::NULL.with("pv-page-used"), false);
    });
    let scale = s.content_slot(pane).map_or(1.0, |slot| slot.pane().scale);
    let original_style = ui.style().clone();
    {
        let mut content_tokens = *tokens;
        content_tokens.font_size *= scale;
        content_tokens.row_height *= scale;
        content_tokens.padding *= scale;
        if scale != 1.0 {
            let style = ui.style_mut();
            for font in style.text_styles.values_mut() {
                font.size *= scale;
            }
            if let Some(font) = &mut style.override_font_id {
                font.size *= scale;
            }
            style.spacing.interact_size *= scale;
            style.spacing.item_spacing *= scale;
            style.spacing.button_padding *= scale;
        }
        let tokens = &content_tokens;
        ui.data_mut(|d| d.insert_temp(Id::NULL.with("pv-content-scale"), scale));
        ui.data_mut(|d| d.insert_temp(svg_background_id(), s.prefs.svg_background));
        // A file inside an encrypted archive asks for its password right here.
        let password_for = s.content_slot(pane).and_then(|slot| match slot.body() {
            Body::Static(p) => match (&**p, slot.subject()) {
                (Content::Error(e), Some(subject))
                    if subject.uri.archive_handle().is_some()
                        && fm_engine::archive_cmds::is_password_message(e) =>
                {
                    Some((subject.uri.clone(), e.clone()))
                }
                _ => None,
            },
            _ => None,
        });
        if s.pane_diff(pane).is_some_and(|d| d.active) {
            crate::diff::show(ui, s, pane, tokens);
        } else if let Some((uri, message)) = password_for {
            ui.add_space(4.0);
            crate::archive_password::prompt(ui, s, &uri, &message, tokens);
        } else if let Some(slot) = s.content_slot(pane) {
            match slot.body() {
                Body::Empty => centered(ui, tokens, "Select a file to show it here"),
                Body::Loading => {
                    // Switching from a video keeps its layout, so the pane does not blink.
                    // A video gets its box (its size depends only on the pane) with the
                    // spinner inside, so the player does not blink while the file loads.
                    if slot.subject().is_some_and(is_video_entry) {
                        let avail = ui.available_size();
                        let boxed = vec2(avail.x, video_box_height(ui, avail));
                        let (rect, _) = ui.allocate_exact_size(boxed, Sense::hover());
                        ui.painter().rect_filled(rect, 0.0, tokens.bg);
                        ui.put(
                            egui::Rect::from_center_size(rect.center(), vec2(24.0, 24.0)),
                            crate::spinner::Spinner::new(),
                        );
                        reserve_controls(ui, pane, avail.x);
                    } else {
                        ui.centered_and_justified(|ui| ui.add(crate::spinner::Spinner::new()));
                    }
                    ui.ctx()
                        .request_repaint_after(std::time::Duration::from_millis(100));
                }
                Body::Static(p) if matches!(&**p, Content::Pdf(_)) => {
                    pdf::body(ui, s, pane, tokens, &mut actions);
                }
                Body::Static(p) if matches!(&**p, Content::Dir(_)) => {
                    if let Content::Dir(d) = &**p {
                        // Inside a listed device: that device. Otherwise only a folder that is
                        // itself a volume root (a drive, `/`, a mount point) gets the card.
                        let volume = slot.subject().and_then(|entry| {
                            match s.volumes.device_for(&entry.uri) {
                                Some(device) => Some((device.volume(), removal_hint(device))),
                                None => s.volumes.volume_root(&entry.uri).map(|v| (v, None)),
                            }
                        });
                        if slot.pane().thumbs {
                            if let Some(volume) = volume {
                                ui.push_id(("pv-volume", pane), |ui| {
                                    ui.collapsing("Volume information", |ui| {
                                        volume_card(ui, tokens, &volume.0, volume.1.as_deref())
                                    });
                                });
                            }
                            thumb_grid(
                                ui,
                                s,
                                pane,
                                tokens,
                                d,
                                slot.pane().thumb_size,
                                slot.pane().thumb_sort,
                                slot.pane().thumb_group,
                                !s.prefs.compact_thumb_names,
                                slot.thumb_window(),
                                &mut actions,
                                &mut open,
                                slot.subject().map(|e| e.uri.clone()),
                                &mut published,
                            );
                        } else {
                            scrolled(ui, pane, "dir", |ui| {
                                if let Some((volume, hint)) = &volume {
                                    volume_card(ui, tokens, volume, hint.as_deref());
                                }
                                if dir_card(ui, tokens, d, true) {
                                    actions.push(("content.rescan", json!({ "pane": pane })));
                                }
                            });
                        }
                    }
                }
                Body::Static(p) if slot.audio().is_some() => {
                    if let (Content::Meta(meta), Some(audio)) = (&**p, slot.audio()) {
                        audio_body(ui, pane, tokens, p, meta, audio, &mut actions);
                    }
                }
                Body::Static(p)
                    if slot.video().is_none()
                        && matches!(&**p, Content::Meta(m) if m.video.is_some()) =>
                {
                    if let Content::Meta(m) = &**p
                        && let Some(info) = &m.video
                    {
                        pending_video_body(ui, pane, tokens, m, info);
                    }
                }
                Body::Static(p) if slot.video().is_some() => {
                    if let (Content::Meta(m), Some(v)) = (&**p, slot.video()) {
                        video_body(ui, pane, tokens, p, m, v, &mut actions);
                    }
                }
                Body::Static(p) => {
                    let p = p.clone();
                    let mut link = None;
                    let view = View {
                        pretty: slot.file().pretty,
                        subject: slot.subject().map(|e| &e.uri),
                        source: slot.file().source,
                        wrap: slot.wraps(s.prefs.content_wrap),
                        zoom: slot.pane().zoom,
                        turns: slot.image_turns(),
                    };
                    let images = match (&*p, slot.file().source, slot.subject()) {
                        (Content::Markdown(m), false, Some(document)) => Some(
                            markdown::image_urls(m, tokens.dark)
                                .into_iter()
                                .map(|url| {
                                    let state = s.md_images.state(
                                        document,
                                        &url,
                                        s.prefs.content_remote_images,
                                    );
                                    (url, state)
                                })
                                .collect(),
                        ),
                        _ => None,
                    };
                    // Diagrams use the app's tokens (not the zoomed content tokens) for
                    // colour; the bitmap scale follows preview zoom × display density.
                    let diagram_palette = tokens.mermaid_palette();
                    let diagram_scale =
                        (content_scale(ui) * ui.ctx().pixels_per_point()).clamp(0.25, 8.0);
                    let diagrams = match (&*p, slot.file().source, s.prefs.content_mermaid) {
                        (Content::Markdown(m), false, true) => Some(
                            fm_engine::md_diagrams::mermaid_blocks(&m.blocks)
                                .into_iter()
                                .take(fm_content::mermaid::MAX_PER_DOCUMENT)
                                .map(|(index, source)| {
                                    let state = s.md_diagrams.state(
                                        source,
                                        &diagram_palette,
                                        diagram_scale,
                                    );
                                    (index, state)
                                })
                                .collect(),
                        ),
                        _ => None,
                    };
                    let mut want = markdown::MdWants::default();
                    let inputs = markdown::MdInputs {
                        images,
                        diagrams,
                        diagram_sources: slot.diagram_sources().to_vec(),
                    };
                    // While Find has matches, an overview strip beside the body shows where.
                    let strip = slot.find().open
                        && slot
                            .find()
                            .matches
                            .as_ref()
                            .is_some_and(|m| !m.hits.is_empty())
                        && fm_engine::content_find_cmds::searchable(&p);
                    let block = with_find_strip(ui, tokens, strip, |ui| {
                        static_body(ui, pane, tokens, &p, view, &mut link, inputs, &mut want)
                    });
                    if let Some(block) = block {
                        actions.push(("content.code.copy", json!({ "block": block })));
                    }
                    if !want.images.is_empty() {
                        actions.push((
                            "content.md_images.want",
                            json!({ "urls": want.images, "pane": pane }),
                        ));
                    }
                    if let Some(edge) = want.full_image {
                        actions.push(("content.image.full", json!({ "pane": pane, "edge": edge })));
                    }
                    if let Some(block) = want.toggle {
                        actions.push((
                            "content.md_diagrams.toggle_source",
                            json!({ "pane": pane, "block": block }),
                        ));
                    }
                    if let Some(block) = want.copy_image {
                        actions.push((
                            "content.md_diagrams.copy_image",
                            json!({
                                "pane": pane,
                                "block": block,
                                "palette": fm_engine::md_diagrams::palette_json(&diagram_palette),
                                "scale": diagram_scale,
                            }),
                        ));
                    }
                    if !want.diagrams.is_empty() {
                        actions.push((
                            "content.md_diagrams.want",
                            json!({
                                "pane": pane,
                                "blocks": want.diagrams,
                                "palette": fm_engine::md_diagrams::palette_json(&diagram_palette),
                                "scale": diagram_scale,
                            }),
                        ));
                    }
                    if let Some(url) = link {
                        actions.push(("content.open_link", json!({ "url": url, "pane": pane })));
                    }
                }
                Body::Grid(items) => multi_grid(ui, pane, tokens, items, &mut actions),
                Body::Table(v) if slot.file().source => {
                    let strip = slot.find().open
                        && slot
                            .find()
                            .matches
                            .as_ref()
                            .is_some_and(|m| !m.hits.is_empty());
                    let wrap = slot.wraps(s.prefs.content_wrap);
                    with_find_strip(ui, tokens, strip, |ui| {
                        text_view(ui, pane, tokens, &v.doc.raw, wrap);
                    });
                }
                Body::Table(v) => table::body(ui, pane, tokens, v, &mut actions),
                Body::Log(v) => {
                    log_body(ui, pane, tokens, v, &mut actions);
                    let id = Id::NULL.with(("pv-logui", pane));
                    let mut st: LogUi = ui.data_mut(|d| d.get_temp(id)).unwrap_or_default();
                    if let Some(picker) = &mut st.time {
                        picker.show(ui.ctx(), pane, tokens, &mut actions);
                        if !picker.open {
                            st.time = None;
                        }
                    }
                    ui.data_mut(|d| d.insert_temp(id, st));
                }
            }
        }
    }
    ui.set_style(original_style);
    find::end(ui, s, pane);
    if s.content_slot(pane).is_some_and(|slot| slot.find().busy) {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(30));
    }
    publish_top(ui, s, pane);
    ui.data_mut(|d| d.insert_temp(Id::NULL.with("pv-content-scale"), 1.0_f32));
    ui.data_mut(|d| d.insert_temp(Id::NULL.with("pv-can-page"), false));
    ui.data_mut(|d| d.insert_temp(Id::NULL.with("pv-all-selected"), false));
    for (id, params) in actions {
        let mut params = params;
        if let Some(o) = params.as_object_mut() {
            o.insert("pane".into(), json!(pane));
        }
        s.dispatch_or_notice(id, &params);
        ui.ctx().request_repaint();
    }
    let picked = published.as_ref().and_then(|g| g.items.first().cloned());
    if let Some(slot) = s.content_slot_mut(pane) {
        slot.set_thumb_selected(picked);
    }
    match published {
        Some(g) => s.grid_selection = Some(g),
        None if s.grid_selection.as_ref().is_some_and(|g| g.pane == pane) => {
            s.grid_selection = None;
        }
        None => {}
    }
    open
}

pub(super) fn top_id(pane: PaneId) -> Id {
    Id::NULL.with(("pv-top", pane))
}

pub(super) fn reveal_id(pane: PaneId) -> Id {
    Id::NULL.with(("pv-reveal", pane))
}

/// Edit mode just closed: hand the line it was scrolled to to the view that shows the file,
/// once that file's text is on screen (capability `text-editor`).
fn take_reveal(ui: &Ui, s: &mut Session, pane: PaneId) {
    ui.data_mut(|d| d.remove::<PreviewTop>(top_id(pane)));
    let reveal = s.content_slot_mut(pane).and_then(|slot| slot.take_reveal());
    if let Some(at) = reveal {
        ui.data_mut(|d| d.insert_temp(reveal_id(pane), at));
    }
}

/// Tell the engine where this frame's text view is scrolled to, so Edit mode opens there.
fn publish_top(ui: &Ui, s: &mut Session, pane: PaneId) {
    let top = ui.data(|d| d.get_temp::<PreviewTop>(top_id(pane)));
    if let Some(slot) = s.content_slot_mut(pane) {
        slot.set_view_top(top);
    }
}

fn centered(ui: &mut Ui, tokens: &Tokens, msg: &str) {
    ui.centered_and_justified(|ui| ui.label(tokens.muted(msg)));
}

pub(super) fn paged_scroll(
    ui: &mut Ui,
    area: ScrollArea,
    salt: impl std::hash::Hash + std::fmt::Debug,
) -> ScrollArea {
    // ScrollArea prehashes its salt before passing it to make_persistent_id.
    let id = ui.make_persistent_id(egui::IdSalt::new(&salt));
    // A click on the Find overview strip beside this area.
    let jump = crate::overview_strip::take_jump(ui, id);
    let enabled = ui.data_mut(|d| {
        let enabled = d
            .get_temp::<bool>(Id::NULL.with("pv-can-page"))
            .unwrap_or(false);
        d.insert_temp(Id::NULL.with("pv-can-page"), false);
        enabled
    });
    let (pages, lines, horizontal, home, end) = if enabled {
        ui.input_mut(|input| {
            let down = input.consume_key(egui::Modifiers::NONE, egui::Key::PageDown);
            let up = input.consume_key(egui::Modifiers::NONE, egui::Key::PageUp);
            let line_down = input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown);
            let line_up = input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp);
            let right = input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowRight);
            let left = input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowLeft);
            let home = input.consume_key(egui::Modifiers::NONE, egui::Key::Home);
            let end = input.consume_key(egui::Modifiers::NONE, egui::Key::End);
            (
                i32::from(down) - i32::from(up),
                i32::from(line_down) - i32::from(line_up),
                i32::from(right) - i32::from(left),
                home,
                end,
            )
        })
    } else {
        (0, 0, 0, false, false)
    };
    let area = area.id_salt(salt);
    let area = match jump {
        Some(y) => area.stick_to_bottom(false).vertical_scroll_offset(y),
        None => area,
    };
    if pages == 0 && lines == 0 && horizontal == 0 && !home && !end {
        return area;
    }
    ui.data_mut(|d| {
        d.insert_temp(
            Id::NULL.with("pv-page-used"),
            pages != 0 || lines != 0 || home || end,
        )
    });
    let offset = egui::scroll_area::State::load(ui.ctx(), id)
        .map_or(egui::Vec2::ZERO, |state| state.clamped_offset());
    let page = ui.available_height().max(1.0) * 0.9;
    let line = ui.text_style_height(&egui::TextStyle::Monospace);
    let bottom = ui
        .data(|d| d.get_temp::<f32>(id.with("pv-bottom")))
        .unwrap_or(0.0);
    let y = if home {
        0.0
    } else if end {
        bottom
    } else {
        (offset.y + pages as f32 * page + lines as f32 * line).max(0.0)
    };
    let area = area.horizontal_scroll_offset((offset.x + horizontal as f32 * line).max(0.0));
    if pages != 0 || lines != 0 || home || end {
        area.stick_to_bottom(false).vertical_scroll_offset(y)
    } else {
        area
    }
}

/// While a text selection is dragged to or past an edge of the scroll area it started in,
/// scroll that area so the selection can go on into the hidden part, faster the further out
/// the pointer is. egui only follows the selection when it changes, so a pointer held still
/// past the edge would stop it. Call inside the area's content, with the axes it scrolls.
pub(super) fn select_edge_scroll(ui: &Ui, axes: egui::Vec2b) {
    let view = ui.clip_rect();
    let (down, origin, pointer, dt) = ui.input(|i| {
        (
            i.pointer.primary_down() && i.pointer.is_decidedly_dragging(),
            i.pointer.press_origin(),
            i.pointer.latest_pos(),
            i.stable_dt.clamp(0.0, 0.1),
        )
    });
    let (Some(origin), Some(pointer)) = (origin, pointer) else {
        return;
    };
    // Not from a scroll bar (they float over the right and bottom of the view), not a drop.
    let scroll = &ui.spacing().scroll;
    let bars = scroll.allocated_width() + scroll.bar_width + scroll.bar_outer_margin;
    let text = egui::Rect::from_min_max(view.min, view.max - vec2(bars, bars));
    if !down || !text.contains(origin) || egui::DragAndDrop::has_any_payload(ui.ctx()) {
        return;
    }
    // Points per second (the area's offset moves opposite to the content): from slow at
    // the edge zone to fast well past the edge.
    let speed = |before: f32, after: f32| -> f32 { -crate::scrollkit::edge_speed(before, after) };
    let mut delta = egui::Vec2::ZERO;
    if axes.x {
        delta.x = speed(view.left() - pointer.x, pointer.x - view.right());
    }
    if axes.y {
        delta.y = speed(view.top() - pointer.y, pointer.y - view.bottom());
    }
    if delta != egui::Vec2::ZERO {
        ui.scroll_with_delta_animation(delta * dt, egui::style::ScrollAnimation::none());
        ui.ctx().request_repaint();
    }
}

pub(super) fn remember_scroll<R>(ui: &Ui, output: &egui::scroll_area::ScrollAreaOutput<R>) {
    let bottom = (output.content_size.y - output.inner_rect.height()).max(0.0);
    ui.data_mut(|d| {
        d.insert_temp(output.id.with("pv-bottom"), bottom);
        // The Find overview strip stands for the scroll area drawn last.
        d.insert_temp(
            geometry_id(),
            (
                output.id,
                crate::overview_strip::View::pixels(
                    output.inner_rect,
                    output.state.clamped_offset().y,
                    output.content_size.y,
                ),
            ),
        );
    });
}

fn geometry_id() -> Id {
    Id::NULL.with("pv-scroll-geometry")
}

/// Draw `body`; with `strip`, narrowed by the Find overview strip, then the strip beside its
/// scroll area with a tick at every match.
fn with_find_strip<R>(
    ui: &mut Ui,
    tokens: &Tokens,
    strip: bool,
    body: impl FnOnce(&mut Ui) -> R,
) -> R {
    use crate::overview_strip::{self, GAP, Marks, WIDTH};
    let full = ui.available_rect_before_wrap();
    ui.data_mut(|d| d.remove::<(Id, overview_strip::View)>(geometry_id()));
    // A child Ui with its own rect: `set_max_width` cannot narrow a Ui that is already as
    // wide as the toolbar above, so the strip used to cover the scroll bar. The child is
    // made with and without the strip, so ids (and scroll positions) stay as they are
    // whether Find is open or not.
    let mut rect = full;
    if strip {
        rect.max.x = (full.right() - WIDTH - GAP).max(full.left());
    }
    let out = ui
        .scope_builder(
            egui::UiBuilder::new().id_salt("pv-body").max_rect(rect),
            body,
        )
        .inner;
    if !strip {
        return out;
    }
    let geometry = ui.data(|d| d.get_temp::<(Id, overview_strip::View)>(geometry_id()));
    if let Some((id, view)) = geometry
        && let Some((ticks, current, count)) =
            find::placed(ui, view.rect.top() - view.offset, view.content)
    {
        let marks = Marks {
            ticks,
            current,
            ..Marks::default()
        };
        let name = format!(
            "Find overview: {}. Next and Previous step through them",
            overview_strip::matches(count)
        );
        overview_strip::show(
            ui,
            id,
            full.right() - WIDTH,
            view,
            &marks,
            (&name, FIND_STRIP_TIP),
            tokens,
        );
    }
    out
}

const FIND_STRIP_TIP: &str =
    "Where the Find matches are in the whole document. Click or drag to go there";

/// The preview shows one text-like file that Edit mode can open (the toolbar's Edit button).
fn editable_body(slot: &fm_engine::content_cmds::ContentSlot) -> bool {
    let single = slot.subjects().len() <= 1
        && slot
            .subject()
            .is_some_and(|e| fm_engine::editor_hub::check_editable(e).is_ok());
    single
        && match slot.body() {
            Body::Static(p) => matches!(
                &**p,
                Content::Text(_) | Content::Structured(_) | Content::Markdown(_) | Content::Svg(_)
            ),
            // Rendered first, but text underneath: Edit sits in the same spot as everywhere.
            Body::Log(_) | Body::Table(_) => true,
            _ => false,
        }
}

fn toolbar(ui: &mut Ui, s: &Session, pane: PaneId, tokens: &Tokens, actions: &mut Vec<Action>) {
    use crate::pane_bar::{self, Common, tool};
    use crate::tool_icons::Icon;
    let Some(slot) = s.content_slot(pane) else {
        return;
    };
    let diff = s.pane_diff(pane);
    let diff_active = diff.is_some_and(|d| d.active);
    let static_content = match slot.body() {
        Body::Static(p) => Some(&**p),
        _ => None,
    };
    let log = matches!(slot.body(), Body::Log(_));
    let table = matches!(slot.body(), Body::Table(_));
    let pdf = matches!(static_content, Some(Content::Pdf(_)));
    // Log filters (and their search) open from Find too.
    let log_id = Id::NULL.with(("pv-logui", pane));
    let mut log_ui: LogUi = ui.data_mut(|d| d.get_temp(log_id)).unwrap_or_default();
    let focus_id = Id::NULL.with(("pv-log-find-focus", pane));
    if log
        && slot.find().open
        && ui.data(|d| d.get_temp::<u64>(focus_id)) != Some(slot.find().focus)
    {
        log_ui.filters_open = true;
        ui.data_mut(|d| {
            d.insert_temp(focus_id, slot.find().focus);
            d.insert_temp(Id::NULL.with(("pv-log-request-focus", pane)), true);
        });
    }
    // The common three: Wrap, Find and Edit, always in the same spots.
    // Also while the Diff view is on (a changed file in a repository opens with it): F4
    // edits the file either way, and the button must agree.
    let editable = editable_body(slot);
    let searchable = fm_engine::content_find_cmds::slot_searchable(slot);
    // The rows of a table filter; its Source view is text, searched with Find.
    let table_grid = table && !slot.file().source;
    // The Diff view has a Find of its own.
    let find_open = if diff_active {
        s.diffs_find(pane).is_some_and(|f| f.open)
    } else {
        slot.find().open
    };
    let find_enabled = diff_active || log || table || searchable;
    let wraps = if diff_active {
        s.diff_shows_text(pane)
    } else {
        match static_content {
            Some(Content::Text(_) | Content::Structured(_) | Content::Markdown(_)) => true,
            Some(Content::Svg(_)) => slot.file().source,
            _ => table && slot.file().source,
        }
    };
    let common = Common {
        editing: false,
        mode_enabled: editable,
        mode_tip: if editable {
            "Edit this file (F4)"
        } else {
            "Only a single text file can be edited"
        },
        find_enabled,
        find_active: find_open || (log && !diff_active && log_ui.filters_open),
        find_tip: if log && !diff_active {
            "Show or hide log search and filters (Ctrl+F). Applied filters stay active when hidden."
        } else if table_grid && !diff_active {
            "Filter the rows (Ctrl+F)"
        } else if find_open {
            "Close Find (Esc)"
        } else if find_enabled {
            "Find in loaded text (Ctrl+F)"
        } else {
            "Find is available for text, structured, Markdown, PDF, table and log previews"
        },
        wrap_enabled: wraps,
        wrap_active: slot.wraps(s.prefs.content_wrap),
        wrap_tip: if wraps && diff_active {
            "Wrap long lines in this diff instead of scrolling sideways"
        } else if wraps {
            "Wrap long lines"
        } else {
            "Nothing to wrap in this view"
        },
    };
    let mut tools = |ui: &mut Ui, menu: bool| {
        if menu {
            ui.spacing_mut().item_spacing.x = 8.0;
        }
        // The view's own controls; the diff has its own in its second bar.
        if !diff_active {
            match static_content {
                Some(Content::Image(_)) => {
                    zoom_buttons(ui, actions);
                    rotate_buttons(ui, tokens, actions);
                }
                Some(Content::Svg(d)) if !slot.file().source && d.image.is_ok() => {
                    zoom_buttons(ui, actions);
                    svg_background_picker(ui, pane, s.prefs.svg_background, actions);
                }
                Some(Content::Pdf(_)) => pdf::toolbar_options(ui, s, pane, tokens, actions),
                Some(Content::Dir(_)) => thumb_toolbar(
                    ui,
                    pane,
                    slot.pane().thumbs,
                    slot.pane().thumb_size,
                    slot.pane().thumb_sort,
                    slot.pane().thumb_group,
                    s.prefs.recursive_content,
                    actions,
                ),
                _ => {}
            }
            if let Body::Table(v) = slot.body() {
                table::toolbar_options(ui, v, slot.file().source, actions);
            }
            if slot.updates_available()
                && tool(
                    ui,
                    tokens,
                    Icon::Reload,
                    "Reload",
                    "Selected files changed. Reload their preview while keeping filters and source order.",
                    true,
                    None,
                    menu,
                )
                .clicked()
            {
                actions.push(("content.reload", json!({})));
            }
            match static_content {
                Some(Content::Structured(d)) => {
                    pretty_button(ui, tokens, d, slot.file().pretty, menu, actions);
                }
                Some(Content::Svg(d)) if slot.file().source => {
                    pretty_button(ui, tokens, &d.source, slot.file().pretty, menu, actions);
                }
                _ => {}
            }
            let source_tip = match static_content {
                Some(Content::Svg(_)) => Some(svg_toggle_hint(slot.file().source)),
                Some(Content::Markdown(_)) => Some(markdown_toggle_hint(slot.file().source)),
                _ if table && slot.file().source => {
                    Some("Showing the file's text. Click to show the table.")
                }
                _ if table => Some("Show the file's text"),
                _ => None,
            };
            if let Some(tip) = source_tip
                && tool(
                    ui,
                    tokens,
                    Icon::Source,
                    "Source",
                    tip,
                    true,
                    Some(slot.file().source),
                    menu,
                )
                .clicked()
            {
                actions.push(("content.toggle_source", json!({})));
            }
        }
        // A text diff of a PDF says nothing, so PDFs hide Diff (unless it is already showing).
        if let Some(d) = diff.filter(|d| !pdf || d.active) {
            let tip = if d.active {
                "Back to the file preview"
            } else if d.is_pair() {
                "Compare the two files"
            } else {
                "Show the changes against the last commit"
            };
            if tool(
                ui,
                tokens,
                Icon::Diff,
                "Diff",
                tip,
                true,
                Some(d.active),
                menu,
            )
            .clicked()
            {
                actions.push(("content.diff.toggle", json!({ "show": !d.active })));
            }
        }
    };
    // Fill & Sign never folds into the menu.
    let fill_sign = pdf && pdf::bar_button_shown(s, pane);
    let mut pinned_actions = Vec::new();
    let mut picker_actions = Vec::new();
    let mut pinned = |ui: &mut Ui| {
        if fill_sign {
            pdf::bar_button(ui, s, pane, tokens, &mut pinned_actions);
        }
    };
    let clicks = pane_bar::show(
        ui,
        tokens,
        &mut |ui| pin_toggle(ui, s, pane, &mut picker_actions),
        &common,
        &mut pinned,
        &mut tools,
    );
    actions.extend(picker_actions);
    actions.extend(pinned_actions);
    if clicks.mode {
        actions.push(("editor.toggle", json!({ "pane": pane })));
    }
    if clicks.wrap {
        actions.push(("content.toggle_wrap", json!({})));
    }
    if clicks.find {
        if table_grid && !diff_active {
            table::focus_filter(ui, pane);
        } else if log && !diff_active {
            log_ui.filters_open = !log_ui.filters_open;
            if log_ui.filters_open {
                ui.data_mut(|d| d.insert_temp(Id::NULL.with(("pv-log-request-focus", pane)), true));
            }
        } else if find_open {
            // The lit Find button closes Find again, like Esc.
            actions.push(("content.find.close", json!({})));
        } else {
            actions.push(("content.find.open", json!({})));
        }
    }
    ui.data_mut(|d| d.insert_temp(log_id, log_ui));
    if let Body::Table(v) = slot.body()
        && !slot.file().source
        && !diff.is_some_and(|d| d.active)
    {
        ui.separator();
        table::filter_bar(ui, pane, tokens, v, actions);
    }
    if let Body::Log(v) = slot.body()
        && !diff_active
        && ui
            .data(|d| d.get_temp::<LogUi>(Id::NULL.with(("pv-logui", pane))))
            .is_some_and(|st| st.filters_open)
    {
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.spacing_mut().button_padding = vec2(10.0, 3.0);
            log_toolbar(ui, pane, v, actions);
        });
    }
}

/// The name shown for a previewed entry, and its full path for the tooltip. The current
/// folder (".") is shown by its own name, or by its path when it has none (a root).
fn subject_label(entry: &fm_vfs::Entry) -> (String, String) {
    let path = fm_engine::item_cmds::display_path(&entry.uri);
    let name = if entry.name == "." {
        entry
            .uri
            .file_name()
            .filter(|n| !n.is_empty())
            .map_or_else(|| path.clone(), str::to_owned)
    } else {
        entry.display_name().to_owned()
    };
    (name, path)
}

/// The Content pane's header title: the mode chip, then the subject (file name, folder name
/// or the selected names) with the full path in the tooltip. The pane-kind menu beside it
/// already says "Content".
pub fn header_title(ui: &mut Ui, s: &Session, pane: PaneId, tokens: &Tokens, focused: bool) {
    let Some(mode) = s.content_mode(pane) else {
        ui.label(RichText::new("Nothing selected").color(tokens.text_muted));
        return;
    };
    let (name, tip) = header_subject(s, pane).unwrap_or_default();
    let color = if focused {
        tokens.accent_text
    } else {
        tokens.text
    };
    let size = vec2(ui.available_width(), ui.spacing().interact_size.y);
    ui.allocate_ui_with_layout(
        size,
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            mode_chip(ui, tokens, mode);
            ui.add(egui::Label::new(RichText::new(name).strong().color(color)).truncate())
                .on_hover_text(tip);
        },
    );
}

/// The mode label: only Editing is coloured, every other mode is a muted chip.
pub fn mode_chip(ui: &mut Ui, tokens: &Tokens, mode: ContentMode) {
    use crate::tool_icons::Icon;
    let icon = match mode {
        ContentMode::Editing => Icon::Edit,
        ContentMode::ReadOnly => Icon::Lock,
        ContentMode::Compare => Icon::Diff,
        ContentMode::LiveLog => Icon::Pulse,
        ContentMode::Files(_) => Icon::Files,
        ContentMode::Folder => Icon::Folder,
        ContentMode::Preview => Icon::Preview,
    };
    let (fill, ink) = if mode == ContentMode::Editing {
        (tokens.editing, tokens.editing_text)
    } else {
        (tokens.hover_bg, tokens.text_muted)
    };
    let label = mode.label();
    ui.add(crate::badge::Badge::new(tokens, &label, fill, ink).icon(icon));
}

/// The header's subject and its tooltip: the edited file, the selected names, or the shown
/// entry (a folder with a trailing `/`).
pub(crate) fn header_subject(s: &Session, pane: PaneId) -> Option<(String, String)> {
    if let Some(doc) = s.editor(pane) {
        return Some((
            doc.name.clone(),
            fm_engine::item_cmds::display_path(&doc.uri),
        ));
    }
    let slot = s.content_slot(pane)?;
    if slot.subjects().len() > 1 {
        let n = slot.subjects().len();
        let names: Vec<&str> = slot.subjects().iter().map(|e| e.display_name()).collect();
        let mut tip: Vec<String> = slot
            .subjects()
            .iter()
            .take(MAX_TIP_PATHS)
            .map(|e| fm_engine::item_cmds::display_path(&e.uri))
            .collect();
        if n > MAX_TIP_PATHS {
            tip.push(format!("and {} more", n - MAX_TIP_PATHS));
        }
        return Some((names.join(", "), tip.join("\n")));
    }
    let entry = slot.subject()?;
    let (name, path) = subject_label(entry);
    if entry.is_dir_like() && !name.ends_with('/') {
        return Some((format!("{name}/"), path));
    }
    Some((name, path))
}

/// Paths listed in the header tooltip of a multiple selection.
const MAX_TIP_PATHS: usize = 20;

/// The id under which the Content pane whose pin is hovered stores the pane it shows, so that
/// pane draws an outline (capability `content-pane`).
pub(crate) fn source_hover_id() -> Id {
    Id::NULL.with("pv-source-hover")
}

/// The pane `ctx` was told to outline this frame or the last (see [`source_hover_id`]).
pub(crate) fn hovered_source(ctx: &egui::Context) -> Option<PaneId> {
    ctx.data(|d| d.get_temp::<(PaneId, u64)>(source_hover_id()))
        .filter(|(_, at)| ctx.cumulative_pass_nr().saturating_sub(*at) <= 1)
        .map(|(id, _)| id)
}

/// The pin that keeps a Content pane on what it shows (capability `content-pane`): unpinned it
/// follows focus; pinned it stays on its Files or Git pane, or its editor for a live preview.
/// Unsaved edits hold the pane on its file: the pin then shows pinned but cannot be clicked,
/// and the real pin state is left alone.
pub(crate) fn pin_toggle(ui: &mut Ui, s: &Session, pane: PaneId, actions: &mut Vec<Action>) {
    let Some(state) = s.layout.state(pane) else {
        return;
    };
    let shown = s.layout.content_shown(pane);
    let label = shown.and_then(|id| s.content_source_label(id));
    let held = s
        .editor(pane)
        .is_some_and(fm_engine::editor_doc::EditorDoc::holds);
    let pinned = state.content_source != ContentSource::Follow;
    let (enabled, on, name, tip) = if held {
        let name = "Held on this file: unsaved changes".to_string();
        let tip = format!("{name}. Save or discard to follow again");
        (false, true, name, tip)
    } else {
        match (state.content_source, label) {
            (ContentSource::Editor(_), Some(file)) => {
                let name = format!("Live preview of {file}");
                let tip = format!("{name}. Click to follow focus again");
                (true, true, name, tip)
            }
            (ContentSource::Pane(_) | ContentSource::Editor(_), label) => {
                let name = label.map_or_else(|| "Pinned".to_string(), |l| format!("Pinned to {l}"));
                let tip = format!("{name}. Click to follow focus again");
                (true, true, name, tip)
            }
            (ContentSource::Follow, Some(label)) => {
                let name = if s.layout.content_editor_source(pane).is_some() {
                    format!("Follows focus, now live preview of {label}")
                } else {
                    format!("Follows focus, now {label}")
                };
                let tip = format!("{name}. Click to pin it");
                (true, false, name, tip)
            }
            (ContentSource::Follow, None) => {
                let name = "Nothing to pin: open a Files or Git pane".to_string();
                (false, false, name.clone(), name)
            }
        }
    };
    let response = kit::pin(ui, enabled, on, &name, &tip);
    if response.hovered()
        && let Some(id) = shown
    {
        let ctx = ui.ctx();
        let pass = ctx.cumulative_pass_nr();
        ctx.data_mut(|d| d.insert_temp(source_hover_id(), (id, pass)));
    }
    if response.clicked() {
        let source = match (pinned, shown) {
            (true, _) => json!("focus"),
            (false, Some(id)) => json!(id),
            (false, None) => return,
        };
        actions.push((
            "pane.content.source",
            json!({ "source": source, "pane": pane }),
        ));
    }
}

/// The Content panes pinned to `source` (their pin mark in `source`'s header).
pub(crate) fn pinned_by(s: &Session, source: PaneId) -> Vec<PaneId> {
    s.layout
        .panes()
        .into_iter()
        .filter(|p| {
            *p != source
                && s.layout.state(*p).is_some_and(|st| {
                    st.kind == PaneKind::Content
                        && matches!(st.content_source,
                            ContentSource::Pane(p) | ContentSource::Editor(p) if p == source)
                })
        })
        .collect()
}

fn svg_toggle_hint(source: bool) -> &'static str {
    if source {
        "Showing the SVG source. Click to show the drawing."
    } else {
        "Click to show the SVG source instead of the drawing."
    }
}

fn svg_background_id() -> Id {
    Id::NULL.with("pv-svg-background")
}

fn svg_background_picker(
    ui: &mut Ui,
    pane: PaneId,
    current: SvgBackground,
    actions: &mut Vec<(&'static str, Value)>,
) {
    let choices = |ui: &mut Ui| {
        for background in SvgBackground::ALL {
            if ui
                .selectable_label(background == current, background.label())
                .on_hover_text("Use this backdrop behind the drawing")
                .clicked()
            {
                if background != current {
                    actions.push((
                        "content.svg.background",
                        json!({ "value": background.id() }),
                    ));
                }
                ui.close();
            }
        }
    };
    // A combo box cannot open from inside the narrow toolbar's menu: use a submenu there.
    let response = if egui::containers::menu::is_in_menu(ui) {
        ui.menu_button(format!("Background: {}", current.label()), choices)
            .response
    } else {
        egui::ComboBox::from_id_salt(("pv-svg-background", pane))
            .selected_text(current.label())
            .show_ui(ui, choices)
            .response
    };
    response
        .widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, "SVG background"));
    response.on_hover_text("What to show behind the drawing");
}

fn zoom_buttons(ui: &mut Ui, actions: &mut Vec<(&'static str, Value)>) {
    for (label, mode, hint) in [
        ("Fit", "fit", "Fit the picture in the pane"),
        ("100%", "actual", "Show the picture at its own size"),
    ] {
        if kit::button(ui, Glyph::Search, label, hint).clicked() {
            actions.push(("content.zoom", json!({ "mode": mode })));
        }
    }
}

/// Turn the shown picture; the file itself is not changed.
fn rotate_buttons(ui: &mut Ui, tokens: &Tokens, actions: &mut Vec<(&'static str, Value)>) {
    use crate::media_icons::Icon;
    for (icon, name, direction) in [
        (Icon::RotateLeft, "Rotate left", "left"),
        (Icon::RotateRight, "Rotate right", "right"),
    ] {
        let response = crate::media_icons::button(ui, tokens, icon, name, true, false)
            .on_hover_text("Only the view turns; the file is not changed");
        if response.clicked() {
            actions.push(("content.image.rotate", json!({ "direction": direction })));
        }
    }
}

fn pretty_button(
    ui: &mut Ui,
    tokens: &Tokens,
    doc: &StructDoc,
    on: bool,
    menu: bool,
    actions: &mut Vec<(&'static str, Value)>,
) {
    let tip = match &doc.pretty {
        Err(e) => e.as_str(),
        Ok(_) => "Show the data indented and sorted into a readable layout",
    };
    let r = crate::pane_bar::tool(
        ui,
        tokens,
        crate::tool_icons::Icon::Pretty,
        "Pretty",
        tip,
        doc.pretty.is_ok(),
        Some(on),
        menu,
    );
    if r.clicked() {
        actions.push(("content.toggle_pretty", json!({})));
    }
}

fn markdown_toggle_hint(source: bool) -> &'static str {
    if source {
        "Showing the Markdown text. Click to show the rendered document."
    } else {
        "Click to show the Markdown text instead of the rendered document."
    }
}

/// How a static body is shown.
#[derive(Clone, Copy)]
struct View<'a> {
    pretty: bool,
    /// The file being shown, when it is a single file (the target of "Copy Image").
    subject: Option<&'a fm_vfs::VfsUri>,
    source: bool,
    wrap: bool,
    zoom: Zoom,
    /// Quarter turns clockwise the user gave a picture.
    turns: u8,
}

#[allow(clippy::too_many_arguments)]
fn static_body(
    ui: &mut Ui,
    pane: PaneId,
    tokens: &Tokens,
    p: &Arc<Content>,
    View {
        pretty,
        subject,
        source,
        wrap,
        zoom,
        turns,
    }: View,
    link: &mut Option<String>,
    inputs: markdown::MdInputs,
    want: &mut markdown::MdWants,
) -> Option<usize> {
    match &**p {
        Content::Text(d) => text_view(ui, pane, tokens, d, wrap),
        // Several files at once: a table shows as its text.
        Content::Table(t) => text_view(ui, pane, tokens, &t.raw, wrap),
        Content::Structured(d) => structured(ui, pane, tokens, d, pretty, wrap),
        Content::Markdown(m) if source => text_view(ui, pane, tokens, &m.source, wrap),
        Content::Markdown(m) => {
            return markdown::show(ui, pane, tokens, m, wrap, link, inputs, want);
        }
        Content::Image(i) => {
            want.full_image = image(ui, pane, tokens, p, i, zoom, subject, turns);
        }
        Content::Svg(d) if source => structured(ui, pane, tokens, &d.source, pretty, wrap),
        Content::Svg(d) => svg(ui, pane, tokens, p, d, zoom, wrap),
        Content::Hex(h) => hex(ui, tokens, h),
        Content::Dir(d) => scrolled(ui, pane, "dir", |ui| {
            dir_card(ui, tokens, d, false);
        }),
        Content::Pdf(d) => scrolled(ui, pane, "pdf", |ui| card_rows(ui, tokens, "pdf", &d.rows)),
        Content::Meta(m) => scrolled(ui, pane, "meta", |ui| {
            meta_card(ui, tokens, m);
            if let Some(poster) = &m.poster {
                image(ui, pane, tokens, p, poster, Zoom::Fit, None, 0);
            }
        }),
        Content::Error(e) => scrolled(ui, pane, "err", |ui| {
            ui.add_space(12.0);
            ui.label(RichText::new("Cannot preview").color(tokens.error).strong());
            ui.label(e);
        }),
        Content::Log(doc) => {
            let row_h = line_height(ui, tokens);
            tight_rows(ui);
            let place = Id::NULL.with(("pv-log-card-top", pane));
            let area = paged_scroll(ui, ScrollArea::both(), ("pv-log-card", pane));
            let output = keep_top_row(ui, area, place, row_h).show_rows(
                ui,
                row_h,
                doc.records.len(),
                |ui, range| {
                    tight_rows(ui);
                    for index in range {
                        if let Some(record) = doc.records.get(index) {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(record.first_line())
                                        .font(mono(tokens))
                                        .line_height(Some(row_h)),
                                )
                                .extend(),
                            );
                        }
                    }
                },
            );
            remember_top_row(ui, place, row_h, &output);
            remember_scroll(ui, &output);
        }
    }
    None
}

fn multi_grid(
    ui: &mut Ui,
    pane: PaneId,
    tokens: &Tokens,
    items: &[(fm_vfs::Entry, Arc<Content>)],
    actions: &mut Vec<Action>,
) {
    let scale = content_scale(ui);
    let columns = ((ui.available_width() / (300.0 * scale)).floor() as usize).clamp(1, 4);
    let output = paged_scroll(ui, ScrollArea::vertical(), ("pv-multi-grid", pane)).show(ui, |ui| {
        for (row_index, row) in items.chunks(columns).enumerate() {
            ui.columns(columns, |uis| {
                for (column_index, (column, (entry, content))) in uis.iter_mut().zip(row).enumerate() {
                    column.push_id(&entry.uri, |ui| {
                        egui::Frame::group(ui.style()).show(ui, |ui| {
                            ui.add(
                                egui::Label::new(RichText::new(&entry.name).strong()).truncate(),
                            )
                            .on_hover_text(fm_engine::item_cmds::display_path(&entry.uri));
                            ui.separator();
                            ui.allocate_ui(vec2(ui.available_width(), 240.0 * scale), |ui| {
                                ui.set_clip_rect(ui.max_rect().intersect(ui.clip_rect()));
                                let mut link = None;
                                if let Some(block) = static_body(
                                    ui,
                                    pane,
                                    tokens,
                                    content,
                                    View { pretty: false, subject: Some(&entry.uri), source: false, wrap: false, zoom: Zoom::Fit, turns: 0 },
                                    &mut link,
                                    markdown::MdInputs::default(),
                                    &mut markdown::MdWants::default(),
                                ) {
                                    actions.push(("content.code.copy", json!({ "block": block, "item": row_index * columns + column_index })));
                                }
                                if let Some(url) = link {
                                    actions.push(("content.open_link", json!({ "url": url, "pane": pane })));
                                }
                            });
                        });
                    });
                }
            });
            ui.add_space(tokens.padding);
        }
    });
    remember_scroll(ui, &output);
}

/// Cards are taller than a small pane; scroll them instead of overflowing the slot.
fn scrolled(ui: &mut Ui, pane: PaneId, what: &str, add: impl FnOnce(&mut Ui)) {
    let output = paged_scroll(ui, ScrollArea::vertical(), ("pv-scroll", what, pane))
        .auto_shrink(false)
        // Scroll content shares its parent's id; scope it so side-by-side panes don't collide.
        .show(ui, |ui| {
            ui.push_id((what, pane), add);
        });
    remember_scroll(ui, &output);
}

fn spans_job(tokens: &Tokens, spans: &[Span], row_h: f32) -> LayoutJob {
    let mut job = LayoutJob::default();
    for sp in spans {
        let mut format = TextFormat::simple(mono(tokens), tokens.syntax(sp.class));
        format.line_height = Some(row_h);
        job.append(&sp.text, 0.0, format);
    }
    job
}

fn selection_job(ui: &Ui, tokens: &Tokens, mut job: LayoutJob) -> LayoutJob {
    if ui
        .data(|d| d.get_temp::<bool>(Id::NULL.with("pv-all-selected")))
        .unwrap_or(false)
    {
        for section in &mut job.sections {
            section.format.background = tokens.selection_bg;
            section.format.color = tokens.selection_text;
        }
    }
    job
}

/// Row height of the text preview (Preferences > Appearance > Line spacing), built into each
/// line's galley.
fn line_height(ui: &Ui, tokens: &Tokens) -> f32 {
    tokens.text_row(ui, &mono(tokens))
}

/// Lines sit flush against each other: egui's copy inserts a blank line wherever the gap
/// between two labels exceeds half a row.
fn tight_rows(ui: &mut Ui) {
    ui.spacing_mut().item_spacing.y = 0.0;
    ui.spacing_mut().interact_size.y = 0.0;
}

fn text_view(ui: &mut Ui, pane: PaneId, tokens: &Tokens, d: &TextDoc, wrap: bool) {
    if d.loading {
        ui.label(tokens.muted(format!(
            "Loading the rest of the file: showing the first {} lines of {}",
            d.line_count(),
            crate::listing::human_size(d.total_bytes)
        )));
    } else if d.is_part() {
        ui.label(tokens.muted(format!(
            "Showing lines {}–{} of a {} file: the part around here. Find searches the whole file.",
            d.first_line + 1,
            d.last_file_line(),
            crate::listing::human_size(d.total_bytes)
        )));
    } else if d.truncated {
        ui.label(tokens.muted(format!(
            "Showing the first {} lines of {} bytes",
            d.line_count(),
            d.total_bytes
        )));
    }
    let gutter = d.last_file_line().to_string().len();
    let row_h = line_height(ui, tokens);
    // A chosen code scheme brings its own background (the same as the editor's); the app
    // scheme keeps the pane's.
    if tokens.code.bg != tokens.bg {
        ui.painter()
            .rect_filled(ui.available_rect_before_wrap(), 0.0, tokens.code.bg);
    }
    // `show_rows` sizes the scrollable height from the spacing of the Ui it is called on, so the
    // tight spacing must be set here, not only inside the rows.
    tight_rows(ui);
    // Toggling wrap keeps the line that was in the middle of the view in the middle.
    let mid_id = Id::NULL.with(("pv-text-mid", pane));
    let rewrap = ui
        .data(|d| d.get_temp::<(usize, bool)>(mid_id))
        .and_then(|(line, was)| (was != wrap).then_some(line));
    let stride = row_h + ui.spacing().item_spacing.y;
    let view_h = ui.available_height();
    // Wrapped, rows break at a fixed number of characters, so every row's height is known
    // without laying it out and only the rows in sight are drawn.
    let char_w = ui.fonts_mut(|f| f.glyph_width(&mono(tokens), '0')).max(1.0);
    let gutter_w = gutter as f32 * char_w + ui.spacing().item_spacing.x;
    // The scroll bar floats over the right edge (it allocates no width), so wrapped text
    // keeps the bar's width and a little air free there.
    let bar = bar_room(ui);
    let text_w = (ui.available_width() - gutter_w - bar).max(char_w);
    let cols = ((text_w / char_w).floor() as usize).max(1);
    let starts = wrap.then(|| wrap_starts(ui, pane, d, cols));
    let line_y = |row: usize| {
        starts
            .as_ref()
            .and_then(|s| s.get(row))
            .map_or(0.0, |s| *s as f32 * row_h)
    };
    let total_h = line_y(d.len());
    let area = if wrap {
        ScrollArea::vertical()
    } else {
        ScrollArea::both()
    };
    let area = paged_scroll(ui, area, ("pv-text", pane)).auto_shrink(false);
    let place = Id::NULL.with(("pv-text-top-row", pane));
    // Edit mode closed at this line: open the preview there, as its top line.
    let reveal = ui
        .data_mut(|d| d.remove_temp::<(usize, usize)>(reveal_id(pane)))
        .map(|(line, _)| d.row_of(line));
    // Wrapped, the row that was in the middle unwrapped is scrolled to inside the view, so it
    // is measured against this frame's content height (the last frame's was the unwrapped one).
    let jump = rewrap.filter(|_| wrap);
    let area = if wrap && let Some(row) = reveal {
        area.vertical_scroll_offset(line_y(row))
    } else if wrap && let Some(row) = find::target_line(ui) {
        area.vertical_scroll_offset(crate::overview_strip::centred(line_y(row), view_h, total_h))
    } else if !wrap && let Some(line) = reveal {
        area.vertical_scroll_offset(line as f32 * stride)
    } else if !wrap && let Some(line) = find::target_line(ui) {
        area.vertical_scroll_offset(line as f32 * row_h)
    } else if !wrap && let Some(line) = rewrap {
        area.vertical_scroll_offset(unwrapped_offset(line, stride, view_h))
    } else {
        keep_top_row(ui, area, place, row_h)
    };
    let mut mid = None;
    let mut top = None;
    let output = if let Some(starts) = starts.clone() {
        find::wrapped_rows(ui, starts.clone(), row_h);
        let rows = d.len();
        // The row holding visual line `line`.
        let row_at = move |line: u32| starts.partition_point(|s| *s <= line).saturating_sub(1);
        area.show_viewport(ui, |ui, viewport| {
            tight_rows(ui);
            clear_of_bar(ui);
            select_edge_scroll(ui, egui::Vec2b::new(false, true));
            ui.set_height(total_h);
            let width = ui.available_width();
            ui.set_width(width);
            let first = row_at((viewport.min.y / row_h).max(0.0) as u32);
            let end = (row_at((viewport.max.y / row_h).max(0.0) as u32) + 1).min(rows);
            let origin = ui.max_rect().top();
            keep::rows_placed(
                ui,
                first..end,
                rows,
                (origin, width),
                |i| (line_y(i), line_y(i + 1) - line_y(i)),
                |y| row_at((y / row_h).max(0.0) as u32).min(rows.saturating_sub(1)),
                |ui, i| {
                    find::set_segment(ui, i);
                    ui.horizontal_top(|ui| {
                        gutter_label(ui, tokens, d, i, gutter, row_h);
                        let mut job = spans_job(tokens, &d.spans(i), row_h);
                        job.wrap.break_anywhere = true;
                        find::label_at(
                            ui,
                            tokens,
                            selection_job(ui, tokens, job),
                            cols as f32 * char_w + char_w / 2.0,
                        );
                    });
                },
            );
            if let Some(row) = jump {
                let rect = egui::Rect::from_min_size(
                    egui::pos2(ui.max_rect().left(), origin + line_y(row)),
                    vec2(1.0, row_h),
                );
                ui.scroll_to_rect_animation(
                    rect,
                    Some(egui::Align::Center),
                    egui::style::ScrollAnimation::none(),
                );
            }
            let offset = viewport.min.y.max(0.0);
            top = Some(row_at((offset / row_h) as u32));
            mid = Some(row_at(((offset + view_h / 2.0) / row_h) as u32));
        })
    } else {
        // Only the rows in sight are drawn: Find places the others by the row pitch.
        find::fixed_rows(ui, stride);
        area.show_rows(ui, row_h, d.len(), |ui, range| {
            tight_rows(ui);
            clear_of_bar(ui);
            select_edge_scroll(ui, egui::Vec2b::TRUE);
            let range_end = range.end;
            let stride = row_h + ui.spacing().item_spacing.y;
            keep::rows(ui, range, d.len(), stride, |ui, i| {
                if i >= d.len() {
                    return;
                }
                let line = d.spans(i);
                find::set_segment(ui, i);
                ui.horizontal(|ui| {
                    gutter_label(ui, tokens, d, i, gutter, row_h);
                    find::label(
                        ui,
                        tokens,
                        selection_job(ui, tokens, spans_job(tokens, &line, row_h)),
                        false,
                    );
                    // Scrolled to the end, the longest line stops short of the floating bar.
                    ui.add_space(bar);
                });
            });
            // The floating horizontal bar must not cover the last line.
            if range_end >= d.len() {
                ui.add_space(crate::theme::SCROLL_BAR_WIDE + 4.0);
            }
        })
    };
    if !wrap {
        let offset = output.state.clamped_offset().y;
        let centre = offset + output.inner_rect.height() / 2.0;
        mid = Some((centre / stride.max(1.0)) as usize);
        top = Some(((offset + 1.0) / stride.max(1.0)) as usize);
    }
    if let Some(row) = top {
        // Edit mode opens at the file's line, not the preview's row.
        let line = d.line_of(row.min(d.len().saturating_sub(1)));
        ui.data_mut(|data| data.insert_temp(top_id(pane), PreviewTop::Line(line)));
    }
    if let Some(line) = mid {
        let line = line.min(d.len().saturating_sub(1));
        ui.data_mut(|data| data.insert_temp(mid_id, (line, wrap)));
    }
    remember_top_row(ui, place, row_h, &output);
    remember_scroll(ui, &output);
}

/// Room kept free at a scroll area's right edge, where the vertical scroll bar floats over
/// the content (it allocates no width): the bar and a little air.
pub(super) fn bar_room(ui: &Ui) -> f32 {
    let scroll = &ui.spacing().scroll;
    scroll.allocated_width() + scroll.bar_width + scroll.bar_outer_margin + 6.0
}

/// Clips a scroll area's content short of its right edge by [`bar_room`]: long lines stop
/// before the floating bar instead of running under it. Call inside the area's closure.
pub(super) fn clear_of_bar(ui: &mut Ui) {
    let mut clip = ui.clip_rect();
    clip.max.x = (clip.max.x - bar_room(ui)).max(clip.min.x);
    ui.set_clip_rect(clip);
}

/// Widens a scroll area's content by [`bar_room`]: scrolled fully right, the widest row ends
/// before the floating bar. Call last inside the area's closure.
pub(super) fn pad_for_bar(ui: &mut Ui) {
    let width = ui.min_rect().width() + bar_room(ui);
    ui.allocate_exact_size(vec2(width, 0.0), Sense::hover());
}

/// Where each row of `d` starts, in visual lines, when wrapped at `cols` characters: one more
/// entry than rows, the last being the total. Kept per pane while the text and width stay.
fn wrap_starts(ui: &Ui, pane: PaneId, d: &TextDoc, cols: usize) -> Arc<[u32]> {
    type Key = (usize, usize, usize);
    let id = Id::NULL.with(("pv-wrap-starts", pane));
    let key: Key = (d.text().as_ptr() as usize, d.len(), cols);
    if let Some((k, starts)) = ui.data(|m| m.get_temp::<(Key, Arc<[u32]>)>(id))
        && k == key
    {
        return starts;
    }
    let mut starts = Vec::with_capacity(d.len() + 1);
    let mut at: u32 = 0;
    starts.push(at);
    for i in 0..d.len() {
        at = at.saturating_add(wrapped_lines(d.row_cells(i), cols));
        starts.push(at);
    }
    let starts: Arc<[u32]> = starts.into();
    ui.data_mut(|m| m.insert_temp(id, (key, starts.clone())));
    starts
}

/// Lines a row of `cells` monospace cells takes wrapped at `cols`: at least one.
fn wrapped_lines(cells: usize, cols: usize) -> u32 {
    u32::try_from(cells.div_ceil(cols.max(1)).max(1)).unwrap_or(u32::MAX)
}

/// The line number of `row`, or a continuation mark when the row continues a long line.
fn gutter_label(ui: &mut Ui, tokens: &Tokens, d: &TextDoc, row: usize, width: usize, row_h: f32) {
    let continued = d.is_continued(row);
    let text = if continued {
        format!("{:>width$}", "·")
    } else {
        format!("{:>width$}", d.file_line_of(row) + 1)
    };
    let response = ui.add(
        egui::Label::new(
            RichText::new(text)
                .font(mono(tokens))
                .line_height(Some(row_h))
                .color(tokens.code.gutter),
        )
        .selectable(false),
    );
    if continued {
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, "continued"));
    }
}

/// The offset that puts `line` (fixed rows of `stride`) in the middle of a view `view_h` high.
fn unwrapped_offset(line: usize, stride: f32, view_h: f32) -> f32 {
    ((line as f32 + 0.5) * stride - view_h / 2.0).max(0.0)
}

fn structured(ui: &mut Ui, pane: PaneId, tokens: &Tokens, d: &StructDoc, pretty: bool, wrap: bool) {
    if pretty && let Some(n) = &d.pretty_note {
        ui.label(tokens.muted(n));
    }
    let (doc, reformatted) = match (&d.pretty, pretty) {
        (Ok(p), true) => (p, true),
        _ => (&d.raw, false),
    };
    // Pretty lines are not the file's lines: carry the position over as a fraction.
    let len = doc.line_count().max(1);
    if reformatted {
        ui.data_mut(|data| {
            if let Some((line, lines)) = data.get_temp::<(usize, usize)>(reveal_id(pane)) {
                let mapped = line * len / lines.max(1);
                data.insert_temp(reveal_id(pane), (mapped, len));
            }
        });
    }
    text_view(ui, pane, tokens, doc, wrap);
    if reformatted {
        ui.data_mut(|data| {
            if let Some(PreviewTop::Line(line)) = data.get_temp::<PreviewTop>(top_id(pane)) {
                let fraction = line as f32 / len as f32;
                data.insert_temp(top_id(pane), PreviewTop::Fraction(fraction));
            }
        });
    }
}

#[allow(clippy::too_many_arguments)]
fn image(
    ui: &mut Ui,
    pane: PaneId,
    tokens: &Tokens,
    p: &Arc<Content>,
    img: &ImageDoc,
    zoom: Zoom,
    subject: Option<&fm_vfs::VfsUri>,
    turns: u8,
) -> Option<u32> {
    if img.frames.is_empty() {
        centered(ui, tokens, "No pixels to show");
        return None;
    }
    let ctx = ui.ctx().clone();
    let id = ui.make_persistent_id(("pv-tex", pane));
    // Keyed by the preview itself, kept alive here: a bare address could be reused by the
    // next file's preview, which would then show this image at the new image's size.
    let cached: Option<(Arc<Content>, Vec<egui::TextureHandle>)> = ctx.data_mut(|d| d.get_temp(id));
    let textures = match cached {
        Some((k, t)) if Arc::ptr_eq(&k, p) => t,
        _ => {
            let t: Vec<egui::TextureHandle> = img
                .frames
                .iter()
                .enumerate()
                .map(|(i, (rgba, _))| {
                    let ci = egui::ColorImage::from_rgba_unmultiplied(
                        [img.width as usize, img.height as usize],
                        rgba,
                    );
                    ctx.load_texture(format!("pv-{pane}-{i}"), ci, egui::TextureOptions::LINEAR)
                })
                .collect();
            ctx.data_mut(|d| d.insert_temp(id, (p.clone(), t.clone())));
            t
        }
    };
    crate::frame_cache::touch::<(Arc<Content>, Vec<egui::TextureHandle>)>(&ctx, id);
    let mut frame = 0;
    if textures.len() > 1 {
        let total: u32 = img.frames.iter().map(|f| f.1.max(20)).sum();
        let t = (ctx.input(|i| i.time) * 1000.0) as u64 % u64::from(total.max(1));
        let mut acc = 0u64;
        for (i, f) in img.frames.iter().enumerate() {
            acc += u64::from(f.1.max(20));
            if t < acc {
                frame = i;
                break;
            }
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(33));
    }
    let tex = textures.get(frame)?;
    // A quarter turn shows the picture sideways: its width and height swap.
    let sideways = turns % 2 == 1;
    let (ow, oh) = if sideways {
        (img.original.1, img.original.0)
    } else {
        img.original
    };
    let avail = ui.available_size() - vec2(0.0, 22.0);
    let natural = vec2(ow.max(1) as f32, oh.max(1) as f32);
    // A drawing is rasterized larger than its declared size, so Fit may enlarge it that far.
    let vector = img.format == "svg";
    let most = if vector {
        (img.width as f32 / natural.x).max(1.0)
    } else {
        1.0
    };
    let scale = content_scale(ui)
        * match zoom {
            Zoom::Fit => (avail.x / natural.x)
                .min(avail.y / natural.y)
                .clamp(0.01, most),
            Zoom::Actual => 1.0,
            Zoom::Scale(v) => v,
        };
    // A picture decoded smaller than it is drawn (on screen pixels) would be enlarged and
    // blurry: ask once for a sharper decode, up to what the GPU holds.
    let drawn_px = (natural * scale * ui.ctx().pixels_per_point()).max_elem();
    let downscaled = !vector && img.frames.len() == 1 && (img.width, img.height) != img.original;
    let longest = img.width.max(img.height);
    let gpu = u32::try_from(ui.ctx().input(|i| i.max_texture_side)).unwrap_or(u32::MAX);
    let edge = gpu.min(fm_engine::content_image_cmds::MAX_EDGE);
    // Only when a bigger copy is possible at all: the GPU may not hold more than this one.
    let sharper =
        (downscaled && edge > longest && drawn_px > longest as f32 * 1.02).then_some(edge);
    // Click and drag pans a picture larger than the pane, with the mouse as on a touch screen.
    let output = paged_scroll(ui, ScrollArea::both(), ("pv-img", pane))
        .scroll_source(egui::scroll_area::ScrollSource::ALL)
        .auto_shrink(false)
        .max_height(avail.y)
        .show(ui, |ui| {
            let size = natural * scale;
            let response = if vector {
                let (rect, response) = ui.allocate_exact_size(size, Sense::click());
                let background = ui
                    .data(|d| d.get_temp::<SvgBackground>(svg_background_id()))
                    .unwrap_or_default();
                svg_backdrop(ui, tokens, rect, background);
                egui::Image::new((tex.id(), size)).paint_at(ui, rect);
                response
            } else if turns.is_multiple_of(4) {
                ui.add(egui::Image::new((tex.id(), size)).sense(Sense::click()))
            } else {
                let (rect, response) = ui.allocate_exact_size(size, Sense::click());
                let drawn = if sideways { vec2(size.y, size.x) } else { size };
                egui::Image::new((tex.id(), drawn))
                    .rotate(
                        f32::from(turns % 4) * std::f32::consts::FRAC_PI_2,
                        vec2(0.5, 0.5),
                    )
                    .paint_at(ui, egui::Rect::from_center_size(rect.center(), drawn));
                response
            };
            if let Some(uri) = subject {
                response.context_menu(|ui| crate::context_menu::copy_image_item(ui, uri));
            }
        });
    let pannable = output.content_size.x > output.inner_rect.width() + 0.5
        || output.content_size.y > output.inner_rect.height() + 0.5;
    if pannable && ui.rect_contains_pointer(output.inner_rect) {
        let dragging = ui.input(|i| i.pointer.primary_down());
        ui.ctx().set_cursor_icon(if dragging {
            egui::CursorIcon::Grabbing
        } else {
            egui::CursorIcon::Grab
        });
    }
    remember_scroll(ui, &output);
    ui.label(tokens.muted(format!(
        "{} · {ow}×{oh} · {:.0}%{}",
        img.format,
        scale * 100.0,
        if !vector && (img.width, img.height) != img.original {
            " (preview downscaled)"
        } else {
            ""
        }
    )));
    sharper
}

/// An SVG: the drawing, or why it could not be drawn followed by its source.
fn svg(
    ui: &mut Ui,
    pane: PaneId,
    tokens: &Tokens,
    p: &Arc<Content>,
    d: &SvgDoc,
    zoom: Zoom,
    wrap: bool,
) {
    match &d.image {
        Ok(img) => {
            image(ui, pane, tokens, p, img, zoom, None, 0);
        }
        Err(why) => {
            ui.label(RichText::new(format!("Cannot draw this SVG: {why}")).color(tokens.error));
            structured(ui, pane, tokens, &d.source, false, wrap);
        }
    }
}

/// The chosen background behind an SVG picture or thumbnail.
fn svg_backdrop(ui: &Ui, tokens: &Tokens, rect: egui::Rect, background: SvgBackground) {
    let fill = match background {
        SvgBackground::Checkered => {
            return crate::checkerboard::Checkerboard::new(tokens).paint(ui, rect);
        }
        SvgBackground::White => crate::theme::PICTURE_WHITE,
        SvgBackground::Black => crate::theme::PICTURE_BLACK,
        SvgBackground::Grey => crate::theme::PICTURE_GREY,
    };
    ui.painter().rect_filled(rect, 0.0, fill);
}

fn content_scale(ui: &Ui) -> f32 {
    ui.data(|d| d.get_temp::<f32>(Id::NULL.with("pv-content-scale")))
        .unwrap_or(1.0)
}

fn hex(ui: &mut Ui, tokens: &Tokens, h: &HexDoc) {
    let row_h = line_height(ui, tokens);
    let rows = h.bytes.len().div_ceil(16);
    let spacing = ui.spacing().clone();
    tight_rows(ui);
    let place = ui.make_persistent_id("pv-hex-top");
    let area = paged_scroll(ui, ScrollArea::both(), "pv-hex").auto_shrink(false);
    let output = keep_top_row(ui, area, place, row_h).show_rows(ui, row_h, rows, |ui, range| {
        tight_rows(ui);
        clear_of_bar(ui);
        for r in range {
            let chunk = h
                .bytes
                .get(r * 16..((r + 1) * 16).min(h.bytes.len()))
                .unwrap_or(&[]);
            let hexs: String = (0..16)
                .map(|i| {
                    chunk
                        .get(i)
                        .map_or("   ".to_string(), |b| format!("{b:02x} "))
                })
                .collect();
            let ascii: String = chunk
                .iter()
                .map(|b| {
                    if (0x20..0x7f).contains(b) {
                        *b as char
                    } else {
                        '.'
                    }
                })
                .collect();
            // One line per 16 bytes, however narrow the pane: it scrolls sideways.
            ui.add(
                egui::Label::new(
                    RichText::new(format!("{:08x}  {hexs} {ascii}", r * 16))
                        .font(mono(tokens))
                        .line_height(Some(row_h)),
                )
                .extend(),
            );
        }
        pad_for_bar(ui);
    });
    *ui.spacing_mut() = spacing;
    remember_top_row(ui, place, row_h, &output);
    remember_scroll(ui, &output);
    if (h.bytes.len() as u64) < h.total {
        ui.label(tokens.muted(format!("First {} of {} bytes", h.bytes.len(), h.total)));
    }
}

fn card_rows(ui: &mut Ui, tokens: &Tokens, id: &str, rows: &[(String, String)]) {
    let label_width = (ui.available_width() * 0.3).clamp(80.0, 140.0);
    let value_width = (ui.available_width() - label_width - 16.0).max(20.0);
    egui::Grid::new(id)
        .num_columns(2)
        .min_row_height(tokens.font_size + 4.0)
        .spacing([16.0, 6.0])
        .show(ui, |ui| {
            for (k, v) in rows {
                let height = |text: &str, width| {
                    ui.painter()
                        .layout(
                            text.to_owned(),
                            FontId::proportional(tokens.font_size),
                            tokens.text,
                            width,
                        )
                        .size()
                        .y
                };
                let row_height = height(k, label_width).max(height(v, value_width));
                ui.allocate_ui_with_layout(
                    vec2(label_width, row_height),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.add(egui::Label::new(RichText::new(k).color(tokens.text_muted)).wrap());
                    },
                );
                ui.allocate_ui_with_layout(
                    vec2(value_width, row_height),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.add(egui::Label::new(v).wrap());
                    },
                );
                ui.end_row();
            }
        });
}

fn information(ui: &mut Ui, tokens: &Tokens, title: &str, body: impl FnOnce(&mut Ui)) {
    ui.scope(|ui| {
        crate::dialog_style::apply(ui, tokens);
        ui.spacing_mut().interact_size.y = tokens.font_size + 4.0;
        ui.spacing_mut().item_spacing.y = 6.0;
        egui::Frame::NONE
            .inner_margin(tokens.padding)
            .show(ui, |ui| {
                crate::dialog_style::section_heading(ui, tokens, title);
                body(ui);
            });
    });
}

/// Why a listed device cannot be removed from the app, shown under its volume card.
fn removal_hint(device: &fm_engine::devices::Device) -> Option<String> {
    match &device.removal {
        fm_engine::devices::Removal::Unsupported(reason) => Some(reason.clone()),
        _ => None,
    }
}

fn volume_card(
    ui: &mut Ui,
    tokens: &Tokens,
    device: &fm_engine::devices::Volume,
    removal: Option<&str>,
) {
    use fm_engine::devices::display_label;
    let size =
        |bytes: Option<u64>| bytes.map_or_else(|| "Unavailable".into(), crate::listing::human_size);
    information(ui, tokens, "Volume", |ui| {
        card_rows(
            ui,
            tokens,
            "pv-volume",
            &[
                ("Name".into(), display_label(&device.name)),
                (
                    "Mounted at".into(),
                    display_label(&fm_engine::item_cmds::display_path(&device.mount)),
                ),
                ("Filesystem".into(), display_label(&device.filesystem)),
                ("Capacity".into(), size(device.total)),
                ("Free space".into(), size(device.free)),
            ],
        );
        if let (Some(free), Some(total)) = (device.free, device.total)
            && total > 0
        {
            let used = total.saturating_sub(free);
            ui.add(
                crate::progress_meter::ProgressMeter::of(used, total)
                    .text(format!("{} used", crate::listing::human_size(used))),
            );
        }
        if let Some(reason) = removal {
            crate::dialog_style::hint(ui, tokens, reason);
        }
    });
}

fn meta_card(ui: &mut Ui, tokens: &Tokens, m: &MetaDoc) {
    information(ui, tokens, "File information", |ui| {
        card_rows(ui, tokens, "pv-meta", &m.rows);
        if let Some(h) = &m.hint {
            crate::dialog_style::hint(ui, tokens, h);
        }
    });
}

fn audio_body(
    ui: &mut Ui,
    pane: PaneId,
    tokens: &Tokens,
    model: &Arc<Content>,
    meta: &MetaDoc,
    audio: &fm_engine::content_audio_cmds::AudioState,
    actions: &mut Vec<Action>,
) {
    let output = paged_scroll(ui, ScrollArea::vertical(), ("pv-audio", pane))
        .auto_shrink(false)
        .show(ui, |ui| {
            crate::player_controls::player_row(
                ui,
                tokens,
                Id::NULL.with(("pv-audio-seek", pane)),
                &crate::player_controls::Player {
                    playing: audio.playing,
                    position: audio.position,
                    duration: audio.doc.duration.unwrap_or(0.0),
                    volume: audio.volume,
                    muted: audio.muted,
                    play: "content.audio.play",
                    seek: "content.audio.seek",
                    volume_command: "content.audio.volume",
                    mute: "content.audio.mute",
                },
                actions,
            );
            if let Some(error) = &audio.error {
                ui.colored_label(tokens.error, error);
            }
            ui.horizontal_wrapped(|ui| media_actions(ui, actions))
                .response
                .context_menu(|ui| {
                    if media_actions(ui, actions) {
                        ui.close();
                    }
                });
            if let Some(cover) = &meta.poster {
                image(ui, pane, tokens, model, cover, Zoom::Fit, None, 0);
            }
            meta_card(ui, tokens, meta);
        });
    remember_scroll(ui, &output);
    if audio.playing {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(50));
    }
}

fn media_actions(ui: &mut Ui, actions: &mut Vec<Action>) -> bool {
    let mut chosen = false;
    for (label, command, hint) in [
        (
            "Play in Media",
            "media.play",
            "Insert after the current Media item and play from the Content pane's position.",
        ),
        (
            "Play next",
            "media.play_next",
            "Insert after the current Media item without interrupting playback.",
        ),
        (
            "Add to queue",
            "media.enqueue",
            "Append to the end without interrupting playback.",
        ),
        (
            "Play folder",
            "media.play_folder",
            "Insert this folder's media after the current Media item and play.",
        ),
    ] {
        if ui.button(label).on_hover_text(hint).clicked() {
            actions.push((command, json!({})));
            chosen = true;
        }
    }
    chosen
}

/// A playable video: the newest frame (or the poster before one arrives), a play/seek bar
/// and the metadata rows below.
fn video_body(
    ui: &mut Ui,
    pane: PaneId,
    tokens: &Tokens,
    p: &Arc<Content>,
    m: &MetaDoc,
    v: &fm_engine::video_cmds::VideoState,
    actions: &mut Vec<Action>,
) {
    let ppp = ui.ctx().pixels_per_point();
    let avail = ui.available_size();
    let bucket = fm_engine::video_cmds::width_bucket(avail.x * ppp);
    if v.width != Some(bucket) {
        actions.push(("content.video.fit", json!({ "width": avail.x * ppp })));
    }
    let output = paged_scroll(ui, ScrollArea::both(), ("pv-video", pane))
        .auto_shrink(false)
        .show(ui, |ui| {
            let (boxed, size) = video_box(ui, avail, &v.info);
            // The newest frame. A paused video that has not started shows its poster; one
            // that is starting does not, since the poster is taken ~10 s in and the first
            // frame (at 0:00) would replace it with a different picture a moment later.
            let picture = match &v.frame {
                Some(f) => Some(video_texture(
                    ui.ctx(),
                    Id::NULL.with(("pv-video-tex", pane)),
                    f,
                )),
                None if !v.playing => m
                    .poster
                    .as_ref()
                    .and_then(|poster| poster_texture(ui.ctx(), pane, p, poster)),
                None => None,
            };
            let resp = paint_video_box(ui, tokens, boxed, size, picture, Sense::click());
            if resp.clicked() {
                actions.push(("content.video.play", json!({})));
            }
            let controls_top = ui.cursor().top();
            video_controls(ui, pane, tokens, v, actions);
            ui.horizontal_wrapped(|ui| media_actions(ui, actions))
                .response
                .context_menu(|ui| {
                    if media_actions(ui, actions) {
                        ui.close();
                    }
                });
            let used = ui.cursor().top() - controls_top;
            ui.data_mut(|d| d.insert_temp(controls_height_id(pane), used));
            if let Some(e) = &v.error {
                ui.colored_label(tokens.error, e);
            }
            if let Some(hint) = &v.hint {
                crate::dialog_style::hint(ui, tokens, hint);
            }
            ui.push_id(("pv-video-meta", pane), |ui| meta_card(ui, tokens, m));
        });
    remember_scroll(ui, &output);
    if v.playing {
        crate::media::keep_playing(ui.ctx());
    }
}

/// Share of the pane height the video box takes; the controls always start right below it.
const VIDEO_BOX_SHARE: f32 = 0.75;

/// The video box (full width, three quarters of the pane) and the picture fitted and centred
/// in it. The box depends only on the pane size, never on the file, so switching videos or a
/// poster turning into frames never moves the controls. In a very short pane the box gives
/// up a fixed amount of room so the controls still fit.
fn video_box(ui: &Ui, avail: egui::Vec2, info: &fm_content::VideoInfo) -> (egui::Vec2, egui::Vec2) {
    let height = video_box_height(ui, avail);
    let natural = vec2(info.width.max(1) as f32, info.height.max(1) as f32);
    let fit = (avail.x / natural.x).min(height / natural.y);
    // The Content zoom (Ctrl+Plus/Minus) scales the picture; zoomed past the box, it grows.
    let picture = natural * fit * content_scale(ui);
    (vec2(avail.x.max(picture.x), height.max(picture.y)), picture)
}

fn video_box_height(ui: &Ui, avail: egui::Vec2) -> f32 {
    (avail.y * VIDEO_BOX_SHARE)
        .min(avail.y - controls_estimate(ui))
        .max(64.0)
}

/// A fixed allowance for the controls and media actions under the video box.
fn controls_estimate(ui: &Ui) -> f32 {
    4.0 * ui.spacing().interact_size.y + ui.spacing().item_spacing.y * 6.0
}

/// Height of the controls and media actions as last drawn in `pane`, so the frame before a
/// new video's player exists (and the loading spinner) keeps the information card in place.
fn controls_height_id(pane: PaneId) -> Id {
    Id::NULL.with(("pv-video-controls-h", pane))
}

fn reserve_controls(ui: &mut Ui, pane: PaneId, width: f32) {
    let height = ui
        .data(|d| d.get_temp::<f32>(controls_height_id(pane)))
        .unwrap_or_else(|| controls_estimate(ui));
    // The measured height already holds the spacing that follows the last row.
    ui.allocate_space(vec2(width, (height - ui.spacing().item_spacing.y).max(0.0)));
}

/// Paint `texture` (or an empty box) fitted in the video box; the click response is returned.
fn paint_video_box(
    ui: &mut Ui,
    tokens: &Tokens,
    boxed: egui::Vec2,
    picture: egui::Vec2,
    texture: Option<egui::TextureHandle>,
    sense: Sense,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(boxed, sense);
    let at = egui::Rect::from_center_size(rect.center(), picture);
    match texture {
        Some(tex) => {
            egui::Image::new((tex.id(), picture)).paint_at(ui, at);
        }
        None => {
            ui.painter().rect_filled(at, 0.0, tokens.bg);
        }
    }
    response
}

/// A video whose player is not created yet (the frame between its preview arriving and the
/// engine's next tick, or a background refresh): the player's layout with the poster and the
/// controls' space left empty, so nothing moves when the player appears.
fn pending_video_body(
    ui: &mut Ui,
    pane: PaneId,
    tokens: &Tokens,
    m: &MetaDoc,
    info: &fm_content::VideoInfo,
) {
    let avail = ui.available_size();
    let output = paged_scroll(ui, ScrollArea::both(), ("pv-video", pane))
        .auto_shrink(false)
        .show(ui, |ui| {
            let (boxed, size) = video_box(ui, avail, info);
            // Empty: the player, a frame later, shows the poster only if it stays paused.
            paint_video_box(ui, tokens, boxed, size, None, Sense::hover());
            reserve_controls(ui, pane, avail.x);
            ui.push_id(("pv-video-meta", pane), |ui| meta_card(ui, tokens, m));
        });
    remember_scroll(ui, &output);
    ui.ctx().request_repaint();
}

fn is_video_entry(entry: &fm_vfs::Entry) -> bool {
    fm_content::thumbs::classify(&entry.name) == fm_content::thumbs::ThumbKind::Video
}

/// The poster's first frame as a texture, cached per pane and preview.
fn poster_texture(
    ctx: &egui::Context,
    pane: PaneId,
    p: &Arc<Content>,
    poster: &ImageDoc,
) -> Option<egui::TextureHandle> {
    let (rgba, _) = poster.frames.first()?;
    let id = Id::NULL.with(("pv-video-poster", pane));
    // Keyed by the preview itself (see `image`): a bare address can be reused by the next one.
    if let Some((cached, texture)) =
        ctx.data(|d| d.get_temp::<(Arc<Content>, egui::TextureHandle)>(id))
        && Arc::ptr_eq(&cached, p)
    {
        crate::frame_cache::touch::<(Arc<Content>, egui::TextureHandle)>(ctx, id);
        return Some(texture);
    }
    let image = egui::ColorImage::from_rgba_unmultiplied(
        [poster.width as usize, poster.height as usize],
        rgba,
    );
    let texture = ctx.load_texture("video-poster", image, egui::TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(id, (p.clone(), texture.clone())));
    crate::frame_cache::touch::<(Arc<Content>, egui::TextureHandle)>(ctx, id);
    Some(texture)
}

/// How long a video texture outlives frames that do not draw it (seek, decoder restart).
const VIDEO_TEXTURE_KEEP: std::time::Duration = std::time::Duration::from_secs(5);

fn frame_image(frame: &fm_content::player::Frame) -> egui::ColorImage {
    egui::ColorImage::from_rgba_unmultiplied(
        [frame.width as usize, frame.height as usize],
        &frame.rgba,
    )
}

/// The video picture's texture: one per picture, exactly the frame's size. Same-size frames
/// overwrite it in place; a new size (another video, a resized pane) re-specifies it once.
/// It survives a few seconds without a frame (a seek or decoder restart), so those do not
/// create a new texture either.
pub(crate) fn video_texture(
    ctx: &egui::Context,
    id: Id,
    frame: &Arc<fm_content::player::Frame>,
) -> egui::TextureHandle {
    use fm_engine::diag::{self, Counter};
    let cached =
        ctx.data(|d| d.get_temp::<(Arc<fm_content::player::Frame>, egui::TextureHandle)>(id));
    let size = [frame.width as usize, frame.height as usize];
    let texture = match cached {
        Some((old, texture)) if Arc::ptr_eq(&old, frame) => texture,
        // Same size: overwrite the pixels in place. A full `set` re-specifies the texture every
        // frame, which some drivers (NVIDIA OpenGL with threaded optimization) free late.
        Some((_, mut texture)) if texture.resolution() == size => {
            texture.set_partial([0, 0], frame_image(frame), egui::TextureOptions::LINEAR);
            diag::count(Counter::TexInPlace);
            texture
        }
        Some((_, mut texture)) => {
            let old = texture.resolution();
            texture.set(frame_image(frame), egui::TextureOptions::LINEAR);
            diag::count(Counter::TexResized);
            diag::event("texture", || {
                format!(
                    "video texture re-specified {}x{} -> {}x{}",
                    old[0], old[1], size[0], size[1]
                )
            });
            texture
        }
        None => {
            diag::count(Counter::TexCreated);
            diag::event("texture", || {
                format!("video texture created {}x{}", size[0], size[1])
            });
            ctx.load_texture(
                "video-frame",
                frame_image(frame),
                egui::TextureOptions::LINEAR,
            )
        }
    };
    ctx.data_mut(|d| d.insert_temp(id, (frame.clone(), texture.clone())));
    crate::frame_cache::touch_kept::<(Arc<fm_content::player::Frame>, egui::TextureHandle)>(
        ctx,
        id,
        VIDEO_TEXTURE_KEEP,
        "video texture",
    );
    texture
}

fn video_controls(
    ui: &mut Ui,
    pane: PaneId,
    tokens: &Tokens,
    v: &fm_engine::video_cmds::VideoState,
    actions: &mut Vec<Action>,
) {
    crate::player_controls::player_row(
        ui,
        tokens,
        Id::NULL.with(("pv-video-seek", pane)),
        &crate::player_controls::Player {
            playing: v.playing,
            position: v.pos,
            duration: v.info.duration.max(0.0),
            volume: v.volume,
            muted: v.muted,
            play: "content.video.play",
            seek: "content.video.seek",
            volume_command: "content.video.volume",
            mute: "content.video.mute",
        },
        actions,
    );
}

#[allow(clippy::too_many_arguments)]
fn thumb_toolbar(
    ui: &mut Ui,
    pane: PaneId,
    on: bool,
    size: usize,
    sort: ThumbSort,
    group: bool,
    recursive: bool,
    actions: &mut Vec<Action>,
) {
    let r = ui
        .add(egui::Button::selectable(recursive, "Recursive"))
        .on_hover_text("Include subfolders (also in Preferences)");
    if r.clicked() {
        actions.push(("prefs.content.recursive", json!({ "value": !recursive })));
    }
    ui.separator();
    if ui.add(egui::Button::selectable(on, "Thumbnails")).clicked() {
        actions.push(("content.thumbs.toggle", json!({})));
    }
    if on {
        for (ix, (label, name)) in [("S", "small"), ("M", "medium"), ("L", "large")]
            .into_iter()
            .enumerate()
        {
            let r = ui
                .add(egui::Button::selectable(size == ix, label))
                .on_hover_text(format!("{name} thumbnails"));
            if r.clicked() {
                actions.push(("content.thumbs.size", json!({ "size": name })));
            }
        }
        ui.separator();
        let label_of = |choice: ThumbSort| match choice {
            ThumbSort::Name => "Name",
            ThumbSort::Modified => "Modified",
            ThumbSort::Type => "Type",
        };
        egui::ComboBox::from_id_salt(("pv-thumb-sort", pane))
            .selected_text(format!("Sort: {}", label_of(sort)))
            .show_ui(ui, |ui| {
                for (choice, name) in ThumbSort::ALL {
                    if ui
                        .selectable_label(sort == choice, label_of(choice))
                        .on_hover_text("Order the thumbnails by this property")
                        .clicked()
                    {
                        actions.push(("content.thumbs.sort", json!({ "by": name })));
                    }
                }
            })
            .response
            .on_hover_text("Order of the thumbnails");
        if recursive {
            let r = ui
                .add(egui::Button::selectable(group, "By folder"))
                .on_hover_text("Group files under their subfolder (off: one list of all files)");
            if r.clicked() {
                actions.push(("content.thumbs.group", json!({ "on": !group })));
            }
        }
    }
}

/// Short type label for the tile of a file without a thumbnail.
fn tile_label(entry: &fm_vfs::Entry) -> String {
    if entry.is_dir_like() {
        return "Folder".into();
    }
    match entry.name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && ext.chars().count() <= 5 => ext.to_uppercase(),
        _ => "File".into(),
    }
}

/// Virtualized thumbnail grid for a folder: only the rows on screen are laid out, and the
/// engine is told which window is visible so it decodes just those (plus a screenful around).
#[allow(clippy::too_many_arguments)]
const ARROW_KEYS: egui::EventFilter = egui::EventFilter {
    horizontal_arrows: true,
    vertical_arrows: true,
    tab: false,
    escape: false,
};

/// The thumbnail grid's selection, with the same click rules as the file listing:
/// click selects one, Ctrl toggles, Shift extends from the anchor.
#[derive(Clone, Default)]
struct ThumbSel {
    names: std::collections::BTreeSet<String>,
    anchor: usize,
}

impl ThumbSel {
    fn click(&mut self, items: &[fm_vfs::Entry], index: usize, shift: bool, toggle: bool) {
        let Some(entry) = items.get(index) else {
            return;
        };
        if shift {
            let (lo, hi) = (self.anchor.min(index), self.anchor.max(index));
            self.names = items
                .iter()
                .skip(lo)
                .take(hi - lo + 1)
                .map(|e| e.name.clone())
                .collect();
        } else if toggle {
            if !self.names.remove(&entry.name) {
                self.names.insert(entry.name.clone());
            }
            self.anchor = index;
        } else {
            self.names = std::iter::once(entry.name.clone()).collect();
            self.anchor = index;
        }
    }
}

#[derive(Clone, Copy)]
enum RowKind {
    Header(usize),
    Cells(usize, usize),
}

struct PlanRow {
    top: f32,
    h: f32,
    kind: RowKind,
}

/// Vertical layout of the grid: tile rows, plus a heading row per subfolder when grouped.
struct GridPlan {
    rows: Vec<PlanRow>,
    total: f32,
    /// Indices into `rows` of the tile rows, in order.
    cell_rows: Vec<usize>,
    /// For every item, its position in `cell_rows`.
    pos_of: Vec<usize>,
}

impl GridPlan {
    fn new(
        a: &fm_content::arrange::Arranged,
        cols: usize,
        row_h: &dyn Fn(usize, usize) -> f32,
        head_h: f32,
    ) -> Self {
        let len = a.items.len();
        let mut plan = Self {
            rows: Vec::new(),
            total: 0.0,
            cell_rows: Vec::new(),
            pos_of: vec![0; len],
        };
        let spans: Vec<(Option<usize>, usize, usize)> = if a.groups.is_empty() {
            vec![(None, 0, len)]
        } else {
            a.groups
                .iter()
                .enumerate()
                .map(|(i, g)| {
                    (
                        Some(i),
                        g.start,
                        a.groups.get(i + 1).map_or(len, |n| n.start),
                    )
                })
                .collect()
        };
        for (group, start, end) in spans {
            if let Some(group) = group {
                plan.push(head_h, RowKind::Header(group));
            }
            let mut at = start;
            while at < end {
                let next = (at + cols).min(end);
                plan.cell_rows.push(plan.rows.len());
                for slot in plan.pos_of.iter_mut().take(next).skip(at) {
                    *slot = plan.cell_rows.len() - 1;
                }
                plan.push(row_h(at, next), RowKind::Cells(at, next));
                at = next;
            }
        }
        plan
    }

    fn push(&mut self, h: f32, kind: RowKind) {
        self.rows.push(PlanRow {
            top: self.total,
            h,
            kind,
        });
        self.total += h;
    }

    fn cell_row(&self, index: usize) -> Option<&PlanRow> {
        self.rows
            .get(*self.cell_rows.get(*self.pos_of.get(index)?)?)
    }

    fn top_of(&self, index: usize) -> f32 {
        self.cell_row(index).map_or(0.0, |r| r.top)
    }

    /// Move `rows` tile rows up or down, keeping the column where the target row is long enough.
    fn step_rows(&self, from: usize, rows: isize) -> usize {
        let Some(RowKind::Cells(start, _)) = self.cell_row(from).map(|r| r.kind) else {
            return from;
        };
        let pos = self.pos_of.get(from).copied().unwrap_or(0) as isize;
        let last = self.cell_rows.len().saturating_sub(1) as isize;
        let want = pos + rows;
        // A page key past either end lands on the first or last tile.
        if rows.abs() > 1 && !(0..=last).contains(&want) {
            return if want < 0 {
                0
            } else {
                self.pos_of.len().saturating_sub(1)
            };
        }
        let to = want.clamp(0, last) as usize;
        let target = self
            .cell_rows
            .get(to)
            .and_then(|r| self.rows.get(*r))
            .map(|r| r.kind);
        match target {
            Some(RowKind::Cells(s, e)) => (s + (from - start)).min(e.saturating_sub(1)),
            _ => from,
        }
    }

    fn visible(&self, y0: f32, y1: f32) -> std::ops::Range<usize> {
        let first = self.rows.partition_point(|r| r.top + r.h <= y0);
        let end = self.rows.partition_point(|r| r.top < y1);
        first..end.max(first)
    }

    /// `(first, count)` of the tiles on the visible rows.
    fn window(&self, visible: &std::ops::Range<usize>) -> Option<(usize, usize)> {
        let mut cells = self
            .rows
            .get(visible.clone())?
            .iter()
            .filter_map(|r| match r.kind {
                RowKind::Cells(s, e) => Some((s, e)),
                RowKind::Header(_) => None,
            });
        let (first, mut last) = cells.next()?;
        for (_, e) in cells {
            last = e;
        }
        Some((first, last - first))
    }
}

/// The grid's display order, rebuilt only when the folder document, sort or grouping changes.
fn arranged_for(
    ctx: &egui::Context,
    pane: PaneId,
    d: &DirDoc,
    sort: ThumbSort,
    group: bool,
) -> Arc<fm_content::arrange::Arranged> {
    let key = (
        d.items.as_ptr() as usize,
        d.items.len(),
        d.files,
        d.bytes,
        d.recursive,
        sort,
        group,
    );
    let id = Id::NULL.with(("pv-thumb-arranged", pane));
    type Cached = (
        (usize, usize, usize, u64, bool, ThumbSort, bool),
        Arc<fm_content::arrange::Arranged>,
    );
    crate::frame_cache::touch::<Cached>(ctx, id);
    if let Some((k, a)) = ctx.data(|dt| dt.get_temp::<Cached>(id))
        && k == key
    {
        return a;
    }
    let a = Arc::new(fm_content::arrange::arrange(d, sort, group));
    ctx.data_mut(|dt| dt.insert_temp(id, (key, a.clone())));
    a
}

#[allow(clippy::too_many_arguments)]
fn thumb_grid(
    ui: &mut Ui,
    s: &Session,
    pane: PaneId,
    tokens: &Tokens,
    d: &DirDoc,
    size: usize,
    sort: ThumbSort,
    group: bool,
    full_names: bool,
    asked: Option<(usize, usize)>,
    actions: &mut Vec<Action>,
    open: &mut Option<fm_vfs::VfsUri>,
    dir: Option<fm_vfs::VfsUri>,
    published: &mut Option<fm_engine::file_cmds::GridSelection>,
) {
    use fm_content::thumbs::EDGES;
    use fm_engine::thumbs::ThumbState;

    let arranged = arranged_for(ui.ctx(), pane, d, sort, group);
    let items = &arranged.items;
    if items.is_empty() {
        centered(ui, tokens, "(empty folder)");
        return;
    }
    let edge = EDGES.get(size).copied().unwrap_or(EDGES[0]);
    let gap = tokens.padding;
    let line_h = ui.fonts_mut(|f| f.row_height(&tokens.font()));
    let width = ui.available_width();
    let cell = (edge as f32 * content_scale(ui)).min((width - gap).max(32.0));
    // The interface font is monospace, so the wrapped height of every name follows from its
    // length; each tile row is as tall as its own longest name.
    let per_row = if full_names {
        let char_w = ui
            .fonts_mut(|f| f.glyph_width(&tokens.font(), 'M'))
            .max(1.0);
        (((cell - 2.0 * gap) / char_w).floor() as usize).max(1)
    } else {
        usize::MAX
    };
    let max_label_rows = if full_names { 8 } else { 1 };
    let lines_of = |e: &fm_vfs::Entry| {
        if full_names {
            fm_content::arrange::base_name(&e.name)
                .chars()
                .count()
                .div_ceil(per_row)
                .clamp(1, max_label_rows)
        } else {
            1
        }
    };
    let cols = (((width + gap) / (cell + gap)).floor() as usize).max(1);
    let one_row_h = cell + line_h + gap * 2.0;
    let head_h = line_h + 2.0 + gap * 5.5;
    let row_height = |first: usize, last: usize| {
        let rows = items
            .get(first..last)
            .map_or(1, |r| r.iter().map(&lines_of).max().unwrap_or(1));
        cell + line_h * rows as f32 + gap * 2.0
    };
    let plan = GridPlan::new(&arranged, cols, &row_height, head_h);

    let ctx = ui.ctx().clone();
    let cache_id = Id::NULL.with(("pv-thumb-tex", pane));
    type Cache =
        std::collections::HashMap<usize, (Arc<fm_content::thumbs::Thumb>, egui::TextureHandle)>;
    let mut cache: Cache = ctx.data_mut(|dt| dt.get_temp(cache_id)).unwrap_or_default();
    let mut used: Cache = Cache::new();
    let mut waiting = false;
    let mut window = None;

    // Keyboard cursor: only active once a cell was clicked (grid focus).
    let grid_id = Id::NULL.with(("pv-thumb-grid", pane));
    let state_id = Id::NULL.with(("pv-thumb-state", pane));
    let (mut cursor, mut offset, view_h): (usize, f32, f32) = ctx
        .data_mut(|dt| dt.get_temp(state_id))
        .unwrap_or((0, 0.0, 0.0));
    let count = items.len();
    // A grid that was not drawn last frame (just toggled on, or a new folder) takes the focus
    // with the cursor on the first item, so the keys work immediately.
    let pass = ctx.cumulative_pass_nr();
    let shown_id = Id::NULL.with(("pv-thumb-shown", pane));
    let want_id = Id::NULL.with(("pv-thumb-want-focus", pane));
    let last_shown: Option<u64> = ctx.data(|dt| dt.get_temp(shown_id));
    let sel_id = Id::NULL.with(("pv-thumb-sel", pane));
    let mut sel: ThumbSel = ctx.data_mut(|dt| dt.get_temp(sel_id)).unwrap_or_default();
    if last_shown.is_none_or(|n| pass.saturating_sub(n) > 2) {
        cursor = 0;
        offset = 0.0;
        sel = ThumbSel::default();
        ctx.data_mut(|dt| dt.insert_temp(want_id, true));
    }
    // Keep asking until egui reports the focus (the first pass of a window may be discarded).
    // A Content pane following another pane's cursor (e.g. landing on a folder) must not steal the
    // keyboard from that pane, so the grid only claims focus when its own pane is focused.
    // A dialog such as Preferences owns the keyboard: the grid lets go until it closes.
    let pane_focused = s.layout.focused() == pane && !crate::dialog_style::dialog_open(ui.ctx());
    let want = ctx.data(|dt| dt.get_temp::<bool>(want_id)).unwrap_or(false);
    if pane_focused {
        if ctx.memory(|m| m.has_focus(grid_id)) {
            ctx.data_mut(|dt| dt.insert_temp(want_id, false));
        } else if want || ctx.memory(|m| m.focused().is_none()) {
            ctx.memory_mut(|m| m.request_focus(grid_id));
        }
    }
    ctx.data_mut(|dt| dt.insert_temp(shown_id, pass));
    cursor = cursor.min(count - 1);
    let mut scroll_to = None;
    // Registering the widget keeps egui from dropping focus as "disappeared".
    ui.interact(ui.max_rect(), grid_id, Sense::focusable_noninteractive());
    let active = ctx.memory_mut(|m| {
        let mut on = m.has_focus(grid_id);
        if on && !pane_focused {
            m.surrender_focus(grid_id);
            on = false;
        }
        if on {
            m.set_focus_lock_filter(grid_id, ARROW_KEYS);
        }
        on
    });
    ctx.data_mut(|dt| dt.insert_temp(Id::NULL.with("pv-grid-active"), active));
    if active {
        let page_rows = ((view_h / one_row_h).floor() as usize)
            .saturating_sub(1)
            .max(1);
        let step = |from: usize, rows: isize| plan.step_rows(from, rows);
        let mut target = cursor;
        ui.input_mut(|i| {
            use egui::{Key, Modifiers};
            if i.consume_key(Modifiers::COMMAND, Key::A) {
                sel.names = items.iter().map(|e| e.name.clone()).collect();
            }
            if i.consume_key(Modifiers::NONE, Key::Enter)
                && let Some(entry) = items.get(cursor)
            {
                *open = Some(entry.uri.clone());
            }
            // Shift variants extend the selection; the movement itself is the same.
            let mut key =
                |k| i.consume_key(Modifiers::SHIFT, k) | i.consume_key(Modifiers::NONE, k);
            if key(Key::ArrowLeft) {
                target = target.saturating_sub(1);
            }
            if key(Key::ArrowRight) {
                target = (target + 1).min(count - 1);
            }
            if key(Key::ArrowUp) {
                target = step(target, -1);
            }
            if key(Key::ArrowDown) {
                target = step(target, 1);
            }
            if key(Key::PageUp) {
                target = step(target, -(page_rows as isize));
            }
            if key(Key::PageDown) {
                target = step(target, page_rows as isize);
            }
            if key(Key::Home) {
                target = 0;
            }
            if key(Key::End) {
                target = count - 1;
            }
        });
        if target != cursor {
            cursor = target;
            sel.click(items, cursor, ui.input(|i| i.modifiers.shift), false);
            // Minimal scroll: only move when the cursor row leaves the viewport.
            let top = plan.top_of(cursor);
            let bottom = top + plan.cell_row(cursor).map_or(one_row_h, |r| r.h) - gap;
            if top < offset {
                scroll_to = Some(top);
            } else if bottom > offset + view_h {
                scroll_to = Some(bottom - view_h);
            }
        }
    }

    let mut area = ScrollArea::vertical()
        .id_salt(("pv-thumbs", pane))
        .auto_shrink(false);
    if let Some(y) = scroll_to {
        area = area.vertical_scroll_offset(y.max(0.0));
    }
    let out = area.show_viewport(ui, |ui, viewport| {
        let origin = ui.cursor().min;
        ui.allocate_space(vec2(width, plan.total));
        let visible = plan.visible(viewport.min.y, viewport.max.y);
        window = plan.window(&visible);
        for row_ix in visible {
            let Some(row) = plan.rows.get(row_ix) else {
                break;
            };
            let (first, last) = match row.kind {
                RowKind::Header(group) => {
                    if let Some(g) = arranged.groups.get(group) {
                        let end = arranged
                            .groups
                            .get(group + 1)
                            .map_or(items.len(), |next| next.start);
                        let title = if g.folder.is_empty() {
                            "This folder".to_string()
                        } else {
                            g.folder.clone()
                        };
                        // A filled band with an accent edge, after some air above, so a
                        // new folder reads as a section break rather than another caption.
                        let band = egui::Rect::from_min_size(
                            origin + vec2(0.0, row.top + gap * 3.5),
                            vec2(width, head_h - gap * 4.0),
                        );
                        let painter = ui.painter();
                        painter.rect_filled(band, tokens.corner_radius, tokens.hover_bg);
                        painter.rect_filled(
                            egui::Rect::from_min_size(band.min, vec2(4.0, band.height())),
                            tokens.corner_radius,
                            tokens.accent,
                        );
                        let title_pos = band.left_center() + vec2(gap * 2.0, 0.0);
                        let title_rect = painter.text(
                            title_pos,
                            egui::Align2::LEFT_CENTER,
                            title,
                            tokens.font(),
                            tokens.text,
                        );
                        painter.text(
                            title_rect.right_center() + vec2(gap, 0.0),
                            egui::Align2::LEFT_CENTER,
                            format!("{} files", end - g.start),
                            tokens.font(),
                            tokens.text_muted,
                        );
                    }
                    continue;
                }
                RowKind::Cells(first, last) => (first, last),
            };
            for index in first..last {
                let Some(entry) = items.get(index) else {
                    break;
                };
                let col = index - first;
                let rect = egui::Rect::from_min_size(
                    origin + vec2(col as f32 * (cell + gap), row.top),
                    vec2(cell, row.h - gap),
                );
                let resp = ui.interact(
                    rect,
                    Id::NULL.with(("pv-thumb-cell", pane, index)),
                    Sense::click_and_drag(),
                );
                if resp.drag_started() {
                    if !sel.names.contains(&entry.name) {
                        cursor = index;
                        sel.click(items, index, false, false);
                    }
                    let sources: Vec<_> = items
                        .iter()
                        .filter(|e| sel.names.contains(&e.name))
                        .map(|e| e.uri.clone())
                        .collect();
                    resp.dnd_set_drag_payload(crate::dnd::DragPayload {
                        sources,
                        origin: pane,
                    });
                }
                if resp.clicked() || resp.secondary_clicked() {
                    cursor = index;
                    let m = ui.input(|i| i.modifiers);
                    if resp.clicked() {
                        sel.click(items, index, m.shift, m.command);
                    } else if !sel.names.contains(&entry.name) {
                        sel.click(items, index, false, false);
                    }
                    ctx.memory_mut(|m| {
                        m.request_focus(grid_id);
                        m.set_focus_lock_filter(grid_id, ARROW_KEYS);
                    });
                }
                if resp.double_clicked() {
                    *open = Some(entry.uri.clone());
                }
                crate::context_menu::attach(&resp, s, &entry.uri, open);
                let focused = ctx.memory(|m| m.has_focus(grid_id));
                if sel.names.contains(&entry.name) {
                    ui.painter()
                        .rect_filled(rect, tokens.corner_radius, tokens.selection_bg);
                } else if resp.hovered() {
                    ui.painter()
                        .rect_filled(rect, tokens.corner_radius, tokens.hover_bg);
                }
                if focused && index == cursor {
                    ui.painter().rect_stroke(
                        rect,
                        tokens.corner_radius,
                        egui::Stroke::new(tokens.border_width.max(1.5), tokens.accent),
                        egui::StrokeKind::Inside,
                    );
                }
                let art = egui::Rect::from_min_size(rect.min, vec2(cell, cell));
                match s.thumbs.get(entry, edge) {
                    ThumbState::Ready(t) => {
                        let key = Arc::as_ptr(&t) as usize;
                        let (_, tex) = cache.remove(&key).unwrap_or_else(|| {
                            let ci = egui::ColorImage::from_rgba_unmultiplied(
                                [t.width as usize, t.height as usize],
                                &t.rgba,
                            );
                            let tex = ctx.load_texture(
                                format!("pv-thumb-{pane}-{key}"),
                                ci,
                                egui::TextureOptions::LINEAR,
                            );
                            (t.clone(), tex)
                        });
                        let natural = vec2(t.width as f32, t.height as f32);
                        let fit = cell / edge as f32;
                        let draw = natural * fit;
                        let at = egui::Rect::from_center_size(art.center(), draw);
                        if fm_content::thumbs::classify(&entry.name)
                            == fm_content::thumbs::ThumbKind::Svg
                        {
                            svg_backdrop(ui, tokens, at, s.prefs.svg_background);
                        }
                        egui::Image::new((tex.id(), draw)).paint_at(ui, at);
                        used.insert(key, (t, tex));
                    }
                    state => {
                        waiting |= matches!(state, ThumbState::Pending);
                        let inner = art.shrink(gap);
                        ui.painter().rect_stroke(
                            inner,
                            tokens.corner_radius,
                            egui::Stroke::new(tokens.border_width, tokens.border),
                            egui::StrokeKind::Inside,
                        );
                        if matches!(state, ThumbState::Pending) {
                            ui.painter().text(
                                inner.center(),
                                egui::Align2::CENTER_CENTER,
                                "…",
                                tokens.font(),
                                tokens.text_muted,
                            );
                        } else {
                            let kind = if entry.is_dir_like() {
                                crate::filetype::Kind::Folder
                            } else {
                                crate::filetype::kind_of_name(&entry.name)
                            };
                            let colour = tokens.kind.of(kind);
                            let size = (inner.width().min(inner.height()) * 0.6).max(12.0);
                            let label = tile_label(entry);
                            let up = if label == "Folder" { 0.0 } else { size * 0.14 };
                            crate::filetype::paint(
                                ui.painter(),
                                kind,
                                inner.center() - vec2(0.0, up),
                                size,
                                colour,
                            );
                            if label != "Folder" && inner.height() >= 56.0 {
                                ui.painter().text(
                                    egui::pos2(inner.center().x, inner.bottom() - 6.0),
                                    egui::Align2::CENTER_BOTTOM,
                                    label,
                                    tokens.font(),
                                    tokens.text_muted,
                                );
                            }
                        }
                    }
                }
                let mut job = LayoutJob::simple(
                    fm_content::arrange::base_name(&entry.name).to_string(),
                    tokens.font(),
                    tokens.text,
                    (cell - 2.0 * gap).max(16.0),
                );
                job.wrap.max_rows = max_label_rows;
                job.wrap.break_anywhere = true;
                job.halign = egui::Align::Center;
                let galley = ui.fonts_mut(|f| f.layout_job(job));
                let pos = egui::pos2(
                    rect.center().x - galley.rect.center().x,
                    rect.min.y + cell + 1.0,
                );
                ui.painter().galley(pos, galley, tokens.text);
                resp.on_hover_text(&entry.name);
            }
        }
    });
    offset = out.state.clamped_offset().y;
    ctx.data_mut(|dt| dt.insert_temp(state_id, (cursor, offset, out.inner_rect.height())));
    if let Some(dir) = dir {
        *published = Some(fm_engine::file_cmds::GridSelection {
            pane,
            dir,
            items: items
                .iter()
                .filter(|e| sel.names.contains(&e.name))
                .map(|e| e.uri.clone())
                .collect(),
        });
    }
    ctx.data_mut(|dt| dt.insert_temp(sel_id, sel));
    ctx.data_mut(|dt| dt.insert_temp(cache_id, used));
    crate::frame_cache::touch::<Cache>(&ctx, cache_id);
    if waiting {
        ctx.request_repaint_after(std::time::Duration::from_millis(100));
    }
    if let Some(w) = window
        && asked != Some(w)
    {
        actions.push((
            "content.thumbs.visible",
            json!({ "first": w.0, "count": w.1 }),
        ));
    }
    if d.items_truncated {
        ui.label(tokens.muted(format!("Showing the first {} entries", items.len())));
    }
}

const SUBDIRS_SHOWN: usize = 12;

/// Returns `true` when the Subfolders section's Scan again button (shown when `rescan`) was
/// clicked.
fn dir_card(ui: &mut Ui, tokens: &Tokens, d: &DirDoc, rescan: bool) -> bool {
    let mut clicked = false;
    information(ui, tokens, "Folder summary", |ui| {
        clicked = dir_details(ui, tokens, d, rescan && d.recursive && !d.scanning);
    });
    clicked
}

fn dir_details(ui: &mut Ui, tokens: &Tokens, d: &DirDoc, rescan: bool) -> bool {
    let mut clicked = false;
    let mut rows = vec![
        ("Files".to_string(), d.files.to_string()),
        ("Folders".to_string(), d.dirs.to_string()),
        ("Other".to_string(), d.other.to_string()),
        (
            "Total size".to_string(),
            format!(
                "{} ({} bytes)",
                crate::listing::human_size(d.bytes),
                d.bytes
            ),
        ),
    ];
    if d.files > 0 {
        rows.push((
            "Average file".to_string(),
            crate::listing::human_size(d.bytes / d.files as u64),
        ));
    }
    if let Some((name, size)) = &d.largest {
        rows.push((
            "Largest".to_string(),
            format!("{name} ({})", crate::listing::human_size(*size)),
        ));
    }
    if d.hidden > 0 {
        rows.push(("Hidden".to_string(), d.hidden.to_string()));
    }
    if let Some((name, _)) = &d.newest {
        rows.push(("Newest".to_string(), name.clone()));
    }
    if let Some((name, _)) = &d.oldest {
        rows.push(("Oldest".to_string(), name.clone()));
    }
    if d.recursive {
        rows.push(("Scope".to_string(), "all subfolders".to_string()));
    }
    card_rows(ui, tokens, "pv-dir", &rows);
    let mut subdirs: Vec<(&String, &(usize, u64))> = d.subdirs.iter().collect();
    subdirs.sort_by(|a, b| b.1.1.cmp(&a.1.1).then(a.0.cmp(b.0)));
    let more = subdirs.len().saturating_sub(SUBDIRS_SHOWN);
    if !subdirs.is_empty() || rescan {
        ui.add_space(tokens.padding);
        if rescan {
            clicked = crate::dialog_style::section_heading_button(
                ui,
                tokens,
                "Subfolders",
                crate::tool_icons::Icon::Reload,
                "Scan again",
                "Scan this folder and its subfolders again. Slow scans are kept and shown \
                 again without scanning until you scan again.",
            )
            .clicked();
        } else {
            crate::dialog_style::section_heading(ui, tokens, "Subfolders");
        }
        let width = ui.available_width();
        let size_width = tokens.font_size * 5.5;
        let count_width = tokens.font_size * 3.0;
        let name_width = (width - size_width - count_width - 24.0).max(20.0);
        if subdirs.is_empty() {
            crate::dialog_style::hint(ui, tokens, "No subfolders");
        }
        if !subdirs.is_empty() {
            egui::Grid::new("pv-subdirs")
                .num_columns(3)
                .min_row_height(tokens.font_size + 4.0)
                .spacing([12.0, 5.0])
                .show(ui, |ui| {
                    for (title, width) in [
                        ("Name", name_width),
                        ("Size", size_width),
                        ("Files", count_width),
                    ] {
                        ui.allocate_ui_with_layout(
                            vec2(width, tokens.font_size + 4.0),
                            egui::Layout::top_down(egui::Align::Min),
                            |ui| {
                                ui.label(RichText::new(title).color(tokens.text_muted));
                            },
                        );
                    }
                    ui.end_row();
                    for (name, (count, bytes)) in subdirs.into_iter().take(SUBDIRS_SHOWN) {
                        ui.allocate_ui_with_layout(
                            vec2(name_width, tokens.font_size + 4.0),
                            egui::Layout::top_down(egui::Align::Min),
                            |ui| {
                                // Drives in This PC read `C:`, not `C:/`.
                                let drive = d
                                    .items
                                    .iter()
                                    .any(|e| &e.name == name && e.uri.is_drive_root());
                                let shown = if drive {
                                    name.to_string()
                                } else {
                                    format!("{name}/")
                                };
                                ui.add(egui::Label::new(shown).truncate())
                                    .on_hover_text(name);
                            },
                        );
                        ui.label(crate::listing::human_size(*bytes));
                        ui.label(count.to_string());
                        ui.end_row();
                    }
                });
        }
        if more > 0 {
            crate::dialog_style::hint(ui, tokens, format!("and {more} more folders"));
        }
    }
    if d.unreadable > 0 {
        ui.label(
            RichText::new(format!("{} folder(s) could not be read", d.unreadable))
                .color(tokens.warning),
        );
    }
    if let Some(at) = d.scanned_at {
        let when = crate::listing::format_mtime(at);
        let text = if d.outdated {
            format!("Scanned at {when}; changed since the scan")
        } else {
            format!("Scanned at {when}")
        };
        if d.outdated {
            ui.label(RichText::new(text).color(tokens.warning));
        } else {
            crate::dialog_style::hint(ui, tokens, text);
        }
    }
    if d.other_filesystems > 0 {
        crate::dialog_style::hint(
            ui,
            tokens,
            format!(
                "{} folder(s) on other filesystems not counted",
                d.other_filesystems
            ),
        );
    }
    if d.scanning {
        ui.horizontal(|ui| {
            ui.add(crate::spinner::Spinner::new());
            crate::dialog_style::hint(ui, tokens, "Still scanning; totals so far");
        });
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(500));
    }
    if d.truncated {
        let why = if d.recursive {
            "The scan stopped early; totals only cover the folders listed before that"
        } else {
            "Only the first entries were counted"
        };
        crate::dialog_style::hint(ui, tokens, why);
    }
    clicked
}

// ---- log mode ----

fn log_toolbar(ui: &mut Ui, pane: PaneId, v: &LogView, actions: &mut Vec<Action>) {
    let id = Id::NULL.with(("pv-logui", pane));
    let mut st: LogUi = ui.data_mut(|d| d.get_temp(id)).unwrap_or_default();
    st.query.clone_from(&v.filter.query);
    st.regex = v.filter.regex;
    let before = st.clone();

    if !v.sources.is_empty() {
        let response = egui::ComboBox::from_id_salt(("pv-log-order", pane))
            .selected_text(if v.chronological {
                "Chronological"
            } else {
                "Concatenate"
            })
            .show_ui(ui, |ui| {
                for (label, mode, on) in [
                    ("Concatenate", "concatenate", !v.chronological),
                    ("Chronological", "chronological", v.chronological),
                ] {
                    if ui
                        .selectable_label(on, label)
                        .on_hover_text("Choose how the selected logs are combined")
                        .clicked()
                    {
                        actions.push(("content.log.order", json!({ "mode": mode })));
                    }
                }
            })
            .response;
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::ComboBox, response.enabled(), "Content order")
        });
        response.on_hover_text("Concatenate in file-pane order, or merge by timestamp (unknown times last). Filename gutter is not copied.");
    }
    let current = v.filter.min_level.map_or("All", Level::label);
    let severity = egui::ComboBox::from_id_salt(("pv-level", pane))
        .selected_text(current)
        .width(70.0)
        .show_ui(ui, |ui| {
            if ui
                .selectable_label(v.filter.min_level.is_none(), "All")
                .on_hover_text("Show records of every severity")
                .clicked()
            {
                actions.push(("content.log.level", json!({ "level": null })));
            }
            for l in Level::ALL {
                if ui
                    .selectable_label(v.filter.min_level == Some(l), l.label())
                    .on_hover_text("Show this severity and anything more severe")
                    .clicked()
                {
                    actions.push((
                        "content.log.level",
                        json!({ "level": l.label().to_lowercase() }),
                    ));
                }
            }
        })
        .response;
    severity.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::ComboBox, severity.enabled(), "Minimum severity")
    });
    severity.on_hover_ui(|ui| {
        log_filter_help(ui, "Minimum severity", |ui| {
            ui.label("Show the selected level and anything more severe.");
            ui.label(RichText::new("Warning shows Warning, Error and Critical.").strong());
            ui.add_space(4.0);
            ui.label("All shows every severity.");
            ui.label("Unrecognised levels count as Info.");
            ui.add_space(4.0);
            ui.label("Low to high:");
            ui.label("Debug < Info < Notice < Warning < Error < Critical");
        });
    });
    let query_response = ui.add(
        egui::TextEdit::singleline(&mut st.query)
            .id(Id::NULL.with(("pv-log-query", pane)))
            .hint_text("Search")
            .desired_width(120.0),
    )
    .on_hover_text(
        "Search loaded records across the selected files. Enable .* to use a regular expression.",
    );
    query_response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Search log records")
    });
    if ui
        .data_mut(|d| d.remove_temp::<bool>(Id::NULL.with(("pv-log-request-focus", pane))))
        .unwrap_or(false)
    {
        query_response.request_focus();
    }
    ui.checkbox(&mut st.regex, ".*").on_hover_ui(|ui| {
        log_filter_help(ui, "Regular-expression search", |ui| {
            ui.label("On: search using patterns.");
            ui.label("Off: search for literal text.");
            ui.add_space(4.0);
            ui.label(RichText::new("Example: error|warning").strong());
            ui.label("Matches either \"error\" or \"warning\".");
        });
    });
    if st.query != before.query || st.regex != before.regex {
        actions.push((
            "content.log.search",
            json!({ "query": st.query, "regex": st.regex }),
        ));
    }
    if kit::button(
        ui,
        Glyph::Search,
        "Time",
        "Choose a quick range or custom From and To dates and times (UTC).",
    )
    .clicked()
    {
        st.time = Some(time::TimePicker::new(v));
    }

    let (can_follow, access, more) = match v.doc.try_read() {
        Ok(d) => (
            v.sources.is_empty() && d.can_follow(),
            d.format.is_access(),
            d.more_before,
        ),
        Err(_) => (false, false, false),
    };
    if !v.sources.is_empty() {
        if kit::button_enabled(
            ui,
            !v.is_busy(),
            Glyph::Refresh,
            "Refresh",
            "Reload the selected files with their latest changes, keeping filters, ordering and display settings. Disabled while a preview operation is running.",
        )
        .clicked()
        {
            actions.push(("content.reload", json!({})));
        }
    } else if ui
        .add_enabled(can_follow, egui::Button::selectable(v.follow, "Live tail"))
        .on_hover_ui(|ui| {
            log_filter_help(ui, "Live tail", |ui| {
                ui.label("Checks file size on a background worker, including over SFTP and SMB.");
                ui.label("Unchanged: no file content downloaded. Growth: reads only appended bytes from the last offset.");
                ui.add_space(4.0);
                ui.label("Opening loads a small header and the configured tail window, not the whole file by default.");
                ui.label("Markers survive normal appends. If the file shrinks, its tail reloads and markers reset. Same-size replacements are not detected.");
                ui.add_space(4.0);
                ui.label("Set the polling interval and initial tail size in Preferences > Content.");
                ui.label("Scrolling up pauses live tail.");
            });
        })
        .on_disabled_hover_text("This log cannot be followed")
        .clicked()
    {
        actions.push(("content.log.follow", json!({})));
    }
    if access
        && ui
            .selectable_label(v.columns, "Columns")
            .on_hover_text("Show access-log fields in columns instead of raw record text.")
            .clicked()
    {
        actions.push(("content.log.columns", json!({})));
    }
    if ui
        .selectable_label(v.expand_all, "Expand")
        .on_hover_ui(|ui| {
            log_filter_help(ui, "Expand log records", |ui| {
                ui.label("Show every line of multiline records, including stack traces.");
                ui.add_space(4.0);
                ui.label("Turn off to collapse records to their first line.");
            });
        })
        .clicked()
    {
        actions.push((
            "content.log.fold",
            json!({ "mode": if v.expand_all { "collapse" } else { "expand" } }),
        ));
    }
    if kit::button(
        ui,
        Glyph::Plus,
        "Mark",
        "Set a marker below the last record (Ctrl+Shift+M)",
    )
    .clicked()
    {
        actions.push(("content.log.mark", json!({})));
    }
    if more
        && kit::button_enabled(
            ui,
            v.sources.is_empty() || v.window_bytes < fm_engine::content_multi::MAX_WINDOW,
            Glyph::Up,
            "Load earlier",
            "Load an older bounded chunk of records from the selected files. Disabled once the maximum preview window is loaded.",
        )
        .clicked()
    {
        actions.push(("content.log.earlier", json!({})));
    }
    let clear_help = if v.filter.is_empty() {
        "No active filters to clear."
    } else {
        "Clear all filters: reset severity, search, regex and time bounds. Ordering and display options stay unchanged."
    };
    let clear = kit::button_enabled(ui, !v.filter.is_empty(), Glyph::Reset, "Clear", clear_help);
    if clear.clicked() {
        st.query.clear();
        st.regex = false;
        st.time = None;
        actions.push(("content.log.clear_filters", json!({})));
    }
    ui.data_mut(|d| d.insert_temp(id, st));
}

fn log_filter_help(ui: &mut Ui, title: &str, body: impl FnOnce(&mut Ui)) {
    ui.set_max_width(360.0);
    let size = egui::TextStyle::Body.resolve(ui.style()).size;
    ui.style_mut().override_font_id = Some(FontId::proportional(size));
    ui.vertical(|ui| {
        ui.label(RichText::new(title).strong());
        ui.separator();
        body(ui);
        ui.add_space(4.0);
        ui.label("Only the preview changes, not the file.");
    });
}

fn log_body(ui: &mut Ui, pane: PaneId, tokens: &Tokens, v: &LogView, actions: &mut Vec<Action>) {
    let Ok(doc) = v.doc.try_read() else {
        centered(ui, tokens, "Updating…");
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(50));
        return;
    };
    let total = doc.records.len();
    let shown = v.filtered.as_ref().map_or(total, |f| f.len());
    let mut status = format!("{} · {shown} of {total} records", doc.format.label());
    if doc.gz {
        status.push_str(" · gzip");
    }
    if let Some(n) = &doc.note {
        status.push_str(&format!(" · {n}"));
    }
    ui.label(tokens.muted(status));
    if v.sources.iter().any(|source| source.note.is_some()) {
        ui.collapsing("Source details", |ui| {
            for source in &v.sources {
                if let Some(note) = &source.note {
                    ui.label(tokens.muted(format!("{}: {note}", source.entry.name)));
                }
            }
        });
        for source in &v.sources {
            if let Some(note) = &source.note
                && note.starts_with("Cannot preview:")
            {
                ui.label(
                    RichText::new(format!("{}: {note}", source.entry.name)).color(tokens.error),
                );
            }
        }
    }
    if let Some(e) = &v.filter_error {
        ui.label(RichText::new(e).color(tokens.error));
    }

    let columns = v.columns && doc.format.is_access();
    let folding = v.expand_all || !v.expanded.is_empty();
    let record_at = |i: usize| -> Option<usize> {
        match &v.filtered {
            Some(f) => f.get(i).map(|x| *x as usize),
            None => Some(i),
        }
    };
    let rows: Option<Vec<(usize, usize)>> = folding.then(|| {
        let mut end = 0usize;
        (0..shown)
            .filter_map(record_at)
            .map(|r| {
                let lines = doc.records.get(r).map_or(1, |rec| {
                    if v.expand_all || v.expanded.contains(&v.record_key(r, rec)) {
                        rec.text.lines().count().max(1)
                    } else {
                        1
                    }
                });
                end = end.saturating_add(lines);
                (r, end)
            })
            .collect()
    });
    let body_rows = rows
        .as_ref()
        .map_or(shown, |rows| rows.last().map_or(0, |(_, end)| *end));
    let end_mark = doc.marks.contains(&(doc.base + total as i64));
    let count = body_rows + usize::from(end_mark);
    let row_h = line_height(ui, tokens);
    tight_rows(ui);

    let area = ScrollArea::both().auto_shrink(false).stick_to_bottom(true);
    let place = Id::NULL.with(("pv-log-top", pane));
    let area = paged_scroll(ui, area, ("pv-log", pane));
    let area = keep_top_row(ui, area, place, row_h);
    let out = area.show_rows(ui, row_h, count, |ui, range| {
        clear_of_bar(ui);
        let stride = row_h + ui.spacing().item_spacing.y;
        keep::rows(ui, range, count, stride, |ui, i| {
            if i >= body_rows {
                marker_row(ui, tokens, &doc, doc.marks.len(), row_h);
                return;
            }
            let (r, line) = match &rows {
                Some(rows) => {
                    let index = rows.partition_point(|(_, end)| *end <= i);
                    let Some((r, _)) = rows.get(index) else {
                        return;
                    };
                    let start = index
                        .checked_sub(1)
                        .and_then(|index| rows.get(index))
                        .map_or(0, |(_, end)| *end);
                    (*r, i - start)
                }
                None => match record_at(i) {
                    Some(r) => (r, 0),
                    None => return,
                },
            };
            let Some(rec) = doc.records.get(r) else {
                return;
            };
            if line == 0
                && let Some(n) = doc.marks.iter().position(|m| *m == doc.base + r as i64)
            {
                marker_rule(ui, tokens, n + 1, row_h);
            }
            let source = v.record_source(r);
            log_row(
                ui,
                tokens,
                &doc,
                v,
                rec,
                v.record_key(r, rec),
                source.map(|s| &s.entry),
                line,
                columns,
                row_h,
                actions,
            );
        });
        pad_for_bar(ui);
    });
    remember_top_row(ui, place, row_h, &out);
    remember_scroll(ui, &out);
    if v.follow
        && (ui
            .data(|d| d.get_temp::<bool>(Id::NULL.with("pv-page-used")))
            .unwrap_or(false)
            || (out
                .inner_rect
                .contains(ui.input(|i| i.pointer.hover_pos()).unwrap_or_default())
                && ui.input(|i| i.smooth_scroll_delta.y > 0.0)))
    {
        actions.push(("content.log.follow", json!({ "on": false })));
    }
    if v.follow {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(250));
    }
}

/// A rule with a label, drawn over the top edge of the next row.
fn marker_rule(ui: &mut Ui, tokens: &Tokens, n: usize, row_h: f32) {
    let rect = egui::Rect::from_min_size(
        ui.cursor().min,
        vec2(ui.available_width().max(900.0), row_h),
    );
    let p = ui.painter_at(rect);
    p.hline(
        rect.x_range(),
        rect.top() + 1.0,
        egui::Stroke::new(2.0, tokens.accent),
    );
    p.text(
        rect.left_top() + vec2(4.0, 2.0),
        egui::Align2::LEFT_TOP,
        format!("marker {n}"),
        FontId::proportional(9.0),
        tokens.accent_text,
    );
}

/// A marker with no record after it yet.
fn marker_row(ui: &mut Ui, tokens: &Tokens, doc: &LogDoc, n: usize, row_h: f32) {
    let _ = doc;
    marker_rule(ui, tokens, n, row_h);
    ui.allocate_exact_size(vec2(ui.available_width().max(900.0), row_h), Sense::hover());
}

#[allow(clippy::too_many_arguments)]
fn log_row(
    ui: &mut Ui,
    tokens: &Tokens,
    doc: &LogDoc,
    v: &LogView,
    rec: &LogRecord,
    record_key: u64,
    source: Option<&fm_vfs::Entry>,
    line: usize,
    columns: bool,
    row_h: f32,
    actions: &mut Vec<Action>,
) {
    let font = mono(tokens);
    let color = if rec.orphan {
        tokens.text_muted
    } else {
        tokens.level(rec.level)
    };
    let folded = !v.expand_all && !v.expanded.contains(&record_key);
    let extra = rec.extra_lines();

    let text = rec.text.lines().nth(line).unwrap_or("");
    ui.horizontal(|ui| {
        tight_rows(ui);
        // The fold button must not make its row taller than the others.
        ui.spacing_mut().button_padding.y = 0.0;
        if let Some(source) = source {
            ui.add_sized(
                vec2(200.0, row_h),
                egui::Label::new(
                    RichText::new(&source.name)
                        .font(font.clone())
                        .color(tokens.text_muted)
                        .line_height(Some(row_h)),
                )
                .truncate()
                .halign(egui::Align::LEFT)
                .selectable(false),
            )
            .on_hover_text(fm_engine::item_cmds::display_path(&source.uri));
        }
        if line == 0 && extra > 0 {
            if ui
                .add_sized(
                    vec2(18.0, row_h),
                    egui::Button::new(if folded { ">" } else { "v" }).frame(false),
                )
                .on_hover_text(if folded {
                    "Show every line of this record"
                } else {
                    "Collapse this record to its first line"
                })
                .clicked()
            {
                actions.push(("content.log.fold", json!({ "record": record_key })));
            }
        } else {
            ui.add_space(18.0);
        }
        if columns && doc.format.is_access() && rec.fields.len() >= 6 {
            for (i, field) in rec.fields.iter().take(6).enumerate() {
                ui.add_sized(
                    vec2(if i == 3 { 300.0 } else { 110.0 }, row_h),
                    egui::Label::new(
                        RichText::new(field)
                            .font(font.clone())
                            .color(color)
                            .line_height(Some(row_h)),
                    )
                    .truncate(),
                );
            }
        } else {
            keep::label(
                ui,
                egui::Label::new(
                    RichText::new(text)
                        .font(font.clone())
                        .line_height(Some(row_h))
                        .color(if line > 0 { tokens.text_muted } else { color }),
                )
                .extend(),
            );
        }
        if line == 0 && folded && extra > 0 {
            ui.add(
                egui::Label::new(
                    RichText::new(format!("+{extra} lines"))
                        .font(font)
                        .color(tokens.text_muted)
                        .line_height(Some(row_h)),
                )
                .selectable(false),
            );
        }
    });
}

/// True while a thumbnail grid owns the keyboard, so the file listing must not also act on keys.
pub fn grid_has_keyboard(ctx: &egui::Context) -> bool {
    ctx.data(|dt| dt.get_temp::<bool>(Id::NULL.with("pv-grid-active")))
        .unwrap_or(false)
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use fm_layout::PaneKind;

    /// Capability `text-editor`: the preview opens at the line Edit mode closed at, and
    /// reports its top line so Edit mode opens there, with and without wrapping.
    #[test]
    fn the_text_preview_opens_at_a_revealed_line_and_reports_its_top_line() {
        let doc = TextDoc::from_lines(
            (0..300)
                .map(|n| {
                    vec![Span {
                        text: format!("line {n}"),
                        class: fm_content::highlight::Class::Plain,
                    }]
                })
                .collect(),
            "text",
            false,
            0,
        );
        let tokens = Tokens::dark();
        for wrap in [false, true] {
            let mut harness = egui_kittest::Harness::builder()
                .with_size(vec2(500.0, 300.0))
                .build_ui(|ui| text_view(ui, 1, &tokens, &doc, wrap));
            harness.run();
            let top =
                |h: &egui_kittest::Harness| h.ctx.data(|d| d.get_temp::<PreviewTop>(top_id(1)));
            assert_eq!(top(&harness), Some(PreviewTop::Line(0)), "wrap {wrap}");
            harness
                .ctx
                .data_mut(|d| d.insert_temp(reveal_id(1), (150usize, 300usize)));
            harness.run();
            harness.run();
            assert_eq!(top(&harness), Some(PreviewTop::Line(150)), "wrap {wrap}");
            assert!(
                harness
                    .ctx
                    .data(|d| d.get_temp::<(usize, usize)>(reveal_id(1)))
                    .is_none(),
                "a reveal is used once"
            );
        }
    }

    /// Capability `theming`: another line spacing leaves the line at the top of the view there.
    #[test]
    fn another_line_spacing_keeps_the_top_line_in_place() {
        let text: String = (0..6000).map(|n| format!("line {n}\n")).collect();
        let plain = |line: &str| {
            vec![Span {
                text: line.to_owned(),
                class: fm_content::highlight::Class::Plain,
            }]
        };
        let doc = TextDoc::from_lines(text.lines().map(plain).collect(), "text", false, 0);
        for wrap in [false, true] {
            let spacing = std::rc::Rc::new(std::cell::Cell::new(1.3));
            let shared = spacing.clone();
            let mut harness = egui_kittest::Harness::builder()
                .with_size(vec2(500.0, 300.0))
                .build_ui(|ui| {
                    let mut tokens = Tokens::dark();
                    tokens.line_spacing = shared.get();
                    text_view(ui, 1, &tokens, &doc, wrap);
                });
            harness.run();
            // The last one is near the end: the taller content is needed to get there.
            for line in [5000usize, 5970] {
                harness
                    .ctx
                    .data_mut(|d| d.insert_temp(reveal_id(1), (line, 6000usize)));
                harness.run();
                for next in [2.0, 1.0, 1.7, 1.3] {
                    spacing.set(next);
                    harness.run_steps(4);
                    let top = harness.ctx.data(|d| d.get_temp::<PreviewTop>(top_id(1)));
                    assert_eq!(top, Some(PreviewTop::Line(line)), "wrap {wrap}, {next}");
                }
            }
        }
    }

    /// The same for Markdown, whose blocks do not all grow alike.
    #[test]
    fn another_line_spacing_keeps_the_markdown_text_at_the_top() {
        let source: String = (0..200)
            .map(|n| format!("## Part {n}\n\nSome text of part {n}.\n\n```\na\nb\n```\n\n"))
            .collect();
        let doc = fm_content::markdown::MdDoc {
            blocks: fm_content::markdown::parse(&source),
            source: TextDoc::from_lines(Vec::new(), "markdown", false, 0),
            truncated: false,
            total_bytes: source.len() as u64,
        };
        let spacing = std::rc::Rc::new(std::cell::Cell::new(1.3));
        let shared = spacing.clone();
        let mut harness = egui_kittest::Harness::builder()
            .with_size(vec2(500.0, 300.0))
            .build_ui(|ui| {
                let mut tokens = Tokens::dark();
                tokens.line_spacing = shared.get();
                let (mut link, mut want) = (None, markdown::MdWants::default());
                let inputs = markdown::MdInputs::default();
                markdown::show(ui, 1, &tokens, &doc, true, &mut link, inputs, &mut want);
            });
        harness.run_steps(4);
        harness
            .ctx
            .data_mut(|d| d.insert_temp(reveal_id(1), (100usize, 200usize)));
        harness.run_steps(4);
        let first_part = |h: &egui_kittest::Harness| -> Option<String> {
            let mut parts: Vec<(f32, String)> = Vec::new();
            for shape in &h.output().shapes {
                if let egui::Shape::Text(t) = &shape.shape
                    && t.galley.text().starts_with("Part ")
                    && t.pos.y >= -4.0
                {
                    parts.push((t.pos.y, t.galley.text().to_owned()));
                }
            }
            parts.sort_by(|a, b| a.0.total_cmp(&b.0));
            parts.into_iter().next().map(|(_, text)| text)
        };
        let before = first_part(&harness).expect("a heading in view");
        for next in [2.0, 1.0, 1.3] {
            spacing.set(next);
            harness.run_steps(4);
            assert_eq!(first_part(&harness).as_ref(), Some(&before), "{next}");
        }
    }

    /// Capability `content-pane`: a kept folder scan says when it was made, that it changed
    /// since and what it left out, and its Scan again button works with mouse and keyboard.
    #[test]
    fn a_kept_folder_scan_says_its_age_and_offers_to_scan_again() {
        use egui_kittest::kittest::Queryable;

        let fs = fm_testkit::MemFs::new();
        fs.mkdirs_str("/d/sub").expect("dirs");
        let root = fm_vfs::Vfs::stat(&fs, &VfsUri::parse("/d").expect("uri"));
        let mut doc = fm_content::dir::summarize(
            &fs,
            &root.expect("stat"),
            &fm_content::Limits::default(),
            true,
        )
        .expect("summary");
        doc.scanned_at = Some(std::time::SystemTime::now());
        doc.other_filesystems = 2;
        for tokens in [Tokens::dark(), Tokens::light()] {
            let mut h = egui_kittest::Harness::builder()
                .with_size(vec2(420.0, 600.0))
                .build_ui_state(
                    |ui, (doc, rescan, clicks): &mut (DirDoc, bool, usize)| {
                        if dir_card(ui, &tokens, doc, *rescan) {
                            *clicks += 1;
                        }
                    },
                    (doc.clone(), true, 0),
                );
            h.run();
            h.get_by_label_contains("Scanned at ");
            assert!(
                h.query_by_label_contains("changed since the scan")
                    .is_none()
            );
            h.get_by_label("2 folder(s) on other filesystems not counted");
            h.get_by_role_and_label(egui::accesskit::Role::Button, "Scan again")
                .click();
            h.run();
            assert_eq!(h.state().2, 1, "a click scans again");
            h.get_by_label("Scan again").focus();
            h.run();
            h.key_press(egui::Key::Enter);
            h.run();
            assert_eq!(h.state().2, 2, "so does Enter");

            h.state_mut().0.outdated = true;
            h.run();
            h.get_by_label_contains("changed since the scan");

            h.state_mut().0.scanning = true;
            h.step();
            assert!(h.query_by_label("Scan again").is_none(), "still scanning");
            h.state_mut().0.scanning = false;
            h.state_mut().1 = false;
            h.run();
            assert!(h.query_by_label("Scan again").is_none(), "nothing to renew");
        }
    }

    #[test]
    fn toggling_wrap_keeps_the_middle_line_in_the_middle() {
        let long = format!("start {}", "word ".repeat(60));
        let doc = TextDoc::from_lines(
            (0..300)
                .map(|_| {
                    vec![Span {
                        text: long.clone(),
                        class: fm_content::highlight::Class::Plain,
                    }]
                })
                .collect(),
            "text",
            false,
            0,
        );
        let tokens = Tokens::dark();
        let wrap = std::cell::Cell::new(false);
        let mut harness = egui_kittest::Harness::builder()
            .with_size(vec2(500.0, 300.0))
            .build_ui(|ui| text_view(ui, 1, &tokens, &doc, wrap.get()));
        harness.run_steps(2);
        harness.hover_at(egui::pos2(200.0, 150.0));
        harness.event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: vec2(0.0, -2500.0),
            modifiers: egui::Modifiers::NONE,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
        });
        harness.run_steps(20);
        let mid = |h: &egui_kittest::Harness<'_>| {
            h.ctx
                .data(|d| d.get_temp::<(usize, bool)>(Id::NULL.with(("pv-text-mid", 1u64))))
                .map(|(line, _)| line)
                .unwrap_or_default()
        };
        let before = mid(&harness);
        assert!(before > 50, "scrolled into the file: {before}");
        for on in [true, false] {
            wrap.set(on);
            harness.run_steps(3);
            let now = mid(&harness);
            assert!(
                now.abs_diff(before) <= 1,
                "wrap {on}: middle {now}, was {before}"
            );
        }
    }

    /// A file of one 13 MB line (no line break) scrolls when wrapped, all the way down.
    #[test]
    fn a_wrapped_single_line_file_scrolls() {
        let line = "{\"sku\": \"1358633\", \"name\": \"Gallagher S200\"}, ".repeat(260_000);
        let doc = fm_content::text::make_doc_owned(
            line,
            "json",
            &fm_content::Limits::default(),
            false,
            0,
        );
        let tokens = Tokens::dark();
        let mut harness = egui_kittest::Harness::builder()
            .with_size(vec2(700.0, 400.0))
            .build_ui(|ui| text_view(ui, 1, &tokens, &doc, true));
        harness.run_steps(2);
        let offset = |h: &egui_kittest::Harness<'_>| {
            let id = h.ctx.data(|d| d.get_temp::<Id>(Id::NULL.with("probe")));
            let _ = id;
            h.ctx
                .data(|d| d.get_temp::<(usize, bool)>(Id::NULL.with(("pv-text-mid", 1u64))))
                .map(|(row, _)| row)
                .unwrap_or_default()
        };
        let before = offset(&harness);
        for _ in 0..5 {
            harness.hover_at(egui::pos2(300.0, 200.0));
            harness.event(egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: vec2(0.0, -20_000.0),
                modifiers: egui::Modifiers::NONE,
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
            });
            harness.run_steps(3);
        }
        let after = offset(&harness);
        assert!(after > before, "row in the middle: {before} -> {after}");
    }

    /// Wrapped, only the rows in sight are laid out: a 50 000-line file costs a screenful,
    /// and its scroll height still counts every wrapped line.
    #[test]
    fn wrapped_text_lays_out_only_the_rows_in_sight() {
        let lines: Vec<Vec<Span>> = (0..50_000)
            .map(|i| {
                vec![Span {
                    text: format!(
                        "row {i} {}",
                        "word ".repeat(if i % 2 == 0 { 30 } else { 1 })
                    ),
                    class: fm_content::highlight::Class::Plain,
                }]
            })
            .collect();
        let doc = TextDoc::from_lines(lines, "text", false, 0);
        let tokens = Tokens::dark();
        let mut harness = egui_kittest::Harness::builder()
            .with_size(vec2(500.0, 300.0))
            .build_ui(|ui| text_view(ui, 1, &tokens, &doc, true));
        harness.run_steps(2);
        let shown = harness
            .output()
            .shapes
            .iter()
            .filter(|c| matches!(&c.shape, egui::Shape::Text(t) if t.galley.job.text.starts_with("row ")))
            .count();
        assert!(shown > 3 && shown < 40, "rows laid out: {shown}");
        let starts = harness
            .ctx
            .data(|d| {
                d.get_temp::<((usize, usize, usize), Arc<[u32]>)>(
                    Id::NULL.with(("pv-wrap-starts", 1u64)),
                )
            })
            .map(|(_, s)| s)
            .expect("wrap index");
        let total = starts.last().copied().unwrap_or_default() as usize;
        assert!(
            total > 50_000 + 20_000,
            "long rows take more than one line: {total}"
        );
    }

    #[test]
    fn selecting_past_the_right_edge_keeps_scrolling_while_the_mouse_is_still() {
        let long = format!("start {} THE-END", "word ".repeat(150));
        let doc = TextDoc::from_lines(
            (0..5)
                .map(|_| {
                    vec![Span {
                        text: long.clone(),
                        class: fm_content::highlight::Class::Plain,
                    }]
                })
                .collect(),
            "text",
            false,
            0,
        );
        let tokens = Tokens::dark();
        let scroll_id = std::cell::Cell::new(Id::NULL);
        let mut harness = egui_kittest::Harness::builder()
            .with_size(vec2(500.0, 300.0))
            .build_ui(|ui| {
                scroll_id.set(ui.make_persistent_id(egui::IdSalt::new(("pv-text", 1u64))));
                text_view(ui, 1, &tokens, &doc, false);
            });
        harness.run_steps(2);
        let offset = |h: &egui_kittest::Harness<'_>| {
            egui::scroll_area::State::load(&h.ctx, scroll_id.get())
                .map(|s| s.clamped_offset())
                .unwrap_or_default()
        };
        let start = egui::pos2(80.0, 20.0);
        harness.event(egui::Event::PointerMoved(start));
        harness.event(egui::Event::PointerButton {
            pos: start,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        });
        harness.run();
        // Drag past the right edge, then hold the mouse still there.
        for x in [150.0, 300.0, 450.0, 520.0] {
            harness.event(egui::Event::PointerMoved(egui::pos2(x, 20.0)));
            harness.step();
        }
        let at_edge = offset(&harness).x;
        for _ in 0..60 {
            harness.step();
        }
        let later = offset(&harness).x;
        assert!(
            later > at_edge + 100.0,
            "the view keeps scrolling right while the pointer waits past the edge: {at_edge} → {later}"
        );
        harness.event(egui::Event::PointerButton {
            pos: egui::pos2(520.0, 20.0),
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        });
        harness.run_steps(2);
        let after_release = offset(&harness).x;
        for _ in 0..10 {
            harness.step();
        }
        assert_eq!(
            offset(&harness).x,
            after_release,
            "stops when the button is let go"
        );
    }

    #[test]
    fn dragging_a_picture_larger_than_the_pane_pans_it() {
        let (w, h) = (1600u32, 1200u32);
        let doc = ImageDoc {
            width: w,
            height: h,
            frames: vec![(vec![128; (w * h * 4) as usize], 0)],
            original: (w, h),
            format: "png",
        };
        let content = Arc::new(Content::Image(doc.clone()));
        let tokens = Tokens::dark();
        let scroll_id = std::cell::Cell::new(Id::NULL);
        let mut harness = egui_kittest::Harness::builder()
            .with_size(vec2(600.0, 400.0))
            .build_ui(|ui| {
                scroll_id.set(ui.make_persistent_id(egui::IdSalt::new(("pv-img", 1u64))));
                let _ = image(ui, 1, &tokens, &content, &doc, Zoom::Actual, None, 0);
            });
        harness.run_steps(2);
        let offset = |h: &egui_kittest::Harness<'_>| {
            egui::scroll_area::State::load(&h.ctx, scroll_id.get())
                .map(|s| s.clamped_offset())
                .unwrap_or_default()
        };
        assert_eq!(offset(&harness), egui::Vec2::ZERO);
        let start = egui::pos2(400.0, 250.0);
        harness.event(egui::Event::PointerMoved(start));
        harness.event(egui::Event::PointerButton {
            pos: start,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        });
        harness.run();
        for step in 1..=10 {
            harness.event(egui::Event::PointerMoved(
                start - vec2(20.0 * step as f32, 15.0 * step as f32),
            ));
            harness.run();
        }
        let end = start - vec2(200.0, 150.0);
        harness.event(egui::Event::PointerButton {
            pos: end,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        });
        harness.run_steps(2);
        let moved = offset(&harness);
        // Dragging up-left shows more of the picture's lower right, like moving a photo.
        assert!(
            moved.x > 150.0 && moved.y > 100.0,
            "the picture follows the pointer: {moved:?}"
        );
    }

    #[test]
    fn a_downscaled_picture_asks_for_a_sharper_one_only_when_drawn_larger() {
        let doc = |w: u32, h: u32, original: (u32, u32)| ImageDoc {
            width: w,
            height: h,
            frames: vec![(vec![128; (w * h * 4) as usize], 0)],
            original,
            format: "jpeg",
        };
        let tokens = Tokens::dark();
        let ask = |zoom: Zoom, d: ImageDoc| {
            let content = Arc::new(Content::Image(d.clone()));
            let wanted = std::cell::Cell::new(None);
            let mut harness = egui_kittest::Harness::builder()
                .with_size(vec2(800.0, 600.0))
                .build_ui(|ui| {
                    wanted.set(image(ui, 1, &tokens, &content, &d, zoom, None, 0));
                });
            harness.run_steps(2);
            let gpu = harness.ctx.input(|i| i.max_texture_side) as u32;
            drop(harness);
            (wanted.get(), gpu)
        };
        // A 2000×1000 photo kept as a 1024×512 copy (the harness GPU holds 2048 px).
        let small = doc(1024, 512, (2000, 1000));
        let (wanted, gpu) = ask(Zoom::Actual, small.clone());
        assert_eq!(
            wanted,
            Some(gpu.min(fm_engine::content_image_cmds::MAX_EDGE)),
            "100% draws 2000 px from a 1024 px copy"
        );
        assert!(ask(Zoom::Scale(3.0), small.clone()).0.is_some());
        assert_eq!(ask(Zoom::Fit, small).0, None, "Fit in 800 px needs no more");
        let full = doc(2000, 1000, (2000, 1000));
        assert_eq!(ask(Zoom::Actual, full).0, None, "already full size");
        // Already as large as the GPU allows: nothing better to ask for.
        let capped = doc(gpu, gpu / 2, (gpu * 2, gpu));
        assert_eq!(ask(Zoom::Actual, capped).0, None);
    }

    #[test]
    fn video_frames_of_the_same_size_reuse_one_gpu_texture() {
        let frame = |seq: u64, width: u32, height: u32| {
            Arc::new(fm_content::player::Frame::new(
                width,
                height,
                vec![seq as u8; (width * height * 4) as usize],
                seq,
            ))
        };
        let ctx = egui::Context::default();
        let id = Id::NULL.with("video-texture-test");
        // (pixels, size): a new texture only for the first frame and a size change.
        let mut deltas = Vec::new();
        for (seq, (w, h)) in [(64, 36), (64, 36), (64, 36), (32, 18), (32, 18)]
            .into_iter()
            .enumerate()
        {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                let _texture = video_texture(ui.ctx(), id, &frame(seq as u64, w, h));
            });
            deltas.push(
                out.textures_delta
                    .set
                    .values()
                    .flat_map(|deltas| deltas.iter().map(|delta| delta.pos.is_none()))
                    .collect::<Vec<_>>(),
            );
            out.textures_delta.clear();
        }
        let full: Vec<bool> = deltas.iter().map(|d| d.contains(&true)).collect();
        assert_eq!(full, [true, false, false, true, false], "{deltas:?}");
        assert!(deltas.iter().all(|d| d.len() <= 2), "{deltas:?}");
    }

    #[test]
    fn a_video_texture_survives_frames_without_a_picture() {
        let frame = |seq: u64, width: u32, height: u32| {
            Arc::new(fm_content::player::Frame::new(
                width,
                height,
                vec![seq as u8; (width * height * 4) as usize],
                seq,
            ))
        };
        let ctx = egui::Context::default();
        let id = Id::NULL.with("reused-video-texture-test");
        let sizes = [(64, 36), (64, 36), (32, 18), (32, 18)];
        let mut full = Vec::new();
        for (seq, (w, h)) in sizes.into_iter().enumerate() {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                let texture = video_texture(ui.ctx(), id, &frame(seq as u64, w, h));
                // Always exactly the frame's size: drawn whole, nothing unused.
                assert_eq!(texture.resolution(), [w as usize, h as usize]);
                crate::frame_cache::sweep(ui.ctx());
            });
            let deltas: Vec<_> = out.textures_delta.set.values().flatten().collect();
            full.push(deltas.iter().any(|d| d.pos.is_none()));
            out.textures_delta.clear();
        }
        assert_eq!(full, [true, false, true, false]);
        // A seek or restart: frames are drawn without the picture for a moment.
        for _ in 0..10 {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                crate::frame_cache::sweep(ui.ctx());
            });
            assert!(
                out.textures_delta.free.is_empty(),
                "texture freed during the gap"
            );
            out.textures_delta.clear();
        }
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            let _ = video_texture(ui.ctx(), id, &frame(99, 32, 18));
        });
        assert!(
            out.textures_delta
                .set
                .values()
                .flatten()
                .all(|d| d.pos.is_some()),
            "the same texture is used after the gap"
        );
        out.textures_delta.clear();
    }

    #[test]
    fn content_add_button_targets_its_own_media_without_interrupting_it() {
        use egui_kittest::{Harness, kittest::Queryable};
        for video in [false, true] {
            let mut s = Session::new().expect("session");
            s.dispatch("pane.kind.set", &json!({"kind": "content"}))
                .expect("content");
            let pane = s.layout.focused();
            s.poll();
            s.slot_fixture(pane)
                .body(Body::Static(Arc::new(Content::Meta(MetaDoc {
                    rows: Vec::new(),
                    hint: None,
                    poster: None,
                    video: video.then(|| fm_content::VideoInfo {
                        path: "/music/content.mkv".into(),
                        range: None,
                        width: 320,
                        height: 180,
                        fps: 25.0,
                        duration: 120.0,
                        audio: None,
                        audio_delay: 0.0,
                        tracks: Default::default(),
                    }),
                    audio: (!video).then(|| fm_content::audio::AudioDoc {
                        path: "/music/content.mp3".into(),
                        duration: Some(120.0),
                    }),
                }))));
            s.poll();
            s.slot_fixture(pane).playing_at(42.0);
            let mut harness = Harness::builder()
                .with_size(vec2(640.0, 360.0))
                .build_ui_state(
                    move |ui, s| {
                        show(ui, s, pane, &Tokens::dark());
                    },
                    s,
                );
            harness.run();
            harness.get_by_label("Add to queue").click();
            harness.run();
            assert_eq!(harness.state().media.queue.items().len(), 1);
            assert_eq!(
                harness.state().media.queue.items()[0].file_name(),
                Some(if video { "content.mkv" } else { "content.mp3" })
            );
            let slot = harness.state().content_slot(pane).expect("slot");
            if let Some(video) = slot.video() {
                assert!(video.playing);
                assert_eq!(video.pos, 42.0);
            } else {
                let audio = slot.audio().expect("audio");
                assert!(audio.playing);
                assert_eq!(audio.position, 42.0);
            }
        }
    }

    /// The pin dispatches `pane.content.source` with the pane it shows, then "focus".
    #[test]
    fn the_pin_pins_what_is_shown_and_unpins_again() {
        use egui_kittest::{Harness, kittest::Queryable};
        let mut s = Session::new().expect("session");
        let files = s.layout.focused();
        s.dispatch("pane.split.horizontal", &Value::Null)
            .expect("split");
        let pane = s.layout.focused();
        assert_ne!(pane, files);
        s.dispatch("pane.kind.set", &json!({"kind": "content"}))
            .expect("content");
        s.poll();
        let mut harness = Harness::builder()
            .with_size(vec2(400.0, 300.0))
            .build_ui_state(
                move |ui, (s, actions): &mut (Session, Vec<Action>)| {
                    pin_toggle(ui, s, pane, actions);
                },
                (s, Vec::new()),
            );
        harness.run();
        harness
            .query_by_label_contains("Follows focus, now Files:")
            .expect("named after what it shows")
            .click();
        harness.run();
        let pin = (
            "pane.content.source",
            json!({ "source": files, "pane": pane }),
        );
        assert!(harness.state().1.contains(&pin), "{:?}", harness.state().1);
        let state = harness.state_mut();
        state.0.dispatch(pin.0, &pin.1).expect("pin");
        state.1.clear();
        harness.run();
        harness
            .query_by_label_contains("Pinned to Files:")
            .expect("pinned")
            .click();
        harness.run();
        assert!(
            harness.state().1.contains(&(
                "pane.content.source",
                json!({ "source": "focus", "pane": pane })
            )),
            "{:?}",
            harness.state().1
        );
    }

    #[test]
    fn subject_label_names_files_folders_and_remote_paths() {
        use fm_vfs::{Entry, EntryKind};
        for (uri, kind, name) in [
            ("/home/alice/notes.txt", EntryKind::File, "notes.txt"),
            ("/home/alice/photos", EntryKind::Dir, "photos"),
            (
                "sftp://alice@server/home/alice/notes.txt",
                EntryKind::File,
                "notes.txt",
            ),
            ("smb://server/share/photos", EntryKind::Dir, "photos"),
        ] {
            let mut entry = Entry::new(VfsUri::parse(uri).expect("uri"), kind);
            let path = fm_engine::item_cmds::display_path(&entry.uri);
            assert_eq!(subject_label(&entry), (name.to_string(), path));
            // The current folder is named after itself.
            entry.name = ".".into();
            assert_eq!(subject_label(&entry).0, name);
        }
        // A root has no name of its own: its path stands in.
        let mut root = Entry::new(VfsUri::parse("/").expect("uri"), EntryKind::Dir);
        root.name = ".".into();
        let (name, path) = subject_label(&root);
        assert_eq!(name, path);
        assert!(!name.is_empty());
    }

    #[test]
    fn thumb_selection_follows_the_listing_click_rules() {
        use fm_vfs::{Entry, EntryKind, VfsUri};
        let items: Vec<Entry> = ["a", "b", "c", "d", "e"]
            .iter()
            .map(|n| {
                let uri = VfsUri::parse(&format!("/t/{n}")).expect("uri");
                let mut e = Entry::new(uri, EntryKind::File);
                e.name = (*n).to_string();
                e
            })
            .collect();
        let names = |s: &ThumbSel| s.names.iter().cloned().collect::<Vec<_>>().join("");
        let mut s = ThumbSel::default();
        s.click(&items, 1, false, false);
        assert_eq!(names(&s), "b");
        s.click(&items, 3, false, true);
        assert_eq!(names(&s), "bd");
        s.click(&items, 3, false, true);
        assert_eq!(names(&s), "b");
        s.click(&items, 4, true, false);
        assert_eq!(names(&s), "de");
        s.click(&items, 9, false, false);
        assert_eq!(names(&s), "de");
    }
    use fm_vfs::VfsUri;
    use std::time::{Duration, Instant};

    const PNG: &[u8] = &[
        0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 0x0d, 0x49, 0x48, 0x44, 0x52, 0,
        0, 0, 1, 0, 0, 0, 1, 8, 6, 0, 0, 0, 0x1f, 0x15, 0xc4, 0x89, 0, 0, 0, 0x0d, 0x49, 0x44,
        0x41, 0x54, 0x78, 0x9c, 0x63, 0x60, 0, 0, 0, 2, 0, 1, 0xe2, 0x21, 0xbc, 0x33, 0, 0, 0, 0,
        0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
    ];

    const GOOD_PNG: &[u8] = &[
        0x89, 0x50, 0x4e, 0x47, 0xd, 0xa, 0x1a, 0xa, 0x0, 0x0, 0x0, 0xd, 0x49, 0x48, 0x44, 0x52,
        0x0, 0x0, 0x0, 0x1, 0x0, 0x0, 0x0, 0x1, 0x8, 0x6, 0x0, 0x0, 0x0, 0x1f, 0x15, 0xc4, 0x89,
        0x0, 0x0, 0x0, 0xd, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0x60, 0x64, 0x62, 0xfe, 0xf,
        0x0, 0x1, 0x14, 0x1, 0x6, 0xd6, 0xb9, 0xa6, 0x45, 0x0, 0x0, 0x0, 0x0, 0x49, 0x45, 0x4e,
        0x44, 0xae, 0x42, 0x60, 0x82,
    ];

    fn frame(s: &mut Session, pane: PaneId, tokens: &Tokens) {
        let ctx = egui::Context::default();
        crate::theme::apply_to(&ctx, tokens);
        let mut out = ctx.run_ui(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| show(ui, s, pane, tokens));
        });
        out.textures_delta.clear();
    }

    #[test]
    fn every_body_renders_in_both_palettes() {
        let dir = tempfile::tempdir().expect("tmp");
        let files: [(&str, &[u8]); 6] = [
            ("a.rs", b"fn main() {}\n"),
            ("b.json", br#"{"a":[1,2]}"#),
            ("c.md", b"# Title\n\nsome *text* and `code`\n\n- item\n"),
            ("d.png", PNG),
            ("e.bin", &[0u8, 1, 2, 3, 255]),
            (
                "f.log",
                b"[2024-05-01 10:00:00] main.ERROR: boom\n#0 stack\n[2024-05-01 10:00:01] main.INFO: ok\n",
            ),
        ];
        for (n, d) in files {
            std::fs::write(dir.path().join(n), d).expect("write");
        }
        let mut s = Session::new().expect("session");
        let uri = VfsUri::parse(&dir.path().to_string_lossy()).expect("uri");
        let files_pane = s.layout.focused();
        s.layout
            .state_mut(files_pane)
            .expect("pane")
            .navigate(uri.clone());
        s.ensure_read(uri).expect("read");
        let deadline = Instant::now() + Duration::from_secs(10);
        while !s.pane_view_ready(files_pane) {
            assert!(Instant::now() < deadline);
            s.poll();
            std::thread::sleep(Duration::from_millis(5));
        }
        s.dispatch("view.content.toggle", &json!({})).expect("open");
        let pane = s
            .layout
            .panes()
            .into_iter()
            .find(|p| {
                s.layout
                    .state(*p)
                    .is_some_and(|st| st.kind == PaneKind::Content)
            })
            .expect("Content pane");
        for name in ["a.rs", "b.json", "c.md", "d.png", "e.bin", "f.log"] {
            let (entries, ix) = s.pane_view(files_pane).expect("view");
            let row = ix
                .order
                .iter()
                .position(|i| entries[*i as usize].name == name)
                .expect("row");
            let st = s.layout.state_mut(files_pane).expect("pane");
            st.listing.on_current = false;
            st.listing.on_parent = false;
            st.listing.focused_row = row;
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                s.poll();
                let slot = s.content_slot(pane).expect("slot");
                let done = slot.subject().is_some_and(|e| e.name == name)
                    && matches!(slot.body(), Body::Static(_) | Body::Log(_));
                if done {
                    break;
                }
                assert!(Instant::now() < deadline, "{name} never rendered");
                std::thread::sleep(Duration::from_millis(5));
            }
            for tokens in [Tokens::dark(), Tokens::light()] {
                frame(&mut s, pane, &tokens);
                if name == "f.log" {
                    use egui_kittest::{Harness, kittest::Queryable};

                    let Body::Log(view) = s.content_slot(pane).expect("slot").body() else {
                        panic!("expected log preview");
                    };
                    let mut harness =
                        Harness::builder()
                            .with_size(vec2(1000.0, 400.0))
                            .build_ui(|ui| {
                                crate::theme::apply_to(ui.ctx(), &tokens);
                                ui.style_mut().interaction.tooltip_delay = 0.0;
                                let mut actions = Vec::new();
                                ui.horizontal(|ui| log_toolbar(ui, pane, view, &mut actions));
                                assert!(actions.is_empty(), "hover must not change filters");
                            });
                    harness.get_by_role(egui::accesskit::Role::ComboBox).hover();
                    harness.run();
                    assert_eq!(harness.get_all_by_label("Minimum severity").count(), 2);
                    harness.get_by_label("Warning shows Warning, Error and Critical.");
                    harness.get_by_label("Only the preview changes, not the file.");
                    harness.get_by_label(".*").hover();
                    harness.run();
                    harness.get_by_label("Regular-expression search");
                    harness.get_by_label("Example: error|warning");
                    harness.get_by_label("Expand").hover();
                    harness.run();
                    harness.get_by_label("Expand log records");
                    harness.get_by_label("Turn off to collapse records to their first line.");
                    harness.get_by_label("Live tail").hover();
                    harness.run();
                    harness.get_by_label("Unchanged: no file content downloaded. Growth: reads only appended bytes from the last offset.");
                    harness.get_by_label(
                        "Set the polling interval and initial tail size in Preferences > Content.",
                    );
                    for (button, help) in [
                        (
                            "Time",
                            "Choose a quick range or custom From and To dates and times (UTC).",
                        ),
                        ("Mark", "Set a marker below the last record (Ctrl+Shift+M)"),
                        ("Clear", "No active filters to clear."),
                    ] {
                        harness.get_by_label(button).hover();
                        harness.run();
                        harness.get_by_label(help);
                    }
                }
            }
        }
        s.dispatch("content.toggle_pretty", &json!({})).ok();
        s.dispatch("content.log.fold", &json!({"mode": "expand"}))
            .ok();
        frame(&mut s, pane, &Tokens::dark());
        if s.dispatch("content.log.mark", &json!({})).is_ok() {
            for tokens in [Tokens::dark(), Tokens::light()] {
                frame(&mut s, pane, &tokens);
            }
        }
    }

    #[test]
    fn thumbnail_grid_asks_for_its_window_and_renders_in_both_palettes() {
        use fm_engine::thumbs::ThumbState;
        let dir = tempfile::tempdir().expect("tmp");
        let photos = dir.path().join("photos");
        std::fs::create_dir_all(photos.join("sub")).expect("dirs");
        std::fs::write(photos.join("a.png"), GOOD_PNG).expect("a");
        std::fs::write(photos.join("b.png"), GOOD_PNG).expect("b");
        std::fs::write(photos.join("c.txt"), b"hi").expect("c");
        let mut s = Session::new().expect("session");
        let uri = VfsUri::parse(&dir.path().to_string_lossy()).expect("uri");
        let files_pane = s.layout.focused();
        s.layout
            .state_mut(files_pane)
            .expect("pane")
            .navigate(uri.clone());
        s.ensure_read(uri).expect("read");
        let deadline = Instant::now() + Duration::from_secs(10);
        while !s.pane_view_ready(files_pane) {
            assert!(Instant::now() < deadline);
            s.poll();
            std::thread::sleep(Duration::from_millis(5));
        }
        s.dispatch("view.content.toggle", &json!({})).expect("open");
        let pane = s
            .layout
            .panes()
            .into_iter()
            .find(|p| {
                s.layout
                    .state(*p)
                    .is_some_and(|st| st.kind == PaneKind::Content)
            })
            .expect("Content pane");
        let st = s.layout.state_mut(files_pane).expect("pane");
        st.listing.on_current = false;
        st.listing.on_parent = false;
        st.listing.focused_row = 0;
        let items = loop {
            s.poll();
            let slot = s.content_slot(pane).expect("slot");
            if let Body::Static(p) = slot.body()
                && let Content::Dir(d) = &**p
            {
                break d.items.clone();
            }
            assert!(Instant::now() < deadline, "dir never rendered");
            std::thread::sleep(Duration::from_millis(5));
        };
        assert_eq!(items.len(), 4);
        s.dispatch("content.thumbs.toggle", &json!({})).expect("on");
        for tokens in [Tokens::dark(), Tokens::light()] {
            let a = items.iter().find(|e| e.name == "a.png").expect("a.png");
            while !matches!(s.thumbs.get(a, 160), ThumbState::Ready(_)) {
                frame(&mut s, pane, &tokens);
                s.poll();
                assert!(Instant::now() < deadline, "thumbnail never arrived");
                std::thread::sleep(Duration::from_millis(5));
            }
            frame(&mut s, pane, &tokens);
        }
        s.dispatch("content.thumbs.size", &json!({"size": "large"}))
            .expect("size");
        frame(&mut s, pane, &Tokens::dark());
        assert!(
            s.content_slot(pane)
                .is_some_and(|sl| sl.thumb_window().is_some())
        );

        // A focused grid moves its cursor with the keys and tells the listing to stand down.
        let tokens = Tokens::dark();
        let ctx = egui::Context::default();
        crate::theme::apply_to(&ctx, &tokens);
        let state_id = Id::NULL.with(("pv-thumb-state", pane));
        let run = |s: &mut Session, ctx: &egui::Context, key: Option<egui::Key>| {
            let mut input = egui::RawInput::default();
            if let Some(key) = key {
                input.events.push(egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                });
            }
            let mut out = ctx.run_ui(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| show(ui, s, pane, &tokens));
            });
            out.textures_delta.clear();
        };
        run(&mut s, &ctx, None);
        run(&mut s, &ctx, None);
        run(&mut s, &ctx, None);
        // Following the files pane's cursor onto a folder must not steal its keyboard.
        assert_ne!(s.layout.focused(), pane);
        assert!(
            !grid_has_keyboard(&ctx),
            "grid stole focus from the files pane"
        );
        run(&mut s, &ctx, Some(egui::Key::End));
        assert!(!grid_has_keyboard(&ctx));
        let _ = s.layout.focus_pane(pane);
        run(&mut s, &ctx, None);
        run(&mut s, &ctx, None);
        assert!(grid_has_keyboard(&ctx), "grid never got focus");
        run(&mut s, &ctx, Some(egui::Key::ArrowRight));
        let cursor = |ctx: &egui::Context| {
            ctx.data(|d| d.get_temp::<(usize, f32, f32)>(state_id))
                .map(|t| t.0)
        };
        assert_eq!(cursor(&ctx), Some(1));
        assert!(grid_has_keyboard(&ctx));
        run(&mut s, &ctx, Some(egui::Key::PageDown));
        assert_eq!(cursor(&ctx), Some(3));
        // The target shows the selected thumbnail, not the folder the grid is of.
        let picked = s
            .content_slot(pane)
            .and_then(|sl| sl.thumb_selected().cloned())
            .expect("a selected thumbnail");
        s.dispatch("pane.reveal", &json!({"pane": pane}))
            .expect("reveal");
        assert_eq!(s.layout.focused(), files_pane);
        let shown = s.layout.state(files_pane).expect("pane");
        assert_eq!(Some(shown.location.clone()), picked.parent());
        assert_eq!(shown.listing.reveal.as_deref(), picked.file_name());
        let _ = s.layout.focus_pane(pane);
        run(&mut s, &ctx, None);
        run(&mut s, &ctx, Some(egui::Key::Home));
        assert_eq!(cursor(&ctx), Some(0));
        // Focusing another pane hands the keys back.
        let _ = s.layout.focus_pane(files_pane);
        run(&mut s, &ctx, None);
        assert!(!grid_has_keyboard(&ctx));
    }

    #[test]
    fn a_video_renders_with_controls_in_both_palettes() {
        let Some(ffmpeg) = fm_content::video::find_tool("ffmpeg") else {
            return;
        };
        let dir = tempfile::tempdir().expect("tmp");
        let clip = dir.path().join("clip.mp4");
        let made = std::process::Command::new(ffmpeg)
            .args(["-v", "error", "-f", "lavfi", "-i"])
            .arg("testsrc=size=320x240:rate=25:duration=3")
            .args(["-pix_fmt", "yuv420p", "-y"])
            .arg(&clip)
            .status();
        if !made.is_ok_and(|s| s.success()) {
            return;
        }
        let mut s = Session::new().expect("session");
        let uri = VfsUri::parse(&dir.path().to_string_lossy()).expect("uri");
        let files_pane = s.layout.focused();
        s.layout
            .state_mut(files_pane)
            .expect("pane")
            .navigate(uri.clone());
        s.ensure_read(uri).expect("read");
        let deadline = Instant::now() + Duration::from_secs(10);
        while !s.pane_view_ready(files_pane) {
            assert!(Instant::now() < deadline);
            s.poll();
            std::thread::sleep(Duration::from_millis(5));
        }
        s.dispatch("view.content.toggle", &json!({})).expect("open");
        let pane = s
            .layout
            .panes()
            .into_iter()
            .find(|p| {
                s.layout
                    .state(*p)
                    .is_some_and(|st| st.kind == PaneKind::Content)
            })
            .expect("Content pane");
        let st = s.layout.state_mut(files_pane).expect("pane");
        st.listing.on_current = false;
        st.listing.on_parent = false;
        st.listing.focused_row = 0;
        for tokens in [Tokens::dark(), Tokens::light()] {
            // The first frames report the pane width; the decoder then delivers a frame.
            let until = Instant::now() + Duration::from_secs(10);
            loop {
                frame(&mut s, pane, &tokens);
                s.poll();
                if s.content_slot(pane)
                    .and_then(|sl| sl.video())
                    .is_some_and(|v| v.frame.is_some())
                {
                    break;
                }
                assert!(Instant::now() < until, "no video frame");
                std::thread::sleep(Duration::from_millis(10));
            }
            frame(&mut s, pane, &tokens);
        }
        s.dispatch("content.video.play", &json!({"on": false, "pane": pane}))
            .expect("pause");
        frame(&mut s, pane, &Tokens::dark());
    }
}
