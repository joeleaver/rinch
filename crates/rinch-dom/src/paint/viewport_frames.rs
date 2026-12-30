//! `data-viewport` elements: the hole a viewport clears in the scene, the
//! base layer it may be split into (#1866), its inline frame on the software
//! window, the debug warnings for a viewport that cannot be the base, and the
//! per-paint registries that hand paint the viewports' frames and base layers.

use super::*;

/// Set the active viewport names for hole-punching during this paint cycle.
///
/// Only viewports in this set will have holes cut in ancestor backgrounds.
/// Call with `None` to revert to the default (all viewports get holes).
pub fn set_active_viewports(names: Option<HashSet<String>>) {
    ACTIVE_VIEWPORTS.with(|v| *v.borrow_mut() = names);
}

/// Clear the punching `data-viewport` node `node_id`'s border box (`rect`,
/// rounded by its own `border-radius`) to transparent: the base-layer rule of
/// #1866. Everything painted so far under the box — ancestor backgrounds,
/// earlier siblings, the window base — is erased; what paints after it
/// (the viewport's own border and children, later siblings, popups) draws
/// over the compositor's layer as usual.
///
/// It is drawn where the node is painted, so it goes through the node's own
/// clip chain and transform, and its damage is the node's own painted box.
/// It replaced the holes cut into the backgrounds of *clipping* ancestors
/// (`find_viewport_rects`, #974), which a non-clipping ancestor's background
/// covered, and which were cut at the untransformed rect outside every clip
/// (#1386).
///
/// `composited` is whether the frame is a compositor layer under the UI (a
/// GPU window, an embed host) rather than drawn into the scene right after
/// this (the software window's inline arm), for the transform warning.
#[allow(clippy::too_many_arguments)]
pub(super) fn clear_viewport_box(
    tree: &NodeTree,
    node_id: RawNodeId,
    node: &Node,
    painter: &mut dyn Painter,
    scale: f64,
    rect: Rect,
    node_transform: Affine,
    composited: bool,
) {
    #[cfg(debug_assertions)]
    warn_where_the_viewport_cannot_be_the_base(tree, node_id, node, node_transform, composited);
    #[cfg(not(debug_assertions))]
    let _ = (tree, node_id, composited);
    CLEARED_VIEWPORT.with(|c| c.set(true));
    painter.erase(
        Fill::NonZero,
        node_transform,
        &border_radii(node, scale).shape(rect),
    );
}

/// Say whether the paint that starts (`document_has_viewports`) may erase a
/// viewport's box in the scene ([`clear_viewport_box`]); `false` when it ends.
///
/// Not a desktop GPU paint whose punching viewports are all offered as base
/// layers: it erases only on a refusal, and the runtime then paints the frame
/// again with none offered.
pub(super) fn expect_erases(document_has_viewports: bool) {
    let expected = document_has_viewports
        && ACTIVE_VIEWPORTS.with(|active| {
            BASES_PROBED.with(Cell::get)
                || active.borrow().as_ref().is_none_or(|active| {
                    BASE_VIEWPORTS.with(|bases| {
                        let bases = bases.borrow();
                        active
                            .iter()
                            .any(|name| !bases.as_ref().is_some_and(|b| b.contains_key(name)))
                    })
                })
        });
    ERASES_EXPECTED.with(|e| e.set(expected));
}

/// Whether this paint may call [`Painter::erase`]: the GPU painter then keeps
/// what is beneath each open clip apart, for the erase to reach (#3927).
pub(super) fn erases_expected() -> bool {
    ERASES_EXPECTED.with(Cell::get)
}

