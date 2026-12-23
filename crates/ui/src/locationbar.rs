//! Pane location bar: a clickable path that turns into an editor with directory
//! completion and history (`nav.goto`). All navigation goes through engine commands.

use egui::{Id, Key, Modifiers, RichText, Ui};
use fm_engine::Session;
use fm_engine::goto_cmds::{Suggestion, SuggestionKind};
use fm_layout::PaneId;

use crate::theme::Tokens;

const MAX_ROWS: usize = 10;

fn popup_rect_id(pane: PaneId) -> Id {
    Id::NULL.with(("fm-locationbar-popup", pane))
}

/// Whether `pane`'s location is being edited.
pub fn is_editing(s: &Session, pane: PaneId) -> bool {
    s.path_edit.as_ref().is_some_and(|e| e.pane == pane)
}

/// The path as a header label. Clicking it starts editing.
pub fn show_label(ui: &mut Ui, s: &mut Session, pane: PaneId, tokens: &Tokens, focused: bool) {
    let Some(path) = s
        .layout
        .state(pane)
        .map(|p| fm_engine::item_cmds::display_path(&p.location))
    else {
        return;
    };
    let location = s.layout.state(pane).map(|p| p.location.clone());
    // Inside an archive, the part from the archive file on carries the archive colour.
    let split = location
        .as_ref()
        .and_then(|l| archive_split(l, &path))
        .filter(|at| *at < path.len());
    let base_color = if focused {
        tokens.accent_text
    } else {
        tokens.text_muted
    };
    let mut job = egui::text::LayoutJob::default();
    let mut append = |part: &str, color: egui::Color32| {
        job.append(
            part,
            0.0,
            egui::TextFormat {
                font_id: tokens.font(),
                color,
                ..Default::default()
            },
        );
    };
    match split.and_then(|at| path.split_at_checked(at)) {
        Some((head, tail)) => {
            append(head, base_color);
            append(tail, tokens.archive);
        }
        None => append(&path, base_color),
    }
    // The whole remaining header width is one selectable text area: a drag starting on
    // the text or in the empty space beside it selects (Ctrl+C copies the text, see
    // `has_text_selection`), while a plain click anywhere opens the editor.
    let size = egui::vec2(ui.available_width(), ui.spacing().interact_size.y);
    let sense = egui::Sense::click_and_drag() - egui::Sense::FOCUSABLE;
    let (rect, response) = ui.allocate_exact_size(size, sense);
    job.wrap = egui::text::TextWrapping::truncate_at_width(rect.width());
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    let galley_pos = egui::pos2(rect.left(), rect.center().y - galley.size().y / 2.0);
    let response = response.on_hover_text(format!(
        "{path}\nClick or Ctrl+L to type a path; drag over it to select"
    ));
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &path));
    if ui.is_rect_visible(rect) {
        if crate::select_scope::selectable(ui) {
            egui::text_selection::LabelSelectionState::label_text_selection(
                ui,
                &response,
                galley_pos,
                galley,
                base_color,
                egui::Stroke::NONE,
            );
        } else {
            ui.painter()
                .add(egui::epaint::TextShape::new(galley_pos, galley, base_color));
        }
    }
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
    }
    if response.clicked() {
        let _ = s.layout.focus_pane(pane);
        s.dispatch_or_notice("nav.goto", &serde_json::Value::Null);
    }
}

/// Whether text is selected in a label (such as the path bar): Ctrl+C then copies that
/// text instead of the selected files.
pub fn has_text_selection(ctx: &egui::Context) -> bool {
    ctx.with_plugin::<egui::text_selection::LabelSelectionState, _>(|state| state.has_selection())
        .unwrap_or(false)
}

/// Where the outermost archive file's name starts in `shown` (the display path of
/// `location`), when `location` is inside an archive.
fn archive_split(location: &fm_vfs::VfsUri, shown: &str) -> Option<usize> {
    let mut outer = fm_engine::archive_cmds::container_of(location)?.container;
    let mut guard = 0;
    while let Some(r) = fm_engine::archive_cmds::container_of(&outer) {
        outer = r.container;
        guard += 1;
        if guard > 16 {
            return None;
        }
    }
    let name = outer.file_name()?;
    let archive_shown = fm_engine::item_cmds::display_path(&outer);
    shown
        .starts_with(&archive_shown)
        .then(|| archive_shown.len().saturating_sub(name.len()))
}

