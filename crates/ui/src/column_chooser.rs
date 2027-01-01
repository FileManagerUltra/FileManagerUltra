//! The Details column chooser: a searchable list of every column with a check each, beside the
//! listing it belongs to, or over it when the pane is too narrow. It stays open between
//! changes; each check, preset and move applies at once (`view.details.columns`). Escape or
//! Close leaves it.

use egui::{Rect, Ui};
use fm_engine::Session;
use fm_layout::{ColumnGroup, ColumnId, ColumnPreset, ColumnSource, DetailsColumns, PaneId};

use crate::find_bar::note_button;
use crate::kit::Glyph;
use crate::theme::{MIN_TARGET, Tokens};

/// Where the open chooser goes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Place {
    pub rect: Rect,
    /// Beside the listing, which gives up the width; otherwise over it.
    pub docked: bool,
}

/// The chooser's place in `area`, the room the listing has (unit-tested).
fn place_in(area: Rect, wanted: f32) -> Place {
    let docked = area.width() - wanted >= crate::listing_details::MIN_NAME_W;
    Place {
        rect: area.with_min_x((area.right() - wanted).max(area.left())),
        docked,
    }
}

/// Where to draw the chooser of `pane`; `None` while it is closed.
pub(crate) fn place(ui: &Ui, s: &Session, pane: PaneId, tokens: &Tokens) -> Option<Place> {
    s.column_chooser(pane)?;
    Some(place_in(
        ui.available_rect_before_wrap(),
        tokens.font_size * 18.0,
    ))
}

/// The columns whose label contains `search`, any case, in catalogue order per group. Name is
/// always shown, so it is not offered; `skip` is listed elsewhere.
fn matches(search: &str, skip: &[ColumnId]) -> Vec<(ColumnGroup, Vec<ColumnId>)> {
    let wanted = search.trim().to_lowercase();
    ColumnGroup::ALL
        .into_iter()
        .filter_map(|group| {
            let ids: Vec<ColumnId> = ColumnId::ALL
                .iter()
                .copied()
                .filter(|c| c.group() == group && *c != ColumnId::Name && !skip.contains(c))
                .filter(|c| c.label().to_lowercase().contains(&wanted))
                .collect();
            (!ids.is_empty()).then_some((group, ids))
        })
        .collect()
}

fn focus_key(pane: PaneId) -> egui::Id {
    egui::Id::NULL.with(("fm-column-chooser-keys", pane))
}

/// Whether something in the chooser had the keyboard a frame ago. egui takes the focus away
/// from a field as Escape arrives, so the focus itself is gone by then.
fn had_keyboard(ui: &Ui, pane: PaneId) -> bool {
    let now = ui.ctx().cumulative_pass_nr();
    ui.data(|d| d.get_temp::<u64>(focus_key(pane)))
        .is_some_and(|pass| now.saturating_sub(pass) <= 1)
}

fn close(ui: &Ui, s: &mut Session, pane: PaneId) {
    if had_keyboard(ui, pane) {
        // Back to the rows: nothing keeps the focus of a widget that is no longer drawn.
        ui.memory_mut(|m| {
            if let Some(id) = m.focused() {
                m.surrender_focus(id);
            }
        });
    }
    s.dispatch_or_notice(
        "view.details.choose",
        &serde_json::json!({"pane": pane, "open": false}),
    );
}

/// Escape closes the chooser from anywhere in its pane; a quick filter in use comes first.
/// Call before the rows handle their keys.
pub(crate) fn escape(ui: &Ui, s: &mut Session, pane: PaneId, pane_focused: bool) {
    if s.column_chooser(pane).is_none()
        // Escape first ends the drag of a column.
        || crate::column_reorder::held(ui, pane).is_some()
        || crate::dialog_style::dialog_open(ui.ctx())
        || egui::Popup::is_any_open(ui.ctx())
    {
        return;
    }
    let filtering = s
        .layout
        .state(pane)
        .is_some_and(|p| p.listing.filter.is_some());
    let from_rows = pane_focused && !filtering && !ui.ctx().text_edit_focused();
    if (had_keyboard(ui, pane) || from_rows)
        && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
    {
        close(ui, s, pane);
    }
}

