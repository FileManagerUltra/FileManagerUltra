//! Scrolling of the terminal pane: the sub-line position, mouse-wheel and trackpad input
//! (speed and acceleration), the history scroll bar and its accessibility node.
//!
//! The emulator scrolls by whole lines; the pane keeps the fraction of a line on top of that
//! (`frac`, in egui memory) and draws the grid shifted by it, with the history row above the
//! view (`Snapshot::lead`) filling the gap.

use egui::accesskit::{Action, ActionData, Orientation, Role};
use egui::{Context, Id, MouseWheelUnit, Rect, Sense, Ui, pos2};
use fm_engine::Session;
use fm_layout::PaneId;
use fm_term::{Cell, Snapshot};

use crate::scrollkit::{scroll_thumb_in, thumb_top_f};
use crate::theme::{SCROLL_BAR_WIDE, Tokens};

/// Lines one wheel notch scrolls at 100 % speed.
const NOTCH_LINES: f32 = 3.0;
/// A notch within this time of the previous one in the same direction speeds the wheel up.
const BOOST_WINDOW: f64 = 0.12;
const BOOST_STEP: f32 = 0.5;
const BOOST_MAX: f32 = 4.0;
/// Time constant of the ease that spreads a notch over a few frames.
const EASE_SECS: f32 = 0.03;
/// The shortest scroll-bar handle (points).
const HANDLE_MIN: f32 = 24.0;

fn frac_id(pane: PaneId) -> Id {
    Id::NULL.with(("fm-terminal-frac", pane))
}

/// The part of a line the view is scrolled past its whole-line position, in `0.0..1.0`; always
/// 0 on the live screen and at the oldest row.
pub(crate) fn frac(ctx: &Context, pane: PaneId, snap: &Snapshot) -> f32 {
    if snap.scrollback_offset == 0 || snap.scrollback_offset >= snap.scrollback_len {
        return 0.0;
    }
    ctx.data(|d| d.get_temp::<f32>(frac_id(pane)))
        .map_or(0.0, |f| f.clamp(0.0, 0.999))
}

pub(crate) fn set_frac(ctx: &Context, pane: PaneId, frac: f32) {
    ctx.data_mut(|d| d.insert_temp(frac_id(pane), frac));
}

/// Forget the sub-line position (typing, paste, a page jump).
pub(crate) fn reset_frac(ctx: &Context, pane: PaneId) {
    set_frac(ctx, pane, 0.0);
}

/// Scroll by whole lines plus a fraction. `px` is positive towards older output. Returns the
/// lines to scroll (positive: older) and the new fraction; the view stops on the live screen
/// and on the oldest row.
pub(crate) fn carry(offset: usize, len: usize, frac: f32, px: f32, line_h: f32) -> (i64, f32) {
    let total = (frac + px / line_h.max(0.1)).clamp(-1.0e9, 1.0e9);
    let total = if total.is_nan() { 0.0 } else { total };
    let whole = total.floor();
    let mut rest = total - whole;
    let from = i64::try_from(offset).unwrap_or(i64::MAX);
    let max = i64::try_from(len).unwrap_or(i64::MAX);
    let target = from.saturating_add(whole as i64).clamp(0, max);
    if target == 0 || target == max {
        rest = 0.0;
    }
    (target - from, rest)
}

/// Scroll the pane's terminal by `px` (positive towards older output), keeping the fraction.
pub(crate) fn scroll_by_px(ctx: &Context, s: &mut Session, pane: PaneId, px: f32, line_h: f32) {
    let Some((offset, len)) = s.terminal_scroll_extent(pane) else {
        return;
    };
    let current = if offset == 0 || offset >= len {
        0.0
    } else {
        ctx.data(|d| d.get_temp::<f32>(frac_id(pane)))
            .map_or(0.0, |f| f.clamp(0.0, 0.999))
    };
    let (lines, rest) = carry(offset, len, current, px, line_h);
    if lines != 0 {
        s.terminal_scroll(pane, i32::try_from(lines).unwrap_or(i32::MAX));
    }
    set_frac(ctx, pane, rest);
}

/// The distance (points, whole physical pixels) the grid is drawn lower than its row
/// boundaries.
pub(crate) fn shift_px(frac: f32, line_h: f32, ppp: f32) -> f32 {
    let ppp = ppp.max(0.1);
    (frac * line_h * ppp).round() / ppp
}