/// The path editor with its suggestion popup. Call only while [`is_editing`].
pub fn show_editor(ui: &mut Ui, s: &mut Session, pane: PaneId, tokens: &Tokens) {
    s.refresh_suggestions();
    let id = Id::NULL.with(("fm-locationbar", pane));
    let ctx = ui.ctx().clone();

    // Keys that would otherwise move the caret or the widget focus are taken first.
    let (esc, enter, tab, up, down) = ui.input_mut(|i| {
        (
            i.consume_key(Modifiers::NONE, Key::Escape),
            i.consume_key(Modifiers::NONE, Key::Enter),
            i.consume_key(Modifiers::NONE, Key::Tab),
            i.consume_key(Modifiers::NONE, Key::ArrowUp),
            i.consume_key(Modifiers::NONE, Key::ArrowDown),
        )
    });
    if esc {
        s.dispatch_or_notice("nav.goto.cancel", &serde_json::Value::Null);
        return;
    }
    if let Some(edit) = s.path_edit.as_mut() {
        if down {
            edit.step(1);
        }
        if up {
            edit.step(-1);
        }
        if tab {
            complete_with_tab(edit);
        }
    }
    let Some(edit) = s.path_edit.as_mut() else {
        return;
    };

    let mut text = edit.text.clone();
    let focus_pending = edit.focus_pending;
    let caret_to_end = edit.caret_to_end;
    let frame = egui::Frame::NONE
        .fill(tokens.panel)
        .stroke(egui::Stroke::new(
            tokens.border_width.max(1.5),
            tokens.accent,
        ))
        .corner_radius(tokens.corner_radius)
        .inner_margin(egui::Margin::symmetric(tokens.padding as i8, 2));
    let mut edit_rect = ui.available_rect_before_wrap();
    let output = frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        let response = ui.add(
            egui::TextEdit::singleline(&mut text)
                .id(id)
                .font(tokens.font())
                .frame(egui::Frame::NONE)
                .desired_width(f32::INFINITY),
        );
        ui.ctx()
            .accesskit_node_builder(id, |node| node.set_label("Address"));
        if focus_pending {
            response.request_focus();
        }
        if response.has_focus() {
            ui.memory_mut(|m| {
                m.set_focus_lock_filter(
                    id,
                    egui::EventFilter {
                        tab: true,
                        vertical_arrows: true,
                        escape: true,
                        ..Default::default()
                    },
                );
            });
        }
        if caret_to_end {
            let mut state = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
            let end = egui::text::CCursor::new(text.chars().count());
            state
                .cursor
                .set_char_range(Some(egui::text::CCursorRange::one(end)));
            state.store(ui.ctx(), id);
        }
        response
    });
    let response = output.inner;
    edit_rect = edit_rect.intersect(output.response.rect);

    if let Some(edit) = s.path_edit.as_mut() {
        if edit.text != text {
            edit.text = text.clone();
            edit.selected = None;
        }
        edit.focus_pending = false;
        edit.caret_to_end = false;
    }

    if enter {
        let chosen = s
            .path_edit
            .as_ref()
            .and_then(|e| {
                e.selected
                    .and_then(|i| e.suggestions.get(i))
                    .map(|x| x.text.clone())
            })
            .unwrap_or(text);
        s.dispatch_or_notice("nav.goto.commit", &serde_json::json!({ "path": chosen }));
        return;
    }

    let status = match s.reach.looking_for(pane) {
        Some(host) => Some(Status::Looking(host.to_string())),
        None => s
            .path_edit
            .as_ref()
            .and_then(|e| e.problem())
            .map(|why| Status::Problem(why.to_string())),
    };
    let clicked_row = match status {
        Some(status) => {
            let rect = show_status(&ctx, &status, pane, tokens, edit_rect);
            ctx.data_mut(|d| d.insert_temp(popup_rect_id(pane), rect));
            None
        }
        None => show_popup(&ctx, s, pane, tokens, edit_rect),
    };

    let over_popup = ctx
        .data(|d| d.get_temp::<egui::Rect>(popup_rect_id(pane)))
        .is_some_and(|r| ctx.input(|i| i.pointer.interact_pos().is_some_and(|p| r.contains(p))));
    if !focus_pending && !response.has_focus() && !over_popup && clicked_row.is_none() {
        s.dispatch_or_notice("nav.goto.cancel", &serde_json::Value::Null);
        return;
    }

    match clicked_row {
        Some((chosen, SuggestionKind::History)) => {
            s.dispatch_or_notice("nav.goto.commit", &serde_json::json!({ "path": chosen }));
        }
        Some((chosen, SuggestionKind::Dir)) => {
            if let Some(edit) = s.path_edit.as_mut() {
                edit.set_text(chosen);
                edit.focus_pending = true;
            }
        }
        None => {}
    }
}

