//! Pane chrome: location bar, tree/listing split with a drag-resizable handle,
//! focus ring. Returns the uri to open (`nav.open`), if any.

use egui::{Align, Layout, Sense, Ui};
use fm_engine::Session;
use fm_layout::{PaneId, PaneKind};
use fm_vfs::VfsUri;

use crate::{listing, theme::Tokens, tree};

/// Thickness (px) of the draggable band along each pane edge.
const BORDER_GRIP: f32 = 5.0;
const MIN_TREE: f32 = 120.0;
const MAX_TREE: f32 = 420.0;

/// Render one pane. Returns the uri to open (`nav.open`), if any.
pub fn show(ui: &mut Ui, s: &mut Session, pane: PaneId, tokens: &Tokens) -> Option<VfsUri> {
    // The panes of a split are siblings, whose areas have the same id: without a scope of its
    // own, a control in one pane shares its id (and open menus, scroll position) with the
    // same control in the other.
    ui.push_id(("pane", pane), |ui| show_pane(ui, s, pane, tokens))
        .inner
}

fn show_pane(ui: &mut Ui, s: &mut Session, pane: PaneId, tokens: &Tokens) -> Option<VfsUri> {
    let area = ui.available_rect_before_wrap();
    crate::pane_switcher::note_pane_rect(ui.ctx(), s, pane, area);
    let pressed_inside = ui.input(|i| {
        (i.pointer.button_pressed(egui::PointerButton::Primary)
            || i.pointer.button_pressed(egui::PointerButton::Secondary))
            && i.pointer.interact_pos().is_some_and(|p| area.contains(p))
    }) && ui
        .input(|i| i.pointer.interact_pos())
        .and_then(|p| ui.ctx().layer_id_at(p))
        .is_none_or(|layer| layer == ui.layer_id());
    let focused = s.layout.focused() == pane;
    let state = s.layout.state(pane)?;
    let location = state.location.clone();
    let tree_width = state.tree_width;
    let sidebar = !state.sidebar_hidden;
    let kind = state.kind;
    if kind.is_files() {
        mouse_history(ui, s, pane, area);
    }
    wheel_zoom(ui, s, pane, area);

    let mut open = None;
    crate::dnd::note_pane(ui.ctx(), pane, area);
    if kind.is_files() {
        crate::dnd::register_zone(ui.ctx(), area, location, crate::dnd::ZONE_BACKGROUND);
    }
    let frame = egui::Frame::NONE
        .fill(tokens.bg)
        .stroke(egui::Stroke::new(tokens.border_width, tokens.border))
        .inner_margin(egui::Margin::same(tokens.padding as i8))
        .show(ui, |ui| {
            // A frame only wraps its content; make it fill the slot it was given, however the
            // window was resized.
            ui.set_min_size(ui.available_size());
            // The active pane gets a solid accent header bar; inactive ones stay muted.
            if kind.is_files() && crate::locationbar::is_editing(s, pane) {
                crate::locationbar::show_editor(ui, s, pane, tokens);
            } else {
                egui::Frame::NONE
                    .fill(tokens.panel)
                    .corner_radius(tokens.corner_radius)
                    .inner_margin(egui::Margin::symmetric(tokens.padding as i8, 2))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        // Tall enough for a 24 px target and for the pane type, also while that
                        // is hidden: the header keeps its height.
                        let text = ui.text_style_height(&egui::TextStyle::Button);
                        let row = egui::vec2(
                            ui.available_width(),
                            ui.spacing()
                                .interact_size
                                .y
                                .max(crate::theme::MIN_TARGET)
                                .max(text + ui.spacing().button_padding.y * 2.0),
                        );
                        // A selection started in the body stays out of the header, and back.
                        crate::select_scope::limit(
                            ui,
                            egui::Rect::from_min_size(ui.cursor().min, row),
                        );
                        ui.allocate_ui_with_layout(
                            row,
                            Layout::right_to_left(Align::Center),
                            |ui| {
                                // Minimal headers leave out what a shortcut or menu also does.
                                let full = !s.prefs.minimal_pane_headers;
                                // The same corner in every pane: `…`, the pane type, close.
                                // Before it the header's other icons, in one group. Calm at
                                // rest: zoom, view, maximize and target show in the active
                                // pane, under the pointer and for the keyboard. They come
                                // last, over the free end of the path, so that they leave no
                                // gap when hidden and move nothing when they show.
                                let lit = focused || header_in_use(ui, ui.max_rect());
                                // A Files header keeps room for its path and target: in a
                                // narrow pane the other controls give way.
                                let files = kind.is_files();
                                let gap = ui.spacing().item_spacing.x;
                                let fits = |ui: &Ui, width: f32| {
                                    !files || ui.available_width() - width - gap >= PATH_ROOM
                                };
                                let icon = crate::theme::MIN_TARGET;
                                if full {
                                    close_button(ui, s, pane, tokens);
                                }
                                // As high as the row, never higher: rounding of the text's
                                // height would move everything below by a point.
                                let spacing = ui.spacing().clone();
                                ui.spacing_mut().interact_size.y = row.y;
                                ui.spacing_mut().button_padding.y = 0.0;
                                kind_menu(ui, s, pane, kind);
                                *ui.spacing_mut() = spacing;
                                if full && fits(ui, icon) {
                                    more_menu(ui, s, pane, kind, tokens);
                                }
                                // The connection matters more than the zoom, which keys do too.
                                let badge = if files && crate::remote::connected(s, pane) {
                                    button_width(ui, "Disconnect") + gap
                                } else {
                                    0.0
                                };
                                let arrows = (icon + 2.0) * 3.0 + gap;
                                // Extras a wide header has room for: the listing's own view
                                // button and Ctrl+F do the same.
                                let extra = |width: f32| {
                                    files && full && fits(ui, width + arrows + SPARE_ROOM)
                                };
                                let has_view = extra(listing::TOGGLE_W);
                                let view = if has_view {
                                    listing::TOGGLE_W + gap
                                } else {
                                    0.0
                                };
                                let has_search = extra(view + icon);
                                let extras = view + if has_search { icon + gap } else { 0.0 };
                                listing::set_view_in_header(ui, pane, has_view);
                                let connect = match kind {
                                    PaneKind::Sftp => Some((
                                        "remote.connect.dialog",
                                        "Open the SFTP connection dialog to connect to a server",
                                    )),
                                    PaneKind::Network => Some((
                                        "network.connect.dialog",
                                        "Open the network share dialog to connect to an SMB server",
                                    )),
                                    _ => None,
                                };
                                if let Some((id, tip)) = connect {
                                    let plug = crate::kit::Glyph::Plug;
                                    let wide = button_width(ui, "Connect…") + 24.0 + badge + extras;
                                    let clicked = if fits(ui, wide) {
                                        crate::kit::button(ui, plug, "Connect…", tip).clicked()
                                    } else {
                                        fits(ui, icon * 1.5 + extras)
                                            && crate::kit::icon_only(ui, true, plug, tip).clicked()
                                    };
                                    if clicked {
                                        s.dispatch_or_notice(id, &serde_json::Value::Null);
                                    }
                                }
                                if badge > 0.0 && fits(ui, badge + extras) {
                                    crate::remote::badge(ui, s, pane, tokens, focused);
                                }
                                if fits(ui, tokens.font_size + 4.0 + extras) {
                                    pinned_mark(ui, s, pane, tokens);
                                }
                                if has_search {
                                    search_button(ui, s, pane, tokens);
                                }
                                // They never squeeze a Files path to a stub: `…` has them too.
                                let keep = if files {
                                    arrows + SPARE_ROOM / 2.0
                                } else {
                                    0.0
                                };
                                let room = |ui: &Ui, width: f32| full && fits(ui, width + keep);
                                // What the hidden ones would take: the path keeps its folders
                                // in place whether they show or not.
                                let mut spare = 0.0;
                                let zoomed = fm_engine::pane_scale_cmds::pane_scale(s, pane)
                                    .is_some_and(|z| (z - 1.0).abs() > 0.001);
                                // A changed zoom stays, so it comes before the ones that hide.
                                if (lit && room(ui, icon + view))
                                    || (zoomed && room(ui, zoom_width(ui) + view))
                                {
                                    zoom_control(ui, s, pane, kind, tokens);
                                } else if !lit && room(ui, icon + view) {
                                    spare += icon + gap;
                                }
                                if has_view && lit {
                                    view_button(ui, s, pane, tokens);
                                } else {
                                    spare += view;
                                }
                                if (lit || s.layout.maximized == Some(pane)) && room(ui, icon) {
                                    maximize_button(ui, s, pane, tokens);
                                } else if s.layout.panes().len() > 1 && room(ui, spare + icon) {
                                    spare += icon + gap;
                                }
                                if lit && (files || full && ui.available_width() >= TARGET_ROOM) {
                                    target_button(ui, s, pane, kind, tokens);
                                } else if files {
                                    spare += icon + gap;
                                }
                                let left = ui.available_width() - spare - gap;
                                let has_arrows = files && full && left - arrows >= PATH_LEAST;
                                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                                    if files {
                                        if has_arrows {
                                            history_buttons(ui, s, pane, tokens);
                                        }
                                        crate::breadcrumbs::show(
                                            ui, s, pane, tokens, focused, spare,
                                        );
                                    } else if kind == PaneKind::Content {
                                        crate::content::header_title(ui, s, pane, tokens, focused);
                                    } else if let Some(title) = s.pane_title(pane) {
                                        let color = if focused {
                                            tokens.accent_text
                                        } else {
                                            tokens.text
                                        };
                                        ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(title).strong().color(color),
                                            )
                                            .truncate(),
                                        );
                                    }
                                });
                            },
                        );
                    });
            }
            if s.layout.state(pane).is_none_or(|state| state.kind != kind) {
                return;
            }
            ui.separator();
            let body = ui.available_rect_before_wrap();
            crate::select_scope::limit(ui, body);

            // Terminal and Content panes scale their own content; the rest are drawn with
            // text, rows and spacing scaled by the pane's zoom.
            let zoomed;
            let tokens = match s.layout.state(pane).map(|st| st.view_scale()) {
                Some(scale)
                    if scale != 1.0 && !matches!(kind, PaneKind::Terminal | PaneKind::Content) =>
                {
                    crate::theme::scale_style(ui.style_mut(), scale);
                    zoomed = tokens.scaled(scale);
                    &zoomed
                }
                _ => tokens,
            };
            if kind.is_files() {
                crate::remote::stale_banner(ui, s, pane, tokens);
                crate::archive_bar::show(ui, s, pane, tokens);
            }
            if kind == PaneKind::Terminal {
                crate::terminal::show(ui, s, pane, tokens, focused);
                return;
            }
            if kind == PaneKind::Trash {
                crate::trash::show(ui, s, pane, tokens);
                return;
            }
            if kind == PaneKind::Git {
                crate::git_panel::show(ui, s, pane, tokens);
                return;
            }
            if kind == PaneKind::Content {
                crate::content::show(ui, s, pane, tokens);
                return;
            }
            if kind == PaneKind::Media {
                crate::media::show(ui, s, pane, tokens);
                return;
            }

            let status = crate::pane_status::height(ui, ui.available_height());
            let below = if status > 0.0 {
                status + ui.spacing().item_spacing.y
            } else {
                0.0
            };
            let height = ui.available_height() - below;
            let max_tree = (ui.available_width() - 160.0).clamp(MIN_TREE, MAX_TREE);
            let width = tree_width.clamp(MIN_TREE, max_tree);
            let handle_w = (tokens.border_width * 2.0).max(6.0);

            ui.horizontal(|ui| {
                if sidebar {
                    ui.allocate_ui_with_layout(
                        egui::vec2(width, height),
                        Layout::top_down(Align::Min),
                        |ui| {
                            // Navigation is quiet grey beside the plain listing.
                            ui.painter().rect_filled(ui.max_rect(), 0.0, tokens.panel);
                            ui.set_min_size(ui.available_size());
                            // Places open through `place.open`: a remote one gets a pane of its
                            // own kind, so this pane keeps its tree.
                            if let Some(target) = crate::places::show(ui, s, pane, tokens) {
                                s.dispatch_or_notice(
                                    "place.open",
                                    &serde_json::json!({"uri": target.to_string(), "pane": pane}),
                                );
                            }
                            if let Some(target) = tree::show(ui, s, pane, tokens) {
                                open = Some(target);
                            }
                        },
                    );
                    let (handle_rect, handle) = ui
                        .allocate_exact_size(egui::vec2(handle_w, height), Sense::click_and_drag());
                    let active = handle.hovered() || handle.dragged();
                    if active {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                    }
                    ui.painter().rect_filled(
                        handle_rect,
                        0.0,
                        if active { tokens.accent } else { tokens.border },
                    );
                    if handle.double_clicked()
                        && let Some(state) = s.layout.state_mut(pane)
                    {
                        state.tree_width = fm_layout::DEFAULT_TREE_WIDTH;
                    } else if handle.dragged()
                        && let Some(state) = s.layout.state_mut(pane)
                    {
                        state.tree_width =
                            (state.tree_width + handle.drag_delta().x).clamp(MIN_TREE, MAX_TREE);
                    }
                }
                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), height),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.set_min_size(ui.available_size());
                        if let Some(target) = listing::show(ui, s, pane, tokens, focused) {
                            open = Some(target);
                        }
                    },
                );
            });
            if status > 0.0 {
                crate::pane_status::show(ui, s, pane, tokens, status);
            }
        });
    s.layout.state(pane)?;
    paint_focus(ui, tokens, frame.response.rect, focused);
    border_grip(ui, tokens, pane, frame.response.rect);
    if crate::content::hovered_source(ui.ctx()) == Some(pane) {
        source_outline(ui, frame.response.rect, tokens);
    }

    if pressed_inside {
        let _ = s.layout.focus_pane(pane);
    }
    let dragging = egui::DragAndDrop::has_payload_of_type::<crate::dnd::DragPayload>(ui.ctx());
    if kind == PaneKind::Terminal {
        crate::dnd::finish_terminal(ui.ctx(), s, pane, area, tokens);
    } else if kind == PaneKind::Media {
        crate::dnd::finish_media(ui.ctx(), s, area, tokens);
    } else {
        crate::dnd::finish(ui.ctx(), s, area, tokens);
    }
    crate::arrange::finish(ui.ctx(), s, pane, area, tokens);
    // A drop hands the keyboard to the pane it landed on.
    let landed = ui.input(|i| {
        i.pointer.any_released() && i.pointer.interact_pos().is_some_and(|p| area.contains(p))
    });
    if dragging
        && landed
        && !egui::DragAndDrop::has_payload_of_type::<crate::dnd::DragPayload>(ui.ctx())
    {
        let _ = s.layout.focus_pane(pane);
    }
    open
}