/// Offer the `GameViewport` `node` (border box `rect`) to the painter as a
/// base layer (#1866) when [`BASE_VIEWPORTS`] names it: true when the painter
/// took it out of the scene. A refusal is recorded for [`take_base_refusals`].
#[allow(clippy::too_many_arguments)]
pub(super) fn offer_base_split(
    tree: &NodeTree,
    node_id: RawNodeId,
    node: &Node,
    painter: &mut dyn Painter,
    scale: f64,
    rect: Rect,
    radii: BorderRadii,
    node_transform: Affine,
) -> bool {
    let named = node
        .attributes()
        .get("data-viewport")
        .and_then(|name| BASE_VIEWPORTS.with(|v| v.borrow().as_ref()?.get(name).copied()));
    let Some(base) = named.or_else(|| {
        BASES_WITHOUT_GAME
            .with(|b| b.get())
            .then_some(BaseViewport {
                surface_id: BASE_WITHOUT_GAME_IDS + crate::node_slab::slot_of(node_id),
                // No texture: the compositor draws no image, only the clear.
                extents: (1, 1),
                letterbox: false,
            })
    }) else {
        return false;
    };
    let (fw, fh) = base.extents;
    let fit = if base.letterbox {
        crate::computed_style::ObjectFitValue::Contain
    } else {
        crate::computed_style::ObjectFitValue::Fill
    };
    let clear = radii.shape(rect);
    let fitted = (fw > 0 && fh > 0)
        .then(|| image::fit_image(fw as f64, fh as f64, rect, fit, node_transform))
        .flatten();
    let ink = node_transform.transform_rect_bbox(ink_rect(
        tree,
        node,
        rect.x0,
        rect.y0,
        rect.width(),
        rect.height(),
        scale,
    ));
    let verdict = fitted.map(|(image_transform, clip_to_content)| {
        painter.split_surface(&painter::SurfaceSplit {
            surface_id: base.surface_id,
            content: rect,
            node_transform,
            inner: (!radii.is_square()).then(|| clear.clone()),
            clip_to_content,
            image_transform,
            extents: base.extents,
            // Composited as the layer path did: texels as they are.
            straight_alpha: false,
            ink,
            base: Some(painter::BaseSplit {
                clear,
                black_backdrop: base.letterbox,
            }),
        })
    });
    match verdict {
        Some(painter::SplitVerdict::Split) => return true,
        Some(painter::SplitVerdict::InScene(why)) => {
            note_base_refused(why, Some(base.surface_id), ink)
        }
        None => note_base_refused(painter::Refusal::Unsupported, None, ink),
    }
    false
}

/// A base viewport was left in the scene at `at` (device px).
///
/// Not said while a [`SecondPaint`] is made: that is not where the viewport
/// is shown. What is behind a `backdrop-filter` is painted into a raster,
/// which splits nothing, and refused every base under one (#3929).
fn note_base_refused(why: painter::Refusal, surface_id: Option<usize>, at: Rect) {
    if SECOND_PAINTS.with(Cell::get) > 0 {
        return;
    }
    let at = filter::visible_now(false).map_or(at, |v| v.intersect(at));
    BASE_REFUSALS.with(|r| {
        r.borrow_mut().push(BaseRefusal {
            why,
            surface_id,
            at,
        })
    });
}

/// While alive, what is painted is a copy the frame draws something from (a
/// backdrop, a shadow), and the frame paints the content itself as well.
pub(super) struct SecondPaint {
    has_viewport: ViewportInRaster,
}

impl SecondPaint {
    pub(super) fn enter() -> Self {
        SECOND_PAINTS.with(|c| c.set(c.get() + 1));
        Self {
            has_viewport: ViewportInRaster::watch(),
        }
    }
}

impl Drop for SecondPaint {
    fn drop(&mut self) {
        SECOND_PAINTS.with(|c| c.set(c.get() - 1));
        // The viewport is in the copy, not in what the copy is drawn into.
        CLEARED_VIEWPORT.with(|c| c.set(self.has_viewport.outer));
    }
}

/// Watches one raster being painted for a viewport cleared in it. Drawn again
/// from the raster cache, such a raster leaves the viewport in the scene as
/// painting it did, and must say so ([`raster_with_viewport_drawn`]): the
/// window would take the viewport for split, and show no game in it (#3929).
pub(super) struct ViewportInRaster {
    outer: bool,
}

impl ViewportInRaster {
    pub(super) fn watch() -> Self {
        Self {
            outer: CLEARED_VIEWPORT.with(|c| c.replace(false)),
        }
    }

    /// Whether one was cleared since [`Self::watch`]; it is in whatever this
    /// raster is painted into as well.
    #[cfg(feature = "filter-raster")]
    pub(super) fn finish(self) -> bool {
        let has = CLEARED_VIEWPORT.with(Cell::get);
        CLEARED_VIEWPORT.with(|c| c.set(has || self.outer));
        has
    }
}

