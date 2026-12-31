//! How far a node's ink reaches past its border box: its own `box-shadow`,
//! `outline` and text stroke, and an IFC root's text shadows and inline
//! content, all of it spread by its `filter` ([`own_ink_outsets`],
//! [`ink_outsets_in`]).

use super::*;

/// Whether anything `node` itself draws can land where paint draws now: the
/// question every paint cull asks of a node. Its border box, at `(x, y)` and
/// `w` by `h` device px, is placed by `transform`.
///
/// **One extent, two questions (#3979).** What a node damages (its box grown
/// by [`ink_outsets_with_lines`], now and as painted) and what the cull tests
/// ([`ink_rect`]) are the same extent, raw text's included. A cull that asked
/// for less would leave out a box whose ink the damage had cleared; one kind
/// of node measured in one of the two only is that bug. (What a whole subtree
/// draws is `layer_bounds`' answer, for both questions too.)
#[inline]
#[allow(clippy::too_many_arguments)]
pub(super) fn own_ink_can_show(
    tree: &NodeTree,
    node: &Node,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    scale: f64,
    transform: Affine,
) -> bool {
    let meets = |r: Rect, slop: f64| {
        let r = if transform == Affine::IDENTITY {
            r
        } else {
            transform.transform_rect_bbox(r)
        }
        .inflate(slop, slop);
        intersects_dirty_region(r.x0, r.y0, r.width(), r.height())
    };
    // The ink holds the box, so a box that shows needs no measuring: that is
    // every box on screen.
    let bare = pixel_snap::box_reach(x, y, w, h);
    if meets(bare, 0.0) {
        return true;
    }
    let ink = ink_rect(tree, node, x, y, w, h, scale);
    if ink == bare {
        return false;
    }
    let draws_text = node.is_text() || node.text_layout.is_some();
    // Past the box by more than its size was rounded.
    let past = |a: f64, b: f64| a - b >= ROUNDED_AWAY as f64 * scale;
    let overflows = past(bare.x0, ink.x0)
        || past(bare.y0, ink.y0)
        || past(ink.x1, bare.x1)
        || past(ink.y1, bare.y1);
    meets(
        ink,
        if draws_text && overflows {
            GLYPH_SLOP
        } else {
            0.0
        },
    )
}

/// How far a glyph's pixels can be past the lines it is measured by, in device
/// px: hinting and anti-aliasing. The damage's margin holds it; a cull adds it
/// to text that overflows its box. (Not to other text: the rows just out of
/// view would then all be drawn.)
const GLYPH_SLOP: f64 = 2.0;

/// The box at `(x, y)`, `w` x `h` physical px, grown by all the node itself
/// draws: the extent of [`own_ink_can_show`]. Nearly free for a node that
/// draws nothing past its box.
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
    let get = |id| tree.get_live(id);
    // Lines less than a CSS pixel past the box are no ink, as the damage's
    // margin covers them; a cull has no margin, and takes them as they are.
    if node.is_text() {
        let ink = leaf_ink_outsets(node, get, 0.0).unwrap_or_default();
        return Outsets::from_css(ink, scale).grow(r);
    }
    // And its lines, which a box of a definite size may not hold (#1395).
    let lines = lines_past_box(node);
    let r = match lines {
        Some(o) => r.union(Rect::new(
            x - o[0] as f64 * scale,
            y - o[1] as f64 * scale,
            x + w + o[2] as f64 * scale,
            y + h + o[3] as f64 * scale,
        )),
        None => r,
    };
    let mut ink = ink_outsets_with_lines(node, lines, tree.walks_inline_members(), get);
    super::range_control::grow_by_thumb(&mut ink, &tree.taffy, node);
    if ink == [0.0; 4] {
        return r;
    }
    Outsets::from_css(ink, scale).grow(r)
}

