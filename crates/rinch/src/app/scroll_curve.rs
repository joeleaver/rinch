//! The curve a smooth scroll follows: a port of Chromium's
//! `cc::ScrollOffsetAnimationCurve`, with the duration and ease of each kind
//! of animation ([`CurveKind`]) and the retarget a new notch or write makes
//! ([`ScrollCurve::update_target`]). Where the numbers come from is in
//! `smooth_wheel`'s module docs.

/// Which of Chromium's scroll animations a curve is: it decides the
/// duration and the ease.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CurveKind {
    /// A mouse wheel notch (#2287): `kInverseDelta`, `ease-in-out`.
    Wheel,
    /// A smooth programmatic scroll (#2291): `sqrt(|delta|)` frames capped at
    /// 1.5 s, `cubic-bezier(0.42, 0, 0, 1)`.
    Programmatic,
    /// A keyboard scroll (#2977): 150 ms whatever the distance
    /// (`kConstant`, 9 frames of 60 Hz), `ease-in-out`.
    Keyboard,
    /// A fling's glide to the snap position it was sent to (#3658):
    /// Chromium's `cc::SnapFlingCurve`, a geometric decay of
    /// [`FLING_RATIO`] a 16 ms frame, as long as that series takes to cover
    /// the distance (at most 5 s). Not an ease: see [`fling_distance_at`].
    Fling,
}

impl CurveKind {
    /// How long a segment of `delta` px takes, in ms.
    fn duration_ms(self, delta: f64) -> f64 {
        match self {
            CurveKind::Wheel => segment_duration_ms(delta),
            CurveKind::Programmatic => programmatic_duration_ms(delta),
            CurveKind::Keyboard => KEYBOARD_DURATION_MS,
            CurveKind::Fling => fling_duration_ms(delta),
        }
    }

    /// The ease's second control point's `x`.
    fn ease_x2(self) -> f64 {
        match self {
            CurveKind::Wheel | CurveKind::Keyboard | CurveKind::Fling => EASE_X2,
            CurveKind::Programmatic => PROGRAMMATIC_EASE_X2,
        }
    }
}

// --- Chromium's constants (cc/animation/scroll_offset_animation_curve.cc) ---

/// Durations are written in frames of this rate.
const DURATION_DIVISOR: f64 = 60.0;
const INVERSE_DELTA_RAMP_START_PX: f64 = 120.0;
const INVERSE_DELTA_RAMP_END_PX: f64 = 480.0;
const INVERSE_DELTA_MIN_DURATION: f64 = 6.0;
const INVERSE_DELTA_MAX_DURATION: f64 = 12.0;
const INVERSE_DELTA_SLOPE: f64 = (INVERSE_DELTA_MIN_DURATION - INVERSE_DELTA_MAX_DURATION)
    / (INVERSE_DELTA_RAMP_END_PX - INVERSE_DELTA_RAMP_START_PX);
const INVERSE_DELTA_OFFSET: f64 =
    INVERSE_DELTA_MAX_DURATION - INVERSE_DELTA_RAMP_START_PX * INVERSE_DELTA_SLOPE;
pub(super) const EPSILON: f64 = 0.01;
/// `EaseInOutWithInitialSlope`'s first control point's `x`, and its clamp.
const EASE_X1: f64 = 0.42;
const EASE_X2: f64 = 0.58;
const MAX_SLOPE: f64 = 1000.0;

/// A keyboard segment's duration, in ms: `kConstantDuration`, 9 frames of
/// 60 Hz (measured in Chrome 158: 40 px, a page and 24 700 px each took
/// about 150 ms).
const KEYBOARD_DURATION_MS: f64 = 9.0 / DURATION_DIVISOR * 1000.0;

/// A programmatic segment's duration cap, in ms (measured in Chrome 158).
const PROGRAMMATIC_MAX_DURATION_MS: f64 = 1500.0;
/// The programmatic ease's second control point's `x` (measured).
const PROGRAMMATIC_EASE_X2: f64 = 0.0;

/// How long a programmatic segment of `delta` px takes, in ms:
/// `sqrt(|delta|)` frames of 60 Hz, at most 1.5 s.
pub(crate) fn programmatic_duration_ms(delta: f64) -> f64 {
    (delta.abs().sqrt() / DURATION_DIVISOR * 1000.0).min(PROGRAMMATIC_MAX_DURATION_MS)
}

/// How long a wheel segment of `delta` px takes, in ms: `kInverseDelta`.
pub(crate) fn segment_duration_ms(delta: f64) -> f64 {
    let frames = (INVERSE_DELTA_OFFSET + delta.abs() * INVERSE_DELTA_SLOPE)
        .clamp(INVERSE_DELTA_MIN_DURATION, INVERSE_DELTA_MAX_DURATION);
    frames / DURATION_DIVISOR * 1000.0
}

// --- Chromium's snap fling (cc/input/snap_fling_curve.cc, desktop values) ---

