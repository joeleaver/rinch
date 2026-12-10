//! Transition types: TimingFunction, TransitionSpec, ActiveTransition, and
//! (re-exported from their own modules) TransitionProperty and
//! AnimatableValue.

pub use super::property::*;
pub use super::value::*;

use style::piecewise_linear::PiecewiseLinearFunction;
use style::values::computed::TransitionProperty as StyloTransitionProperty;
use style::values::generics::easing::TimingKeyword;

// =============================================================================
// TimingFunction — easing curves
// =============================================================================

/// An easing function (CSS Easing 2).
///
/// Every `<easing-function>` Stylo computes reaches rinch as one of these
/// (#1564: `steps()` and `linear()` used to arrive as `Linear`). Not `Copy`:
/// a `linear()` function holds its stops behind Stylo's `Arc`, so a clone is a
/// reference-count bump.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum TimingFunction {
    Linear,
    #[default]
    Ease,
    EaseIn,
    EaseOut,
    EaseInOut,
    CubicBezier(f32, f32, f32, f32),
    /// `steps(<n>, <step-position>)`, `step-start` and `step-end`. The count is
    /// at least 1 (at least 2 for `jump-none`); Stylo rejects anything else.
    Steps(u32, StepPosition),
    /// `linear(<linear-stop>#)`, its stops already placed (missing input
    /// positions spread evenly, as Stylo's builder does at parse time).
    LinearFunction(PiecewiseLinearFunction),
}

/// Where a `steps()` function jumps (CSS Easing 2 §3.3).
///
/// Stylo's servo build parses all six since stylo 0.21 (0.11 parsed only
/// `start` and `end` and dropped a declaration naming a `jump-*` keyword,
/// #1581).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepPosition {
    JumpStart,
    JumpEnd,
    JumpNone,
    JumpBoth,
    Start,
    End,
}

impl TimingFunction {
    /// Evaluate the timing function at progress `t` (0.0 to 1.0), with the
    /// before flag unset.
    pub fn apply(&self, t: f32) -> f32 {
        self.apply_with_before_flag(t, false)
    }

    /// Evaluate the timing function at input progress `t` with CSS Easing 2's
    /// **before flag**, which only a step function reads: set, an input that
    /// lands exactly on a jump takes the step before it. Web Animations sets it
    /// in the before phase going forwards and in the after phase going
    /// backwards, so `steps(4, start)` holds its first value through a
    /// backwards-filled delay rather than its second.
    pub fn apply_with_before_flag(&self, t: f32, before_flag: bool) -> f32 {
        match self {
            Self::Linear => t,
            Self::Ease => cubic_bezier_solve(0.25, 0.1, 0.25, 1.0, t),
            Self::EaseIn => cubic_bezier_solve(0.42, 0.0, 1.0, 1.0, t),
            Self::EaseOut => cubic_bezier_solve(0.0, 0.0, 0.58, 1.0, t),
            Self::EaseInOut => cubic_bezier_solve(0.42, 0.0, 0.58, 1.0, t),
            Self::CubicBezier(x1, y1, x2, y2) => cubic_bezier_solve(*x1, *y1, *x2, *y2, t),
            Self::Steps(steps, position) => step_output(*steps, *position, t, before_flag),
            Self::LinearFunction(function) => function.at(t),
        }
    }
}

/// CSS Easing 2 §3.3.1, "the output of a step easing function".
fn step_output(steps: u32, position: StepPosition, t: f32, before_flag: bool) -> f32 {
    let steps = i64::from(steps.max(1));
    let t = f64::from(t);
    let mut current = (t * steps as f64).floor() as i64;
    if matches!(
        position,
        StepPosition::Start | StepPosition::JumpStart | StepPosition::JumpBoth
    ) {
        current += 1;
    }
    let scaled = t * steps as f64;
    if before_flag && (scaled - scaled.round()).abs() < 1e-6 {
        current -= 1;
    }
    if t >= 0.0 && current < 0 {
        current = 0;
    }
    let jumps = match position {
        StepPosition::JumpBoth => steps + 1,
        StepPosition::JumpNone => (steps - 1).max(1),
        _ => steps,
    };
    if t <= 1.0 && current > jumps {
        current = jumps;
    }
    (current as f64 / jumps as f64) as f32
}

