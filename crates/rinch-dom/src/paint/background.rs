//! Painting an element's background: the colour, and every image layer
//! sized, positioned and tiled by its entries of `background-size`,
//! `background-position`, `background-repeat` and `background-origin` (#468,
//! #1142).
//!
//! Before #468 none of those four reached `ComputedStyle`, and an image layer
//! was stretched over the border box. That is also what this module still
//! does for the case where it is right — an `auto`-sized image at `0 0` in a
//! box with no border — so the common gradient pays nothing extra: one fill,
//! no clip.
//!
//! What it models (css-backgrounds-3):
//!
//! - **The positioning area** is the `background-origin` box (§3.7; initial
//!   `padding-box`). The **painting area** is the border box: of
//!   `background-clip`, rinch reads only `text` (#2719, `text_clip.rs`), and
//!   paints every other value as its initial `border-box`.
//! - **The tile size** (§3.9). A gradient has no intrinsic size or ratio, so an
//!   `auto` axis, `cover` and `contain` are all the positioning area's; an
//!   image's `auto` is its intrinsic size (or keeps its ratio against the
//!   other axis), and `cover`/`contain` scale that ratio.
//! - **The position** (§3.6): a percentage is a share of the positioning area
//!   **less** the tile, so `100%` puts the tile's far edge on the area's.
//! - **Repetition** (§3.4): `repeat` tiles in both directions from the
//!   positioned tile across the painting area; `no-repeat` draws the one.
//!   `space` and `round` are painted as `repeat` — their spacing and rescaling
//!   are not modelled.
//!
//! # How a layer is drawn
//!
//! 1. **One tile covering the box** — every `auto` gradient at `0 0` without a
//!    border — is one fill into the box's shape, no clip.
//! 2. **Anything that repeats** is one [`Painter::fill_repeating`]. A raster
//!    `url()` tile is the image's own pixels (its mipmap level when drawn
//!    below half its size, #2456/#2534), scaled by the pattern's transform, so each device
//!    pixel takes one bilinear sample of it, as Chrome's does (#1753). Any
//!    other tile is rasterised once, at the resolution it lands on the device (a `scale()`d
//!    box rasterises bigger, a 12.5-device-pixel tile rasterises at 13 and is
//!    sampled back down bilinearly), and filled as a repeating pattern over the
//!    shape. An axis that does not repeat clips the pattern to the one-tile
//!    strip. The raster is cached by what determines its pixels, so a frame
//!    that does not change the layer does not re-rasterise it (counters
//!    `background_tile_rasters` / `background_tile_cache_hits`). A build
//!    without the software painter (`embed`) has nothing to rasterise with,
//!    and a `url()` layer needs nothing: its decoded image is the pattern's
//!    tile as it is, straight alpha, scaled to the tile size by the pattern's
//!    transform (#1158).
//! 3. **Otherwise tile by tile**, over only the tiles that can be seen (the
//!    window, the open clips and a partial repaint's damage): a `no-repeat`
//!    tile that does not cover the box, a tile too large to rasterise, and
//!    a repeating gradient layer in a build without the software painter.
//!    Never skipped, however many tiles that is.
//!
//! **Tiles start from the box rounded to a whole pixel** of its own
//! (pre-transform) space, as Chrome snaps the border box; only
//! `background-position` and a transform carry a fraction from there.
//!
//! **A repeating axis keeps that sub-pixel position** (#1151), as Chrome's
//! does: the pattern's origin keeps its fraction and is sampled bilinearly,
//! so the pixel on a tile edge blends the two sides and a
//! `background-position` animation moves smoothly. A pattern has no tile
//! edges to seam; the fork's Vello wraps its bilinear taps across them too
//! (#1661, #1755). An axis that does **not** repeat rounds
//! the tile's origin to a device pixel (`DeviceSnap`), as Chrome rounds a
//! fractional `background-position` (Chrome blends a fractional translate
//! there; rinch rounds it too); so does step 3 on every axis, since its tiles
//! are separate antialiased fills that would seam where two met mid-pixel.
//! Step 1's covering tile keeps the fraction on an axis that repeats.
//!
//! **Every layer** of a comma-separated `background-image` list is painted
//! (#1142), from the last listed (the bottom) to the first, over the
//! `background-color`. Each layer takes the entry of every other background
//! list at its index, a shorter list repeating (css-backgrounds-3 §2.2), and
//! is drawn by the steps above on its own, so each repeating layer is its
//! own cached pattern. The first layer is `ComputedStyle::background` and
//! its six geometry fields, the only layer a transition or animation of
//! `background-position` moves; the others are
//! [`ComputedStyle::background_layers`](crate::computed_style::ComputedStyle).

#[cfg(feature = "software-renderer")]
use std::collections::HashMap;
#[cfg(feature = "software-renderer")]
use std::hash::{Hash, Hasher};

use peniko::Blob;
use peniko::Fill;
use peniko::kurbo::{Affine, Rect};

use super::painter::{BlendMode, ImageSampling, PaintShape, Painter, RepeatTile};
use crate::computed_style::{
    BackgroundLayerGeometry, BackgroundOriginValue, BackgroundRepeatValue, BackgroundSizeValue,
    BackgroundValue, BlendModeValue, BorderStyleValue, ComputedStyle, LengthPercentageAutoValue,
    LengthPercentageValue, ObjectFitValue,
};
use crate::node::NodeTree;
use crate::perf::Counter;

/// What draws the text a `background-clip: text` layer is cut by (#2719):
/// the element's text, as a mask, into the painter it is given
/// (`text_clip::draw_subtree_text_mask`).
pub(super) type TextClip<'a> = &'a mut dyn FnMut(&mut dyn Painter);

