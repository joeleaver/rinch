//! #3625: a gradient's hard stops are drawn where they are on the GPU under
//! `Extend::Repeat` and `Extend::Reflect`, and in two-point radial gradients:
//! one that ends on a point (Vello's `RAD_GRAD_SWAPPED`, where the fine
//! shader reads `1 - t`), one between two circles, and one from a focal
//! point. Chrome draws each the same.
//!
//! #3613 (joeleaver/vello-fork#29) made Vello's ramp mark each hard stop's
//! place within its sample, so the fine shader draws the stop exactly rather
//! than halfway between the two samples nearest it (`ramp_texel` in
//! `fine.wgsl`). `gpu_gradient_hard_stops_3613` pins that under `pad` only.
//! Here each test draws one 2048x128 strip whose colour line is 700px long
//! (a sample every 1.37px), red and blue in turn between hard stops at 15%,
//! 40%, 65% and 90%, with the colours at 0% and 100% both red, so a repeat
//! joins without a seam:
//!
//! - `repeating-linear-gradient(to right, ...)` and
//!   `repeating-radial-gradient(circle 700px at 200px -300px, ...)`, through
//!   rinch's CSS painter (both painters), where the period is 700px;
//! - Vello scenes, as an app draws through `rinch::vello`: a linear gradient
//!   from (0, 0) to (700, 0) and a radial of radius 700 about (200, -300),
//!   both reflected; a radial from the circle of radius 700 about (1024, 64)
//!   to the point (1100, 64), repeated; one from the circle of radius 300
//!   about (1024, 200) to the circle of radius 900 about (1000, 150), and one
//!   from the point (900, 64) to the circle of radius 550 about (1000, 100),
//!   both reflected.
//!
//! Every strip crosses an end of the colour line, so stops are drawn in a
//! repeated or mirrored period too (the swapped radial's outside its start
//! circle, before `t = 0`, and the two-circle radial's inside its start
//! circle).
//!
//! **Against Chrome.** The expected colour of a pixel is the colour line's
//! at the pixel centre's place on it, worked out exactly ([`place`]).
//! Chrome 159 (headless, one device pixel a CSS pixel) draws exactly that
//! on every pixel whose centre is more than 0.012px from a hard stop (along
//! the gradient): the CSS strips as written above and the scenes as SVG
//! gradients with `gradientUnits="userSpaceOnUse"` and `spreadMethod`, the
//! page `gpu_gradient_extend_3625.html` beside this file (the swapped radial
//! drawn from its point outwards with the stops reversed, the same
//! gradient, as SVG cannot end on a radius of 0). Its two-point conical
//! gradients miss by up to 0.0117px there, as float error, and the
//! concentric and linear ones not at all. So the tolerance is [`BAND`]: a
//! pixel whose centre is within 0.02px of a hard stop is not compared, and
//! every other pixel is Chrome's colour exactly.
//!
//! **The tests can fail.** In each strip at least [`TELLING`] compared
//! pixels lie between a hard stop and the middle of its two nearest samples,
//! where reading the nearest sample (Vello before #3613) gives the other
//! colour, and at least [`TELLING`] of them in a repeated or mirrored
//! period; each test counts them. With the fork's hard-stop marks turned off
//! (`ramp_texel` always reading the nearest sample), all five scene tests
//! and the GPU half of the two CSS tests failed.
//!
//! Needs an adapter, so `#[ignore]`d: run with
//! `cargo test -p rinch --features gpu --test it -- gpu_gradient_extend_3625:: --ignored --test-threads=1`.

use crate::support::vello_pixels as pixels;

use peniko::kurbo::{Affine, Point, Rect};
use peniko::{Brush, Color, Extend, Fill, Gradient};
use rinch_core::dom::DomTree;
use rinch_dom::RinchDocument;
use rinch_dom::paint::skia_painter::TinySkiaPainter;
use rinch_dom::paint::vello_painter::VelloPainter;

const W: u32 = 2048;
const H: u32 = 128;

/// The colour line's length in the linear and concentric strips, and the
/// CSS gradients' period.
const PERIOD: f64 = 700.0;

/// The hard stops, as fractions of the colour line: red before the first,
/// then blue and red in turn.
const HARD_STOPS: [f64; 4] = [0.15, 0.4, 0.65, 0.9];

/// A pixel whose centre is within this many px of a hard stop is not
/// compared (see the module docs).
const BAND: f64 = 0.02;

/// At least this many compared pixels in each strip would take the wrong
/// colour from the nearest sample, and as many again in a repeated or
/// mirrored period. Each strip has 384 to 630, and 180 to 276 (measured).
const TELLING: usize = 150;

