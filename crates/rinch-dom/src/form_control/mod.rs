//! The intrinsic content size of a line-sized control (#297, #1177): `<input>`,
//! `<textarea>`, and a blockified `<br>`.
//!
//! An `<input>` and a `<textarea>` hold their value in an **attribute**, not in
//! a child, so they are childless however much text they show and nothing in
//! the box tree gives them a height. (A textarea's text *child* is its default
//! value, and does not size it either — [`is_value_control`].) A browser sizes them from their own
//! metrics: one line box for a single-line `<input>`, `rows` line boxes for a
//! `<textarea>` (2 when `rows` is absent or invalid), plus padding and border.
//! Measured in Chrome 153 with `line-height: 20px; padding: 6px 10px; border:
//! 1px`: an `<input>` is 34px tall whether it is inline, a flex item or
//! `display: block`, and a two-row `<textarea>` 54px.
//!
//! rinch answers that through a Taffy **measure**, not a `min-height`
//! (`NodeContext::FormControl`), because the difference is observable: a
//! column-flex item's `min-height: 0` lets the control shrink below its
//! content (Chrome: 10px in a 10px column), and `min-height: auto` does not
//! (20px). A `min-height` written by rinch cannot tell the two apart. Taffy
//! adds the padding and border to what the measure answers, so the measure
//! answers the content box alone.
//!
//! **Width comes from `size` and `cols`** (#1177), as in Chrome: the primary
//! font's average character width (`avg`, the OS/2 `xAvgCharWidth` scaled to
//! the font size) times `size` (an `<input>`, default 20) or `cols` (a
//! `<textarea>`, default 20), plus, for an `<input>`, its widest glyph extent
//! less one average character and, for a `<textarea>`, a 15px scrollbar
//! gutter — at a device scale factor of 1, where Chrome's device-px arithmetic
//! and rinch's CSS-px arithmetic agree. See `form_control_content_width` for
//! the formula, the averages Chrome does not trust, and what it does not
//! model. A face registered after layout re-sizes the controls
//! (`RinchDocument::note_fonts_registered`). The measure answers it as the content-box width wherever the
//! width is intrinsic — inline, a flex-row item, inside an `inline-block` —
//! and an author `width` (or `max-width`) wins as for any box. A control's
//! value never sizes it. One difference is left: a `display: block` control
//! with an `auto` width keeps its intrinsic width in Chrome (248px at 16px
//! Inter); rinch now matches it (#1195): [`crate::replaced::is_unstretched_replaced`]
//! marks every line-sized control's Taffy style `item_is_replaced`, the same
//! flag an `<img>` carries, so a block container no longer stretches it
//! (CSS 2.1 §10.3.4).
//!
//! **Every other `<input>` type `input_width_factor` does not size has an
//! intrinsic width of its own in Chrome 153 too** (#1195):
//! `picker_input_content_width` sizes the date/time family and `file` from
//! a representative string shaped in the control's own font plus a small
//! font-size-only chrome term (an icon this crate does not paint; review of
//! #1302 — the font-family blindness a pure font-size fit had), and
//! `button_label_content_width` sizes `submit`/`reset`/`button` to their
//! label text the same way. Both cache their shaped width on the node
//! (`cached_label_width`), the way `cached_char_metrics` already does
//! for the `size`/`cols` path, so a restyle that moves neither the label nor
//! the font reshapes nothing. `checkbox`, `radio`, `range`, `color`, `image`
//! and `hidden` are not line-sized controls at all
//! (`form_control_content_height` excludes them). A `range` has a measure of
//! its own since #3738: a fixed 129x16 content box, Chrome 159's
//! ([`range_track::range_content_size`]), carried in the same
//! [`NodeContext::FormControl`] context, with its baseline at its border-box
//! bottom (`ifc::atomic_inline_baseline`). The other five's own intrinsic
//! sizes (13x13, 27, the image's) stay unmodelled.

mod content_sizing;
mod device_lines;
mod displayed;
mod line;
mod primary_font;
pub mod range_track;
mod scroll;
pub mod step;
mod text_geometry;
mod value;
mod width;

pub use device_lines::{DeviceLines, line_index_at};
pub(crate) use device_lines::{
    FieldLines, break_at_field_lines, field_lines, field_text_key, keep_field_lines,
};
pub(crate) use displayed::{Displayed, displayed};
pub use scroll::*;
pub use text_geometry::*;
pub use value::*;
pub use width::*;

pub(crate) use primary_font::CharMetrics;
use primary_font::cached_char_metrics;

