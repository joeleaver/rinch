//! The rect of a flowed inline element (`getBoundingClientRect()` for a
//! `<span>`, #1779): the block container element whose lines flow it
//! ([`inline_host`]), its fragments' union in window space, and the font
//! boxes (ascent and descent per font) its fragments are measured with.

use super::span_fragments::measure_span_fragments;
use crate::RinchDocument;
use crate::computed_style::ComputedStyle;
use crate::node::NodeTree;
use crate::node::RawNodeId;
use std::collections::HashMap;

/// The block container **element** holding the lines of the inline
/// formatting context rooted at `root_id`, and where that context's content
/// box starts inside the element's border box.
///
/// The root is the element itself, or — for text beside a block-level
/// sibling — an anonymous block box inside it (#566). An out-of-flow box
/// hoisted out of the line is held by the element either way
/// (`Node::hoisted_out_of_flow_to`), so the element is the one box every
/// chain from such a box passes; an anonymous box has no padding, border or
/// scroll of its own, only a place in the element.
pub(super) fn inline_host(tree: &NodeTree, root_id: RawNodeId) -> Option<(RawNodeId, (f32, f32))> {
    let root = tree.get(root_id)?;
    if root.is_anonymous_block_box {
        Some((root.parent?, (root.layout.x, root.layout.y)))
    } else {
        Some((root_id, crate::paint::ifc_root_content_origin(root)))
    }
}

/// The rect a flowed inline element is painted over, in window space at
/// `scale` (`RinchDocument::inline_element_rect`, which this measures for):
/// [`inline_element_host_rect`] carried through its host's painted transform.
fn inline_element_rect_with(
    tree: &NodeTree,
    span_id: RawNodeId,
    scale: f64,
    font_box: &mut dyn FnMut(&ComputedStyle) -> (f32, f32),
) -> Option<(f64, f64, f64, f64)> {
    let (host, rect) = inline_element_host_rect(tree, span_id, scale, font_box)?;
    Some(crate::paint::rect_from_painted_box(tree, host, scale, rect))
}

/// The host a flowed inline element's lines are placed in
/// ([`inline_host`]), and the element's rect in the host's border box at
/// `scale`: the union of its fragments, each its own font's ascent and
/// descent (`font_box`) around its line's baseline, grown by its padding and
/// border on the sides they close, less the host's scroll.
fn inline_element_host_rect(
    tree: &NodeTree,
    span_id: RawNodeId,
    scale: f64,
    font_box: &mut dyn FnMut(&ComputedStyle) -> (f32, f32),
) -> Option<(RawNodeId, (f64, f64, f64, f64))> {
    let span = tree.get(span_id)?;
    let root_id = span.ifc_root?;
    let inline = tree.get(root_id)?.text_layout.as_ref()?;
    let f = match inline.span_fragments.get(&span_id) {
        Some(cached) => (*cached)?,
        None => {
            let mut steps = 0;
            measure_span_fragments(tree, root_id, &[span_id], font_box, &mut steps)
                .remove(&span_id)
                .flatten()?
        }
    };
    let cs = &span.computed_style;
    // The border box: the padding box grown by the border (#1426).
    let border = |w: f32, s: crate::computed_style::BorderStyleValue| {
        use crate::computed_style::BorderStyleValue as S;
        if matches!(s, S::None | S::Hidden) {
            0.0
        } else {
            w.max(0.0)
        }
    };
    let bl = border(cs.border_left_width.to_px(), cs.border_left_style);
    let br = border(cs.border_right_width.to_px(), cs.border_right_style);
    let bt = border(cs.border_top_width.to_px(), cs.border_top_style);
    let bb = border(cs.border_bottom_width.to_px(), cs.border_bottom_style);
    let left = f.union_left.min(f.left - cs.padding_left.to_px() - bl);
    let right = f.union_right.max(f.right + cs.padding_right.to_px() + br);
    let top = f.top - cs.padding_top.to_px() - bt;
    let bottom = f.bottom + cs.padding_bottom.to_px() + bb;
    let (host, (ox, oy)) = inline_host(tree, root_id)?;
    let (sx, sy) = tree.get(host)?.scroll_offset;
    Some((
        host,
        (
            ((ox + left) as f64 - sx) * scale,
            ((oy + top) as f64 - sy) * scale,
            (right - left).max(0.0) as f64 * scale,
            (bottom - top).max(0.0) as f64 * scale,
        ),
    ))
}