/// Paint the element's background into `shape` (its border box, rounded or
/// with viewport holes cut out, already built by the caller), whose bounding
/// rect is `rect`: the colour, then every image layer from the bottom of the
/// list to its top (#1142).
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_background(
    painter: &mut dyn Painter,
    tree: &NodeTree,
    cs: &ComputedStyle,
    scale: f64,
    rect: Rect,
    fill: Fill,
    shape: &PaintShape,
    transform: Affine,
    text_clip: Option<TextClip<'_>>,
) {
    let has_image = !matches!(
        cs.background,
        BackgroundValue::None | BackgroundValue::Color(_)
    );
    // `background-clip: text` (#2719): which layers are painted inside the
    // text alone. Layer `i` counts from the top (the first listed); the
    // colour is clipped as the bottom layer is.
    let clips = &cs.background_clip_text;
    let text_clip = text_clip.filter(|_| !clips.is_empty());
    if let Some(text) = text_clip {
        let images = if has_image {
            1 + cs.background_layers.len()
        } else {
            0
        };
        let clipped = |i: usize| clips[i % clips.len()];
        let bottom = images.saturating_sub(1);
        // All of it clipped, as one group (the common case: one
        // `background-clip: text`); else layer by layer.
        let group = PaintShape::Rect(shape.bounding_box());
        if (0..images.max(1)).all(clipped) {
            super::text_clip::clip_to_text(
                painter,
                transform,
                &group,
                |p| paint_background(p, tree, cs, scale, rect, fill, shape, transform, None),
                text,
            );
            return;
        }
        let mut layers = cs.clone();
        layers.background_clip_text = Vec::new();
        // The colour alone, then each layer alone, bottom first.
        let colour_only = {
            let mut c = layers.clone();
            c.background_layers = Vec::new();
            if has_image {
                c.background = match cs.background_underlay {
                    Some(u) => BackgroundValue::Color(u),
                    None => BackgroundValue::None,
                };
            }
            c
        };
        let mut draw = |painter: &mut dyn Painter, style: &ComputedStyle, clip: bool| {
            if clip {
                super::text_clip::clip_to_text(
                    painter,
                    transform,
                    &group,
                    |p| paint_background(p, tree, style, scale, rect, fill, shape, transform, None),
                    text,
                );
            } else {
                paint_background(
                    painter, tree, style, scale, rect, fill, shape, transform, None,
                );
            }
        };
        if !matches!(colour_only.background, BackgroundValue::None) {
            draw(painter, &colour_only, clipped(bottom));
        }
        for i in (0..images).rev() {
            let mut one = layers.clone();
            one.background_underlay = None;
            one.background_layers = Vec::new();
            if i > 0 {
                let l = &cs.background_layers[i - 1];
                one.background = l.image.clone();
                one.background_size = l.geometry.size;
                one.background_position_x = l.geometry.position_x;
                one.background_position_y = l.geometry.position_y;
                one.background_repeat_x = l.geometry.repeat_x;
                one.background_repeat_y = l.geometry.repeat_y;
                one.background_origin = l.geometry.origin;
                one.background_blend_mode = l.blend;
            }
            draw(painter, &one, clipped(i));
        }
        return;
    }
    // `background-blend-mode` (#2221): any layer that blends makes the
    // background an isolated group, so its layers blend with the layers and
    // the colour under them and never with what is behind the element
    // (compositing-1 §8.1). A background where every entry is `normal` — all
    // of them unless the property is written — opens nothing.
    let blends = (has_image && cs.background_blend_mode != BlendModeValue::Normal)
        || cs
            .background_layers
            .iter()
            .any(|l| l.blend != BlendModeValue::Normal);
    let group = PaintShape::Rect(shape.bounding_box());
    if blends {
        painter.push_isolated_layer(1.0, transform, &group);
    }
    let colour = match &cs.background {
        BackgroundValue::None => None,
        BackgroundValue::Color(c) => Some(*c),
        _ => cs.background_underlay,
    };
    if let Some(c) = colour {
        // A transparent colour under image layers writes no pixel (card K24;
        // without layers, paint does not get here for one).
        if c.components[3] > 0.0 || cs.background_layers.is_empty() {
            painter.fill_color(fill, transform, c, shape);
        }
    }
    // One image layer, inside a layer of its blend mode when it has one.
    let layer = |painter: &mut dyn Painter,
                 image: &BackgroundValue,
                 geometry: BackgroundLayerGeometry,
                 blend: BlendModeValue| {
        let mix = blend.mix();
        if let Some(mode) = mix {
            painter.push_layer(BlendMode::Mix(mode), 1.0, transform, &group);
        }
        paint_layer(
            painter, tree, cs, image, geometry, scale, rect, fill, shape, transform, true,
        );
        if mix.is_some() {
            painter.pop_layer();
        }
    };
    for l in cs.background_layers.iter().rev() {
        layer(painter, &l.image, l.geometry, l.blend);
    }
    if has_image {
        layer(
            painter,
            &cs.background,
            cs.first_background_geometry(),
            cs.background_blend_mode,
        );
    }
    if blends {
        painter.pop_layer();
    }
}

/// Whether a mask layer is a gradient at the initial `mask-size` (`auto`),
/// `mask-position` (`0% 0%`) and `mask-origin` (`border-box`): a gradient
/// has no size of its own, so its one tile is the border box and covers it
/// whatever `mask-repeat` says (#2099). Such a layer is filled straight over
/// the border box, as every gradient mask was before mask geometry was read.
pub(super) fn covers_border_box(
    image: &BackgroundValue,
    geometry: BackgroundLayerGeometry,
) -> bool {
    matches!(
        image,
        BackgroundValue::LinearGradient { .. }
            | BackgroundValue::RadialGradient { .. }
            | BackgroundValue::ConicGradient { .. }
    ) && matches!(
        geometry.size,
        BackgroundSizeValue::Explicit {
            width: LengthPercentageAutoValue::Auto,
            height: LengthPercentageAutoValue::Auto,
        }
    ) && matches!(geometry.position_x, LengthPercentageValue::Zero)
        && matches!(geometry.position_y, LengthPercentageValue::Zero)
        && matches!(geometry.origin, BackgroundOriginValue::BorderBox)
}

/// Paint one `mask-image` layer (#2099) into the mask's `destination-in`
/// layer: laid out on the border box `rect` by its `mask-*` entries exactly
/// as a background layer is by its `background-*` ones (the positioning area
/// is its `mask-origin` box, the painting area the border box), and drawn
/// with the element's `image-rendering`, as Chrome draws a mask image.
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_mask_layer(
    painter: &mut dyn Painter,
    tree: &NodeTree,
    cs: &ComputedStyle,
    layer: &crate::computed_style::BackgroundLayer,
    scale: f64,
    rect: Rect,
    shape: &PaintShape,
    transform: Affine,
) {
    paint_layer(
        painter,
        tree,
        cs,
        &layer.image,
        layer.geometry,
        scale,
        rect,
        Fill::NonZero,
        shape,
        transform,
        // A mask is not a painted picture (#2769).
        false,
    );
}

