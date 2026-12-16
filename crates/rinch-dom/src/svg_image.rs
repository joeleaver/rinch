//! SVG files as images (#2111): `<img src="icon.svg">`, `background-image:
//! url(icon.svg)`, `mask-image: url(icon.svg)` and an app scheme's SVG bytes.
//!
//! An inline `<svg>` element is a different thing: it is part of the DOM and
//! `paint/svg.rs` draws it. This module is for an SVG **file** used as an
//! image. It is parsed once, at decode (on the load thread natively), by
//! `usvg` into a tree, and rasterised by `resvg` **at the size it is drawn
//! at**, in device pixels: [`VectorImage::raster`], called by the paint of an
//! `<img>` and by a background or mask layer's tile. So an icon stays sharp
//! under any zoom, DPI or CSS size, where rasterising once at the natural size
//! and scaling that would blur it.
//!
//! **An SVG file is untrusted input, drawn only within a profile** (the
//! reviews of #2125 broke a cost estimate three times, then a checker that
//! read the file differently from usvg; so usvg is given not the file but a
//! document `svg_sanitize` rebuilds from it, holding only the profile, with
//! unique ids, resolved references and CSS inlined, and every count is
//! taken on that document). A file that uses anything outside the profile is
//! refused whole — nothing is drawn, and one reason is logged — never drawn
//! in part; a reference that resolves to nothing of the right kind is
//! dropped, as Chrome 156 ignores one:
//! - **Elements**: `svg`, `g`, `defs`, `symbol`, `use`, `a`, `switch`,
//!   `path`, `rect`, `circle`, `ellipse`, `line`, `polyline`, `polygon`,
//!   `linearGradient`, `radialGradient` (at most [`MAX_GRADIENT_STOPS`]
//!   `stop`s each), `title`, `desc`, `metadata`, `style`; `clipPath`, `mask`,
//!   `pattern` and `marker` one level deep (one that itself uses a clip path,
//!   mask, pattern or marker, or takes another's `href`, is refused); and
//!   `filter` with at most [`MAX_FILTER_PRIMITIVES`] of `feGaussianBlur`,
//!   `feOffset`, `feFlood`, `feColorMatrix`, `feComposite`, `feBlend`,
//!   `feDropShadow` and `feMerge` (at most [`MAX_MERGE_NODES`] inputs).
//!   **Ignored**, drawn as nothing, whatever they hold: `text`, `image`,
//!   `foreignObject`, elements outside the SVG namespace and elements usvg
//!   does not know (an editor's `sodipodi:namedview`, Inkscape's `flowRoot`,
//!   `metadata`'s RDF), which usvg skips subtree and all. Any other element
//!   usvg would draw refuses the file (`feTurbulence`, `feMorphology`,
//!   `feConvolveMatrix`, the lighting filters, `feImage`, `feTile`,
//!   `feDisplacementMap`, `feComponentTransfer`, `tref`, …).
//! - **CSS** in `<style>`: rules whose selectors are type, `*`, `.class` and
//!   `#id` compounds with at most one combinator; no `@` rule, pseudo-class
//!   or attribute selector. The rules are matched by `svg_sanitize` and
//!   their declarations written onto the elements; no `<style>` reaches
//!   usvg (whose CSS matching backtracks on descendant chains).
//! - **The doctype** is read by a strict grammar ([`prescan`]): its internal
//!   subset may hold only flat `<!ENTITY name "value">` declarations, each
//!   name once; their references expand to at most [`MAX_ENTITY_EXPANSION`]
//!   bytes, checked again from what roxmltree holds after it parses.
//! - **Counts**: nesting at most [`MAX_DEPTH`] as written and as expanded,
//!   at most [`MAX_NODES`] elements once `<use>` and other references are
//!   expanded (counted on the rebuilt document, markers on the vertices of
//!   the path data as rewritten, before usvg builds the tree), each raster
//!   at most [`MAX_RASTER_PX`], each layer at most [`MAX_LAYER_PX`] and each
//!   pattern tile at most [`MAX_RASTER_PX`] device pixels.
//! - **A work budget**, [`MAX_RASTER_WORK`], stays as a backstop: the
//!   bounding-box area resvg paints scaled to the drawn size, plus a cost per
//!   element, per dash and per filter pixel.
//! - Parsing and rasterising run under `catch_unwind`: a panic in usvg or
//!   resvg fails that image (and it is not rasterised again), not the app.
//! - Rasters are kept per drawn size in one cache per thread, at most
//!   [`RASTER_BUDGET_BYTES`] in all; a raster the frame being painted uses is
//!   never evicted (#1156's rule for background tiles), so any number of sizes
//!   on screen are made once, and one no frame has used for
//!   [`RASTER_IDLE_FRAMES`] painted frames is let go.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64};

