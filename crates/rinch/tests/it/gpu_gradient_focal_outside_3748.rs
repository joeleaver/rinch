//! #3748: hard stops in two-point radial gradients whose focal point (where
//! the circles' radius reaches 0) is outside the end circle or on it, drawn
//! on the GPU where Chrome draws them.
//!
//! `gpu_gradient_extend_3625` holds the fine shader's `radius > 1.0` branch
//! (focal point inside the end circle). These hold the other two:
//!
//! - **Outside** (`radius < 1.0`). The gradient paints only the cone from the
//!   focal point between the circles' two common tangents, and nothing
//!   elsewhere (the shader's `is_valid`). Inside the cone it takes the larger
//!   of the two places whose circle passes through the pixel, which the
//!   shader reaches through `less_scale`: `+1` when the radius grows from the
//!   focal point towards the end circle, and `-1` when the start circle is
//!   the larger one, so that `t` falls towards the focal point (where
//!   `1 - focal_x < 0`, read back through `t_sign`).
//! - **On the circle** (`RAD_GRAD_KIND_FOCAL_ON_CIRCLE`): the half-plane
//!   beyond the end circle's tangent at the focal point.
//!
//! Each test is a 2048x128 strip red and blue between hard stops at 15%,
//! 40%, 65% and 90% ([`super::gpu_gradient_extend_3625`]'s colour line and
//! checks), drawn as an app draws through `rinch::vello`:
//!
//! - from the point (300, 64) to the circle of radius 500 about (1300, 64),
//!   repeated, and from (100, 64) to the circle of radius 200 about
//!   (1100, 64), reflected: the focal point outside, `less_scale = 1`;
//! - from the circle of radius 300 about (500, 64) to the one of radius 100
//!   about (1500, 64), reflected: the start circle the larger, its cone's
//!   point at (2000, 64), `less_scale = -1`; left of the start circle `t`
//!   is below 0, so the mirrored period is drawn there;
//! - from the point (500, 64) to the circle of radius 300 about (740, 244),
//!   repeated: the focal point on the end circle, the half-plane's edge
//!   crossing the strip at a slant.
//!
//! Each strip draws at least two periods beyond `t = 1` (or below 0), and
//! leaves a part of it unpainted: about 26,000 to 64,000 pixels outside
//! what the gradient paints, compared as the page's white.
//!
//! **Against Chrome.** Chrome 159 (headless, one device pixel a CSS pixel)
//! draws these as SVG `radialGradient`s with `fx`, `fy` and `fr` for the
//! start, `gradientUnits="userSpaceOnUse"` and `spreadMethod`, the page
//! `gpu_gradient_focal_outside_3748.html` beside this file. Its pixels are
//! the exact colour line's on every pixel but one, which is 0.00001px from
//! a stop, and white on every pixel outside the cone, up to its edges. So
//! the tolerance is the one `gpu_gradient_extend_3625` uses: a pixel whose
//! centre is within 0.02px of a hard stop or of the cone's edge is not
//! compared, and every other pixel is Chrome's colour exactly. Chrome is not
//! this exact for every such gradient: with the axis tilted (to the circle
//! of radius 500 about (1300, 100) in the first strip) its stops stray by up
//! to 0.37px, more the farther from the focal point, and from the circle of
//! radius 400 about (600, 64) to the one of radius 100 about (1400, 64) by
//! up to 1.1px; so the axes here are level, but for the half-plane one,
//! where Chrome is exact.
//!
//! **The tests can fail.** In each strip at least 150 compared pixels
//! (294 to 506), and 150 beyond the colour line's ends (202 to 241), take
//! the other colour from the nearest sample of Vello's ramp (Vello before
//! #3613). With `ramp_texel`'s hard-stop marks turned off all four failed;
//! with `is_valid` in the `radius < 1.0` branch dropping `t >= 0.0` (so
//! the cone's mirror image behind the focal point is painted) the three
//! outside ones failed, with `less_scale` always `1` the larger-start one
//! failed, and with the focal-on-circle branch dropping `t >= 0.0` (the
//! whole strip painted) the half-plane one failed. Each on lavapipe.
//!
//! Needs an adapter, so `#[ignore]`d: run with
//! `cargo test -p rinch --features gpu --test it -- gpu_gradient_focal_outside_3748:: --ignored --test-threads=1`.

use super::gpu_gradient_extend_3625::{Line, scene_case};
use peniko::Extend;

/// Runs one strip and checks it compared pixels outside the cone.
fn case(line: Line, extend: Extend) {
    let outside = scene_case(line, extend);
    assert!(
        outside >= 20_000,
        "only {outside} pixels outside the cone: the strip no longer tests `is_valid`"
    );
}

/// The focal point outside the end circle, the radius growing towards it.
#[test]
#[ignore = "needs a GPU adapter"]
fn focal_point_outside_repeated() {
    let line = Line::Radial {
        c0: (300.0, 64.0),
        r0: 0.0,
        c1: (1300.0, 64.0),
        r1: 500.0,
    };
    case(line, Extend::Repeat);
}

/// As above, a narrower cone, reflected.
#[test]
#[ignore = "needs a GPU adapter"]
fn focal_point_outside_reflected() {
    let line = Line::Radial {
        c0: (100.0, 64.0),
        r0: 0.0,
        c1: (1100.0, 64.0),
        r1: 200.0,
    };
    case(line, Extend::Reflect);
}

/// Two circles, the start one the larger and neither inside the other:
/// the cone's point is past the end circle.
#[test]
#[ignore = "needs a GPU adapter"]
fn larger_start_circle_outside_reflected() {
    let line = Line::Radial {
        c0: (500.0, 64.0),
        r0: 300.0,
        c1: (1500.0, 64.0),
        r1: 100.0,
    };
    case(line, Extend::Reflect);
}

/// The focal point on the end circle: a half-plane.
#[test]
#[ignore = "needs a GPU adapter"]
fn focal_point_on_the_circle_repeated() {
    let line = Line::Radial {
        c0: (500.0, 64.0),
        r0: 0.0,
        c1: (740.0, 244.0),
        r1: 300.0,
    };
    case(line, Extend::Repeat);
}