/// Paint one image layer (a gradient or a `url()`), sized, positioned and
/// tiled by `geometry`. `counts`: a `url()` layer drawn where it can show
/// counts one `image_draws` (#2769) — once for the layer, however many tiles
/// or draw calls it takes; false for a mask layer.
#[allow(clippy::too_many_arguments)]
fn paint_layer(
    painter: &mut dyn Painter,
    tree: &NodeTree,
    cs: &ComputedStyle,
    image: &BackgroundValue,
    geometry: BackgroundLayerGeometry,
    scale: f64,
    rect: Rect,
    fill: Fill,
    shape: &PaintShape,
    transform: Affine,
    counts: bool,
) {
    // One `image_draws` for the layer when it drew where it can show: the
    // tiles' area, not the element's, so a partial repaint whose damage is
    // inside the box but off a `no-repeat` tile counts nothing.
    let count = |drew: bool, area: Rect| {
        if counts && drew && super::can_show(transform, area) {
            tree.perf.bump(Counter::ImageDraws);
        }
    };
    let intrinsic = match image {
        BackgroundValue::Image { url } => match tree.image_cache.get(url) {
            Some(decoded) => Some(match decoded.vector() {
                Some(vector) => {
                    let area = positioning_area(cs, geometry.origin, scale, rect);
                    vector_size(vector.natural(), scale, area.width(), area.height())
                }
                None => (decoded.width as f64 * scale, decoded.height as f64 * scale),
            }),
            // Not loaded yet: nothing to draw.
            None => return,
        },
        BackgroundValue::None | BackgroundValue::Color(_) => return,
        _ => None,
    };
    let Some(mut layer) = layer_geometry(cs, geometry, scale, rect, intrinsic) else {
        return;
    };
    // The box itself is placed on a whole pixel of its own (pre-transform,
    // scaled) space before its tiles are laid out from it, as Chrome snaps
    // the border box: a box at `left: 10.5px` draws crisp tiles from pixel 11.
    // Only `background-position` (and a transform) keeps its fraction.
    layer.origin.0 += rect.x0.round() - rect.x0;
    layer.origin.1 += rect.y0.round() - rect.y0;
    let snap = DeviceSnap::of(transform);
    // `image-rendering` (#2098): a `url()` tile drawn nearest-neighbour, and
    // a pattern never sampled bilinearly.
    let sampling = ImageSampling::of(cs.image_rendering);

    // 1. One tile covering the whole painting area needs no clip:
    // the shape is the clip. A gradient is filled *into the shape*,
    // so a tile that covers it is enough; an image is drawn into its
    // tile rect, so only a tile that *is* the shape (a plain rect).
    if let Some(tile) = layer.covering_tile(rect, snap) {
        let direct = match image {
            BackgroundValue::Image { .. } => {
                matches!(shape, PaintShape::Rect(_)) && same_rect(tile, rect)
            }
            _ => true,
        };
        if direct {
            let drew = draw_tile(
                painter, tree, image, scale, fill, transform, tile, shape, sampling,
            );
            count(drew, rect);
        } else {
            // One image tile covering the box (`cover`): one clipped
            // draw, no raster (the pattern path resamples it into a
            // device-size copy first).
            painter.push_clip(fill, transform, shape);
            let drew = draw_tile(
                painter, tree, image, scale, fill, transform, tile, shape, sampling,
            );
            painter.pop_layer();
            count(drew, rect);
        }
        return;
    }

    // 2. A repeating layer is one pattern (#468's review, F2/N1).
    if (layer.repeats_x || layer.repeats_y)
        && let Some(area) = fill_as_pattern(
            painter, tree, image, scale, fill, transform, &layer, rect, shape, snap, sampling,
        )
    {
        count(matches!(image, BackgroundValue::Image { .. }), area);
        return;
    }

    // 3. Tile by tile, over the tiles that can be seen.
    let visible = visible_in_shape_space(rect, transform);
    let tiles = layer.tiles(visible, snap);
    if tiles.is_empty() {
        return;
    }
    painter.push_clip(fill, transform, shape);
    let mut shown = false;
    for tile in &tiles {
        let part = tile.intersect(rect);
        let target = PaintShape::Rect(part);
        let drew = draw_tile(
            painter, tree, image, scale, fill, transform, *tile, &target, sampling,
        );
        shown |= drew && super::can_show(transform, part);
    }
    painter.pop_layer();
    count(shown, rect);
}

/// The part of `rect` (shape space) that can be seen: the window, the open
/// clips and a partial repaint's damage ([`super::visible_paint_rect`], device
/// space), mapped back through `transform`. `rect` itself when none is known
/// or the transform cannot be inverted.
fn visible_in_shape_space(rect: Rect, transform: Affine) -> Rect {
    let Some(device) = super::visible_paint_rect() else {
        return rect;
    };
    if transform.determinant().abs() < 1e-12 {
        return rect;
    }
    let back = transform.inverse().transform_rect_bbox(device);
    let v = rect.intersect(back);
    if v.width() > 0.0 && v.height() > 0.0 {
        v
    } else {
        Rect::ZERO
    }
}

/// How a shape-space coordinate is snapped to a device pixel edge (#468's
/// review, F1/N2). Under a plain translation `(tx, ty)` a shape-space `x` is
/// device `x + tx`, so it snaps as `round(x + tx) - tx` — snapping `x` alone
/// left a fractional translate's edges mid-pixel, the 75% seam again. Under
/// any other transform there is no pixel grid in shape space to snap to.
#[derive(Clone, Copy)]
pub(super) enum DeviceSnap {
    Translate(f64, f64),
    None,
}

impl DeviceSnap {
    fn of(transform: Affine) -> Self {
        let m = transform.as_coeffs();
        if (m[0] - 1.0).abs() < 1e-9
            && m[1].abs() < 1e-9
            && m[2].abs() < 1e-9
            && (m[3] - 1.0).abs() < 1e-9
        {
            Self::Translate(m[4], m[5])
        } else {
            Self::None
        }
    }
    fn x(self, v: f64) -> f64 {
        match self {
            Self::Translate(tx, _) => (v + tx).round() - tx,
            Self::None => v,
        }
    }
    fn y(self, v: f64) -> f64 {
        match self {
            Self::Translate(_, ty) => (v + ty).round() - ty,
            Self::None => v,
        }
    }
    /// `v` snapped when its axis does not repeat, kept where it is when it
    /// does (#1151): Chrome rounds a `no-repeat` tile's origin to a device
    /// pixel and keeps a repeating one's fractional phase, blending the edge
    /// pixel.
    fn x_unless(self, v: f64, repeats: bool) -> f64 {
        if repeats { v } else { self.x(v) }
    }
    fn y_unless(self, v: f64, repeats: bool) -> f64 {
        if repeats { v } else { self.y(v) }
    }
    /// Whether shape-space `(x, y)` is on a device pixel corner.
    fn on_grid(self, x: f64, y: f64) -> bool {
        match self {
            Self::Translate(..) => (self.x(x) - x).abs() < 1e-6 && (self.y(y) - y).abs() < 1e-6,
            Self::None => false,
        }
    }
}

/// The size an SVG file (#2111) takes as a layer's image: CSS's default
/// sizing algorithm (css-images-3 §5.3) against the positioning area `aw` x
/// `ah`. Its natural width and height (scaled) where it has them, a missing
/// one through its ratio, else the area's; with only a ratio, the largest
/// box of it inside the area (`contain`); with nothing, the area.
fn vector_size(n: crate::svg_image::NaturalSize, scale: f64, aw: f64, ah: f64) -> (f64, f64) {
    let px = |v: Option<f32>| v.map(|v| f64::from(v) * scale);
    let r = n.ratio.map(f64::from);
    match (px(n.width), px(n.height), r) {
        (Some(w), Some(h), _) => (w, h),
        (Some(w), None, Some(r)) => (w, w / r),
        (Some(w), None, None) => (w, ah),
        (None, Some(h), Some(r)) => (h * r, h),
        (None, Some(h), None) => (aw, h),
        (None, None, Some(r)) => {
            if aw / ah > r {
                (ah * r, ah)
            } else {
                (aw, aw / r)
            }
        }
        (None, None, None) => (aw, ah),
    }
}

