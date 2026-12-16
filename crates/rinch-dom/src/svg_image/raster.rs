//! Rasterising a [`VectorImage`] at the size it is drawn at.

use std::cell::Cell;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use peniko::kurbo;
use resvg::tiny_skia;

use super::bytes::guarded;
use super::cache::{BUDGET, RASTERS, RESVG_RENDERS, RasterEntry};
use super::{
    MAX_LAYER_PX, MAX_RASTER_PX, MAX_RASTER_WORK, NaturalSize, VectorImage, VectorRaster,
    WORK_PER_DASH, WORK_PER_ELEMENT,
};
use crate::image_cache::DecodedImage;

impl VectorImage {
    /// The file's natural size and ratio.
    pub fn natural(&self) -> NaturalSize {
        self.natural
    }

    /// The size a draw that knows no other lays the image out at (the
    /// `object-fit` box of an `<img>`): the natural size, a missing dimension
    /// from the ratio or the default object size, and for a ratio alone the
    /// largest box of that ratio inside 300x150 — what Chrome 156 reports as
    /// `naturalWidth`/`naturalHeight`.
    pub fn concrete(&self) -> (f64, f64) {
        let n = self.natural;
        let (w, h) = crate::replaced::default_sized(n.width, n.height, n.ratio);
        if w.is_infinite() {
            let (dw, dh) = crate::replaced::DEFAULT_OBJECT_SIZE;
            let r = n.ratio.unwrap_or(dw / dh);
            let (w, h) = if dw / dh > r {
                (dh * r, dh)
            } else {
                (dw, dw / r)
            };
            return (f64::from(w), f64::from(h));
        }
        (f64::from(w), f64::from(h))
    }

    /// How many rasters this image has made (a test's count).
    #[doc(hidden)]
    pub fn rasters_made(&self) -> u64 {
        self.made.load(Ordering::Relaxed)
    }

    /// The raster for drawing an `iw` x `ih` box of the image through
    /// `transform` (image units to device pixels): the device size that box
    /// covers is the box's sides scaled by the transform's (a rotation keeps
    /// the length, a skew or a 3D projection is approximated).
    pub fn raster_for(&self, iw: f64, ih: f64, transform: kurbo::Affine) -> Option<VectorRaster> {
        let [a, b, c, d, _, _] = transform.as_coeffs();
        self.raster(iw * a.hypot(b), ih * c.hypot(d))
    }

    /// How many rasters of this image this thread keeps now (a test's count).
    #[doc(hidden)]
    pub fn rasters_held(&self) -> usize {
        RASTERS.with_borrow(|c| c.entries.keys().filter(|k| k.0 == self.id).count())
    }

    /// The device pixels a `w` x `h` raster is estimated to paint, which
    /// [`MAX_RASTER_WORK`] bounds.
    pub fn estimated_work(&self, w: u32, h: u32) -> f64 {
        let (sx, sy) = (f64::from(w) / self.canvas.0, f64::from(h) / self.canvas.1);
        let filters: f64 = self
            .filters
            .iter()
            .map(|f| f.area * sx * sy * f.per_pixel)
            .sum();
        self.work_per_pixel * f64::from(w) * f64::from(h)
            + self.elements as f64 * WORK_PER_ELEMENT
            + self.dashes * WORK_PER_DASH
            + filters
    }

    /// Why a `w` x `h` raster may not be drawn, if it may not.
    fn refusal(&self, w: u32, h: u32) -> Option<String> {
        let (sx, sy) = (f64::from(w) / self.canvas.0, f64::from(h) / self.canvas.1);
        let work = self.estimated_work(w, h);
        if work > MAX_RASTER_WORK {
            return Some(format!(
                "rasterising it at {w}x{h} would paint about {work:.1e} pixels, past the \
                 limit of {MAX_RASTER_WORK:.1e}"
            ));
        }
        let layer = self.max_layer * sx * sy;
        if layer > MAX_LAYER_PX {
            return Some(format!(
                "at {w}x{h} it needs a {layer:.1e} px layer, past {MAX_LAYER_PX:.1e}"
            ));
        }
        let tile = self.max_tile * sx * sy;
        if tile > MAX_RASTER_PX {
            return Some(format!(
                "at {w}x{h} a pattern tile is {tile:.1e} px, past {MAX_RASTER_PX:.1e}"
            ));
        }
        None
    }

    fn warn_once(&self, why: &str) {
        if !self.warned.swap(true, Ordering::Relaxed) {
            tracing::warn!("SVG image not drawn: {why}");
        }
    }