/// Vello's ramp: `GRADIENT_WIDTH` (512) samples, the first at 0 and the
/// last at 1.
const RAMP_LAST: f64 = 511.0;

const RED: [u8; 3] = [255, 0, 0];
const BLUE: [u8; 3] = [0, 0, 255];
const WHITE: [u8; 3] = [255, 255, 255];

/// A strip's colour line.
#[derive(Clone, Copy)]
pub(super) enum Line {
    /// Along x, from 0 to [`PERIOD`].
    Linear,
    /// From the circle about `c0` of radius `r0` (`t = 0`) to the one about
    /// `c1` of radius `r1` (`t = 1`).
    Radial {
        c0: (f64, f64),
        r0: f64,
        c1: (f64, f64),
        r1: f64,
    },
}

const CONCENTRIC: Line = Line::Radial {
    c0: (200.0, -300.0),
    r0: 0.0,
    c1: (200.0, -300.0),
    r1: PERIOD,
};

/// The place on `line` of the point (x, y), as Skia and the canvas spec
/// define a two-point gradient's: the largest `t` whose circle passes
/// through the point with a radius of at least 0. `None` where no circle
/// does: outside the cone of a radial whose focal point is on or outside
/// its end circle (#3748), which paints nothing there.
fn place(line: Line, x: f64, y: f64) -> Option<f64> {
    let Line::Radial { c0, r0, c1, r1 } = line else {
        return Some(x / PERIOD);
    };
    // |p - c0 - t (c1 - c0)| = r0 + t (r1 - r0), squared: a t² - 2 b t + c = 0.
    let (cx, cy, dr) = (c1.0 - c0.0, c1.1 - c0.1, r1 - r0);
    let (px, py) = (x - c0.0, y - c0.1);
    let a = cx * cx + cy * cy - dr * dr;
    let b = px * cx + py * cy + r0 * dr;
    let c = px * px + py * py - r0 * r0;
    let roots = if a.abs() < 1e-9 {
        [c / (2.0 * b), f64::NAN]
    } else {
        let disc = b * b - a * c;
        if disc < 0.0 {
            return None;
        }
        let s = disc.sqrt();
        let (t0, t1) = ((b + s) / a, (b - s) / a);
        [t0.max(t1), t0.min(t1)]
    };
    roots.into_iter().find(|t| r0 + t * dr >= 0.0)
}

/// `t` brought onto the colour line, 0 to 1.
fn extended(t: f64, extend: Extend) -> f64 {
    match extend {
        Extend::Repeat => t - t.floor(),
        Extend::Reflect => (t - 2.0 * (0.5 * t).round()).abs(),
        Extend::Pad => t.clamp(0.0, 1.0),
    }
}

/// The colour line's colour at `u` (0 to 1).
fn colour(u: f64) -> [u8; 3] {
    match HARD_STOPS.iter().filter(|&&h| u >= h).count() % 2 {
        0 => RED,
        _ => BLUE,
    }
}

/// The colour Vello drew at `u` before #3613: its nearest sample's.
fn nearest_sample(u: f64) -> [u8; 3] {
    colour((u * RAMP_LAST + 0.5).floor() / RAMP_LAST)
}

/// How far (in px) the point (x, y) is from the nearest hard stop, along the
/// gradient: its distance in `t`, over `t`'s rate of change there. (Each
/// period starts and ends red, so the joins are no change of colour.)
fn distance_to_a_stop(line: Line, extend: Extend, x: f64, y: f64) -> f64 {
    let t = |x, y| place(line, x, y).expect("every point is on the line");
    let e = 1e-3;
    let gx = (t(x + e, y) - t(x - e, y)) / (2.0 * e);
    let gy = (t(x, y + e) - t(x, y - e)) / (2.0 * e);
    let at = t(x, y);
    let stops: Vec<f64> = match extend {
        Extend::Reflect => {
            let n = (at / 2.0).round();
            (-1..=1)
                .flat_map(|k| {
                    HARD_STOPS.map(|h| [2.0 * (n + k as f64) + h, 2.0 * (n + k as f64) - h])
                })
                .flatten()
                .collect()
        }
        _ => (-1..=1)
            .flat_map(|k| HARD_STOPS.map(|h| at.floor() + k as f64 + h))
            .collect(),
    };
    let dt = stops
        .iter()
        .map(|s| (at - s).abs())
        .fold(f64::INFINITY, f64::min);
    dt / gx.hypot(gy)
}