/// Draw one tile of the layer: a gradient filled into `target` with the
/// gradient's geometry laid on `tile`, or the image drawn into `tile`.
/// `true` when an image was drawn (a gradient answers `false`: it is not an
/// image to `image_draws`, #2769).
#[allow(clippy::too_many_arguments)]
fn draw_tile(
    painter: &mut dyn Painter,
    tree: &NodeTree,
    image: &BackgroundValue,
    scale: f64,
    fill: Fill,
    transform: Affine,
    tile: Rect,
    target: &PaintShape,
    sampling: ImageSampling,
) -> bool {
    match image {
        BackgroundValue::LinearGradient { .. }
        | BackgroundValue::RadialGradient { .. }
        | BackgroundValue::ConicGradient { .. } => {
            super::gradient::fill(painter, image, scale, fill, transform, tile, target);
            false
        }
        BackgroundValue::Image { url } => tree.image_cache.get(url).is_some_and(|decoded| {
            super::image::paint_image(
                painter,
                decoded,
                tile,
                scale,
                ObjectFitValue::Fill,
                transform,
                sampling,
            )
        }),
        BackgroundValue::None | BackgroundValue::Color(_) => false,
    }
}

/// The largest tile, in device pixels, the pattern path rasterises. A larger
/// one (a 2000px image tiled at its natural size on a 3x display) is drawn
/// tile by tile instead: there are few of them.
#[cfg(feature = "software-renderer")]
const MAX_PATTERN_TILE_PX: f64 = 4.0 * 1024.0 * 1024.0;

#[cfg(feature = "software-renderer")]
/// Rasterised tiles, keyed by what decides their pixels: the image (the
/// gradient's angle and stops, or the url and the decoded image's identity)
/// and the raster size. One per document (`PaintDamage::background_tiles`), so it
/// goes with the document (#1157).
///
/// Bounded by [`TILE_CACHE_BUDGET`] bytes. A new tile that would pass it evicts
/// the least recently used entries, but never one the frame being painted has
/// used: if it still does not fit, it is kept for the rest of the frame only,
/// in `overflow` (cleared by the next `begin_frame`, bounded by the same
/// budget), so every other box of the frame that paints it hits (#1156,
/// review of #1758). The cache
/// was cleared whole there, so a working set just over the budget rasterised
/// every tile on every frame. Each painted frame ([`TileCache::begin_frame`],
/// from `paint_document`) also forgets the tiles no frame has used for
/// [`TILE_CACHE_IDLE_FRAMES`] frames (#1157), so the memory of a page that no
/// longer shows them is given back.
#[derive(Default)]
pub(crate) struct TileCache {
    entries: HashMap<(u64, u32, u32), TileEntry>,
    bytes: usize,
    /// Tiles that did not fit, kept for the frame that drew them.
    overflow: HashMap<(u64, u32, u32), Blob<u8>>,
    overflow_bytes: usize,
    /// The painted-frame clock: moved by every `begin_frame`.
    frame: u64,
}

#[cfg(feature = "software-renderer")]
struct TileEntry {
    pixels: Blob<u8>,
    /// The `frame` that last used it.
    last_used: u64,
}

#[cfg(feature = "software-renderer")]
const TILE_CACHE_BUDGET: usize = 32 * 1024 * 1024;

#[cfg(feature = "software-renderer")]
/// How many painted frames a tile may go unused before it is forgotten. A
/// partial repaint that does not reach the box counts as a frame that did not
/// use it, so this is generous: a caret blinking twice a second over a page
/// with a tiled background evicts its tile after 30 s, and the next paint of
/// the box rasterises it once again.
pub(crate) const TILE_CACHE_IDLE_FRAMES: u64 = 60;

#[cfg(feature = "software-renderer")]
impl TileCache {
    /// Start a painted frame: move the clock and forget every tile not used
    /// in the last [`TILE_CACHE_IDLE_FRAMES`] frames.
    pub(crate) fn begin_frame(&mut self) {
        self.frame += 1;
        self.overflow.clear();
        self.overflow_bytes = 0;
        let frame = self.frame;
        let mut freed = 0;
        self.entries.retain(|_, e| {
            let keep = frame - e.last_used <= TILE_CACHE_IDLE_FRAMES;
            if !keep {
                freed += e.pixels.len();
            }
            keep
        });
        self.bytes -= freed;
    }

    /// The bytes of tile pixels held, the frame's overflow included.
    pub(crate) fn bytes(&self) -> usize {
        self.bytes + self.overflow_bytes
    }

    fn get(&mut self, key: &(u64, u32, u32)) -> Option<Blob<u8>> {
        let frame = self.frame;
        if let Some(e) = self.entries.get_mut(key) {
            e.last_used = frame;
            return Some(e.pixels.clone());
        }
        self.overflow.get(key).cloned()
    }

    /// Keep `pixels` under `key` if it fits the budget once the least recently
    /// used tiles not used this frame are evicted; otherwise evict nothing and
    /// keep it in the frame's overflow.
    fn insert(&mut self, key: (u64, u32, u32), pixels: Blob<u8>) {
        let n = pixels.len();
        if self.bytes + n > TILE_CACHE_BUDGET {
            let frame = self.frame;
            let mut idle: Vec<(u64, (u64, u32, u32), usize)> = self
                .entries
                .iter()
                .filter(|(_, e)| e.last_used < frame)
                .map(|(k, e)| (e.last_used, *k, e.pixels.len()))
                .collect();
            let reclaimable: usize = idle.iter().map(|e| e.2).sum();
            if self.bytes - reclaimable + n > TILE_CACHE_BUDGET {
                // Bounded too: past the budget, the frame's earlier overflow
                // tiles make room (n alone never passes it: a tile is at most
                // `MAX_PATTERN_TILE_PX` * 4 bytes).
                if self.overflow_bytes + n > TILE_CACHE_BUDGET {
                    self.overflow.clear();
                    self.overflow_bytes = 0;
                }
                self.overflow_bytes += n;
                if let Some(old) = self.overflow.insert(key, pixels) {
                    self.overflow_bytes -= old.len();
                }
                return;
            }
            idle.sort_unstable_by_key(|e| e.0);
            for (_, k, len) in idle {
                if self.bytes + n <= TILE_CACHE_BUDGET {
                    break;
                }
                self.entries.remove(&k);
                self.bytes -= len;
            }
        }
        self.bytes += n;
        let last_used = self.frame;
        if let Some(old) = self.entries.insert(key, TileEntry { pixels, last_used }) {
            self.bytes -= old.pixels.len();
        }
    }
}