/// The small arrow after the Details headings that opens and closes the chooser.
pub(crate) fn button(ui: &mut Ui, s: &mut Session, pane: PaneId, rect: Rect, tokens: &Tokens) {
    if rect.width() < 8.0 {
        return;
    }
    let open = s.column_chooser(pane).is_some();
    let response = ui.interact(
        rect,
        egui::Id::NULL.with(("fm-columns-button", pane)),
        egui::Sense::click(),
    );
    note_button(ui, &response);
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, open, "Columns"));
    let lit = response.hovered() || response.has_focus();
    let fill = if response.hovered() {
        Some(tokens.hover_bg)
    } else {
        open.then_some(tokens.selection_bg)
    };
    if let Some(fill) = fill {
        ui.painter()
            .rect_filled(rect.shrink(2.0), tokens.corner_radius, fill);
    }
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect.shrink(1.0),
            tokens.corner_radius,
            egui::Stroke::new(tokens.border_width.max(1.5), tokens.accent),
            egui::StrokeKind::Inside,
        );
    }
    let color = if open {
        tokens.accent_text
    } else if lit {
        tokens.text
    } else {
        tokens.text_muted
    };
    let (c, k) = (rect.center(), tokens.zoom);
    ui.painter().add(egui::Shape::convex_polygon(
        vec![
            c + egui::vec2(-3.5, -1.5) * k,
            c + egui::vec2(3.5, -1.5) * k,
            c + egui::vec2(0.0, 2.5) * k,
        ],
        color,
        egui::Stroke::NONE,
    ));
    if response.on_hover_text("Choose columns").clicked() {
        s.dispatch_or_notice(
            "view.details.choose",
            &serde_json::json!({"pane": pane, "open": !open}),
        );
    }
}

/// Draw the chooser in `place`.
pub(crate) fn show(ui: &mut Ui, s: &mut Session, pane: PaneId, place: Place, tokens: &Tokens) {
    // Closed while the listing was drawn.
    if s.column_chooser(pane).is_none() {
        return;
    }
    if place.docked {
        ui.scope_builder(
            egui::UiBuilder::new()
                .id_salt("column-chooser")
                .max_rect(place.rect),
            |ui| panel(ui, s, pane, place.rect, tokens),
        );
    } else {
        // Its own layer, so clicks and the wheel do not reach the rows below it.
        let style = ui.style().clone();
        egui::Area::new(ui.scope_id().with(("column-chooser-over", pane)))
            .order(egui::Order::Middle)
            .fixed_pos(place.rect.min)
            .show(ui.ctx(), |ui| {
                ui.set_style(style);
                panel(ui, s, pane, place.rect, tokens);
            });
    }
}

fn panel(ui: &mut Ui, s: &mut Session, pane: PaneId, rect: Rect, tokens: &Tokens) {
    ui.set_clip_rect(rect.intersect(ui.clip_rect()));
    // Takes the clicks between the controls.
    ui.interact(
        rect,
        egui::Id::NULL.with(("fm-column-chooser", pane)),
        egui::Sense::CLICK | egui::Sense::DRAG,
    );
    ui.painter().rect_filled(rect, 0.0, tokens.panel);
    ui.painter().vline(
        rect.left(),
        rect.y_range(),
        egui::Stroke::new(tokens.border_width, tokens.border),
    );
    let inner = rect.shrink2(egui::vec2(tokens.padding + 2.0, tokens.padding));
    ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
        ui.set_min_size(inner.size());
        contents(ui, s, pane, tokens);
    });
}