/// The snapshot with the history row above the view as its first row, so hit-testing,
/// selection and links treat it like any visible row.
pub(crate) fn with_lead(snap: &Snapshot) -> Snapshot {
    if snap.lead.is_empty() {
        return snap.clone();
    }
    let cols = usize::from(snap.cols);
    let mut cells: Vec<Cell> = snap.lead.iter().take(cols).cloned().collect();
    cells.resize(cols, Cell::default());
    cells.extend(snap.cells.iter().cloned());
    let mut wrapped = vec![snap.lead_wrapped];
    wrapped.extend(snap.wrapped.iter().copied());
    Snapshot {
        rows: snap.rows + 1,
        cells,
        wrapped,
        cursor: snap.cursor.map(|(r, c)| (r + 1, c)),
        scrollback_offset: snap.scrollback_offset + 1,
        lead: Vec::new(),
        lead_wrapped: false,
        ..snap.clone()
    }
}

/// Wheel input classes and the speed settings that apply to them.
#[derive(Clone, Copy, Debug)]
pub(crate) struct WheelCfg {
    /// 1.0 = 100 %.
    pub speed: f32,
    pub accelerate: bool,
}

/// Mouse-wheel and trackpad state of one terminal.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Wheel {
    boost: f32,
    last_notch: f64,
    dir: f32,
    /// Distance (points, positive towards older output) still to be eased in.
    pending: f32,
}

impl Wheel {
    /// Take one wheel event. Returns the pixels to scroll right now (positive: older); notches
    /// are added to the pending distance instead and come out of [`Wheel::step`].
    ///
    /// A `Point` delta, or a fractional `Line` delta, comes from a trackpad or a
    /// high-resolution wheel: it follows the fingers one to one and is never accelerated. A
    /// whole `Line` delta is a notch of a classic wheel.
    pub fn feed(
        &mut self,
        unit: MouseWheelUnit,
        delta: f32,
        now: f64,
        cfg: WheelCfg,
        line_h: f32,
        page_h: f32,
    ) -> f32 {
        if !delta.is_finite() || delta == 0.0 {
            return 0.0;
        }
        match unit {
            MouseWheelUnit::Point => {
                (self.boost, self.dir) = (1.0, 0.0);
                delta * cfg.speed
            }
            MouseWheelUnit::Page => delta * page_h,
            MouseWheelUnit::Line if delta.fract() != 0.0 => {
                (self.boost, self.dir) = (1.0, 0.0);
                delta * NOTCH_LINES * line_h * cfg.speed
            }
            MouseWheelUnit::Line => {
                let dir = delta.signum();
                if dir != self.dir {
                    self.pending = 0.0;
                }
                let boost = if cfg.accelerate
                    && dir == self.dir
                    && self.boost >= 1.0
                    && now - self.last_notch <= BOOST_WINDOW
                {
                    (self.boost + BOOST_STEP).min(BOOST_MAX)
                } else {
                    1.0
                };
                self.boost = boost;
                self.dir = dir;
                self.last_notch = now;
                self.pending += delta * NOTCH_LINES * line_h * cfg.speed * boost;
                0.0
            }
        }
    }

    /// The part of the pending notch distance to scroll in a frame of `dt` seconds; it settles
    /// within about a tenth of a second.
    pub fn step(&mut self, dt: f32) -> f32 {
        if self.pending == 0.0 {
            return 0.0;
        }
        let share = 1.0 - (-dt.max(0.0) / EASE_SECS).exp();
        let mut take = self.pending * share;
        if (self.pending - take).abs() < 0.5 {
            take = self.pending;
        }
        self.pending -= take;
        take
    }

    pub fn is_pending(&self) -> bool {
        self.pending != 0.0
    }
}

/// Apply this frame's wheel events to the pane's scroll position. `active` is false while the
/// application owns the wheel (mouse reporting).
pub(crate) fn wheel_scroll(
    ui: &Ui,
    s: &mut Session,
    pane: PaneId,
    hovered: bool,
    active: bool,
    (line_h, rows): (f32, u16),
) {
    let ctx = ui.ctx();
    let id = Id::NULL.with(("fm-terminal-wheel", pane));
    let mut wheel = ctx.data(|d| d.get_temp::<Wheel>(id)).unwrap_or_default();
    let cfg = WheelCfg {
        speed: s.prefs.term_scroll_speed(),
        accelerate: s.prefs.terminal_wheel_acceleration,
    };
    let page_h = line_h * f32::from(rows.saturating_sub(1).max(1));
    let (events, now, dt) = ui.input(|i| (i.events.clone(), i.time, i.stable_dt));
    let mut now_px = 0.0;
    if active && hovered {
        for event in events {
            if let egui::Event::MouseWheel {
                unit,
                delta,
                modifiers,
                ..
            } = event
                && !modifiers.ctrl
                && !modifiers.command
                && !modifiers.shift
            {
                now_px += wheel.feed(unit, delta.y, now, cfg, line_h, page_h);
            }
        }
    }
    if !active {
        wheel.pending = 0.0;
    }
    now_px += wheel.step(dt);
    if wheel.is_pending() {
        ctx.request_repaint();
    }
    ctx.data_mut(|d| d.insert_temp(id, wheel));
    if now_px != 0.0 {
        scroll_by_px(ctx, s, pane, now_px, line_h);
    }
}