#[cfg(feature = "software-renderer")]
/// What decides a rasterised tile's pixels, besides its size.
fn image_key(tree: &NodeTree, image: &BackgroundValue) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    let lp_hash = |h: &mut std::collections::hash_map::DefaultHasher, v: LengthPercentageValue| {
        let (tag, a, b) = match v {
            LengthPercentageValue::Zero => (0u8, 0.0, 0.0),
            LengthPercentageValue::Length(px) => (1, px, 0.0),
            LengthPercentageValue::Percent(p) => (2, p, 0.0),
            LengthPercentageValue::Calc { px, pct } => (3, px, pct),
        };
        tag.hash(h);
        a.to_bits().hash(h);
        b.to_bits().hash(h);
    };
    let stops_hash = |h: &mut std::collections::hash_map::DefaultHasher,
                      stops: &[crate::computed_style::GradientStop]| {
        for s in stops {
            match s.position {
                Some(p) => lp_hash(h, p),
                None => 9u8.hash(h),
            }
            match s.color {
                Some(c) => {
                    for v in c.components {
                        v.to_bits().hash(h);
                    }
                }
                None => 0u8.hash(h),
            }
        }
    };
    match image {
        BackgroundValue::LinearGradient {
            angle_degrees,
            stops,
            repeating,
        } => {
            1u8.hash(&mut h);
            angle_degrees.to_bits().hash(&mut h);
            repeating.hash(&mut h);
            stops_hash(&mut h, stops);
        }
        BackgroundValue::RadialGradient {
            stops,
            shape,
            position_x,
            position_y,
            repeating,
        } => {
            2u8.hash(&mut h);
            repeating.hash(&mut h);
            lp_hash(&mut h, *position_x);
            lp_hash(&mut h, *position_y);
            match *shape {
                crate::computed_style::RadialShape::Circle(r) => {
                    0u8.hash(&mut h);
                    r.to_bits().hash(&mut h);
                }
                crate::computed_style::RadialShape::Ellipse(rx, ry) => {
                    1u8.hash(&mut h);
                    lp_hash(&mut h, rx);
                    lp_hash(&mut h, ry);
                }
                crate::computed_style::RadialShape::Extent { circle, extent } => {
                    2u8.hash(&mut h);
                    circle.hash(&mut h);
                    extent.hash(&mut h);
                }
            }
            stops_hash(&mut h, stops);
        }
        BackgroundValue::ConicGradient {
            from_degrees,
            stops,
            position_x,
            position_y,
            repeating,
        } => {
            4u8.hash(&mut h);
            from_degrees.to_bits().hash(&mut h);
            repeating.hash(&mut h);
            lp_hash(&mut h, *position_x);
            lp_hash(&mut h, *position_y);
            stops_hash(&mut h, stops);
        }
        BackgroundValue::Image { url } => {
            3u8.hash(&mut h);
            url.hash(&mut h);
            if let Some(d) = tree.image_cache.get(url) {
                d.id().hash(&mut h);
            }
        }
        BackgroundValue::None | BackgroundValue::Color(_) => 0u8.hash(&mut h),
    }
    h.finish()
}

/// Paint the layer as one repeating pattern (steps 2 of the module doc):
/// the shape-space area the pattern was filled over (the box, or the strip
/// an axis that does not repeat clips it to, #2769). `None` when it declined
/// — a tile too large to rasterise, or a gradient in a build without the
/// software painter — and nothing was drawn.
#[allow(clippy::too_many_arguments)]
fn fill_as_pattern(
    painter: &mut dyn Painter,
    tree: &NodeTree,
    image: &BackgroundValue,
    scale: f64,
    fill: Fill,
    transform: Affine,
    layer: &LayerGeometry,
    rect: Rect,
    shape: &PaintShape,
    snap: DeviceSnap,
    sampling: ImageSampling,
) -> Option<Rect> {
    let m = transform.as_coeffs();
    let (tw, th) = layer.size;
    // The device size of one tile.
    let dw = tw * m[0].hypot(m[1]);
    let dh = th * m[2].hypot(m[3]);
    if !(dw > 0.0 && dh > 0.0) {
        return None;
    }
    // An axis that does not repeat gets one clamped texel on each side of
    // the tile (#1753): the pattern wraps, so without it the bilinear sample
    // at the strip's edge would blend the tile's far edge in, where Chrome
    // clamps to the image.
    let pad = (!layer.repeats_x, !layer.repeats_y);
    // Tile (0, 0) at the positioned tile's origin, its pixels scaled to the
    // tile's shape-space size. The origin keeps its fraction on an axis that
    // repeats (#1151): the pattern has no tile edges to seam, and bilinear
    // sampling blends the edge pixel as Chrome does. On an axis that does not
    // repeat it is rounded to a device pixel, as Chrome rounds it.
    let origin = (
        snap.x_unless(layer.origin.0, layer.repeats_x),
        snap.y_unless(layer.origin.1, layer.repeats_y),
    );
    // A tile of whole device pixels whose grid is the device's: every device
    // pixel samples the image at one of the tile's own `dw x dh` points, so
    // the pattern repeats a raster of them exactly and is filled from it
    // nearest (#2528 review: sampling the image bilinearly at every pixel of
    // the fill cost 5x on a HiDPI software window).
    let whole = |v: f64| (v - v.round()).abs() < 1e-6;
    let on_grid = whole(dw) && whole(dh) && snap.on_grid(origin.0, origin.1);
    let source = pattern_source(
        tree,
        image,
        scale,
        (tw, th),
        (dw, dh),
        sampling,
        pad,
        on_grid,
    )?;
    // The tile's own texels, without the clamped border.
    let (px, py) = (u32::from(pad.0), u32::from(pad.1));
    let (w, h) = (source.width - 2 * px, source.height - 2 * py);
    let exact = (dw - w as f64).abs() < 1e-6 && (dh - h as f64).abs() < 1e-6;
    let tile = RepeatTile {
        pixels: &source.pixels,
        width: source.width,
        height: source.height,
        transform: Affine::translate(origin)
            * Affine::scale_non_uniform(tw / w as f64, th / h as f64)
            * Affine::translate((-f64::from(px), -f64::from(py))),
        // `image-rendering: pixelated`/`crisp-edges` (#2098) samples
        // nearest wherever the tile lands, as Chrome does.
        smooth: !(exact && snap.on_grid(origin.0, origin.1)) && sampling == ImageSampling::Auto,
        premultiplied: source.premultiplied,
    };
    // An axis that does not repeat: the pattern is clipped to the strip
    // the one tile occupies on it.
    let strip = if layer.repeats_x && layer.repeats_y {
        None
    } else {
        let (x0, x1) = if layer.repeats_x {
            (rect.x0, rect.x1)
        } else {
            (origin.0, snap.x(layer.origin.0 + tw))
        };
        let (y0, y1) = if layer.repeats_y {
            (rect.y0, rect.y1)
        } else {
            (origin.1, snap.y(layer.origin.1 + th))
        };
        Some(Rect::new(x0, y0, x1, y1))
    };
    if let Some(strip) = strip {
        painter.push_clip(Fill::NonZero, transform, &PaintShape::Rect(strip));
    }
    painter.fill_repeating(fill, transform, &tile, shape);
    if strip.is_some() {
        painter.pop_layer();
    }
    Some(strip.map_or(rect, |s| s.intersect(rect)))
}