fn contents(ui: &mut Ui, s: &mut Session, pane: PaneId, tokens: &Tokens) {
    let Some(chooser) = s.column_chooser(pane) else {
        return;
    };
    let (mut search, focus) = (chooser.search.clone(), chooser.focus);
    let Some(set) = s.layout.state(pane).map(|p| p.details.clone()) else {
        return;
    };
    let mut keys = false;
    let mut leave = false;
    let row = ui.spacing().interact_size.y.max(MIN_TARGET);
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), row),
        egui::Layout::right_to_left(egui::Align::Center),
        |ui| {
            let r = crate::kit::icon_only(ui, true, Glyph::Cross, "Close columns (Esc)");
            note_button(ui, &r);
            keys |= r.has_focus();
            leave = r.clicked();
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.label(egui::RichText::new("Columns").strong().color(tokens.text));
            });
        },
    );
    let field = ui.add(
        egui::TextEdit::singleline(&mut search)
            .id(egui::Id::NULL.with(("fm-column-search", pane)))
            .hint_text("Search columns")
            // Room for the magnifier.
            .margin(egui::Margin {
                left: 24,
                right: 4,
                top: 4,
                bottom: 4,
            })
            .char_limit(fm_engine::column_chooser_cmds::MAX_SEARCH)
            .desired_width(f32::INFINITY),
    );
    crate::kit::paint(
        ui.painter(),
        Glyph::Search,
        egui::pos2(field.rect.left() + 13.0, field.rect.center().y),
        12.0,
        tokens.text_muted,
    );
    ui.ctx()
        .accesskit_node_builder(field.id, |node| node.set_label("Search columns"));
    if focus {
        field.request_focus();
    }
    keys |= field.has_focus();
    if focus || field.changed() {
        s.set_column_search(&search);
    }
    ui.add_space(tokens.padding);

    let mut next: Option<DetailsColumns> = None;
    presets(ui, &set, &mut next, &mut keys, tokens);
    ui.add_space(tokens.padding);
    let mut moved: Option<ColumnId> = None;
    let mut list = List {
        pane,
        set: &set,
        next: &mut next,
        moved: &mut moved,
        keys: &mut keys,
    };
    let footer = row + tokens.padding * 2.0;
    let searching = !search.trim().is_empty();
    // The standard columns come first, always in the same place; the groups hold the rest.
    let standard: Vec<ColumnId> = if searching {
        Vec::new()
    } else {
        DetailsColumns::default()
            .columns()
            .iter()
            .map(|c| c.id)
            .collect()
    };
    let groups = matches(&search, &standard);
    egui::ScrollArea::vertical()
        .id_salt("column-list")
        .auto_shrink([false, false])
        .max_height((ui.available_height() - footer).max(row))
        .show(ui, |ui| {
            if groups.is_empty() {
                let none = ui.label(tokens.muted("No matching columns"));
                ui.ctx().accesskit_node_builder(none.id, |node| {
                    node.set_live(egui::accesskit::Live::Polite);
                });
            }
            if !standard.is_empty() {
                checks(ui, &mut list, &standard, tokens);
                ui.separator();
            }
            for (group, ids) in &groups {
                if searching {
                    ui.label(tokens.muted(group.label()));
                    checks(ui, &mut list, ids, tokens);
                    ui.add_space(tokens.padding);
                    continue;
                }
                let shown = ids.iter().filter(|c| set.contains(**c)).count();
                let from_files = ids.iter().all(|c| c.source() == ColumnSource::Content);
                let title = if shown > 0 {
                    format!("{} ({shown})", group.label())
                } else {
                    group.label().to_string()
                };
                let head = egui::CollapsingHeader::new(title)
                    .id_salt(group.label())
                    .default_open(shown > 0)
                    .show(ui, |ui| {
                        if from_files {
                            ui.label(tokens.muted("Local files only"));
                        }
                        checks(ui, &mut list, ids, tokens);
                    });
                note_button(ui, &head.header_response);
                *list.keys |= head.header_response.has_focus();
            }
        });
    ui.separator();
    let reset = ui
        .button("Reset to default columns")
        .on_hover_text("Show the standard columns at their automatic widths");
    note_button(ui, &reset);
    keys |= reset.has_focus();
    let name = reset.clicked().then_some(0.0);
    if name.is_some() {
        next = Some(DetailsColumns::default());
    }
    if let Some(next) = next {
        crate::listing_details::dispatch_columns(s, pane, &next, name);
        if let Some(id) = moved {
            crate::listing_details::reveal(ui, pane, id);
        }
    }
    if keys {
        let now = ui.ctx().cumulative_pass_nr();
        ui.data_mut(|d| d.insert_temp(focus_key(pane), now));
    }
    if leave {
        close(ui, s, pane);
    }
}