/// How far (in px) the point (x, y) is from the edge of what `line`
/// paints. A two-point radial whose focal point (where its circles' radius
/// is 0) is outside its end circle paints only the cone from that point
/// between the circles' two common tangents, and one whose focal point is
/// on the end circle the half-plane beyond the tangent there (#3748).
/// Infinite for any other line, which paints the whole plane.
fn distance_to_the_edge(line: Line, x: f64, y: f64) -> f64 {
    let Line::Radial { c0, r0, c1, r1 } = line else {
        return f64::INFINITY;
    };
    let (dx, dy, dr) = (c1.0 - c0.0, c1.1 - c0.1, r1 - r0);
    let d = dx.hypot(dy);
    assert!(dr != 0.0, "no strip (two equal radii) here");
    // A focal point on the end circle has |dr| = d; the tolerance keeps it
    // a half-plane if `hypot` rounds `d` a hair low.
    if dr.abs() > d * (1.0 + 1e-9) {
        return f64::INFINITY;
    }
    // The focal point, and the axis the way the radius grows from it.
    let k = -r0 / dr;
    let (ax, ay) = (c0.0 + k * dx, c0.1 + k * dy);
    let (ux, uy) = (dx / d * dr.signum(), dy / d * dr.signum());
    // Each tangent leaves the focal point at the angle whose sine is
    // |dr| / d to the axis.
    let sin = (dr.abs() / d).min(1.0);
    let cos = (1.0 - sin * sin).sqrt();
    let (qx, qy) = (x - ax, y - ay);
    [1.0, -1.0]
        .map(|s| {
            let (vx, vy) = (ux * cos - s * uy * sin, uy * cos + s * ux * sin);
            if qx * vx + qy * vy < 0.0 {
                qx.hypot(qy)
            } else {
                (qx * vy - qy * vx).abs()
            }
        })
        .into_iter()
        .fold(f64::INFINITY, f64::min)
}

/// Checks `px` (`W` x `H`, from `painter`) against the colour line, as the
/// module docs say, and returns how many pixels it compared outside what
/// the line paints (white there, the page's colour). `telling` asks for the
/// nearest-sample count as well (the software painter's pixels prove
/// nothing about Vello's ramp, so its call skips it).
fn check(painter: &str, line: Line, extend: Extend, px: &[[u8; 4]], telling: bool) -> usize {
    let (mut bad, mut skipped, mut tells, mut tells_extended) = (Vec::new(), 0, 0, 0);
    let mut outside = 0;
    for y in 0..H {
        for x in 0..W {
            let (cx, cy) = (x as f64 + 0.5, y as f64 + 0.5);
            if distance_to_the_edge(line, cx, cy) < BAND {
                skipped += 1;
                continue;
            }
            let got: [u8; 3] = px[(y * W + x) as usize][..3].try_into().unwrap();
            let Some(t) = place(line, cx, cy) else {
                outside += 1;
                if got != WHITE {
                    bad.push(((x, y), got, WHITE));
                }
                continue;
            };
            if distance_to_a_stop(line, extend, cx, cy) < BAND {
                skipped += 1;
                continue;
            }
            let u = extended(t, extend);
            let want = colour(u);
            if got != want {
                bad.push(((x, y), got, want));
            }
            if nearest_sample(u) != want {
                tells += 1;
                if !(0.0..=1.0).contains(&t) {
                    tells_extended += 1;
                }
            }
        }
    }
    assert!(
        bad.is_empty(),
        "{painter}: {} pixels differ from Chrome, the first (pixel, got, Chrome): {:?}",
        bad.len(),
        &bad[..bad.len().min(8)]
    );
    // The band skips only the pixels at the stops and edges, not the strip.
    assert!(
        skipped < 400,
        "{painter}: {skipped} pixels within {BAND}px of a stop or an edge"
    );
    if telling {
        assert!(
            tells >= TELLING && tells_extended >= TELLING,
            "{painter}: only {tells} pixels ({tells_extended} past the line's ends) where \
             the nearest sample is the wrong colour: the strip no longer tests the marks"
        );
    }
    outside
}

/// The CSS stops: [`HARD_STOPS`] over a 700px period.
fn css_stops() -> String {
    let mut stops = vec!["red 0px".to_string()];
    let mut colours = ["red", "blue"].into_iter().cycle();
    let mut now = colours.next().unwrap();
    for h in HARD_STOPS {
        let at = h * PERIOD;
        stops.push(format!("{now} {at}px"));
        now = colours.next().unwrap();
        stops.push(format!("{now} {at}px"));
    }
    stops.push(format!("{now} {PERIOD}px"));
    stops.join(", ")
}