/// A kept raster with a viewport cleared in it is drawn at `at` (device px).
#[cfg(feature = "filter-raster")]
pub(super) fn raster_with_viewport_drawn(at: Rect) {
    CLEARED_VIEWPORT.with(|c| c.set(true));
    if BASES_WITHOUT_GAME.with(Cell::get)
        || BASE_VIEWPORTS.with(|v| v.borrow().as_ref().is_some_and(|v| !v.is_empty()))
    {
        note_base_refused(painter::Refusal::Unsupported, None, at);
    }
}

/// Draw the inline frame [`set_viewport_pixels`] holds for the `data-viewport`
/// node `node`, `object-fit: contain` in its border box `rect`, clipped to its
/// own rounded shape when `rounded`. Nothing when the map has no drawable
/// frame for it (the GPU window's `GameViewport`, whose frame is a layer).
pub(super) fn paint_viewport_frame(
    painter: &mut dyn Painter,
    node: &Node,
    scale: f64,
    rect: Rect,
    rounded: bool,
    node_transform: Affine,
) {
    VIEWPORT_PIXELS.with(|vp| {
        let guard = vp.borrow();
        // `viewport_frame_bytes` re-derives the exact slice length the
        // painter needs, because a buffer longer than `w * h * 4` would be
        // rejected outright.
        let Some((pixels, bytes)) = guard
            .as_ref()
            .and_then(|map| map.get(node.attributes().get("data-viewport")?))
            .and_then(|pixels| Some((pixels, viewport_frame_bytes(pixels)?)))
        else {
            return;
        };
        if rounded {
            painter.push_clip(
                Fill::NonZero,
                node_transform,
                &border_radii(node, scale).shape(rect),
            );
        }
        image::paint_frame_data(
            painter,
            &pixels.data[..bytes],
            &pixels.data,
            pixels.width,
            pixels.height,
            pixels.opaque,
            rect,
            scale,
            crate::computed_style::ObjectFitValue::Contain,
            node_transform,
        );
        if rounded {
            painter.pop_layer();
        }
    });
}