/// The built-in sets, with the one shown now or Custom.
fn presets(
    ui: &mut Ui,
    set: &DetailsColumns,
    next: &mut Option<DetailsColumns>,
    keys: &mut bool,
    tokens: &Tokens,
) {
    let windows = cfg!(windows);
    let current = ColumnPreset::of(set, windows);
    let shown = current.map_or("Custom", ColumnPreset::label);
    ui.spacing_mut().interact_size.y = ui.spacing().interact_size.y.max(MIN_TARGET);
    ui.horizontal(|ui| {
        ui.label(tokens.muted("Preset"));
        let mut by_key = false;
        let mut chosen = None;
        let combo = egui::ComboBox::from_id_salt("column-preset")
            .selected_text(shown)
            .width(ui.available_width() - ui.spacing().item_spacing.x)
            .show_ui(ui, |ui| {
                for preset in ColumnPreset::ALL {
                    let r = ui.selectable_label(current == Some(preset), preset.label());
                    note_button(ui, &r);
                    *keys |= r.has_focus();
                    if r.clicked() {
                        by_key = r.has_focus();
                        chosen = Some(preset);
                        ui.close();
                    }
                }
            })
            .response;
        note_button(ui, &combo);
        *keys |= combo.has_focus();
        combo.widget_info(|| {
            let mut info = egui::WidgetInfo::labeled(egui::Role::ComboBox, true, "Preset");
            info.current_text_value = Some(shown.to_owned());
            info
        });
        if let Some(preset) = chosen {
            *next = Some(set.with_preset(preset, windows));
            // The list is gone; the keyboard goes back to what opened it.
            if by_key {
                combo.request_focus();
            }
        }
    });
}

/// What the column rows show and change.
struct List<'a> {
    pane: PaneId,
    set: &'a DetailsColumns,
    next: &'a mut Option<DetailsColumns>,
    /// The column a Move button moved.
    moved: &'a mut Option<ColumnId>,
    keys: &'a mut bool,
}

fn checks(ui: &mut Ui, list: &mut List<'_>, ids: &[ColumnId], tokens: &Tokens) {
    let height = tokens.row_height.max(MIN_TARGET);
    for id in ids {
        let size = egui::vec2(ui.available_width(), height);
        let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
        // Named ids: the Move buttons come and go without renaming the rows below.
        ui.scope_builder(
            egui::UiBuilder::new()
                .id_salt(("column", id.as_str()))
                .max_rect(rect)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
            |ui| {
                ui.spacing_mut().interact_size.y = height;
                column_row(ui, list, *id, rect, tokens);
            },
        );
    }
}

/// The check of one column. A shown column has its Move buttons at the right end while the
/// pointer or the keyboard is in the row, so Tab goes from the check to them.
fn column_row(ui: &mut Ui, list: &mut List<'_>, id: ColumnId, rect: Rect, tokens: &Tokens) {
    let at = egui::Id::NULL.with(("fm-column-row-keys", list.pane));
    let had_keys = ui.data(|d| d.get_temp::<ColumnId>(at)) == Some(id);
    let position = list.set.position(id);
    let lit = had_keys || ui.rect_contains_pointer(rect);
    let place = position.filter(|_| lit && list.set.columns().len() > 1);
    let buttons = MIN_TARGET * 2.0 + 4.0;
    let mut check = rect;
    if place.is_some() {
        check.max.x = (rect.right() - buttons - 4.0).max(rect.left());
    }
    let mut has_keys = ui
        .scope_builder(
            egui::UiBuilder::new()
                .id_salt("check")
                .max_rect(check)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
            |ui| {
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                check_box(ui, list, id, tokens)
            },
        )
        .inner;
    if let Some(ix) = place {
        has_keys |= ui
            .scope_builder(
                egui::UiBuilder::new()
                    .id_salt("move")
                    .max_rect(rect.with_min_x(check.right() + 4.0))
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
                |ui| move_buttons(ui, list, id, ix, tokens),
            )
            .inner;
    }
    if has_keys {
        *list.keys = true;
        ui.data_mut(|d| d.insert_temp(at, id));
    } else if had_keys {
        ui.data_mut(|d| d.remove::<ColumnId>(at));
    }
}

