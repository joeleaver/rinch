//! A randomized differential for the software painter's clip shortcuts
//! (#907, from the review of PR #959): random nested clip / layer / fill
//! sequences — rects and rounded rects at fractional, huge and negative
//! coordinates, under translate, scale, flip, rotate and skew — painted by
//! the fast painter and by the reference painter, which must agree byte for
//! byte.
//!
//! Since #3314 the fast painter's clip masks cover only their clip within the
//! enclosing mask (under a damage clip, at most the damage), while reference
//! mode keeps them surface-sized: so this is also the oracle for masks at an
//! origin. The sequences draw, besides fills, alpha masks (a box shadow's or
//! a glyph's coverage: the whole-pixel path writes into a mask of its own
//! through the clip, the others go through `draw_pixmap`) and images (opaque
//! ones at scale 1 and 2 on whole pixels take the hand-written copy that
//! reads the clip's bytes; the rest `draw_pixmap`), and the outer damage
//! clip is sometimes flush with the surface's edges. Rect clips whose device
//! edges are whole pixels are full masks that hold no bytes (#3660), so the
//! transforms are sometimes whole-pixel translations; and so are a rect
//! traced by a path, a rounded rect with no radius, and a rect turned by a
//! right angle onto whole pixels (#3737), so the shapes include rect paths
//! and the transforms half and quarter turns.
//!
//! In a release build this kills the "fully covered rect's margin moved one
//! pixel outward" mutant by pixels, which `skia_painter_oracle_tests` kills
//! only through `push_clip`'s debug assertions. Debug builds run fewer cases
//! (the assertions re-rasterise every skipped clip); `CLIP_DIFF_CASES=n`
//! overrides the count.