pub(crate) use line::{control_line_px, field_line_height, field_line_px};

use crate::computed_style::{ComputedStyle, OverflowValue, effective_font_size};
use crate::node::RawNodeId;
use crate::node::{ContentSizing, FormControlMeasure, Node, NodeContext, NodeTree};
use content_sizing::{content_sized_measure, content_sizing};

/// How many lines a line-sized control's content box holds.
enum LineSized {
    /// `rows` lines (a `<textarea>`; 1 for an `<input>` or a `<br>`).
    Rows(f32),
    /// A closed `<select>`: one line of its label plus its inner box's 1px
    /// above and below (#1098, #1129; `select::SELECT_INNER_BLOCK`).
    Select,
    /// A date/time-family `<input>`: its line inside its edit box, at least
    /// as tall as its picker indicator ([`picker_content_height`], #3791).
    Picker(PickerFloor),
}

/// What keeps a date/time-family `<input>` from getting shorter than its
/// picker indicator (#3791): `em × font-size + px`.
#[derive(Clone, Copy)]
struct PickerFloor {
    em: f32,
    px: f32,
}

/// Space above and below a date/time `<input>`'s line inside its content
/// box, CSS px: the date-time edit box's own 1px (#3791).
const PICKER_INNER_BLOCK: f32 = 1.0;

/// A date/time-family `<input>`'s content-box height (#3791): its line (the
/// control's own `line-height`, `line`) plus [`PICKER_INNER_BLOCK`] above
/// and below, and never less than its picker indicator (`floor`). Such a
/// field has no inner editor, so a text field's line held at `normal`
/// (#3779, [`line::holds_normal_line`]) does not apply to it. Chrome 159,
/// `padding: 0; border: 0`, at 20px Inter: a date input is 24 at
/// `line-height: 10px`, `20px`, `21px` and `0`, 26 at `24px` and at
/// `normal` (a 24px line), 42 at `40px`; the floor is `1em + 4px` in every
/// face (14 at 10px, 44 at 40px). A `time` input's is `1.05em + 6px` (27 at
/// 20px, 16.5 at 10px).
fn picker_content_height(node: &Node, line: f32, floor: PickerFloor) -> f32 {
    let floor = floor.em * node.computed_style.font_size + floor.px;
    (line + 2.0 * PICKER_INNER_BLOCK).max(floor)
}

/// Whether `node` is a line-sized control: one [`form_control_content_height`]
/// answers for.
pub(crate) fn is_line_sized_control(node: &Node) -> bool {
    line_sized(node).is_some()
}

/// The content-box height the control at `node` is owed, its lines `line`
/// tall ([`control_line_px`], #3720), or `None` when it is not a line-sized
/// control.
///
/// - `<textarea>`: `rows` lines, 2 when `rows` is absent or below 1. (`rows` is
///   read by HTML's rules for parsing non-negative integers — #1153.) Then
///   clamped to its line bounds ([`line_bounds`], #3264).
/// - `<input>`: one line for **every** type but `checkbox`, `radio`, `range`,
///   `color`, `image` and `hidden`. That is HTML's rule read from the other
///   end: an absent or invalid `type` is the Text state, and the date/time
///   family, the button types and `file` all lay out one line in Chrome 153
///   (20–22px at `line-height: 20px`). The six excluded types have intrinsic
///   sizes of their own (13x13, 16, 27, the image's) that this does not model.
///   The date/time family's line is 1px inside its content box above and
///   below, and its box no shorter than its picker indicator
///   ([`picker_content_height`], #3791). `type` is ASCII case-insensitive.
/// - `<br>`: one line. An in-flow `<br>` is IFC content and never reaches a
///   Taffy measure; one that is blockified — a flex item, `display: block` — is
///   a line tall in Chrome 153, which the removed empty-block floor used to
///   give it (#296).
pub(crate) fn form_control_content_height(node: &Node, line: f32) -> Option<f32> {
    let rows = match line_sized(node)? {
        LineSized::Rows(rows) => rows,
        LineSized::Select => return Some(line + 2.0 * crate::select::SELECT_INNER_BLOCK),
        LineSized::Picker(floor) => return Some(picker_content_height(node, line, floor)),
    };
    let (min, max) = line_bounds(node);
    Some(rinch_core::dom::line_bounds::clamp_to_lines(
        rows * line,
        line,
        min,
        max,
    ))
}

