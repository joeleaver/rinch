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
                // The file's size: the pixels held may be a reduced
                // level of it (#3234).
                None => {
                    let (fw, fh) = decoded.file_size();
                    (f64::from(fw) * scale, f64::from(fh) * scale)
                }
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
            let drew = super::image::paint_image(
                painter,
                decoded,
                tile,
                scale,
                ObjectFitValue::Fill,
                transform,
                sampling,
            );
            if let Some(file_to_device) = drew {
                tree.image_cache
                    .note_draw(url, decoded, file_to_device, sampling);
            }
            drew.is_some()
        }),
        BackgroundValue::None | BackgroundValue::Color(_) => false,
    }
}

mod geometry;
mod pattern;
#[cfg(test)]
mod tests;
#[cfg(feature = "software-renderer")]
mod tile_cache;

use geometry::*;
pub(super) use geometry::{LayerGeometry, layer_geometry};
use pattern::*;
#[cfg(feature = "software-renderer")]
pub(crate) use tile_cache::TileCache;
#[cfg(feature = "software-renderer")]
use tile_cache::*;