/// Move left and Move right for the column at `ix`. Returns whether one has the keyboard.
fn move_buttons(
    ui: &mut Ui,
    list: &mut List<'_>,
    id: ColumnId,
    ix: usize,
    tokens: &Tokens,
) -> bool {
    ui.spacing_mut().item_spacing.x = 4.0;
    let count = list.set.columns().len();
    let mut button = |glyph, side: &str, slot: Option<usize>| {
        let sense = if slot.is_some() {
            egui::Sense::click()
        } else {
            egui::Sense::hover()
        };
        let (rect, r) = ui.allocate_exact_size(egui::Vec2::splat(MIN_TARGET), sense);
        let name = format!("Move {} {side}", id.label());
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, slot.is_some(), &name));
        note_button(ui, &r);
        if slot.is_some() && r.hovered() {
            ui.painter()
                .rect_filled(rect, tokens.corner_radius, tokens.hover_bg);
        }
        if r.has_focus() {
            ui.painter().rect_stroke(
                rect,
                tokens.corner_radius,
                egui::Stroke::new(tokens.border_width.max(1.5), tokens.accent),
                egui::StrokeKind::Inside,
            );
        }
        let color = if slot.is_some() {
            tokens.text
        } else {
            tokens.border
        };
        crate::kit::paint(ui.painter(), glyph, rect.center(), 13.0, color);
        let r = crate::kit::always_tip(
            r,
            &format!("Move {side} (column {} of {count} after Name)", ix + 1),
        );
        if r.clicked()
            && let Some(next) = slot.and_then(|slot| list.set.moved(id, slot))
        {
            *list.next = Some(next);
            *list.moved = Some(id);
        }
        r
    };
    let left = button(Glyph::Back, "left", ix.checked_sub(1));
    let right = button(Glyph::Forward, "right", (ix + 1 < count).then_some(ix + 2));
    // At an end the pressed button turns off; the keyboard stays in the row.
    if left.clicked() && left.has_focus() && ix == 1 {
        right.request_focus();
    } else if right.clicked() && right.has_focus() && ix + 2 == count {
        left.request_focus();
    }
    left.has_focus() || right.has_focus()
}

/// Returns whether the check has the keyboard.
fn check_box(ui: &mut Ui, list: &mut List<'_>, id: ColumnId, tokens: &Tokens) -> bool {
    let mut on = list.set.contains(id);
    let full = !on && list.set.columns().len() >= fm_layout::MAX_DETAILS_COLUMNS;
    // An empty box must stand out from the panel (WCAG 1.4.11); a ticked one is filled.
    let mark = ui.visuals().extreme_bg_color;
    let widgets = &mut ui.visuals_mut().widgets;
    widgets.inactive.bg_stroke = egui::Stroke::new(tokens.border_width.max(1.0), tokens.text_muted);
    if on {
        for w in [
            &mut widgets.inactive,
            &mut widgets.hovered,
            &mut widgets.active,
        ] {
            w.bg_fill = tokens.accent;
            w.bg_stroke.color = tokens.accent;
            w.fg_stroke = egui::Stroke::new(2.0, mark);
        }
    }
    let label = egui::RichText::new(id.label()).color(tokens.text);
    let r = ui
        .add_enabled(!full, egui::Checkbox::new(&mut on, label))
        .on_disabled_hover_text(format!(
            "At most {} columns; clear one first",
            fm_layout::MAX_DETAILS_COLUMNS
        ));
    let r = if id.source() == ColumnSource::Content {
        r.on_hover_text("Read from the file; local files only")
    } else {
        r
    };
    note_button(ui, &r);
    if r.changed() {
        *list.next = Some(list.set.toggled(id));
    }
    r.has_focus()
}

#[cfg(test)]
#[allow(clippy::expect_used)]
pub(crate) mod tests {
    use super::*;
    use egui_kittest::kittest::{NodeT, Queryable};

    #[test]
    fn it_docks_only_where_the_listing_keeps_its_minimum() {
        let area = |w: f32| Rect::from_min_size(egui::pos2(10.0, 0.0), egui::vec2(w, 300.0));
        let wide = place_in(area(400.0), 240.0);
        assert!(wide.docked && wide.rect.width() == 240.0 && wide.rect.right() == 410.0);
        let narrow = place_in(area(399.0), 240.0);
        assert!(!narrow.docked && narrow.rect.width() == 240.0);
        // Never wider than the listing itself.
        assert_eq!(place_in(area(100.0), 240.0).rect, area(100.0));
    }

