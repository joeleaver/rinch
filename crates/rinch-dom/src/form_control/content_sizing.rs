//! A `<textarea>` under `field-sizing: content` (#3203): sized by its text,
//! as Chrome sizes it, instead of by `rows` and `cols`.
//!
//! What Chrome 158 does, measured (16px font, `line-height: 20px`, `padding:
//! 5px 7px`, 1px border, `box-sizing: content-box`):
//!
//! - **Height** is the value's lines as laid out — wrapped lines included —
//!   times the line height, at least one line; `rows` is ignored. Empty: 32px
//!   (one line); three `\n` lines at `width: 400px`: 72; a paragraph wrapping
//!   to three lines at `width: 337px`: 72. `min-height`/`max-height` clamp it
//!   as any box's, and past `max-height` the text scrolls inside.
//! - **Width**, where it is `auto`, is the text's own width — its widest line
//!   unwrapped — up to the room it is given (it then wraps there), and no less
//!   than its widest unbreakable run; `cols` is ignored and no scrollbar
//!   gutter is reserved. Empty, it is 1px (the caret's).
//! - An empty value is sized by its **placeholder** instead.
//!
//! **rinch's own:** the lines are then clamped to the control's line bounds
//! (`data-rinch-min-lines`/`data-rinch-max-lines`, #3264,
//! [`rinch_core::dom::line_bounds`]), which `Textarea`'s `min_rows` and
//! `max_rows` write. They bound the content height as Chrome's one-line
//! floor does, so the box adds the control's real padding and border under
//! its own `box-sizing`, and an app's `min-height`/`max-height` still clamp
//! it. Past the cap the text scrolls inside.
//!
//! So the measure ([`content_sized_measure`]) shapes the text at the width it
//! is measured at — the known width, or the auto width picked from the text's
//! min- and max-content widths — and answers that layout's height, so the box
//! follows width changes: a narrower box wraps more lines. The text is
//! shaped with the one builder paint, the caret and the scroll extent use
//! ([`field_text_layout_at`]), so the measured lines are the drawn lines.
//!
//! **Not Chrome's:** the auto width is rounded up to a whole pixel (Chrome
//! keeps 1/64 px), so that a box whose padding and border are whole pixels is
//! laid out at exactly the width its text was measured at: layout rounds box
//! edges to pixels, and a column a fraction narrower than the text would
//! break its last word onto a line of its own (a `<textarea>`'s UA
//! `overflow-wrap: break-word` even breaks a lone word). An IME composition
//! does not size the box until it is committed.
//!
//! **Invalidation.** The measure is the control's Taffy context
//! ([`FormControlMeasure::content_sizing`], keyed on a hash of the text and
//! of everything it is shaped with), re-derived wherever the computed style
//! is (`sync_form_control_measure`), and — since a value write, a text-child
//! write or a `placeholder` write restyles nothing — at the start of each
//! layout for every textarea whose value or text child was written
//! ([`crate::RinchDocument::resync_content_sized_textareas`], from the queue
//! the scroll extent already keeps, `Invalidation::textarea_extent_dirty`).
//! A changed key replaces the context, which dirties the node, and the
//! layout runs.

use super::*;
use crate::node::ContentSizing;
use crate::node_slab::NodeSlab;

/// How many widths a content-sized textarea keeps its height at
/// (`FormCaches::content_sized_heights`): the few one layout measures it at
/// (min-content, max-content, the room).
const KEPT_HEIGHTS: usize = 6;

/// The text a content-sized `<textarea>` is sized by: its value, or its
/// `placeholder` while the value is empty (Chrome 158).
fn sizing_text<'a>(nodes: &'a NodeSlab, node_id: RawNodeId) -> std::borrow::Cow<'a, str> {
    let value = control_value(nodes, node_id).unwrap_or_default();
    if !value.is_empty() {
        return value;
    }
    nodes
        .get(node_id)
        .and_then(|n| n.attributes().get("placeholder"))
        .map_or(value, std::borrow::Cow::Borrowed)
}

/// What the `<textarea>` at `node_id` is sized from under `field-sizing:
/// content`, or `None` when it is not one (another element, or `fixed`).
/// `had` is what it was sized from before: kept, shaping nothing, while the
/// key is unchanged.
pub(super) fn content_sizing(
    nodes: &NodeSlab,
    node_id: RawNodeId,
    had: Option<ContentSizing>,
    font_cx: &mut parley::FontContext,
    layout_cx: &mut parley::LayoutContext<peniko::Brush>,
    font_generation: u64,
    perf: &crate::perf::PerfCounters,
) -> Option<ContentSizing> {
    use std::hash::{Hash, Hasher};
    let node = nodes.get(node_id)?;
    if node.tag() != Some("textarea") || !node.computed_style.field_sizing_content {
        return None;
    }
    let text = sizing_text(nodes, node_id);
    let style = &node.computed_style;
    let (min_lines, max_lines) = super::line_bounds(node);
    let mut h = std::collections::hash_map::DefaultHasher::new();
    font_generation.hash(&mut h);
    text.hash(&mut h);
    (min_lines, max_lines).hash(&mut h);
    // Everything `field_text_layout_at` reads (#320, #2939).
    style.hash_text_layout_inputs(&mut h);
    (field_base_direction(node) as u8).hash(&mut h);
    (style.text_align as u8).hash(&mut h);
    let key = h.finish();
    if let Some(had) = had.filter(|had| had.key == key) {
        return Some(had);
    }
    if text.is_empty() {
        // Chrome 158: an empty textarea with no placeholder is the caret's
        // 1px wide.
        return Some(ContentSizing {
            key,
            min_width: 1.0,
            max_width: 1.0,
            min_lines,
            max_lines,
        });
    }
    perf.bump(crate::perf::Counter::ShapeContentSizedField);
    let layout = field_text_layout_at(node, &text, 1.0, None, None, font_cx, layout_cx);
    let widths = layout.calculate_content_widths();
    // Trailing spaces count where they are preserved (`pre-wrap`, the UA
    // default): Chrome 158 sizes `"abc   "` to the width of all six.
    let max = widths.max.max(layout.full_width());
    Some(ContentSizing {
        key,
        min_width: widths.min.min(max).ceil(),
        max_width: max.ceil(),
        min_lines,
        max_lines,
    })
}