/// The share of its last frame's distance a fling covers in the next.
pub(crate) const FLING_RATIO: f64 = 0.92;
/// One frame of the fling curve, in ms (`kFrameTime`).
const FLING_FRAME_MS: f64 = 16.0;
/// The longest a fling's glide runs (`kMaximumSnapDuration`).
const FLING_MAX_DURATION_MS: f64 = 5000.0;

/// How many frames the fling series takes to cover `distance` px
/// (`total_frames_`): the `n` whose geometric sum `first * (1 - r^n) /
/// (1 - r)` is the distance, rounded up.
fn fling_frames(distance: f64) -> f64 {
    let d = distance.abs();
    (-(1.0 - d * (1.0 - 1.0 / FLING_RATIO)).ln() / FLING_RATIO.ln())
        .ceil()
        .max(1.0)
}

/// How long a fling's glide of `delta` px takes, in ms.
pub(crate) fn fling_duration_ms(delta: f64) -> f64 {
    (fling_frames(delta) * FLING_FRAME_MS).min(FLING_MAX_DURATION_MS)
}

/// How far into its `distance` px a fling's glide is `elapsed_ms` after it
/// started (`GetCurrentCurveDistance`): the first frame's step is taken at
/// once, and each frame after covers [`FLING_RATIO`] of the one before.
pub(crate) fn fling_distance_at(distance: f64, elapsed_ms: f64) -> f64 {
    let d = distance.abs();
    let frames = fling_frames(d);
    let first = d * (1.0 - FLING_RATIO) / (1.0 - FLING_RATIO.powf(frames));
    let frame = elapsed_ms.max(0.0) / FLING_FRAME_MS + 1.0;
    let covered = first * (1.0 - FLING_RATIO.powf(frame)) / (1.0 - FLING_RATIO);
    covered.min(d).copysign(distance)
}

/// `cubic-bezier(x1, y1, x2, 1)`, with the slope it needs for a retarget.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Ease {
    x1: f64,
    y1: f64,
    x2: f64,
    y2: f64,
}

impl Ease {
    /// `EaseInOutWithInitialSlope(slope)`, with its second control point at
    /// `x2` (the wheel's `0.58`, a programmatic scroll's `0`).
    fn with_initial_slope(slope: f64, x2: f64) -> Self {
        let slope = slope.clamp(-MAX_SLOPE, MAX_SLOPE);
        Self {
            x1: EASE_X1,
            y1: slope * EASE_X1,
            x2,
            y2: 1.0,
        }
    }

    fn bx(&self, t: f64) -> f64 {
        let u = 1.0 - t;
        3.0 * u * u * t * self.x1 + 3.0 * u * t * t * self.x2 + t * t * t
    }

    fn by(&self, t: f64) -> f64 {
        let u = 1.0 - t;
        3.0 * u * u * t * self.y1 + 3.0 * u * t * t * self.y2 + t * t * t
    }

    fn dbx(&self, t: f64) -> f64 {
        let u = 1.0 - t;
        3.0 * u * u * self.x1 + 6.0 * u * t * (self.x2 - self.x1) + 3.0 * t * t * (1.0 - self.x2)
    }

    fn dby(&self, t: f64) -> f64 {
        let u = 1.0 - t;
        3.0 * u * u * self.y1 + 6.0 * u * t * (self.y2 - self.y1) + 3.0 * t * t * (1.0 - self.y2)
    }

    /// The curve's parameter at `x`. `x(t)` is monotonic (both control
    /// points' `x` are in `[0, 1]`), so bisection always converges.
    fn solve(&self, x: f64) -> f64 {
        let (mut lo, mut hi) = (0.0_f64, 1.0_f64);
        let mut t = x;
        for _ in 0..8 {
            let err = self.bx(t) - x;
            if err.abs() < 1e-9 {
                return t;
            }
            let d = self.dbx(t);
            if d.abs() < 1e-9 {
                break;
            }
            t -= err / d;
            if !(0.0..=1.0).contains(&t) {
                break;
            }
        }
        t = x;
        for _ in 0..60 {
            if self.bx(t) < x {
                lo = t;
            } else {
                hi = t;
            }
            t = (lo + hi) / 2.0;
        }
        t
    }

    fn value(&self, x: f64) -> f64 {
        if x <= 0.0 {
            return 0.0;
        }
        if x >= 1.0 {
            return 1.0;
        }
        self.by(self.solve(x))
    }

    /// `dy/dx` at `x`: the normalized velocity.
    fn slope(&self, x: f64) -> f64 {
        let t = self.solve(x.clamp(0.0, 1.0));
        let dx = self.dbx(t);
        if dx.abs() < 1e-9 {
            // At an end where `x` stops moving (`x1 = 0` / `x2 = 1`), which
            // these control points never are.
            return 0.0;
        }
        self.dby(t) / dx
    }
}

