//! Keeps a mouse drag alive when the pointer leaves the window.
//!
//! The OS keeps sending motion and the release while a button is held, but egui ends
//! the drag's pointer link on the first `PointerGone`: a scrollbar or slider freezes
//! until the button comes up. `PointerGone` is therefore held back while a button is
//! down, and sent after the release if the pointer did not come back.

use egui::{Event, RawInput};

#[derive(Default)]
pub struct PointerHold {
    /// Buttons down, one bit per `PointerButton`.
    down: u8,
    /// A `PointerGone` was held back and the pointer is still outside.
    gone: bool,
}

impl PointerHold {
    pub fn raw_input(&mut self, raw: &mut RawInput) {
        let screen = raw.screen_rect;
        let mut out = Vec::with_capacity(raw.events.len());
        for event in raw.events.drain(..) {
            match &event {
                Event::PointerGone if self.down != 0 => {
                    self.gone = true;
                    continue;
                }
                Event::PointerMoved(p) if screen.is_none_or(|s| s.contains(*p)) => {
                    self.gone = false;
                }
                Event::PointerButton {
                    button, pressed, ..
                } => {
                    let bit = 1u8 << (*button as u8).min(7);
                    if *pressed {
                        self.down |= bit;
                    } else {
                        self.down &= !bit;
                    }
                }
                Event::WindowFocused(false) => self.down = 0,
                _ => {}
            }
            out.push(event);
            if self.down == 0 && self.gone {
                self.gone = false;
                out.push(Event::PointerGone);
            }
        }
        raw.events = out;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Modifiers, PointerButton, Pos2, Rect, pos2, vec2};

    fn button(pos: Pos2, pressed: bool) -> Event {
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        }
    }

    fn run(hold: &mut PointerHold, events: Vec<Event>) -> Vec<Event> {
        let mut raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 300.0))),
            events,
            ..Default::default()
        };
        hold.raw_input(&mut raw);
        raw.events
    }

    #[test]
    fn leaving_during_a_drag_is_reported_after_the_release() {
        let mut hold = PointerHold::default();
        run(&mut hold, vec![button(pos2(10.0, 10.0), true)]);
        assert!(run(&mut hold, vec![Event::PointerGone]).is_empty());
        let outside = Event::PointerMoved(pos2(10.0, 500.0));
        assert_eq!(run(&mut hold, vec![outside.clone()]), vec![outside]);
        let up = button(pos2(10.0, 500.0), false);
        assert_eq!(
            run(&mut hold, vec![up.clone()]),
            vec![up, Event::PointerGone]
        );
    }

    #[test]
    fn coming_back_before_the_release_sends_no_pointer_gone() {
        let mut hold = PointerHold::default();
        run(&mut hold, vec![button(pos2(10.0, 10.0), true)]);
        run(&mut hold, vec![Event::PointerGone]);
        run(&mut hold, vec![Event::PointerMoved(pos2(20.0, 20.0))]);
        let up = button(pos2(20.0, 20.0), false);
        assert_eq!(run(&mut hold, vec![up.clone()]), vec![up]);
    }

    #[test]
    fn leaving_with_no_button_down_passes_through() {
        let mut hold = PointerHold::default();
        assert_eq!(
            run(&mut hold, vec![Event::PointerGone]),
            vec![Event::PointerGone]
        );
    }
}