/// One `W` x `H` box with `background: <image>`, on both painters.
fn css_pixels(image: &str) -> [(&'static str, Vec<[u8; 4]>); 2] {
    let mut doc = RinchDocument::new();
    doc.load_css(&format!(
        "html, body {{ margin: 0; background: #fff; }}
         div {{ position: absolute; left: 0; top: 0; width: {W}px; height: {H}px; background: {image}; }}"
    ));
    let body = doc.body();
    let n = doc.create_element("div");
    doc.append_child(body, n);
    doc.resolve_layout(W as f32, H as f32);
    let mut layout_cx: parley::LayoutContext<Brush> = parley::LayoutContext::new();
    let mut gpu = VelloPainter::new();
    rinch_dom::paint::paint_document(
        &doc.tree,
        &mut gpu,
        1.0,
        (W as f32, H as f32),
        &mut doc.font_cx,
        &mut layout_cx,
    );
    let mut software = TinySkiaPainter::new(W, H);
    software.pixels_mut().fill(255);
    rinch_dom::paint::paint_document(
        &doc.tree,
        &mut software,
        1.0,
        (W as f32, H as f32),
        &mut doc.font_cx,
        &mut layout_cx,
    );
    [
        ("GPU", pixels::render(gpu.scene(), W, H)),
        ("software", software.pixels().as_chunks::<4>().0.to_vec()),
    ]
}

fn css_case(image: &str, line: Line) {
    for (painter, px) in css_pixels(image) {
        check(painter, line, Extend::Repeat, &px, painter == "GPU");
    }
}

/// `line` under `extend`, drawn into a Vello scene over the strip, checked;
/// returns how many pixels outside what it paints were compared ([`check`]).
pub(super) fn scene_case(line: Line, extend: Extend) -> usize {
    let gradient = match line {
        Line::Linear => Gradient::new_linear((0.0, 0.0), (PERIOD, 0.0)),
        Line::Radial { c0, r0, c1, r1 } => Gradient::new_two_point_radial(
            Point::new(c0.0, c0.1),
            r0 as f32,
            Point::new(c1.0, c1.1),
            r1 as f32,
        ),
    };
    let mut stops = vec![(0.0, Color::from_rgb8(255, 0, 0))];
    for (i, h) in HARD_STOPS.into_iter().enumerate() {
        let [before, after] = if i % 2 == 0 { [RED, BLUE] } else { [BLUE, RED] };
        stops.push((h as f32, Color::from_rgb8(before[0], before[1], before[2])));
        stops.push((h as f32, Color::from_rgb8(after[0], after[1], after[2])));
    }
    stops.push((1.0, Color::from_rgb8(255, 0, 0)));
    let brush = gradient.with_extend(extend).with_stops(stops.as_slice());
    let mut scene = vello::Scene::new();
    scene.fill(
        Fill::NonZero,
        Affine::IDENTITY,
        &brush,
        None,
        &Rect::new(0.0, 0.0, W as f64, H as f64),
    );
    check("GPU", line, extend, &pixels::render(&scene, W, H), true)
}

#[test]
#[ignore = "needs a GPU adapter"]
fn repeating_linear_gradient() {
    css_case(
        &format!("repeating-linear-gradient(to right, {})", css_stops()),
        Line::Linear,
    );
}

#[test]
#[ignore = "needs a GPU adapter"]
fn repeating_radial_gradient() {
    css_case(
        &format!(
            "repeating-radial-gradient(circle 700px at 200px -300px, {})",
            css_stops()
        ),
        CONCENTRIC,
    );
}

#[test]
#[ignore = "needs a GPU adapter"]
fn reflected_linear_gradient() {
    scene_case(Line::Linear, Extend::Reflect);
}

#[test]
#[ignore = "needs a GPU adapter"]
fn reflected_radial_gradient() {
    scene_case(CONCENTRIC, Extend::Reflect);
}

/// Ends on a point, so Vello swaps the circles and reads `1 - t`.
#[test]
#[ignore = "needs a GPU adapter"]
fn swapped_radial_gradient_repeated() {
    let line = Line::Radial {
        c0: (1024.0, 64.0),
        r0: 700.0,
        c1: (1100.0, 64.0),
        r1: 0.0,
    };
    scene_case(line, Extend::Repeat);
}

/// From a circle to a larger one about another centre, the first inside.
#[test]
#[ignore = "needs a GPU adapter"]
fn two_circle_radial_gradient_reflected() {
    let line = Line::Radial {
        c0: (1024.0, 200.0),
        r0: 300.0,
        c1: (1000.0, 150.0),
        r1: 900.0,
    };
    scene_case(line, Extend::Reflect);
}

/// From a focal point inside the end circle, off its centre.
#[test]
#[ignore = "needs a GPU adapter"]
fn focal_radial_gradient_reflected() {
    let line = Line::Radial {
        c0: (900.0, 64.0),
        r0: 0.0,
        c1: (1000.0, 100.0),
        r1: 550.0,
    };
    scene_case(line, Extend::Reflect);
}
