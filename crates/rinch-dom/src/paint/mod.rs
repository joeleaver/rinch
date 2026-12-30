//! Abstract scene building for rinch-dom.
//!
//! Walks the node tree and emits drawing commands via the `Painter` trait
//! for backgrounds, borders, and text.

pub(crate) mod backdrop;
pub(crate) mod background;
mod blur;
mod border_dashes;
mod borders;
mod box_position;
mod children;
pub mod clip;
mod clip_tracking;
#[cfg(feature = "glyph-atlas")]
mod colr;
mod contenteditable;
pub mod damage;
mod damage_reach;
mod damage_walk;
mod dirty_region;
mod document;
mod drawn_text;
mod escaping_boxes;
mod evicted_ink;
mod field_value;
pub(crate) mod filter;
mod frame_blob;
#[cfg(feature = "glyph-atlas")]
pub mod glyph_atlas;
mod gradient;
mod held_highlights;
mod ifc_placement;
pub mod image;
mod img_element;
mod img_placeholder;
mod ink_outsets;
mod layer_bounds;
mod spelling_marks;
use children::paint_children_with_stacking;
mod node_paint;
use node_paint::{paint_masked, paint_node_unmasked};
mod paint_cull;
pub mod painter;
mod phases;
use phases::Phase;
pub mod pixel_snap;
mod position_cache;
pub mod radii;
mod range_control;
pub(crate) mod raster_cache;
pub use raster_cache::{BUDGET_BYTES as RASTER_CACHE_BUDGET_BYTES, set_whole_rasters};
mod recomposited;
pub mod scrollbar;
mod select;
mod sequence_entry;
mod sequence_scopes;
pub mod slicing;
mod subtree;
mod surface_frames;
mod svg;
#[cfg(test)]
mod test_support;
mod text;
mod text_clip;
mod text_outline;
pub mod text_rasterization;
mod text_shadow;
pub mod tooltip;
mod transform_compose;
pub mod vello_painter;
mod viewport_frames;
mod zero_box;

#[cfg(feature = "filter-raster")]
pub mod skia_painter;

use borders::*;
pub use clip::{
    border_radii, clip_shape, padding_box_insets, padding_box_insets_for_size, padding_box_radii,
};
use contenteditable::*;
pub(crate) use contenteditable::{changed_image_tints, selected_image_tint};
pub use damage::{DamageRegion, MAX_DAMAGE_RECTS, MAX_SOFTWARE_DAMAGE_RECTS};
pub use document::paint_document;
#[cfg(feature = "software-renderer")]
pub use document::paint_document_damage;
pub(crate) use layer_bounds::measure_subtree_reach;
pub use layer_bounds::{UNBOUNDED, opacity_layer_bounds};
use layer_bounds::{clip_cuts_nothing, opacity_layer_shape, subtree_is_entirely_outside};
pub use subtree::{paint_subtree, paint_subtree_at, paint_subtree_bounds};
pub(crate) use svg::parse_paint_order;
use svg::*;
pub(crate) use svg::{
    UserUnits as SvgUserUnits, content_root as svg_content_root, max_stretch as affine_max_stretch,
    record_content_inks as record_svg_content_inks, user_units as svg_user_units,
};
pub use text::paints_in_own_entry;
use text::*;
pub(crate) use text::{LayeredSpans, atomic_paints_in_own_entry};
pub use text::{inline_box_reach, inline_element_at, inline_element_at_where};
pub use text::{set_reference_text_walk, take_text_glyphs_collected, take_text_line_walks};
pub(crate) use text::{take_held_box_visits, take_span_line_visits};
pub use text_shadow::{
    TAP_GLYPH_BUDGET, TAP_GLYPHS_PER_SHADOW, clear_text_shadow_cache, force_tapped_text_shadows,
    text_shadow_scratch_size,
};