    #[test]
    fn search_finds_labels_in_any_case_and_nothing_else() {
        let found = matches(" DATE TAKEN ", &[]);
        assert_eq!(found, vec![(ColumnGroup::Times, vec![ColumnId::DateTaken])]);
        assert!(matches("no such column", &[]).is_empty());
        let all: usize = matches("", &[]).iter().map(|(_, ids)| ids.len()).sum();
        assert_eq!(all, ColumnId::ALL.len() - 1);
        assert!(matches("name", &[]).iter().all(|(_, ids)| !ids.is_empty()));
    }

    /// Pane 1 in Details view on a folder of five files, `width` wide.
    pub(crate) fn harness(width: f32) -> egui_kittest::Harness<'static, Session> {
        let mut s = Session::new().expect("session");
        let mem = fm_testkit::MemFs::new();
        mem.mkdirs_str("/d").expect("mkdirs");
        for i in 0..5 {
            mem.put_str(&format!("/d/f{i}.txt"), b"x").expect("put");
        }
        s.backends.register(std::sync::Arc::new(mem));
        let pane = s.layout.focused();
        let uri = fm_vfs::VfsUri::parse("/d").expect("uri");
        s.layout.state_mut(pane).expect("pane").location = uri.clone();
        s.submit_read(uri.clone()).expect("read");
        while !s.dirs.state(&uri).is_ready() {
            s.poll();
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        s.dispatch("view.mode.details", &serde_json::json!({}))
            .expect("details");
        let tokens = Tokens::dark();
        let mut h = egui_kittest::Harness::builder()
            .with_size(egui::vec2(width, 600.0))
            .build_ui_state(
                move |ui, s: &mut Session| {
                    crate::theme::apply_to(ui.ctx(), &tokens);
                    s.poll();
                    let pane = s.layout.focused();
                    let _ = crate::listing::show(ui, s, pane, &tokens, true);
                },
                s,
            );
        h.run_steps(4);
        h
    }

    pub(crate) fn columns(h: &egui_kittest::Harness<'_, Session>) -> DetailsColumns {
        let s = h.state();
        s.layout
            .state(s.layout.focused())
            .expect("pane")
            .details
            .clone()
    }

    fn is_open(h: &egui_kittest::Harness<'_, Session>) -> bool {
        h.state()
            .column_chooser(h.state().layout.focused())
            .is_some()
    }

    #[test]
    fn several_columns_change_in_one_visit_by_mouse_and_search() {
        for width in [900.0, 330.0] {
            let mut h = harness(width);
            let before = columns(&h);
            h.get_by_label("Columns").click();
            h.run_steps(4);
            assert!(is_open(&h));
            // The search field has the keyboard at once.
            h.event(egui::Event::Text("DATE TAKEN".into()));
            h.run_steps(4);
            assert_eq!(columns(&h), before, "searching changes nothing");
            assert!(h.query_by_label("Size").is_none(), "filtered");
            h.get_by_label("Date taken").click();
            h.run_steps(4);
            assert!(columns(&h).contains(ColumnId::DateTaken));
            let pane = h.state().layout.focused();
            assert_eq!(
                h.state().column_chooser(pane).expect("open").search,
                "DATE TAKEN"
            );
            h.state_mut().set_column_search("");
            h.run_steps(4);
            h.get_by_label("Size").click();
            h.run_steps(4);
            assert!(!columns(&h).contains(ColumnId::Size));
            assert!(columns(&h).contains(ColumnId::DateTaken));
            assert!(is_open(&h));
            h.get_by_label("Close columns (Esc)").click();
            h.run_steps(4);
            assert!(!is_open(&h));
            assert!(!columns(&h).contains(ColumnId::Size), "kept on closing");
        }
    }