/// Whether `node`, no text leaf, plainly draws nothing past its box and its
/// lines: what most boxes answer, and all [`ink_outsets_with_lines`] then asks
/// of them. (A native range's thumb is its caller's.)
#[inline]
fn draws_inside_its_box<'a>(
    node: &'a Node,
    enabled: bool,
    get: impl Fn(RawNodeId) -> Option<&'a Node>,
) -> bool {
    let cs = &node.computed_style;
    cs.box_shadow.is_empty()
        && cs.text_shadow.is_empty()
        && cs.outline_width <= 0.0
        && cs.filter.is_empty()
        && !cs.text_paint.strokes()
        && node.text_layout.as_ref().is_none_or(|l| {
            !enabled
                && !l.shifts_glyphs()
                && l.background_spans.is_empty()
                && l.decoration_spans.is_empty()
                && l.glyph_overflow.is_none()
                && contenteditable::read_only_selection(node).is_empty()
        })
        && contenteditable::selected_image_tint(node, get).is_none()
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
/// ([`contenteditable::read_only_selection_outsets`], review of #1706). The
/// node's own `filter` spreads the whole of it.
///
/// Not a native range's thumb, which needs the layout: a caller whose node
/// may be one adds `range_control::grow_by_thumb`.
pub(crate) fn ink_outsets_in<'a>(
    node: &'a Node,
    enabled: bool,
    get: impl Fn(RawNodeId) -> Option<&'a Node> + 'a,
) -> [f32; 4] {
    ink_outsets_with_lines(node, lines_past_box(node), enabled, get)
}

/// [`ink_outsets_in`], for a caller that has asked [`lines_past_box`] of
/// `node` already.
pub(crate) fn ink_outsets_with_lines<'a>(
    node: &'a Node,
    lines: Option<[f32; 4]>,
    enabled: bool,
    get: impl Fn(RawNodeId) -> Option<&'a Node> + 'a,
) -> [f32; 4] {
    if node.is_text() {
        return leaf_ink_outsets(node, get, ROUNDED_AWAY).unwrap_or_default();
    }
    if lines.is_none() && draws_inside_its_box(node, enabled, &get) {
        return [0.0; 4];
    }
    let mut o = own_ink_outsets(&node.computed_style);
    // A selected `<img>`'s tint, its line box tall (#3866).
    let tint = contenteditable::selected_image_tint(node, &get);
    // What the root's inline content draws past its border box: shifted
    // text, inline backgrounds and borders, wavy underlines (#1815, #1817).
    let past = inline_ink_outsets(node, lines, enabled, &get);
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
    // Last: a `filter` that moves pixels spreads all of the above, so its
    // reach is added to theirs, as `layer_bounds` adds it (#2719, #3955).
    let filter = &node.computed_style.filter;
    if !filter.is_empty() {
        for (side, reach) in o.iter_mut().zip(filter::list_outsets(filter)) {
            *side += reach;
        }
    }
    o
}

/// How far IFC root `node`'s line boxes reach past its border box, in CSS px
/// `[left, top, right, bottom]`, or `None` when it holds them: a box of a
/// definite height with more lines than fit, or narrower than a word. An axis
/// the box clips draws nothing past it.
#[inline]
pub(crate) fn lines_past_box(node: &Node) -> Option<[f32; 4]> {
    // Asked of every box, and most are no IFC root.
    past_box(node, node.text_layout.as_ref()?)
}

/// [`lines_past_box`] of the root `node` of the lines `inline`.
fn past_box(node: &Node, inline: &crate::node::InlineLayout) -> Option<[f32; 4]> {
    let (ox, oy) = lines_origin(node);
    let [left, top, right, bottom] = [
        -ox,
        -oy,
        ox + inline.painted_width() - node.layout.width,
        oy + inline.content_height() - node.layout.height,
    ];
    // Nearly every box holds its lines: no need to ask what it clips.
    if !(left > 0.0 || top > 0.0 || right > 0.0 || bottom > 0.0) {
        return None;
    }
    let (clips_x, clips_y) = node.clip_axes();
    let on = |clipped: bool, reach: f32| if clipped { 0.0 } else { reach.max(0.0) };
    let past = [
        on(clips_x, left),
        on(clips_y, top),
        on(clips_x, right),
        on(clips_y, bottom),
    ];
    (past != [0.0; 4]).then_some(past)
}