pub(crate) use box_position::content_box_insets_laid_out;
use box_position::*;
pub use box_position::{
    compute_absolute_position, compute_absolute_position_and_transform, content_box_insets,
    content_box_insets_in, painted_border_box, point_from_painted_box, point_in_painted_box,
    rect_from_painted_box,
};
pub use clip_tracking::set_text_line_cull;
use clip_tracking::*;
use damage_reach::*;
pub(crate) use damage_reach::{bar_watch_scrollers, clip_chain_bounds, clip_chain_bounds_counted};
use damage_walk::*;
use dirty_region::*;
pub use dirty_region::{
    FULL_REPAINT_FRACTION, NodeDamage, compute_damage, compute_damage_attributed,
    compute_damage_with_max_rects, compute_dirty_region, previous_painted_rect,
};
use escaping_boxes::*;
pub use escaping_boxes::{
    absolute_escapes_clip, clips_fixed_descendants, contains_fixed_descendants,
    holds_escaping_absolute, holds_escaping_fixed,
};
use held_highlights::*;
use ifc_placement::painted_content_box_offset;
pub(crate) use ifc_placement::{content_origin_moved, ifc_content_box_offset_in};
pub use ifc_placement::{
    drawn_by_its_ifc, ifc_content_box_offset, ifc_root_content_origin, is_float_box,
    run_paints_in_phases,
};
pub use ink_outsets::decoration_band;
use ink_outsets::*;
pub(crate) use ink_outsets::{
    ink_outsets_in, ink_outsets_with_lines, is_displayed, lines_past_box, member_text_shadows,
    text_stroke_reach,
};
use paint_cull::*;
pub use paint_cull::{set_dirty_rects, set_dirty_region};
pub use position_cache::PositionCache;
pub use range_control::range_thumb_hit;
pub(crate) use range_control::{grow_by_thumb, is_native_range, range_outsets};

/// [`range_outsets`], for the hit test's extents (`rinch`): how far a native
/// range's thumb reaches past its border box, `[left, top, right, bottom]`.
pub fn range_thumb_reach(
    tree: &crate::node::NodeTree,
    node: &crate::node::Node,
) -> Option<[f32; 4]> {
    range_outsets(&tree.taffy, node)
}
use recomposited::*;
use sequence_entry::*;
use sequence_scopes::*;
use surface_frames::*;
pub use surface_frames::{
    has_surface_gpu_images, set_host_texture_images, set_paint_order_watch, set_surface_gpu_images,
    set_surface_pixels, set_surface_split_ids,
};
pub use transform_compose::compose_node_transform;
pub(crate) use transform_compose::compose_transform_parts;
use transform_compose::*;
use viewport_frames::*;
pub use viewport_frames::{
    BASE_WITHOUT_GAME_IDS, BaseRefusal, BaseViewport, set_active_viewports, set_base_viewports,
    set_bases_probed, set_bases_without_game, set_viewport_pixels, set_viewport_split_ids,
    take_base_refusals, take_base_refused, take_viewport_warnings, viewport_ready,
};
use zero_box::*;

use peniko::color::{AlphaColor, Srgb};
use peniko::kurbo::{Affine, Point, Rect, RoundedRect, Vec2};
use peniko::{Brush, Fill};
use radii::BorderRadii;

use painter::{BlendMode, PaintShape, Painter};

use crate::computed_style::{
    BackgroundValue, DisplayValue, OverflowValue, PositionValue, VisibilityValue,
};
use crate::node::{Node, NodeKind, NodeTree, RawNodeId};
use crate::stacking::{
    ClipSpan, PaintKind, PaintOrderKey, paints_at_stacking_root, shared_clip_prefix,
    stacking_paint_order,
};

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};

/// Pixel data for a render surface, keyed by surface ID. `Clone` shares the
/// pixels (an `Arc`); it does not copy them.
#[derive(Clone)]
pub struct SurfacePixelData {
    /// RGBA8 pixel data. Shared with the surface's own buffer, so handing a
    /// frame to paint copies nothing — a paint with no new frame used to clone
    /// the whole frame just to have it on hand (#361).
    pub data: std::sync::Arc<Vec<u8>>,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Every pixel's alpha is 255 — the producer's promise, checked where the
    /// frame was submitted (`SurfaceWriter::submit_frame`, on the submitting
    /// thread). An opaque frame is drawn with no premultiply, and onto whole
    /// pixels (any positive scale, unrotated) as a straight row copy (#361).
    /// `false` promises nothing.
    pub opaque: bool,
}