/// [`RinchDocument::inline_element_rect`] from a shared borrow of the tree,
/// at `scale`: the box `paint::painted_border_box` answers for a flowed
/// inline element (#2257), and so the one `ClickContext` and the desktop
/// bounds signals carry. Its font boxes are read from
/// [`OutOfFlowState::inline_font_boxes`](crate::OutOfFlowState::inline_font_boxes), which shaping the element's lines filled;
/// one missing there (the lines were not shaped since the fonts changed) is
/// estimated from the font size. `None` when the element has no fragment
/// in the lines it holds now (see `inline_element_rect`).
pub(crate) fn inline_element_painted_rect(
    tree: &NodeTree,
    span_id: RawNodeId,
    scale: f64,
) -> Option<(f64, f64, f64, f64)> {
    let (host, rect) = inline_element_painted_host_rect(tree, span_id, scale)?;
    Some(crate::paint::rect_from_painted_box(tree, host, scale, rect))
}

/// [`inline_element_painted_rect`] before its host's transform: the host,
/// and the rect in the host's border box (`paint::PositionCache`, which
/// knows the host's place).
pub(crate) fn inline_element_painted_host_rect(
    tree: &NodeTree,
    span_id: RawNodeId,
    scale: f64,
) -> Option<(RawNodeId, (f64, f64, f64, f64))> {
    let mut font = |style: &ComputedStyle| {
        tree.out_of_flow
            .inline_font_boxes
            .get(tree.font_generation, style)
            .unwrap_or((style.font_size * 0.95, style.font_size * 0.25))
    };
    inline_element_host_rect(tree, span_id, scale, &mut font)
}

/// The ascent and descent of each font an inline element is set in
/// (`font_box`), per em, keyed by what decides its primary face: the
/// computed `font-family`, `font-weight` and `font-style`
/// (#2257). Filled where lines are shaped
/// (`RinchDocument::note_inline_font_boxes`), where the font context is at
/// hand, so an inline element's box can be measured where only the tree is
/// ([`inline_element_painted_rect`]). Keyed on the document's font
/// generation too: faces registered later can change a family's face.
#[derive(Debug, Default)]
pub(crate) struct InlineFontBoxes {
    state: std::cell::RefCell<InlineFontBoxesState>,
}

/// Weight, style, width, and the `font-size-adjust` with the font size it
/// applies to (`0` without one; [`InlineFontBoxes::key`]).
type FontBoxKey = (u32, crate::computed_style::FontStyleValue, u32, u64);

/// One family's recorded fonts: `(weight, style, width, adjustment)` and its
/// box per em.
type FamilyFontBoxes = Vec<(FontBoxKey, (f32, f32))>;

#[derive(Debug, Default)]
struct InlineFontBoxesState {
    generation: u64,
    /// By family, then by weight, style and width.
    by_family: HashMap<String, FamilyFontBoxes>,
}

impl InlineFontBoxes {
    fn key(style: &ComputedStyle) -> FontBoxKey {
        (
            style.font_weight.to_bits(),
            style.font_style,
            style.font_settings.width().ratio().to_bits(),
            Self::adjust_key(style),
        )
    }

    /// `0` without a `font-size-adjust`. With one, a hash of it, the
    /// optical sizing and variations it reads the aspect at, and the font
    /// size: the used size is not proportional to the computed one (the
    /// aspect is read at the used size's optical size, and the used size is
    /// rounded), so a box per em holds at that size only (#3700).
    fn adjust_key(style: &ComputedStyle) -> u64 {
        use std::hash::{Hash, Hasher};
        if style.font_settings.size_adjust().is_none() {
            return 0;
        }
        let mut h = std::collections::hash_map::DefaultHasher::new();
        style.font_settings.hash_into(&mut h);
        style.font_size.to_bits().hash(&mut h);
        h.finish() | 1
    }

    /// The font box of `style`'s font, if recorded in `generation`: the
    /// recorded box per em at its size, since a face's metrics scale with
    /// the size (so an animated `font-size` reads one entry).
    fn get(&self, generation: u64, style: &ComputedStyle) -> Option<(f32, f32)> {
        let state = self.state.borrow();
        if state.generation != generation {
            return None;
        }
        let key = Self::key(style);
        state
            .by_family
            .get(style.font_family.as_str())?
            .iter()
            .find(|(k, _)| *k == key)
            .map(|&(_, (a, d))| (a * style.font_size, d * style.font_size))
    }

    /// The font box of `style`'s font, measured with `measure` and recorded
    /// (per em) when it is not recorded in `generation`. At most one entry
    /// per family, weight, style and width.
    fn get_or_measure(
        &self,
        generation: u64,
        style: &ComputedStyle,
        measure: impl FnOnce() -> (f32, f32),
    ) -> (f32, f32) {
        if let Some(m) = self.get(generation, style) {
            return m;
        }
        let m = measure();
        let size = style.font_size;
        if !(size.is_finite() && size > 0.0) {
            return m;
        }
        let mut state = self.state.borrow_mut();
        if state.generation != generation {
            state.generation = generation;
            state.by_family.clear();
        }
        state
            .by_family
            .entry(style.font_family.clone())
            .or_default()
            .push((Self::key(style), (m.0 / size, m.1 / size)));
        m
    }
}