    /// The drawing rasterised to cover `dw` x `dh` device pixels, made now or
    /// kept from an earlier draw at that size. `None` for an empty or
    /// non-finite size, a draw over [`MAX_RASTER_WORK`], or a file resvg
    /// panicked on.
    pub fn raster(&self, dw: f64, dh: f64) -> Option<VectorRaster> {
        if !(dw > 0.0 && dh > 0.0 && dw.is_finite() && dh.is_finite())
            || self.broken.load(Ordering::Relaxed)
        {
            return None;
        }
        // A huge draw is rasterised smaller, keeping its shape, so that the
        // whole pixels allocated (rounded up) stay within the cap.
        let whole = |v: f64| (v - 1e-6).ceil().max(1.0);
        let (mut dw, mut dh) = (dw, dh);
        while whole(dw) * whole(dh) > MAX_RASTER_PX {
            let shrink = (MAX_RASTER_PX / (whole(dw) * whole(dh))).sqrt().min(0.999);
            (dw, dh) = (dw * shrink, dh * shrink);
        }
        let key = (
            self.id,
            (dw * 64.0).round() as u64,
            (dh * 64.0).round() as u64,
        );
        let hit = RASTERS.with_borrow_mut(|c| {
            let frame = c.frame;
            c.entries.get_mut(&key).map(|e| {
                e.last_frame = frame;
                VectorRaster {
                    image: e.raster.clone(),
                    drawn: e.drawn,
                }
            })
        });
        if hit.is_some() {
            return hit;
        }
        let (w, h) = (whole(dw) as u32, whole(dh) as u32);
        if let Some(why) = self.refusal(w, h) {
            self.warn_once(&why);
            return None;
        }
        let size = self.tree.size();
        let (sw, sh) = (f64::from(size.width()), f64::from(size.height()));
        // usvg has already mapped the viewBox into the tree's own size;
        // undo that and map it into the drawn size instead, by the root's
        // `preserveAspectRatio`. With no viewBox, Chrome stretches.
        let transform = match &self.view_box {
            Some((vb, aspect)) => {
                let to_tree = view_box_transform(vb, aspect, sw, sh);
                let to_drawn = view_box_transform(vb, aspect, dw, dh);
                to_drawn.pre_concat(to_tree.invert()?)
            }
            None => tiny_skia::Transform::from_scale((dw / sw) as f32, (dh / sh) as f32),
        };
        RESVG_RENDERS.with(|n| n.set(n.get() + 1));
        let pixels = guarded("SVG rasterising", || {
            let mut pixmap = tiny_skia::Pixmap::new(w, h).ok_or("no pixmap")?;
            resvg::render(&self.tree, transform, &mut pixmap.as_mut());
            Ok(pixmap.take_demultiplied())
        });
        let pixels = match pixels {
            Ok(p) => p,
            Err(e) => {
                self.broken.store(true, Ordering::Relaxed);
                self.warn_once(&e);
                return None;
            }
        };
        let raster = Arc::new(DecodedImage::new(pixels, w, h));
        self.made.fetch_add(1, Ordering::Relaxed);
        let bytes = w as usize * h as usize * 8;
        RASTERS.with_borrow_mut(|c| {
            // Make room: least recently used first, never one this frame has
            // drawn (if only those are left, the frame's own rasters stay
            // over the budget until a later frame stops using them).
            let budget = BUDGET.with(Cell::get);
            let frame = c.frame;
            while c.bytes + bytes > budget {
                let Some(oldest) = c
                    .entries
                    .iter()
                    .filter(|(_, e)| e.last_frame < frame)
                    .min_by_key(|(_, e)| e.last_frame)
                    .map(|(k, _)| *k)
                else {
                    break;
                };
                let gone = c.entries.remove(&oldest).expect("listed");
                c.bytes -= gone.bytes;
            }
            c.bytes += bytes;
            c.entries.insert(
                key,
                RasterEntry {
                    raster: raster.clone(),
                    drawn: (dw, dh),
                    bytes,
                    last_frame: frame,
                },
            );
        });
        Some(VectorRaster {
            image: raster,
            drawn: (dw, dh),
        })
    }
}

/// The `viewBox` to viewport transform of SVG 1.1 §7.8, for a viewport of
/// `w` x `h` at the origin.
fn view_box_transform(
    vb: &svgtypes::ViewBox,
    aspect: &svgtypes::AspectRatio,
    w: f64,
    h: f64,
) -> tiny_skia::Transform {
    use svgtypes::Align as A;
    let (mut sx, mut sy) = (w / vb.w, h / vb.h);
    if aspect.align != A::None {
        let s = if aspect.slice { sx.max(sy) } else { sx.min(sy) };
        (sx, sy) = (s, s);
    }
    let (fx, fy) = match aspect.align {
        A::None | A::XMinYMin => (0.0, 0.0),
        A::XMidYMin => (0.5, 0.0),
        A::XMaxYMin => (1.0, 0.0),
        A::XMinYMid => (0.0, 0.5),
        A::XMidYMid => (0.5, 0.5),
        A::XMaxYMid => (1.0, 0.5),
        A::XMinYMax => (0.0, 1.0),
        A::XMidYMax => (0.5, 1.0),
        A::XMaxYMax => (1.0, 1.0),
    };
    let tx = -vb.x * sx + (w - vb.w * sx) * fx;
    let ty = -vb.y * sy + (h - vb.h * sy) * fy;
    tiny_skia::Transform::from_row(sx as f32, 0.0, 0.0, sy as f32, tx as f32, ty as f32)
}