/// Solve a cubic bezier curve for the Y value at a given X (time) position.
/// Uses Newton-Raphson iteration with bisection fallback.
fn cubic_bezier_solve(x1: f32, y1: f32, x2: f32, y2: f32, t: f32) -> f32 {
    if t <= 0.0 {
        return 0.0;
    }
    if t >= 1.0 {
        return 1.0;
    }

    // Find the parameter value for the given x using Newton-Raphson
    let mut guess = t;
    for _ in 0..8 {
        let x = sample_bezier(x1, x2, guess) - t;
        if x.abs() < 1e-6 {
            return sample_bezier(y1, y2, guess);
        }
        let dx = sample_bezier_derivative(x1, x2, guess);
        if dx.abs() < 1e-6 {
            break;
        }
        guess -= x / dx;
    }

    // Bisection fallback
    let mut lo = 0.0_f32;
    let mut hi = 1.0_f32;
    guess = t;
    for _ in 0..20 {
        let x = sample_bezier(x1, x2, guess);
        if (x - t).abs() < 1e-6 {
            return sample_bezier(y1, y2, guess);
        }
        if x < t {
            lo = guess;
        } else {
            hi = guess;
        }
        guess = (lo + hi) / 2.0;
    }
    sample_bezier(y1, y2, guess)
}

/// Sample a 1D cubic bezier at parameter `t`.
/// B(t) = 3(1-t)^2*t*p1 + 3(1-t)*t^2*p2 + t^3
fn sample_bezier(p1: f32, p2: f32, t: f32) -> f32 {
    let t2 = t * t;
    let t3 = t2 * t;
    let mt = 1.0 - t;
    let mt2 = mt * mt;
    3.0 * mt2 * t * p1 + 3.0 * mt * t2 * p2 + t3
}

/// Derivative of a 1D cubic bezier at parameter `t`.
fn sample_bezier_derivative(p1: f32, p2: f32, t: f32) -> f32 {
    let mt = 1.0 - t;
    3.0 * mt * mt * p1 + 6.0 * mt * t * (p2 - p1) + 3.0 * t * t * (1.0 - p2)
}

// =============================================================================
// TransitionSpec — parsed from CSS
// =============================================================================

#[derive(Debug, Clone)]
pub struct TransitionSpec {
    pub property: TransitionProperty,
    pub duration_ms: f64,
    pub delay_ms: f64,
    pub timing: TimingFunction,
}

impl TransitionSpec {
    /// Extract transition specs from Stylo's ComputedValues.
    pub fn extract_from_stylo(cv: &style::properties::ComputedValues) -> Vec<TransitionSpec> {
        let ui = cv.get_ui();

        if !ui.specifies_transitions() {
            return Vec::new();
        }

        let prop_count = ui.transition_property_count();
        let dur_count = ui.transition_duration_count();
        let delay_count = ui.transition_delay_count();
        let tf_count = ui.transition_timing_function_count();

        let mut specs = Vec::new();

        for i in 0..prop_count {
            let stylo_prop = ui.transition_property_at(i);

            // Map Stylo's TransitionProperty to our enum. A shorthand we
            // carry every longhand of expands to them (#468: without this,
            // `transition: background-position` — the spelling everyone
            // writes — started nothing).
            let mut expanded: &[TransitionProperty] = &[];
            let property = match &stylo_prop {
                StyloTransitionProperty::NonCustom(id) => {
                    match id.longhand_or_shorthand() {
                        Ok(longhand_id) => {
                            let name = longhand_id.name();
                            TransitionProperty::from_css_name(name)
                        }
                        Err(shorthand_id) => {
                            // Check for "all" or other shorthands
                            let name = shorthand_id.name();
                            if name == "all" {
                                Some(TransitionProperty::All)
                            } else if name == "background-position" {
                                expanded = &[
                                    TransitionProperty::BackgroundPositionX,
                                    TransitionProperty::BackgroundPositionY,
                                ];
                                None
                            } else if name == "border-radius" {
                                // #977: like `background-position`, the
                                // spelling everyone writes started nothing.
                                expanded = &[
                                    TransitionProperty::BorderRadiusTopLeft,
                                    TransitionProperty::BorderRadiusTopRight,
                                    TransitionProperty::BorderRadiusBottomRight,
                                    TransitionProperty::BorderRadiusBottomLeft,
                                ];
                                None
                            } else {
                                // For shorthands like "border-color", "padding", etc.
                                // we skip them — individual longhands will be listed
                                // or "all" handles them
                                None
                            }
                        }
                    }
                }
                StyloTransitionProperty::Custom(_) | StyloTransitionProperty::Unsupported(_) => {
                    None
                }
            };

            let properties: &[TransitionProperty] = match &property {
                Some(p) => std::slice::from_ref(p),
                None if !expanded.is_empty() => expanded,
                None => continue,
            };

            // Duration (modular indexing per CSS spec)
            let duration_s = ui.transition_duration_at(i % dur_count).seconds() as f64;
            let duration_ms = duration_s * 1000.0;

            // Delay
            let delay_s = ui.transition_delay_at(i % delay_count).seconds() as f64;
            let delay_ms = delay_s * 1000.0;

            // Timing function
            let stylo_tf = ui.transition_timing_function_at(i % tf_count);
            let timing = convert_timing_function(&stylo_tf);

            if duration_ms > 0.0 || delay_ms > 0.0 {
                for &property in properties {
                    specs.push(TransitionSpec {
                        property,
                        duration_ms,
                        delay_ms,
                        timing: timing.clone(),
                    });
                }
            }
        }

        specs
    }
}

