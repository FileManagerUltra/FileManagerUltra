//! A horizontal progress bar: job and sync progress, downloads, and disk usage. One place
//! decides how a fraction is computed and clamped and how the bar looks.

use egui::{Color32, ProgressBar, Response, Ui, Widget};

pub struct ProgressMeter {
    fraction: f32,
    text: Option<String>,
    width: Option<f32>,
    animated: bool,
    fill: Option<Color32>,
}

impl ProgressMeter {
    /// A bar filled to `fraction`; values outside 0..=1 and NaN are clamped.
    pub fn new(fraction: f32) -> Self {
        let fraction = if fraction.is_nan() {
            0.0
        } else {
            fraction.clamp(0.0, 1.0)
        };
        Self {
            fraction,
            text: None,
            width: None,
            animated: false,
            fill: None,
        }
    }

    /// `done` out of `total`; an unknown (zero) total shows an empty bar.
    pub fn of(done: u64, total: u64) -> Self {
        if total == 0 {
            return Self::new(0.0);
        }
        Self::new((done as f64 / total as f64) as f32)
    }

    pub fn text(mut self, text: impl Into<String>) -> Self {
        self.text = Some(text.into());
        self
    }

    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }

    /// Show moving stripes, for work whose size is not known yet.
    pub fn animated(mut self, animated: bool) -> Self {
        self.animated = animated;
        self
    }

    pub fn fill(mut self, fill: Color32) -> Self {
        self.fill = Some(fill);
        self
    }
}

impl Widget for ProgressMeter {
    fn ui(self, ui: &mut Ui) -> Response {
        let mut bar = ProgressBar::new(self.fraction).animate(self.animated);
        if let Some(text) = self.text {
            bar = bar.text(text);
        }
        if let Some(width) = self.width {
            bar = bar.desired_width(width);
        }
        if let Some(fill) = self.fill {
            bar = bar.fill(fill);
        }
        ui.add(bar)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fractions_are_clamped_and_an_unknown_total_is_empty() {
        assert_eq!(ProgressMeter::new(1.7).fraction, 1.0);
        assert_eq!(ProgressMeter::new(-1.0).fraction, 0.0);
        assert_eq!(ProgressMeter::new(f32::NAN).fraction, 0.0);
        assert_eq!(ProgressMeter::of(5, 0).fraction, 0.0);
        assert_eq!(ProgressMeter::of(1, 4).fraction, 0.25);
        assert_eq!(ProgressMeter::of(9, 4).fraction, 1.0);
    }
}