/// What [`warn_where_the_viewport_cannot_be_the_base`] has said on this thread.
#[cfg(debug_assertions)]
#[derive(Default)]
struct ViewportWarnings {
    /// `(viewport name, problem)` pairs already warned about.
    warned: HashSet<(String, &'static str)>,
    /// The messages since the last [`take_viewport_warnings`].
    log: Vec<String>,
}

#[cfg(debug_assertions)]
thread_local! {
    static VIEWPORT_WARNINGS: RefCell<ViewportWarnings> = RefCell::new(ViewportWarnings::default());
}

/// The base-layer warnings (#1866) logged on this thread since the last
/// call, oldest first. Always empty in a release build, which neither looks
/// nor logs. A test hook, not a stable API.
#[doc(hidden)]
pub fn take_viewport_warnings() -> Vec<String> {
    #[cfg(debug_assertions)]
    {
        VIEWPORT_WARNINGS.with(|w| std::mem::take(&mut w.borrow_mut().log))
    }
    #[cfg(not(debug_assertions))]
    {
        Vec::new()
    }
}

/// `div#id.class1.class2`, for naming an element in a warning.
#[cfg(debug_assertions)]
fn describe_element(node: &Node) -> String {
    let mut s = node.tag().unwrap_or("node").to_string();
    if let Some(id) = node.attributes().get("id") {
        s.push('#');
        s.push_str(id);
    }
    if let Some(class) = node.attributes().get("class") {
        for c in class.split_whitespace() {
            s.push('.');
            s.push_str(c);
        }
    }
    s
}

/// The effect `node` paints over its subtree, if any, as `(what, why it
/// breaks the rule)`: `opacity` below 1, `mask-image` and a `filter` that
/// moves pixels (#2719), which paint the subtree as a group composited over
/// what is beneath it, and the colour `filter` functions paint approximates
/// (`brightness`, `grayscale`), which paint an overlay over the box after its
/// content. rinch parses no `mix-blend-mode`.
#[cfg(debug_assertions)]
fn group_effect(node: &Node) -> Option<(String, &'static str)> {
    const GROUP: &str = "which paints its subtree as a group. The viewport clears its box \
                         only inside that group, and the group is then composited over what is \
                         beneath it, so content behind the viewport shows through over the game";
    let cs = &node.computed_style;
    if cs.opacity < 1.0 {
        Some((format!("`opacity: {}`", cs.opacity), GROUP))
    } else if !cs.mask_image.is_empty() {
        Some(("`mask-image`".to_string(), GROUP))
    } else if cs.has_raster_filter() {
        Some((
            "a `filter` with `blur()` or `drop-shadow()`".to_string(),
            "which rinch draws, with its subtree, into an offscreen raster that is then \
             composited over what is beneath it: the viewport is cleared inside the raster \
             only, so content behind the viewport shows through over the game, and a GPU \
             frame inside it is not in the raster",
        ))
    } else if cs.filter_grayscale > 0.0 {
        Some((
            format!("`filter: grayscale({})`", cs.filter_grayscale),
            "which rinch paints as grey laid over the box after its content, so the game is \
             covered by grey (opaque at `grayscale(1)`) rather than shown",
        ))
    } else if cs.filter_brightness != 1.0 {
        Some((
            format!("`filter: brightness({})`", cs.filter_brightness),
            "which rinch paints as black or white laid over the box after its content, so the \
             game is darkened or washed out",
        ))
    } else {
        None
    }
}

/// Debug builds: say once per viewport where #1866's rule cannot hold exactly.
///
/// - **A group effect** on the viewport or an ancestor ([`group_effect`]):
///   the clear erases only the group's own pixels, and the group is then
///   composited *over* what is beneath it, so that shows through.
/// - **A transform other than a translation** on the viewport or an
///   ancestor, when the frame is a compositor layer: the clear turns or
///   scales with the element while the layer is composited axis-aligned at
///   the viewport's box. (A software window draws the frame in the scene,
///   under the same transform, so there it holds.)
#[cfg(debug_assertions)]
fn warn_where_the_viewport_cannot_be_the_base(
    tree: &NodeTree,
    node_id: RawNodeId,
    node: &Node,
    node_transform: Affine,
    composited: bool,
) {
    let name = node.attributes().get("data-viewport").unwrap_or_default();
    let seen = |kind: &'static str| {
        VIEWPORT_WARNINGS.with(|w| w.borrow().warned.contains(&(name.to_string(), kind)))
    };
    let ancestors = || {
        std::iter::successors(Some((node_id, node)), |(_, n)| {
            let p = n.parent?;
            Some((p, tree.get_live(p)?))
        })
    };
    let mut warnings: Vec<(&'static str, String)> = Vec::new();
    if !seen("group")
        && let Some((id, (effect, why))) =
            ancestors().find_map(|(id, n)| Some((id, group_effect(n)?)))
    {
        let who = if id == node_id {
            "the viewport itself has".to_string()
        } else {
            format!(
                "its ancestor `{}` has",
                describe_element(tree.get(id).unwrap_or(node))
            )
        };
        warnings.push((
            "group",
            format!(
                "[rinch] GameViewport \"{name}\": {who} {effect}, {why}. Move the viewport out \
                 of that element, or put the effect on its other children instead (#1866)."
            ),
        ));
    }
    let m = node_transform.as_coeffs();
    let linear = (m[0] - 1.0).abs() > 1e-9
        || m[1].abs() > 1e-9
        || m[2].abs() > 1e-9
        || (m[3] - 1.0).abs() > 1e-9;
    if composited && linear && !seen("transform") {
        let offender = ancestors()
            .map(|(_, n)| n)
            .find(|n| {
                n.has_applied_transform() && {
                    let [a, b, c, d, ..] = n.computed_style.transform.matrix;
                    (a - 1.0).abs() > 1e-9
                        || b.abs() > 1e-9
                        || c.abs() > 1e-9
                        || (d - 1.0).abs() > 1e-9
                }
            })
            .unwrap_or(node);
        warnings.push((
            "transform",
            format!(
                "[rinch] GameViewport \"{name}\": `{}` has a `transform` other than a \
                 translation (a rotation, scale or skew). The viewport's cleared box is \
                 rotated, scaled or skewed with it, but the game's layer is composited \
                 axis-aligned at the viewport's layout size, so the two do not line up. Keep transforms on the viewport and its ancestors to \
                 translations (#1866).",
                describe_element(offender)
            ),
        ));
    }
    for (kind, message) in warnings {
        tracing::warn!("{message}");
        VIEWPORT_WARNINGS.with(|w| {
            let mut w = w.borrow_mut();
            w.warned.insert((name.to_string(), kind));
            w.log.push(message);
        });
    }
}

/// Whether the `data-viewport` node `node`, named `viewport_name`, clears its
/// box for a compositor layer this paint ([`clear_viewport_box`], #1866).
pub(super) fn viewport_punches(node: &Node, viewport_name: &str) -> bool {
    // If ACTIVE_VIEWPORTS is set, only cut holes for viewports with active frames
    let active = ACTIVE_VIEWPORTS.with(|v| {
        let guard = v.borrow();
        match guard.as_ref() {
            None => true, // No filter set — all viewports get holes (GPU default)
            Some(set) => set.contains(viewport_name),
        }
    });
    // A hole is only worth cutting if something will fill it. A viewport
    // that declares itself not ready — rinch-video before its first decoded
    // frame, or after a `PlaybackState::Error` — keeps its ancestors'
    // backgrounds intact; otherwise a video that never loads is see-through
    // to the desktop on a transparent window (issue #186).
    //
    // The attribute is an opt-OUT: a node that does not carry it punches
    // unconditionally, which is what `GameViewport` wants — the game owns
    // its hole from the first frame and stamps nothing. A node that does
    // carry it must say `"true"` to punch, so a mis-stamped value fails to
    // the safe side (an opaque placeholder, never a see-through window).
    active && viewport_ready(node)
}

/// Whether a `data-viewport` node says its content is there to show: it
/// carries no `data-viewport-ready`, or carries exactly `"true"`.
///
/// One rule for both things a viewport draws. A node that is not ready cuts no
/// hole (#186) and shows no frame (#348), so it paints as the plain element it
/// is, its own `background` included. The shell asks the same question before
/// it hands the GPU compositor a layer.
pub fn viewport_ready(node: &Node) -> bool {
    node.attributes()
        .get("data-viewport-ready")
        .is_none_or(|v| v == "true")
}

/// The viewports whose frames the next paints may split out of the scene
/// (#1865): `data-viewport` name to the id their slice is keyed by. `None`
/// (the default, and every host but the desktop GPU window) splits none.
pub fn set_viewport_split_ids(ids: Option<HashMap<String, usize>>) {
    VIEWPORT_SPLIT_IDS.with(|v| *v.borrow_mut() = ids);
}

/// A `GameViewport`'s frame as the GPU window composites it under the UI
/// (#1866): offered to the painter as a base layer
/// ([`painter::BaseSplit`]) where paint reaches the viewport.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BaseViewport {
    /// The id the split slice is keyed by.
    pub surface_id: usize,
    /// The frame's size in texels.
    pub extents: (u32, u32),
    /// A CPU frame: fitted `contain` in the box over black (#354). A GPU
    /// texture is stretched over the box (`fill`), as the layer was.
    pub letterbox: bool,
}