/// Where the lines of a text leaf (raw text in a flex or grid box) draw, in
/// CSS px from its origin `[x0, y0, x1, y1]`: its line boxes, and its glyphs
/// past them (a line indented or aligned out of the box, a `line-height` less
/// than the font's). Under a negative `letter_spacing` a glyph draws past its
/// own advance, and the pen can go back, so each glyph is asked.
pub(super) fn leaf_reach(
    lines: &parley::layout::Layout<peniko::Brush>,
    letter_spacing: f32,
) -> [f32; 4] {
    let (w, h) = (lines.width(), lines.height());
    let Some([x0, y0, x1, y1]) = crate::node::InlineLayout::glyph_reach_of(lines) else {
        return [0.0, 0.0, w, h];
    };
    let mut reach = [x0.min(0.0), y0.min(0.0), x1.max(w), y1.max(h)];
    if letter_spacing < 0.0 {
        for item in lines.lines().flat_map(|l| l.items()) {
            if let parley::layout::PositionedLayoutItem::GlyphRun(run) = item {
                for g in run.positioned_glyphs() {
                    reach[0] = reach[0].min(g.x);
                    reach[2] = reach[2].max(g.x + g.advance - letter_spacing);
                }
            }
        }
    }
    reach
}

/// How far a text leaf draws past its box, `None` for any other node: its
/// lines, with the shadow and the stroke of its parent, in whose style it is
/// drawn. A leaf has no children, so this is all of its reach (#3979). Lines
/// less than `slack` past the box count as inside it.
fn leaf_ink_outsets<'a>(
    node: &'a Node,
    get: impl Fn(RawNodeId) -> Option<&'a Node>,
    slack: f32,
) -> Option<[f32; 4]> {
    let lines = node.cached_text_parley.as_ref()?;
    let style = node.parent.and_then(get).map(|p| &p.computed_style);
    let [x0, y0, x1, y1] = leaf_reach(lines, style.map_or(0.0, |cs| cs.letter_spacing));
    let past = [-x0, -y0, x1 - node.layout.width, y1 - node.layout.height];
    let shadow = style.map_or([0.0; 4], |cs| text_shadow_outsets(&cs.text_shadow));
    let stroke = style.map_or(0.0, |cs| text_stroke_reach(&cs.text_paint));
    let mut o = [0.0_f32; 4];
    for ((side, past), shadow) in o.iter_mut().zip(past).zip(shadow) {
        let past = if past >= slack { past.max(0.0) } else { 0.0 };
        *side = past + shadow.max(stroke);
    }
    Some(o)
}

/// How far the `text-shadow`s and strokes of the text `node` draws (an IFC
/// root's lines, a text leaf's in its parent's style) reach past its lines, in
/// CSS px `[left, top, right, bottom]`.
pub(super) fn text_ink_past_lines(tree: &NodeTree, node: &Node) -> [f32; 4] {
    let get = |id| tree.get_live(id);
    let styled = if node.is_text() {
        node.parent.and_then(get).unwrap_or(node)
    } else {
        node
    };
    let cs = &styled.computed_style;
    let members = tree.paint_features.inline_text_shadows;
    if cs.text_shadow.is_empty() && !cs.text_paint.strokes() && !members {
        return [0.0; 4];
    }
    let mut stroke = text_stroke_reach(&cs.text_paint);
    if members && let Some(l) = &node.text_layout {
        stroke = l
            .text_ranges
            .iter()
            .filter(|r| !r.is_br)
            .filter_map(|r| get(r.node_id)?.parent.and_then(get))
            .map(|e| text_stroke_reach(&e.computed_style.text_paint))
            .fold(stroke, f32::max);
    }
    std::iter::once(cs.text_shadow.as_slice())
        .chain(member_text_shadows(node, members, get))
        .map(text_shadow_outsets)
        .fold([stroke; 4], |a, b| std::array::from_fn(|i| a[i].max(b[i])))
}