/// What sizes `node` in lines, or `None` when it is not a line-sized control
/// (see [`form_control_content_height`]).
fn line_sized(node: &Node) -> Option<LineSized> {
    let rows = match node.tag()? {
        // HTML's rules for parsing non-negative integers, and 2 unless that
        // gives more than zero (#1153). A float parse took `"1e1"` as 10 rows
        // and `"inf"` / `"1e30"` as infinite / NaN, which made every box laid
        // out after the textarea NaN.
        "textarea" => node
            .attributes()
            .get("rows")
            .and_then(rinch_core::dom::parse_html_non_negative_integer)
            .filter(|&r| r > 0)
            .map_or(2.0, |r| r as f32),
        "input" => {
            let kind = node
                .attributes()
                .get("type")
                .map(|t| t.trim().to_ascii_lowercase());
            match kind.as_deref() {
                Some("checkbox" | "radio" | "range" | "color" | "image" | "hidden") => {
                    return None;
                }
                Some("date" | "month" | "week" | "datetime-local") => {
                    return Some(LineSized::Picker(PickerFloor { em: 1.0, px: 4.0 }));
                }
                Some("time") => {
                    return Some(LineSized::Picker(PickerFloor { em: 1.05, px: 6.0 }));
                }
                _ => 1.0,
            }
        }
        "br" => 1.0,
        "select" => return Some(LineSized::Select),
        _ => return None,
    };
    Some(LineSized::Rows(rows))
}

/// A `<textarea>`'s floor and cap in lines (#3264,
/// [`rinch_core::dom::line_bounds`]): `(None, None)` for any other element.
/// They bound the content height, so the box around them is the control's
/// own padding and border under its own `box-sizing`, and an app's
/// `min-height`/`max-height` clamp the result as they clamp any box's.
pub(crate) fn line_bounds(node: &Node) -> (Option<u32>, Option<u32>) {
    use rinch_core::dom::line_bounds::{MAX_LINES_ATTR, MIN_LINES_ATTR, parse_line_bound};
    if node.tag() != Some("textarea") {
        return (None, None);
    }
    let attrs = node.attributes();
    let read = |name| attrs.get(name).and_then(parse_line_bound);
    (read(MIN_LINES_ATTR), read(MAX_LINES_ATTR))
}

/// Fold a `<textarea>`'s line bounds into its own `min-height`/`max-height`
/// (#3264), as rinch-web writes them in a browser: the floor's box is the
/// larger of the author's `min-height` and the floor's lines with the
/// control's own padding and border under its own `box-sizing`, and the
/// cap's the smaller of the author's `max-height` and the cap's. The measure
/// clamps the content height to the same lines ([`line_bounds`]), so the two
/// agree wherever the height is the content's; this is what still bounds a
/// height that is not — an author `height`, a flex item's stretch — as the
/// inline `min-height`/`max-height` bound it in a browser. The lines are the
/// control's own ([`control_line_px`] under `style`, #3720), so at
/// `line-height: normal` its font's.
///
/// An author value it cannot take a `max`/`min` with here — a percentage or a
/// mixed `calc()`, whose basis is not known until layout — is left as it is,
/// as is the box's when its vertical padding is one: the content height is
/// still bounded by the measure.
pub(crate) fn apply_line_bounds(node: &Node, style: &mut ComputedStyle) {
    use crate::computed_style::{DimensionValue, LengthPercentageValue};
    let (min, max) = line_bounds(node);
    if min.is_none() && max.is_none() {
        return;
    }
    let px = |v: LengthPercentageValue| match v {
        LengthPercentageValue::Zero => Some(0.0),
        LengthPercentageValue::Length(l) => Some(l.max(0.0)),
        _ => None,
    };
    // What the box adds around the lines under its `box-sizing`.
    let frame = if style.box_sizing_border_box {
        match (
            px(style.padding_top),
            px(style.padding_bottom),
            px(style.border_top_width),
            px(style.border_bottom_width),
        ) {
            (Some(a), Some(b), Some(c), Some(d)) => a + b + c + d,
            _ => return,
        }
    } else {
        0.0
    };
    let line = control_line_px(style);
    let bound = |lines: u32| lines as f32 * line + frame;
    // The cap first, the floor over it: the floor wins, as `min-height` wins
    // over `max-height`.
    if let Some(cap) = max.map(bound) {
        match style.max_height {
            DimensionValue::Auto => style.max_height = DimensionValue::Length(cap),
            DimensionValue::Length(a) => style.max_height = DimensionValue::Length(a.min(cap)),
            _ => {}
        }
    }
    if let Some(floor) = min.map(bound) {
        match style.min_height {
            DimensionValue::Auto => style.min_height = DimensionValue::Length(floor),
            DimensionValue::Length(a) => style.min_height = DimensionValue::Length(a.max(floor)),
            _ => {}
        }
    }
}

