//! The row height a Files pane chose for itself (capability `listing-view-modes`), and
//! keeping the cursor in view when rows change height.

use egui::{Id, Ui};
use fm_engine::Session;
use fm_layout::{PaneDensity, PaneId};

use crate::theme::Tokens;

/// The pane's own density; Inherit when it has none.
pub(crate) fn of(s: &Session, pane: PaneId) -> PaneDensity {
    s.layout
        .state(pane)
        .map_or(PaneDensity::Inherit, |p| p.density)
}

/// `tokens` with the row height of `density`. The target grows with larger text and wider
/// line spacing and never shrinks; the pane's zoom scales it like everything else.
pub(crate) fn apply(tokens: &Tokens, density: PaneDensity) -> Tokens {
    let mut t = *tokens;
    if let Some(target) = density.row_height() {
        let zoom = tokens.zoom.max(0.1);
        let text = tokens.font_size / zoom / Tokens::dark().font_size;
        let spacing = tokens.line_spacing / Tokens::ROW_SPACING;
        t.row_height = (target * text.max(1.0) * spacing.max(1.0) * zoom)
            .round()
            .max((tokens.font_size * 1.2).ceil());
    }
    t
}

/// What was on screen last frame.
#[derive(Clone, Copy)]
struct Seen {
    pitch: f32,
    /// The cursor row was in view.
    cursor: bool,
    /// The highest offset the scroll area allowed.
    bottom: f32,
    /// Scroll here in the next frame, when the scroll area knows the new height: an offset
    /// past the old one springs back.
    again: Option<f32>,
}

fn key(pane: PaneId) -> Id {
    Id::NULL.with(("fm-list-cursor-seen", pane))
}

/// Whether rows have another height than last frame, with the cursor in view then.
pub(crate) fn changed_with_cursor(ui: &Ui, pane: PaneId, pitch: f32) -> bool {
    ui.data(|d| d.get_temp::<Seen>(key(pane)))
        .is_some_and(|seen| seen.cursor && (seen.pitch - pitch).abs() > f32::EPSILON)
}

/// The offset that keeps the cursor row in view after rows changed height, moving the first
/// row as little as possible. `None` when nothing changed or the cursor was out of view.
pub(crate) fn follow(
    ui: &Ui,
    pane: PaneId,
    pitch: f32,
    cursor: usize,
    scroll: f32,
    view: f32,
) -> Option<f32> {
    let mut seen = ui.data(|d| d.get_temp::<Seen>(key(pane)))?;
    let offset = if changed_with_cursor(ui, pane, pitch) {
        let offset = keep(scroll / seen.pitch.max(1.0) * pitch, cursor, pitch, view);
        ui.ctx().request_repaint();
        seen.again = Some(offset);
        offset.min(seen.bottom)
    } else {
        seen.again.take()?
    };
    ui.data_mut(|d| d.insert_temp(key(pane), seen));
    Some(offset)
}

/// `offset` moved just enough to show the row `cursor` (unit-tested).
fn keep(offset: f32, cursor: usize, pitch: f32, view: f32) -> f32 {
    let top = cursor as f32 * pitch;
    offset.max(top + pitch - view).min(top).max(0.0)
}

/// Note after painting whether the cursor row is in view, and how far the rows scroll.
pub(crate) fn remember(ui: &Ui, pane: PaneId, pitch: f32, cursor: bool, bottom: f32) {
    ui.data_mut(|d| {
        let again = d
            .get_temp::<Seen>(key(pane))
            .filter(|seen| seen.pitch != pitch)
            .and_then(|seen| seen.again);
        d.insert_temp(
            key(pane),
            Seen {
                pitch,
                cursor,
                bottom,
                again,
            },
        );
    });
}

