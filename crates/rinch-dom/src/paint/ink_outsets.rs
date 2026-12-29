//! How far a node's ink reaches past its border box: its own `box-shadow`,
//! `outline` and text stroke, and an IFC root's text shadows and inline
//! content ([`own_ink_outsets`], [`ink_outsets_in`]).

use super::*;

/// The box at `(x, y)`, `w` x `h` physical px, grown by the node's own ink
/// ([`own_ink_outsets`], scaled): what the paint prune tests. Free for a node
/// with no shadow and no outline.
#[inline]
pub(super) fn ink_rect(
    tree: &NodeTree,
    node: &Node,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    scale: f64,
) -> Rect {
    // The box as paint draws it, on the device grid (#2368), as well as where
    // it is laid out.
    let r = pixel_snap::box_reach(x, y, w, h);
    let cs = &node.computed_style;
    if cs.box_shadow.is_empty()
        && cs.text_shadow.is_empty()
        && cs.outline_width <= 0.0
        && cs.filter.is_empty()
        && !cs.text_paint.strokes()
        && node.text_layout.as_ref().is_none_or(|l| {
            !tree.walks_inline_members()
                && !l.shifts_glyphs()
                && l.background_spans.is_empty()
                && l.decoration_spans.is_empty()
                && l.glyph_overflow.is_none()
                && contenteditable::read_only_selection(node).is_empty()
        })
        && contenteditable::selected_image_tint(node, |id| tree.get_live(id)).is_none()
    {
        return r;
    }
    Outsets::from_css(
        ink_outsets_in(node, tree.walks_inline_members(), |id| tree.get_live(id)),
        scale,
    )
    .grow(r)
}

/// The `text-shadow` lists the text of IFC root `node` casts other than
/// `node`'s own: those an inline element on the way down to a text run
/// declared (#1048). Empty for anything that is not an IFC root, and for a
/// root whose every run inherits its list. `get` looks a node up; `enabled` is
/// [`PaintFeatures::inline_text_shadows`](crate::PaintFeatures::inline_text_shadows) — while no inline element has ever cast
/// a list of its own, nothing is walked.
pub(crate) fn member_text_shadows<'a>(
    node: &'a Node,
    enabled: bool,
    get: impl Fn(RawNodeId) -> Option<&'a Node> + 'a,
) -> impl Iterator<Item = &'a [crate::computed_style::TextShadowValue]> + 'a {
    let own = node.computed_style.text_shadow.as_slice();
    node.text_layout
        .iter()
        .filter(move |_| enabled)
        .flat_map(|l| l.text_ranges.iter())
        .filter(|r| !r.is_br)
        .filter_map(move |r| get(r.node_id)?.parent.and_then(&get))
        .map(|e| e.computed_style.text_shadow.as_slice())
        .filter(move |list| !list.is_empty() && *list != own)
}

/// [`own_ink_outsets`], grown for an IFC root by the `text-shadow` reach of
/// the inline elements whose text it lays out and paints
/// ([`member_text_shadows`], #1048): a flowed inline owns no box, so its
/// shadow is ink of the root that draws it. Also grown by the reach of a
/// read-only selection highlight the root carries past its box
/// ([`contenteditable::read_only_selection_outsets`], review of #1706).
pub(crate) fn ink_outsets_in<'a>(
    node: &'a Node,
    enabled: bool,
    get: impl Fn(RawNodeId) -> Option<&'a Node> + 'a,
) -> [f32; 4] {
    let mut o = own_ink_outsets(&node.computed_style);
    // A selected `<img>`'s tint, its line box tall (#3866).
    let tint = contenteditable::selected_image_tint(node, &get);
    // What the root's inline content draws past its border box: shifted
    // text, inline backgrounds and borders, wavy underlines (#1815, #1817).
    let past = inline_ink_outsets(node, enabled, &get);
    let mut shadow = text_shadow_outsets(&node.computed_style.text_shadow);
    // Its own `-webkit-text-stroke`, and that of the inline elements whose
    // text it draws (#2719), as for their shadows.
    let mut stroke = text_stroke_reach(&node.computed_style.text_paint);
    if enabled && let Some(l) = &node.text_layout {
        stroke = l
            .text_ranges
            .iter()
            .filter(|r| !r.is_br)
            .filter_map(|r| get(r.node_id)?.parent.and_then(&get))
            .map(|e| text_stroke_reach(&e.computed_style.text_paint))
            .fold(stroke, f32::max);
        for side in &mut o {
            *side = side.max(stroke);
        }
    }
    for list in member_text_shadows(node, enabled, get) {
        let m = text_shadow_outsets(list);
        for (side, reach) in o.iter_mut().zip(m) {
            *side = side.max(reach);
        }
        for (side, reach) in shadow.iter_mut().zip(m) {
            *side = side.max(reach);
        }
    }
    if let Some(past) = past {
        // Text drawn past the box casts its shadows, and strokes its
        // outlines, from there.
        for ((side, p), s) in o.iter_mut().zip(past).zip(shadow) {
            if p > 0.0 {
                *side = side.max(p + s.max(stroke));
            }
        }
    }
    if node.text_layout.is_some() {
        let m = contenteditable::read_only_selection_outsets(node);
        for (side, reach) in o.iter_mut().zip(m) {
            *side = side.max(reach);
        }
    }
    if let Some((top, bottom)) = tint {
        o[1] = o[1].max(-top);
        o[3] = o[3].max(bottom - node.layout.height);
    }
    o
}