/// Hand this paint the `GameViewport`s it may split as base layers (#1866),
/// by `data-viewport` name. A viewport that is in the map and whose split is
/// refused is cleared in the scene instead, and [`take_base_refused`] says
/// so. `None` clears.
pub fn set_base_viewports(viewports: Option<HashMap<String, BaseViewport>>) {
    BASE_VIEWPORTS.with(|v| *v.borrow_mut() = viewports);
}

/// Offer every punching `data-viewport` to the painter as a base layer with
/// no game of its own (#1866): the embed overlay, whose texture the host
/// composites over its game, is then transparent exactly inside each
/// viewport's box, cut by the split compositor rather than erased in the
/// scene. Its slices are keyed by `BASE_WITHOUT_GAME_IDS` plus the node id.
pub fn set_bases_without_game(on: bool) {
    BASES_WITHOUT_GAME.with(|b| b.set(on));
}

/// The ids [`set_bases_without_game`]'s slices are keyed by start here: the
/// viewport's node id is added. Far from any surface id.
pub const BASE_WITHOUT_GAME_IDS: usize = usize::MAX / 2;

/// Whether a base viewport's split was refused since the last call (and
/// its box cleared in the scene instead): the GPU window then composites
/// that frame with the game layers under the UI (#1866).
pub fn take_base_refused() -> bool {
    !take_base_refusals().is_empty()
}