/// The densities as a radio group for `pane`; closes the menu it is in.
pub fn menu(ui: &mut Ui, s: &mut Session, pane: PaneId) {
    let current = of(s, pane);
    for density in PaneDensity::ALL {
        let tip = match density {
            PaneDensity::Inherit => "Follow Preferences › Appearance › Density",
            _ => "Only for this pane; text size and zoom stay as they are",
        };
        if ui
            .radio(current == density, density.label())
            .on_hover_text(tip)
            .clicked()
        {
            s.dispatch_or_notice(
                "view.density",
                &serde_json::json!({"pane": pane, "density": density.as_str()}),
            );
            ui.close();
        }
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use egui_kittest::kittest::Queryable;
    use fm_vfs::VfsUri;

    #[test]
    fn targets_grow_with_text_spacing_and_zoom_only() {
        let row = |t: &Tokens, d| apply(t, d).row_height;
        let normal = Tokens::dark();
        assert_eq!(row(&normal, PaneDensity::Inherit), normal.row_height);
        assert_eq!(row(&normal, PaneDensity::Compact), 22.0);
        assert_eq!(row(&normal, PaneDensity::Standard), 28.0);
        assert_eq!(row(&normal, PaneDensity::Comfortable), 36.0);
        // The density of Preferences does not matter, nor does tighter spacing.
        for density in [
            fm_engine::Density::Compact,
            fm_engine::Density::Normal,
            fm_engine::Density::Comfortable,
        ] {
            let prefs = fm_engine::Prefs {
                density,
                line_spacing_pct: 100,
                ..Default::default()
            };
            let t = Tokens::resolve_with(&prefs, true);
            assert_eq!(row(&t, PaneDensity::Standard), 28.0);
        }
        // Larger text and wider spacing need more, zoom scales the result.
        let mut large = normal;
        large.font_size = 28.0;
        assert_eq!(row(&large, PaneDensity::Compact), 44.0);
        let mut wide = normal;
        wide.line_spacing = 2.0;
        assert!(row(&wide, PaneDensity::Compact) > 33.0);
        assert_eq!(row(&normal.scaled(2.0), PaneDensity::Standard), 56.0);
        assert_eq!(row(&normal.scaled(0.5), PaneDensity::Standard), 14.0);
        let own = apply(&normal, PaneDensity::Comfortable);
        assert_eq!(
            (own.font_size, own.padding, own.zoom),
            (normal.font_size, normal.padding, normal.zoom)
        );
    }

    #[test]
    fn the_cursor_row_is_kept_with_the_least_scrolling() {
        assert_eq!(keep(100.0, 6, 20.0, 200.0), 100.0);
        assert_eq!(keep(100.0, 20, 20.0, 200.0), 220.0);
        assert_eq!(keep(100.0, 2, 20.0, 200.0), 40.0);
        assert_eq!(keep(0.0, 0, 20.0, 5.0), 0.0);
    }

    /// Two panes beside each other on the same folder of 300 files.
    fn two_panes(view: fm_layout::ListingView) -> egui_kittest::Harness<'static, Session> {
        let mut s = Session::new().expect("session");
        let mem = fm_testkit::MemFs::new();
        for i in 0..300 {
            mem.put_str(&format!("/d/f{i:03}.txt"), b"x").expect("put");
        }
        s.backends.register(std::sync::Arc::new(mem));
        let uri = VfsUri::parse("/d").expect("uri");
        let left = s.layout.focused();
        s.layout
            .split(left, fm_layout::Axis::Horizontal, 0.5)
            .expect("split");
        for state in s.layout.states.values_mut() {
            state.location = uri.clone();
            state.view = Some(view);
            state.listing.select_only(Some("f200.txt"), 200);
            state.listing.reveal_cursor = true;
        }
        s.submit_read(uri.clone()).expect("read");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !s.dirs.state(&uri).is_ready() {
            s.poll();
            assert!(std::time::Instant::now() < deadline, "read never ready");
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        let mut h = egui_kittest::Harness::builder()
            .with_size(egui::vec2(900.0, 400.0))
            .build_ui_state(
                |ui, s: &mut Session| {
                    let tokens = Tokens::resolve_with(&s.prefs, true);
                    crate::theme::apply_to(ui.ctx(), &tokens);
                    let panes: Vec<PaneId> = s.layout.states.keys().copied().collect();
                    let focused = s.layout.focused();
                    ui.columns(2, |uis| {
                        for (ui, pane) in uis.iter_mut().zip(panes) {
                            ui.push_id(pane, |ui| {
                                let _ = crate::listing::show(ui, s, pane, &tokens, pane == focused);
                            });
                        }
                    });
                },
                s,
            );
        h.run_steps(4);
        h
    }

    /// Distance between two neighbouring rows in the left (0) and right (1) pane, and where
    /// the cursor row is.
    fn rows(h: &egui_kittest::Harness<'_, Session>) -> [(f32, egui::Rect); 2] {
        let find = |name: &str| -> Vec<egui::Rect> {
            let mut all: Vec<_> = h.get_all_by_label(name).map(|n| n.rect()).collect();
            all.sort_by(|a, b| a.left().total_cmp(&b.left()));
            all
        };
        let (at, before) = (find("f200.txt"), find("f199.txt"));
        assert_eq!((at.len(), before.len()), (2, 2), "in view in both panes");
        [0, 1].map(|i| (at[i].top() - before[i].top(), at[i]))
    }

    #[test]
    fn an_override_stays_while_the_other_pane_follows_preferences() {
        for view in [
            fm_layout::ListingView::Regular,
            fm_layout::ListingView::Details,
        ] {
            let mut h = two_panes(view);
            let left = *h.state().layout.states.keys().next().expect("pane");
            let area = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 400.0));
            for (own, pitch) in [("compact", 22.0), ("comfortable", 36.0), ("standard", 28.0)] {
                h.state_mut()
                    .dispatch(
                        "view.density",
                        &serde_json::json!({"pane": left, "density": own}),
                    )
                    .expect("density");
                let mut inherited = Vec::new();
                for global in ["comfortable", "compact", "normal"] {
                    h.state_mut()
                        .dispatch(
                            "prefs.set",
                            &serde_json::json!({"key": "density", "value": global}),
                        )
                        .expect("global");
                    h.run_steps(4);
                    let [(l, l_at), (r, r_at)] = rows(&h);
                    assert!((l - pitch).abs() < 0.6, "{own}/{global}: {l}");
                    assert!(area.contains_rect(l_at) && area.contains_rect(r_at));
                    inherited.push(r);
                }
                assert!(inherited[0] > inherited[2] && inherited[2] > inherited[1]);
            }
        }
    }

    #[test]
    fn clicks_and_paging_follow_the_row_height() {
        let mut h = two_panes(fm_layout::ListingView::Regular);
        let pane = h.state().layout.focused();
        let index = h
            .state()
            .layout
            .states
            .keys()
            .position(|p| *p == pane)
            .expect("pane");
        let mut pages = Vec::new();
        for own in ["compact", "comfortable"] {
            h.state_mut()
                .dispatch(
                    "view.density",
                    &serde_json::json!({"pane": pane, "density": own}),
                )
                .expect("density");
            h.run_steps(4);
            // The very top and bottom of a row still belong to it: no gaps between rows.
            for (edge, name) in [(0.5, "top"), (-0.5, "bottom")] {
                let (_, at) = rows(&h)[index];
                let y = if edge > 0.0 { at.top() } else { at.bottom() } + edge;
                h.state_mut()
                    .layout
                    .state_mut(pane)
                    .expect("pane")
                    .listing
                    .select_only(Some("f199.txt"), 199);
                let pos = egui::pos2(at.center().x, y);
                h.event(egui::Event::PointerMoved(pos));
                h.run_steps(1);
                for pressed in [true, false] {
                    h.event(egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    });
                    h.run_steps(1);
                }
                h.run_steps(2);
                let state = h.state().layout.state(pane).expect("pane");
                assert_eq!(state.listing.focused_row, 200, "{own} {name}");
            }
            h.key_press(egui::Key::PageUp);
            h.run_steps(3);
            let row = |h: &egui_kittest::Harness<'_, Session>| {
                h.state()
                    .layout
                    .state(pane)
                    .expect("pane")
                    .listing
                    .focused_row
            };
            pages.push(200 - row(&h));
            h.key_press(egui::Key::PageDown);
            h.run_steps(3);
            assert_eq!(row(&h), 200);
        }
        assert!(pages[0] > pages[1] && pages[1] > 3, "{pages:?}");
    }

    #[test]
    fn list_view_keeps_the_cursor_column_in_view() {
        let mut h = two_panes(fm_layout::ListingView::List);
        for own in ["comfortable", "compact"] {
            let panes: Vec<PaneId> = h.state().layout.states.keys().copied().collect();
            for pane in panes {
                h.state_mut()
                    .dispatch(
                        "view.density",
                        &serde_json::json!({"pane": pane, "density": own}),
                    )
                    .expect("density");
            }
            h.run_steps(4);
            assert_eq!(h.get_all_by_label("f200.txt").count(), 2, "{own}");
        }
    }
}