    #[test]
    fn nothing_found_is_said_and_escape_returns_to_the_rows() {
        let mut h = harness(900.0);
        let pane = h.state().layout.focused();
        let before = columns(&h);
        h.get_by_label("Column headers").click_secondary();
        h.run_steps(4);
        h.event(egui::Event::Text("zzz".into()));
        h.run_steps(4);
        h.get_by_label("No matching columns");
        h.key_press(egui::Key::Escape);
        h.run_steps(4);
        assert!(!is_open(&h));
        assert_eq!(columns(&h), before);
        assert_eq!(h.ctx.memory(|m| m.focused()), None);
        // The rows have the keyboard again.
        h.key_press(egui::Key::End);
        h.run_steps(3);
        let listing = &h.state().layout.state(pane).expect("pane").listing;
        assert_eq!(listing.focused_row, 4);
        assert_eq!(listing.filter, None, "the search never typed in the filter");
    }

    #[test]
    fn keys_in_the_chooser_do_not_reach_the_rows() {
        let mut h = harness(900.0);
        let pane = h.state().layout.focused();
        h.get_by_label("Columns").click();
        h.run_steps(4);
        h.get_by_label("General").click();
        h.run_steps(20);
        h.get_by_label("Extension").focus();
        h.run_steps(2);
        assert!(crate::find_bar::owns_keyboard(&h.ctx));
        h.key_press(egui::Key::Space);
        h.run_steps(3);
        assert!(columns(&h).contains(ColumnId::Extension));
        h.key_press(egui::Key::End);
        h.run_steps(3);
        assert_ne!(
            h.state()
                .layout
                .state(pane)
                .expect("pane")
                .listing
                .focused_row,
            4
        );
        let check = h.get_by_label("Extension");
        assert_eq!(
            check.accesskit_node().toggled(),
            Some(egui::accesskit::Toggled::True)
        );
    }

    #[test]
    fn a_full_set_turns_the_other_checks_off() {
        let mut h = harness(900.0);
        let pane = h.state().layout.focused();
        let many: Vec<_> = ColumnId::ALL
            .iter()
            .filter(|c| **c != ColumnId::Name && **c != ColumnId::Extension)
            .take(fm_layout::MAX_DETAILS_COLUMNS)
            .map(|id| fm_layout::ColumnPref {
                id: *id,
                width: 0.0,
            })
            .collect();
        h.state_mut().layout.state_mut(pane).expect("pane").details =
            DetailsColumns::new(many).expect("set");
        h.get_by_label("Columns").click();
        h.run_steps(4);
        assert!(h.get_by_label("Extension").accesskit_node().is_disabled());
        assert!(!h.get_by_label("Size").accesskit_node().is_disabled());
        h.get_by_label("Reset to default columns").click();
        h.run_steps(4);
        assert_eq!(columns(&h), DetailsColumns::default());
    }

    fn ids(h: &egui_kittest::Harness<'_, Session>) -> Vec<ColumnId> {
        columns(h).columns().iter().map(|c| c.id).collect()
    }

    fn set_columns(h: &mut egui_kittest::Harness<'_, Session>, set: serde_json::Value) {
        h.state_mut()
            .dispatch("view.details.columns", &serde_json::json!({"columns": set}))
            .expect("columns");
        h.run_steps(2);
    }

    #[test]
    fn a_preset_replaces_the_columns_and_keeps_known_widths() {
        let mut h = harness(900.0);
        set_columns(
            &mut h,
            serde_json::json!([{"id": "owner"}, {"id": "size", "width": 95}]),
        );
        h.get_by_label("Columns").click();
        h.run_steps(4);
        let combo = h.get_by_role_and_label(egui::accesskit::Role::ComboBox, "Preset");
        assert_eq!(combo.value().as_deref(), Some("Custom"));
        combo.click();
        h.run_steps(4);
        h.get_by_label("Standard").click();
        h.run_steps(4);
        assert_eq!(
            ids(&h),
            [ColumnId::Size, ColumnId::Modified, ColumnId::Type]
        );
        assert_eq!(columns(&h).columns().first().map(|c| c.width), Some(95.0));
        assert!(is_open(&h));
        let combo = h.get_by_role_and_label(egui::accesskit::Role::ComboBox, "Preset");
        assert_eq!(combo.value().as_deref(), Some("Standard"));
        h.get_by_label("Reset to default columns").click();
        h.run_steps(4);
        assert_eq!(columns(&h), DetailsColumns::default());
        let combo = h.get_by_role_and_label(egui::accesskit::Role::ComboBox, "Preset");
        assert_eq!(combo.value().as_deref(), Some("Custom"));
    }