/// The pixels of one pattern tile and their grid size, a clamped border
/// included.
struct PatternSource {
    pixels: Blob<u8>,
    width: u32,
    height: u32,
    premultiplied: bool,
}

/// RGBA8 `pixels` (`w` x `h`) with one texel added on each side of every
/// axis `pad` names, a copy of the edge texel beside it (#1753): the clamp
/// an axis that does not repeat samples with, inside a pattern that wraps.
fn pad_edges(pixels: &[u8], w: u32, h: u32, pad: (bool, bool)) -> Vec<u8> {
    let (px, py) = (u32::from(pad.0), u32::from(pad.1));
    let (pw, ph) = (w + 2 * px, h + 2 * py);
    let mut out = Vec::with_capacity(pw as usize * ph as usize * 4);
    for y in 0..ph {
        let sy = y.saturating_sub(py).min(h - 1) as usize;
        let row = &pixels[sy * w as usize * 4..(sy + 1) * w as usize * 4];
        if px == 1 {
            out.extend_from_slice(&row[..4]);
        }
        out.extend_from_slice(row);
        if px == 1 {
            out.extend_from_slice(&row[row.len() - 4..]);
        }
    }
    out
}

/// What a raster `url()` tile's pattern samples (#1753): the image itself,
/// or, drawn below half its size, its mipmap level (#2456, #2534,
/// [`crate::image_minify`]), so the pattern takes one bilinear sample of it
/// per device pixel, as Chrome does. `(dw, dh)` is the tile's device size.
/// `None` for a vector image, which is rasterised at the tile's size, and
/// for an empty one.
fn image_tile_texels<'t>(
    tree: &'t NodeTree,
    image: &BackgroundValue,
    (dw, dh): (f64, f64),
    sampling: ImageSampling,
) -> Option<ImageTexels<'t>> {
    let BackgroundValue::Image { url } = image else {
        return None;
    };
    let decoded = tree.image_cache.get(url)?;
    if decoded.vector().is_some() || decoded.width == 0 || decoded.height == 0 {
        return None;
    }
    let to_device = Affine::scale_non_uniform(
        dw / f64::from(decoded.width),
        dh / f64::from(decoded.height),
    );
    let small = match sampling {
        ImageSampling::Auto => crate::image_minify::minified(decoded, to_device),
        _ => None,
    };
    Some(ImageTexels { decoded, small })
}

/// [`image_tile_texels`]' answer: the decoded image and, when minified, the
/// copy drawn in its place.
struct ImageTexels<'a> {
    decoded: &'a crate::image_cache::DecodedImage,
    small: Option<std::sync::Arc<crate::image_cache::DecodedImage>>,
}

impl ImageTexels<'_> {
    fn image(&self) -> &crate::image_cache::DecodedImage {
        self.small.as_deref().unwrap_or(self.decoded)
    }
}

/// One tile's pixels, cached by what determines them, with a clamped texel
/// on each side of the axes `pad` names. A raster `url()` image is its own
/// pixels ([`image_tile_texels`]), sampled bilinearly by the fill; but a tile
/// `on_grid` (whole device pixels, placed on the device grid) is the raster
/// of those samples at its device size, filled nearest: the same pixels, at
/// a nearest fill's cost. Anything else is rasterised at the device size
/// `(dw, dh)` it covers. `None` for a tile too large to rasterise.
#[cfg(feature = "software-renderer")]
#[allow(clippy::too_many_arguments)]
fn pattern_source(
    tree: &NodeTree,
    image: &BackgroundValue,
    scale: f64,
    (tw, th): (f64, f64),
    (dw, dh): (f64, f64),
    sampling: ImageSampling,
    pad: (bool, bool),
    on_grid: bool,
) -> Option<PatternSource> {
    use super::skia_painter::TinySkiaPainter;
    let (px, py) = (u32::from(pad.0), u32::from(pad.1));
    // A drawn-from-the-full-image fallback because the frame's minify budget
    // was spent (#2456) is used this once, not kept: the repaint the budget
    // asks for makes it again, filtered.
    let refused = crate::image_minify::refusals();
    let texels = image_tile_texels(tree, image, (dw, dh), sampling);
    // A url tile on the device grid is rasterised at its device size from
    // the image's bilinear pattern (`on_grid`, see `fill_as_pattern`).
    let sampled = texels.as_ref().filter(|_| !on_grid);
    let (w, h) = match sampled {
        Some(t) => (t.image().width, t.image().height),
        None => {
            let w = (dw - 1e-6).ceil().max(1.0);
            let h = (dh - 1e-6).ceil().max(1.0);
            if w * h > MAX_PATTERN_TILE_PX {
                return None;
            }
            (w as u32, h as u32)
        }
    };
    if f64::from(w + 2 * px) * f64::from(h + 2 * py) > MAX_PATTERN_TILE_PX {
        return None;
    }
    let key = {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        match (&texels, sampled) {
            // The image (or its copy) decides the pixels, whatever size
            // the tile is drawn at.
            (_, Some(t)) => {
                4u8.hash(&mut hasher);
                t.image().id().hash(&mut hasher);
            }
            // Its raster at the device size `(w, h)` (in the key).
            (Some(t), None) => {
                6u8.hash(&mut hasher);
                t.image().id().hash(&mut hasher);
                (sampling == ImageSampling::Auto).hash(&mut hasher);
            }
            (None, None) => {
                image_key(tree, image).hash(&mut hasher);
                // The tile's own size is part of what decides its pixels: a
                // gradient's length stops are absolute in it, so a 40px tile
                // and a 20px one under `scale(2)` rasterise at one size and
                // differ (#1798 review).
                tw.to_bits().hash(&mut hasher);
                th.to_bits().hash(&mut hasher);
                // The raster is drawn with the layer's sampling (#2098).
                // tiny-skia draws an image nearest under either today, so
                // the pixels agree, but the key keeps them apart should
                // `Auto` ever filter; an `auto` layer's key is what it was
                // before.
                if sampling == ImageSampling::Nearest {
                    1u8.hash(&mut hasher);
                }
            }
        }
        if pad != (false, false) {
            (5u8, pad).hash(&mut hasher);
        }
        (hasher.finish(), w + 2 * px, h + 2 * py)
    };
    let cached = tree.damage.background_tiles.borrow_mut().get(&key);
    let pixels = match cached {
        Some(blob) => {
            tree.perf.bump(Counter::BackgroundTileCacheHits);
            blob
        }
        None => {
            tree.perf.bump(Counter::BackgroundTileRasters);
            let raster;
            let premultiplied: &[u8] = match (&texels, sampled) {
                (_, Some(t)) => t.image().premultiplied(),
                // One period of the image's repeating pattern, exactly what
                // the fill would sample at these device pixels. An axis that
                // does not repeat clamps inside the raster as in the fill.
                (Some(t), None) => {
                    let img = t.image();
                    let (ix, iy) = (u32::from(pad.0), u32::from(pad.1));
                    let texels = if pad == (false, false) {
                        img.premultiplied().to_vec()
                    } else {
                        pad_edges(img.premultiplied(), img.width, img.height, pad)
                    };
                    let texels = Blob::from(texels);
                    let mut painter = TinySkiaPainter::new(w, h);
                    painter.fill_repeating(
                        Fill::NonZero,
                        Affine::IDENTITY,
                        &RepeatTile {
                            pixels: &texels,
                            width: img.width + 2 * ix,
                            height: img.height + 2 * iy,
                            transform: Affine::scale_non_uniform(
                                f64::from(w) / f64::from(img.width),
                                f64::from(h) / f64::from(img.height),
                            ) * Affine::translate((-f64::from(ix), -f64::from(iy))),
                            smooth: sampling == ImageSampling::Auto,
                            premultiplied: true,
                        },
                        &PaintShape::Rect(Rect::new(0.0, 0.0, f64::from(w), f64::from(h))),
                    );
                    raster = painter;
                    raster.pixels()
                }
                (None, None) => {
                    let mut painter = TinySkiaPainter::new(w, h);
                    let unit = Rect::new(0.0, 0.0, tw, th);
                    draw_tile(
                        &mut painter,
                        tree,
                        image,
                        scale,
                        Fill::NonZero,
                        Affine::scale_non_uniform(f64::from(w) / tw, f64::from(h) / th),
                        unit,
                        &PaintShape::Rect(unit),
                        sampling,
                    );
                    raster = painter;
                    raster.pixels()
                }
            };
            let blob = Blob::from(if pad == (false, false) {
                premultiplied.to_vec()
            } else {
                pad_edges(premultiplied, w, h, pad)
            });
            if crate::image_minify::refusals() == refused {
                tree.damage
                    .background_tiles
                    .borrow_mut()
                    .insert(key, blob.clone());
            }
            blob
        }
    };
    Some(PatternSource {
        pixels,
        width: w + 2 * px,
        height: h + 2 * py,
        premultiplied: true,
    })
}