/// Whether nothing at or above `node` is `display: none`. A hidden box has no
/// area and keeps its lines, so a box of no area is asked this before its
/// lines count as drawn.
pub(crate) fn is_displayed<'a>(
    node: &'a Node,
    get: impl Fn(RawNodeId) -> Option<&'a Node>,
) -> bool {
    let mut current = Some(node);
    while let Some(n) = current {
        if n.computed_style.display == crate::computed_style::DisplayValue::None {
            return false;
        }
        current = n.parent.and_then(&get);
    }
    true
}

/// Where IFC root `node` draws its lines from its border box, in CSS px: its
/// content box, less its scroll offset, which a box that does not clip holds
/// too and which then moves the lines out of it.
fn lines_origin(node: &Node) -> (f32, f32) {
    let (ox, oy) = ifc_root_content_origin(node);
    let (sx, sy) = node.scroll_offset;
    (ox - sx as f32, oy - sy as f32)
}

/// How far a box's size, rounded to whole CSS px, can be from what it was
/// laid out at. Lines that reach no further past it are not counted as ink:
/// the damage's margin covers them, and most text boxes would name one.
const ROUNDED_AWAY: f32 = 1.0;

/// How far IFC root `node`'s inline content draws past its border box, in
/// CSS px `[left, top, right, bottom]`: its line boxes (`lines`, what
/// [`lines_past_box`] answers for it), and what is drawn past those,
/// [`text::inline_ink_past_lines`] (shifted text, inline backgrounds and
/// borders, wavy underlines, glyphs past the lines' room: a `nowrap` line
/// wider than the box, ascenders and descenders past a short line box), the
/// same geometry the clip proof reads.
/// `None` when it draws nothing past its box. A root draws none of it past
/// its padding box on an axis it clips (the clip is elided only when nothing
/// reaches past it).
fn inline_ink_outsets<'a>(
    node: &Node,
    lines: Option<[f32; 4]>,
    outlines: bool,
    get: impl Fn(RawNodeId) -> Option<&'a Node> + Copy,
) -> Option<[f32; 4]> {
    let inline = node.text_layout.as_ref()?;
    let (clips_x, clips_y) = node.clip_axes();
    if clips_x && clips_y {
        return None;
    }
    let lines = lines.filter(|o| o.iter().any(|&side| side >= ROUNDED_AWAY));
    let Some(past) = text::inline_ink_past_lines(get, inline, 1.0, outlines) else {
        return lines;
    };
    let (ox, oy) = lines_origin(node);
    let (w, h) = (node.layout.width as f64, node.layout.height as f64);
    let (ox, oy) = (ox as f64, oy as f64);
    let mut o = lines.unwrap_or_default();
    let sides = [
        (clips_x, -(ox + past.x0)),
        (clips_y, -(oy + past.y0)),
        (clips_x, ox + past.x1 - w),
        (clips_y, oy + past.y1 - h),
    ];
    for (side, (clipped, reach)) in o.iter_mut().zip(sides) {
        if !clipped {
            *side = side.max(reach as f32);
        }
    }
    Some(o)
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
/// `[left, top, right, bottom]`, before its `filter`, which spreads what
/// [`ink_outsets_with_lines`] adds to this too. Outset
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
fn own_ink_outsets(cs: &crate::computed_style::ComputedStyle) -> [f32; 4] {
    let mut o = text_shadow_outsets(&cs.text_shadow);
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