/// Tab: take the highlighted suggestion, else extend the text to the common prefix of the
/// directory suggestions (like a shell), else start highlighting.
fn complete_with_tab(edit: &mut fm_engine::goto_cmds::PathEdit) {
    match tab_completion(&edit.text, &edit.suggestions, edit.selected) {
        Some(text) => edit.set_text(text),
        None => edit.step(1),
    }
}

/// What Tab turns `text` into: the highlighted suggestion, or the longest start the
/// folder suggestions share when that is longer than `text`. `None`: highlight the next one.
pub(crate) fn tab_completion(
    text: &str,
    suggestions: &[Suggestion],
    selected: Option<usize>,
) -> Option<String> {
    if let Some(sug) = selected.and_then(|i| suggestions.get(i)) {
        return Some(sug.text.clone());
    }
    let dirs: Vec<&str> = suggestions
        .iter()
        .filter(|x| x.kind == SuggestionKind::Dir)
        .map(|x| x.text.as_str())
        .collect();
    let first = dirs.first()?;
    let mut common = first.to_string();
    for other in dirs.iter().skip(1) {
        let keep = common
            .chars()
            .zip(other.chars())
            .take_while(|(a, b)| a.eq_ignore_ascii_case(b))
            .count();
        common = common.chars().take(keep).collect();
    }
    (common.chars().count() > text.chars().count()).then_some(common)
}

/// Moves a highlight over `len` suggestions by `delta`, through "nothing highlighted".
pub(crate) fn step_highlight(selected: Option<usize>, len: usize, delta: isize) -> Option<usize> {
    let n = len as isize;
    let next = selected.map_or(-1, |i| i as isize) + delta;
    (n > 0 && (0..n).contains(&next))
        .then(|| usize::try_from(next).ok())
        .flatten()
}

/// What became of the server typed last.
enum Status {
    Looking(String),
    Problem(String),
}

/// The search for a typed server, or why it failed, in the place of the suggestions: Enter
/// visibly did something. Returns where it is.
fn show_status(
    ctx: &egui::Context,
    status: &Status,
    pane: PaneId,
    tokens: &Tokens,
    anchor: egui::Rect,
) -> egui::Rect {
    let text = |t: String| RichText::new(t).font(tokens.font());
    egui::Area::new(popup_rect_id(pane).with("status"))
        .order(egui::Order::Foreground)
        .fixed_pos(anchor.left_bottom() + egui::vec2(0.0, 2.0))
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style())
                .inner_margin(egui::Margin::symmetric(10, 8))
                .show(ui, |ui| {
                    ui.set_width((anchor.width() - 22.0).max(160.0));
                    match status {
                        Status::Looking(host) => {
                            ui.horizontal_wrapped(|ui| {
                                ui.add(crate::spinner::Spinner::new());
                                ui.label(text(format!("Looking for {host}…")).color(tokens.text));
                                ui.label(text("Esc to stop".into()).color(tokens.text_muted));
                            });
                        }
                        Status::Problem(why) => {
                            let said = ui.label(text(why.clone()).color(tokens.error));
                            ui.ctx().accesskit_node_builder(said.id, |node| {
                                node.set_live(egui::accesskit::Live::Polite);
                            });
                        }
                    }
                });
        })
        .response
        .rect
}