/// How far IFC root `node`'s inline content draws past its border box, in
/// CSS px `[left, top, right, bottom]` — [`text::inline_ink_past_lines`]
/// (shifted text, inline backgrounds and borders, wavy underlines, glyphs
/// past the lines' room: a `nowrap` line wider than the box, ascenders and
/// descenders past a short line box), the same geometry the clip proof reads
/// — or `None` when it draws nothing past its line boxes. A root that clips
/// its overflow draws none of it outside its padding box (the clip is elided
/// only when nothing reaches past it).
fn inline_ink_outsets<'a>(
    node: &Node,
    outlines: bool,
    get: impl Fn(RawNodeId) -> Option<&'a Node> + Copy,
) -> Option<[f32; 4]> {
    let inline = node.text_layout.as_ref()?;
    if node.clips_overflow() {
        return None;
    }
    let past = text::inline_ink_past_lines(get, inline, 1.0, outlines)?;
    let (ox, oy) = ifc_root_content_origin(node);
    let (w, h) = (node.layout.width as f64, node.layout.height as f64);
    let (ox, oy) = (ox as f64, oy as f64);
    Some([
        (-(ox + past.x0)).max(0.0) as f32,
        (-(oy + past.y0)).max(0.0) as f32,
        (ox + past.x1 - w).max(0.0) as f32,
        (oy + past.y1 - h).max(0.0) as f32,
    ])
}

/// How far a `text-shadow` list carries text past its box, in CSS px:
/// `[left, top, right, bottom]`, one and a half blur radii — three standard
/// deviations — around each offset (#980). Never negative.
fn text_shadow_outsets(list: &[crate::computed_style::TextShadowValue]) -> [f32; 4] {
    let mut o = [0.0_f32; 4];
    for shadow in list {
        let reach = shadow.blur_radius.abs() * text_shadow::REACH_PER_BLUR as f32;
        o[0] = o[0].max(reach - shadow.offset_x);
        o[1] = o[1].max(reach - shadow.offset_y);
        o[2] = o[2].max(reach + shadow.offset_x);
        o[3] = o[3].max(reach + shadow.offset_y);
    }
    o
}

/// How far a node's **own** ink reaches past its border box, in CSS px:
/// `[left, top, right, bottom]`. A `filter` that moves pixels (its
/// `blur()`s and `drop-shadow()`s, three deviations each, #2719). Outset
/// `box-shadow` (the whole blur radius
/// plus spread, around its offset — the same slack `layer_bounds` allows),
/// `outline` (width plus a positive offset) and `text-shadow` (one and a half
/// blur radii — three standard deviations — around its offset, #980). Inset
/// shadows paint inside the box. Never negative.
///
/// A `text-shadow` is measured from the border box, where the text it
/// shadows usually is; it is inherited, so a text node's parent and every IFC
/// root carry it. An inline element that declares its own casts it under its
/// text, which its IFC root draws: [`ink_outsets_in`] adds that to the root's
/// ink, and an inline element's damage falls back to that root. Text that
/// overflows its box casts a shadow past this reach.
pub(super) fn own_ink_outsets(cs: &crate::computed_style::ComputedStyle) -> [f32; 4] {
    let mut o = text_shadow_outsets(&cs.text_shadow);
    // A `filter` that moves pixels spreads everything the box draws (#2719).
    if !cs.filter.is_empty() {
        for (side, reach) in o.iter_mut().zip(filter::list_outsets(&cs.filter)) {
            *side = side.max(reach);
        }
    }
    for shadow in &cs.box_shadow {
        if shadow.inset {
            continue;
        }
        let reach = shadow.blur_radius.abs() + shadow.spread_radius.abs();
        o[0] = o[0].max(reach - shadow.offset_x);
        o[1] = o[1].max(reach - shadow.offset_y);
        o[2] = o[2].max(reach + shadow.offset_x);
        o[3] = o[3].max(reach + shadow.offset_y);
    }
    if cs.outline_width > 0.0 {
        let reach = cs.outline_width + cs.outline_offset.max(0.0);
        for side in &mut o {
            *side = side.max(reach);
        }
    }
    let stroke = text_stroke_reach(&cs.text_paint);
    for side in &mut o {
        *side = side.max(stroke);
    }
    o
}

/// How far a `-webkit-text-stroke` reaches past its glyphs' outlines, in CSS
/// px (#2719): a mitred corner's tip, at Skia's limit of 4, is up to twice
/// the stroke's width out. Measured, like a `text-shadow`, from the border
/// box the text is usually inside; `0` with no stroke.
pub(crate) fn text_stroke_reach(paint: &crate::computed_style::TextPaintValue) -> f32 {
    if paint.strokes() {
        2.0 * paint.stroke_width
    } else {
        0.0
    }
}

/// The band `(top, bottom)` a straight text decoration of `size` device px
/// covers around the centre line `y`, drawn through `transform`: whole
/// device rows where `transform` only translates (#2373). For tests.
#[doc(hidden)]
pub fn decoration_band(y: f64, size: f64, transform: Affine) -> (f64, f64) {
    text::decoration_rows(y, size, transform)
}