use resvg::usvg;

use crate::image_cache::DecodedImage;

mod bytes;
mod cache;
mod decode;
mod raster;

pub use bytes::{prescan, sanitized_text, sniff_svg, source_says_svg};
pub use cache::{BudgetGuard, begin_frame, raster_bytes, resvg_renders, test_budget, usvg_parses};
pub use decode::decode_svg;

#[cfg(test)]
mod tests;

/// The most device pixels one raster has (16 MB of RGBA), counted after
/// rounding up to whole pixels. A larger draw is rasterised at this many
/// pixels, keeping its shape, and scaled up by the painter.
pub const MAX_RASTER_PX: f64 = 4.0 * 1024.0 * 1024.0;

/// The deepest an SVG file may nest, as written (elements) and as usvg
/// expands it (each `<use>` or other reference a level). Real icons and
/// illustrations nest a few dozen deep; a debug build survives this many on
/// a 2 MB stack with room to spare (roxmltree, usvg and resvg each recurse
/// once per level, and a debug build overflowed 2 MB at about 1,000).
pub const MAX_DEPTH: usize = 128;

/// The most elements an SVG file may expand to (each reference counted as a
/// copy of what it names): far beyond a detailed illustration (a few
/// thousand paths).
pub const MAX_NODES: u64 = 100_000;

/// The most bytes all references to an internal DTD's entities may expand to.
pub const MAX_ENTITY_EXPANSION: usize = 1 << 20;

/// The most work one raster may take, in units of one translucent solid
/// pixel painted (about 2 ns of resvg on one core, release): the
/// bounding-box area painted, a gradient's by [`gradient_factor`], plus
/// [`WORK_PER_ELEMENT`] an element, [`WORK_PER_DASH`] a dash and each filter
/// primitive's cost per pixel. Measured as user + sys CPU time with
/// `/usr/bin/time -v` around `svg_work_probe`: 2.46e8 of translucent solid
/// rects at 2400x1600 took 0.50 s, 64-stop linear and radial gradients at
/// 2.0e8 and 2.4e8 took 0.22 and 0.23 s (the factor is conservative). So a
/// file at the cap, 2e8, takes about 0.4 s at most. (Until the fifth review
/// of #2125 the cap was 1e9, about 2.2 s, and gradients were charged as
/// solid fills, so 64-stop ones ran 6.5x over: 8 s at the cap.) A 1200x800
/// illustration of 2,000 small shapes estimates at 2.1e7 (29 ms).
pub const MAX_RASTER_WORK: f64 = 2.0e8;

/// What a pixel of a gradient fill or stroke costs resvg, in translucent
/// solid pixels, by its kind and stop count (measured with
/// `svg_work_probe` over 2,400x1,600 of overlapping rects: linear 2, 8 and
/// 64 stops 2.2x, 4.0x and 6.5x; radial 3.5x, 3.8x and 7.9x).
pub fn gradient_factor(radial: bool, stops: usize) -> f64 {
    let base = if radial { 2.5 } else { 1.2 };
    base + 0.9 * (stops.max(2) as f64).log2()
}

/// What each element drawn costs resvg whatever its size, as pixels painted
/// (about 14 µs a path, measured, against about 1.3 ns a pixel).
pub const WORK_PER_ELEMENT: f64 = 1.0e4;

/// The bytes every SVG raster on one thread may hold together: 64 MB.
/// Charged at 8 bytes a pixel (the raster, and the painter's premultiplied
/// copy or GPU blob of it).
pub const RASTER_BUDGET_BYTES: usize = 64 << 20;