/// The ascent and descent of `style`'s **primary font** at its size (the
/// size its `font-size-adjust` gives it, #3700): the
/// face its stack resolves a Latin `x` to (as a text control's metrics are
/// read, `form_control::char_metrics`). `(0, 0)` when no face answers.
pub(super) fn font_box(
    font_cx: &mut parley::FontContext,
    layout_cx: &mut parley::LayoutContext<peniko::Brush>,
    style: &ComputedStyle,
) -> (f32, f32) {
    const PROBE: &str = "x";
    let family = crate::fonts::parley_text_family(font_cx, &style.font_family, PROBE);
    let mut builder = layout_cx.ranged_builder(font_cx, PROBE, 1.0, true);
    builder.push_default(parley::style::StyleProperty::FontSize(style.font_size));
    family.push_to(&mut builder);
    if (style.font_weight - 400.0).abs() > 1.0 {
        builder.push_default(parley::style::StyleProperty::FontWeight(
            parley::style::FontWeight::new(style.font_weight),
        ));
    }
    if style.font_style != crate::computed_style::FontStyleValue::Normal {
        builder.push_default(parley::style::StyleProperty::FontStyle(
            style.font_style.to_parley(),
        ));
    }
    // Matched on the width too (#3687).
    builder.push_default(parley::style::StyleProperty::FontWidth(
        style.font_settings.width(),
    ));
    // At the size the adjustment sets (#3700), which is found at the
    // optical sizing and the variations the text is drawn with.
    if let Some(adjust) = style.font_settings.size_adjust() {
        builder.push_default(parley::style::StyleProperty::FontSizeAdjust(Some(adjust)));
        builder.push_default(parley::style::StyleProperty::FontOpticalSizing(
            style.font_settings.optical_sizing(),
        ));
        builder.push_default(parley::style::StyleProperty::FontVariations(
            style.font_settings.parley_variations(),
        ));
    }
    let mut layout = builder.build(PROBE);
    layout.break_all_lines(None);
    layout
        .lines()
        .next()
        .and_then(|line| {
            line.items().find_map(|item| match item {
                parley::layout::PositionedLayoutItem::GlyphRun(run) => {
                    let m = run.run().font_metrics();
                    Some((m.ascent, m.descent))
                }
                _ => None,
            })
        })
        .unwrap_or((0.0, 0.0))
}

impl RinchDocument {
    /// The rect a flowed inline element (`<span>`, `<a>`, `<strong>`, which
    /// own no box of their own) is painted over: the union of its fragments
    /// in the lines of the inline formatting context that flows it — what
    /// `getBoundingClientRect()` answers for an inline (#1779). Each fragment
    /// is the element's own font's ascent and descent around the line's
    /// baseline and the extent of its content on the line, grown by the
    /// element's padding and border (which take room on the line, #1426) on
    /// the sides they close: the left of the first fragment and the right of
    /// the last, or for a right-to-left element the right of the first and
    /// the left of the last (#2616, as paint closes them);
    /// the union is pushed into window
    /// space through the host's painted transform, less the host's own
    /// scroll. Read from the measurement the lines keep when a positioned
    /// box hangs from the span (#631), else measured now, uncached.
    ///
    /// `None` when the element has no fragment in the lines it holds now: no
    /// lines yet, or a **split** inline (#513).
    pub(crate) fn inline_element_rect(
        &mut self,
        span_id: RawNodeId,
    ) -> Option<(f64, f64, f64, f64)> {
        let (font_cx, layout_cx) = (&mut self.font_cx, &mut self.layout_cx);
        let tree = &self.tree;
        let mut font = |style: &ComputedStyle| {
            tree.out_of_flow
                .inline_font_boxes
                .get_or_measure(tree.font_generation, style, || {
                    font_box(font_cx, layout_cx, style)
                })
        };
        inline_element_rect_with(tree, span_id, 1.0, &mut font)
    }

    /// Record in [`OutOfFlowState::inline_font_boxes`](crate::OutOfFlowState::inline_font_boxes) the font box of every inline
    /// element `inline` flows that it does not hold yet (#2257): what
    /// [`inline_element_painted_rect`] reads, from a shared borrow, to
    /// measure an element's fragments. Called where an IFC's lines are
    /// shaped. A lookup per inline element, and one probe shaped per font
    /// the document has not met.
    pub(crate) fn note_inline_font_boxes(
        tree: &NodeTree,
        font_cx: &mut parley::FontContext,
        layout_cx: &mut parley::LayoutContext<peniko::Brush>,
        inline: &crate::node::InlineLayout,
    ) {
        for &(id, _) in &inline.child_positions {
            let Some(node) = tree.get(id) else { continue };
            if !(node.is_element() && node.display_mode == crate::node::DisplayMode::Inline) {
                continue;
            }
            let style = &node.computed_style;
            tree.out_of_flow
                .inline_font_boxes
                .get_or_measure(tree.font_generation, style, || {
                    font_box(font_cx, layout_cx, style)
                });
        }
    }
}