/// A magnifier with a plus, left of the pane type; it opens this pane's zoom controls stacked
/// vertically (zoom in, the percentage which resets, zoom out). A double click on the button of
/// a zoomed pane resets it to 100 %. `pane.scale.*` routes Terminal
/// and Content panes to their own zoom.
///
/// Accessibility (WCAG 2.2): a zoomed pane shows its percentage as text on the button, not only
/// a colour (1.4.1); the button and the popup's buttons are at least 24×24 (2.5.8); outline and
/// focus ring use `accent_text`, which is ≥4.5:1 on the panel for every accent (1.4.11); the
/// button reports whether the popup is open (4.1.2); Tab/Enter/Space open and operate it and
/// Escape closes it and returns focus to the button (2.1.1, 2.4.3).
fn zoom_control(ui: &mut Ui, s: &mut Session, pane: PaneId, kind: PaneKind, tokens: &Tokens) {
    use crate::theme::MIN_TARGET;
    let Some(scale) = fm_engine::pane_scale_cmds::pane_scale(s, pane) else {
        return;
    };
    let (keys_in, keys_out, keys_reset) = match kind {
        PaneKind::Content => (" (Ctrl+=)", " (Ctrl+-)", " (Ctrl+0)"),
        _ => ("", "", ""),
    };
    let what = match kind {
        PaneKind::Terminal => "terminal",
        PaneKind::Content => "content",
        _ => "pane",
    };
    let percent = format!("{:.0}%", scale * 100.0);
    let zoomed = (scale - 1.0).abs() > 0.001;
    let button = zoom_button(ui, tokens, &percent, zoomed);
    let popup_id = egui::Popup::default_response_id(&button);
    let ctx = ui.ctx().clone();
    let open = egui::Popup::is_id_open(&ctx, popup_id);
    ctx.accesskit_node_builder(button.id, |node| node.set_expanded(open));
    let escape = open && ui.input(|i| i.key_pressed(egui::Key::Escape));
    let mut action = None;
    egui::Popup::from_toggle_button_response(&button)
        // The button grows to the left when it gets a percentage: the popup stays put.
        .align(egui::RectAlign::BOTTOM_END)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            ui.set_min_width(MIN_TARGET * 2.5);
            ui.vertical_centered_justified(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                let size = egui::vec2(MIN_TARGET * 2.5, MIN_TARGET);
                let item = |ui: &mut Ui, text: &str, name: String, hint: String| {
                    let response = ui
                        .add(egui::Button::new(text).min_size(size))
                        .on_hover_text(hint);
                    response
                        .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
                    response.clicked()
                };
                if item(
                    ui,
                    "+",
                    format!("Zoom {what} in"),
                    format!("Zoom {what} in{keys_in}"),
                ) {
                    action = Some("pane.scale.in");
                }
                if item(
                    ui,
                    &percent,
                    format!("Reset {what} zoom ({percent})"),
                    format!("Reset {what} zoom to 100%{keys_reset}"),
                ) {
                    action = Some("pane.scale.reset");
                }
                if item(
                    ui,
                    "−",
                    format!("Zoom {what} out"),
                    format!("Zoom {what} out{keys_out}"),
                ) {
                    action = Some("pane.scale.out");
                }
            });
        });
    if escape {
        // The popup closed on Escape (egui handles that); keep the keyboard on the button.
        button.request_focus();
    }
    if zoomed && button.double_clicked() {
        // Its two clicks opened and closed the popup, or the other way round.
        egui::Popup::close_id(&ctx, popup_id);
        action = Some("pane.scale.reset");
    }
    if let Some(id) = action {
        s.dispatch_or_notice(id, &serde_json::json!({ "pane": pane }));
    }
}

const ZOOM_ICON: f32 = 18.0;
/// Space between the percentage and the lens.
const ZOOM_GAP: f32 = 6.0;
const ZOOM_PAD: f32 = 3.0;

/// The zoom button's width, fit for the widest percentage.
fn zoom_width(ui: &Ui) -> f32 {
    let font = egui::TextStyle::Button.resolve(ui.style());
    let widest = ui
        .painter()
        .layout_no_wrap("400%".to_string(), font, ui.visuals().text_color());
    (widest.size().x + ZOOM_GAP + ZOOM_ICON + ZOOM_PAD * 2.0).max(crate::theme::MIN_TARGET)
}

/// The header's zoom button: the magnifier, plus the percentage while the pane is zoomed.
fn zoom_button(ui: &mut Ui, tokens: &Tokens, percent: &str, zoomed: bool) -> egui::Response {
    use crate::theme::MIN_TARGET;
    const ICON: f32 = ZOOM_ICON;
    const GAP: f32 = ZOOM_GAP;
    let pad = ZOOM_PAD;
    let font = egui::TextStyle::Button.resolve(ui.style());
    let galley = zoomed.then(|| {
        ui.painter()
            .layout_no_wrap(percent.to_string(), font.clone(), tokens.text)
    });
    // Just the magnifier at 100%, else as wide as the widest percentage ("400%"). It grows to
    // the left: the magnifier and the popup below it never move when the zoom changes.
    let width = if zoomed { zoom_width(ui) } else { MIN_TARGET };
    let size = egui::vec2(width, ui.spacing().interact_size.y.max(MIN_TARGET));
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    crate::find_bar::note_button(ui, &response);
    let name = if zoomed {
        format!("Zoom, {percent}")
    } else {
        "Zoom".to_string()
    };
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        if response.hovered() {
            painter.rect_filled(rect, tokens.corner_radius, tokens.hover_bg);
        }
        if zoomed {
            painter.rect_stroke(
                rect,
                tokens.corner_radius,
                egui::Stroke::new(1.0, tokens.accent_text),
                egui::StrokeKind::Inside,
            );
        }
        if response.has_focus() {
            painter.rect_stroke(
                rect,
                tokens.corner_radius,
                egui::Stroke::new(2.0, tokens.accent_text),
                egui::StrokeKind::Inside,
            );
        }
        // The icon keeps its place at the right, next to the pane type; the percentage is
        // right-aligned against it, so only its digits change.
        let icon_center = egui::pos2(rect.right() - pad - ICON / 2.0, rect.center().y);
        // Quiet at rest like the other header icons; full colour when zoomed, hovered or focused.
        let lit = zoomed || response.hovered() || response.has_focus();
        crate::media_icons::draw(
            painter,
            crate::media_icons::Icon::Zoom,
            icon_center,
            if lit { tokens.text } else { tokens.text_muted },
        );
        if let Some(galley) = galley {
            let pos = egui::pos2(
                rect.right() - pad - ICON - GAP - galley.size().x,
                rect.center().y - galley.size().y / 2.0,
            );
            painter.galley(pos, galley, tokens.text);
        }
    }
    let hint = if zoomed {
        format!("Zoom: {percent}. Double-click for 100%")
    } else {
        "Zoom".to_string()
    };
    response.on_hover_text(hint)
}

/// The mouse's back and forward (thumb) buttons step through the history of the pane under
/// the pointer, focused or not, like a browser's tab.
fn mouse_history(ui: &Ui, s: &mut Session, pane: PaneId, area: egui::Rect) {
    let Some(back) = ui.input(|i| {
        let over = i.pointer.interact_pos().is_some_and(|p| area.contains(p));
        if !over {
            None
        } else if i.pointer.button_pressed(egui::PointerButton::Extra1) {
            Some(true)
        } else if i.pointer.button_pressed(egui::PointerButton::Extra2) {
            Some(false)
        } else {
            None
        }
    }) else {
        return;
    };
    // Not through a window or popup lying over the pane.
    let on_top = ui
        .input(|i| i.pointer.interact_pos())
        .and_then(|p| ui.ctx().layer_id_at(p))
        .is_none_or(|layer| layer == ui.layer_id());
    if on_top {
        let id = if back { "nav.back" } else { "nav.forward" };
        s.dispatch_or_notice(id, &serde_json::json!({ "pane": pane }));
    }
}

/// How far Ctrl+wheel (or a pinch) must zoom before the pane takes one zoom step, as a natural
/// log. egui turns one wheel notch into a factor of about e^0.2; 0.15 makes every notch one step
/// while a trackpad pinch, which arrives in small factors, needs a deliberate movement.
const WHEEL_ZOOM_STEP: f32 = 0.15;

/// Ctrl+mouse wheel (and a trackpad pinch) zooms the pane under the pointer, focused or not,
/// through `pane.scale.*` like the header's zoom control. egui reports Ctrl+wheel as a zoom
/// factor instead of scrolling, so the pane's own scrolling never sees it.
pub(crate) fn wheel_zoom(ui: &Ui, s: &mut Session, pane: PaneId, area: egui::Rect) {
    let id = ui.make_persistent_id(egui::IdSalt::new(("pane-wheel-zoom", pane)));
    let (factor, pointer) = ui.input(|i| (i.zoom_delta(), i.pointer.latest_pos()));
    let over = pointer.is_some_and(|p| area.contains(p))
        && pointer
            .and_then(|p| ui.ctx().layer_id_at(p))
            .is_none_or(|layer| layer == ui.layer_id());
    if !over || !factor.is_finite() || factor <= 0.0 || (factor - 1.0).abs() < f32::EPSILON {
        return;
    }
    let total = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(0.0) + factor.ln();
    let action = if total >= WHEEL_ZOOM_STEP {
        Some("pane.scale.in")
    } else if total <= -WHEEL_ZOOM_STEP {
        Some("pane.scale.out")
    } else {
        None
    };
    // A step starts the next one from zero, so a wheel notch never carries half a step over.
    ui.data_mut(|d| d.insert_temp(id, if action.is_some() { 0.0 } else { total }));
    if let Some(command) = action {
        s.dispatch_or_notice(command, &serde_json::json!({ "pane": pane }));
    }
}

/// Back and forward arrows before the path, greyed out when there is nowhere to go. History
/// lasts for this session only (it is not saved with workspaces).
fn history_buttons(ui: &mut Ui, s: &mut Session, pane: PaneId, tokens: &Tokens) {
    let (can_back, can_forward) = s
        .layout
        .state(pane)
        .map_or((false, false), |st| (st.can_go_back(), st.can_go_forward()));
    let spacing = ui.spacing().item_spacing.x;
    ui.spacing_mut().item_spacing.x = 0.0;
    let back = history_button(
        ui,
        tokens,
        |p, at, color| crate::sync_icons::paint(p, crate::sync_icons::Icon::Back, at, 16.0, color),
        "Back",
        "Back (Alt+Left or the mouse's back button)",
        can_back,
    );
    let forward = history_button(
        ui,
        tokens,
        |p, at, color| crate::sync_icons::paint(p, crate::sync_icons::Icon::Next, at, 16.0, color),
        "Forward",
        "Forward (Alt+Right or the mouse's forward button)",
        can_forward,
    );
    let can_up = s.layout.state(pane).is_some_and(|p| {
        p.up_target().is_some() || fm_engine::archive_cmds::up_from_root(&p.location).is_some()
    });
    let up = history_button(
        ui,
        tokens,
        |p, at, color| crate::kit::paint(p, crate::kit::Glyph::Up, at, 14.0, color),
        "Up",
        "Up to the folder above (Backspace)",
        can_up,
    );
    ui.spacing_mut().item_spacing.x = spacing;
    ui.add_space(spacing);
    let id = if back.clicked() {
        "nav.back"
    } else if forward.clicked() {
        "nav.forward"
    } else if up.clicked() {
        "nav.up"
    } else {
        return;
    };
    let _ = s.layout.focus_pane(pane);
    let params = if id == "nav.up" {
        serde_json::Value::Null
    } else {
        serde_json::json!({ "pane": pane })
    };
    s.dispatch_or_notice(id, &params);
}