/// Convert a Stylo computed timing function to our TimingFunction — every
/// variant of it, `steps()` and `linear()` included (#1564).
pub fn convert_timing_function(
    tf: &style::values::computed::easing::TimingFunction,
) -> TimingFunction {
    use style::values::generics::easing::StepPosition as StyloStep;
    use style::values::generics::easing::TimingFunction as StyloTF;

    match tf {
        StyloTF::Keyword(kw) => match kw {
            TimingKeyword::Linear => TimingFunction::Linear,
            TimingKeyword::Ease => TimingFunction::Ease,
            TimingKeyword::EaseIn => TimingFunction::EaseIn,
            TimingKeyword::EaseOut => TimingFunction::EaseOut,
            TimingKeyword::EaseInOut => TimingFunction::EaseInOut,
        },
        StyloTF::CubicBezier { x1, y1, x2, y2 } => TimingFunction::CubicBezier(*x1, *y1, *x2, *y2),
        StyloTF::Steps(steps, position) => TimingFunction::Steps(
            (*steps).max(1) as u32,
            match position {
                StyloStep::JumpStart => StepPosition::JumpStart,
                StyloStep::JumpEnd => StepPosition::JumpEnd,
                StyloStep::JumpNone => StepPosition::JumpNone,
                StyloStep::JumpBoth => StepPosition::JumpBoth,
                StyloStep::Start => StepPosition::Start,
                StyloStep::End => StepPosition::End,
            },
        ),
        StyloTF::LinearFunction(function) => TimingFunction::LinearFunction(function.clone()),
    }
}

// =============================================================================
// ActiveTransition — runtime state per property
// =============================================================================

#[derive(Debug, Clone)]
pub struct ActiveTransition {
    pub property: TransitionProperty,
    pub from: AnimatableValue,
    pub to: AnimatableValue,
    pub timing: TimingFunction,
    pub start_time_ms: f64,
    /// The duration this transition will actually take. It is the declared
    /// `transition-duration` for every transition but a reversal, which
    /// css-transitions-1 §3 shortens by [`Self::reversing_shortening_factor`].
    pub duration_ms: f64,
    pub delay_ms: f64,
    /// The value a *reversal* of this transition would head back to
    /// (css-transitions-1 §3's "reversing-adjusted start value"). It is the
    /// start value for an ordinary transition, and the **end value of the
    /// transition it reversed** for a reversal — which is what makes reversing
    /// a reversal come back out at the right length.
    pub reversing_adjusted_start_value: AnimatableValue,
    /// The fraction of the declared **duration** this transition was given, in
    /// `0.0..=1.0`. `1.0` for everything but a reversal: a reversal taken when
    /// the transition was half way *there* is half as much travel back, so it
    /// gets half the duration.
    ///
    /// It keys on *progress*, not elapsed time, so "half way" means half way
    /// along the curve. Under `linear` the two coincide and reversing a 150ms
    /// transition after 75ms gives 75ms; under `ease` — which is what every
    /// transition in `rinch-components` declares — the output at input 0.5 is
    /// 0.8024, so the same reversal gets 120.4ms.
    ///
    /// The declared **delay** is not scaled by it unless the delay is negative;
    /// see [`ActiveTransition::reversing`].
    pub reversing_shortening_factor: f64,
}

impl ActiveTransition {
    /// Start a transition from `from` to `to` over `spec`'s declared timing.
    ///
    /// This is css-transitions-1 §3 item 1 (a property that was not
    /// transitioning) and item 4.4 (a running transition whose target changed
    /// to something that is not a reversal) alike: both take the full declared
    /// duration and reset the reversing bookkeeping to its identity.
    pub fn starting(
        property: TransitionProperty,
        from: AnimatableValue,
        to: AnimatableValue,
        spec: &TransitionSpec,
        current_time_ms: f64,
    ) -> Self {
        Self {
            property,
            reversing_adjusted_start_value: from.clone(),
            from,
            to,
            timing: spec.timing.clone(),
            start_time_ms: current_time_ms,
            duration_ms: spec.duration_ms,
            delay_ms: spec.delay_ms,
            reversing_shortening_factor: 1.0,
        }
    }

