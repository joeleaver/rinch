//! The slider's value arithmetic (#2185): clamping, snapping to `step`, the
//! thumb's fraction of the track, and the key map. Pure, so the rules are
//! pinned without a document.

/// What a slider's `min`, `max`, `step` and `large_step` props resolve to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SliderRange {
    /// The lowest value.
    pub min: f64,
    /// The highest value (never below `min`).
    pub max: f64,
    /// The step values snap to; `None` is continuous (`step: 0.0`).
    pub step: Option<f64>,
    /// What Page Up / Page Down move by.
    pub large_step: f64,
    /// The decimals a snapped value is rounded to, so `0.1 * 3` reads `0.3`.
    decimals: i32,
}

impl SliderRange {
    /// Resolves the props. `step: None` is `1`, as Chrome's
    /// `<input type=range>` and Mantine's Slider default it; a step that is not
    /// a positive number (`0.0`) makes the slider continuous. `large_step`
    /// defaults to a tenth of the range, and never less than one step
    /// (Chrome's Page Up / Page Down).
    pub fn new(min: f64, max: f64, step: Option<f64>, large_step: Option<f64>) -> Self {
        let min = if min.is_finite() { min } else { 0.0 };
        let max = if max.is_finite() { max.max(min) } else { min };
        let step = match step {
            None => Some(1.0),
            Some(s) if s.is_finite() && s > 0.0 => Some(s),
            Some(_) => None,
        };
        let tenth = (max - min) / 10.0;
        let large_step = match large_step {
            Some(l) if l.is_finite() && l > 0.0 => l,
            _ => step.map_or(tenth, |s| tenth.max(s)),
        };
        let decimals = step.map_or(0, |s| decimals(s).max(decimals(min)));
        Self {
            min,
            max,
            step,
            large_step,
            decimals,
        }
    }

    /// `value` inside `[min, max]`; a NaN is `min`.
    pub fn clamp(&self, value: f64) -> f64 {
        if value.is_nan() {
            self.min
        } else {
            value.clamp(self.min, self.max)
        }
    }

    /// `value` clamped and moved to the nearest step counted from `min`. A
    /// step past `max` (a range that is no whole number of steps) falls back
    /// one, as Chrome keeps a range input on its last step below `max`.
    pub fn snap(&self, value: f64) -> f64 {
        let value = self.clamp(value);
        let Some(step) = self.step else {
            return value;
        };
        let mut snapped = self.round(self.min + ((value - self.min) / step).round() * step);
        if snapped > self.max {
            snapped = self.round(snapped - step);
        }
        snapped.clamp(self.min, self.max)
    }

    /// The value at `fraction` (0 to 1) of the track, snapped.
    pub fn at_fraction(&self, fraction: f64) -> f64 {
        let fraction = if fraction.is_nan() {
            0.0
        } else {
            fraction.clamp(0.0, 1.0)
        };
        self.snap(self.min + fraction * (self.max - self.min))
    }

    /// Where `value` sits along the track, 0 to 1.
    pub fn fraction(&self, value: f64) -> f64 {
        if self.max > self.min {
            ((self.clamp(value) - self.min) / (self.max - self.min)).clamp(0.0, 1.0)
        } else {
            0.0
        }
    }

    /// The value a key moves `value` to in a left-to-right slider, or `None`
    /// for a key the slider does not take ([`Self::keyed_in`] with `rtl`
    /// `false`).
    pub fn keyed(&self, value: f64, key: &str) -> Option<f64> {
        self.keyed_in(value, key, false)
    }

    /// The value a key moves `value` to, or `None` for a key the slider does
    /// not take. The WAI-ARIA slider pattern's keys, as Chrome binds them on a
    /// range input: Right / Up one step up, Left / Down one step down, Page Up
    /// / Page Down by `large_step`, Home / End to the ends. A continuous
    /// slider's arrow step is a hundredth of the range.
    ///
    /// In a right-to-left slider (`rtl`, the track running from `max` on the
    /// left to `min` on the right) Left is the step up and Right the step
    /// down, so the arrow moves the thumb the way it points, as Chrome's range
    /// input and Mantine's Slider flip them (#3666). Up and Down do not flip.
    pub fn keyed_in(&self, value: f64, key: &str, rtl: bool) -> Option<f64> {
        let step = self.step.unwrap_or((self.max - self.min) / 100.0);
        let value = self.clamp(value);
        let (toward_max, toward_min) = if rtl {
            ("ArrowLeft", "ArrowRight")
        } else {
            ("ArrowRight", "ArrowLeft")
        };
        let target = match key {
            "ArrowUp" => value + step,
            "ArrowDown" => value - step,
            k if k == toward_max => value + step,
            k if k == toward_min => value - step,
            "PageUp" => value + self.large_step,
            "PageDown" => value - self.large_step,
            "Home" => self.min,
            "End" => self.max,
            _ => return None,
        };
        Some(self.snap(target))
    }