/// One header arrow: a 24×24 target (WCAG 2.5.8), a hover background, a focus ring, and
/// `text_muted` with no response while disabled.
fn history_button(
    ui: &mut Ui,
    tokens: &Tokens,
    paint: impl FnOnce(&egui::Painter, egui::Pos2, egui::Color32),
    name: &str,
    hint: &str,
    enabled: bool,
) -> egui::Response {
    use crate::theme::MIN_TARGET;
    let size = egui::vec2(MIN_TARGET, ui.spacing().interact_size.y.max(MIN_TARGET));
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(size, sense);
    crate::find_bar::note_button(ui, &response);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, name));
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        if enabled && response.hovered() {
            painter.rect_filled(rect, tokens.corner_radius, tokens.hover_bg);
        }
        if response.has_focus() {
            painter.rect_stroke(
                rect,
                tokens.corner_radius,
                egui::Stroke::new(2.0, tokens.accent_text),
                egui::StrokeKind::Inside,
            );
        }
        let color = if enabled {
            tokens.text
        } else {
            tokens.text_muted
        };
        paint(painter, rect.center(), color);
    }
    crate::kit::always_tip(response, hint)
}

/// `×` in the header; dispatches `pane.close` for this pane. Hidden on the last pane.
/// Maximize/restore beside the close button, on every pane type: dispatches `pane.maximize` for
/// this pane. Hidden while there is only one pane (nothing to hide or bring back).
///
/// Accessibility (WCAG 2.2): a toggle with a stable name, "Maximize pane", whose pressed state
/// says whether the pane is maximized (4.1.2); the icon changes too and the pressed state also
/// shows as a selection fill, not only a colour (1.4.1); a 24×24 target (2.5.8).
fn maximize_button(ui: &mut Ui, s: &mut Session, pane: PaneId, tokens: &Tokens) {
    use crate::media_icons::Icon;
    let maximized = s.layout.maximized == Some(pane);
    if !maximized && s.layout.panes().len() < 2 {
        return;
    }
    let (icon, hint) = if maximized {
        (Icon::Restore, "Restore panes (Ctrl+Shift+X)")
    } else {
        (Icon::Maximize, "Maximize pane (Ctrl+Shift+X)")
    };
    let response = header_icon(ui, tokens, icon, hint, maximized);
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::Button, true, maximized, "Maximize pane")
    });
    if response.clicked() {
        s.dispatch_or_notice("pane.maximize", &serde_json::json!({ "pane": pane }));
    }
}

/// Path room beyond the least, before a Files header also shows search and the view picker.
const SPARE_ROOM: f32 = 100.0;

/// Whether the pointer or the keyboard is in the header `rect`.
pub(crate) fn header_in_use(ui: &Ui, rect: egui::Rect) -> bool {
    let focused = ui
        .memory(|m| m.focused())
        .and_then(|id| ui.ctx().read_response(id))
        .is_some_and(|r| r.layer_id == ui.layer_id() && rect.contains(r.rect.center()));
    focused || ui.rect_contains_pointer(rect)
}

/// `…`: every action of the pane in words, whether or not its button fits or shows.
fn more_menu(ui: &mut Ui, s: &mut Session, pane: PaneId, kind: PaneKind, tokens: &Tokens) {
    let button = header_icon_with(ui, tokens, "Pane actions", false, |painter, at, color| {
        for dx in [-5.0, 0.0, 5.0] {
            painter.circle_filled(at + egui::vec2(dx, 0.0), 1.5, color);
        }
    });
    button.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Pane actions"));
    let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&button));
    ui.ctx()
        .accesskit_node_builder(button.id, |node| node.set_expanded(open));
    let many = s.layout.panes().len() > 1;
    let maximized = s.layout.maximized == Some(pane);
    let mut run = None;
    egui::Popup::menu(&button).show(|ui| {
        let mut item = |ui: &mut Ui, on: bool, text: &str, id: &'static str| {
            let shortcut = s.registry.get(id).and_then(|c| c.shortcut).unwrap_or("");
            let entry = egui::Button::new(text).shortcut_text(shortcut);
            if ui.add_enabled(on, entry).clicked() {
                run = Some(id);
                ui.close();
            }
        };
        let can_reveal = s.can_reveal(pane);
        if kind.is_files() {
            item(ui, can_reveal, "Show folder in the tree", "pane.reveal");
            item(ui, true, "Find files…", "search.open");
            let sidebar = s.layout.state(pane).is_some_and(|p| !p.sidebar_hidden);
            let text = if sidebar {
                "Hide sidebar"
            } else {
                "Show sidebar"
            };
            item(ui, true, text, "pane.sidebar");
            ui.separator();
        } else if matches!(kind, PaneKind::Content | PaneKind::Git) {
            item(ui, can_reveal, "Show in Files", "pane.reveal");
            ui.separator();
        }
        item(ui, true, "Zoom in", "pane.scale.in");
        item(ui, true, "Zoom out", "pane.scale.out");
        item(ui, true, "Reset zoom", "pane.scale.reset");
        ui.separator();
        item(ui, true, "Split left and right", "pane.split.horizontal");
        item(ui, true, "Split top and bottom", "pane.split.vertical");
        let size = if maximized {
            "Restore panes"
        } else {
            "Maximize"
        };
        item(ui, many, size, "pane.maximize");
        item(ui, many, "Close", "pane.close");
    });
    if let Some(id) = run {
        let _ = s.layout.focus_pane(pane);
        let params = if id.starts_with("pane.split") || id == "search.open" {
            serde_json::Value::Null
        } else {
            serde_json::json!({ "pane": pane })
        };
        s.dispatch_or_notice(id, &params);
    }
}

/// The view button with its list: the same one the header of the listing has where it does not
/// fit here.
fn view_button(ui: &mut Ui, s: &mut Session, pane: PaneId, tokens: &Tokens) {
    let view = fm_engine::view_mode_cmds::view_of(s, pane);
    let size = egui::vec2(listing::TOGGLE_W, crate::theme::MIN_TARGET);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    listing::view_toggle(ui, s, pane, view, rect, tokens);
}

/// Find Files in the pane's folder.
fn search_button(ui: &mut Ui, s: &mut Session, pane: PaneId, tokens: &Tokens) {
    let response = header_icon_with(
        ui,
        tokens,
        "Find files in this folder (Ctrl+F)",
        false,
        |painter, at, color| crate::kit::paint(painter, crate::kit::Glyph::Search, at, 15.0, color),
    );
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Button, true, "Find files in this folder")
    });
    if response.clicked() {
        let _ = s.layout.focus_pane(pane);
        s.dispatch_or_notice("search.open", &serde_json::Value::Null);
    }
}

/// Room the header of a Content or Git pane needs left of the pane type for the target: with
/// less, the zoom button and the title already fill it. Ctrl+Shift+L works at any width.
const TARGET_ROOM: f32 = 240.0;
/// The least of a Files pane's path that stays readable.
const PATH_LEAST: f32 = 40.0;
/// What a Files header always keeps free: some of the path, and the target after it.
const PATH_ROOM: f32 = PATH_LEAST + 4.0 + crate::theme::MIN_TARGET;

/// Width of a text button showing `text`.
fn button_width(ui: &Ui, text: &str) -> f32 {
    let font = egui::TextStyle::Button.resolve(ui.style());
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_string(), font, ui.visuals().text_color());
    galley.size().x + ui.spacing().button_padding.x * 2.0
}

/// The target, first of the header's icons. In a Files pane it shows the pane's own folder in
/// its tree; in a Content or Git pane it shows the file or the selected row in the Files pane.
/// Find Files has it on its rows instead.
fn target_button(ui: &mut Ui, s: &mut Session, pane: PaneId, kind: PaneKind, tokens: &Tokens) {
    let (name, hint) = if kind.is_files() {
        (
            "Show current folder in the tree",
            "Show this folder in the tree and scroll to the selected item (Ctrl+Shift+L)",
        )
    } else if kind == PaneKind::Content {
        ("Show in Files", "Show in Files (Ctrl+Shift+L)")
    } else if kind == PaneKind::Git {
        (
            "Show in Files",
            "Show the selected file in Files (Ctrl+Shift+L, or double-click the file)",
        )
    } else {
        return;
    };
    let enabled = s.can_reveal(pane);
    let response = ui
        .add_enabled_ui(enabled, |ui| {
            header_icon_with(ui, tokens, hint, false, |painter, at, color| {
                crate::kit::paint(painter, crate::kit::Glyph::Target, at, 16.0, color);
            })
        })
        .inner;
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, name));
    if response.clicked() {
        s.dispatch_or_notice("pane.reveal", &serde_json::json!({ "pane": pane }));
    }
}

/// Close, drawn like the maximize button beside it (same size, target and stroke).
fn close_button(ui: &mut Ui, s: &mut Session, pane: PaneId, tokens: &Tokens) {
    if s.layout.panes().len() < 2 {
        return;
    }
    let icon = crate::media_icons::Icon::Close;
    let response = header_icon(ui, tokens, icon, "Close pane (Ctrl+Shift+W)", false);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Close pane"));
    if response.clicked() {
        s.dispatch_or_notice("pane.close", &serde_json::json!({ "pane": pane }));
    }
}

/// A quiet 24×24 header icon (WCAG 2.5.8): `text_muted` at rest so the header stays calm, full
/// `text` while hovered or focused, `accent_text` on a selection fill while `pressed`. The
/// caller sets the accessible name.
fn header_icon(
    ui: &mut Ui,
    tokens: &Tokens,
    icon: crate::media_icons::Icon,
    hint: &str,
    pressed: bool,
) -> egui::Response {
    header_icon_with(ui, tokens, hint, pressed, |painter, at, color| {
        crate::media_icons::draw(painter, icon, at, color);
    })
}

pub(crate) fn header_icon_with(
    ui: &mut Ui,
    tokens: &Tokens,
    hint: &str,
    pressed: bool,
    paint: impl FnOnce(&egui::Painter, egui::Pos2, egui::Color32),
) -> egui::Response {
    use crate::theme::MIN_TARGET;
    let size = egui::vec2(MIN_TARGET, ui.spacing().interact_size.y.max(MIN_TARGET));
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    crate::find_bar::note_button(ui, &response);
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let lit = response.hovered() || response.has_focus();
        if response.hovered() {
            painter.rect_filled(rect, tokens.corner_radius, tokens.hover_bg);
        } else if pressed {
            painter.rect_filled(rect, tokens.corner_radius, tokens.selection_bg);
        }
        if response.has_focus() {
            painter.rect_stroke(
                rect,
                tokens.corner_radius,
                egui::Stroke::new(2.0, tokens.accent_text),
                egui::StrokeKind::Inside,
            );
        }
        let color = if pressed {
            tokens.accent_text
        } else if lit {
            tokens.text
        } else {
            tokens.text_muted
        };
        paint(painter, rect.center(), color);
    }
    crate::kit::always_tip(response, hint)
}

/// Pane-type switcher; dispatches `pane.kind.set`. Unsupported kinds are greyed out.
fn kind_menu(ui: &mut Ui, s: &mut Session, pane: PaneId, current: PaneKind) {
    // Trailing spaces reserve room for the painted dropdown triangle (the bundled fonts lack ▾).
    let button = ui.menu_button(format!("{}   ", current.label()), |ui| {
        for kind in PaneKind::ALL {
            let supported = matches!(
                kind,
                PaneKind::Files
                    | PaneKind::Terminal
                    | PaneKind::Content
                    | PaneKind::Sftp
                    | PaneKind::Network
                    | PaneKind::Trash
                    | PaneKind::Media
                    | PaneKind::Git
            );
            let label = if supported {
                kind.label().to_string()
            } else {
                format!("{} (soon)", kind.label())
            };
            let resp = ui
                .add_enabled(supported, egui::Button::selectable(kind == current, label))
                .on_hover_text(format!("Show {} in this pane", kind.label()))
                .on_disabled_hover_text(format!("{} is not available yet", kind.label()));
            if resp.clicked() {
                s.dispatch_or_notice(
                    "pane.kind.set",
                    &serde_json::json!({ "kind": kind.as_str(), "pane": pane }),
                );
                ui.close();
            }
        }
    });
    paint_dropdown_triangle(ui, &button.response);
    crate::find_bar::note_button(ui, &button.response);
    button.response.on_hover_text("Change what this pane shows");
}