use peniko::kurbo::{Affine, Rect, RoundedRect, RoundedRectRadii, Shape};
use peniko::{Brush, Color, Fill};
use rinch_dom::paint::painter::BlendMode;
use rinch_dom::paint::painter::{PaintImage, PaintShape, Painter};
use rinch_dom::paint::skia_painter::TinySkiaPainter;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0 >> 33
    }
    fn f(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (self.next() as f64 / (1u64 << 31) as f64) * (hi - lo)
    }
    fn pick(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

#[derive(Clone, Debug)]
enum Op {
    Clip(Affine, PaintShape),
    Layer(f32),
    Fill(Affine, PaintShape, [u8; 4]),
    /// Coverage `w` x `h`, its colour, where.
    AlphaMask(Affine, u32, u32, Vec<u8>, [u8; 4]),
    /// RGBA `w` x `h` (premultiplied-ready straight alpha), opaque or not,
    /// where.
    Image(Affine, u32, u32, Vec<u8>, bool),
    Pop,
}

/// `n` bytes of noise from `r`, with runs of 0 and 255 so masks and images
/// have the fixed points as well as everything between.
fn noise(r: &mut Rng, n: usize) -> Vec<u8> {
    (0..n)
        .map(|_| match r.pick(4) {
            0 => 0,
            1 => 255,
            _ => r.pick(256) as u8,
        })
        .collect()
}

/// Where an alpha mask or image goes: mostly on whole pixels (the paths the
/// painter writes by hand), sometimes scaled by 2 there, sometimes anywhere.
fn placement(r: &mut Rng) -> Affine {
    let at = |r: &mut Rng, lim: u32| r.f(-20.0, lim as f64 + 5.0).floor();
    let t = Affine::translate((at(r, W), at(r, H)));
    match r.pick(5) {
        0 | 1 => t,
        2 => t * Affine::scale(2.0),
        _ => transform(r),
    }
}

const W: u32 = 97;
const H: u32 = 83;

fn coord(r: &mut Rng, lim: f64) -> f64 {
    match r.pick(6) {
        0 => r.f(-lim, 2.0 * lim).round(),
        1 => r.f(-lim, 2.0 * lim).round() + [0.0001, -0.0001, 0.5, 0.25, 0.999][r.pick(5) as usize],
        2 => [0.0, lim, -0.3, lim + 0.3][r.pick(4) as usize],
        3 => [-40000.0, 40000.0, -1.0e6, 1.0e6][r.pick(4) as usize],
        _ => r.f(-lim, 2.0 * lim),
    }
}

fn shape(r: &mut Rng) -> PaintShape {
    let (a, b) = (coord(r, W as f64), coord(r, W as f64));
    let (c, d) = (coord(r, H as f64), coord(r, H as f64));
    let rect = Rect::new(a.min(b), c.min(d), a.max(b), c.max(d));
    let kind = r.pick(5);
    if kind < 2 {
        PaintShape::Rect(rect)
    } else if kind == 2 {
        // The rect as a path (a full mask on whole pixels, #3737).
        PaintShape::BezPath(rect.to_path(0.1))
    } else {
        let rad = |r: &mut Rng| [0.0, 0.5, 3.0, 7.3, 20.0, 200.0][r.pick(6) as usize];
        PaintShape::RoundedRect(RoundedRect::from_rect(
            rect,
            RoundedRectRadii::new(rad(r), rad(r), rad(r), rad(r)),
        ))
    }
}

fn transform(r: &mut Rng) -> Affine {
    let s = [1.0, 1.25, 1.5, 0.75, -1.0, 2.0][r.pick(6) as usize];
    let sy = if r.pick(3) == 0 {
        [1.0, 1.5, -1.25][r.pick(3) as usize]
    } else {
        s
    };
    // A third of them by whole pixels, so whole-pixel rect clips (full
    // masks, #3660) are drawn under other clips and other masks are drawn
    // under them.
    let t = if r.pick(3) == 0 {
        Affine::translate((r.f(-10.0, 10.0).round(), r.f(-10.0, 10.0).round()))
    } else {
        Affine::translate((r.f(-10.0, 10.0), r.f(-10.0, 10.0)))
    };
    // The right-angle turns are moved back over the surface by whole pixels.
    let (w, h) = (W as f64, H as f64);
    let base = match r.pick(10) {
        0 => Affine::IDENTITY,
        1 => Affine::rotate(r.f(-0.3, 0.3)),
        2 => Affine::translate((h, 0.0)) * Affine::rotate(std::f64::consts::FRAC_PI_2),
        3 => Affine::new([1.0, 0.0, 0.2, 1.0, 0.0, 0.0]),
        4 => Affine::translate((w, h)) * Affine::rotate(std::f64::consts::PI),
        5 => Affine::translate((0.0, w)) * Affine::rotate(-std::f64::consts::FRAC_PI_2),
        _ => Affine::scale_non_uniform(s, sy),
    };
    if s < 0.0 || sy < 0.0 {
        Affine::translate((W as f64, H as f64)) * base * t
    } else {
        t * base
    }
}

fn gen_ops(r: &mut Rng) -> Vec<Op> {
    let mut ops = Vec::new();
    let mut depth = 0;
    // outer damage clip, like build_pixels: whole pixels, sometimes flush
    // with the surface's edges (where its padded mask is clamped)
    let (mut dx0, mut dy0) = (
        r.f(0.0, W as f64 - 10.0).floor(),
        r.f(0.0, H as f64 - 10.0).floor(),
    );
    let mut dx1 = (dx0 + r.f(1.0, 60.0)).floor().min(W as f64);
    let mut dy1 = (dy0 + r.f(1.0, 60.0)).floor().min(H as f64);
    match r.pick(4) {
        0 => (dx0, dy0) = (0.0, 0.0),
        1 => (dx1, dy1) = (W as f64, H as f64),
        _ => {}
    }
    if r.pick(4) != 0 {
        ops.push(Op::Clip(
            Affine::IDENTITY,
            PaintShape::Rect(Rect::new(dx0, dy0, dx1, dy1)),
        ));
        depth += 1;
    }
    for _ in 0..(10 + r.pick(20)) {
        match r.pick(9) {
            7 => {
                let (w, h) = (1 + r.pick(30) as u32, 1 + r.pick(30) as u32);
                let m = noise(r, (w * h) as usize);
                let c = [r.pick(256) as u8, 40, 200, [255u8, 160][r.pick(2) as usize]];
                ops.push(Op::AlphaMask(placement(r), w, h, m, c));
            }
            8 => {
                let (w, h) = (1 + r.pick(30) as u32, 1 + r.pick(30) as u32);
                let opaque = r.pick(3) != 0;
                let mut px = noise(r, (w * h * 4) as usize);
                for p in px.as_chunks_mut::<4>().0 {
                    if opaque {
                        p[3] = 255;
                    }
                    // Premultiplied input: no channel above alpha.
                    for c in 0..3 {
                        p[c] = p[c].min(p[3]);
                    }
                }
                ops.push(Op::Image(placement(r), w, h, px, opaque));
            }
            0..=2 => {
                ops.push(Op::Clip(transform(r), shape(r)));
                depth += 1;
            }
            3 => {
                ops.push(Op::Layer([0.5, 1.0, 0.7][r.pick(3) as usize]));
                depth += 1;
            }
            4 if depth > 0 => {
                ops.push(Op::Pop);
                depth -= 1;
            }
            _ => {
                let c = [
                    r.pick(256) as u8,
                    r.pick(256) as u8,
                    r.pick(256) as u8,
                    [255u8, 128][r.pick(2) as usize],
                ];
                let s = if r.pick(2) == 0 {
                    PaintShape::Rect(Rect::new(-50.0, -50.0, 500.0, 500.0))
                } else {
                    shape(r)
                };
                ops.push(Op::Fill(transform(r), s, c));
            }
        }
    }
    for _ in 0..depth {
        ops.push(Op::Pop);
    }
    ops
}

fn run(p: &mut TinySkiaPainter, ops: &[Op]) -> Vec<u8> {
    p.fill_white();
    for op in ops {
        match op {
            Op::Clip(t, s) => p.push_clip(Fill::NonZero, *t, s),
            Op::Layer(o) => p.push_layer(
                BlendMode::default(),
                *o,
                Affine::IDENTITY,
                &PaintShape::Rect(Rect::new(0.0, 0.0, W as f64, H as f64)),
            ),
            Op::Fill(t, s, c) => p.fill(
                Fill::NonZero,
                *t,
                &Brush::Solid(Color::from_rgba8(c[0], c[1], c[2], c[3])),
                s,
            ),
            Op::AlphaMask(t, w, h, m, c) => {
                p.draw_alpha_mask(m, *w, *h, Color::from_rgba8(c[0], c[1], c[2], c[3]), *t)
            }
            Op::Image(t, w, h, px, opaque) => p.draw_image(
                &PaintImage {
                    data: px,
                    width: *w,
                    height: *h,
                    decoded: None,
                    frame: None,
                    opaque: *opaque,
                    sampling: Default::default(),
                },
                *t,
            ),
            Op::Pop => p.pop_layer(),
        }
    }
    p.end_frame();
    p.pixels().to_vec()
}

#[test]
fn random_clip_sequences_match_the_reference_painter() {
    let default = if cfg!(debug_assertions) { 400 } else { 3000 };
    let n: u64 = std::env::var("CLIP_DIFF_CASES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default);
    let mut fast = TinySkiaPainter::new(W, H);
    let mut refp = TinySkiaPainter::new(W, H);
    refp.set_reference_mode(true);
    let mut cases = 0u64;
    for seed in 0..n {
        let mut r = Rng(seed * 7919 + 13);
        let ops = gen_ops(&mut r);
        let a = run(&mut fast, &ops);
        let b = run(&mut refp, &ops);
        if a != b {
            let diff = a.iter().zip(&b).position(|(x, y)| x != y).unwrap();
            panic!(
                "seed {seed}: pixel differs at byte {diff} (px {},{}): {:?}",
                (diff / 4) as u32 % W,
                (diff / 4) as u32 / W,
                ops
            );
        }
        cases += 1;
    }
    let s = fast.stats();
    let rs = refp.stats();
    // Positive control: the cases ran, and the fast painter took its
    // shortcuts on them (the reference fills every clip over the surface).
    assert_eq!(cases, n);
    assert!(
        s.clip_mask_px < rs.clip_mask_px,
        "fast {} vs reference {}",
        s.clip_mask_px,
        rs.clip_mask_px
    );
    // ... and the hand-written image copy ran, through clips of every kind.
    assert!(s.opaque_image_copies > 0, "{s:?}");
}