    fn round(&self, value: f64) -> f64 {
        let scale = 10f64.powi(self.decimals);
        (value * scale).round() / scale
    }
}

/// The decimal places `value` is written with (`0.25` has 2), at most 12.
fn decimals(value: f64) -> i32 {
    let text = format!("{value}");
    text.split_once('.')
        .map_or(0, |(_, frac)| frac.len().min(12) as i32)
}

/// The text a value is shown and announced as (`aria-valuenow`, the label's
/// `{value}`): Rust's shortest form, so a snapped `0.3` reads `0.3`.
pub fn format_value(value: f64) -> String {
    format!("{value}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn step_defaults_to_one_and_zero_is_continuous() {
        let r = SliderRange::new(0.0, 100.0, None, None);
        assert_eq!(r.step, Some(1.0));
        assert_eq!(r.at_fraction(0.333), 33.0);
        let c = SliderRange::new(0.0, 1.0, Some(0.0), None);
        assert_eq!(c.step, None);
        assert_eq!(c.at_fraction(0.25), 0.25);
    }

    #[test]
    fn a_decimal_step_snaps_to_clean_values() {
        let r = SliderRange::new(0.1, 5.0, Some(0.1), None);
        // 0.1 + 2 * 0.1 is 0.30000000000000004 unrounded.
        assert_eq!(r.snap(0.31), 0.3);
        assert_eq!(format_value(r.snap(0.31)), "0.3");
        assert_eq!(r.keyed(0.2, "ArrowRight"), Some(0.3));
    }

    #[test]
    fn snapping_counts_from_min_and_stays_below_max() {
        let r = SliderRange::new(1.0, 10.0, Some(2.0), None);
        assert_eq!(r.snap(2.2), 3.0, "1, 3, 5, …");
        assert_eq!(r.snap(10.0), 9.0, "11 is past max");
        assert_eq!(r.keyed(5.0, "End"), Some(9.0));
    }

    #[test]
    fn keys_follow_the_aria_pattern() {
        let r = SliderRange::new(0.0, 200.0, Some(5.0), None);
        assert_eq!(r.keyed(50.0, "ArrowRight"), Some(55.0));
        assert_eq!(r.keyed(50.0, "ArrowUp"), Some(55.0));
        assert_eq!(r.keyed(50.0, "ArrowLeft"), Some(45.0));
        assert_eq!(r.keyed(50.0, "ArrowDown"), Some(45.0));
        assert_eq!(r.keyed(50.0, "PageUp"), Some(70.0), "a tenth of 200");
        assert_eq!(r.keyed(50.0, "PageDown"), Some(30.0));
        assert_eq!(r.keyed(50.0, "Home"), Some(0.0));
        assert_eq!(r.keyed(50.0, "End"), Some(200.0));
        assert_eq!(r.keyed(200.0, "ArrowRight"), Some(200.0), "held at max");
        assert_eq!(r.keyed(50.0, "a"), None);
        assert_eq!(r.keyed(50.0, "Tab"), None);
    }

    #[test]
    fn right_to_left_flips_only_the_horizontal_arrows() {
        let r = SliderRange::new(0.0, 200.0, Some(5.0), None);
        assert_eq!(r.keyed_in(50.0, "ArrowLeft", true), Some(55.0));
        assert_eq!(r.keyed_in(50.0, "ArrowRight", true), Some(45.0));
        assert_eq!(r.keyed_in(50.0, "ArrowUp", true), Some(55.0));
        assert_eq!(r.keyed_in(50.0, "ArrowDown", true), Some(45.0));
        assert_eq!(r.keyed_in(50.0, "PageUp", true), Some(70.0));
        assert_eq!(r.keyed_in(50.0, "Home", true), Some(0.0));
        assert_eq!(r.keyed_in(50.0, "End", true), Some(200.0));
        assert_eq!(r.keyed_in(50.0, "ArrowRight", false), Some(55.0));
    }

    #[test]
    fn large_step_is_never_below_one_step_and_can_be_set() {
        let r = SliderRange::new(0.0, 10.0, Some(5.0), None);
        assert_eq!(r.large_step, 5.0);
        let r = SliderRange::new(0.0, 100.0, None, Some(25.0));
        assert_eq!(r.keyed(10.0, "PageUp"), Some(35.0));
    }

    #[test]
    fn fraction_and_clamp_are_safe_on_degenerate_ranges() {
        let r = SliderRange::new(5.0, 5.0, None, None);
        assert_eq!(r.fraction(5.0), 0.0);
        let r = SliderRange::new(10.0, 0.0, None, None);
        assert_eq!(r.max, 10.0, "max below min is min");
        let r = SliderRange::new(0.0, 100.0, None, None);
        assert_eq!(r.clamp(f64::NAN), 0.0);
        assert_eq!(r.fraction(150.0), 1.0);
        assert_eq!(r.at_fraction(f64::NAN), 0.0);
    }
}