/// The content-box height of content-sized `node` whose text is broken at
/// `width`: its lines' height, at least one `line` ([`super::control_line_px`],
/// #3720). Kept on the node per width
/// under `sizing.key`, so a layout's repeated measures shape once.
#[allow(clippy::too_many_arguments)] // The measure closure's inputs, passed through.
fn content_sized_height(
    node: &Node,
    sizing: &ContentSizing,
    width: f32,
    line: f32,
    nodes: &NodeSlab,
    font_cx: &mut parley::FontContext,
    layout_cx: &mut parley::LayoutContext<peniko::Brush>,
    perf: &crate::perf::PerfCounters,
) -> f32 {
    let text = sizing_text(nodes, node.id);
    if text.is_empty() {
        return line;
    }
    let caches = node.form_caches_or_init();
    let mut kept = caches.content_sized_heights.borrow_mut();
    if !matches!(&*kept, Some((k, _)) if *k == sizing.key) {
        *kept = Some((sizing.key, Vec::new()));
    }
    let heights = &mut kept.as_mut().expect("set above").1;
    if let Some(&(_, h)) = heights.iter().find(|(w, _)| *w == width.to_bits()) {
        return h;
    }
    perf.bump(crate::perf::Counter::ShapeContentSizedField);
    let layout = field_text_layout_at(node, &text, 1.0, None, Some(width), font_cx, layout_cx);
    let h = layout.height().max(line);
    if heights.len() == KEPT_HEIGHTS {
        heights.remove(0);
    }
    heights.push((width.to_bits(), h));
    h
}

/// The measure answer of content-sized textarea `node_id` (see the module
/// docs): its content width is the one it is given, or — `auto` — its
/// text's max-content width within the room, no less than its min-content
/// width; its height is its text's at that width.
///
/// Taffy hands a leaf's measure its **border-box** known size and its
/// **content-box** available space (`compute_leaf_layout`: a known width is
/// turned into the available width less padding, border and scrollbar
/// gutter). So the text is broken at the available width whenever the width
/// is known — the column it is drawn in — never at the known width itself,
/// which would be the padding and border too wide and wrap too few lines.
/// A known size is answered as is: Taffy uses it and ignores the measure.
/// `line` is the control's line ([`super::control_line_px`], #3720), which
/// the measure context carries as its content height.
#[allow(clippy::too_many_arguments)] // The measure closure's inputs, passed through.
pub(super) fn content_sized_measure(
    nodes: &NodeSlab,
    node_id: RawNodeId,
    sizing: &ContentSizing,
    line: f32,
    known: taffy::Size<Option<f32>>,
    available: taffy::Size<taffy::AvailableSpace>,
    font_cx: &mut parley::FontContext,
    layout_cx: &mut parley::LayoutContext<peniko::Brush>,
    perf: &crate::perf::PerfCounters,
) -> taffy::Size<f32> {
    let column = match (known.width, available.width) {
        (Some(_), taffy::AvailableSpace::Definite(column)) => column.max(0.0),
        (_, taffy::AvailableSpace::Definite(room)) => {
            sizing.max_width.min(room.max(0.0)).max(sizing.min_width)
        }
        (_, taffy::AvailableSpace::MaxContent) => sizing.max_width,
        (_, taffy::AvailableSpace::MinContent) => sizing.min_width,
    };
    let height = match (known.height, nodes.get(node_id)) {
        (Some(h), _) => h,
        (None, Some(node)) => rinch_core::dom::line_bounds::clamp_to_lines(
            content_sized_height(node, sizing, column, line, nodes, font_cx, layout_cx, perf),
            line,
            sizing.min_lines,
            sizing.max_lines,
        ),
        (None, None) => 0.0,
    };
    taffy::Size {
        width: known.width.unwrap_or(column),
        height,
    }
}

impl crate::RinchDocument {
    /// Re-derive the measure of every `field-sizing: content` `<textarea>`
    /// whose value, text child or placeholder was written since the last
    /// resolve (`Invalidation::textarea_extent_dirty`), and owe a layout for
    /// each whose text now measures differently (#3203). Those writes
    /// restyle nothing, so the cascade's own re-sync does not see them.
    /// Called before the resolve decides whether to lay out; the queue is
    /// left for the scroll extent's refresh.
    pub(crate) fn resync_content_sized_textareas(&mut self) {
        if self.tree.invalidation.textarea_extent_dirty.is_empty() {
            return;
        }
        let ids: Vec<RawNodeId> = self
            .tree
            .invalidation
            .textarea_extent_dirty
            .iter()
            .copied()
            .filter(|&id| {
                self.tree
                    .nodes
                    .get(id)
                    .is_some_and(|n| n.computed_style.field_sizing_content)
            })
            .collect();
        for id in ids {
            if sync_form_control_measure(&mut self.tree, &mut self.font_cx, &mut self.layout_cx, id)
            {
                self.tree.invalidation.layout_dirty = true;
                self.mark_atomic_inline_dirty(id);
            }
        }
    }
}