/// Without the software painter there is nothing to rasterise a gradient
/// tile with, so a gradient goes tile by tile; a `url()` image needs no
/// raster: its decoded pixels (or their minified copy) are the tile, scaled
/// to the tile's size by the pattern's transform and sampled by the painter
/// (#1158, #1753). Straight alpha, as `draw_image` hands Vello an image: the
/// image's own shared blob when nothing is padded, or a padded copy per
/// paint.
#[cfg(not(feature = "software-renderer"))]
#[allow(clippy::too_many_arguments)]
fn pattern_source(
    tree: &NodeTree,
    image: &BackgroundValue,
    _scale: f64,
    _tile: (f64, f64),
    device: (f64, f64),
    sampling: ImageSampling,
    pad: (bool, bool),
    _on_grid: bool,
) -> Option<PatternSource> {
    let BackgroundValue::Image { url } = image else {
        return None;
    };
    let decoded = tree.image_cache.get(url)?;
    let (px, py) = (u32::from(pad.0), u32::from(pad.1));
    // An SVG file (#2111) is rasterised at the whole device pixels the tile
    // covers (the pattern's transform scales the raster to the tile), its
    // drawing stretched by under a pixel to fill them.
    if let Some(vector) = decoded.vector() {
        let raster = vector.raster(device.0.ceil(), device.1.ceil())?;
        let image = &raster.image;
        return Some(PatternSource {
            pixels: if pad == (false, false) {
                image.blob()
            } else {
                Blob::from(pad_edges(&image.data, image.width, image.height, pad))
            },
            width: image.width + 2 * px,
            height: image.height + 2 * py,
            premultiplied: false,
        });
    }
    let texels = image_tile_texels(tree, image, device, sampling)?;
    let image = texels.image();
    Some(PatternSource {
        pixels: if pad == (false, false) {
            image.blob()
        } else {
            Blob::from(pad_edges(&image.data, image.width, image.height, pad))
        },
        width: image.width + 2 * px,
        height: image.height + 2 * py,
        premultiplied: false,
    })
}

fn same_rect(a: Rect, b: Rect) -> bool {
    (a.x0 - b.x0).abs() < 1e-6
        && (a.y0 - b.y0).abs() < 1e-6
        && (a.x1 - b.x1).abs() < 1e-6
        && (a.y1 - b.y1).abs() < 1e-6
}

/// Where an image layer's tiles go: the positioned tile's origin and
/// size, in the same (scaled) space as the border box, and which axes repeat.
pub(super) struct LayerGeometry {
    pub origin: (f64, f64),
    pub size: (f64, f64),
    pub repeats_x: bool,
    pub repeats_y: bool,
}

/// `None` when there is nothing to draw (a zero-sized tile). `intrinsic` is
/// the image's size in the border box's space; `None` for a gradient.
pub(super) fn layer_geometry(
    cs: &ComputedStyle,
    g: BackgroundLayerGeometry,
    scale: f64,
    rect: Rect,
    intrinsic: Option<(f64, f64)>,
) -> Option<LayerGeometry> {
    let area = positioning_area(cs, g.origin, scale, rect);
    let (aw, ah) = (area.width(), area.height());
    let (tw, th) = tile_size(g.size, scale, aw, ah, intrinsic);
    if !(tw > 0.0 && th > 0.0 && tw.is_finite() && th.is_finite()) {
        return None;
    }
    Some(LayerGeometry {
        origin: (
            area.x0 + resolve_lp(g.position_x, scale, aw - tw),
            area.y0 + resolve_lp(g.position_y, scale, ah - th),
        ),
        size: (tw, th),
        repeats_x: !matches!(g.repeat_x, BackgroundRepeatValue::NoRepeat),
        repeats_y: !matches!(g.repeat_y, BackgroundRepeatValue::NoRepeat),
    })
}

impl LayerGeometry {
    /// The start of the first tile, along one axis, whose far edge is past
    /// `lo` — the tile covering `lo` when the axis repeats.
    fn first_start(origin: f64, size: f64, lo: f64, repeat: bool) -> f64 {
        if repeat {
            origin - ((origin - lo) / size).ceil() * size
        } else {
            origin
        }
    }

    /// The one tile when it alone covers all of `rect`, snapped on an axis
    /// that does not repeat (one that does keeps its fraction, #1151).
    fn covering_tile(&self, rect: Rect, snap: DeviceSnap) -> Option<Rect> {
        let (tw, th) = self.size;
        let (rx, ry) = (self.repeats_x, self.repeats_y);
        let x = Self::first_start(self.origin.0, tw, rect.x0, rx);
        let y = Self::first_start(self.origin.1, th, rect.y0, ry);
        let tile = Rect::new(
            snap.x_unless(x, rx),
            snap.y_unless(y, ry),
            snap.x_unless(x + tw, rx),
            snap.y_unless(y + th, ry),
        );
        (tile.x0 <= rect.x0 && tile.y0 <= rect.y0 && tile.x1 >= rect.x1 && tile.y1 >= rect.y1)
            .then_some(tile)
    }