/// The suggestion list under the editor. Returns the row clicked this frame, if any.
fn show_popup(
    ctx: &egui::Context,
    s: &Session,
    pane: PaneId,
    tokens: &Tokens,
    edit_rect: egui::Rect,
) -> Option<(String, SuggestionKind)> {
    let edit = s.path_edit.as_ref()?;
    if edit.suggestions.is_empty() {
        ctx.data_mut(|d| d.remove::<egui::Rect>(popup_rect_id(pane)));
        return None;
    }
    let (clicked, rect) = suggestion_list(
        ctx,
        popup_rect_id(pane).with("area"),
        tokens,
        edit_rect,
        &edit.suggestions,
        edit.selected,
        "Go to this location",
    );
    ctx.data_mut(|d| d.insert_temp(popup_rect_id(pane), rect));
    clicked
        .and_then(|i| edit.suggestions.get(i))
        .map(|sug| (sug.text.clone(), sug.kind))
}

/// A list of path suggestions under `anchor` (a text field), at most [`MAX_ROWS`] rows, the
/// highlighted one kept in view; recent locations are muted. Returns the row clicked this
/// frame, if any, and where the list is.
pub(crate) fn suggestion_list(
    ctx: &egui::Context,
    id: Id,
    tokens: &Tokens,
    anchor: egui::Rect,
    suggestions: &[Suggestion],
    selected: Option<usize>,
    hover: &str,
) -> (Option<usize>, egui::Rect) {
    let mut clicked = None;
    // Keep the highlighted row inside the visible window of rows.
    let first = selected.map_or(0, |i| (i + 1).saturating_sub(MAX_ROWS));
    let area = egui::Area::new(id)
        .order(egui::Order::Foreground)
        .fixed_pos(anchor.left_bottom() + egui::vec2(0.0, 2.0))
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_min_width(anchor.width().max(160.0));
                ui.set_max_width(anchor.width().max(160.0));
                for (i, sug) in suggestions.iter().enumerate().skip(first).take(MAX_ROWS) {
                    let shown = match &sug.name {
                        Some(name) => format!("{}  –  {name}", sug.text),
                        None => sug.text.clone(),
                    };
                    let label = match sug.kind {
                        SuggestionKind::Dir => RichText::new(shown).font(tokens.font()),
                        SuggestionKind::History => RichText::new(shown)
                            .font(tokens.font())
                            .color(tokens.text_muted),
                    };
                    let row = ui
                        .selectable_label(selected == Some(i), label)
                        .on_hover_text(hover);
                    if selected == Some(i) {
                        row.scroll_to_me(None);
                    }
                    if row.clicked() {
                        clicked = Some(i);
                    }
                }
            });
        });
    (clicked, area.response.rect)
}

#[cfg(test)]
mod tests {
    use super::*;
    use fm_engine::Session;

