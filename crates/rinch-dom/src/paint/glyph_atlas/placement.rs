use peniko::kurbo::Affine;

use super::SUBPIXEL_BUCKETS;

/// Where a glyph lands on the device grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placement {
    /// The whole device pixel the glyph's origin is drawn at.
    pub x: i32,
    /// The device row of the baseline.
    pub y: i32,
    /// The sub-pixel bucket, `0..SUBPIXEL_BUCKETS`.
    pub bucket: u8,
}

/// The device position `(x, y)` on the atlas's grid: the bucket nearest the
/// fractional x (a fraction past the last bucket rounds up to the next pixel's
/// bucket 0), and the baseline on the nearest row.
pub fn place(x: f64, y: f64) -> Placement {
    let n = SUBPIXEL_BUCKETS as f64;
    let q = (x * n).round();
    let ix = (q / n).floor();
    let bucket = (q - ix * n) as u8;
    Placement {
        x: ix as i32,
        y: (y + 0.5).floor() as i32,
        bucket: bucket.min(SUBPIXEL_BUCKETS - 1),
    }
}

/// The uniform scale `transform` draws glyphs at, if the atlas can draw under
/// it: no rotation or skew, the same positive scale on both axes, finite. A
/// glyph is then rasterised at `font_size * scale` and placed by mapping its
/// origin. `None` sends the run to the painter's own path.
pub fn atlas_scale(transform: Affine) -> Option<f64> {
    let [a, b, c, d, e, f] = transform.as_coeffs();
    (b == 0.0
        && c == 0.0
        && a > 0.0
        && (a - d).abs() <= a * 1e-6
        && a.is_finite()
        && e.is_finite()
        && f.is_finite())
    .then_some(a)
}