    /// Reverse `self`: head back to `to` from wherever it currently is, over a
    /// *shortened* slice of `spec`'s declared timing (css-transitions-1 §3
    /// item 4.3).
    ///
    /// The caller has already established that `to` is `self`'s
    /// reversing-adjusted start value, which is what makes this a reversal
    /// rather than a plain retarget. The new shortening factor folds `self`'s
    /// own factor in, so reversing a reversal is measured against the declared
    /// duration rather than compounding.
    pub fn reversing(
        &self,
        from: AnimatableValue,
        to: AnimatableValue,
        spec: &TransitionSpec,
        current_time_ms: f64,
    ) -> Self {
        let progress = self.output_progress_at(current_time_ms) as f64;
        let factor = ((self.reversing_shortening_factor * progress)
            + (1.0 - self.reversing_shortening_factor))
            .abs()
            .clamp(0.0, 1.0);
        Self {
            property: self.property,
            from,
            // The value this new transition would itself be reversed back to is
            // the one the transition it cancelled was heading for.
            reversing_adjusted_start_value: self.to.clone(),
            to,
            timing: spec.timing.clone(),
            start_time_ms: current_time_ms,
            duration_ms: spec.duration_ms * factor,
            // Only a **negative** delay is shortened. A negative delay is an
            // offset into the curve, so a shortened curve has to be entered
            // proportionally further along; a nonnegative delay is a *wait*
            // before the curve begins and the spec uses it as declared. Getting
            // this backwards halves a grace period: `HoverCard`'s close
            // direction carries `transition-delay: 150ms` for exactly that, and
            // a hover-out part way through the fade-in is this code path.
            delay_ms: if spec.delay_ms < 0.0 {
                spec.delay_ms * factor
            } else {
                spec.delay_ms
            },
            reversing_shortening_factor: factor,
        }
    }

    /// The timing function's **output progress** at `current_time_ms` — the
    /// eased fraction of the way from `from` to `to`, which is the quantity
    /// css-transitions-1 §3 measures a reversal's shortening against.
    ///
    /// `0` throughout a positive delay (nothing has moved yet) and `1` once the
    /// duration is spent.
    pub fn output_progress_at(&self, current_time_ms: f64) -> f32 {
        let elapsed = current_time_ms - self.start_time_ms;
        if elapsed < self.delay_ms {
            // A transition fills backwards through its delay going forwards,
            // which is where CSS Easing 2 sets the before flag.
            return self.timing.apply_with_before_flag(0.0, true);
        }
        if self.duration_ms <= 0.0 {
            return self.timing.apply(1.0);
        }
        let raw_t = ((elapsed - self.delay_ms) / self.duration_ms).clamp(0.0, 1.0) as f32;
        self.timing.apply(raw_t)
    }

    /// Compute the current interpolated value.
    pub fn value_at(&self, current_time_ms: f64) -> Option<AnimatableValue> {
        let elapsed = current_time_ms - self.start_time_ms;

        // Still in delay period: a transition fills backwards, sampling its
        // easing at 0 with the before flag (#1564) — `from` for every easing
        // but one whose output at 0 is not 0, such as `linear(0.5, 1)`.
        if elapsed < self.delay_ms {
            let eased = self.timing.apply_with_before_flag(0.0, true);
            if eased == 0.0 {
                return Some(self.from.clone());
            }
            return self.from.interpolate(&self.to, eased);
        }

        let active_elapsed = elapsed - self.delay_ms;
        if self.duration_ms <= 0.0 {
            return Some(self.to.clone());
        }

        let raw_t = (active_elapsed / self.duration_ms).min(1.0) as f32;
        let eased_t = self.timing.apply(raw_t);
        self.from.interpolate(&self.to, eased_t)
    }

    /// Whether this transition has completed.
    pub fn is_complete(&self, current_time_ms: f64) -> bool {
        let elapsed = current_time_ms - self.start_time_ms;
        elapsed >= self.delay_ms + self.duration_ms
    }
}

/// A detected change in an animatable property.
pub struct PropertyChange {
    pub property: TransitionProperty,
    pub old_value: AnimatableValue,
    pub new_value: AnimatableValue,
}