thread_local! {
    /// Viewport names that have active surface frames this paint cycle.
    /// When set, only these viewports get holes punched in backgrounds.
    /// When empty, ALL viewports get holes (GPU compositor default).
    static ACTIVE_VIEWPORTS: RefCell<Option<HashSet<String>>> = const { RefCell::new(None) };

    /// Dirty region for incremental painting. When set, paint_node can
    /// skip subtrees entirely outside this rect (in physical pixels).
    static DIRTY_REGION: RefCell<Option<Vec<Rect>>> = const { RefCell::new(None) };

    /// Surface pixel data for inline painting, keyed by surface ID.
    /// Set before paint_document() and cleared after.
    static SURFACE_PIXELS: RefCell<Option<HashMap<usize, SurfacePixelData>>> = const { RefCell::new(None) };

    /// Surface pixel data for inline painting, keyed by **viewport name** —
    /// the software backend's video frames (issue #358).
    ///
    /// `SURFACE_PIXELS` is keyed by the `usize` surface id a `RenderSurface`
    /// component stamps into `data-render-surface`; a video viewport carries no
    /// such id, only the `data-viewport` name its player was created with, so
    /// the two registries cannot share a key space. Set before
    /// `paint_document()` and cleared after, like `SURFACE_PIXELS`.
    static VIEWPORT_PIXELS: RefCell<Option<HashMap<String, SurfacePixelData>>> = const { RefCell::new(None) };
    /// The viewports whose frames this paint may split out of the scene
    /// (#1865, video on the GPU window), by `data-viewport` name: the id the
    /// split slice is keyed by.
    static VIEWPORT_SPLIT_IDS: RefCell<Option<HashMap<String, usize>>> = const { RefCell::new(None) };
    /// The `RenderSurface`s whose CPU frames this paint may split out of the
    /// scene (#3894), by surface id.
    static SURFACE_SPLIT_IDS: RefCell<Option<HashSet<usize>>> = const { RefCell::new(None) };
    /// The `GameViewport`s this paint may split out of the scene as base
    /// layers (#1866, the GPU window), by `data-viewport` name.
    static BASE_VIEWPORTS: RefCell<Option<HashMap<String, BaseViewport>>> = const { RefCell::new(None) };
    /// The base viewports in [`BASE_VIEWPORTS`] cleared in the scene this
    /// paint instead (their split refused): see [`take_base_refusals`].
    static BASE_REFUSALS: RefCell<Vec<BaseRefusal>> = const { RefCell::new(Vec::new()) };
    /// See [`set_bases_probed`].
    static BASES_PROBED: Cell<bool> = const { Cell::new(false) };
    /// How many [`viewport_frames::SecondPaint`]s paint is inside.
    static SECOND_PAINTS: Cell<u32> = const { Cell::new(0) };
    /// See [`viewport_frames::ViewportInRaster`].
    static CLEARED_VIEWPORT: Cell<bool> = const { Cell::new(false) };
    /// This paint may erase a viewport's box in the scene: see
    /// [`viewport_frames::erases_expected`].
    static ERASES_EXPECTED: Cell<bool> = const { Cell::new(false) };
    /// Every punching viewport is a base layer with no game of its own: the
    /// embed overlay, whose host draws the game (#1866).
    static BASES_WITHOUT_GAME: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };

    /// GPU frames for inline painting, keyed by surface ID (#1768): a texture
    /// registered with the renderer that will render this scene, drawn as an
    /// image in place of the surface's CPU pixels. Set before
    /// `paint_document()` and cleared after, like `SURFACE_PIXELS`.
    static SURFACE_GPU_IMAGES: RefCell<Option<HashMap<usize, peniko::ImageData>>> = const { RefCell::new(None) };

    /// Host-owned GPU textures for a `data-host-texture` element, by the name
    /// the host registered them under (#2082, the embed API): an image
    /// registered with the renderer that will render this scene, drawn in
    /// the element's content box. Set before `paint_document()` and cleared
    /// after, like `SURFACE_GPU_IMAGES`.
    static HOST_TEXTURE_IMAGES: RefCell<Option<HashMap<String, peniko::ImageData>>> = const { RefCell::new(None) };
    /// [`HOST_TEXTURE_IMAGES`] holds an image: only then does paint look for
    /// `data-host-texture` (an attribute lookup per element otherwise).
    static HOST_TEXTURES_ON: Cell<bool> = const { Cell::new(false) };

    /// The render target for this paint cycle. Nothing outside it can be
    /// seen, so nothing outside it is drawn — see [`intersects_dirty_region`]
    /// for the cull and card K43 for what it is worth.
    ///
    /// Set by `paint_document` and **cleared by it**, like `SURFACE_PIXELS`:
    /// `paint_subtree` paints into a pixmap of its own and has no window, so a
    /// value left behind here would cull against the wrong target.
    static VIEWPORT: Cell<Option<Viewport>> = const { Cell::new(None) };

    /// The clips the painter has open right now, as cull rects: one entry per
    /// `push_clip` or `push_layer` the painter has not yet popped, each holding
    /// the running intersection of every clip beneath it and itself, in the
    /// physical pixels paint works in (`None` = nothing clips yet). Written
    /// only by [`ClipTrackingPainter`], which is what makes it the painter's
    /// own clip stack rather than a second account of it (#910).
    static CLIP_CULL: RefCell<Vec<Option<Rect>>> = const { RefCell::new(Vec::new()) };

    /// The layers the painter has open right now, bottom first, exactly as
    /// [`ClipTrackingPainter`] forwarded them — so a `position: fixed` entry can
    /// take every clip it escapes off the painter and put each back after it
    /// (#549). Kept beside [`CLIP_CULL`] and by the same wrapper, for the same
    /// reason: it is the painter's own stack, not a second account of it.
    static OPEN_LAYERS: RefCell<Vec<OpenLayer>> = const { RefCell::new(Vec::new()) };

    /// How many of [`OPEN_LAYERS`] a `position: fixed` box painted now does
    /// **not** escape: the layers open when paint entered the nearest ancestor
    /// that contains such a box (a `transform`, a `filter`, a `mask-image`) —
    /// or `0`, the viewport, when there is none. See [`FixedFloor`].
    static FIXED_FLOOR: Cell<usize> = const { Cell::new(0) };

    /// The box whose `overflow` clip the next `push_clip` is, set by
    /// [`push_box_clip`] for the length of that one push, so that
    /// [`ClipTrackingPainter`] can tag the layer it records on
    /// [`OPEN_LAYERS`] (#2815). `None` for every other clip.
    static CLIP_OWNER: Cell<Option<RawNodeId>> = const { Cell::new(None) };
}