/// The dropdown triangle painted at the right edge of a button (the bundled fonts lack ▾).
/// Reserve room for it with trailing spaces in the label.
pub(crate) fn paint_dropdown_triangle(ui: &Ui, response: &egui::Response) {
    let r = response.rect;
    let color = ui.visuals().text_color();
    let size = r.height() * 0.14;
    let c = egui::pos2(
        // Partly in the padding: three spaces of the proportional face are narrow.
        r.right() - ui.spacing().button_padding.x * 0.5 - size,
        r.center().y,
    );
    ui.painter().add(egui::Shape::convex_polygon(
        vec![
            c + egui::vec2(-size, -size * 0.5),
            c + egui::vec2(size, -size * 0.5),
            c + egui::vec2(0.0, size * 0.7),
        ],
        color,
        egui::Stroke::NONE,
    ));
}

/// The pane's outer border drags the pane: four thin hit bands just inside its frame,
/// clear of the padding that holds the content.
fn border_grip(ui: &mut Ui, tokens: &Tokens, pane: PaneId, rect: egui::Rect) {
    let t = BORDER_GRIP;
    let bands = [
        egui::Rect::from_min_max(rect.min, egui::pos2(rect.right(), rect.top() + t)),
        egui::Rect::from_min_max(egui::pos2(rect.left(), rect.bottom() - t), rect.max),
        egui::Rect::from_min_max(rect.min, egui::pos2(rect.left() + t, rect.bottom())),
        egui::Rect::from_min_max(egui::pos2(rect.right() - t, rect.top()), rect.max),
    ];
    let mut active = false;
    for (i, band) in bands.into_iter().enumerate() {
        let id = egui::Id::NULL.with(("pane-border", pane, i));
        let resp = ui.interact(band, id, Sense::drag());
        active |= resp.hovered() || resp.dragged();
        crate::arrange::source(ui.ctx(), &resp, pane);
    }
    if active {
        ui.painter().rect_stroke(
            rect,
            tokens.corner_radius,
            egui::Stroke::new(tokens.border_width.max(2.5), tokens.accent),
            egui::StrokeKind::Inside,
        );
    }
}

/// Outline of the pane a hovered Content pin shows (capability `content-pane`), drawn above
/// the panes so it is seen whatever the pane holds.
/// The pane a hovered Content pin shows (and pins): an accent outline and a large pin in
/// its middle.
fn source_outline(ui: &Ui, rect: egui::Rect, tokens: &Tokens) {
    let painter = ui.ctx().layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::NULL.with("pv-source-outline"),
    ));
    painter.rect_stroke(
        rect,
        tokens.corner_radius,
        egui::Stroke::new(tokens.border_width.max(3.0), tokens.accent),
        egui::StrokeKind::Inside,
    );
    let size = (rect.width().min(rect.height()) * 0.4).clamp(40.0, 140.0);
    let badge = egui::Rect::from_center_size(rect.center(), egui::vec2(size, size));
    // `accent_text` keeps 4.5:1 against the surface colour the pin is drawn in.
    painter.rect_filled(badge, size * 0.2, tokens.accent_text);
    crate::kit::paint(
        &painter,
        crate::kit::Glyph::Pin,
        badge.center(),
        size * 0.7,
        tokens.bg,
    );
}

/// A small pin in the header of a pane that Content panes are pinned to, naming them.
fn pinned_mark(ui: &mut Ui, s: &Session, pane: PaneId, tokens: &Tokens) {
    let by = crate::content::pinned_by(s, pane);
    if by.is_empty() {
        return;
    }
    let names: Vec<String> = by
        .iter()
        .map(|p| {
            crate::content::header_subject(s, *p)
                .map_or_else(|| "a Content pane".to_string(), |(name, _)| name)
        })
        .collect();
    let text = format!("Pinned by Content pane: {}", names.join(", "));
    let size = tokens.font_size.max(12.0);
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(size + 4.0, size + 4.0), Sense::hover());
    crate::kit::paint(
        ui.painter(),
        crate::kit::Glyph::Pin,
        rect.center(),
        size,
        tokens.accent,
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, &text));
    response.on_hover_text(&text);
}