/// Painted frames a raster may go unused before it is let go.
pub const RASTER_IDLE_FRAMES: u64 = 60;

/// The most device pixels one isolated layer may have (a group with a
/// filter, mask, clip or opacity is drawn into a pixmap of its own, and a
/// filter region may reach five times the canvas each way, as resvg clamps
/// it): 16M px, 64 MB a pixmap.
pub const MAX_LAYER_PX: f64 = 16.0 * 1024.0 * 1024.0;

/// The most `stop`s one gradient may have (each is a ramp segment resvg
/// evaluates per pixel it fills).
pub const MAX_GRADIENT_STOPS: usize = 64;

/// The most primitives one `filter` may chain. Inkscape's drop shadow is
/// five (flood, composite, blur, offset, composite).
pub const MAX_FILTER_PRIMITIVES: usize = 6;

/// The most inputs one `feMerge` may composite.
pub const MAX_MERGE_NODES: usize = 8;

/// The most selectors all of a file's `<style>` sheets may hold (each is
/// matched against every element).
pub const MAX_SELECTORS: usize = 1024;

/// What one dash of a dashed stroke costs, as pixels painted (about 140 ns a
/// dash, measured).
pub const WORK_PER_DASH: f64 = 100.0;

/// What an image says about its own size: CSS's natural width, height and
/// ratio, each of which an SVG may lack. A raster image has all three.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct NaturalSize {
    pub width: Option<f32>,
    pub height: Option<f32>,
    /// Width over height.
    pub ratio: Option<f32>,
}

impl NaturalSize {
    /// A raster image's: its pixel size, and their ratio when neither is 0.
    pub fn of_pixels(width: u32, height: u32) -> Self {
        let (w, h) = (width as f32, height as f32);
        Self {
            width: Some(w),
            height: Some(h),
            ratio: (w > 0.0 && h > 0.0).then(|| w / h),
        }
    }
}

/// An SVG file, parsed.
pub struct VectorImage {
    tree: usvg::Tree,
    /// The root's `viewBox` and `preserveAspectRatio`, which map the drawing
    /// into whatever box it is drawn into. `None`: stretched.
    view_box: Option<(svgtypes::ViewBox, svgtypes::AspectRatio)>,
    natural: NaturalSize,
    /// The device pixels a raster paints per pixel of the raster, estimated
    /// from bounding boxes (see [`MAX_RASTER_WORK`]).
    work_per_pixel: f64,
    /// The elements usvg built (each copy of a reference counted).
    elements: u64,
    /// The dashes its dashed strokes are cut into (each path's capped at
    /// tiny-skia's million).
    dashes: f64,
    /// The tree's own size, which the drawn size scales.
    canvas: (f64, f64),
    /// Each filter primitive's region and cost per pixel.
    filters: Vec<FilterWork>,
    /// The largest isolated layer, in tree units squared.
    max_layer: f64,
    /// The largest pattern tile, in tree units squared.
    max_tile: f64,
    /// Process-unique: the raster cache's key.
    id: u64,
    made: AtomicU64,
    /// A refused or failed raster has been logged.
    warned: AtomicBool,
    /// resvg panicked on this file: it is not rasterised again.
    broken: AtomicBool,
}

/// One filter primitive's work: its region (the filter's, in tree units
/// squared, clamped as resvg clamps it) and its cost per pixel of that
/// region, in pixels painted.
struct FilterWork {
    area: f64,
    per_pixel: f64,
}

/// A raster of a [`VectorImage`] at one drawn size: draw `image`'s pixels so
/// that `drawn` device pixels of them cover the image's box. `image` is
/// `ceil(drawn)` pixels; the fraction beyond `drawn` is transparent.
#[derive(Clone)]
pub struct VectorRaster {
    pub image: Arc<DecodedImage>,
    pub drawn: (f64, f64),
}

impl std::fmt::Debug for VectorImage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VectorImage")
            .field("natural", &self.natural)
            .finish_non_exhaustive()
    }
}