/// One axis of Chromium's `ScrollOffsetAnimationCurve` for a wheel. Times are
/// in ms on the document's animation clock.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ScrollCurve {
    initial: f64,
    target: f64,
    /// When the current segment started (`last_retarget_`).
    segment_start: f64,
    /// When the current segment ends (`total_animation_duration_`, absolute).
    end: f64,
    ease: Ease,
    kind: CurveKind,
    /// Whether the current segment is a fling's series rather than an ease
    /// (a `set_kind` before a retarget changes `kind`, not this segment).
    fling: bool,
}

impl ScrollCurve {
    /// A wheel curve from rest at `initial` to `target`, starting at `now`.
    #[cfg(test)]
    pub(crate) fn new(initial: f64, target: f64, now: f64) -> Self {
        Self::of_kind(CurveKind::Wheel, initial, target, now)
    }

    /// A `kind` curve from rest at `initial` to `target`, starting at `now`.
    pub(crate) fn of_kind(kind: CurveKind, initial: f64, target: f64, now: f64) -> Self {
        Self {
            initial,
            target,
            segment_start: now,
            end: now + kind.duration_ms(target - initial),
            ease: Ease::with_initial_slope(0.0, kind.ease_x2()),
            kind,
            fling: kind == CurveKind::Fling,
        }
    }

    pub(crate) fn kind(&self) -> CurveKind {
        self.kind
    }

    /// Make the next segment a `kind` one (a smooth `scroll_top` write
    /// retargeting a wheel glide takes the programmatic duration and ease).
    /// The curve its next segment ([`Self::update_target`]) takes. A fling
    /// segment is the snap-fling series from where the curve is then, not an
    /// ease carrying the old segment's velocity.
    pub(crate) fn set_kind(&mut self, kind: CurveKind) {
        self.kind = kind;
    }

    pub(crate) fn target(&self) -> f64 {
        self.target
    }

    /// The offset at `now`.
    pub(crate) fn value(&self, now: f64) -> f64 {
        let duration = self.end - self.segment_start;
        if now >= self.end || duration <= 0.0 {
            return self.target;
        }
        if self.fling {
            let distance = self.target - self.initial;
            return self.initial + fling_distance_at(distance, now - self.segment_start);
        }
        let x = ((now - self.segment_start) / duration).max(0.0);
        self.initial + (self.target - self.initial) * self.ease.value(x)
    }

    pub(crate) fn is_finished(&self, now: f64) -> bool {
        now >= self.end
    }

    /// `UpdateTarget`: aim at `new_target` from where the curve is at `now`,
    /// keeping its velocity.
    pub(crate) fn update_target(&mut self, now: f64, new_target: f64) {
        if (self.target - new_target).abs() < EPSILON {
            self.target = new_target;
            return;
        }
        let now = now.max(self.segment_start);
        let current = self.value(now);
        // A fling's series has no ease velocity to carry over, and a fling
        // segment takes none: the new segment starts from where it is.
        if self.fling || self.kind == CurveKind::Fling {
            *self = Self::of_kind(self.kind, current, new_target, now);
            return;
        }
        let old_delta = self.target - self.initial;
        let new_delta = new_target - current;
        let old_duration = self.end - self.segment_start;
        let old_velocity = if now >= self.end || old_duration <= 0.0 {
            0.0
        } else {
            self.ease.slope((now - self.segment_start) / old_duration)
        };
        let new_duration = self
            .kind
            .duration_ms(new_delta)
            .min(velocity_based_duration_bound(
                old_delta,
                old_velocity,
                old_duration,
                new_delta,
            ));
        // `kEpsilon` is compared with the duration in *seconds* there.
        if new_duration < EPSILON * 1000.0 {
            self.initial = current;
            self.target = new_target;
            self.segment_start = now;
            self.end = now;
            return;
        }
        let new_velocity = if new_delta.abs() < EPSILON || old_duration <= 0.0 {
            0.0
        } else {
            old_velocity * (new_duration / old_duration) * (old_delta / new_delta)
        };
        self.initial = current;
        self.target = new_target;
        self.segment_start = now;
        self.end = now + new_duration;
        self.ease = Ease::with_initial_slope(new_velocity, self.kind.ease_x2());
    }
}

/// `VelocityBasedDurationBound`, in ms.
fn velocity_based_duration_bound(
    old_delta: f64,
    old_normalized_velocity: f64,
    old_duration: f64,
    new_delta: f64,
) -> f64 {
    if new_delta.abs() < EPSILON {
        return 0.0;
    }
    if old_delta.abs() < EPSILON || old_normalized_velocity.abs() < EPSILON {
        return f64::INFINITY;
    }
    // px per ms.
    let old_true_velocity = old_normalized_velocity * old_delta / old_duration;
    let bound = (new_delta / old_true_velocity) * 2.5;
    if bound < 0.0 { f64::INFINITY } else { bound }
}