/// Where the scroll bar sits and how long its handle is.
pub(crate) struct BarGeometry {
    pub track: Rect,
    pub thumb: Rect,
}

/// The history bar of a pane covering `rect`, or `None` without history or on the alternate
/// screen. `position` is where the view's top row is in the retained history (0 = oldest, may
/// be fractional).
pub(crate) fn bar_geometry(
    rect: Rect,
    rows: u16,
    len: usize,
    position: f32,
) -> Option<BarGeometry> {
    if len == 0 {
        return None;
    }
    let track = Rect::from_min_max(pos2(rect.right() - SCROLL_BAR_WIDE, rect.top()), rect.max);
    let share = f32::from(rows) / (f32::from(rows) + len as f32);
    let thumb_h = (track.height() * share).max(HANDLE_MIN).min(track.height());
    let top = thumb_top_f(track.top(), track.height(), thumb_h, position, len as f32);
    let thumb = Rect::from_min_size(
        pos2(track.left() + 2.0, top),
        egui::vec2(SCROLL_BAR_WIDE - 4.0, thumb_h),
    );
    Some(BarGeometry { track, thumb })
}

/// Where the view's top row sits in the retained history: lines from the oldest row.
fn position(offset: usize, len: usize, frac: f32) -> f32 {
    (len.saturating_sub(offset)) as f32 - frac
}

fn grab_id(id: Id) -> Id {
    id.with("grab")
}

/// What an assistive technology asked of the scroll bar this frame.
#[derive(Debug, PartialEq)]
enum Request {
    /// One screen towards older output.
    Older,
    /// One screen towards newer output.
    Newer,
    /// Jump to this history position (0 = oldest row).
    SetValue(f64),
}

fn requests(ctx: &Context, id: Id) -> Vec<Request> {
    let mut found = Vec::new();
    ctx.input_mut(|i| {
        i.consume_accesskit_action_requests(id, |req| {
            match (req.action, &req.data) {
                (Action::ScrollUp, _) => found.push(Request::Older),
                (Action::ScrollDown, _) => found.push(Request::Newer),
                (Action::SetValue, Some(ActionData::NumericValue(v))) => {
                    found.push(Request::SetValue(*v));
                }
                _ => return false,
            }
            true
        });
    });
    found
}