/// A base viewport left in the scene ([`take_base_refusals`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BaseRefusal {
    pub why: painter::Refusal,
    /// The [`BaseViewport`] offered to the painter. `None` for one that was
    /// not: it has no frame that fits its box, or it is in a kept raster.
    pub surface_id: Option<usize>,
    /// What shows of the viewport, or of the filtered box it is in, in device
    /// pixels, inside the clips around it: whatever ends the refusal repaints
    /// all of it that is in the window.
    pub at: Rect,
}

/// [`take_base_refused`], with why and where. Not for a viewport in what a
/// `backdrop-filter` is painted from: the frame paints that viewport itself.
pub fn take_base_refusals() -> Vec<BaseRefusal> {
    BASE_REFUSALS.with(|r| std::mem::take(&mut *r.borrow_mut()))
}

/// The next paints offer the viewports of [`set_base_viewports`] only to ask
/// whether they would be split (`VelloPainter::begin_probe`), and clear them
/// all in the scene (#3929). [`take_base_refusals`] then names every one, with
/// [`painter::Refusal::Unsupported`] for those that `VelloPainter::take_probe`
/// says would be split.
pub fn set_bases_probed(on: bool) {
    BASES_PROBED.with(|p| p.set(on));
}

/// Set viewport frame data for inline painting during the current paint cycle,
/// keyed by `data-viewport` name.
///
/// This is the **software** backend's path for video (issue #358) and
/// `GameViewport` (issue #361). A `data-viewport` node with an entry here paints
/// its frame inline, during paint, at its own z-order — so anything drawn above
/// it (a drawer, a modal, a dropdown, a game's HUD) covers it by ordinary paint
/// order. A node with no entry — or one that says it is not ready
/// ([`viewport_ready`], issue #348) — falls through to normal element painting, which
/// is what leaves the GPU compositor path untouched: that backend never sets
/// this map, so every `data-viewport` node there still paints as a plain
/// element and gets its hole punched.
///
/// A node that also punches a hole ([`set_active_viewports`]) paints its frame
/// straight into that hole; one that does not paints an opaque black backdrop
/// under it first — the letterbox a browser paints for `<video>`.
///
/// Call with `Some(map)` before `paint_document()` and `None` after.
pub fn set_viewport_pixels(pixels: Option<HashMap<String, SurfacePixelData>>) {
    VIEWPORT_PIXELS.with(|v| *v.borrow_mut() = pixels);
}

/// Whether a **usable** inline frame is available for the viewport named
/// `name`.
///
/// The dimensions are validated here, exactly as the `data-render-surface` arm
/// validates its own before taking the inline path. An entry whose pixels
/// cannot be drawn — zero-sized, or a buffer shorter than `width * height * 4`
/// (`submit_frame` only `debug_assert!`s that, so a release build can deliver
/// one) — must leave the node on the ordinary element path and its `#000`
/// placeholder background, rather than take the inline arm and paint a bare
/// black box with no frame inside it.
pub(super) fn has_viewport_pixels(name: &str) -> bool {
    VIEWPORT_PIXELS.with(|v| {
        v.borrow()
            .as_ref()
            .and_then(|map| map.get(name))
            .is_some_and(|pixels| viewport_frame_bytes(pixels).is_some())
    })
}

/// The byte length a frame must have to be drawable, or `None` if it is not.
pub(super) fn viewport_frame_bytes(pixels: &SurfacePixelData) -> Option<usize> {
    if pixels.width == 0 || pixels.height == 0 {
        return None;
    }
    let needed = pixels.width as usize * pixels.height as usize * 4;
    (pixels.data.len() >= needed).then_some(needed)
}