/// The active pane carries a bold ink stripe along its top edge and a fine accent outline;
/// the others are left untouched so their content stays fully readable.
pub(crate) fn paint_focus(ui: &Ui, tokens: &Tokens, rect: egui::Rect, focused: bool) {
    let painter = ui.painter();
    if focused {
        painter.rect_stroke(
            rect,
            0.0,
            egui::Stroke::new(tokens.border_width, tokens.accent),
            egui::StrokeKind::Inside,
        );
        let stripe = egui::Rect::from_min_size(rect.min, egui::vec2(rect.width(), 4.0));
        painter.rect_filled(stripe, 0.0, tokens.accent);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fm_testkit::MemFs;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    #[allow(clippy::expect_used)]
    fn ready_session() -> Session {
        let mut s = Session::default();
        let mem = MemFs::new();
        mem.mkdirs_str("/d/sub").expect("mkdirs");
        mem.put_str("/d/f.txt", b"f").expect("put");
        s.backends.register(Arc::new(mem));
        let uri = VfsUri::parse("/d").expect("uri");
        s.layout.state_mut(1).expect("pane").location = uri.clone();
        s.submit_read(uri.clone()).expect("submit");
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            s.poll();
            if s.dirs.state(&uri).is_ready() {
                break;
            }
            assert!(Instant::now() < deadline, "read never ready");
            std::thread::sleep(Duration::from_millis(5));
        }
        s
    }

    /// The target in the header: a Files pane finds its folder in the tree again; a Content
    /// pane's and a Git pane's are off while there is nothing to show; a terminal has none;
    /// minimal headers leave it out.
    #[test]
    fn the_target_button_shows_the_folder_in_the_tree() {
        use egui_kittest::kittest::{NodeT, Queryable};
        let mut s = ready_session();
        s.registry =
            fm_engine::Registry::from_specs(fm_engine::commands::specs()).expect("registry");
        *s.layout.state_mut(1).expect("pane") = fm_layout::PaneState::new_rooted(
            VfsUri::parse("/d").expect("uri"),
            VfsUri::parse("/").expect("uri"),
        );
        let tokens = Tokens::dark();
        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(640.0, 480.0))
            .build_ui_state(
                move |ui, s: &mut Session| {
                    crate::theme::apply_to(ui.ctx(), &tokens);
                    s.poll();
                    show(ui, s, 1, &tokens);
                },
                s,
            );
        harness.run_steps(4);
        harness
            .state_mut()
            .layout
            .state_mut(1)
            .expect("pane")
            .tree
            .focused = None;
        harness
            .get_by_label("Show current folder in the tree")
            .click();
        harness.run_steps(4);
        let focused = harness
            .state()
            .layout
            .state(1)
            .expect("pane")
            .tree
            .focused
            .clone();
        assert_eq!(focused, VfsUri::parse("/d").ok());

        let set_kind = |h: &mut egui_kittest::Harness<'_, Session>, kind| {
            h.state_mut().layout.state_mut(1).expect("pane").kind = kind;
            h.run_steps(3);
        };
        for kind in [PaneKind::Content, PaneKind::Git] {
            set_kind(&mut harness, kind);
            assert!(
                harness
                    .get_by_label("Show in Files")
                    .accesskit_node()
                    .is_disabled()
            );
        }
        set_kind(&mut harness, PaneKind::Trash);
        assert!(harness.query_by_label("Show in Files").is_none());
        harness.state_mut().prefs.minimal_pane_headers = true;
        set_kind(&mut harness, PaneKind::Files);
        harness.get_by_label("Show current folder in the tree");
        set_kind(&mut harness, PaneKind::Git);
        assert!(harness.query_by_label("Show in Files").is_none());
    }

    /// Under the pointer (or focused) any Files header has its target after the path,
    /// clear of every other control: wide or narrow, full or minimal.
    #[test]
    fn a_files_header_in_use_has_its_target_after_the_path() {
        use egui_kittest::kittest::Queryable;
        const TARGET: &str = "Show current folder in the tree";
        for (path, minimal, kind, width) in [
            ("/d", false, PaneKind::Files, 640.0),
            ("/d", true, PaneKind::Files, 640.0),
            (
                "/a/very/long/path/that/never/fits/here",
                false,
                PaneKind::Files,
                360.0,
            ),
            (
                "/a/very/long/path/that/never/fits/here",
                true,
                PaneKind::Files,
                360.0,
            ),
            (
                "/a/very/long/path/that/never/fits/here",
                false,
                PaneKind::Sftp,
                360.0,
            ),
            (
                "/a/very/long/path/that/never/fits/here",
                false,
                PaneKind::Files,
                200.0,
            ),
            (
                "/a/very/long/path/that/never/fits/here",
                false,
                PaneKind::Network,
                230.0,
            ),
        ] {
            let mut s = ready_session();
            // Not focused, and with a second pane so close and maximize are there.
            let other = s
                .layout
                .split(1, fm_layout::Axis::Horizontal, 0.5)
                .expect("split");
            s.layout.focus_pane(other).expect("focus");
            let state = s.layout.state_mut(1).expect("pane");
            state.kind = kind;
            state.location = VfsUri::parse(path).expect("uri");
            let shown = fm_engine::item_cmds::display_path(&state.location);
            s.prefs.minimal_pane_headers = minimal;
            let tokens = Tokens::dark();
            let mut harness = egui_kittest::Harness::builder()
                .with_size(egui::vec2(width, 480.0))
                .build_ui_state(
                    move |ui, s: &mut Session| {
                        crate::theme::apply_to(ui.ctx(), &tokens);
                        let _ = show(ui, s, 1, &tokens);
                    },
                    s,
                );
            harness.run_steps(3);
            let case = format!("{path} {kind:?} {width} minimal {minimal}");
            assert!(harness.query_by_label(TARGET).is_none(), "at rest: {case}");
            harness.hover_at(egui::pos2(60.0, 28.0));
            harness.run_steps(3);
            let target = harness.get_by_label(TARGET).rect();
            let label = harness.get_by_label(&shown).rect();
            assert!(target.width() >= 24.0 && target.height() >= 24.0, "{case}");
            let picker = harness.get_by_label(&format!("{}   ", kind.label())).rect();
            assert!(
                target.left() > label.left() + 30.0 || path == "/d",
                "{case}"
            );
            let gap = target.left() - label.right();
            assert!(
                (-0.5..=16.0).contains(&gap),
                "right after the path's room: {case}"
            );
            for name in ["Close pane", "Maximize pane", "Zoom", "Back", "Forward"] {
                if let Some(node) = harness.query_by_label(name) {
                    assert!(!node.rect().intersects(target), "{case}: {name}");
                }
            }
            assert!(target.right() <= picker.left() + 0.5, "{case}");
            // Another folder name does not move it.
            let folder = VfsUri::parse("/another/folder").expect("uri");
            let state = harness.state_mut().layout.state_mut(1).expect("pane");
            state.location = folder;
            harness.run_steps(3);
            assert_eq!(harness.get_by_label(TARGET).rect(), target, "{case}");
        }
    }

    /// Where the pane's header has no room for the view and column buttons, or is minimal, the
    /// listing's header has them: always exactly one of each.
    #[test]
    fn there_is_always_exactly_one_view_button() {
        use egui_kittest::kittest::Queryable;
        for view in fm_layout::ListingView::ALL {
            for (width, minimal) in [
                (260.0, false),
                (420.0, false),
                (900.0, false),
                (900.0, true),
            ] {
                let mut s = ready_session();
                s.prefs.minimal_pane_headers = minimal;
                s.layout.state_mut(1).expect("pane").view = Some(view);
                let tokens = Tokens::dark();
                let mut h = egui_kittest::Harness::builder()
                    .with_size(egui::vec2(width, 480.0))
                    .build_ui_state(
                        move |ui, s: &mut Session| {
                            crate::theme::apply_to(ui.ctx(), &tokens);
                            s.poll();
                            let _ = show(ui, s, 1, &tokens);
                        },
                        s,
                    );
                h.run_steps(3);
                let name = format!("View mode: {}", view.label());
                let toggle = h.get_by_label(&name).rect();
                assert!(toggle.right() <= width, "{view:?} {width}");
                let top = toggle.top() < 30.0;
                assert_eq!(
                    top,
                    width == 900.0 && !minimal,
                    "{view:?} {width} {minimal}"
                );
                h.get_by_label("Choose view mode");
                let columns = h.query_all_by_label("Columns").count();
                assert_eq!(
                    columns,
                    usize::from(view == fm_layout::ListingView::Details)
                );
            }
        }
    }

    /// Up, the view picker, search and the `…` menu act on their own pane.
    #[test]
    fn the_header_controls_act_on_their_own_pane() {
        use egui_kittest::kittest::Queryable;
        let mut s = ready_session();
        s.registry =
            fm_engine::Registry::from_specs(fm_engine::commands::specs()).expect("registry");
        s.layout.state_mut(1).expect("pane").location = VfsUri::parse("/d/sub").expect("uri");
        let other = s
            .layout
            .split(1, fm_layout::Axis::Horizontal, 0.5)
            .expect("split");
        s.layout.focus_pane(other).expect("focus");
        let tokens = Tokens::dark();
        let mut h = egui_kittest::Harness::builder()
            .with_size(egui::vec2(900.0, 480.0))
            .build_ui_state(
                move |ui, s: &mut Session| {
                    crate::theme::apply_to(ui.ctx(), &tokens);
                    s.poll();
                    let _ = show(ui, s, 1, &tokens);
                },
                s,
            );
        h.run_steps(3);
        h.get_by_label("Up").click();
        h.run_steps(3);
        let at = |h: &egui_kittest::Harness<'_, Session>| {
            h.state().layout.state(1).expect("pane").location.clone()
        };
        assert_eq!(at(&h), VfsUri::parse("/d").expect("uri"));
        assert!(h.query_by_label("Columns").is_none());
        // One view button, in the pane's header: the listing has none of its own.
        let toggle = h.get_by_label("View mode: Regular").rect();
        assert!(toggle.bottom() < 50.0, "{toggle}");
        h.get_by_label("Choose view mode").click();
        h.run_steps(3);
        h.get_by_label("Density");
        h.get_by_label_contains("Details").click();
        h.run_steps(3);
        let moved = h.get_by_label("View mode: Details").rect();
        assert_eq!(moved, toggle, "stays under the pointer");
        let columns = h.get_by_label("Columns").rect();
        assert!(columns.top() >= toggle.bottom(), "after the headings");
        assert!(
            columns.right() > 860.0 && columns.width() >= 24.0,
            "{columns}"
        );
        assert_ne!(
            h.state().layout.state(other).expect("pane").view,
            Some(fm_layout::ListingView::Details)
        );
        h.get_by_label("Find files in this folder").click();
        h.run_steps(3);
        let search = h.state().search.as_ref().expect("Find Files opened");
        assert_eq!(search.query.root, Some(at(&h)));
        h.get_by_label("Pane actions").click();
        h.run_steps(3);
        // The menu is drawn after the header, whose own button has the same word.
        h.get_all_by_label_contains("Maximize")
            .last()
            .expect("menu item")
            .click();
        h.run_steps(3);
        assert_eq!(h.state().layout.maximized, Some(1));
    }

    /// At rest a header has no zoom or maximize and no gap for them; when they show, nothing
    /// else moves. Close is always there, last in the row. A changed zoom stays.
    #[test]
    fn a_header_at_rest_is_calm_and_nothing_moves_when_it_wakes() {
        use egui_kittest::kittest::Queryable;
        for kind in [PaneKind::Files, PaneKind::Content] {
            let mut s = ready_session();
            let other = s
                .layout
                .split(1, fm_layout::Axis::Horizontal, 0.5)
                .expect("split");
            s.layout.state_mut(1).expect("pane").kind = kind;
            s.layout.focus_pane(other).expect("focus");
            let tokens = Tokens::dark();
            let mut h = egui_kittest::Harness::builder()
                .with_size(egui::vec2(900.0, 480.0))
                .build_ui_state(
                    move |ui, s: &mut Session| {
                        crate::theme::apply_to(ui.ctx(), &tokens);
                        let _ = show(ui, s, 1, &tokens);
                    },
                    s,
                );
            h.run_steps(3);
            let picker = format!("{}   ", kind.label());
            let target = match kind {
                PaneKind::Files => "Show current folder in the tree",
                _ => "Show in Files",
            };
            let mut quiet = vec![target, "Maximize pane", "Zoom"];
            let mut stay = vec!["Pane actions", picker.as_str(), "Close pane"];
            if kind == PaneKind::Files {
                stay.extend(["Find files in this folder", "Up"]);
                quiet.splice(2..2, ["View mode: Regular", "Choose view mode"]);
            }
            let places = |h: &egui_kittest::Harness<'_, Session>| -> Vec<egui::Rect> {
                stay.iter().map(|n| h.get_by_label(n).rect()).collect()
            };
            let shown = |h: &egui_kittest::Harness<'_, Session>| {
                quiet
                    .iter()
                    .map(|n| h.query_by_label(n).is_some())
                    .collect::<Vec<_>>()
            };
            let rest = places(&h);
            assert_eq!(
                shown(&h),
                vec![false; quiet.len()],
                "{kind:?}: hidden at rest"
            );
            let close = h.get_by_label("Close pane").rect();
            assert!(rest.iter().all(|r| r.right() <= close.right()), "{kind:?}");
            assert!(close.right() > 870.0, "{kind:?}: in the corner, {close}");
            // The controls that stay are neighbours: nothing is kept free between them.
            let mut right: Vec<egui::Rect> = rest.clone();
            right.retain(|r| r.left() > 200.0);
            let neighbours = |mut row: Vec<egui::Rect>| {
                row.sort_by(|a, b| a.left().total_cmp(&b.left()));
                for pair in row.windows(2) {
                    let gap = pair[1].left() - pair[0].right();
                    assert!((0.0..=12.0).contains(&gap), "{kind:?}: a gap of {gap}");
                }
            };
            neighbours(right.clone());
            h.get_by_label("Pane actions").hover();
            h.run_steps(3);
            assert_eq!(
                shown(&h),
                vec![true; quiet.len()],
                "{kind:?}: shown under the pointer"
            );
            // All icons are one group, then the pane type and close in the corner.
            let woken: Vec<_> = quiet.iter().map(|n| h.get_by_label(n).rect()).collect();
            let corner = [rest[0], rest[1], close];
            assert!(
                corner.windows(2).all(|p| p[0].right() <= p[1].left()),
                "{kind:?}"
            );
            assert!(
                woken.windows(2).all(|p| p[0].right() <= p[1].left()),
                "{kind:?}"
            );
            neighbours(right.into_iter().chain(woken).collect());
            assert_eq!(places(&h), rest, "{kind:?}: nothing moved");
            h.hover_at(egui::pos2(450.0, 400.0));
            h.run_steps(3);
            assert_eq!(shown(&h), vec![false; quiet.len()]);
            h.get_by_label("Pane actions").focus();
            h.run_steps(3);
            assert_eq!(
                shown(&h),
                vec![true; quiet.len()],
                "{kind:?}: shown for the keyboard"
            );
            h.get_by_label("Close pane").focus();
            h.run_steps(3);
            assert!(h.get_by_label("Close pane").is_focused(), "{kind:?}");
        }
    }

    /// Two Files panes side by side, in full size, at `/d` with their trees at `/`.
    fn dual(size: egui::Vec2) -> (egui_kittest::Harness<'static, Session>, PaneId) {
        let mut s = ready_session();
        s.registry =
            fm_engine::Registry::from_specs(fm_engine::commands::specs()).expect("registry");
        let other = s
            .layout
            .split(1, fm_layout::Axis::Horizontal, 0.5)
            .expect("split");
        for pane in [1, other] {
            *s.layout.state_mut(pane).expect("pane") = fm_layout::PaneState::new_rooted(
                VfsUri::parse("/d").expect("uri"),
                VfsUri::parse("/").expect("uri"),
            );
        }
        let tokens = Tokens::dark();
        let mut harness = egui_kittest::Harness::builder()
            .with_size(size)
            .build_ui_state(
                move |ui, s: &mut Session| {
                    crate::theme::apply_to(ui.ctx(), &tokens);
                    s.poll();
                    let half = ui.available_width() / 2.0 - 4.0;
                    let height = ui.available_height();
                    ui.horizontal_top(|ui| {
                        for pane in [1, other] {
                            let down = Layout::top_down(Align::Min);
                            ui.allocate_ui_with_layout(egui::vec2(half, height), down, |ui| {
                                show(ui, s, pane, &tokens);
                            });
                        }
                    });
                },
                s,
            );
        harness.run_steps(4);
        (harness, other)
    }

    /// Collapsing one sidebar gives its room to that list and touches nothing else; it comes
    /// back as wide, expanded and scrolled as it was. The target opens it too.
    #[test]
    fn each_sidebar_collapses_on_its_own_and_comes_back_as_it_was() {
        use egui_kittest::kittest::{NodeT, Queryable};
        let (mut h, other) = dual(egui::vec2(1200.0, 480.0));
        let state = h.state_mut().layout.state_mut(1).expect("pane");
        state.tree_width = 280.0;
        state.tree.expand(VfsUri::parse("/d").expect("uri"));
        h.run_steps(4);
        let before = h.state().layout.state(1).expect("pane").clone();
        let untouched = h.state().layout.state(other).expect("pane").clone();
        let toggle = |h: &egui_kittest::Harness<'_, Session>| {
            let node = h.get_all_by_label("Sidebar").next().expect("the first");
            let on = node.accesskit_node().toggled() == Some(egui::accesskit::Toggled::True);
            assert!(node.rect().width() >= 24.0 && node.rect().height() >= 24.0);
            (node.rect(), on)
        };
        let targets = |h: &egui_kittest::Harness<'_, Session>| {
            h.get_all_by_label("Pane actions")
                .map(|n| n.rect())
                .collect::<Vec<_>>()
        };
        let (spot, on) = toggle(&h);
        assert!(on, "shown");
        let header = targets(&h);
        assert_eq!(h.query_all_by_label("Places").count(), 2);
        h.get_all_by_label("Sidebar").next().expect("first").click();
        h.run_steps(4);
        assert_eq!(h.query_all_by_label("Places").count(), 1);
        assert_eq!(toggle(&h), (spot, false), "the button stays put");
        assert_eq!(targets(&h), header, "the header too");
        h.get_all_by_label("Sidebar").next().expect("first").click();
        h.run_steps(4);
        let after = h.state().layout.state(1).expect("pane").clone();
        assert_eq!(after.tree_width, before.tree_width);
        assert_eq!(after.tree, before.tree);
        assert_eq!(h.state().layout.state(other).expect("pane"), &untouched);

        h.get_all_by_label("Sidebar").next().expect("first").click();
        h.run_steps(4);
        h.get_all_by_label("Show current folder in the tree")
            .next()
            .expect("the first pane's target")
            .click();
        h.run_steps(4);
        assert_eq!(h.query_all_by_label("Places").count(), 2, "opened again");
    }

    /// Counts and selection are the pane's own, and never start a job that walks folders.
    #[test]
    fn each_files_pane_has_its_own_status_line() {
        use egui_kittest::kittest::Queryable;
        let (mut h, _) = dual(egui::vec2(1200.0, 480.0));
        assert_eq!(h.query_all_by_label("2 items").count(), 2);
        let listing = &mut h.state_mut().layout.state_mut(1).expect("pane").listing;
        listing.select_only(Some("f.txt"), 1);
        h.run_steps(3);
        h.get_by_label("1 selected · 1 B");
        let listing = &mut h.state_mut().layout.state_mut(1).expect("pane").listing;
        listing.select_only(Some("sub"), 0);
        h.run_steps(3);
        h.get_by_label("1 selected");
        assert!(h.query_by_label("1 selected · 1 B").is_none());
        // No room: what is selected stays, inside the pane.
        let (mut h, _) = dual(egui::vec2(420.0, 480.0));
        let listing = &mut h.state_mut().layout.state_mut(1).expect("pane").listing;
        listing.select_only(Some("f.txt"), 1);
        h.run_steps(3);
        let line = h.get_by_label("1 selected · 1 B").rect();
        assert!(line.right() <= 206.0, "{line:?}");
    }

    /// The folders of a long path stay where they are when zoom, maximize and close show.
    #[test]
    fn a_long_path_does_not_move_when_the_header_wakes() {
        use egui_kittest::kittest::Queryable;
        for width in [620.0, 700.0, 780.0, 860.0] {
            let mut s = ready_session();
            let other = s
                .layout
                .split(1, fm_layout::Axis::Horizontal, 0.5)
                .expect("split");
            s.layout.focus_pane(other).expect("focus");
            let deep = VfsUri::parse("/first/second/third/fourth/fifth/sixth").expect("uri");
            // `/` or `\\`: the start of every folder above it.
            let first = fm_engine::item_cmds::display_path(&deep)
                .split_once("first")
                .map(|(start, _)| format!("Go to {start}"))
                .expect("first folder");
            s.layout.state_mut(1).expect("pane").location = deep;
            let tokens = Tokens::dark();
            let mut h = egui_kittest::Harness::builder()
                .with_size(egui::vec2(width, 480.0))
                .build_ui_state(
                    move |ui, s: &mut Session| {
                        crate::theme::apply_to(ui.ctx(), &tokens);
                        let _ = show(ui, s, 1, &tokens);
                    },
                    s,
                );
            h.run_steps(3);
            let folders = |h: &egui_kittest::Harness<'_, Session>| {
                h.query_all_by_label_contains(&first)
                    .map(|n| n.rect())
                    .collect::<Vec<_>>()
            };
            let rest = folders(&h);
            assert!(!rest.is_empty(), "{width}");
            h.get_by_label("Pane actions").hover();
            h.run_steps(3);
            h.get_by_label("Close pane");
            assert_eq!(folders(&h), rest, "{width}");
            let target = h.get_by_label("Show current folder in the tree").rect();
            assert!(rest.iter().all(|r| !r.intersects(target)), "{width}");
        }
    }

    /// Ctrl+wheel over a popup or menu does not reach the pane below it.
    #[test]
    fn ctrl_wheel_over_a_popup_leaves_the_pane_behind_it_alone() {
        let mut s = ready_session();
        s.registry =
            fm_engine::Registry::from_specs(fm_engine::commands::specs()).expect("registry");
        let tokens = Tokens::dark();
        let mut h = egui_kittest::Harness::builder()
            .with_size(egui::vec2(640.0, 480.0))
            .build_ui_state(
                move |ui, s: &mut Session| {
                    let _ = show(ui, s, 1, &tokens);
                    egui::Area::new(egui::Id::NULL.with("popup"))
                        .order(egui::Order::Foreground)
                        .fixed_pos(egui::pos2(100.0, 100.0))
                        .show(ui.ctx(), |ui| {
                            ui.set_min_size(egui::vec2(200.0, 200.0));
                            let _ = ui.button("Paste");
                        });
                },
                s,
            );
        h.run_steps(3);
        let mut zoom_at = |at: egui::Pos2| {
            h.hover_at(at);
            h.run_steps(1);
            h.event(egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Line,
                delta: egui::vec2(0.0, 1.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
                modifiers: egui::Modifiers::COMMAND,
            });
            h.event(egui::Event::Zoom(1.3));
            h.run_steps(2);
            h.state().layout.state(1).expect("pane").view_scale
        };
        assert_eq!(zoom_at(egui::pos2(200.0, 200.0)), 1.0);
        assert!(zoom_at(egui::pos2(500.0, 300.0)) > 1.1);
    }

    /// Files, a pinned preview, Git, two terminals and Media: focusing each in turn changes
    /// neither the selection nor the pin, whose state stays visible, and the splits, pins and
    /// sidebars come back from a saved layout.
    #[test]
    fn focus_selection_and_pins_are_distinct_in_six_panes() {
        use egui_kittest::kittest::{NodeT, Queryable};
        use fm_layout::Axis;
        let mut s = ready_session();
        s.registry =
            fm_engine::Registry::from_specs(fm_engine::commands::specs()).expect("registry");
        let content = s.layout.split(1, Axis::Horizontal, 0.3).expect("split");
        let term = s
            .layout
            .split(content, Axis::Horizontal, 0.4)
            .expect("split");
        let media = s.layout.split(term, Axis::Horizontal, 0.6).expect("split");
        let git = s.layout.split(content, Axis::Vertical, 0.5).expect("split");
        let term2 = s.layout.split(term, Axis::Vertical, 0.5).expect("split");
        for (pane, kind) in [
            (content, PaneKind::Content),
            (git, PaneKind::Git),
            (term, PaneKind::Terminal),
            (term2, PaneKind::Terminal),
            (media, PaneKind::Media),
        ] {
            s.layout.state_mut(pane).expect("pane").kind = kind;
        }
        s.dispatch(
            "pane.content.source",
            &serde_json::json!({"source": 1, "pane": content}),
        )
        .expect("pin");
        let files = s.layout.state_mut(1).expect("pane");
        files.listing.select_only(Some("f.txt"), 1);
        files.tree_width = 250.0;
        files.show_sidebar(false);
        let tokens = Tokens::dark();
        // The preview is drawn; the shells of the terminals are not started.
        let mut h = egui_kittest::Harness::builder()
            .with_size(egui::vec2(480.0, 400.0))
            .build_ui_state(
                move |ui, s: &mut Session| {
                    crate::theme::apply_to(ui.ctx(), &tokens);
                    s.poll();
                    let _ = show(ui, s, content, &tokens);
                },
                s,
            );
        for pane in [1, content, git, term, term2, media] {
            h.state_mut().layout.focus_pane(pane).expect("focus");
            h.run_steps(3);
            let layout = &h.state().layout;
            assert_eq!(layout.focused(), pane);
            assert!(layout.state(1).expect("pane").listing.is_selected("f.txt"));
            assert_eq!(
                layout.state(content).expect("pane").content_source,
                fm_layout::ContentSource::Pane(1)
            );
            let pin = h.get_by_label_contains("Pinned to Files");
            assert_eq!(
                pin.accesskit_node().toggled(),
                Some(egui::accesskit::Toggled::True)
            );
            assert_eq!(crate::content::pinned_by(h.state(), 1), [content]);
        }
        // Keyboard focus on the pin marks the pane it shows, like the pointer does.
        assert_eq!(crate::content::hovered_source(&h.ctx), None);
        h.get_by_label_contains("Pinned to Files").focus();
        h.run_steps(2);
        assert_eq!(crate::content::hovered_source(&h.ctx), Some(1));

        let json = serde_json::to_string(&h.state().layout).expect("json");
        let mut again: fm_layout::Layout = serde_json::from_str(&json).expect("restore");
        again.validate().expect("valid");
        assert_eq!(again.root, h.state().layout.root, "splits");
        let files = again.state(1).expect("pane");
        assert!(files.sidebar_hidden && files.tree_width == 250.0);
        assert_eq!(
            again.state(content).expect("pane").content_source,
            fm_layout::ContentSource::Pane(1)
        );
    }

    /// Two Files panes: each target scrolls its own tree only.
    #[test]
    fn a_target_leaves_the_other_panes_tree_alone() {
        use egui_kittest::kittest::Queryable;
        let mut s = ready_session();
        s.registry =
            fm_engine::Registry::from_specs(fm_engine::commands::specs()).expect("registry");
        let other = s
            .layout
            .split(1, fm_layout::Axis::Horizontal, 0.5)
            .expect("split");
        for pane in [1, other] {
            *s.layout.state_mut(pane).expect("pane") = fm_layout::PaneState::new_rooted(
                VfsUri::parse("/d").expect("uri"),
                VfsUri::parse("/").expect("uri"),
            );
        }
        s.layout.focus_pane(other).expect("focus");
        let tokens = Tokens::dark();
        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(1200.0, 480.0))
            .build_ui_state(
                move |ui, s: &mut Session| {
                    crate::theme::apply_to(ui.ctx(), &tokens);
                    s.poll();
                    ui.horizontal_top(|ui| {
                        for pane in [1, other] {
                            ui.allocate_ui(egui::vec2(590.0, 480.0), |ui| {
                                show(ui, s, pane, &tokens);
                            });
                        }
                    });
                },
                s,
            );
        harness.run_steps(4);
        for pane in [1, other] {
            let state = harness.state_mut().layout.state_mut(pane).expect("pane");
            state.tree.focused = None;
            state.listing.select_only(Some("f.txt"), 1);
        }
        harness
            .get_all_by_label("Pane actions")
            .next()
            .expect("the first pane's header")
            .hover();
        harness.run_steps(3);
        harness
            .get_all_by_label("Show current folder in the tree")
            .min_by(|a, b| a.rect().left().total_cmp(&b.rect().left()))
            .expect("the first pane's target")
            .click();
        harness.run_steps(4);
        let layout = &harness.state().layout;
        let (first, second) = (
            layout.state(1).expect("pane"),
            layout.state(other).expect("pane"),
        );
        assert_eq!(first.tree.focused, VfsUri::parse("/d").ok());
        assert_eq!(second.tree.focused, None);
        assert!(first.listing.is_selected("f.txt"));
    }

    #[test]
    fn closing_a_terminal_does_not_render_or_restart_the_removed_pane() {
        use egui_kittest::kittest::Queryable;
        for tokens in [Tokens::dark(), Tokens::light()] {
            let mut s = ready_session();
            s.registry =
                fm_engine::Registry::from_specs(fm_engine::commands::specs()).expect("registry");
            s.layout
                .split(1, fm_layout::Axis::Horizontal, 0.5)
                .expect("split");
            s.layout.state_mut(1).expect("pane").kind = PaneKind::Terminal;
            let mut harness = egui_kittest::Harness::builder()
                .with_size(egui::vec2(640.0, 480.0))
                .build_ui_state(
                    move |ui, s: &mut Session| {
                        crate::theme::apply_to(ui.ctx(), &tokens);
                        let _ = show(ui, s, 1, &tokens);
                    },
                    s,
                );
            harness.run_steps(2);
            harness.state_mut().notice = None;
            harness.get_by_label("Pane actions").hover();
            harness.run_steps(2);
            harness.get_by_label("Close pane").click();
            harness.run_steps(2);
            let s = harness.state();
            assert!(s.layout.state(1).is_none());
            assert!(s.terminal(1).is_none());
            assert!(
                s.notice.is_none(),
                "unexpected close notice: {:?}",
                s.notice
            );
        }
    }

    #[test]
    fn the_header_zoom_zooms_only_its_own_pane_for_every_kind() {
        use egui_kittest::kittest::Queryable;
        for tokens in [Tokens::dark(), Tokens::light()] {
            for kind in PaneKind::ALL {
                let mut s = ready_session();
                s.registry = fm_engine::Registry::from_specs(fm_engine::commands::specs())
                    .expect("registry");
                let other = s
                    .layout
                    .split(1, fm_layout::Axis::Horizontal, 0.5)
                    .expect("split");
                s.layout.state_mut(1).expect("pane").kind = kind;
                let mut harness = egui_kittest::Harness::builder()
                    .with_size(egui::vec2(700.0, 480.0))
                    .build_ui_state(
                        move |ui, s: &mut Session| {
                            crate::theme::apply_to(ui.ctx(), &tokens);
                            let _ = show(ui, s, 1, &tokens);
                        },
                        s,
                    );
                harness.run_steps(2);
                let scale = |h: &egui_kittest::Harness<'_, Session>, pane| {
                    fm_engine::pane_scale_cmds::pane_scale(h.state(), pane).expect("pane")
                };
                let what = match kind {
                    PaneKind::Terminal => "terminal",
                    PaneKind::Content => "content",
                    _ => "pane",
                };
                let (zoom_in, zoom_out) = (format!("Zoom {what} in"), format!("Zoom {what} out"));
                let reset = |percent: &str| format!("Reset {what} zoom ({percent})");
                assert!(
                    harness.query_by_label(&zoom_in).is_none(),
                    "{kind:?}: the controls stay hidden until the magnifier is clicked"
                );
                harness.get_by_label("Pane actions").hover();
                harness.run_steps(2);
                let magnifier = harness.get_by_label("Zoom").rect();
                let picker = harness.get_by_label(&format!("{}   ", kind.label())).rect();
                assert!(
                    magnifier.right() <= picker.left()
                        && (magnifier.center().y - picker.center().y).abs() < 2.0,
                    "{kind:?}: the magnifier is among the icons, before the pane type"
                );
                let min = crate::theme::MIN_TARGET;
                assert!(
                    magnifier.width() >= min && magnifier.height() >= min,
                    "{kind:?}: 24x24 target, got {magnifier:?}"
                );
                harness.get_by_label("Zoom").click();
                harness.run_steps(2);
                let (plus, middle, minus) = (
                    harness.get_by_label(&zoom_in).rect(),
                    harness.get_by_label(&reset("100%")).rect(),
                    harness.get_by_label(&zoom_out).rect(),
                );
                assert!(
                    plus.bottom() <= middle.top() && middle.bottom() <= minus.top(),
                    "{kind:?}: + above the percentage above −"
                );
                for r in [plus, middle, minus] {
                    assert!(r.width() >= min && r.height() >= min, "{kind:?}: {r:?}");
                }
                harness.get_by_label(&zoom_in).click();
                harness.run_steps(2);
                assert!((scale(&harness, 1) - 1.2).abs() < 1e-4, "{kind:?}");
                // The percentage grows to the left: magnifier and popup stay where they are.
                let zoomed = harness.get_by_label("Zoom, 120%").rect();
                assert_eq!(zoomed.right_bottom(), magnifier.right_bottom(), "{kind:?}");
                assert!(zoomed.left() < magnifier.left(), "{kind:?}");
                assert_eq!(harness.get_by_label(&zoom_in).rect(), plus, "{kind:?}");
                assert_eq!(scale(&harness, other), 1.0, "{kind:?}: other pane");
                // Zoomed: the percentage is on the button itself, not only a colour.
                harness.get_by_label("Zoom, 120%");
                for _ in 0..2 {
                    harness.get_by_label(&zoom_out).click();
                    harness.run_steps(2);
                }
                assert!(scale(&harness, 1) < 1.0, "{kind:?}");
                let shown = format!("{:.0}%", scale(&harness, 1) * 100.0);
                let label = format!("Zoom, {shown}");
                assert_eq!(
                    harness.get_by_label(&label).rect(),
                    zoomed,
                    "{kind:?}: {shown}"
                );
                assert_eq!(
                    harness.get_by_label(&zoom_in).rect(),
                    plus,
                    "{kind:?}: {shown}"
                );
                harness.get_by_label(&reset(&shown)).click();
                harness.run_steps(2);
                assert_eq!(scale(&harness, 1), 1.0, "{kind:?}");
                harness.get_by_label("Zoom");
            }
        }
    }

    #[test]
    fn the_header_maximize_button_toggles_its_own_pane_for_every_kind() {
        use egui::accesskit::Toggled;
        use egui_kittest::kittest::{NodeT, Queryable};
        for tokens in [Tokens::dark(), Tokens::light()] {
            for kind in PaneKind::ALL {
                let mut s = ready_session();
                s.registry = fm_engine::Registry::from_specs(fm_engine::commands::specs())
                    .expect("registry");
                let other = s
                    .layout
                    .split(1, fm_layout::Axis::Horizontal, 0.5)
                    .expect("split");
                s.layout.state_mut(1).expect("pane").kind = kind;
                s.layout.focus_pane(other).expect("focus");
                let mut harness = egui_kittest::Harness::builder()
                    .with_size(egui::vec2(900.0, 480.0))
                    .build_ui_state(
                        move |ui, s: &mut Session| {
                            crate::theme::apply_to(ui.ctx(), &tokens);
                            let _ = show(ui, s, 1, &tokens);
                        },
                        s,
                    );
                harness.run_steps(2);
                harness.get_by_label("Pane actions").hover();
                harness.run_steps(2);
                let button = harness.get_by_label("Maximize pane");
                assert_eq!(button.accesskit_node().toggled(), Some(Toggled::False));
                let rect = button.rect();
                let picker = harness.get_by_label(&format!("{}   ", kind.label())).rect();
                let close = harness.get_by_label("Close pane").rect();
                assert!(
                    rect.right() <= picker.left() && picker.right() <= close.left(),
                    "{kind:?}: before the pane type, with close in the corner"
                );
                let min = crate::theme::MIN_TARGET;
                assert!(
                    rect.width() >= min && rect.height() >= min,
                    "{kind:?}: {rect:?}"
                );
                harness.get_by_label("Maximize pane").click();
                harness.run_steps(2);
                assert_eq!(harness.state().layout.maximized, Some(1), "{kind:?}");
                assert_eq!(harness.state().layout.focused(), 1, "{kind:?}");
                assert_eq!(
                    harness
                        .get_by_label("Maximize pane")
                        .accesskit_node()
                        .toggled(),
                    Some(Toggled::True),
                    "{kind:?}: reports the pressed state"
                );
                assert_eq!(
                    harness.get_by_label("Maximize pane").rect(),
                    rect,
                    "{kind:?}"
                );
                harness.get_by_label("Maximize pane").click();
                harness.run_steps(2);
                assert_eq!(harness.state().layout.maximized, None, "{kind:?}");
            }
            // A single pane has nothing to hide.
            let mut harness = egui_kittest::Harness::builder()
                .with_size(egui::vec2(640.0, 480.0))
                .build_ui_state(
                    move |ui, s: &mut Session| {
                        crate::theme::apply_to(ui.ctx(), &tokens);
                        let _ = show(ui, s, 1, &tokens);
                    },
                    ready_session(),
                );
            harness.run_steps(2);
            assert!(harness.query_by_label("Maximize pane").is_none());
        }
    }

    #[test]
    fn minimal_headers_keep_only_the_pane_type() {
        use egui_kittest::kittest::Queryable;
        for tokens in [Tokens::dark(), Tokens::light()] {
            // Quiet icons keep the 4.5:1 the header zoom promises (WCAG 1.4.3, 1.4.11).
            assert!(crate::theme::contrast(tokens.text_muted, tokens.panel) >= 4.5);
            for minimal in [false, true] {
                let mut s = ready_session();
                s.layout
                    .split(1, fm_layout::Axis::Horizontal, 0.5)
                    .expect("split");
                s.prefs.minimal_pane_headers = minimal;
                let mut harness = egui_kittest::Harness::builder()
                    .with_size(egui::vec2(640.0, 480.0))
                    .build_ui_state(
                        move |ui, s: &mut Session| {
                            crate::theme::apply_to(ui.ctx(), &tokens);
                            let _ = show(ui, s, 1, &tokens);
                        },
                        s,
                    );
                harness.run_steps(2);
                harness.hover_at(egui::pos2(300.0, 20.0));
                harness.run_steps(2);
                for name in ["Close pane", "Maximize pane", "Zoom", "Back", "Forward"] {
                    assert_eq!(
                        harness.query_by_label(name).is_some(),
                        !minimal,
                        "{name}, minimal {minimal}"
                    );
                }
                harness.get_by_label("Files   ");
            }
        }
    }

    #[test]
    fn ctrl_wheel_zooms_the_pane_under_the_pointer_for_every_kind() {
        let wheel_with = |lines: f32, modifiers| egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: egui::vec2(0.0, lines),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
            modifiers,
        };
        let wheel = |lines: f32| wheel_with(lines, egui::Modifiers::COMMAND);
        for kind in PaneKind::ALL {
            let mut s = ready_session();
            s.registry =
                fm_engine::Registry::from_specs(fm_engine::commands::specs()).expect("registry");
            let other = s
                .layout
                .split(1, fm_layout::Axis::Horizontal, 0.5)
                .expect("split");
            s.layout.state_mut(1).expect("pane").kind = kind;
            let tokens = Tokens::dark();
            let mut harness = egui_kittest::Harness::builder()
                .with_size(egui::vec2(640.0, 480.0))
                .build_ui_state(
                    move |ui, s: &mut Session| {
                        let _ = show(ui, s, 1, &tokens);
                    },
                    s,
                );
            harness.run_steps(2);
            let scale = |h: &egui_kittest::Harness<'_, Session>, pane| {
                fm_engine::pane_scale_cmds::pane_scale(h.state(), pane).expect("pane")
            };
            harness.hover_at(egui::pos2(320.0, 300.0));
            harness.event(wheel(1.0));
            harness.run_steps(2);
            assert!(
                (scale(&harness, 1) - 1.2).abs() < 0.01,
                "{kind:?}: one notch is one step in, got {}",
                scale(&harness, 1)
            );
            assert!((scale(&harness, other) - 1.0).abs() < 0.001);
            harness.event(wheel(-1.0));
            harness.run_steps(2);
            assert!(
                (scale(&harness, 1) - 1.0).abs() < 0.01,
                "{kind:?}: one notch back is one step out"
            );
            // A pinch arrives in small factors: one step only once they add up.
            for _ in 0..2 {
                harness.event(egui::Event::Zoom(1.06));
                harness.run_steps(1);
            }
            assert!((scale(&harness, 1) - 1.0).abs() < 0.01, "{kind:?}");
            harness.event(egui::Event::Zoom(1.06));
            harness.run_steps(2);
            assert!((scale(&harness, 1) - 1.2).abs() < 0.01, "{kind:?}");
            // Without Ctrl the wheel scrolls; it never zooms.
            harness.event(wheel_with(3.0, egui::Modifiers::NONE));
            harness.run_steps(2);
            assert!((scale(&harness, 1) - 1.2).abs() < 0.01, "{kind:?}");
            assert!(harness.state().notice.is_none(), "{kind:?}");
        }
    }

    #[test]
    fn a_double_click_on_the_header_percentage_resets_the_zoom() {
        use egui_kittest::kittest::Queryable;
        for (kind, reset) in [
            (PaneKind::Files, "Reset pane zoom (100%)"),
            (PaneKind::Content, "Reset content zoom (100%)"),
            (PaneKind::Terminal, "Reset terminal zoom (100%)"),
        ] {
            for open in [false, true] {
                let tokens = Tokens::dark();
                let mut s = ready_session();
                s.registry = fm_engine::Registry::from_specs(fm_engine::commands::specs())
                    .expect("registry");
                s.layout.state_mut(1).expect("pane").kind = kind;
                s.dispatch("pane.scale.in", &serde_json::json!({ "pane": 1 }))
                    .expect("zoom");
                let mut harness = egui_kittest::Harness::builder()
                    .with_step_dt(0.02)
                    .with_size(egui::vec2(640.0, 480.0))
                    .build_ui_state(
                        move |ui, s: &mut Session| {
                            crate::theme::apply_to(ui.ctx(), &tokens);
                            let _ = show(ui, s, 1, &tokens);
                        },
                        s,
                    );
                harness.run_steps(2);
                let scale = |h: &egui_kittest::Harness<'_, Session>| {
                    fm_engine::pane_scale_cmds::pane_scale(h.state(), 1).expect("pane")
                };
                if open {
                    harness.get_by_label("Zoom, 120%").click();
                    // Longer than a double click, so this click stands alone.
                    harness.run_steps(40);
                }
                harness.get_by_label("Zoom, 120%").click();
                harness.run_steps(1);
                assert!((scale(&harness) - 1.2).abs() < 1e-4, "one click only opens");
                harness.get_by_label("Zoom, 120%").click();
                harness.run_steps(3);
                assert_eq!(scale(&harness), 1.0, "{kind:?}, popup open: {open}");
                assert!(
                    harness.query_by_label(reset).is_none(),
                    "{kind:?}: the popup is closed"
                );
            }
        }
    }

    #[test]
    fn the_header_zoom_works_from_the_keyboard() {
        use egui_kittest::kittest::{NodeT, Queryable};
        let tokens = Tokens::dark();
        let mut s = ready_session();
        s.registry =
            fm_engine::Registry::from_specs(fm_engine::commands::specs()).expect("registry");
        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(640.0, 480.0))
            .build_ui_state(
                move |ui, s: &mut Session| {
                    crate::theme::apply_to(ui.ctx(), &tokens);
                    let _ = show(ui, s, 1, &tokens);
                },
                s,
            );
        harness.run_steps(2);
        let scale = |h: &egui_kittest::Harness<'_, Session>| {
            fm_engine::pane_scale_cmds::pane_scale(h.state(), 1).expect("pane")
        };
        harness.get_by_label("Zoom").focus();
        harness.run_steps(2);
        assert!(harness.get_by_label("Zoom").is_focused());
        assert_eq!(
            harness
                .get_by_label("Zoom")
                .accesskit_node()
                .data()
                .is_expanded(),
            Some(false)
        );
        harness.key_press(egui::Key::Enter);
        harness.run_steps(2);
        assert!(
            harness.query_by_label("Zoom pane in").is_some(),
            "Enter opens it"
        );
        assert_eq!(
            harness
                .get_by_label("Zoom")
                .accesskit_node()
                .data()
                .is_expanded(),
            Some(true)
        );
        // Tab moves from the button into the popup: zoom in comes first.
        harness.key_press(egui::Key::Tab);
        harness.run_steps(2);
        assert!(harness.get_by_label("Zoom pane in").is_focused());
        harness.key_press(egui::Key::Space);
        harness.run_steps(2);
        assert!((scale(&harness) - 1.2).abs() < 1e-4, "Space zooms in");
        harness.key_press(egui::Key::Escape);
        harness.run_steps(2);
        assert!(
            harness.query_by_label("Zoom pane in").is_none(),
            "Escape closes it"
        );
        assert!(
            harness.get_by_label("Zoom, 120%").is_focused(),
            "focus returns to the button"
        );
    }

    #[test]
    fn a_zoomed_files_pane_draws_larger_text() {
        fn text_height(shape: &egui::Shape, wanted: &str) -> Option<f32> {
            match shape {
                egui::Shape::Text(text) if text.galley.text() == wanted => {
                    Some(text.galley.size().y)
                }
                egui::Shape::Vec(shapes) => shapes.iter().find_map(|s| text_height(s, wanted)),
                _ => None,
            }
        }
        let tokens = Tokens::dark();
        let height = |zoom: f32| {
            let mut s = ready_session();
            s.layout.state_mut(1).expect("pane").view_scale = zoom;
            let ctx = egui::Context::default();
            crate::theme::apply_to(&ctx, &tokens);
            let mut found = None;
            for _ in 0..2 {
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(800.0, 600.0),
                        )),
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            let _ = show(ui, &mut s, 1, &tokens);
                        });
                    },
                );
                output.textures_delta.clear();
                found = output
                    .shapes
                    .iter()
                    .find_map(|c| text_height(&c.shape, "f.txt"));
            }
            found.expect("f.txt drawn")
        };
        let normal = height(1.0);
        let zoomed = height(2.0);
        assert!(
            zoomed > normal * 1.6,
            "row text {normal} at 100%, {zoomed} at 200%"
        );
    }

    #[test]
    fn focus_outlines_do_not_move_content() {
        fn text_positions(shapes: &[egui::epaint::ClippedShape]) -> Vec<(String, egui::Pos2)> {
            fn collect(shape: &egui::Shape, output: &mut Vec<(String, egui::Pos2)>) {
                match shape {
                    egui::Shape::Text(text) => {
                        output.push((text.galley.text().to_owned(), text.pos));
                    }
                    egui::Shape::Vec(shapes) => {
                        for shape in shapes {
                            collect(shape, output);
                        }
                    }
                    _ => {}
                }
            }
            let mut output = Vec::new();
            for shape in shapes {
                collect(&shape.shape, &mut output);
            }
            output
        }
        for tokens in [Tokens::dark(), Tokens::light()] {
            for kind in PaneKind::ALL {
                let mut s = ready_session();
                let other = s
                    .layout
                    .split(1, fm_layout::Axis::Horizontal, 0.5)
                    .expect("split");
                s.layout.state_mut(1).expect("pane").kind = kind;
                let ctx = egui::Context::default();
                crate::theme::apply_to(&ctx, &tokens);
                let mut render = |focused| {
                    s.layout.focus_pane(focused).expect("focus");
                    let mut output = ctx.run_ui(
                        egui::RawInput {
                            screen_rect: Some(egui::Rect::from_min_size(
                                egui::Pos2::ZERO,
                                egui::vec2(800.0, 600.0),
                            )),
                            ..Default::default()
                        },
                        |ctx| {
                            egui::CentralPanel::default().show(ctx, |ui| {
                                let _ = show(ui, &mut s, 1, &tokens);
                            });
                        },
                    );
                    output.textures_delta.clear();
                    text_positions(&output.shapes)
                };
                render(other);
                let inactive = render(other);
                render(1);
                let active = render(1);
                assert!(!active.is_empty(), "{kind:?}");
                assert_eq!(inactive, active, "{kind:?}: focus moved pane text");
                assert_eq!(active, render(other), "{kind:?}: blur moved pane text");
            }
        }
    }

    #[test]
    fn pane_renders_headless_in_both_palettes() {
        for tokens in [Tokens::dark(), Tokens::light()] {
            let mut s = ready_session();
            let ctx = egui::Context::default();
            crate::theme::apply_to(&ctx, &tokens);
            let mut output = ctx.run_ui(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let open = show(ui, &mut s, 1, &tokens);
                    assert!(open.is_none());
                });
            });
            output.textures_delta.clear();
        }
    }

    #[test]
    fn media_pane_renders_in_both_palettes() {
        for tokens in [Tokens::dark(), Tokens::light()] {
            let mut s = ready_session();
            s.layout.state_mut(1).expect("pane").kind = PaneKind::Media;
            let ctx = egui::Context::default();
            crate::theme::apply_to(&ctx, &tokens);
            let mut output = ctx.run_ui(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    assert!(show(ui, &mut s, 1, &tokens).is_none());
                });
            });
            assert!(!output.shapes.is_empty());
            output.textures_delta.clear();
        }
    }

    #[test]
    fn a_press_on_a_popup_over_a_pane_does_not_focus_that_pane() {
        let tokens = Tokens::dark();
        let mut s = ready_session();
        let second = s
            .layout
            .split(1, fm_layout::Axis::Horizontal, 0.5)
            .expect("split");
        s.layout.focus_pane(1).expect("focus");
        let ctx = egui::Context::default();
        let at = egui::pos2(100.0, 100.0);
        let frame = |s: &mut Session, events: Vec<egui::Event>| {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(800.0, 600.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let _ = show(ui, s, second, &tokens);
                    });
                    egui::Area::new(egui::Id::NULL.with("menu"))
                        .order(egui::Order::Foreground)
                        .fixed_pos(egui::pos2(0.0, 0.0))
                        .show(ctx, |ui| {
                            ui.set_min_size(egui::vec2(400.0, 400.0));
                            let _ = ui.button("Paste");
                        });
                },
            );
            out.textures_delta.clear();
        };
        frame(&mut s, vec![]);
        frame(&mut s, vec![egui::Event::PointerMoved(at)]);
        frame(
            &mut s,
            vec![egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert_eq!(s.layout.focused(), 1, "the popup swallowed the press");
    }

    #[test]
    fn split_survives_a_narrow_frame() {
        let tokens = Tokens::dark();
        let mut s = ready_session();
        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.set_max_width(200.0);
                let open = show(ui, &mut s, 1, &tokens);
                assert!(open.is_none());
            });
        });
        output.textures_delta.clear();
    }

    #[test]
    fn arrows_in_the_listing_do_not_move_the_tree_cursor() {
        let tokens = Tokens::dark();
        let mut s = ready_session();
        let d = VfsUri::parse("/d").expect("uri");
        if let Some(p) = s.layout.state_mut(1) {
            p.tree.focused = Some(d.clone());
            p.tree.active = false;
        }
        let ctx = egui::Context::default();
        let frame = |s: &mut Session, events: Vec<egui::Event>| {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(800.0, 600.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let _ = show(ui, s, 1, &tokens);
                    });
                },
            );
            out.textures_delta.clear();
        };
        frame(&mut s, vec![]);
        frame(&mut s, vec![]);
        assert!(
            ctx.memory(|m| m.focused()).is_none(),
            "the tree grabbed focus"
        );
        let down = egui::Event::Key {
            key: egui::Key::ArrowDown,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        frame(&mut s, vec![down]);
        let p = s.layout.state(1).expect("pane");
        assert_eq!(p.tree.focused.as_ref(), Some(&d));
        assert!(p.listing.focused_row > 0, "the listing cursor moved");
    }

    #[test]
    fn up_walks_from_the_first_entry_through_parent_to_the_current_row() {
        let tokens = Tokens::dark();
        let mut s = ready_session();
        let ctx = egui::Context::default();
        let key = |k| egui::Event::Key {
            key: k,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let frame = |s: &mut Session, events: Vec<egui::Event>| {
            let mut opened = None;
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(800.0, 600.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        opened = show(ui, s, 1, &tokens);
                    });
                },
            );
            out.textures_delta.clear();
            opened
        };
        frame(&mut s, vec![]);
        assert!(frame(&mut s, vec![key(egui::Key::ArrowUp)]).is_none());
        assert!(s.layout.state(1).is_some_and(|p| p.listing.on_parent));
        let opened = frame(&mut s, vec![key(egui::Key::Enter)]);
        assert_eq!(opened, VfsUri::parse("/d").expect("uri").parent());
        // Up from `..` reaches `.`; activating `.` does not navigate.
        assert!(frame(&mut s, vec![key(egui::Key::ArrowUp)]).is_none());
        let p = s.layout.state(1).expect("pane");
        assert!(p.listing.on_current && !p.listing.on_parent);
        assert_eq!(frame(&mut s, vec![key(egui::Key::Enter)]), None);
        // Down returns to `..`, and Home comes back to `.`.
        frame(&mut s, vec![key(egui::Key::ArrowDown)]);
        assert!(s.layout.state(1).is_some_and(|p| p.listing.on_parent));
        frame(&mut s, vec![key(egui::Key::Home)]);
        assert!(s.layout.state(1).is_some_and(|p| p.listing.on_current));
    }

    #[test]
    fn arrow_keys_leave_the_listing_alone_while_preferences_is_open() {
        let tokens = Tokens::dark();
        let mut s = ready_session();
        let ctx = egui::Context::default();
        let key = |k| egui::Event::Key {
            key: k,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let frame = |s: &mut Session, events: Vec<egui::Event>| {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(800.0, 600.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let _ = show(ui, s, 1, &tokens);
                    });
                    crate::preferences::show(ctx, s, &tokens);
                },
            );
            out.textures_delta.clear();
        };
        frame(&mut s, vec![]);
        let cursor = |s: &Session| {
            s.layout.state(1).map(|p| {
                (
                    p.listing.focused_row,
                    p.listing.on_parent,
                    p.listing.on_current,
                )
            })
        };
        let before = cursor(&s);
        s.preferences_open = true;
        frame(&mut s, vec![]);
        for k in [egui::Key::ArrowDown, egui::Key::ArrowUp, egui::Key::End] {
            frame(&mut s, vec![key(k)]);
        }
        assert_eq!(cursor(&s), before, "Preferences owns the keys");
        s.preferences_open = false;
        frame(&mut s, vec![]);
        frame(&mut s, vec![key(egui::Key::ArrowUp)]);
        assert_ne!(
            cursor(&s),
            before,
            "the listing takes them again once it closes"
        );
    }

    #[test]
    fn an_empty_directory_starts_with_the_cursor_on_the_current_row() {
        let tokens = Tokens::dark();
        let mut s = Session::default();
        let mem = MemFs::new();
        mem.mkdirs_str("/e").expect("mkdirs");
        s.backends.register(Arc::new(mem));
        let uri = VfsUri::parse("/e").expect("uri");
        s.layout.state_mut(1).expect("pane").location = uri.clone();
        s.submit_read(uri.clone()).expect("submit");
        let deadline = Instant::now() + Duration::from_secs(5);
        while !s.dirs.state(&uri).is_ready() {
            s.poll();
            assert!(Instant::now() < deadline, "read never ready");
            std::thread::sleep(Duration::from_millis(5));
        }
        let ctx = egui::Context::default();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let _ = show(ui, &mut s, 1, &tokens);
            });
        });
        out.textures_delta.clear();
        assert!(s.layout.state(1).is_some_and(|p| p.listing.on_current));
    }

    /// Red "First use of widget ID" boxes egui paints when two widgets share an id.
    fn id_clashes(shapes: &[egui::epaint::ClippedShape]) -> Vec<String> {
        fn texts(shape: &egui::Shape, out: &mut Vec<String>) {
            match shape {
                egui::Shape::Vec(all) => all.iter().for_each(|s| texts(s, out)),
                egui::Shape::Text(t) if t.galley.text().contains(" use of ") => {
                    out.push(t.galley.text().to_string());
                }
                _ => {}
            }
        }
        let mut out = Vec::new();
        shapes.iter().for_each(|s| texts(&s.shape, &mut out));
        out
    }

    /// Panes of a split are drawn into sibling areas (as `fm-app` does); controls that do not
    /// name their pane must still get ids of their own.
    #[test]
    fn two_panes_showing_the_same_do_not_share_widget_ids() {
        let tokens = Tokens::dark();
        let log = "2024-05-01 10:00:00 INFO a\n2024-05-01 10:00:01 ERROR b\n";
        let markdown = "# T\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n```rust\nfn x() {}\n```\n";
        for (name, bytes) in [
            ("data.csv", "code,name\nNL,Nederland\nBE,Belgie\n"),
            ("app.log", log),
            ("notes.md", markdown),
            ("data.json", "{\"a\": [1, 2, 3]}"),
            ("plain.txt", "one\ntwo\n"),
        ] {
            let mem = MemFs::new();
            mem.mkdirs_str("/w").expect("mkdirs");
            mem.put_str(&format!("/w/{name}"), bytes.as_bytes())
                .expect("put");
            let mut s = Session::new().expect("session");
            s.backends.register(Arc::new(mem));
            let dir = VfsUri::parse("/w").expect("uri");
            let st = s.layout.state_mut(1).expect("pane");
            st.location = dir.clone();
            st.listing.on_parent = false;
            st.listing.on_current = false;
            s.submit_read(dir).expect("submit");
            for _ in 0..2 {
                s.layout.focus_pane(1).expect("focus");
                s.dispatch("view.content.toggle", &serde_json::json!({}))
                    .expect("content");
            }
            let panes: Vec<_> = s.layout.panes().into_iter().filter(|p| *p != 1).collect();
            let deadline = Instant::now() + Duration::from_secs(20);
            let shown = |s: &Session| {
                panes.iter().all(|p| {
                    s.content_slot(*p).is_some_and(|slot| {
                        slot.subject().is_some_and(|e| e.name == name)
                            && !matches!(slot.body(), fm_engine::content_cmds::Body::Loading)
                    })
                })
            };
            while !shown(&s) {
                s.poll();
                assert!(Instant::now() < deadline, "{name} never shown");
                std::thread::sleep(Duration::from_millis(5));
            }
            let ctx = egui::Context::default();
            for _ in 0..3 {
                let input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1600.0, 700.0),
                    )),
                    ..Default::default()
                };
                let mut out = ctx.run_ui(input, |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let full = ui.available_rect_before_wrap();
                        let (left, right) = full.split_left_right_at_fraction(0.5);
                        for (rect, pane) in [left, right].into_iter().zip(&panes) {
                            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
                            let _ = show(&mut child, &mut s, *pane, &tokens);
                        }
                    });
                });
                out.textures_delta.clear();
                assert_eq!(id_clashes(&out.shapes), Vec::<String>::new(), "{name}");
            }
        }
    }
}