/// Run the history scroll bar: drag the handle, click the track, answer accessibility
/// requests. The bar is registered after the grid so it takes the pointer over it; it never
/// touches the selection and nothing it receives reaches the application as a mouse report.
/// Returns what to draw, `None` while the bar is hidden.
pub(crate) fn bar(
    ui: &Ui,
    s: &mut Session,
    pane: PaneId,
    rect: Rect,
    line_h: f32,
    terminal_id: Id,
    snap: &Snapshot,
) -> Option<BarView> {
    let ctx = ui.ctx();
    let (offset, len) = s.terminal_scroll_extent(pane)?;
    if len == 0 || snap.alternate_screen {
        return None;
    }
    let id = terminal_id.with("history-bar");
    let current = frac(ctx, pane, snap);
    let geo = bar_geometry(rect, snap.rows, len, position(offset, len, current))?;
    // egui itself answers scroll requests aimed at a widget it registers, so take ours first.
    let asked = requests(ctx, id);
    // Not focusable: the keyboard keeps going to the shell.
    let response = ui.interact(geo.track, id, Sense::DRAG);
    let mut target: Option<f32> = None;
    let grab = grab_id(id);
    if response.is_pointer_button_down_on()
        && let Some(p) = response.interact_pointer_pos()
    {
        let held = ctx.data(|d| d.get_temp::<f32>(grab)).unwrap_or_else(|| {
            let held = if geo.thumb.contains(p) {
                p.y - geo.thumb.top()
            } else {
                geo.thumb.height() / 2.0
            };
            ctx.data_mut(|d| d.insert_temp(grab, held));
            held
        });
        let span = (geo.track.height() - geo.thumb.height()).max(1.0);
        let t = ((p.y - held - geo.track.top()) / span).clamp(0.0, 1.0);
        target = Some(t * len as f32);
    } else {
        ctx.data_mut(|d| d.remove_temp::<f32>(grab));
    }
    for request in asked {
        let here = target.unwrap_or_else(|| position(offset, len, current));
        target = Some(match request {
            Request::Older => here - f32::from(snap.rows.saturating_sub(1).max(1)),
            Request::Newer => here + f32::from(snap.rows.saturating_sub(1).max(1)),
            Request::SetValue(v) if v.is_finite() => v as f32,
            Request::SetValue(_) => here,
        });
    }
    if let Some(top) = target {
        let wanted_offset = len as f32 - top.clamp(0.0, len as f32);
        let px = (wanted_offset - (offset as f32 + current)) * line_h;
        if px != 0.0 {
            scroll_by_px(ctx, s, pane, px, line_h);
        }
    }
    // The geometry and the node follow the position the bar has just set.
    let (offset, len) = s.terminal_scroll_extent(pane).unwrap_or((offset, len));
    let current = if offset == 0 || offset >= len {
        0.0
    } else {
        ctx.data(|d| d.get_temp::<f32>(frac_id(pane)))
            .unwrap_or(0.0)
    };
    let here = position(offset, len, current);
    let thumb = bar_geometry(rect, snap.rows, len, here).map_or(geo.thumb, |g| g.thumb);
    ctx.accesskit_node_builder(id, |node| {
        node.set_role(Role::ScrollBar);
        node.set_bounds(egui::accesskit::Rect {
            x0: f64::from(geo.track.min.x),
            y0: f64::from(geo.track.min.y),
            x1: f64::from(geo.track.max.x),
            y1: f64::from(geo.track.max.y),
        });
        node.set_orientation(Orientation::Vertical);
        node.set_label("Terminal history");
        node.set_min_numeric_value(0.0);
        node.set_max_numeric_value(len as f64);
        node.set_numeric_value(len.saturating_sub(offset) as f64);
        node.set_controls(vec![terminal_id.accesskit_id()]);
        node.add_action(Action::ScrollUp);
        node.add_action(Action::ScrollDown);
        node.add_action(Action::SetValue);
    });
    let hot = response.hovered() || response.dragged() || response.is_pointer_button_down_on();
    Some(BarView { thumb, hot })
}

/// What [`bar`] leaves to draw once the grid is painted.
pub(crate) struct BarView {
    thumb: Rect,
    hot: bool,
}