/// Make the Taffy measure context of `node_id` say what
/// [`form_control_content_height`] says, and answer whether it had to change
/// (the caller then owes a layout: `set_node_context` has already marked the
/// Taffy node dirty).
///
/// Called wherever a node's computed style is (re)written — the cascade and
/// the two animation ticks — because the line height is part of the answer and
/// is not a Taffy property: a `line-height` or `font-size` change moves no
/// Taffy style, so nothing else would dirty the node. `value`/`rows`/`cols`/
/// `size`/`type` feed the measure too but match no selector, so an attribute
/// write that only changed one of them needs `note_attribute_change` to
/// force a restyle of just this node (`mark_restyle`) — see the `(tag, name)`
/// match in `style_resolution/attribute_invalidation.rs` (#1306; `rows`/`cols`/`type`/
/// `size` were already in that match, `value` was the gap). A
/// `field-sizing: content` `<textarea>`'s value, children and placeholder
/// are re-read without a restyle, by
/// `RinchDocument::resync_content_sized_textareas` (#3203).
pub(crate) fn sync_form_control_measure(
    tree: &mut NodeTree,
    font_cx: &mut parley::FontContext,
    layout_cx: &mut parley::LayoutContext<peniko::Brush>,
    node_id: RawNodeId,
) -> bool {
    let Some(node) = tree.nodes.get(node_id) else {
        return false;
    };
    let Some(taffy_id) = tree.taffy.taffy_of_node(node.id) else {
        return false;
    };
    let have = match tree.taffy.get_node_context(taffy_id) {
        Some(NodeContext::FormControl(m)) => Some(&**m),
        // A context this module did not write is never overwritten: an IFC
        // root's `InlineRoot`, or a text leaf's. A control whose children form
        // an inline formatting context is not one of those — the IFC pass
        // leaves it hollow, carrying the `FormControl` context this function
        // compares against (#1159) — so its `rows`, line height and `type` are
        // tracked here like a childless control's.
        Some(NodeContext::InlineRoot(_)) | Some(NodeContext::Text(_)) => return false,
        _ => None,
    };
    let had = have.is_some();
    let want = control_measure(
        &tree.nodes,
        node_id,
        have.and_then(|m| m.content_sizing),
        font_cx,
        layout_cx,
        tree.font_generation,
        &tree.perf,
    );
    if want.as_ref() == have {
        return false;
    }
    match want {
        Some(m) => {
            let _ = tree
                .taffy
                .set_node_context(taffy_id, Some(NodeContext::FormControl(Box::new(m))));
        }
        // A control that stopped being one (its `type` became `checkbox`):
        // take back only the context this module wrote, leaving the plain
        // element's.
        None if had => {
            let _ = tree
                .taffy
                .set_node_context(taffy_id, Some(NodeContext::Element(node_id)));
        }
        None => return false,
    }
    true
}

/// The measure answer for [`NodeContext::FormControl`] `m`, shared by the
/// root compute and the atomic-inline sizer. A control sized by `rows`/`cols`
/// (or `size`) answers the same for every available space: its min-content
/// width is its max-content width, so an `<input>` in a container narrower
/// than it overflows rather than shrinks (Chrome 153: 248px in a 50px div).
/// A `field-sizing: content` `<textarea>` is sized by its text at the width
/// it is given ([`content_sized_measure`], #3203).
pub(crate) fn measure(
    m: &FormControlMeasure,
    known: taffy::Size<Option<f32>>,
    available: taffy::Size<taffy::AvailableSpace>,
    nodes: &crate::node_slab::NodeSlab,
    font_cx: &mut parley::FontContext,
    layout_cx: &mut parley::LayoutContext<peniko::Brush>,
    perf: &crate::perf::PerfCounters,
) -> taffy::Size<f32> {
    if let Some(sizing) = &m.content_sizing {
        return content_sized_measure(
            nodes,
            m.node,
            sizing,
            m.content_height,
            known,
            available,
            font_cx,
            layout_cx,
            perf,
        );
    }
    taffy::Size {
        width: known.width.unwrap_or(m.content_width),
        height: known.height.unwrap_or(m.content_height),
    }
}