/// Add the inline-ink walks' (span, line) visits made on this thread since
/// the last fold — by this paint, and by the damage computed for it — to
/// `tree`'s `inline_span_line_visits` counter, and the held boxes they read
/// to its `inline_held_box_visits`.
pub(crate) fn fold_span_line_visits(tree: &NodeTree) {
    tree.perf.add(
        crate::perf::Counter::InlineSpanLineVisits,
        text::take_span_line_visits(),
    );
    tree.perf.add(
        crate::perf::Counter::InlineHeldBoxVisits,
        text::take_held_box_visits(),
    );
    tree.perf.add(
        crate::perf::Counter::TextLinesCulled,
        text::take_text_lines_culled(),
    );
}

/// Whether paint skips `node` and its whole subtree as `visibility: hidden`
/// with nothing visible below it (#2137,
/// [`crate::visibility::subtree_shows_nothing`]).
///
/// Every visual paint emits is gated on the visibility of the element it
/// belongs to — a box's background, border, shadows, outline, scrollbars,
/// `filter` overlay, form value, render-surface frame and viewport clear on
/// its own; an IFC's glyphs, decorations and inline boxes on their text node's
/// parent (`TextMask`); an SVG shape on the shape's own — so a subtree with no
/// visible element in it draws nothing. Before this, the walk entered every
/// node of a closed `Drawer` or `Popover` to draw nothing, ran every IFC in it
/// through the text mask, and pushed an empty group layer for each translucent
/// box in it. The stacking collector skips the same subtrees, so nothing in
/// them is hoisted into a sequence to be entered from there either.
///
/// Not while a paint-order watch is on (#1865 S4): it reports each watched
/// node paint starts, so paint and the collector both walk for that paint,
/// and a watched hidden node — in flow or hoisted — is started where it was.
#[inline]
fn skips_hidden_subtree(tree: &NodeTree, node: &Node) -> bool {
    crate::visibility::subtree_shows_nothing(tree, node)
}

/// A `position: sticky` box's painted `y`: kept at least its `top` below
/// the nearest scroll container's scrolled top. Any other box's `y`.
fn sticky_y(tree: &NodeTree, node: &Node, y: f64, offset_y: f64, scale: f64) -> f64 {
    if node.computed_style.position != PositionValue::Sticky {
        return y;
    }
    // Find the nearest scroll ancestor's scroll offset
    let mut scroll_y = 0.0_f64;
    let mut ancestor_id = node.parent;
    while let Some(aid) = ancestor_id {
        if let Some(ancestor) = tree.get(aid) {
            let ov = ancestor.computed_style.overflow_y;
            // A `display: contents` ancestor is no scroll container (#1038).
            if ancestor.computed_style.display != DisplayValue::Contents
                && matches!(
                    ov,
                    OverflowValue::Auto | OverflowValue::Scroll | OverflowValue::Hidden
                )
            {
                scroll_y = ancestor.scroll_offset.1 * scale;
                break;
            }
            ancestor_id = ancestor.parent;
        } else {
            break;
        }
    }

    // Apply sticky top constraint: element should not scroll above `top` offset from container
    let sticky_top = node.computed_style.top.to_px() as f64 * scale;
    y.max(offset_y + scroll_y + sticky_top)
}