/// Draw the bar's handle in the terminal's own foreground.
pub(crate) fn paint_bar(ui: &Ui, rect: Rect, view: &BarView, tokens: &Tokens) {
    let painter = ui.painter().with_clip_rect(rect);
    scroll_thumb_in(
        &painter,
        view.thumb,
        true,
        view.hot,
        view.hot,
        tokens.term_fg,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    const LH: f32 = 20.0;
    const PAGE: f32 = 400.0;

    fn cfg(speed: f32, accelerate: bool) -> WheelCfg {
        WheelCfg { speed, accelerate }
    }

    /// Feed an event and let the notch distance settle; the pixels scrolled in all.
    fn settled(w: &mut Wheel, unit: MouseWheelUnit, delta: f32, now: f64, c: WheelCfg) -> f32 {
        let mut px = w.feed(unit, delta, now, c, LH, PAGE);
        for _ in 0..200 {
            px += w.step(1.0 / 60.0);
        }
        px
    }

    #[test]
    fn carry_moves_whole_lines_and_keeps_the_fraction() {
        assert_eq!(carry(10, 100, 0.0, 30.0, 20.0), (1, 0.5));
        assert_eq!(carry(10, 100, 0.5, 30.0, 20.0), (2, 0.0));
        let (lines, rest) = carry(10, 100, 0.0, -30.0, 20.0);
        assert_eq!(lines, -2);
        assert!((rest - 0.5).abs() < 1e-6, "{rest}");
        assert_eq!(carry(10, 100, 0.25, 5.0, 20.0), (0, 0.5));
    }

    #[test]
    fn carry_stops_on_the_live_screen_and_at_the_oldest_row() {
        // Towards newer output: whole lines stop at 0 and the fraction is dropped.
        assert_eq!(carry(1, 100, 0.5, -500.0, 20.0), (-1, 0.0));
        assert_eq!(carry(0, 100, 0.0, -500.0, 20.0), (0, 0.0));
        // Towards older output: stop on the oldest row, no fraction there.
        assert_eq!(carry(99, 100, 0.5, 500.0, 20.0), (1, 0.0));
        assert_eq!(carry(100, 100, 0.0, 500.0, 20.0), (0, 0.0));
        // No history at all.
        assert_eq!(carry(0, 0, 0.0, 500.0, 20.0), (0, 0.0));
        // Hostile input is bounded.
        assert_eq!(carry(5, 100, 0.0, f32::NAN, 20.0), (0, 0.0));
        assert_eq!(carry(5, 100, 0.0, f32::INFINITY, 20.0), (95, 0.0));
    }

    #[test]
    fn a_notch_is_three_lines_at_normal_speed_and_six_at_double() {
        let mut w = Wheel::default();
        let one = settled(&mut w, MouseWheelUnit::Line, 1.0, 0.0, cfg(1.0, true));
        assert!((one - 3.0 * LH).abs() < 0.01, "{one}");
        let mut w = Wheel::default();
        let two = settled(&mut w, MouseWheelUnit::Line, 1.0, 0.0, cfg(2.0, true));
        assert!((two - 6.0 * LH).abs() < 0.01, "{two}");
        let mut w = Wheel::default();
        let down = settled(&mut w, MouseWheelUnit::Line, -1.0, 0.0, cfg(1.0, true));
        assert!((down + 3.0 * LH).abs() < 0.01, "{down}");
        // A notch is spread over a few frames, not applied at once.
        let mut w = Wheel::default();
        assert_eq!(
            w.feed(MouseWheelUnit::Line, 1.0, 0.0, cfg(1.0, true), LH, PAGE),
            0.0
        );
        let first = w.step(1.0 / 60.0);
        assert!(first > 0.0 && first < 3.0 * LH, "{first}");
        assert!(w.is_pending());
    }

    #[test]
    fn fractional_and_pixel_deltas_follow_the_fingers_and_never_accelerate() {
        let c = cfg(1.0, true);
        let mut w = Wheel::default();
        // Slow trackpad deltas accumulate one to one.
        let mut total = 0.0;
        for i in 0..4 {
            total += w.feed(MouseWheelUnit::Point, 2.5, f64::from(i) * 0.01, c, LH, PAGE);
        }
        assert!((total - 10.0).abs() < 1e-4, "{total}");
        assert!(!w.is_pending(), "applied directly");
        // Fractional line steps (a high-resolution wheel): 0.25 line = 0.75 line of scroll.
        let mut w = Wheel::default();
        let mut total = 0.0;
        for i in 0..8 {
            total += w.feed(MouseWheelUnit::Line, 0.25, f64::from(i) * 0.01, c, LH, PAGE);
        }
        assert!((total - 8.0 * 0.25 * 3.0 * LH).abs() < 1e-3, "{total}");
        let back = w.feed(MouseWheelUnit::Line, -0.1, 0.1, c, LH, PAGE);
        assert!((back + 0.1 * 3.0 * LH).abs() < 1e-3, "{back}");
        // Speed scales them too.
        let fast = w.feed(MouseWheelUnit::Point, 4.0, 0.2, cfg(2.0, true), LH, PAGE);
        assert_eq!(fast, 8.0);
        // A page is one screen less a line, whatever the speed.
        assert_eq!(
            w.feed(MouseWheelUnit::Page, 1.0, 0.3, cfg(3.0, true), LH, PAGE),
            PAGE
        );
    }

    #[test]
    fn mixed_sequences_do_not_leak_acceleration() {
        let c = cfg(1.0, true);
        let mut w = Wheel::default();
        // Three quick notches ramp up...
        let mut notch = 0.0;
        for i in 0..3 {
            notch += settled(&mut w, MouseWheelUnit::Line, 1.0, f64::from(i) * 0.05, c);
        }
        assert!(notch > 9.0 * LH, "boosted: {notch}");
        // ...but a fractional step in between neither boosts nor is boosted.
        let px = w.feed(MouseWheelUnit::Line, 0.25, 0.16, c, LH, PAGE);
        assert!((px - 0.25 * 3.0 * LH).abs() < 1e-3, "{px}");
        let after = settled(&mut w, MouseWheelUnit::Line, 1.0, 0.2, c);
        assert!((after - 3.0 * LH).abs() < 0.01, "ramp restarted: {after}");
    }

    #[test]
    fn acceleration_ramps_caps_and_resets() {
        let c = cfg(1.0, true);
        let mut w = Wheel::default();
        let mut per_notch = Vec::new();
        for i in 0..10 {
            per_notch.push(
                settled(&mut w, MouseWheelUnit::Line, 1.0, f64::from(i) * 0.05, c) / (3.0 * LH),
            );
        }
        let expected = [1.0, 1.5, 2.0, 2.5, 3.0, 3.5, 4.0, 4.0, 4.0, 4.0];
        for (got, want) in per_notch.iter().zip(expected) {
            assert!((got - want).abs() < 0.01, "{per_notch:?}");
        }
        // A pause longer than the window starts over.
        let paused = settled(&mut w, MouseWheelUnit::Line, 1.0, 1.0, c) / (3.0 * LH);
        assert!((paused - 1.0).abs() < 0.01, "{paused}");
        // So does a change of direction.
        let _ = settled(&mut w, MouseWheelUnit::Line, 1.0, 1.05, c);
        let back = settled(&mut w, MouseWheelUnit::Line, -1.0, 1.1, c) / (3.0 * LH);
        assert!((back + 1.0).abs() < 0.01, "{back}");
    }

    #[test]
    fn without_acceleration_every_notch_is_the_same() {
        let c = cfg(1.0, false);
        let mut w = Wheel::default();
        for i in 0..6 {
            let px = settled(&mut w, MouseWheelUnit::Line, 1.0, f64::from(i) * 0.02, c);
            assert!((px - 3.0 * LH).abs() < 0.01, "{px}");
        }
    }

    #[test]
    fn the_handle_is_proportional_never_tiny_and_tracks_the_position() {
        let rect = Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(400.0, 300.0));
        assert!(
            bar_geometry(rect, 20, 0, 0.0).is_none(),
            "no history, no bar"
        );
        let live = bar_geometry(rect, 20, 80, 80.0).expect("bar");
        assert_eq!(live.track.width(), SCROLL_BAR_WIDE);
        assert_eq!(live.track.right(), 400.0);
        assert!(
            (live.thumb.height() - 60.0).abs() < 0.01,
            "{:?}",
            live.thumb
        );
        assert!(
            (live.thumb.bottom() - 300.0).abs() < 0.01,
            "flush at the live screen"
        );
        let oldest = bar_geometry(rect, 20, 80, 0.0).expect("bar");
        assert_eq!(oldest.thumb.top(), 0.0);
        let half = bar_geometry(rect, 20, 80, 40.0).expect("bar");
        assert!((half.thumb.center().y - 150.0).abs() < 0.01);
        // A long history keeps a grabbable handle.
        let long = bar_geometry(rect, 20, 1_000_000, 1_000_000.0).expect("bar");
        assert_eq!(long.thumb.height(), HANDLE_MIN);
        // The fraction moves the handle smoothly.
        let a = bar_geometry(rect, 20, 80, 40.0).expect("bar").thumb.top();
        let b = bar_geometry(rect, 20, 80, 39.5).expect("bar").thumb.top();
        assert!(b < a);
    }

    #[test]
    fn the_lead_row_joins_the_snapshot_as_its_first_row() {
        let mut e = fm_term::Emulator::new(3, 8);
        e.feed(b"one\r\ntwo\r\nthree\r\nfour\r\nfive\r\n");
        e.scroll(1);
        let snap = e.snapshot();
        let ext = with_lead(&snap);
        assert_eq!(ext.rows, snap.rows + 1);
        assert_eq!(
            ext.cells.len(),
            usize::from(ext.rows) * usize::from(ext.cols)
        );
        assert_eq!(ext.wrapped.len(), usize::from(ext.rows));
        let text = |s: &Snapshot, r: u16| -> String {
            (0..s.cols)
                .filter_map(|c| s.cell(r, c))
                .map(|c| c.text.as_str())
                .collect()
        };
        let lead: String = snap.lead.iter().map(|c| c.text.as_str()).collect();
        assert_eq!(text(&ext, 0), lead);
        assert_eq!(text(&ext, 1), text(&snap, 0));
        // The lead row is the buffer row just above the first visible one.
        assert_eq!(ext.buffer_cell((0, 0)).0 + 1, snap.buffer_cell((0, 0)).0);
        assert_eq!(ext.buffer_cell((1, 0)), snap.buffer_cell((0, 0)));
        // Nothing to add at the top of history.
        e.scroll(10_000);
        let top = e.snapshot();
        assert_eq!(with_lead(&top), top);
    }
}