    #[test]
    #[allow(clippy::expect_used)]
    fn editor_renders_headless_in_both_palettes() {
        for tokens in [Tokens::dark(), Tokens::light()] {
            let mut s = Session::new().expect("session");
            s.dispatch_or_notice("nav.goto", &serde_json::Value::Null);
            let pane = s.layout.focused();
            assert!(is_editing(&s, pane));
            let ctx = egui::Context::default();
            crate::theme::apply_to(&ctx, &tokens);
            for _ in 0..3 {
                let mut out = ctx.run_ui(egui::RawInput::default(), |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        if is_editing(&s, pane) {
                            show_editor(ui, &mut s, pane, &tokens);
                        }
                    });
                });
                out.textures_delta.clear();
            }
        }
    }

    /// Clicking on the path text itself (not only the space beside it) starts editing.
    #[test]
    #[allow(clippy::expect_used)]
    fn clicking_the_path_text_starts_editing() {
        use egui_kittest::Harness;
        use egui_kittest::kittest::Queryable;
        let s = Session::new().expect("session");
        let pane = s.layout.focused();
        let path = s
            .layout
            .state(pane)
            .map(|p| fm_engine::item_cmds::display_path(&p.location))
            .expect("pane path");
        let tokens = Tokens::dark();
        let mut h = Harness::builder()
            .with_size(egui::vec2(600.0, 60.0))
            .build_ui_state(
                move |ui, s: &mut Session| {
                    crate::theme::apply_to(ui.ctx(), &tokens);
                    if !is_editing(s, pane) {
                        ui.horizontal(|ui| show_label(ui, s, pane, &tokens, true));
                    }
                },
                s,
            );
        let on_text = h.get_by_label(&path).rect().center();
        h.hover_at(on_text);
        h.run();
        h.drag_at(on_text);
        h.run();
        h.drop_at(on_text);
        h.run();
        assert!(is_editing(h.state(), pane), "a click on the text edits");
    }

    /// Dragging over the path text selects it without a click first, and does not start
    /// editing.
    #[test]
    #[allow(clippy::expect_used)]
    fn dragging_over_the_path_text_selects_it() {
        use egui_kittest::Harness;
        use egui_kittest::kittest::Queryable;
        let s = Session::new().expect("session");
        let pane = s.layout.focused();
        let path = s
            .layout
            .state(pane)
            .map(|p| fm_engine::item_cmds::display_path(&p.location))
            .expect("pane path");
        let tokens = Tokens::dark();
        let mut h = Harness::builder()
            .with_size(egui::vec2(600.0, 60.0))
            .build_ui_state(
                move |ui, s: &mut Session| {
                    crate::theme::apply_to(ui.ctx(), &tokens);
                    if !is_editing(s, pane) {
                        ui.horizontal(|ui| show_label(ui, s, pane, &tokens, true));
                    }
                },
                s,
            );
        let rect = h.get_by_label(&path).rect();
        let start = egui::pos2(rect.left() + 1.0, rect.center().y);
        let end = egui::pos2(rect.right() - 1.0, rect.center().y);
        assert!(!has_text_selection(&h.ctx), "nothing selected yet");
        h.hover_at(start);
        h.run();
        h.drag_at(start);
        h.run();
        for step in 1..=4 {
            h.hover_at(start + (end - start) * (step as f32 / 4.0));
            h.run();
        }
        h.drop_at(end);
        h.run();
        assert!(
            !is_editing(h.state(), pane),
            "a drag selects, it does not edit"
        );
        assert!(has_text_selection(&h.ctx), "the path text is selected");
    }

    /// A drag that starts in the empty space after the path, leftwards over the text,
    /// selects the end of the path.
    #[test]
    #[allow(clippy::expect_used)]
    fn dragging_from_the_empty_space_selects_too() {
        use egui_kittest::Harness;
        use egui_kittest::kittest::Queryable;
        let s = Session::new().expect("session");
        let pane = s.layout.focused();
        let path = s
            .layout
            .state(pane)
            .map(|p| fm_engine::item_cmds::display_path(&p.location))
            .expect("pane path");
        let tokens = Tokens::dark();
        let mut h = Harness::builder()
            .with_size(egui::vec2(900.0, 60.0))
            .build_ui_state(
                move |ui, s: &mut Session| {
                    crate::theme::apply_to(ui.ctx(), &tokens);
                    if !is_editing(s, pane) {
                        ui.horizontal(|ui| show_label(ui, s, pane, &tokens, true));
                    }
                },
                s,
            );
        let rect = h.get_by_label(&path).rect();
        let start = egui::pos2(rect.right() - 2.0, rect.center().y);
        let end = egui::pos2(rect.left() + 2.0, rect.center().y);
        h.hover_at(start);
        h.run();
        h.drag_at(start);
        h.run();
        for step in 1..=4 {
            h.hover_at(start + (end - start) * (step as f32 / 4.0));
            h.run();
        }
        h.drop_at(end);
        h.run();
        assert!(
            !is_editing(h.state(), pane),
            "a drag selects, it does not edit"
        );
        assert!(has_text_selection(&h.ctx), "the path text is selected");
    }
}