    #[test]
    fn a_preset_is_chosen_with_the_keyboard() {
        let mut h = harness(900.0);
        let pane = h.state().layout.focused();
        h.get_by_label("Columns").click();
        h.run_steps(4);
        // From the search field to the presets.
        h.key_press(egui::Key::Tab);
        h.run_steps(2);
        h.key_press(egui::Key::Space);
        h.run_steps(4);
        h.get_by_label("Music").focus();
        h.run_steps(2);
        h.key_press(egui::Key::Enter);
        h.run_steps(4);
        assert_eq!(ids(&h), ColumnPreset::Music.columns(cfg!(windows)));
        let combo = h.get_by_role_and_label(egui::accesskit::Role::ComboBox, "Preset");
        assert!(combo.accesskit_node().is_focused(), "the keyboard is back");
        h.key_press(egui::Key::Escape);
        h.run_steps(4);
        assert!(h.state().column_chooser(pane).is_none());
    }

    #[test]
    fn columns_move_with_the_keyboard_without_sorting_or_resizing() {
        let mut h = harness(900.0);
        let pane = h.state().layout.focused();
        set_columns(
            &mut h,
            serde_json::json!([{"id": "size", "width": 90}, {"id": "modified"}, {"id": "type"}]),
        );
        let sort = |h: &egui_kittest::Harness<'_, Session>| {
            h.state()
                .layout
                .state(pane)
                .expect("pane")
                .listing
                .sort
                .clone()
        };
        let before = sort(&h);
        h.get_by_label("Columns").click();
        h.run_steps(4);
        assert!(
            h.query_by_label("Move Size right").is_none(),
            "calm at rest"
        );
        h.get_by_label("Size").focus();
        h.run_steps(3);
        assert!(
            h.get_by_label("Move Size left")
                .accesskit_node()
                .is_disabled()
        );
        // The first button is off, so Tab reaches Move right.
        h.key_press(egui::Key::Tab);
        h.run_steps(2);
        assert!(
            h.get_by_label("Move Size right")
                .accesskit_node()
                .is_focused()
        );
        for _ in 0..2 {
            h.key_press(egui::Key::Enter);
            h.run_steps(3);
        }
        assert_eq!(
            ids(&h),
            [ColumnId::Modified, ColumnId::Type, ColumnId::Size]
        );
        assert_eq!(columns(&h).columns().last().map(|c| c.width), Some(90.0));
        assert_eq!(sort(&h), before);
        // At the end Move left has taken over the keyboard.
        assert!(
            h.get_by_label("Move Size left")
                .accesskit_node()
                .is_focused()
        );
        h.key_press(egui::Key::Space);
        h.run_steps(3);
        assert_eq!(
            ids(&h),
            [ColumnId::Modified, ColumnId::Size, ColumnId::Type]
        );
        let size = h.get_by_label("Move Size left").rect().size();
        assert!(size.x >= MIN_TARGET && size.y >= MIN_TARGET);
    }

    #[test]
    fn searching_reads_no_file_properties() {
        let mut h = harness(900.0);
        h.get_by_label("Columns").click();
        h.run_steps(4);
        let uri = fm_vfs::VfsUri::parse("/d").expect("uri");
        let waiting = |h: &egui_kittest::Harness<'_, Session>, id| {
            let entries = h.state().dirs.entries(&uri).expect("entries");
            entries
                .iter()
                .any(|e| fm_engine::props::pending(h.state(), e, id))
        };
        // Windows reads the shown Owner and Group columns in the background: let that end.
        let started = std::time::Instant::now();
        while waiting(&h, ColumnId::Owner) {
            assert!(started.elapsed().as_secs() < 20, "the owners are read");
            std::thread::sleep(std::time::Duration::from_millis(5));
            h.step();
        }
        let generation = h.state().props.generation();
        for text in ["camera", " model", "zzz"] {
            h.event(egui::Event::Text(text.into()));
            h.run_steps(4);
            assert_eq!(h.state().props.queued(), 0, "{text}");
            assert_eq!(h.state().props.generation(), generation, "{text}");
        }
        assert!(!waiting(&h, ColumnId::CameraModel));
    }
}
