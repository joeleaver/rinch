//! The numbers of `<input type=range>` and `<input type=number>`: their
//! minimum, maximum and step (HTML's "step base" and "allowed value step"),
//! a range's sanitized value, and the value the arrow keys step each to, as
//! Chrome computes them (Blink's `StepRange`, `RangeInputType` and
//! `InputType::StepUpFromLayoutObject`; #3714).
//!
//! The arithmetic is in `f64` where Blink's is decimal, so each result is
//! rounded to the decimal places of the numbers it was made from (a step of
//! `0.1` from `0.2` gives `0.3`, not `0.30000000000000004`), which is what a
//! decimal sum of them gives.

use crate::node::Node;

/// A number as HTML's "valid floating-point number" rules read it, the way
/// Blink's `ParseToDecimalForNumberType` does: no leading `+` or white
/// space, no trailing `.`, finite, and in `f64`'s range. With it, how many
/// decimal places it was written with (`1.25` two, `5e-3` three, `1e2` none).
pub fn parse_number(s: &str) -> Option<(f64, u32)> {
    let first = s.chars().next()?;
    if !(first == '-' || first == '.' || first.is_ascii_digit()) || s.ends_with('.') {
        return None;
    }
    let (mantissa, exp) = match s.find(['e', 'E']) {
        Some(i) => (&s[..i], s[i + 1..].parse::<i32>().ok()?),
        None => (s, 0),
    };
    let digits = mantissa.strip_prefix('-').unwrap_or(mantissa);
    let (int, frac) = digits.split_once('.').unwrap_or((digits, ""));
    if !(int.chars().all(|c| c.is_ascii_digit()) && frac.chars().all(|c| c.is_ascii_digit()))
        || int.is_empty() && frac.is_empty()
    {
        return None;
    }
    let v: f64 = s.parse().ok()?;
    if !v.is_finite() {
        return None;
    }
    let places = (frac.len() as i64 - exp as i64).clamp(0, 20) as u32;
    // `-0` is `0`.
    Some((if v == 0.0 { 0.0 } else { v }, places))
}

/// `v` as these inputs serialize a number, JavaScript's
/// `Number.prototype.toString`: `3`, `0.5`, `-2.25`, and an exponent from
/// 1e21 up and below 1e-6 (`1e+21`, `1.5e-7`).
pub fn format_number(v: f64) -> String {
    if v == 0.0 {
        return "0".to_string();
    }
    let a = v.abs();
    if (1e-6..1e21).contains(&a) {
        return format!("{v}");
    }
    let s = format!("{v:e}");
    match s.split_once('e') {
        Some((m, e)) if !e.starts_with('-') => format!("{m}e+{e}"),
        _ => s,
    }
}

/// `v` rounded to `places` decimal places (see the module docs).
fn round_to(v: f64, places: u32) -> f64 {
    if places >= 17 {
        return v;
    }
    let scale = 10f64.powi(places as i32);
    let r = (v * scale).round() / scale;
    if r.is_finite() { r } else { v }
}

/// What an input's numbers allow: the range its value may take, the step
/// it moves by and the base the step is counted from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StepRange {
    /// `None`: no minimum (a number input with none).
    pub min: Option<f64>,
    pub max: Option<f64>,
    /// `None` for `step=any`.
    pub step: Option<f64>,
    pub base: f64,
    /// The most decimal places of the numbers above.
    places: u32,
}

fn input_type(node: &Node) -> Option<&str> {
    (node.tag() == Some("input"))
        .then(|| node.attributes().get("type"))
        .flatten()
}

/// Whether `node` is an `<input type=range>`.
pub fn is_range_input(node: &Node) -> bool {
    input_type(node).is_some_and(|t| t.eq_ignore_ascii_case("range"))
}

/// Whether `node` is an `<input type=number>`.
pub fn is_number_input(node: &Node) -> bool {
    input_type(node).is_some_and(|t| t.eq_ignore_ascii_case("number"))
}

impl StepRange {
    /// The numbers of a range or number input; `None` for any other node.
    /// A range's minimum defaults to 0 and its maximum to 100 (a maximum
    /// below the minimum is the minimum). The step base is the `min`
    /// attribute, else the default value (the `value` attribute as the app
    /// wrote it, [`Node::default_value`], which a step or a keystroke does
    /// not move), else 0, as HTML and Blink's `FindStepBase` have it. The
    /// step is 1 when absent, unparsable or not positive.
    pub fn of(node: &Node) -> Option<Self> {
        let range = is_range_input(node);
        if !range && !is_number_input(node) {
            return None;
        }
        let attrs = node.attributes();
        let num = |name: &str| attrs.get(name).and_then(parse_number);
        let mut places = 0;
        let mut seen = |p: Option<(f64, u32)>| {
            p.map(|(v, d)| {
                places = places.max(d);
                v
            })
        };
        let step = match attrs.get("step") {
            Some(s) if s.eq_ignore_ascii_case("any") => None,
            Some(s) => Some(seen(parse_number(s).filter(|&(v, _)| v > 0.0)).unwrap_or(1.0)),
            None => Some(1.0),
        };
        let min = seen(num("min"));
        let max = seen(num("max"));
        let base = min
            .or_else(|| seen(node.default_value().and_then(parse_number)))
            .unwrap_or(0.0);
        let (min, max) = if range {
            let lo = min.unwrap_or(0.0);
            (Some(lo), Some(max.unwrap_or(100.0).max(lo)))
        } else {
            (min, max)
        };
        Some(Self {
            min,
            max,
            step,
            base,
            places,
        })
    }