    /// Every tile that touches `visible` (shape space), each edge **snapped to
    /// device pixels** (#468's review, F1/N2): two neighbours share one
    /// whole-pixel edge. Filled as two antialiased rects meeting mid-pixel,
    /// each covered that pixel by half and they composited to 75% — a
    /// page-coloured seam at every tile boundary.
    pub(super) fn tiles(&self, visible: Rect, snap: DeviceSnap) -> Vec<Rect> {
        let (tw, th) = self.size;
        if visible.width() <= 0.0 || visible.height() <= 0.0 {
            return Vec::new();
        }
        let starts = |origin: f64, size: f64, lo: f64, hi: f64, repeat: bool| {
            let first = Self::first_start(origin, size, lo, repeat);
            if !repeat {
                return vec![first];
            }
            let count = ((hi - first) / size).ceil().max(0.0) as usize;
            (0..count)
                .map(|i| first + i as f64 * size)
                .collect::<Vec<_>>()
        };
        let xs = starts(self.origin.0, tw, visible.x0, visible.x1, self.repeats_x);
        let ys = starts(self.origin.1, th, visible.y0, visible.y1, self.repeats_y);
        let mut tiles = Vec::with_capacity(xs.len() * ys.len());
        for &y in &ys {
            for &x in &xs {
                let tile = Rect::new(snap.x(x), snap.y(y), snap.x(x + tw), snap.y(y + th));
                if tile.width() > 0.0
                    && tile.height() > 0.0
                    && tile.x1 > visible.x0
                    && tile.x0 < visible.x1
                    && tile.y1 > visible.y0
                    && tile.y0 < visible.y1
                {
                    tiles.push(tile);
                }
            }
        }
        tiles
    }
}

/// The `background-origin` box. Border widths count only where the side has a
/// style (a `none` border is 0 wide); padding percentages resolve to 0, as in
/// the rest of paint (they need the containing block).
fn positioning_area(
    cs: &ComputedStyle,
    origin: BackgroundOriginValue,
    scale: f64,
    rect: Rect,
) -> Rect {
    if matches!(origin, BackgroundOriginValue::BorderBox) {
        return rect;
    }
    let bw = |w: &LengthPercentageValue, s: BorderStyleValue| {
        if matches!(s, BorderStyleValue::None | BorderStyleValue::Hidden) {
            0.0
        } else {
            w.to_px().max(0.0) as f64 * scale
        }
    };
    let mut l = bw(&cs.border_left_width, cs.border_left_style);
    let mut t = bw(&cs.border_top_width, cs.border_top_style);
    let mut r = bw(&cs.border_right_width, cs.border_right_style);
    let mut b = bw(&cs.border_bottom_width, cs.border_bottom_style);
    if matches!(origin, BackgroundOriginValue::ContentBox) {
        l += cs.padding_left.to_px().max(0.0) as f64 * scale;
        t += cs.padding_top.to_px().max(0.0) as f64 * scale;
        r += cs.padding_right.to_px().max(0.0) as f64 * scale;
        b += cs.padding_bottom.to_px().max(0.0) as f64 * scale;
    }
    let x0 = rect.x0 + l;
    let y0 = rect.y0 + t;
    Rect::new(x0, y0, (rect.x1 - r).max(x0), (rect.y1 - b).max(y0))
}

/// css-backgrounds-3 §3.9 for one layer.
fn tile_size(
    size: BackgroundSizeValue,
    scale: f64,
    aw: f64,
    ah: f64,
    intrinsic: Option<(f64, f64)>,
) -> (f64, f64) {
    let ratio = intrinsic.and_then(|(w, h)| (w > 0.0 && h > 0.0).then_some(w / h));
    match size {
        BackgroundSizeValue::Cover | BackgroundSizeValue::Contain => match ratio {
            None => (aw, ah),
            Some(r) => {
                let by_width = (aw, aw / r);
                let by_height = (ah * r, ah);
                let cover = matches!(size, BackgroundSizeValue::Cover);
                // `cover` takes the larger of the two fits, `contain` the smaller.
                if (by_width.1 >= ah) == cover {
                    by_width
                } else {
                    by_height
                }
            }
        },
        BackgroundSizeValue::Explicit { width, height } => {
            let w = resolve_lpa(width, scale, aw);
            let h = resolve_lpa(height, scale, ah);
            match (w, h, intrinsic, ratio) {
                (Some(w), Some(h), _, _) => (w, h),
                (Some(w), None, _, Some(r)) => (w, w / r),
                (None, Some(h), _, Some(r)) => (h * r, h),
                (None, None, Some((iw, ih)), _) => (iw, ih),
                // No ratio to keep (a gradient): the auto axis is the area's.
                (w, h, _, _) => (w.unwrap_or(aw), h.unwrap_or(ah)),
            }
        }
    }
}

fn resolve_lp(v: LengthPercentageValue, scale: f64, basis: f64) -> f64 {
    match v {
        LengthPercentageValue::Zero => 0.0,
        LengthPercentageValue::Length(px) => px as f64 * scale,
        LengthPercentageValue::Percent(p) => p as f64 * basis,
        LengthPercentageValue::Calc { px, pct } => px as f64 * scale + pct as f64 * basis,
    }
}

fn resolve_lpa(v: LengthPercentageAutoValue, scale: f64, basis: f64) -> Option<f64> {
    match v {
        LengthPercentageAutoValue::Auto => None,
        LengthPercentageAutoValue::Length(px) => Some(px as f64 * scale),
        LengthPercentageAutoValue::Percent(p) => Some(p as f64 * basis),
        LengthPercentageAutoValue::Calc { px, pct } => Some(px as f64 * scale + pct as f64 * basis),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #468's review, N2: under a translation with a fractional part the
    /// tile-by-tile path's edges land on whole **device** pixels. Snapping in
    /// shape space left them mid-pixel (a seam). This path is reached by a
    /// build without the software painter and by a tile too large to
    /// rasterise, neither of which a pixel fixture reaches, so the geometry
    /// is pinned here.
    #[test]
    fn tile_edges_snap_in_device_space_under_a_fractional_translate() {
        let layer = LayerGeometry {
            origin: (0.0, 0.0),
            size: (10.0, 20.0),
            repeats_x: true,
            repeats_y: false,
        };
        let snap = DeviceSnap::of(Affine::translate((10.5, 0.25)));
        let tiles = layer.tiles(Rect::new(0.0, 0.0, 100.0, 20.0), snap);
        assert!(tiles.len() >= 10);
        for t in tiles {
            for (v, tx) in [(t.x0, 10.5), (t.x1, 10.5), (t.y0, 0.25), (t.y1, 0.25)] {
                let device = v + tx;
                assert!(
                    (device - device.round()).abs() < 1e-9,
                    "{t:?}: edge at device {device}"
                );
            }
        }
    }
}