/// Paint a node and its subtree, under its `mask-image` when it has one
/// (#1798, #2099): the subtree is drawn into a layer, clipped to the border
/// box (`mask-clip: border-box`), and a `destination-in` layer holding the
/// mask's layers (gradients and images, each sized, positioned and tiled by
/// its `mask-size`/`-position`/`-repeat`/`-origin`, added together) keeps it
/// only where the mask is opaque. A masked box is a
/// stacking context, so everything it paints — hoisted descendants included —
/// is inside the layer.
#[allow(clippy::too_many_arguments)]
fn paint_node(
    tree: &NodeTree,
    node_id: RawNodeId,
    painter: &mut dyn Painter,
    scale: f64,
    offset_x: f64,
    offset_y: f64,
    font_cx: &mut parley::FontContext,
    layout_cx: &mut parley::LayoutContext<Brush>,
    parent_transform: Affine,
) {
    // The Appendix E phase this box is drawn in: the one its run asked for,
    // or the whole box (#2276, [`phases`]). Taken before any return, so a
    // request never outlives the call it was made for.
    let _phase = phases::enter();
    let Some(node) = tree.get(node_id) else {
        return;
    };
    // A backdrop being painted stops at its element (#2719).
    if tree.paint_features.backdrop_filters && backdrop::stop_here(node_id) {
        return;
    }
    // Paint's own callers ask this one level up, without a visit
    // ([`paints_nothing_within`]); this catches the ones that enter a node
    // directly (the body, a lifted `position: fixed` entry, an IFC's atomic
    // inline, a snapshot).
    if skips_hidden_subtree(tree, node) {
        tree.perf.bump(crate::perf::Counter::PaintNodesVisited);
        return;
    }
    // A `filter` that moves pixels (#2719): the box and its stacking context
    // through an offscreen raster, which paints it again through here.
    // A backdrop root, while there is a `backdrop-filter` anywhere: a
    // backdrop inside it is painted again from here (#2719).
    let _backdrop_root = (tree.paint_features.backdrop_filters
        && node.computed_style.display != DisplayValue::Contents
        && backdrop::is_root(node))
    .then(|| backdrop::RootGuard::push(node_id, offset_x, offset_y, parent_transform));
    #[cfg(feature = "filter-raster")]
    if !node.computed_style.filter.is_empty()
        && node.computed_style.has_raster_filter()
        && node.computed_style.display != DisplayValue::Contents
        && !filter::is_filtering(node_id)
        && !(tree.paint_features.backdrop_filters && backdrop::is_bare(node_id))
    {
        filter::paint_filtered(
            tree,
            node_id,
            painter,
            scale,
            offset_x,
            offset_y,
            font_cx,
            layout_cx,
            parent_transform,
        );
        return;
    }
    let mask = &node.computed_style.mask_image;
    if mask.is_empty()
        || node.computed_style.display == DisplayValue::Contents
        || (tree.paint_features.backdrop_filters && backdrop::is_bare(node_id))
    {
        paint_node_unmasked(
            tree,
            node_id,
            painter,
            scale,
            offset_x,
            offset_y,
            font_cx,
            layout_cx,
            parent_transform,
        );
        return;
    }
    paint_masked(
        tree,
        node_id,
        node,
        painter,
        scale,
        offset_x,
        offset_y,
        font_cx,
        layout_cx,
        parent_transform,
        mask,
    );
}

/// The part of a device-space rect that can show this paint: inside the
/// bounds of the damage, the open clips and the window's cull rect. `None`
/// when that is everything (no damage region, no clip, no window).
fn visible_part(r: Rect) -> Option<Rect> {
    let mut v = r;
    let mut cut = false;
    DIRTY_REGION.with(|d| {
        if let Some(rects) = d.borrow().as_ref()
            && let Some(u) = rects.iter().copied().reduce(|a, b| a.union(b))
        {
            v = v.intersect(u);
            cut = true;
        }
    });
    if let Some(clip) = open_clip_cull() {
        v = v.intersect(clip);
        cut = true;
    }
    VIEWPORT.with(|vp| {
        if let Some(vp) = vp.get() {
            v = v.intersect(vp.cull);
            cut = true;
        }
    });
    cut.then_some(v)
}

/// The `font-synthesis-weight` a text leaf is drawn with: its parent
/// element's (#2296).
fn parent_weight_synthesis(tree: &NodeTree, node: &Node) -> bool {
    node.parent
        .and_then(|p| tree.get_live(p))
        .is_none_or(|p| p.computed_style.font_synthesis_weight)
}

/// Ask for `node_id` to be painted again next frame when the minify budget
/// refused one of its pictures since `refused` was read (#2456).
fn defer_if_refused(tree: &NodeTree, node_id: RawNodeId, refused: u64) {
    if crate::image_minify::refusals() != refused {
        tree.damage.minify_deferred.borrow_mut().push(node_id);
    }
}