    fn round(&self, v: f64, more: u32) -> f64 {
        let r = round_to(v, self.places.max(more));
        if r == 0.0 { 0.0 } else { r }
    }

    /// The step-aligned value nearest `v`, a tie away from the base, as
    /// Blink's `Decimal::Round` takes it.
    fn align(&self, v: f64, step: f64) -> f64 {
        self.round(self.base + ((v - self.base) / step).round() * step, 0)
    }

    /// `v` clamped into the range and onto the step, as Blink's `ClampValue`
    /// does: the nearest step-aligned value, one step down if that passes
    /// the maximum, and the clamped value itself if no aligned one is in
    /// range.
    fn clamp(&self, v: f64) -> f64 {
        let mut c = v;
        if let Some(hi) = self.max {
            c = c.min(hi);
        }
        if let Some(lo) = self.min {
            c = c.max(lo);
        }
        let Some(step) = self.step else { return c };
        let mut aligned = self.align(c, step);
        if self.max.is_some_and(|hi| aligned > hi) {
            aligned = self.round(aligned - step, 0);
        }
        if self.min.is_some_and(|lo| aligned < lo) {
            return c;
        }
        aligned
    }

    /// A range input's value: its `value` attribute sanitized (clamped onto
    /// the range and the step), or, without a valid one, the middle of the
    /// range, sanitized the same way.
    pub fn range_value(&self, raw: Option<&str>) -> f64 {
        let (lo, hi) = (self.min.unwrap_or(0.0), self.max.unwrap_or(100.0));
        match raw.and_then(parse_number) {
            Some((v, d)) => self.clamp(self.round(v, d)),
            None => self.clamp(self.round(lo + (hi - lo) / 2.0, 1)),
        }
    }

    /// The value a key steps a range input to from `current`, `None` for a
    /// key that does not step one (`rtl`: the input is right to left, where
    /// ArrowLeft increases). An arrow moves one step (a hundredth of the
    /// range for `step=any`), Page Up/Down a tenth of the range or a step if
    /// that is larger, Home/End to the minimum/maximum. The answer may equal
    /// `current`: the key is still the input's.
    pub fn range_key(&self, current: f64, key: StepKey, rtl: bool) -> Option<f64> {
        let (lo, hi) = (self.min.unwrap_or(0.0), self.max.unwrap_or(100.0));
        let step = self.step.unwrap_or((hi - lo) / 100.0);
        let big = ((hi - lo) / 10.0).max(step);
        let v = match key {
            StepKey::Up => current + step,
            StepKey::Down => current - step,
            StepKey::Right if rtl => current - step,
            StepKey::Right => current + step,
            StepKey::Left if rtl => current + step,
            StepKey::Left => current - step,
            StepKey::PageUp => current + big,
            StepKey::PageDown => current - big,
            StepKey::Home => lo,
            StepKey::End => hi,
        };
        // A `step=any` move is a hundredth: up to two more places.
        Some(self.clamp(self.round(v, if self.step.is_none() { 2 } else { 0 })))
    }

    /// The value ArrowUp (`n = 1`) or ArrowDown (`n = -1`) steps a number
    /// input showing `text` to, as Chrome's spin does
    /// (`StepUpFromLayoutObject`); `None` when it does not move. A field
    /// that holds no number steps from 0 (kept in range); one below its
    /// minimum goes up to the minimum and one above its maximum down to the
    /// maximum; a value off the step moves to the next aligned value in the
    /// key's direction.
    pub fn number_step(&self, text: &str, n: i32) -> Option<f64> {
        let step = self.step.unwrap_or(1.0);
        let up = n > 0;
        let (mut current, mut places) = match parse_number(text) {
            Some(p) => p,
            None => {
                let mut c = 0.0;
                let next = step * n as f64;
                if let Some(lo) = self.min
                    && c < lo - next
                {
                    c = lo - next;
                }
                if let Some(hi) = self.max
                    && c > hi - next
                {
                    c = hi - next;
                }
                (self.round(c, 0), 0)
            }
        };
        if up && self.min.is_some_and(|lo| current < lo) {
            return self.min;
        }
        if !up && self.max.is_some_and(|hi| current > hi) {
            return self.max;
        }
        if up && self.max.is_some_and(|hi| current >= hi)
            || !up && self.min.is_some_and(|lo| current <= lo)
        {
            return None;
        }
        if let (Some(lo), Some(hi)) = (self.min, self.max)
            && lo > hi
        {
            return None;
        }
        let mut count = n as f64;
        if let Some(s) = self.step {
            let k = (current - self.base) / s;
            if (k - k.round()).abs() > 1e-9 {
                // Off the step: the first move snaps to the step.
                let k = if up { k.ceil() } else { k.floor() };
                current = self.base + k * s;
                count -= n.signum() as f64;
                places = 0;
            }
        }
        let mut v = self.round(current + step * count, places);
        if let Some(lo) = self.min
            && v < lo
        {
            let s = self.step.unwrap_or(1.0);
            v = self.round(self.base + ((lo - self.base) / s).ceil() * s, 0);
        }
        if let Some(hi) = self.max
            && v > hi
        {
            let s = self.step.unwrap_or(1.0);
            v = self.round(self.base + ((hi - self.base) / s).floor() * s, 0);
        }
        Some(v)
    }
}

/// The keys that step a range input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepKey {
    Up,
    Down,
    Left,
    Right,
    PageUp,
    PageDown,
    Home,
    End,
}

#[cfg(test)]
#[path = "step_tests.rs"]
mod tests;