/// Whether `node` is an `<input>` or a `<textarea>`: an element whose children
/// are not content (#1159).
///
/// A browser renders neither element's children. A `<textarea>`'s direct text
/// children are its **default value** ([`control_value`]); an `<input>` has no
/// content model and its children are ignored. Measured in Chrome 153: a
/// textarea holding "hello world foo" as a child is the size of an empty one
/// and draws the text once, as its value; an `<input>` with a text child draws
/// nothing. So when such a control's children form an inline formatting
/// context, the IFC pass leaves it **hollow**: its Taffy node carries
/// [`NodeContext::FormControl`] (or no context) instead of `InlineRoot`, so it
/// is measured exactly as a childless control is, and `build_ifc_layouts`
/// shapes no text for it, so nothing lays its children out or paints them.
/// `paint_input_value` draws the value. An **element** child of either is
/// `display: none !important` by the UA sheet and the control is a hollow root
/// whatever its children are, so a block, atomic-inline or out-of-flow child
/// is not laid out or painted either (#1178).
pub fn is_value_control(node: &Node) -> bool {
    matches!(node.tag(), Some("input" | "textarea"))
}

/// The Taffy context a hollow control root carries in place of `InlineRoot`
/// ([`is_value_control`]): what [`sync_form_control_measure`] gives a
/// childless one. `have` is the context it carries now.
pub(crate) fn hollow_control_context(
    nodes: &crate::node_slab::NodeSlab,
    node_id: RawNodeId,
    have: Option<&NodeContext>,
    font_cx: &mut parley::FontContext,
    layout_cx: &mut parley::LayoutContext<peniko::Brush>,
    font_generation: u64,
    perf: &crate::perf::PerfCounters,
) -> Option<NodeContext> {
    let had = match have {
        Some(NodeContext::FormControl(m)) => m.content_sizing,
        _ => None,
    };
    control_measure(
        nodes,
        node_id,
        had,
        font_cx,
        layout_cx,
        font_generation,
        perf,
    )
    .map(|m| NodeContext::FormControl(Box::new(m)))
}

/// The measure the control at `node_id` is owed, or `None` when it is
/// neither a line-sized control ([`form_control_content_height`]) nor a
/// range input, whose content box is a fixed 129x16
/// ([`range_track::range_content_size`], #3738). The width needs the
/// node's primary font, which is looked up only for a control, and cached on
/// the node. A `field-sizing: content` `<textarea>` is measured from its
/// text ([`content_sizing()`]); `had` is what it was measured from before,
/// reused while its text and font are unchanged.
fn control_measure(
    nodes: &crate::node_slab::NodeSlab,
    node_id: RawNodeId,
    had: Option<ContentSizing>,
    font_cx: &mut parley::FontContext,
    layout_cx: &mut parley::LayoutContext<peniko::Brush>,
    font_generation: u64,
    perf: &crate::perf::PerfCounters,
) -> Option<FormControlMeasure> {
    let node = nodes.get(node_id)?;
    if let Some((width, height)) = range_track::range_content_size(node) {
        return Some(FormControlMeasure {
            node: node_id,
            content_width: width,
            content_height: height,
            content_sizing: None,
        });
    }
    if !is_line_sized_control(node) {
        return None;
    }
    // A single-line `<input>` stands on its primary font's baseline
    // (`input_baseline`, #663), read from these metrics: read them for every
    // one, not only the ones whose width is counted in its characters (a
    // date, file or button `<input>` is not).
    if text_geometry::is_single_line(node) {
        cached_char_metrics(node, font_cx, layout_cx, font_generation, perf);
    }
    // A text field's line is held at `normal` under a `line-height` no
    // taller than its font (#3779).
    let line = field_line_px(node);
    let height = form_control_content_height(node, line)?;
    if let Some(sizing) = content_sizing(
        nodes,
        node_id,
        had,
        font_cx,
        layout_cx,
        font_generation,
        perf,
    ) {
        // Not `rows` lines: `rows` does not size it, so a `rows` write (an
        // autosizing component's fallback) owes no layout. Its height is
        // shaped at the width it is measured at, by `measure`.
        return Some(FormControlMeasure {
            node: node_id,
            content_width: sizing.max_width,
            content_height: line,
            content_sizing: Some(sizing),
        });
    }
    let width = form_control_content_width_any(node, font_cx, layout_cx, font_generation, perf);
    Some(FormControlMeasure {
        node: node_id,
        content_width: width,
        content_height: height,
        content_sizing: None,
    })
}
