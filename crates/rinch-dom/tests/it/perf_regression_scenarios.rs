//! Performance regression scenarios on a bare `RinchDocument`: one per
//! **increment site** of the counters that have more than one (#879).
//!
//! `perf_counter_baselines/` pins each counter on the paths that matter for
//! responsiveness, and its positive control checks that every counter fires
//! *somewhere*. That is per-counter, not per-site: `shape_paint` is bumped at
//! three sites, and deleting the `<select>` label's increment survived the
//! whole suite, because the other two still fired. Each scenario here is a
//! document holding **only** the thing that reaches one site, so the frame's
//! exact value of that counter comes from that site alone, and deleting its
//! increment fails exactly one scenario.
//!
//! | counter | site | scenario |
//! |---|---|---|
//! | `shape_paint` | `paint/select.rs` (closed `<select>` label) | [`a_select_label_is_shaped_by_paint`] |
//! | `shape_select_label` | `select.rs` `widest_select_label` (an auto-width select's size) | [`an_auto_width_select_shapes_its_labels_only_when_they_change`] |
//! | `shape_select_label` | the same, after a label edited inside an option's wrapper or through its `label` attribute (#1128) | [`an_option_label_edited_through_a_wrapper_or_its_label_attribute_reshapes_once`] |
//! | `shape_form_control_metrics` | `form_control.rs` `cached_char_metrics` (a text control's intrinsic width, #1177) | [`a_text_control_finds_its_font_only_when_the_font_changes`] |
//! | `shape_form_control_label` | `form_control.rs` `cached_label_width` (a button label or picker representative string, #1195, review of #1302) | [`a_form_control_label_is_shaped_only_when_the_font_changes`] |
//! | `shape_paint` | `paint/contenteditable.rs` (`<input>` value) | [`an_input_value_is_shaped_by_paint`] |
//! | `shape_paint` | `paint/mod.rs` (text with no cached layout) | [`a_text_leaf_with_no_cached_layout_is_shaped_by_paint`] — constructed: since #904 a text leaf keeps the layout its measure shaped, in either compute |
//! | `ellipsis_builds` | `ifc/`, IFC root | [`an_ifc_root_ellipsis`] |
//! | `ellipsis_shapes` | `ifc/`, the "…" of the paint-time cut (#1100) | [`a_pre_block_ellipsis_cuts_every_line_without_shaping`], [`a_rich_nowrap_root_ellipsis_shapes_only_the_ellipsis`] |
//! | `ellipsis_builds` | `ifc/`, text leaf — **deleted in #982** | none: [`a_text_leaf_ellipsis`] pins that a flex container's own text builds none, and [`a_contents_wrapped_flex_item_ellipsis`], the last route to the site until #998, now reaches the IFC-root one |
//! | `shape_atomic_inline` | `ifc/`, `NodeContext::InlineRoot` | [`an_inline_block_holding_an_ifc`] |
//! | `shape_atomic_inline` | `ifc/`, `NodeContext::Text` | [`an_inline_flex_holding_a_text_leaf`] |
//! | `pseudo_element_passes` | `resolve.rs`, `::before` | [`only_before_rules`] |
//! | `pseudo_element_passes` | `resolve.rs`, `::after` | [`only_after_rules`] |
//! | `inset_shadow_mask_px` | `paint/borders.rs`, blurred inset shadow (full repaint: cropped to the window) | [`a_blurred_inset_shadow_builds_its_visible_area`] |
//! | `inset_shadow_mask_px` | the same, partial repaint (cropped to the damage) | [`a_partial_repaint_builds_only_the_damaged_part_of_an_inset_shadow`] |
//! | `text_shadow_masks_rasterised` | `paint/text_shadow.rs`, a blurred text-shadow's first paint | [`a_blurred_text_shadow_is_rasterised_once`] |
//! | `ifc_hang_passes`, `ifc_hang_lines` | `ifc/paint_layouts.rs` `build_ifc_layouts` (the paint layout) and `layout_engine/taffy_compute.rs` (the root compute's measure) | [`a_padded_span_at_a_soft_wrap_pays_one_pass_per_layout`] — 1 from each site; [`a_double_spaced_pre_wrap_paragraph_pays_no_pass`] (0 since parley 0.12, 40 lines from each site before) |
//! | `ifc_hang_passes`, `ifc_hang_lines` | `ifc/`, `NodeContext::InlineRoot` (an atomic inline's measure) | [`an_inline_block_with_a_padded_span_at_a_soft_wrap_pays_one_pass`]; [`an_inline_block_wrapping_at_double_spaces_pays_no_pass`] (0 since parley 0.12) |
//! | `ifc_hang_passes`, `ifc_hang_lines` | `ifc/`, a paragraph with seams (atomic inlines and an element that does not wrap, #1238) | [`a_paragraph_with_seams_pays_one_hang_pass_per_layout`] (passes; its `ifc_hang_lines` is 0 since #2353, when the CSS line came to end where parley's does) |
//! | `ifc_hang_passes`, `ifc_css_line_scans` | `ifc/`, a paragraph with a `pre` element's spaces (#1243) | [`a_pre_wrap_paragraph_with_pre_spaces_scans_only_lines_near_them`], [`pre_spaces_nothing_wrapping_touches_pay_no_pass`] (0) |
//! | `ifc_css_line_scans` | `ifc/line_break.rs` `hang_pass`, a paragraph with seams or edge boxes | [`a_paragraph_with_seams_pays_one_hang_pass_per_layout`], [`a_text_edit_in_a_paragraph_of_pills_walks_each_pill_s_lines_once`] |
//! | `ifc_unglue_rebreaks` | `ifc/paint_layouts.rs` `build_ifc_layouts` and `layout_engine/taffy_compute.rs`'s measure (an IFC root) | [`an_nbsp_glued_chain_pays_no_rebreak`] (0): since parley 0.12 an NBSP does not hang, and no shape in the suite reaches the site (an instrumented run over the NBSP, line-separator and #1238 suites never did) |
//! | `ifc_unglue_rebreaks` | `ifc/` `NodeContext::Text` and `layout_engine/taffy_compute.rs`'s leaf measure (`shape_text_leaf`) | [`an_nbsp_glued_chain_in_a_flex_items_own_text_pays_no_rebreak`] (0, as above) |
//! | `ifc_phantom_rebreaks` | `ifc/paint_layouts.rs` `build_ifc_layouts` and `layout_engine/taffy_compute.rs`'s measure, together | [`a_paragraph_ending_in_a_br_is_rebroken_without_parleys_empty_line`] — 1 from each |
//! | `ifc_phantom_rebreaks` | none since #2944: an inline box too wide for its line no longer leaves an empty line (a min-content measure of a paragraph ending in one paid 1 alone) | [`an_overflowing_last_chip_pays_no_rebreak`], [`a_flex_items_paragraph_ending_in_a_chip_pays_no_rebreak`] (0) |
//! | `ifc_tab_rebuilds` | `ifc/build_inline_layout.rs` `build_inline_layout` (the paint layout and the root compute's measure) | [`a_pre_paragraph_of_tabs_is_set_in_one_rebuild`] (1 per layout), [`a_wrapping_paragraph_of_tabs_is_set_in_two_rebuilds`] (2 per layout) |
//! | `table_column_measures` | `table_layout.rs` `column_weights_from_cells` (#2141) — **deleted in #2327**, with the counter | none: [`a_cell_edit_in_a_table_with_a_width_asks_that_cell_alone`] and [`a_cell_edit_in_a_spanning_table_costs_one_root_compute`] pin what a table edit costs without it |
//! | `inline_block_computes` | `ifc/percentage_resolve.rs` `resolve_percentage_inline_blocks`, a `fit-content`/`stretch` atomic inline (#691) | [`fit_content_inline_blocks_are_not_remeasured_for_an_unrelated_change`] |
//! | `inline_block_computes` | the same, a percentage-sized atomic inline (#2136) | [`percentage_pills_in_a_grid_are_not_remeasured_for_an_unrelated_change`], [`one_changed_card_in_a_grid_measures_that_card_alone`] |
//! | `abs_containing_block_passes` | `layout_engine/mod.rs` `resolve_layout`'s fixpoint (#386) | [`an_absolute_box_under_a_non_parent_containing_block_pays_one_compute_per_resize`] (1 per resize of the block), [`a_position_only_absolute_box_under_a_grandparent_pays_no_compute`] (0) |
//! | `paint_nodes_visited` | `paint/mod.rs` `paints_nothing_within` (a hidden subtree with nothing visible, asked one level up: no visit, #2137) | [`a_closed_panel_and_a_hidden_chip_cost_paint_one_visit`] |
//! | `paint_nodes_visited` | `paint/mod.rs` `paint_node` (the same, entered directly — an IFC's atomic inline: one visit, #2137) | [`a_closed_panel_and_a_hidden_chip_cost_paint_one_visit`] |
//! | `read_only_selection_writes` | `paint/contenteditable.rs` `RinchDocument::set_read_only_selection` (the app writes only the roots whose part of a selection changed, #2229) | [`a_read_only_selection_writes_one_root_and_repaints_it`] |
//! | `ifc_rebreak_at_width` | `layout_engine/taffy_compute.rs`'s IFC measure, a box sized by its content wider than its room (#2425) | [`a_one_line_flex_label_is_not_broken_again_at_its_width`] (0: its lines hold, #2540), [`a_wrapped_flex_label_is_broken_again_only_when_its_width_changes`] (1, then 0 from the cache) |
//! | `inline_font_family_resolves` | `ifc/inline_style.rs` `inline_style_props` (review of #1326's perf finding) — fires only when a span's own `font-family` differs from the enclosing style's | [`a_spans_unchanged_font_family_resolves_nothing`] (0), [`a_spans_changed_font_family_resolves_once_per_rebuild`] (nonzero) |
//!
//! Every frame is asserted whole, #877's contract: every non-timing counter
//! exact, anything unlisted `0` (`support/perf_expect.rs`). A failure prints the
//! frame it saw, ready to paste.
//!
//! No number here moves with the host's font set, and that takes two things.
//! Line boxes are declared (`line-height`, fixed sizes), which pins the
//! vertical axis. Every run of text is set in the bundled Inter
//! (`assets/fonts/Inter-Regular.ttf`), which pins the horizontal one. A
//! declared line box alone does **not** make a width or a repainted area
//! font-independent: glyph advances still come from whatever font answered.

use crate::support::perf_expect;

use perf_expect::expect;
use rinch_core::dom::{DomContent, DomScroll, DomTree, NodeId};
use rinch_dom::RinchDocument;
use rinch_dom::paint::skia_painter::TinySkiaPainter;
use rinch_dom::perf::{Counter::*, FrameStats};

const VP: (f32, f32) = (400.0, 300.0);

/// Every run of text is set in this bundled face, registered under a name of
/// its own, so no horizontal extent depends on the host's fonts.
const INTER: &[u8] = include_bytes!("../../assets/fonts/Inter-Regular.ttf");

const BASE_CSS: &str = "body, input, select, button { font-family: PerfInter; }
    body { font-size: 16px; line-height: 20px; }";

pub(crate) fn doc_with(css: &str) -> RinchDocument {
    use parley::fontique::{Blob, FontInfoOverride};
    let mut doc = RinchDocument::new();
    doc.set_animation_clock_ms(Some(1_000_000.0)); // pinned: exact samples (#2267)
    doc.font_cx.collection.register_fonts(
        Blob::new(std::sync::Arc::new(INTER)),
        Some(FontInfoOverride {
            family_name: Some("PerfInter"),
            ..Default::default()
        }),
    );
    doc.load_css(BASE_CSS);
    if !css.is_empty() {
        doc.load_css(css);
    }
    doc
}

pub(crate) fn el(doc: &mut RinchDocument, parent: NodeId, tag: &str, class: &str) -> NodeId {
    let e = doc.create_element(tag);
    if !class.is_empty() {
        doc.set_attribute(e, "class", class);
    }
    doc.append_child(parent, e);
    e
}

pub(crate) fn text(doc: &mut RinchDocument, parent: NodeId, s: &str) -> NodeId {
    let t = doc.create_text(s);
    doc.append_child(parent, t);
    t
}

/// Paint the whole window, then settle text residency, as the shell does
/// after each paint.
fn paint(doc: &mut RinchDocument) {
    let mut painter = TinySkiaPainter::new(VP.0 as u32, VP.1 as u32);
    rinch_dom::paint::paint_document(
        &doc.tree,
        &mut painter,
        1.0,
        VP,
        &mut doc.font_cx,
        &mut doc.layout_cx,
    );
    doc.settle_text_residency();
}

/// Everything from an empty document to its first painted frame: the build,
/// two layouts (the second settles) and one full paint. The counters were
/// zeroed before the first node was created.
fn cold_frame(doc: &mut RinchDocument) -> FrameStats {
    doc.resolve_layout(VP.0, VP.1);
    doc.resolve_layout(VP.0, VP.1);
    paint(doc);
    doc.tree.perf.end_frame()
}

/// A settled document painted again in full with nothing changed: layout
/// early-returns, and what is left is what paint does on every frame.
fn repaint_frame(doc: &mut RinchDocument) -> FrameStats {
    doc.resolve_layout(VP.0, VP.1);
    doc.resolve_layout(VP.0, VP.1);
    paint(doc);
    doc.tree.perf.reset();
    doc.resolve_layout(VP.0, VP.1);
    paint(doc);
    doc.tree.perf.end_frame()
}

// ── shape_paint ────────────────────────────────────────────────────────────

/// A closed `<select>` paints its selected option's label, shaped by paint
/// every frame (`paint/select.rs`). The label is the only text on the page, so
/// `shape_paint` is exactly 1 and all of it comes from that site.
#[test]
fn a_select_label_is_shaped_by_paint() {
    let mut doc = doc_with("select { width: 120px; height: 24px; }");
    let body = doc.body();
    let sel = el(&mut doc, body, "select", "");
    for label in ["Apple", "Banana"] {
        let o = el(&mut doc, sel, "option", "");
        text(&mut doc, o, label);
    }
    let s = repaint_frame(&mut doc);
    expect(
        "select label repaint",
        &s,
        &[
            (ShapePaint, 1),
            (LayoutResolves, 1),
            (LayoutSkippedPaintOnly, 1),
            (PaintNodesVisited, 2),
            (StackingOrderBuilds, 1),
        ],
    );
}

// ── shape_form_control_metrics ─────────────────────────────────────────────

/// A text control's intrinsic width is `size` / `cols` times its primary
/// font's average character width (#1177). Finding that font shapes one `0`
/// when the control is first sized, and again only when its font family,
/// weight or style changes: the metrics are cached on the node, so a colour
/// restyle and a `font-size` change (which scales them) shape none.
#[test]
fn a_text_control_finds_its_font_only_when_the_font_changes() {
    let mut doc = doc_with("");
    let body = doc.body();
    let input = el(&mut doc, body, "input", "");
    doc.resolve_layout(VP.0, VP.1);
    doc.resolve_layout(VP.0, VP.1);
    doc.tree.perf.reset();

    doc.set_style(input, "color", "rgb(255, 0, 0)");
    doc.resolve_layout(VP.0, VP.1);
    let s = doc.tree.perf.end_frame();
    expect(
        "input colour restyle",
        &s,
        &[
            (StyleResolves, 1),
            (ElementsCascaded, 1),
            (StyleNodesVisited, 1),
            (StyleInvalidations, 1),
            (TaffyStyleSyncs, 1),
            (ShapeIfcBuild, 1),
            (IfcMeasureInvalidations, 1),
            (LayoutResolves, 1),
            (LayoutSkippedTextOnly, 1),
        ],
    );

    doc.set_style(input, "font-size", "20px");
    doc.resolve_layout(VP.0, VP.1);
    let s = doc.tree.perf.end_frame();
    expect(
        "input font-size change",
        &s,
        &[
            (StyleResolves, 1),
            (ElementsCascaded, 1),
            (StyleNodesVisited, 1),
            (StyleInvalidations, 1),
            (TaffyStyleSyncs, 1),
            (ShapeMeasureIfc, 1),
            (ShapeIfcBuild, 1),
            (IfcMeasureInvalidations, 2),
            (LayoutResolves, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 1),
            (InlineBlockComputes, 1),
        ],
    );

    doc.set_style(input, "font-weight", "700");
    doc.resolve_layout(VP.0, VP.1);
    let s = doc.tree.perf.end_frame();
    expect(
        "input font-weight change",
        &s,
        &[
            (StyleResolves, 1),
            (ElementsCascaded, 1),
            (StyleNodesVisited, 1),
            (StyleInvalidations, 1),
            (TaffyStyleSyncs, 1),
            (ShapeMeasureIfc, 1),
            (ShapeIfcBuild, 1),
            (ShapeFormControlMetrics, 1),
            (IfcMeasureInvalidations, 1),
            (LayoutResolves, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 1),
            (InlineBlockComputes, 1),
        ],
    );
}

// ── shape_select_label ─────────────────────────────────────────────────────

/// An auto-width `<select>` is sized from its widest option label, shaped at
/// style sync (`style_resolution`, #1098) and answered by its measure (#1129) — one shape per label, and none on a
/// restyle that moves neither the labels nor the font (the width is cached on
/// the node). An edited label shapes them all again.
#[test]
fn an_auto_width_select_shapes_its_labels_only_when_they_change() {
    let mut doc = doc_with("");
    let body = doc.body();
    let sel = el(&mut doc, body, "select", "");
    let mut last = None;
    for label in ["Apple", "Banana"] {
        let o = el(&mut doc, sel, "option", "");
        last = Some(text(&mut doc, o, label));
    }
    doc.resolve_layout(VP.0, VP.1);
    doc.resolve_layout(VP.0, VP.1);
    doc.tree.perf.reset();

    doc.set_style(sel, "color", "rgb(255, 0, 0)");
    doc.resolve_layout(VP.0, VP.1);
    let s = doc.tree.perf.end_frame();
    expect(
        "select colour restyle",
        &s,
        &[
            (StyleResolves, 1),
            // 3 → 1 + 2 recascaded (#2571): the two `<option>`s only inherit the
            // colour, and keep their rule nodes.
            (ElementsCascaded, 1),
            (ElementsRecascaded, 2),
            (StyleNodesVisited, 3),
            (StyleInvalidations, 1),
            (TaffyStyleSyncs, 3),
            // 3 → 1 (#509, #826): each `<option>` is `display: none` by the
            // UA sheet, so before the fix each one was *also* wrongly
            // classified as an IFC root over its own label text — a Parley
            // build nobody ever paints. Only the `<select>` itself (a value
            // control, root whatever its children are) still builds.
            (ShapeIfcBuild, 1),
            (IfcMeasureInvalidations, 1),
            (LayoutResolves, 1),
            (LayoutSkippedTextOnly, 1),
        ],
    );

    doc.set_text_content(last.unwrap(), "Blueberry");
    doc.resolve_layout(VP.0, VP.1);
    let s = doc.tree.perf.end_frame();
    expect(
        "select label edit",
        &s,
        &[
            (ShapeSelectLabel, 2),
            (StyleResolves, 1),
            (TaffyStyleSyncs, 1),
            // `TaffyStyleChanges` 1 → 0 (#1129): the label width is the
            // select's measure context now, not a `min-width` in its Taffy
            // style, so the edit changes the context and no style.
            (ShapeMeasureIfc, 1),
            // 2 → 1 (#509, #826): the edited `<option>`'s label is no
            // longer its own dead IFC build either — only the `<select>`'s
            // own root still builds.
            (ShapeIfcBuild, 1),
            (IfcMeasureInvalidations, 4),
            (LayoutResolves, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 1),
            (InlineBlockComputes, 1),
        ],
    );
}

/// An option's label edited through an element inside the option — the
/// `display: contents` span a reactive `option { {|| name} }` puts its text
/// in — or through its `label` attribute re-sizes the select, shaping its
/// labels once (#1128); a text edit outside any option re-syncs no select,
/// and its frame is the frame of the same edit in a document with no select.
#[test]
fn an_option_label_edited_through_a_wrapper_or_its_label_attribute_reshapes_once() {
    fn build(with_select: bool) -> (RinchDocument, NodeId, Option<(NodeId, NodeId)>) {
        let mut doc = doc_with("p { width: 200px; }");
        let body = doc.body();
        let select = with_select.then(|| {
            let sel = el(&mut doc, body, "select", "");
            let o = el(&mut doc, sel, "option", "");
            let span = el(&mut doc, o, "span", "");
            doc.set_attribute(span, "style", "display: contents");
            let t = text(&mut doc, span, "Apple");
            (o, t)
        });
        let p = el(&mut doc, body, "p", "");
        let pt = text(&mut doc, p, "outside");
        doc.resolve_layout(VP.0, VP.1);
        doc.resolve_layout(VP.0, VP.1);
        doc.tree.perf.reset();
        (doc, pt, select)
    }
    let outside_edit = |with_select: bool| {
        let (mut doc, pt, _) = build(with_select);
        doc.set_text_content(pt, "outside edited");
        doc.resolve_layout(VP.0, VP.1);
        doc.tree.perf.end_frame()
    };
    let without = outside_edit(false);
    let with = outside_edit(true);
    assert_eq!(
        perf_expect::baseline_text(&with),
        perf_expect::baseline_text(&without),
        "a text edit outside the select costs what it costs with no select"
    );
    expect(
        "text edit outside the select",
        &with,
        &[
            (ShapeMeasureIfc, 1),
            (ShapeIfcBuild, 1),
            (IfcMeasureInvalidations, 3),
            (LayoutResolves, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 1),
        ],
    );

    let (mut doc, _, select) = build(true);
    let (o, t) = select.unwrap();
    doc.set_text_content(t, "Blueberry");
    doc.resolve_layout(VP.0, VP.1);
    let s = doc.tree.perf.end_frame();
    expect(
        "option label edited in its wrapper",
        &s,
        &[
            (StyleResolves, 1),
            (TaffyStyleSyncs, 1),
            // `TaffyStyleChanges` 1 → 0 (#1129): the label width is the
            // select's measure context, not its Taffy style.
            (ShapeMeasureIfc, 1),
            (ShapeIfcBuild, 1),
            (ShapeSelectLabel, 1),
            (IfcMeasureInvalidations, 3),
            (LayoutResolves, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 1),
            (InlineBlockComputes, 1),
        ],
    );

    doc.set_attribute(o, "label", "Cherry pie");
    doc.resolve_layout(VP.0, VP.1);
    let s = doc.tree.perf.end_frame();
    expect(
        "option label attribute",
        &s,
        &[
            (StyleResolves, 1),
            (StyleInvalidations, 1),
            (TaffyStyleSyncs, 1),
            // `TaffyStyleChanges` 1 → 0 (#1129): the label width is the
            // select's measure context, not its Taffy style.
            (ShapeMeasureIfc, 1),
            (ShapeIfcBuild, 1),
            (ShapeSelectLabel, 1),
            (IfcMeasureInvalidations, 1),
            (LayoutResolves, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 1),
            (InlineBlockComputes, 1),
        ],
    );
}

/// An `<input>`'s value is shaped by paint every frame
/// (`paint/contenteditable.rs`).
#[test]
fn an_input_value_is_shaped_by_paint() {
    let mut doc = doc_with("input { width: 120px; height: 24px; }");
    let body = doc.body();
    let input = el(&mut doc, body, "input", "");
    doc.set_attribute(input, "value", "typed");
    let s = repaint_frame(&mut doc);
    expect(
        "input value repaint",
        &s,
        &[
            (ShapePaint, 1),
            (LayoutResolves, 1),
            (LayoutSkippedPaintOnly, 1),
            (PaintNodesVisited, 2),
            (StackingOrderBuilds, 1),
        ],
    );
}

// ── ellipsis_builds ────────────────────────────────────────────────────────

/// `text-overflow: ellipsis` on a block that is an IFC root: the cut is found
/// by the IFC layout pass, in the lines it shaped, and drawn at paint
/// (#1100). `ellipsis_shapes` is the "…" alone.
#[test]
fn an_ifc_root_ellipsis() {
    let mut doc = doc_with(
        ".clip { width: 60px; overflow: hidden; white-space: nowrap;
                 text-overflow: ellipsis; }",
    );
    doc.tree.perf.reset();
    let body = doc.body();
    let clip = el(&mut doc, body, "div", "clip");
    text(&mut doc, clip, "a line much too long for sixty pixels");
    let s = cold_frame(&mut doc);
    expect(
        "ellipsis (IFC root)",
        &s,
        &[
            (StyleResolves, 2),
            (ElementsCascaded, 3),
            (StyleNodesVisited, 3),
            (FullStyleWalks, 1),
            (TaffyStyleSyncs, 3),
            (TaffyStyleChanges, 2),
            (ShapeMeasureIfc, 1),
            (ShapeIfcBuild, 1),
            (EllipsisBuilds, 1),
            (EllipsisShapes, 1),
            (IfcMeasureInvalidations, 2),
            (IfcSignatureChanges, 1),
            (LayoutResolves, 2),
            (LayoutSkippedPaintOnly, 1),
            (IfcSetupPasses, 1),
            (IfcFullPasses, 1),
            (IfcFullInitial, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 1),
            (PaintNodesVisited, 2),
            (StackingOrderBuilds, 1),
        ],
    );
}

/// A `pre` block of 40 lines, **every** one overflowing, each cut with its
/// own "…" (#1091): the cut is found by walking the clusters the paint layout
/// already shaped and drawn at paint (#1100), so `ellipsis_shapes` is the "…"
/// alone — 1, however many lines are cut (it was 2 while the cut text was
/// laid out again). Shaping each candidate prefix per line, as #1103's first
/// round did, was about 7 shapes a line (#1103's review: a 300-line block
/// went 34 → 163 ms with `ellipsis_builds` unmoved).
#[test]
fn a_pre_block_ellipsis_cuts_every_line_without_shaping() {
    let mut doc = doc_with(
        ".clip { width: 60px; overflow: hidden; white-space: pre;
                 text-overflow: ellipsis; }",
    );
    doc.tree.perf.reset();
    let body = doc.body();
    let clip = el(&mut doc, body, "div", "clip");
    let block = vec!["a line much too long for sixty pixels"; 40].join("\n");
    text(&mut doc, clip, &block);
    let s = cold_frame(&mut doc);
    expect(
        "ellipsis (40-line pre block)",
        &s,
        &[
            (StyleResolves, 2),
            (ElementsCascaded, 3),
            (StyleNodesVisited, 3),
            (FullStyleWalks, 1),
            (TaffyStyleSyncs, 3),
            (TaffyStyleChanges, 2),
            (ShapeMeasureIfc, 1),
            (ShapeIfcBuild, 1),
            (EllipsisBuilds, 1),
            (EllipsisShapes, 1),
            (IfcMeasureInvalidations, 2),
            (IfcSignatureChanges, 1),
            (LayoutResolves, 2),
            (LayoutSkippedPaintOnly, 1),
            (IfcSetupPasses, 1),
            (IfcFullPasses, 1),
            (IfcFullInitial, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 1),
            (PaintNodesVisited, 2),
            (TextLinesCulled, 42),
            (StackingOrderBuilds, 1),
        ],
    );
}

/// A `nowrap` root with a coloured span is cut like any other line (#1100):
/// the "…" is the one shape. Until #1100 such a root was rebuilt flat, its
/// whole text cut to one prefix by a binary search that shaped each
/// candidate (8 shapes here).
#[test]
fn a_rich_nowrap_root_ellipsis_shapes_only_the_ellipsis() {
    let mut doc = doc_with(
        ".clip { width: 60px; overflow: hidden; white-space: nowrap;
                 text-overflow: ellipsis; }
         .red { color: rgb(255, 0, 0); }",
    );
    doc.tree.perf.reset();
    let body = doc.body();
    let clip = el(&mut doc, body, "div", "clip");
    let red = el(&mut doc, clip, "span", "red");
    text(&mut doc, red, "a line much");
    text(&mut doc, clip, " too long for sixty pixels");
    let s = cold_frame(&mut doc);
    expect(
        "ellipsis (rich nowrap root)",
        &s,
        &[
            (StyleResolves, 3),
            (ElementsCascaded, 4),
            (StyleNodesVisited, 4),
            (FullStyleWalks, 1),
            (TaffyStyleSyncs, 4),
            (TaffyStyleChanges, 3),
            (ShapeMeasureIfc, 1),
            (ShapeIfcBuild, 1),
            (EllipsisBuilds, 1),
            (EllipsisShapes, 1),
            (IfcMeasureInvalidations, 4),
            (IfcSignatureChanges, 1),
            (LayoutResolves, 2),
            (LayoutSkippedPaintOnly, 1),
            (IfcSetupPasses, 1),
            (IfcFullPasses, 1),
            (IfcFullInitial, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 1),
            (PaintNodesVisited, 2),
            (StackingOrderBuilds, 1),
        ],
    );
}

/// The same declarations on a text node that is **not** in an IFC — the
/// direct text child of a flex container, laid out as a leaf — build **no**
/// ellipsis (`ellipsis_builds` 1 → 0, #904's second review): that text is an
/// anonymous flex item, which does not clip, and Chrome 153 draws it clipped
/// with no "…". `copy_cached_text_layouts` had a text-leaf rebuild site of
/// its own until #982, reached by one other leaf until #998 — see
/// [`a_contents_wrapped_flex_item_ellipsis`].
#[test]
fn a_text_leaf_ellipsis() {
    let mut doc = doc_with(
        ".clip { display: flex; width: 60px; overflow: hidden; white-space: nowrap;
                 text-overflow: ellipsis; }",
    );
    doc.tree.perf.reset();
    let body = doc.body();
    let clip = el(&mut doc, body, "div", "clip");
    text(&mut doc, clip, "a line much too long for sixty pixels");
    let s = cold_frame(&mut doc);
    expect(
        "ellipsis (text leaf)",
        &s,
        &[
            (StyleResolves, 2),
            (ElementsCascaded, 3),
            (StyleNodesVisited, 3),
            (FullStyleWalks, 1),
            (TaffyStyleSyncs, 3),
            (TaffyStyleChanges, 2),
            (ShapeMeasureText, 4),
            (IfcMeasureInvalidations, 2),
            (LayoutResolves, 2),
            (LayoutSkippedPaintOnly, 1),
            (IfcSetupPasses, 1),
            (IfcFullPasses, 1),
            (IfcFullInitial, 1),
            // A flex or grid item's own text gets its Taffy leaf on its first
            // layout, not at creation (`text_leaf.rs`).
            (TextLeavesMade, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 4),
            (PaintNodesVisited, 3),
            (StackingOrderBuilds, 1),
        ],
    );
}

/// A `span` that is a flex item only through a `display: contents` wrapper.
/// CSS blockifies it — Chrome 153 computes `display: block`, a 60px box, and
/// draws the "…" — and since #998 so does rinch: the span is an IFC root, and
/// its "…" is built by the IFC-root site, as [`an_ifc_root_ellipsis`]'s is.
///
/// Before #998 rinch kept the span `display: inline`, its text was measured as
/// a Taffy text leaf, and a text-leaf rebuild in `copy_cached_text_layouts`
/// was what drew the "…". That was the only route found to that site, which
/// #982 then deleted; `ifc_root` below is what moved.
#[test]
fn a_contents_wrapped_flex_item_ellipsis() {
    let mut doc = doc_with(
        ".flex { display: flex; } .c { display: contents; }
         .clip { width: 60px; overflow: hidden; white-space: nowrap;
                 text-overflow: ellipsis; }",
    );
    doc.tree.perf.reset();
    let body = doc.body();
    let flex = el(&mut doc, body, "div", "flex");
    let wrapper = el(&mut doc, flex, "div", "c");
    let clip = el(&mut doc, wrapper, "span", "clip");
    let t = text(&mut doc, clip, "a line much too long for sixty pixels");
    let s = cold_frame(&mut doc);
    assert_eq!(
        doc.tree.get(t.0).unwrap().ifc_root,
        Some(clip.0),
        "the blockified span is the text's IFC root"
    );
    let layout = doc
        .tree
        .get(clip.0)
        .unwrap()
        .text_layout
        .as_ref()
        .expect("the span keeps an inline layout");
    let painted = layout.painted_text();
    assert!(
        painted.as_ref().is_some_and(|t| t.ends_with('\u{2026}')),
        "the painted line ends in an ellipsis: {painted:?}"
    );
    let cut = layout.ellipsis.as_ref().unwrap();
    let w = cut.marks[0].x + cut.glyph.width();
    assert!(w <= 60.0, "the painted line is cut inside the box: {w}");
    expect(
        "ellipsis (blockified span behind display: contents)",
        &s,
        &[
            (StyleResolves, 4),
            (ElementsCascaded, 5),
            (StyleNodesVisited, 5),
            (FullStyleWalks, 1),
            (TaffyStyleSyncs, 5),
            (TaffyStyleChanges, 4),
            (ShapeMeasureIfc, 1),
            (ShapeIfcBuild, 1),
            (EllipsisBuilds, 1),
            (EllipsisShapes, 1),
            (IfcMeasureCacheHits, 1),
            (IfcMeasureInvalidations, 4),
            (IfcSignatureChanges, 1),
            (LayoutResolves, 2),
            (LayoutSkippedPaintOnly, 1),
            (IfcSetupPasses, 1),
            (IfcFullPasses, 1),
            (IfcFullInitial, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 2),
            (PaintNodesVisited, 4),
            (StackingOrderBuilds, 1),
        ],
    );
}

// ── shape_atomic_inline ────────────────────────────────────────────────────

/// An `inline-block` whose content is an inline formatting context: its
/// standalone compute measures it through `NodeContext::InlineRoot`.
#[test]
fn an_inline_block_holding_an_ifc() {
    let mut doc = doc_with(".chip { display: inline-block; padding: 2px; }");
    doc.tree.perf.reset();
    let body = doc.body();
    let p = el(&mut doc, body, "p", "");
    text(&mut doc, p, "before ");
    let chip = el(&mut doc, p, "span", "chip");
    text(&mut doc, chip, "chip");
    let s = cold_frame(&mut doc);
    expect(
        "inline-block (IFC inside)",
        &s,
        &[
            (StyleResolves, 3),
            (ElementsCascaded, 4),
            (StyleNodesVisited, 4),
            (FullStyleWalks, 1),
            (TaffyStyleSyncs, 4),
            (TaffyStyleChanges, 3),
            (ShapeMeasureIfc, 1),
            (ShapeIfcBuild, 2),
            (ShapeAtomicInline, 1),
            (IfcMeasureInvalidations, 4),
            (IfcSignatureChanges, 2),
            (LayoutResolves, 2),
            (LayoutSkippedPaintOnly, 1),
            (IfcSetupPasses, 1),
            (IfcFullPasses, 1),
            (IfcFullInitial, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 1),
            (InlineBlockComputes, 1),
            (PaintNodesVisited, 3),
            (StackingOrderBuilds, 1),
        ],
    );
}

/// An `inline-flex` whose only child is a text node: that text is a flex item,
/// measured as a leaf through `NodeContext::Text` inside the atomic compute.
/// Its first paint shapes nothing since #904 (`shape_paint` 1 → 0): the
/// compute keeps the layout its measure built.
#[test]
fn an_inline_flex_holding_a_text_leaf() {
    let mut doc = doc_with(".chip { display: inline-flex; padding: 2px; }");
    doc.tree.perf.reset();
    let body = doc.body();
    let p = el(&mut doc, body, "p", "");
    text(&mut doc, p, "before ");
    let chip = el(&mut doc, p, "span", "chip");
    text(&mut doc, chip, "chip");
    let s = cold_frame(&mut doc);
    expect(
        "inline-flex (text leaf inside)",
        &s,
        &[
            (StyleResolves, 3),
            (ElementsCascaded, 4),
            (StyleNodesVisited, 4),
            (FullStyleWalks, 1),
            (TaffyStyleSyncs, 4),
            (TaffyStyleChanges, 3),
            (ShapeMeasureIfc, 1),
            (ShapeIfcBuild, 1),
            (ShapeAtomicInline, 4),
            (IfcMeasureInvalidations, 4),
            (IfcSignatureChanges, 1),
            (LayoutResolves, 2),
            (LayoutSkippedPaintOnly, 1),
            (IfcSetupPasses, 1),
            (IfcFullPasses, 1),
            (IfcFullInitial, 1),
            // A flex or grid item's own text gets its Taffy leaf on its first
            // layout, not at creation (`text_leaf.rs`).
            (TextLeavesMade, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 1),
            (InlineBlockComputes, 1),
            (PaintNodesVisited, 4),
            (StackingOrderBuilds, 1),
        ],
    );
}

/// **Was a finding, #904; fixed.** The same `inline-flex` painted again with
/// nothing changed. Its text is a flex item inside a detached atomic compute
/// (`measure_inline_blocks`), so no root-compute measure and no IFC reaches it;
/// until #904 that compute kept none of the layouts its measure built, and
/// paint's fallback shaped the label on **every** frame (`shape_paint` 1 on an
/// idle repaint). `Button`, `Badge`, `ActionIcon`, `Pagination` and `Center`
/// are all `inline-flex`. The compute now keeps them
/// (`AtomicInlineCaches::atomic_leaf_layouts`), so this repaint shapes nothing — the
/// same frame as [`a_flex_item_text_leaf_is_not_reshaped_by_paint`] plus the
/// paragraph around the chip. The fallback site keeps its coverage in
/// [`a_text_leaf_with_no_cached_layout_is_shaped_by_paint`].
#[test]
fn an_inline_flex_label_is_not_reshaped_by_paint() {
    let mut doc = doc_with(".chip { display: inline-flex; padding: 2px; }");
    let body = doc.body();
    let p = el(&mut doc, body, "p", "");
    text(&mut doc, p, "before ");
    let chip = el(&mut doc, p, "span", "chip");
    text(&mut doc, chip, "chip");
    let s = repaint_frame(&mut doc);
    expect(
        "inline-flex label repaint",
        &s,
        &[
            (LayoutResolves, 1),
            (LayoutSkippedPaintOnly, 1),
            (PaintNodesVisited, 4),
            (StackingOrderBuilds, 1),
        ],
    );
}

/// The control for the finding above: a text leaf of a plain (block-level)
/// flex container keeps the layout its measure built, so repainting it shapes
/// nothing.
#[test]
fn a_flex_item_text_leaf_is_not_reshaped_by_paint() {
    let mut doc = doc_with(".row { display: flex; width: 200px; }");
    let body = doc.body();
    let d = el(&mut doc, body, "div", "row");
    text(&mut doc, d, "flex item text");
    let s = repaint_frame(&mut doc);
    expect(
        "flex text leaf repaint",
        &s,
        &[
            (LayoutResolves, 1),
            (LayoutSkippedPaintOnly, 1),
            (PaintNodesVisited, 3),
            (StackingOrderBuilds, 1),
        ],
    );
}

/// `shape_paint`'s third site (`paint/mod.rs`): a text leaf that reaches paint
/// with no cached layout is shaped by paint itself. Since #904 a text leaf
/// keeps the layout its measure shaped, in the root compute and the atomic one
/// alike, so this state is **constructed** — the
/// control's flex text with its cached layout taken away — and it is what
/// keeps that increment site covered. Exactly 1: one leaf, one frame.
#[test]
fn a_text_leaf_with_no_cached_layout_is_shaped_by_paint() {
    let mut doc = doc_with(".row { display: flex; width: 200px; }");
    let body = doc.body();
    let d = el(&mut doc, body, "div", "row");
    let t = text(&mut doc, d, "flex item text");
    doc.resolve_layout(VP.0, VP.1);
    doc.resolve_layout(VP.0, VP.1);
    doc.tree.nodes[t.0].cached_text_parley = None;
    let s = repaint_frame(&mut doc);
    expect(
        "text leaf with no cached layout",
        &s,
        &[
            (ShapePaint, 1),
            (LayoutResolves, 1),
            (LayoutSkippedPaintOnly, 1),
            (PaintNodesVisited, 3),
            (StackingOrderBuilds, 1),
        ],
    );
}

/// A colour-only restyle of a container whose **own** text is a flex item —
/// a hover, in effect — after one settled, painted frame. Since #904 paint
/// draws a text leaf in its parent's current colour, so this takes the cheap
/// path: no Taffy compute, no shape of any kind. #904's first cut rebuilt the
/// leaf's layout through a compute instead, 3 µs → 308 µs per hover over 500
/// rows (its review), which is what these two pin against.
fn colour_hover_frame(display: &str) -> FrameStats {
    let mut doc = doc_with(&format!(
        ".row {{ display: {display}; width: 200px; }} .row.hot {{ color: rgb(200, 10, 10); }}"
    ));
    let body = doc.body();
    let d = el(&mut doc, body, "div", "row");
    text(&mut doc, d, "flex item text");
    doc.resolve_layout(VP.0, VP.1);
    doc.resolve_layout(VP.0, VP.1);
    paint(&mut doc);
    doc.tree.perf.reset();
    doc.set_attribute(d, "class", "row hot");
    doc.resolve_layout(VP.0, VP.1);
    paint(&mut doc);
    doc.tree.perf.end_frame()
}

#[test]
fn a_colour_hover_on_a_flex_items_text_skips_layout() {
    let s = colour_hover_frame("flex");
    expect(
        "colour hover, flex text leaf",
        &s,
        &[
            (StyleResolves, 1),
            (ElementsCascaded, 1),
            (StyleNodesVisited, 1),
            (StyleInvalidations, 1),
            (TaffyStyleSyncs, 1),
            (LayoutResolves, 1),
            (LayoutSkippedPaintOnly, 1),
            (PaintNodesVisited, 3),
            (StackingOrderBuilds, 1),
        ],
    );
}

#[test]
fn a_colour_hover_on_an_inline_flex_label_skips_layout() {
    let s = colour_hover_frame("inline-flex");
    // The one shape is the **line around** the chip: an `inline-flex` is a
    // member of the IFC it sits in, and a member's restyle rebuilds that IFC
    // (`ShapeIfcBuild`, no compute: `LayoutSkippedTextOnly`). The label itself
    // is neither measured nor shaped.
    expect(
        "colour hover, inline-flex label",
        &s,
        &[
            (StyleResolves, 1),
            (ElementsCascaded, 1),
            (StyleNodesVisited, 1),
            (StyleInvalidations, 1),
            (TaffyStyleSyncs, 1),
            (ShapeIfcBuild, 1),
            (IfcMeasureInvalidations, 1),
            (LayoutResolves, 1),
            (LayoutSkippedTextOnly, 1),
            (PaintNodesVisited, 3),
            (StackingOrderBuilds, 1),
        ],
    );
}

/// A paragraph of ordinary (IFC) text part-way through a `transition:
/// color`, and the frame that ends it (#679). A tick writes the colour with no
/// cascade; paint draws each text range in the colour its element computes
/// now, so a running frame is a tick and a paint. The ending frame rebuilds
/// the one layout the colour was baked into, so later paints are back on the
/// layout's own brushes.
fn colour_transition_frames() -> (FrameStats, FrameStats, FrameStats) {
    let mut doc = doc_with(
        ".row { width: 200px; color: rgb(10, 10, 10); transition: color 100s linear; } \
         .row.hot { color: rgb(200, 10, 10); }",
    );
    let body = doc.body();
    let d = el(&mut doc, body, "div", "row");
    text(&mut doc, d, "a paragraph of text");
    doc.resolve_layout(VP.0, VP.1);
    doc.resolve_layout(VP.0, VP.1);
    paint(&mut doc);
    doc.set_attribute(d, "class", "row hot");
    doc.resolve_layout(VP.0, VP.1);
    paint(&mut doc);
    let now = doc.animation_now_ms();
    let frame = |doc: &mut RinchDocument, ago_ms: f64| {
        for t in doc
            .tree
            .animations
            .active_transitions
            .get_mut(&d.0)
            .into_iter()
            .flat_map(|props| props.values_mut())
        {
            t.start_time_ms = now - ago_ms;
        }
        doc.tree.perf.reset();
        doc.tick_transitions();
        doc.resolve_layout(VP.0, VP.1);
        paint(doc);
        doc.tree.perf.end_frame()
    };
    let running = frame(&mut doc, 40_000.0);
    let ending = frame(&mut doc, 200_000.0);
    let after = frame(&mut doc, 200_000.0);
    (running, ending, after)
}

#[test]
fn a_colour_transition_frame_on_ifc_text_shapes_nothing() {
    let (running, _, _) = colour_transition_frames();
    expect(
        "colour transition, running frame",
        &running,
        &[
            (LayoutResolves, 1),
            (LayoutSkippedPaintOnly, 1),
            (PaintNodesVisited, 2),
            (StackingOrderBuilds, 1),
        ],
    );
}

#[test]
fn the_frame_that_ends_a_colour_transition_rebuilds_one_layout() {
    let (_, ending, after) = colour_transition_frames();
    // One paint layout rebuilt (`ShapeIfcBuild`), with its cached measures
    // dropped beside it (`IfcMeasureInvalidations`), and no Taffy compute:
    // `LayoutSkippedTextOnly`. What a colour-only hover costs.
    expect(
        "colour transition, ending frame",
        &ending,
        &[
            (ShapeIfcBuild, 1),
            (IfcMeasureInvalidations, 1),
            (LayoutResolves, 1),
            (LayoutSkippedTextOnly, 1),
            (PaintNodesVisited, 2),
            (StackingOrderBuilds, 1),
        ],
    );
    expect(
        "colour transition, the frame after",
        &after,
        &[
            (LayoutResolves, 1),
            (LayoutSkippedPaintOnly, 1),
            (PaintNodesVisited, 2),
            (StackingOrderBuilds, 1),
        ],
    );
}

/// [`colour_transition_frames`] with the text in a child `<span>` (#777):
/// the row's colour sample goes through the cascade so the span inherits it,
/// which restyles the row and the span on every frame, and still shapes
/// nothing — paint recolours the text from the live style.
fn inherited_colour_transition_frames() -> (FrameStats, FrameStats, FrameStats) {
    let mut doc = doc_with(
        ".row { width: 200px; color: rgb(10, 10, 10); transition: color 100s linear; } \
         .row.hot { color: rgb(200, 10, 10); }",
    );
    let body = doc.body();
    let d = el(&mut doc, body, "div", "row");
    let s = el(&mut doc, d, "span", "");
    text(&mut doc, s, "a paragraph of text");
    doc.resolve_layout(VP.0, VP.1);
    doc.resolve_layout(VP.0, VP.1);
    paint(&mut doc);
    doc.set_attribute(d, "class", "row hot");
    doc.resolve_layout(VP.0, VP.1);
    paint(&mut doc);
    let start = doc.animation_now_ms();
    let frame = |doc: &mut RinchDocument, at_ms: f64| {
        doc.set_animation_clock_ms(Some(start + at_ms));
        doc.tree.perf.reset();
        doc.tick_transitions();
        doc.resolve_layout(VP.0, VP.1);
        paint(doc);
        doc.tree.perf.end_frame()
    };
    let running = frame(&mut doc, 40_000.0);
    let ending = frame(&mut doc, 200_000.0);
    let after = frame(&mut doc, 200_000.0);
    (running, ending, after)
}

#[test]
fn an_inherited_colour_transition_frame_shapes_nothing() {
    let (running, ending, after) = inherited_colour_transition_frames();
    // The row and the span cascaded, two Taffy styles compared (neither
    // changes), and the paint-only skip: no shape, no compute.
    expect(
        "inherited colour transition, running frame",
        &running,
        &[
            (StyleResolves, 1),
            // 2 → 0 + 2 recascaded (#2571): the row's colour sample
            // (`RECASCADE_SELF`) and the span that inherits it match nothing.
            (ElementsRecascaded, 2),
            (StyleNodesVisited, 2),
            (TaffyStyleSyncs, 2),
            (LayoutResolves, 1),
            (LayoutSkippedPaintOnly, 1),
            (PaintNodesVisited, 2),
            (StackingOrderBuilds, 1),
        ],
    );
    // The end: no sample left in the cascade, so the span's colour is a
    // restyle like any other, and the paint layout is rebuilt once, back onto
    // its brushes (the tick's settle and the span's own invalidation name the
    // same layout: three invalidations, one shape).
    expect(
        "inherited colour transition, ending frame",
        &ending,
        &[
            (StyleResolves, 1),
            // 2 → 0 + 2 recascaded (#2571), as in the running frame: the
            // last sample goes, and the rules stay.
            (ElementsRecascaded, 2),
            (StyleNodesVisited, 2),
            (TaffyStyleSyncs, 2),
            (ShapeIfcBuild, 1),
            (IfcMeasureInvalidations, 3),
            (LayoutResolves, 1),
            (LayoutSkippedTextOnly, 1),
            (PaintNodesVisited, 2),
            (StackingOrderBuilds, 1),
        ],
    );
    expect(
        "inherited colour transition, the frame after",
        &after,
        &[
            (LayoutResolves, 1),
            (LayoutSkippedPaintOnly, 1),
            (PaintNodesVisited, 2),
            (StackingOrderBuilds, 1),
        ],
    );
}

// ── pseudo_element_passes ──────────────────────────────────────────────────

/// A sheet with a `::before` rule and no `::after` rule: one pass per cascaded
/// element, all of them from the `::before` site. The generated box is not
/// itself cascaded (#1004): it carries its pseudo cascade's style.
#[test]
fn only_before_rules() {
    let mut doc = doc_with(".gen::before { content: \"*\"; }");
    doc.tree.perf.reset();
    let body = doc.body();
    let d = el(&mut doc, body, "div", "gen");
    text(&mut doc, d, "x");
    let s = cold_frame(&mut doc);
    expect(
        "::before only",
        &s,
        &[
            (StyleResolves, 2),
            (ElementsCascaded, 3),
            (StyleNodesVisited, 4),
            (PseudoElementPasses, 3),
            (FullStyleWalks, 1),
            (TaffyStyleSyncs, 4),
            (TaffyStyleChanges, 3),
            (ShapeMeasureIfc, 1),
            (ShapeIfcBuild, 1),
            (IfcMeasureInvalidations, 3),
            (IfcSignatureChanges, 1),
            (LayoutResolves, 2),
            (LayoutSkippedPaintOnly, 1),
            (IfcSetupPasses, 1),
            (IfcFullPasses, 1),
            (IfcFullInitial, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 1),
            (PaintNodesVisited, 2),
            (StackingOrderBuilds, 1),
        ],
    );
}

/// The mirror: an `::after` rule only.
#[test]
fn only_after_rules() {
    let mut doc = doc_with(".gen::after { content: \"*\"; }");
    doc.tree.perf.reset();
    let body = doc.body();
    let d = el(&mut doc, body, "div", "gen");
    text(&mut doc, d, "x");
    let s = cold_frame(&mut doc);
    expect(
        "::after only",
        &s,
        &[
            (StyleResolves, 2),
            (ElementsCascaded, 3),
            (StyleNodesVisited, 4),
            (PseudoElementPasses, 3),
            (FullStyleWalks, 1),
            (TaffyStyleSyncs, 4),
            (TaffyStyleChanges, 3),
            (ShapeMeasureIfc, 1),
            (ShapeIfcBuild, 1),
            (IfcMeasureInvalidations, 3),
            (IfcSignatureChanges, 1),
            (LayoutResolves, 2),
            (LayoutSkippedPaintOnly, 1),
            (IfcSetupPasses, 1),
            (IfcFullPasses, 1),
            (IfcFullInitial, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 1),
            (PaintNodesVisited, 2),
            (StackingOrderBuilds, 1),
        ],
    );
}

// ── inset_shadow_mask_px ───────────────────────────────────────────────────

/// A 300x200 panel with a blurred inset shadow, half of it past the right
/// edge of the 400x300 window.
fn inset_shadow_panel() -> RinchDocument {
    let mut doc = doc_with(
        ".panel { position: absolute; left: 250px; top: 50px; width: 300px; height: 200px; \
         box-shadow: inset 0 0 12px rgb(0, 0, 0); }",
    );
    let body = doc.body();
    el(&mut doc, body, "div", "panel");
    doc
}

/// A full repaint builds the blurred shadow over the part of the panel the
/// window can show: 300x200 at x = 250 in a 400px window whose cull reaches
/// 64px past its edge (the ink margin), so 214 columns of the 300 — 214 x
/// 200 = 42,800 pixels, not the panel's 60,000.
#[test]
fn a_blurred_inset_shadow_builds_its_visible_area() {
    let mut doc = inset_shadow_panel();
    let s = repaint_frame(&mut doc);
    expect(
        "blurred inset shadow, full repaint",
        &s,
        &[
            (InsetShadowMaskPx, 42_800),
            (LayoutResolves, 1),
            (LayoutSkippedPaintOnly, 1),
            (PaintNodesVisited, 2),
            (StackingOrderBuilds, 1),
        ],
    );
}

/// A 20x20 partial repaint inside the same panel — a caret blinking in it —
/// builds 20x20 pixels of shadow. Round 2 of #1014's review measured the
/// mask ignoring the damage (it lives outside the painter's clip tracking):
/// the whole visible panel, rebuilt every frame, 34 MB of it at 4K.
#[test]
fn a_partial_repaint_builds_only_the_damaged_part_of_an_inset_shadow() {
    use peniko::kurbo::{Affine, Rect};
    use rinch_dom::paint::painter::{PaintShape, Painter};
    let mut doc = inset_shadow_panel();
    doc.resolve_layout(VP.0, VP.1);
    doc.resolve_layout(VP.0, VP.1);
    paint(&mut doc);
    doc.tree.perf.reset();
    doc.resolve_layout(VP.0, VP.1);
    let damage = Rect::new(300.0, 100.0, 320.0, 120.0);
    let mut painter = TinySkiaPainter::new(VP.0 as u32, VP.1 as u32);
    rinch_dom::paint::set_dirty_rects(Some(&[damage]));
    painter.push_clip(
        peniko::Fill::NonZero,
        Affine::IDENTITY,
        &PaintShape::Rect(damage),
    );
    rinch_dom::paint::paint_document(
        &doc.tree,
        &mut painter,
        1.0,
        VP,
        &mut doc.font_cx,
        &mut doc.layout_cx,
    );
    painter.pop_layer();
    rinch_dom::paint::set_dirty_region(None);
    let s = doc.tree.perf.end_frame();
    expect(
        "blurred inset shadow, 20x20 partial repaint",
        &s,
        &[
            (InsetShadowMaskPx, 400),
            (LayoutResolves, 1),
            (LayoutSkippedPaintOnly, 1),
            (PaintNodesVisited, 2),
            (StackingOrderBuilds, 1),
        ],
    );
}

// ── filter_rasters, filter_raster_pixels ───────────────────────────────────

/// A 300x200 panel under `filter: blur(5px)`, half of it past the right edge
/// of the 400x300 window (#2719).
fn blurred_panel() -> RinchDocument {
    let mut doc = doc_with(
        ".panel { position: absolute; left: 250px; top: 50px; width: 300px; height: 200px; \
         background: rgb(40, 80, 160); filter: blur(5px); }",
    );
    let body = doc.body();
    el(&mut doc, body, "div", "panel");
    doc
}

/// A full repaint rasterises the part of the blurred panel the window can
/// show, grown by how far the blur spreads: the panel's extent grown by its
/// CSS reach (3 x 5 + 1 = 16) is x 234..566, y 34..266; the window's cull
/// (64px of ink margin) cuts it at x = 464; Skia's boxes for a deviation of
/// 5 (three of 9) reach 12px, so the raster is that grown by 12 and cut to
/// the extent, on whole pixels: x 233..476, y 33..267 — 243 x 234 = 56,862
/// pixels, not the panel's 60,000 plus its blur.
#[test]
fn a_blurred_panel_rasterises_its_visible_area() {
    let mut doc = blurred_panel();
    let s = repaint_frame(&mut doc);
    expect(
        "blurred panel, full repaint",
        &s,
        &[
            (FilterRasters, 1),
            (FilterRasterPixels, 56_862),
            (LayoutResolves, 1),
            (LayoutSkippedPaintOnly, 1),
            (PaintNodesVisited, 2),
            (StackingOrderBuilds, 1),
        ],
    );
}

/// A 20x20 partial repaint inside the same panel rasterises the damage grown
/// by the blur's 12px reach: 44 x 44 = 1,936 pixels.
#[test]
fn a_partial_repaint_rasterises_only_the_damaged_part_of_a_blurred_panel() {
    use peniko::kurbo::{Affine, Rect};
    use rinch_dom::paint::painter::{PaintShape, Painter};
    let mut doc = blurred_panel();
    doc.resolve_layout(VP.0, VP.1);
    doc.resolve_layout(VP.0, VP.1);
    paint(&mut doc);
    doc.tree.perf.reset();
    doc.resolve_layout(VP.0, VP.1);
    let damage = Rect::new(300.0, 100.0, 320.0, 120.0);
    let mut painter = TinySkiaPainter::new(VP.0 as u32, VP.1 as u32);
    rinch_dom::paint::set_dirty_rects(Some(&[damage]));
    painter.push_clip(
        peniko::Fill::NonZero,
        Affine::IDENTITY,
        &PaintShape::Rect(damage),
    );
    rinch_dom::paint::paint_document(
        &doc.tree,
        &mut painter,
        1.0,
        VP,
        &mut doc.font_cx,
        &mut doc.layout_cx,
    );
    painter.pop_layer();
    rinch_dom::paint::set_dirty_region(None);
    let s = doc.tree.perf.end_frame();
    expect(
        "blurred panel, 20x20 partial repaint",
        &s,
        &[
            (FilterRasters, 1),
            (FilterRasterPixels, 1_936),
            (LayoutResolves, 1),
            (LayoutSkippedPaintOnly, 1),
            (PaintNodesVisited, 2),
            (StackingOrderBuilds, 1),
        ],
    );
}

/// The same 20x20 partial repaint, every frame in the shell's order (the
/// change lists drained before the paint), with nothing changed in the panel: it is drawn from the raster that paint
/// kept, so nothing is rasterised (#2719, the kept raster).
#[test]
fn an_untouched_blurred_panel_is_drawn_from_its_kept_raster() {
    use peniko::kurbo::{Affine, Rect};
    use rinch_dom::paint::painter::{PaintShape, Painter};
    let mut doc = blurred_panel();
    doc.resolve_layout(VP.0, VP.1);
    doc.resolve_layout(VP.0, VP.1);
    // The shell's order: the change lists drained, then the paint.
    doc.tree.consume_paint_dirty();
    paint(&mut doc);
    doc.tree.consume_paint_dirty();
    doc.tree.perf.reset();
    doc.resolve_layout(VP.0, VP.1);
    let damage = Rect::new(300.0, 100.0, 320.0, 120.0);
    let mut painter = TinySkiaPainter::new(VP.0 as u32, VP.1 as u32);
    rinch_dom::paint::set_dirty_rects(Some(&[damage]));
    painter.push_clip(
        peniko::Fill::NonZero,
        Affine::IDENTITY,
        &PaintShape::Rect(damage),
    );
    rinch_dom::paint::paint_document(
        &doc.tree,
        &mut painter,
        1.0,
        VP,
        &mut doc.font_cx,
        &mut doc.layout_cx,
    );
    painter.pop_layer();
    rinch_dom::paint::set_dirty_region(None);
    let s = doc.tree.perf.end_frame();
    expect(
        "blurred panel, 20x20 partial repaint, nothing changed in it",
        &s,
        &[
            (FilterCacheHits, 1),
            (LayoutResolves, 1),
            (LayoutSkippedPaintOnly, 1),
            (PaintNodesVisited, 1),
            (StackingOrderBuilds, 1),
        ],
    );
}

// ── backdrop_rasters, backdrop_raster_pixels ───────────────────────────────

/// A 200x100 panel with `backdrop-filter: blur(5px)` over a coloured page
/// (#2719).
fn backdrop_panel() -> RinchDocument {
    let mut doc = doc_with(
        "body { background: rgb(200, 220, 240); } \
         .panel { position: absolute; left: 50px; top: 40px; width: 200px; height: 100px; \
         backdrop-filter: blur(5px); }",
    );
    let body = doc.body();
    el(&mut doc, body, "div", "panel");
    doc
}

/// A full repaint paints the panel's whole box again for its backdrop: the
/// part that shows (all of it) grown by the blur's 12px reach and cut to the
/// box — 200 x 100 = 20,000 pixels. The second paint visits the body again
/// and stops at the panel, which it does not count. Draining the change lists
/// (`repaint_frame` drains first) measures the changes behind the kept
/// backdrop as damage does (`backdrop::invalidate`): its attribution's check
/// for a hoisted negatively z-indexed descendant walks 6 nodes
/// (`split_hoist_walk_nodes`), only while a backdrop is kept.
#[test]
fn a_backdrop_panel_paints_its_box_again() {
    let mut doc = backdrop_panel();
    let s = repaint_frame(&mut doc);
    expect(
        "backdrop panel, full repaint",
        &s,
        &[
            (BackdropRasters, 1),
            (BackdropRasterPixels, 20_000),
            (LayoutResolves, 1),
            (LayoutSkippedPaintOnly, 1),
            (PaintNodesVisited, 3),
            (StackingOrderBuilds, 2),
            (SplitHoistWalkNodes, 6),
        ],
    );
}

/// A 20x20 partial repaint inside the panel paints the damage grown by the
/// blur's reach again: 44 x 44 = 1,936 pixels.
#[test]
fn a_partial_repaint_paints_only_the_damaged_part_of_a_backdrop() {
    use peniko::kurbo::{Affine, Rect};
    use rinch_dom::paint::painter::{PaintShape, Painter};
    let mut doc = backdrop_panel();
    doc.resolve_layout(VP.0, VP.1);
    doc.resolve_layout(VP.0, VP.1);
    paint(&mut doc);
    doc.tree.perf.reset();
    doc.resolve_layout(VP.0, VP.1);
    let damage = Rect::new(100.0, 60.0, 120.0, 80.0);
    let mut painter = TinySkiaPainter::new(VP.0 as u32, VP.1 as u32);
    rinch_dom::paint::set_dirty_rects(Some(&[damage]));
    painter.push_clip(
        peniko::Fill::NonZero,
        Affine::IDENTITY,
        &PaintShape::Rect(damage),
    );
    rinch_dom::paint::paint_document(
        &doc.tree,
        &mut painter,
        1.0,
        VP,
        &mut doc.font_cx,
        &mut doc.layout_cx,
    );
    painter.pop_layer();
    rinch_dom::paint::set_dirty_region(None);
    let s = doc.tree.perf.end_frame();
    expect(
        "backdrop panel, 20x20 partial repaint",
        &s,
        &[
            (BackdropRasters, 1),
            (BackdropRasterPixels, 1_936),
            (LayoutResolves, 1),
            (LayoutSkippedPaintOnly, 1),
            (PaintNodesVisited, 3),
            (StackingOrderBuilds, 2),
            (SplitHoistWalkNodes, 6),
        ],
    );
}

// ── text_shadow_masks_rasterised ───────────────────────────────────────────

/// A line with a blurred `text-shadow` rasterises its mask on its first
/// paint and serves it from the cache on the next (#980): 1, then none
/// (unlisted, so asserted 0).
#[test]
fn a_blurred_text_shadow_is_rasterised_once() {
    let mut doc = doc_with(".t { text-shadow: 0 2px 4px rgba(0, 0, 0, 0.5); }");
    let body = doc.body();
    let t = el(&mut doc, body, "div", "t");
    text(&mut doc, t, "Shadowed");
    rinch_dom::paint::clear_text_shadow_cache();
    let s = cold_frame(&mut doc);
    expect(
        "blurred text-shadow, first paint",
        &s,
        &[
            (StyleResolves, 2),
            (ElementsCascaded, 3),
            (StyleNodesVisited, 3),
            (FullStyleWalks, 1),
            (TaffyStyleSyncs, 3),
            (TaffyStyleChanges, 2),
            (ShapeMeasureIfc, 1),
            (ShapeIfcBuild, 1),
            (IfcMeasureInvalidations, 2),
            (IfcSignatureChanges, 1),
            (LayoutResolves, 2),
            (LayoutSkippedPaintOnly, 1),
            (IfcSetupPasses, 1),
            (IfcFullPasses, 1),
            (IfcFullInitial, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 1),
            (PaintNodesVisited, 2),
            (StackingOrderBuilds, 1),
            (TextShadowMasksRasterised, 1),
        ],
    );
    doc.resolve_layout(VP.0, VP.1);
    paint(&mut doc);
    let s = doc.tree.perf.end_frame();
    expect(
        "blurred text-shadow, repaint",
        &s,
        &[
            (LayoutResolves, 1),
            (LayoutSkippedPaintOnly, 1),
            (PaintNodesVisited, 2),
            (StackingOrderBuilds, 1),
        ],
    );
}

/// A 40-line `pre-wrap` paragraph whose every line wraps at a double space.
/// Until parley 0.12 each line's second space started the next line and the
/// hang pass put it back (#1018): one re-break per layout however many lines
/// it fixed (the linearity pin, review of #1018 F1), 2 passes and 80 lines
/// for the frame. parley hangs the whole run itself now: no pass.
#[test]
fn a_double_spaced_pre_wrap_paragraph_pays_no_pass() {
    let mut doc = doc_with(".p { width: 36px; white-space: pre-wrap; }");
    doc.tree.perf.reset();
    let body = doc.body();
    let p = el(&mut doc, body, "div", "p");
    text(&mut doc, p, &"river  ".repeat(40));
    let s = cold_frame(&mut doc);
    expect(
        "pre-wrap paragraph, hanging",
        &s,
        &[
            (StyleResolves, 2),
            (ElementsCascaded, 3),
            (StyleNodesVisited, 3),
            (FullStyleWalks, 1),
            (TaffyStyleSyncs, 3),
            (TaffyStyleChanges, 2),
            (ShapeMeasureIfc, 1),
            (ShapeIfcBuild, 1),
            (IfcMeasureInvalidations, 2),
            (IfcSignatureChanges, 1),
            (LayoutResolves, 2),
            (LayoutSkippedPaintOnly, 1),
            (IfcSetupPasses, 1),
            (IfcFullPasses, 1),
            (IfcFullInitial, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 1),
            (PaintNodesVisited, 2),
            (TextLinesCulled, 21),
            (StackingOrderBuilds, 1),
        ],
    );
}

/// #1243: a `pre-wrap` paragraph that holds a `pre` element's spaces takes
/// the seams too (`ifc::pre_seam`): every layout of it pays one hang pass.
/// Only a line that can reach a `pre` space is asked where CSS ends it
/// (`ifc_css_line_scans`, `ifc::NearPre`): here forty words of prose, then
/// the `pre` spaces and two more words, in a 120px paragraph: of its
/// eighteen lines two are scanned, in each of the paint layout and the root
/// compute's measure (`ifc_css_line_scans` 4, not 36); each of those two
/// layouts re-breaks one line.
#[test]
fn a_pre_wrap_paragraph_with_pre_spaces_scans_only_lines_near_them() {
    let mut doc =
        doc_with(".p { width: 120px; white-space: pre-wrap; } .pre { white-space: pre; }");
    doc.tree.perf.reset();
    let body = doc.body();
    let p = el(&mut doc, body, "div", "p");
    text(&mut doc, p, &"lorem ipsum dolor sit amet ".repeat(8));
    let pre = el(&mut doc, p, "span", "pre");
    text(&mut doc, pre, "  ");
    text(&mut doc, p, "consectetur adipiscing");
    let s = cold_frame(&mut doc);
    let lines = doc
        .tree
        .get(p.0)
        .unwrap()
        .text_layout
        .as_ref()
        .unwrap()
        .layout
        .len();
    assert_eq!(lines, 18, "the paragraph's lines");
    expect(
        "pre-wrap paragraph with pre spaces",
        &s,
        &[
            (StyleResolves, 3),
            (ElementsCascaded, 4),
            (StyleNodesVisited, 4),
            (FullStyleWalks, 1),
            (TaffyStyleSyncs, 4),
            (TaffyStyleChanges, 3),
            (ShapeMeasureIfc, 1),
            (ShapeIfcBuild, 1),
            (IfcMeasureInvalidations, 5),
            (IfcSignatureChanges, 1),
            (IfcHangPasses, 2),
            (IfcHangLines, 2),
            (IfcCssLineScans, 4),
            (LayoutResolves, 2),
            (LayoutSkippedPaintOnly, 1),
            (IfcSetupPasses, 1),
            (IfcFullPasses, 1),
            (IfcFullInitial, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 1),
            (PaintNodesVisited, 2),
            (StackingOrderBuilds, 1),
        ],
    );
}

/// #1243: a `pre` element's spaces that nothing wrapping touches — here
/// they start the paragraph — and next to which parley ends no line cost
/// nothing: the paragraph pays no hang pass, as it did before #1243
/// (`ifc::pre_seams_needed`).
#[test]
fn pre_spaces_nothing_wrapping_touches_pay_no_pass() {
    let mut doc =
        doc_with(".p { width: 120px; white-space: pre-wrap; } .pre { white-space: pre; }");
    doc.tree.perf.reset();
    let body = doc.body();
    let p = el(&mut doc, body, "div", "p");
    let pre = el(&mut doc, p, "span", "pre");
    text(&mut doc, pre, "  ");
    text(
        &mut doc,
        p,
        "lorem ipsum dolor sit amet\n".repeat(8).trim_end(),
    );
    let s = cold_frame(&mut doc);
    expect(
        "pre spaces at the start",
        &s,
        &[
            (StyleResolves, 3),
            (ElementsCascaded, 4),
            (StyleNodesVisited, 4),
            (FullStyleWalks, 1),
            (TaffyStyleSyncs, 4),
            (TaffyStyleChanges, 3),
            (ShapeMeasureIfc, 1),
            (ShapeIfcBuild, 1),
            (IfcMeasureInvalidations, 4),
            (IfcSignatureChanges, 1),
            (LayoutResolves, 2),
            (LayoutSkippedPaintOnly, 1),
            (IfcSetupPasses, 1),
            (IfcFullPasses, 1),
            (IfcFullInitial, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 1),
            (PaintNodesVisited, 2),
            (StackingOrderBuilds, 1),
        ],
    );
}

/// #1238: a paragraph that holds atomic inlines and an element that does
/// not wrap is broken where CSS breaks next to its boxes, not where parley
/// does (`ifc::WrapSeams`): every layout of it pays one hang pass, whether or
/// not a line is re-broken. Here three chips in a `nowrap` span, each glued
/// to its word, in a 120px `normal` paragraph: the paint layout and the root
/// compute's measure each pay one, and each scans one line with `css_line`
/// (`ifc_css_line_scans`). None is re-broken (`ifc_hang_lines` 0): the run
/// overflows, and its line ends after the space that follows it, where
/// parley ended it. Until #2353 the CSS line ended before that space, so
/// each pass re-broke one line (2) and the space started the next line,
/// where Chrome 156 hangs it.
#[test]
fn a_paragraph_with_seams_pays_one_hang_pass_per_layout() {
    let mut doc = doc_with(
        ".p { width: 120px; } .nw { white-space: nowrap; } \
         .chip { display: inline-block; width: 30px; height: 16px; }",
    );
    doc.tree.perf.reset();
    let body = doc.body();
    let p = el(&mut doc, body, "div", "p");
    text(&mut doc, p, "lorem ipsum ");
    let nw = el(&mut doc, p, "span", "nw");
    for word in ["dolor", "sit", "amet"] {
        text(&mut doc, nw, word);
        el(&mut doc, nw, "span", "chip");
    }
    text(&mut doc, p, " consectetur");
    let s = cold_frame(&mut doc);
    expect(
        "seams paragraph",
        &s,
        &[
            (StyleResolves, 6),
            (ElementsCascaded, 7),
            (StyleNodesVisited, 7),
            (FullStyleWalks, 1),
            (TaffyStyleSyncs, 7),
            (TaffyStyleChanges, 6),
            (ShapeMeasureIfc, 1),
            (ShapeIfcBuild, 1),
            (IfcMeasureInvalidations, 10),
            (IfcSignatureChanges, 1),
            (IfcHangPasses, 2),
            (IfcCssLineScans, 2),
            (LayoutResolves, 2),
            (LayoutSkippedPaintOnly, 1),
            (IfcSetupPasses, 1),
            (IfcFullPasses, 1),
            (IfcFullInitial, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 1),
            (InlineBlockComputes, 3),
            (PaintNodesVisited, 5),
            (StackingOrderBuilds, 1),
        ],
    );
}

/// #1081: an atomic inline followed by a space, in a flex item, pays one hang
/// pass per row on a cold layout. The item's min-content measure breaks its
/// paragraph at width 0, where every box is too wide for its line and goes
/// through parley's emergency branch, and the space after it is folded onto
/// the box's line by one more break of the paragraph
/// (`fold_after_overflowing_box`). 20 rows, 20 passes, one line each; the
/// shapes and measures are what they were. Plain block rows pay none.
#[test]
fn a_chip_followed_by_a_space_in_a_flex_item_pays_one_hang_pass_at_min_content() {
    let mut doc = doc_with(
        ".row { display: flex; } .chip { display: inline-block; width: 30px; height: 16px; }",
    );
    doc.tree.perf.reset();
    let body = doc.body();
    for i in 0..20 {
        let row = el(&mut doc, body, "div", "row");
        let item = el(&mut doc, row, "div", "");
        text(&mut doc, item, &format!("label{i} "));
        el(&mut doc, item, "span", "chip");
        text(&mut doc, item, " more text here");
    }
    let s = cold_frame(&mut doc);
    expect(
        "flex items, a chip then a space",
        &s,
        &[
            (StyleResolves, 61),
            (ElementsCascaded, 62),
            (StyleNodesVisited, 62),
            (FullStyleWalks, 1),
            (TaffyStyleSyncs, 62),
            (TaffyStyleChanges, 61),
            (ShapeMeasureIfc, 60),
            (IfcRebreakAtWidth, 20),
            (ShapeIfcBuild, 20),
            (IfcMeasureCacheHits, 20),
            (IfcMeasureInvalidations, 100),
            (IfcSignatureChanges, 20),
            (IfcHangPasses, 20),
            (IfcHangLines, 20),
            (LayoutResolves, 2),
            (LayoutSkippedPaintOnly, 1),
            (IfcSetupPasses, 1),
            (IfcFullPasses, 1),
            (IfcFullInitial, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 80),
            (InlineBlockComputes, 20),
            (PaintNodesVisited, 58),
            (StackingOrderBuilds, 1),
        ],
    );
}
/// A right-aligned `pre-wrap` paragraph whose last line ends in spaces that
/// fit (#1042): the line is aligned with them as content. Until parley 0.12
/// that took the hang pass, one re-break per layout built (2); parley hangs
/// them only as far as they overflow itself now: no pass, as for the same
/// paragraph aligned to the start
/// (`a_start_aligned_paragraph_ending_in_spaces_pays_no_pass`).
#[test]
fn a_right_aligned_paragraph_ending_in_spaces_pays_no_pass() {
    let mut doc = doc_with(".p { width: 200px; white-space: pre-wrap; text-align: right; }");
    doc.tree.perf.reset();
    let body = doc.body();
    let p = el(&mut doc, body, "div", "p");
    text(&mut doc, p, "abc   ");
    let s = cold_frame(&mut doc);
    expect(
        "right-aligned paragraph ending in spaces",
        &s,
        &[
            (StyleResolves, 2),
            (ElementsCascaded, 3),
            (StyleNodesVisited, 3),
            (FullStyleWalks, 1),
            (TaffyStyleSyncs, 3),
            (TaffyStyleChanges, 2),
            (ShapeMeasureIfc, 1),
            (ShapeIfcBuild, 1),
            (IfcMeasureInvalidations, 2),
            (IfcSignatureChanges, 1),
            (LayoutResolves, 2),
            (LayoutSkippedPaintOnly, 1),
            (IfcSetupPasses, 1),
            (IfcFullPasses, 1),
            (IfcFullInitial, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 1),
            (PaintNodesVisited, 2),
            (StackingOrderBuilds, 1),
        ],
    );
}

/// A right-aligned `nowrap` paragraph (#1237): no text wraps, so it is
/// broken unconstrained, and its paint layout line by line with the box's
/// width as each line's alignment width — the same one break `break_remaining`
/// makes, so no hang pass. The root compute's measure is aligned nowhere.
#[test]
fn a_right_aligned_nowrap_paragraph_is_aligned_without_a_pass() {
    let mut doc = doc_with(".p { width: 200px; white-space: nowrap; text-align: right; }");
    doc.tree.perf.reset();
    let body = doc.body();
    let p = el(&mut doc, body, "div", "p");
    text(&mut doc, p, "abc def");
    let s = cold_frame(&mut doc);
    expect(
        "right-aligned nowrap paragraph",
        &s,
        &[
            (StyleResolves, 2),
            (ElementsCascaded, 3),
            (StyleNodesVisited, 3),
            (FullStyleWalks, 1),
            (TaffyStyleSyncs, 3),
            (TaffyStyleChanges, 2),
            (ShapeMeasureIfc, 1),
            (ShapeIfcBuild, 1),
            (IfcMeasureInvalidations, 2),
            (IfcSignatureChanges, 1),
            (LayoutResolves, 2),
            (LayoutSkippedPaintOnly, 1),
            (IfcSetupPasses, 1),
            (IfcFullPasses, 1),
            (IfcFullInitial, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 1),
            (PaintNodesVisited, 2),
            (StackingOrderBuilds, 1),
        ],
    );
}

/// A centred `pre` paragraph whose first line ends in preserved spaces before
/// its newline (#1237): they are content. Until parley 0.12 the paint layout
/// was broken once more to count them (1 pass); parley hangs such spaces
/// only as far as they overflow itself now: no pass.
#[test]
fn a_centred_pre_paragraph_with_spaces_before_a_newline_pays_no_pass() {
    let mut doc = doc_with(".p { width: 200px; white-space: pre; text-align: center; }");
    doc.tree.perf.reset();
    let body = doc.body();
    let p = el(&mut doc, body, "div", "p");
    text(&mut doc, p, "abc   \ndef");
    let s = cold_frame(&mut doc);
    expect(
        "centred pre paragraph with spaces before a newline",
        &s,
        &[
            (StyleResolves, 2),
            (ElementsCascaded, 3),
            (StyleNodesVisited, 3),
            (FullStyleWalks, 1),
            (TaffyStyleSyncs, 3),
            (TaffyStyleChanges, 2),
            (ShapeMeasureIfc, 1),
            (ShapeIfcBuild, 1),
            (IfcMeasureInvalidations, 2),
            (IfcSignatureChanges, 1),
            (LayoutResolves, 2),
            (LayoutSkippedPaintOnly, 1),
            (IfcSetupPasses, 1),
            (IfcFullPasses, 1),
            (IfcFullInitial, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 1),
            (PaintNodesVisited, 2),
            (StackingOrderBuilds, 1),
        ],
    );
}

/// A right-aligned `pre` inline-block sized from its text (#1237, review of
/// #1868): its box is its widest line rounded to a whole pixel, and its lines
/// are aligned within the widest line itself, which the paint layout learns
/// only once broken — one more break of the paragraph, one pass.
#[test]
fn a_right_aligned_shrink_to_fit_pre_box_pays_one_pass() {
    let mut doc = doc_with(".p { display: inline-block; white-space: pre; text-align: right; }");
    doc.tree.perf.reset();
    let body = doc.body();
    let p = el(&mut doc, body, "div", "p");
    text(&mut doc, p, "a\nbbb");
    let s = cold_frame(&mut doc);
    expect(
        "right-aligned shrink-to-fit pre box",
        &s,
        &[
            (StyleResolves, 2),
            (ElementsCascaded, 3),
            (StyleNodesVisited, 3),
            (FullStyleWalks, 1),
            (TaffyStyleSyncs, 3),
            (TaffyStyleChanges, 2),
            (ShapeMeasureIfc, 1),
            (ShapeIfcBuild, 2),
            (ShapeAtomicInline, 1),
            (IfcMeasureInvalidations, 2),
            (IfcSignatureChanges, 2),
            (IfcHangPasses, 1),
            (LayoutResolves, 2),
            (LayoutSkippedPaintOnly, 1),
            (IfcSetupPasses, 1),
            (IfcFullPasses, 1),
            (IfcFullInitial, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 1),
            (InlineBlockComputes, 1),
            (PaintNodesVisited, 2),
            (StackingOrderBuilds, 1),
        ],
    );
}

/// A justified `pre-wrap` paragraph whose lines end in three spaces (#1056).
/// Until parley 0.12 parley counted two of them as justification
/// opportunities, so the paragraph took the hang pass and each such line was
/// committed again by length (2 passes, 8 lines). parley counts CSS's
/// opportunities itself now: no pass.
#[test]
fn a_justified_paragraph_with_lines_ending_in_spaces_pays_no_pass() {
    let mut doc = doc_with(".p { width: 50px; white-space: pre-wrap; text-align: justify; }");
    doc.tree.perf.reset();
    let body = doc.body();
    let p = el(&mut doc, body, "div", "p");
    text(&mut doc, p, "aa bb   cc dd   ee ff gg");
    let s = cold_frame(&mut doc);
    expect(
        "justified paragraph, lines ending in spaces",
        &s,
        &[
            (StyleResolves, 2),
            (ElementsCascaded, 3),
            (StyleNodesVisited, 3),
            (FullStyleWalks, 1),
            (TaffyStyleSyncs, 3),
            (TaffyStyleChanges, 2),
            (ShapeMeasureIfc, 1),
            (ShapeIfcBuild, 1),
            (IfcMeasureInvalidations, 2),
            (IfcSignatureChanges, 1),
            (LayoutResolves, 2),
            (LayoutSkippedPaintOnly, 1),
            (IfcSetupPasses, 1),
            (IfcFullPasses, 1),
            (IfcFullInitial, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 1),
            (PaintNodesVisited, 2),
            (StackingOrderBuilds, 1),
        ],
    );
}

/// The common case of justified prose (review of #1680): `normal` text whose
/// first line's last word ends within a space of the edge. Until parley 0.12
/// that space hung uncounted and took a word gap's share away, so the
/// paragraph took the hang pass, one per layout built, and the line was
/// committed again by length (2 passes, 2 lines). parley now counts CSS's
/// opportunities itself: no pass.
#[test]
fn a_justified_paragraph_whose_word_ends_at_the_edge_pays_no_pass() {
    let mut doc = doc_with(".p { width: 44px; text-align: justify; }");
    doc.tree.perf.reset();
    let body = doc.body();
    let p = el(&mut doc, body, "div", "p");
    text(&mut doc, p, "aa bb cc dd");
    let s = cold_frame(&mut doc);
    expect(
        "justified paragraph, word at the edge",
        &s,
        &[
            (StyleResolves, 2),
            (ElementsCascaded, 3),
            (StyleNodesVisited, 3),
            (FullStyleWalks, 1),
            (TaffyStyleSyncs, 3),
            (TaffyStyleChanges, 2),
            (ShapeMeasureIfc, 1),
            (ShapeIfcBuild, 1),
            (IfcMeasureInvalidations, 2),
            (IfcSignatureChanges, 1),
            (LayoutResolves, 2),
            (LayoutSkippedPaintOnly, 1),
            (IfcSetupPasses, 1),
            (IfcFullPasses, 1),
            (IfcFullInitial, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 1),
            (PaintNodesVisited, 2),
            (StackingOrderBuilds, 1),
        ],
    );
}

/// The twin whose lines end in one space that fits: parley counts those as
/// CSS does, and the paragraph takes no pass. It is built so that every\n/// line's space fits, which justified prose rarely manages throughout.
#[test]
fn a_justified_paragraph_with_single_spaces_pays_no_pass() {
    let mut doc = doc_with(".p { width: 50px; white-space: pre-wrap; text-align: justify; }");
    doc.tree.perf.reset();
    let body = doc.body();
    let p = el(&mut doc, body, "div", "p");
    text(&mut doc, p, "aa b cc d ee f gg");
    let s = cold_frame(&mut doc);
    expect(
        "justified paragraph, single spaces",
        &s,
        &[
            (StyleResolves, 2),
            (ElementsCascaded, 3),
            (StyleNodesVisited, 3),
            (FullStyleWalks, 1),
            (TaffyStyleSyncs, 3),
            (TaffyStyleChanges, 2),
            (ShapeMeasureIfc, 1),
            (ShapeIfcBuild, 1),
            (IfcMeasureInvalidations, 2),
            (IfcSignatureChanges, 1),
            (LayoutResolves, 2),
            (LayoutSkippedPaintOnly, 1),
            (IfcSetupPasses, 1),
            (IfcFullPasses, 1),
            (IfcFullInitial, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 1),
            (PaintNodesVisited, 2),
            (StackingOrderBuilds, 1),
        ],
    );
}

/// The start-aligned twin of
/// `a_right_aligned_paragraph_ending_in_spaces_pays_no_pass`: no hang pass.
#[test]
fn a_start_aligned_paragraph_ending_in_spaces_pays_no_pass() {
    let mut doc = doc_with(".p { width: 200px; white-space: pre-wrap; }");
    doc.tree.perf.reset();
    let body = doc.body();
    let p = el(&mut doc, body, "div", "p");
    text(&mut doc, p, "abc   ");
    let s = cold_frame(&mut doc);
    expect(
        "start-aligned paragraph ending in spaces",
        &s,
        &[
            (StyleResolves, 2),
            (ElementsCascaded, 3),
            (StyleNodesVisited, 3),
            (FullStyleWalks, 1),
            (TaffyStyleSyncs, 3),
            (TaffyStyleChanges, 2),
            (ShapeMeasureIfc, 1),
            (ShapeIfcBuild, 1),
            (IfcMeasureInvalidations, 2),
            (IfcSignatureChanges, 1),
            (LayoutResolves, 2),
            (LayoutSkippedPaintOnly, 1),
            (IfcSetupPasses, 1),
            (IfcFullPasses, 1),
            (IfcFullInitial, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 1),
            (PaintNodesVisited, 2),
            (StackingOrderBuilds, 1),
        ],
    );
}

/// A 40-line `pre` paragraph with two tabs on every line (#1122): its tabs are
/// set at their stops by **one** rebuild per layout however many lines and
/// tabs it holds — the first build lays every tab out one space wide, and a
/// line that does not wrap keeps its tabs where the widths found from it put
/// them. `ifc_tab_rebuilds` is that count: one for the root compute's
/// measure, one for the paint layout.
#[test]
fn a_pre_paragraph_of_tabs_is_set_in_one_rebuild() {
    let mut doc = doc_with(".p { white-space: pre; }");
    doc.tree.perf.reset();
    let body = doc.body();
    let p = el(&mut doc, body, "div", "p");
    text(&mut doc, p, &vec!["a\tb\tc"; 40].join("\n"));
    let s = cold_frame(&mut doc);
    expect(
        "pre paragraph of tabs",
        &s,
        &[
            (StyleResolves, 2),
            (ElementsCascaded, 3),
            (StyleNodesVisited, 3),
            (FullStyleWalks, 1),
            (TaffyStyleSyncs, 3),
            (TaffyStyleChanges, 2),
            (ShapeMeasureIfc, 1),
            (ShapeIfcBuild, 1),
            (IfcMeasureInvalidations, 2),
            (IfcSignatureChanges, 1),
            (IfcTabRebuilds, 2),
            (LayoutResolves, 2),
            (LayoutSkippedPaintOnly, 1),
            (IfcSetupPasses, 1),
            (IfcFullPasses, 1),
            (IfcFullInitial, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 1),
            (PaintNodesVisited, 2),
            (TextLinesCulled, 21),
            (StackingOrderBuilds, 1),
        ],
    );
}

/// 40 lines of `a\tbbb cc\td` in a 60px `pre-wrap` paragraph: the first
/// build (each tab one space wide) wraps each line before `cc`; the second,
/// its first tab at its stop, wraps it before `bbb` instead, which moves the
/// second tab; the third sets that tab where the new break leaves it.
/// `ifc_tab_rebuilds` is two per layout, not two per line.
#[test]
fn a_wrapping_paragraph_of_tabs_is_set_in_two_rebuilds() {
    let mut doc = doc_with(".p { width: 60px; white-space: pre-wrap; }");
    doc.tree.perf.reset();
    let body = doc.body();
    let p = el(&mut doc, body, "div", "p");
    text(&mut doc, p, &vec!["a\tbbb cc\td"; 40].join("\n"));
    let s = cold_frame(&mut doc);
    expect(
        "pre-wrap paragraph of tabs",
        &s,
        &[
            (StyleResolves, 2),
            (ElementsCascaded, 3),
            (StyleNodesVisited, 3),
            (FullStyleWalks, 1),
            (TaffyStyleSyncs, 3),
            (TaffyStyleChanges, 2),
            (ShapeMeasureIfc, 1),
            (ShapeIfcBuild, 1),
            (IfcMeasureInvalidations, 2),
            (IfcSignatureChanges, 1),
            (IfcTabRebuilds, 4),
            (LayoutResolves, 2),
            (LayoutSkippedPaintOnly, 1),
            (IfcSetupPasses, 1),
            (IfcFullPasses, 1),
            (IfcFullInitial, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 1),
            (PaintNodesVisited, 2),
            (TextLinesCulled, 101),
            (StackingOrderBuilds, 1),
        ],
    );
}

/// A paragraph of 1600 words all glued by NBSPs (#1218, review of #1257 F1):
/// one line, overflowing. Until parley 0.12 parley hung an NBSP at this width
/// and broke after it, and the re-break that moved the break off the NBSP
/// searched the line by galloping — a handful of breaks (30), not one per
/// glued word, which had made it quadratic. An NBSP no longer hangs, so
/// parley never breaks there: no pass, no re-break.
#[test]
fn an_nbsp_glued_chain_pays_no_rebreak() {
    let mut doc = doc_with(".p { width: 40px; }");
    doc.tree.perf.reset();
    let body = doc.body();
    let p = el(&mut doc, body, "div", "p");
    text(&mut doc, p, &vec!["ab"; 1600].join("\u{a0}"));
    let s = cold_frame(&mut doc);
    expect(
        "nbsp-glued chain",
        &s,
        &[
            (StyleResolves, 2),
            (ElementsCascaded, 3),
            (StyleNodesVisited, 3),
            (FullStyleWalks, 1),
            (TaffyStyleSyncs, 3),
            (TaffyStyleChanges, 2),
            (ShapeMeasureIfc, 1),
            (ShapeIfcBuild, 1),
            (IfcMeasureInvalidations, 2),
            (IfcSignatureChanges, 1),
            (LayoutResolves, 2),
            (LayoutSkippedPaintOnly, 1),
            (IfcSetupPasses, 1),
            (IfcFullPasses, 1),
            (IfcFullInitial, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 1),
            (PaintNodesVisited, 2),
            (StackingOrderBuilds, 1),
        ],
    );
}

/// The text-leaf site of the same re-break: a flex item's own text (4
/// passes, 60 re-breaks until parley 0.12; none now).
#[test]
fn an_nbsp_glued_chain_in_a_flex_items_own_text_pays_no_rebreak() {
    let mut doc = doc_with(".p { width: 40px; display: flex; flex-direction: column; }");
    doc.tree.perf.reset();
    let body = doc.body();
    let p = el(&mut doc, body, "div", "p");
    text(&mut doc, p, &vec!["ab"; 1600].join("\u{a0}"));
    let s = cold_frame(&mut doc);
    expect(
        "nbsp-glued chain, text leaf",
        &s,
        &[
            (StyleResolves, 2),
            (ElementsCascaded, 3),
            (StyleNodesVisited, 3),
            (FullStyleWalks, 1),
            (TaffyStyleSyncs, 3),
            (TaffyStyleChanges, 2),
            (ShapeMeasureText, 4),
            (IfcMeasureInvalidations, 2),
            (LayoutResolves, 2),
            (LayoutSkippedPaintOnly, 1),
            (IfcSetupPasses, 1),
            (IfcFullPasses, 1),
            (IfcFullInitial, 1),
            // A flex or grid item's own text gets its Taffy leaf on its first
            // layout, not at creation (`text_leaf.rs`).
            (TextLeavesMade, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 4),
            (PaintNodesVisited, 3),
            (StackingOrderBuilds, 1),
        ],
    );
}

/// The atomic-inline site of the same counters: an `inline-block` whose
/// `pre-wrap` text wraps at double spaces inside it (2 passes and 20 lines
/// until parley 0.12; none now).
#[test]
fn an_inline_block_wrapping_at_double_spaces_pays_no_pass() {
    let mut doc =
        doc_with(".chip { display: inline-block; max-width: 36px; white-space: pre-wrap; }");
    doc.tree.perf.reset();
    let body = doc.body();
    let p = el(&mut doc, body, "p", "");
    let chip = el(&mut doc, p, "span", "chip");
    text(&mut doc, chip, &"river  ".repeat(10));
    let s = cold_frame(&mut doc);
    expect(
        "inline-block, hanging",
        &s,
        &[
            (StyleResolves, 3),
            (ElementsCascaded, 4),
            (StyleNodesVisited, 4),
            (FullStyleWalks, 1),
            (TaffyStyleSyncs, 4),
            (TaffyStyleChanges, 3),
            (ShapeMeasureIfc, 1),
            (ShapeIfcBuild, 2),
            (ShapeAtomicInline, 2),
            (IfcMeasureInvalidations, 3),
            (IfcSignatureChanges, 2),
            (LayoutResolves, 2),
            (LayoutSkippedPaintOnly, 1),
            (IfcSetupPasses, 1),
            (IfcFullPasses, 1),
            (IfcFullInitial, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 1),
            (InlineBlockComputes, 2),
            (PaintNodesVisited, 3),
            (StackingOrderBuilds, 1),
        ],
    );
}

/// The hang pass at its IFC-root sites since parley 0.12 — the paint layout
/// (`build_ifc_layouts`) and the root compute's measure: a soft wrap right
/// before a padded span's start edge box (#1426), which parley allows and CSS
/// does not, so the paragraph is broken once more per layout built and the
/// line committed again where CSS ends it.
#[test]
fn a_padded_span_at_a_soft_wrap_pays_one_pass_per_layout() {
    let mut doc = doc_with(".p { width: 60px; } .pad { padding: 0 6px; }");
    doc.tree.perf.reset();
    let body = doc.body();
    let p = el(&mut doc, body, "div", "p");
    doc.set_inner_html(p, "aa <span class=\"pad\">bbbb</span> cc dd");
    let s = cold_frame(&mut doc);
    expect(
        "padded span at a soft wrap",
        &s,
        &[
            (StyleResolves, 3),
            (ElementsCascaded, 4),
            (StyleNodesVisited, 4),
            (FullStyleWalks, 1),
            (TaffyStyleSyncs, 4),
            (TaffyStyleChanges, 3),
            (ShapeMeasureIfc, 1),
            (ShapeIfcBuild, 1),
            (IfcMeasureInvalidations, 6),
            (IfcSignatureChanges, 1),
            (IfcHangPasses, 2),
            (IfcHangLines, 2),
            (IfcCssLineScans, 2),
            (LayoutResolves, 2),
            (LayoutSkippedPaintOnly, 1),
            (IfcSetupPasses, 1),
            (IfcFullPasses, 1),
            (IfcFullInitial, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 1),
            (PaintNodesVisited, 2),
            (StackingOrderBuilds, 1),
        ],
    );
}

/// The same at the atomic-inline site (`NodeContext::InlineRoot`): the
/// padded span wraps inside an `inline-block`.
#[test]
fn an_inline_block_with_a_padded_span_at_a_soft_wrap_pays_one_pass() {
    let mut doc =
        doc_with(".chip { display: inline-block; max-width: 60px; } .pad { padding: 0 6px; }");
    doc.tree.perf.reset();
    let body = doc.body();
    let p = el(&mut doc, body, "p", "");
    let chip = el(&mut doc, p, "span", "chip");
    doc.set_inner_html(chip, "aa <span class=\"pad\">bbbb</span> cc dd");
    let s = cold_frame(&mut doc);
    expect(
        "inline-block, padded span at a soft wrap",
        &s,
        &[
            (StyleResolves, 4),
            (ElementsCascaded, 5),
            (StyleNodesVisited, 5),
            (FullStyleWalks, 1),
            (TaffyStyleSyncs, 5),
            (TaffyStyleChanges, 4),
            (ShapeMeasureIfc, 1),
            (ShapeIfcBuild, 2),
            (ShapeAtomicInline, 2),
            (IfcMeasureInvalidations, 7),
            (IfcSignatureChanges, 2),
            (IfcHangPasses, 2),
            (IfcHangLines, 2),
            (IfcCssLineScans, 2),
            (LayoutResolves, 2),
            (LayoutSkippedPaintOnly, 1),
            (IfcSetupPasses, 1),
            (IfcFullPasses, 1),
            (IfcFullInitial, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 1),
            (InlineBlockComputes, 2),
            (PaintNodesVisited, 3),
            (StackingOrderBuilds, 1),
        ],
    );
}

/// #1050: a paragraph whose last item is an inline box too wide for its
/// line. Parley 0.11.1 committed an empty line after it, which rinch broke the
/// paragraph once more without, in the build and in the measure
/// (`ifc_phantom_rebreaks` 2). The fork ends the box's line only at an item
/// that starts the next one (#2944), so there is none: no rebreak.
#[test]
fn an_overflowing_last_chip_pays_no_rebreak() {
    let mut doc = doc_with(
        ".p { width: 200px; } .chip { display: inline-block; width: 300px; height: 80px; }",
    );
    doc.tree.perf.reset();
    let body = doc.body();
    let p = el(&mut doc, body, "div", "p");
    text(&mut doc, p, "x ");
    el(&mut doc, p, "span", "chip");
    let s = cold_frame(&mut doc);
    expect(
        "overflowing last chip",
        &s,
        &[
            (StyleResolves, 3),
            (ElementsCascaded, 4),
            (StyleNodesVisited, 4),
            (FullStyleWalks, 1),
            (TaffyStyleSyncs, 4),
            (TaffyStyleChanges, 3),
            (ShapeMeasureIfc, 1),
            (ShapeIfcBuild, 1),
            (IfcMeasureInvalidations, 3),
            (IfcSignatureChanges, 1),
            (LayoutResolves, 2),
            (LayoutSkippedPaintOnly, 1),
            (IfcSetupPasses, 1),
            (IfcFullPasses, 1),
            (IfcFullInitial, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 1),
            (InlineBlockComputes, 1),
            (PaintNodesVisited, 3),
            (StackingOrderBuilds, 1),
        ],
    );
}

/// #1172: a paragraph that ends in a `<br>`. Parley lays out one more line
/// after a text-final newline, which `ifc_phantom_rebreaks` counts breaking
/// the paragraph once more without, in the build and in the measure.
#[test]
fn a_paragraph_ending_in_a_br_is_rebroken_without_parleys_empty_line() {
    let mut doc = doc_with(".p { width: 200px; }");
    doc.tree.perf.reset();
    let body = doc.body();
    let p = el(&mut doc, body, "div", "p");
    text(&mut doc, p, "x");
    el(&mut doc, p, "br", "");
    let s = cold_frame(&mut doc);
    expect(
        "paragraph ending in a br",
        &s,
        &[
            (StyleResolves, 3),
            (ElementsCascaded, 4),
            (StyleNodesVisited, 4),
            (FullStyleWalks, 1),
            (TaffyStyleSyncs, 4),
            (TaffyStyleChanges, 3),
            (ShapeMeasureIfc, 1),
            (ShapeIfcBuild, 1),
            (IfcMeasureInvalidations, 3),
            (IfcSignatureChanges, 1),
            (IfcPhantomRebreaks, 2),
            (LayoutResolves, 2),
            (LayoutSkippedPaintOnly, 1),
            (IfcSetupPasses, 1),
            (IfcFullPasses, 1),
            (IfcFullInitial, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 1),
            (PaintNodesVisited, 2),
            (StackingOrderBuilds, 1),
        ],
    );
}

/// #1050's cost on the common shape: a flex item's paragraph that *ends* in a
/// small chip. Its min-content measure breaks at width 0, where every box
/// overflows, so the chip is an overflowing last item there, and that measure
/// was broken once more (`ifc_phantom_rebreaks` 1) until the empty line after
/// it went (#2944).
#[test]
fn a_flex_items_paragraph_ending_in_a_chip_pays_no_rebreak() {
    let mut doc = doc_with(
        ".row { display: flex; width: 300px; } .chip { display: inline-block; width: 16px; height: 16px; }",
    );
    doc.tree.perf.reset();
    let body = doc.body();
    let row = el(&mut doc, body, "div", "row");
    let p = el(&mut doc, row, "div", "");
    text(&mut doc, p, &"lorem ipsum ".repeat(30));
    el(&mut doc, p, "span", "chip");
    let s = cold_frame(&mut doc);
    expect(
        "flex item ending in a chip",
        &s,
        &[
            (StyleResolves, 4),
            (ElementsCascaded, 5),
            (StyleNodesVisited, 5),
            (FullStyleWalks, 1),
            (TaffyStyleSyncs, 5),
            (TaffyStyleChanges, 4),
            (ShapeMeasureIfc, 3),
            // The min-content measure's lines wrap at the room, so the
            // #2425 re-break at its width is built: always was, counted
            // since #2540.
            (IfcRebreakAtWidth, 1),
            (ShapeIfcBuild, 1),
            (IfcMeasureCacheHits, 1),
            (IfcMeasureInvalidations, 4),
            (IfcSignatureChanges, 1),
            (LayoutResolves, 2),
            (LayoutSkippedPaintOnly, 1),
            (IfcSetupPasses, 1),
            (IfcFullPasses, 1),
            (IfcFullInitial, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 4),
            (InlineBlockComputes, 1),
            (PaintNodesVisited, 4),
            (StackingOrderBuilds, 1),
        ],
    );
}

// ── a detached subtree is not measured (#1040) ─────────────────────────────
//
// `set_text_content` orphans an element's children without freeing them, so
// the atomic-inline registry still names every `inline-block`/`-flex`/`-grid`
// in the orphaned subtree. Each of the three functions that size an atomic
// inline used to measure such a box on the next layout — a Taffy compute and a
// Parley shape for a box nothing paints. One scenario per function, each the
// only route to its site in its frame, plus one that attaches the orphan again
// and compares it with a fresh layout. `build_ifc_layouts` shaped an orphaned
// IFC root too (#1069); since #1073 the orphans carry no IFC marks, and a root
// out of the document is not shaped even when a whole-document pass marks it.

const DETACH_CSS: &str = ".ib { display: inline-block; padding: 2px; }
    .ifx { display: inline-flex; padding: 3px; }
    .pct { width: 50%; }";

/// `body > p > ["before ", em.ib > div > ["in ", span.ifx > "chip"]]`, laid out
/// and painted. `flex_class` is added to the `inline-flex`'s class list.
///
/// The `div` is what keeps the `inline-flex` an atomic inline *inside* the
/// orphaned subtree — in an IFC of its own, the `div`'s — so the
/// whole-document pass, which marks every node in the slab and therefore
/// detached subtrees too, registers it again.
fn detach_doc(flex_class: &str) -> (RinchDocument, NodeId, NodeId, NodeId) {
    let mut doc = doc_with(DETACH_CSS);
    let body = doc.body();
    let p = el(&mut doc, body, "p", "");
    text(&mut doc, p, "before ");
    let em = el(&mut doc, p, "em", "ib");
    let wrap = el(&mut doc, em, "div", "");
    text(&mut doc, wrap, "in ");
    let flex = el(&mut doc, wrap, "span", &format!("ifx {flex_class}"));
    text(&mut doc, flex, "chip");
    doc.resolve_layout(VP.0, VP.1);
    doc.resolve_layout(VP.0, VP.1);
    paint(&mut doc);
    (doc, p, em, flex)
}

/// The shape the issue reports (#1040, found by #982's scoped differential at
/// seeds 2 and 41): content appended inside the `inline-flex`, then the `div`
/// holding it orphaned by `set_text_content` on the `inline-block` around it.
/// The append left the `inline-flex` in `dirty_atomic_inlines`, and
/// `remeasure_dirty_atomic_inlines` measured it though it had left the
/// document: `inline_block_computes` 2 → 1 (the `em`, whose text changed, is
/// the one left) and `shape_atomic_inline` 7 → 1 (the orphan's text leaves are
/// no longer shaped). `shape_ifc_build` is 2, one per root the document holds:
/// it was 3 until #1073, the third the orphaned `div`, dirtied by the append
/// and shaped by `build_ifc_layouts` while it was out (#1069). The orphans now
/// lose their `ifc_root` marks at the detach, so the `div` is no IFC root.
#[test]
fn a_detached_atomic_inline_is_not_remeasured() {
    let (mut doc, _p, em, flex) = detach_doc("");
    let x = el(&mut doc, flex, "div", "x");
    text(&mut doc, x, "a long sentence that is never on screen");
    doc.set_text_content(em, "word");
    doc.tree.perf.reset();
    doc.resolve_layout(VP.0, VP.1);
    let s = doc.tree.perf.end_frame();
    expect(
        "detached atomic inline: remeasure",
        &s,
        &[
            (StyleResolves, 1),
            (ShapeMeasureIfc, 1),
            (ShapeIfcBuild, 2),
            (ShapeAtomicInline, 1),
            (IfcMeasureInvalidations, 1),
            (IfcSignatureChanges, 1),
            (LayoutResolves, 1),
            (IfcSetupPasses, 1),
            (IfcScopedPasses, 1),
            (IfcScopeContainers, 1),
            (IfcScopeNodes, 2),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 1),
            (InlineBlockComputes, 1),
        ],
    );
}

/// `build_ifc_layouts` after a whole-document pass that reached a **removed**
/// IFC root (#1069). The whole-document structural pass still marks every slab
/// node, detached subtrees included, so the removed `div` is an IFC root again,
/// and the text appended into it while it was out left it with no paint
/// layout: it was shaped though nothing paints it, `shape_ifc_build` 1 → 0
/// (the `p`, unchanged, keeps its layout).
#[test]
fn a_removed_ifc_root_is_not_shaped_by_the_whole_document_pass() {
    let mut doc = doc_with("");
    let body = doc.body();
    let p = el(&mut doc, body, "p", "");
    text(&mut doc, p, "attached");
    let gone = el(&mut doc, body, "div", "");
    text(&mut doc, gone, "removed");
    doc.resolve_layout(VP.0, VP.1);
    doc.resolve_layout(VP.0, VP.1);
    paint(&mut doc);
    doc.remove_child(body, gone);
    text(&mut doc, gone, " and grown while out");
    doc.recompute_all_styles_full();
    doc.tree.perf.reset();
    doc.resolve_layout(VP.0, VP.1);
    let s = doc.tree.perf.end_frame();
    expect(
        "removed IFC root: whole-document pass",
        &s,
        &[
            (StyleResolves, 1),
            (IfcSignatureChanges, 1),
            (LayoutResolves, 1),
            (IfcSetupPasses, 1),
            (IfcFullPasses, 1),
            (IfcFullTheme, 1),
            (TaffyRootComputes, 1),
        ],
    );
    // Turned away for good, not once: its stale layout is dropped and so is
    // its registration, so the next layout does not ask about it again.
    let n = doc.tree.get(gone.0).unwrap();
    assert!(n.text_layout.is_none(), "the removed root keeps no layout");
    assert!(
        !doc.tree.ifc.ifc_root_registry.contains(&gone.0),
        "the removed root is no longer registered"
    );
    assert!(
        doc.tree.ifc.ifc_root_registry.contains(&p.0),
        "control: the attached root is"
    );
}

/// `remeasure_dirty_atomic_inlines` after a whole-document pass re-marked an
/// orphaned subtree. The orphans lose their marks at the detach (#1073), which
/// is what now keeps [`a_detached_atomic_inline_is_not_remeasured`]'s box from
/// being measured. But a whole-document pass (a theme change) marks detached
/// subtrees again, and a later edit inside the orphaned `inline-flex` queues
/// it in the dirty set with its mark in place: the connectivity filter there
/// (#1040) is what turns it away.
#[test]
fn a_remarked_detached_atomic_inline_is_not_remeasured() {
    let (mut doc, _p, em, flex) = detach_doc("");
    let chip = doc.tree.get(flex.0).unwrap().children[0];
    doc.set_text_content(em, "word");
    doc.resolve_layout(VP.0, VP.1);
    doc.recompute_all_styles_full();
    doc.resolve_layout(VP.0, VP.1);
    assert!(
        doc.tree.get(flex.0).unwrap().ifc_root.is_some(),
        "precondition: the whole-document pass marked the orphaned box again"
    );
    doc.set_text_content(NodeId(chip), "a chip edited while it is out");
    doc.tree.perf.reset();
    doc.resolve_layout(VP.0, VP.1);
    let s = doc.tree.perf.end_frame();
    expect(
        "re-marked detached atomic inline: remeasure",
        &s,
        &[(LayoutResolves, 1), (TaffyRootComputes, 1)],
    );
}

/// The whole-document pass (`compute_inline_block_layouts`, through
/// `inline_block_measure_roots`) after the same orphaning. That pass marks
/// every slab node, the orphaned `div`'s IFC included, so the `inline-flex`
/// is registered again and was measured: `inline_block_computes` 2 → 1.
#[test]
fn a_detached_atomic_inline_is_not_measured_by_the_whole_document_pass() {
    let (mut doc, _p, em, _flex) = detach_doc("");
    doc.set_text_content(em, "word");
    doc.resolve_layout(VP.0, VP.1);
    doc.recompute_all_styles_full();
    doc.tree.perf.reset();
    doc.resolve_layout(VP.0, VP.1);
    let s = doc.tree.perf.end_frame();
    expect(
        "detached atomic inline: whole-document pass",
        &s,
        &[
            (StyleResolves, 1),
            (ShapeMeasureIfc, 1),
            (ShapeIfcBuild, 1),
            (IfcSignatureChanges, 1),
            (LayoutResolves, 1),
            (IfcSetupPasses, 1),
            (IfcFullPasses, 1),
            (IfcFullTheme, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 1),
            (InlineBlockComputes, 1),
        ],
    );
}

/// The percentage re-measure (`resolve_percentage_inline_blocks`), which runs
/// after every root compute for a box with a percentage inline size. An
/// orphaned `width: 50%` `inline-flex` still named its IFC root, the orphaned
/// `div`, whose box kept the width it was last laid out at, so it was
/// re-measured against that width: `inline_block_computes` 2 → 1.
#[test]
fn a_detached_percentage_atomic_inline_is_not_remeasured() {
    let (mut doc, _p, em, _flex) = detach_doc("pct");
    doc.set_text_content(em, "word");
    doc.tree.perf.reset();
    doc.resolve_layout(VP.0, VP.1);
    let s = doc.tree.perf.end_frame();
    expect(
        "detached atomic inline: percentage",
        &s,
        &[
            (ShapeMeasureIfc, 1),
            (ShapeIfcBuild, 2),
            (ShapeAtomicInline, 1),
            (IfcMeasureInvalidations, 1),
            (IfcSignatureChanges, 1),
            (LayoutResolves, 1),
            (IfcSetupPasses, 1),
            (IfcScopedPasses, 1),
            (IfcScopeContainers, 1),
            (IfcScopeNodes, 2),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 1),
            (InlineBlockComputes, 1),
        ],
    );
}

/// Not measuring the orphan must not leave it stale: attached again, it is
/// sized as a fresh document of the same final state sizes it. Content is
/// appended inside it while it is in the document and then it is orphaned
/// before a layout measures it, so its cached measure is stale when it
/// leaves; optionally it changes again while out, and it is attached again
/// under a scoped pass or a whole-document one.
#[test]
fn a_detached_atomic_inline_is_sized_again_when_reattached() {
    for class in ["", "pct"] {
        for change_while_out in [false, true] {
            for whole_document in [false, true] {
                let case = format!(
                    "class {class:?}, changed while out {change_while_out}, \
                     whole-document pass {whole_document}"
                );
                let (mut doc, p, em, flex) = detach_doc(class);
                let x = el(&mut doc, flex, "div", "x");
                text(&mut doc, x, "grown while attached");
                doc.set_text_content(em, "word");
                doc.resolve_layout(VP.0, VP.1);
                if change_while_out {
                    let y = el(&mut doc, flex, "div", "y");
                    text(&mut doc, y, "and grown again while detached");
                }
                doc.append_child(p, flex);
                if whole_document {
                    doc.recompute_all_styles_full();
                }
                doc.resolve_layout(VP.0, VP.1);
                let got = {
                    let n = &doc.tree.nodes[flex.0];
                    (n.layout.width, n.layout.height)
                };

                let mut fresh = doc_with(DETACH_CSS);
                let body = fresh.body();
                let p2 = el(&mut fresh, body, "p", "");
                text(&mut fresh, p2, "before ");
                let em2 = el(&mut fresh, p2, "em", "ib");
                text(&mut fresh, em2, "word");
                let flex2 = el(&mut fresh, p2, "span", &format!("ifx {class}"));
                text(&mut fresh, flex2, "chip");
                let x2 = el(&mut fresh, flex2, "div", "x");
                text(&mut fresh, x2, "grown while attached");
                if change_while_out {
                    let y2 = el(&mut fresh, flex2, "div", "y");
                    text(&mut fresh, y2, "and grown again while detached");
                }
                fresh.resolve_layout(VP.0, VP.1);
                fresh.resolve_layout(VP.0, VP.1);
                let want = {
                    let n = &fresh.tree.nodes[flex2.0];
                    (n.layout.width, n.layout.height)
                };
                assert!(
                    want.0 > 100.0,
                    "{case}: positive control, the fresh box holds the text ({want:?})"
                );
                assert_eq!(got, want, "{case}: re-attached box vs a fresh layout");
            }
        }
    }
}

// ── a large grid of cards (#2136) ────────────────────────────────────────────

/// #2136's shape: `repeat(auto-fill, minmax(108px, 1fr))` with implicit
/// `auto` rows, inside a scroll container, each item (behind a `display:
/// contents` wrapper, as an rsx `for` builds it) a flex column holding a
/// thumbnail with an absolutely positioned `max-width: 100%` pill in its
/// corner, a name, and a flex row of a badge, a spacer and a count. Returns
/// the document and each card's count text.
fn card_grid(cards: usize) -> (RinchDocument, Vec<NodeId>) {
    let mut doc = doc_with(
        ".scroll { width: 380px; height: 260px; overflow-y: auto }
         .grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(108px, 1fr));
                 gap: 8px; padding: 4px }
         .card { display: flex; flex-direction: column; min-width: 0; overflow: hidden }
         .thumb { position: relative; height: 40px }
         .tl { position: absolute; top: 4px; left: 4px }
         .pill { display: inline-flex; max-width: 100%; height: 18px; line-height: 18px;
                 padding: 0 6px }
         .name { min-width: 0; overflow: hidden; white-space: nowrap; text-overflow: ellipsis }
         .meta { display: flex; align-items: center; gap: 4px; min-width: 0 }
         .spacer { flex: 1 1 auto }",
    );
    let body = doc.body();
    let scroll = el(&mut doc, body, "div", "scroll");
    let grid = el(&mut doc, scroll, "div", "grid");
    let mut counts = Vec::new();
    for i in 0..cards {
        let wrap = el(&mut doc, grid, "div", "");
        doc.set_attribute(wrap, "style", "display: contents");
        let card = el(&mut doc, wrap, "div", "card");
        let thumb = el(&mut doc, card, "div", "thumb");
        let tl = el(&mut doc, thumb, "span", "tl");
        let pill = el(&mut doc, tl, "span", "pill");
        text(&mut doc, pill, "3d");
        let name = el(&mut doc, card, "span", "name");
        text(&mut doc, name, &format!("Asset {i}.glb"));
        let meta = el(&mut doc, card, "span", "meta");
        let badge = el(&mut doc, meta, "span", "");
        text(&mut doc, badge, "v1");
        el(&mut doc, meta, "span", "spacer");
        counts.push(text(&mut doc, meta, &format!("{} uses", i % 7)));
    }
    doc.resolve_layout(VP.0, VP.1);
    doc.resolve_layout(VP.0, VP.1);
    doc.tree.perf.reset();
    (doc, counts)
}

/// Nothing in the grid changes: a text outside it does. Every card's pill
/// is a `max-width: 100%` atomic inline, which `resolve_percentage_inline_blocks`
/// used to lay out twice after every root compute whatever had moved — 2 x
/// `cards` `inline_block_computes` and as many re-shapes, on this frame (860
/// on #2136's 430 cards). They are recorded at the containing-block width they
/// were resolved against now, and this frame pays none; the same frame at
/// twice the cards is the same frame. A pill's containing block (its corner
/// box) narrowing below it — the positive control — resolves it again.
#[test]
fn percentage_pills_in_a_grid_are_not_remeasured_for_an_unrelated_change() {
    for cards in [12, 24] {
        let (mut doc, _) = card_grid(cards);
        let body = doc.body();
        let other = el(&mut doc, body, "div", "");
        let t = text(&mut doc, other, "elsewhere");
        doc.resolve_layout(VP.0, VP.1);
        doc.tree.perf.reset();
        doc.set_text_content(t, "elsewhere, changed");
        doc.resolve_layout(VP.0, VP.1);
        let s = doc.tree.perf.end_frame();
        expect(
            &format!("an unrelated text edit beside {cards} cards"),
            &s,
            &[
                (ShapeMeasureIfc, 1),
                (ShapeIfcBuild, 1),
                (IfcMeasureInvalidations, 3),
                (LayoutResolves, 1),
                (TaffyRootComputes, 1),
                (TaffyMeasureCalls, 1),
            ],
        );

        // The pill's containing block is its corner box: given a width of its
        // own, it resolves that pill again and no other: 3 computes, the
        // same at 12 cards and at 24.
        let tl = doc.query_selector_all(".tl")[3];
        doc.set_style(tl, "width", "10px");
        doc.resolve_layout(VP.0, VP.1);
        let s = doc.tree.perf.end_frame();
        assert_eq!(
            s.get(InlineBlockComputes),
            3,
            "positive control: a new containing-block width resolves that pill alone"
        );
    }
}

/// One card's count goes from "3 uses" to "4 uses": the grid's track sizing
/// asks every item again, and every item but the changed one is answered from
/// its Taffy cache — the frame measures that card's text alone, at either
/// number of cards. #2136 measured ~9,000 `shape_measure_text` for this edit
/// in Playweft's 430-card asset grid; that did not reproduce in a static
/// rinch-dom document of the same shape (this one, or one built from
/// Playweft's own stylesheet and mockup markup) at #2136's base revision or
/// at main, and this pins the cost it has here.
#[test]
fn one_changed_card_in_a_grid_measures_that_card_alone() {
    for cards in [12, 24] {
        let (mut doc, counts) = card_grid(cards);
        doc.set_text_content(counts[5], "4 uses");
        doc.resolve_layout(VP.0, VP.1);
        let s = doc.tree.perf.end_frame();
        expect(
            &format!("one card's count among {cards}"),
            &s,
            &[
                (ShapeMeasureText, 18),
                (IfcMeasureCacheHits, 17),
                (IfcMeasureInvalidations, 2),
                (LayoutResolves, 1),
                (TaffyRootComputes, 1),
                (TaffyMeasureCalls, 76),
            ],
        );
    }
}

/// The chain Playweft's asset grid sits in (#2136's live capture,
/// `repro-dom.json`): an absolutely placed panel host behind a `display:
/// contents` wrapper, a CSS-grid panel whose `minmax(0, 1fr)` row holds a
/// scrolling flex column whose children are `flex: none`, and in it the
/// card grid, every card behind the keyed `for`'s `display: contents`
/// wrapper. Returns the document and the card grid.
fn studio_card_grid(cards: usize) -> (RinchDocument, NodeId) {
    let mut doc = doc_with(
        "body { height: 100% }
         .studio { display: grid; grid-template-rows: 48px minmax(0, 1fr) 28px;
                   height: 900px; min-width: 640px; overflow: hidden }
         .dock { position: relative; display: flex; min-width: 0; min-height: 0 }
         .host { position: absolute; left: 0; top: 0; width: 0; height: 0 }
         .hosted { position: absolute; left: 265px; top: 557px; width: 434px; height: 267px;
                   display: flex; flex-direction: column; overflow: hidden }
         .panel { display: grid; flex: 1 1 auto; min-width: 0; min-height: 0;
                  grid-template-columns: minmax(0, 1fr);
                  grid-template-rows: 40px minmax(0, 1fr) 33px }
         .well { grid-row: 2; display: flex; flex-direction: column; gap: 8px; padding: 8px;
                 min-width: 0; min-height: 0; overflow: auto }
         .well > * { flex: none }
         .grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(108px, 1fr));
                 gap: 8px; padding: 4px; min-width: 0 }
         .card { display: flex; flex-direction: column; min-width: 0; overflow: hidden }
         .thumb { height: 60px }
         .meta { display: flex; align-items: center; gap: 4px; min-width: 0 }
         .spacer { flex: 1 1 auto }",
    );
    let contents = |doc: &mut RinchDocument, parent: NodeId| {
        let w = el(doc, parent, "div", "");
        doc.set_attribute(w, "style", "display: contents");
        w
    };
    let body = doc.body();
    let c0 = contents(&mut doc, body);
    let studio = el(&mut doc, c0, "div", "studio");
    el(&mut doc, studio, "div", "");
    let dock = el(&mut doc, studio, "div", "dock");
    let host = el(&mut doc, dock, "div", "host");
    let c1 = contents(&mut doc, host);
    let hosted = el(&mut doc, c1, "div", "hosted");
    let panel = el(&mut doc, hosted, "aside", "panel");
    let tools = el(&mut doc, panel, "div", "");
    text(&mut doc, tools, "Assets");
    let well = el(&mut doc, panel, "div", "well");
    let grid = el(&mut doc, well, "div", "grid");
    for i in 0..cards {
        let w = contents(&mut doc, grid);
        card(&mut doc, w, i);
    }
    doc.resolve_layout(1440.0, 900.0);
    doc.resolve_layout(1440.0, 900.0);
    doc.tree.perf.reset();
    (doc, grid)
}

/// One card of [`studio_card_grid`]: a thumbnail, a name, and a flex row of
/// a spacer and a count.
fn card(doc: &mut RinchDocument, parent: NodeId, i: usize) {
    let card = el(doc, parent, "div", "card");
    el(doc, card, "div", "thumb");
    let name = el(doc, card, "span", "");
    text(doc, name, &format!("Asset {i}.glb"));
    let meta = el(doc, card, "span", "meta");
    el(doc, meta, "span", "spacer");
    text(doc, meta, &format!("{} uses", i % 7));
}

/// A card is appended to a grid whose items are each behind a keyed `for`'s
/// `display: contents` wrapper, and two wrappers trade places. Each is a
/// scoped structural pass whose scope holds every wrapper in the grid, and
/// `sync_display_contents` used to rebuild the grid's Taffy child list for
/// each of them and **mark every item dirty**: every card's cache cleared,
/// every card's text measured again (10,892 `shape_measure_text` on #2136's
/// 430-card chain; the count on main at 24 and 48 cards is in the PR). A list
/// the splice leaves as it was is now left alone, and only an item new to the
/// list is dirtied: appending measures the new card, a swap measures nothing
/// whose inputs did not change, at either number of cards.
#[test]
fn a_structural_change_in_a_grid_of_contents_wrappers_measures_only_what_moved() {
    for cards in [24, 48] {
        let (mut doc, grid) = studio_card_grid(cards);
        let w = doc.create_element("div");
        doc.set_attribute(w, "style", "display: contents");
        card(&mut doc, w, cards);
        doc.append_child(grid, w);
        doc.resolve_layout(1440.0, 900.0);
        let s = doc.tree.perf.end_frame();
        // The scope is the grid's region: every wrapper and card, 2 a card.
        let scope_nodes = 2 * cards as u64 + 9;
        expect(
            &format!("a card appended among {cards}"),
            &s,
            &[
                (StyleResolves, 7),
                (ElementsCascaded, 6),
                (StyleNodesVisited, 6),
                (TaffyStyleSyncs, 6),
                (TaffyStyleChanges, 6),
                (ShapeMeasureIfc, 4),
                (IfcRebreakAtWidth, 1),
                (ShapeMeasureText, 18),
                (ShapeIfcBuild, 1),
                (IfcMeasureCacheHits, 9),
                (IfcMeasureInvalidations, 8),
                (IfcSignatureChanges, 1),
                (LayoutResolves, 1),
                (IfcSetupPasses, 1),
                (IfcScopedPasses, 1),
                (IfcScopeContainers, 6),
                (IfcScopeNodes, scope_nodes),
                // A flex or grid item's own text gets its Taffy leaf on its first
                // layout, not at creation (`text_leaf.rs`).
                (TextLeavesMade, 1),
                (TaffyRootComputes, 1),
                (TaffyMeasureCalls, 87),
            ],
        );

        let kids = doc.tree.nodes[grid.0].children.clone();
        doc.insert_before(grid, NodeId(kids[11]), NodeId(kids[10]));
        doc.resolve_layout(1440.0, 900.0);
        let s = doc.tree.perf.end_frame();
        // The two cards change cells of the same size, so their Taffy caches
        // still answer most of what is asked (with nine entries a node it was
        // 36 shapes). Their cells' unrounded widths differ by a fraction of a
        // pixel, and each card's lines fit both, so neither paint layout is
        // built (`ifc::WidthKeep`, #3243; both were until then).
        expect(
            &format!("two wrappers swapped among {cards}"),
            &s,
            &[
                (ShapeMeasureIfc, 1),
                (ShapeMeasureText, 8),
                (IfcMeasureCacheHits, 5),
                (IfcMeasureInvalidations, 1),
                (LayoutResolves, 1),
                (IfcSetupPasses, 1),
                (IfcScopedPasses, 1),
                (IfcScopeContainers, 6),
                (IfcScopeNodes, scope_nodes),
                (TaffyRootComputes, 1),
                (TaffyMeasureCalls, 45),
            ],
        );
    }
}

/// Playweft's asset panel as its live capture has it (#2136,
/// `repro-dom.json`), down to what makes each card be asked at four column
/// widths: a CSS-grid panel (`minmax(0, 1fr)` column, `auto` rows) in an
/// absolutely placed flex host, whose toolbar is wider at max-content than the
/// panel; the scrolling flex column with `flex: none` children; and the card
/// grid, one of whose names is wider at max-content than a column. Returns
/// the document and every card's count text.
fn probed_card_grid(cards: usize) -> (RinchDocument, Vec<NodeId>) {
    let mut doc = doc_with(
        "body { height: 100% }
         .hosted { position: absolute; left: 265px; top: 557px; width: 434px; height: 267px;
                   display: flex; flex-direction: column; overflow: hidden }
         .panel { display: grid; flex: 1 1 auto; min-width: 0; min-height: 0;
                  grid-template-columns: minmax(0, 1fr);
                  grid-template-rows: auto auto minmax(0, 1fr) auto }
         .tools { height: 40px }
         .wide { display: inline-block; width: 380px; height: 10px }
         .well { display: flex; flex-direction: column; gap: 8px; padding: 8px;
                 min-width: 0; min-height: 0; overflow: auto }
         .well > * { flex: none }
         .grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(108px, 1fr));
                 gap: 8px; padding: 4px; min-width: 0 }
         .card { display: flex; flex-direction: column; min-width: 0; overflow: hidden }
         .thumb { height: 60px }
         .name { min-width: 0; overflow: hidden; white-space: nowrap; text-overflow: ellipsis }
         .meta { display: flex; align-items: center; gap: 4px; min-width: 0 }
         .spacer { flex: 1 1 auto }",
    );
    let body = doc.body();
    let hosted = el(&mut doc, body, "div", "hosted");
    let panel = el(&mut doc, hosted, "aside", "panel");
    let tools = el(&mut doc, panel, "div", "tools");
    el(&mut doc, tools, "span", "wide");
    let folders = el(&mut doc, panel, "div", "");
    text(&mut doc, folders, "Folders");
    let well = el(&mut doc, panel, "div", "well");
    let foot = el(&mut doc, panel, "div", "");
    text(&mut doc, foot, "foot");
    let grid = el(&mut doc, well, "div", "grid");
    let mut counts = Vec::new();
    for i in 0..cards {
        let w = el(&mut doc, grid, "div", "");
        doc.set_attribute(w, "style", "display: contents");
        let card = el(&mut doc, w, "div", "card");
        el(&mut doc, card, "div", "thumb");
        let name = el(&mut doc, card, "span", "name");
        let label = if i == 3 {
            "A much longer asset name that is wide".to_string()
        } else {
            format!("Asset {i}")
        };
        text(&mut doc, name, &label);
        let meta = el(&mut doc, card, "span", "meta");
        let c = doc.create_comment("for");
        doc.append_child(meta, c);
        el(&mut doc, meta, "span", "spacer");
        counts.push(text(&mut doc, meta, &format!("{} uses", 10 + i % 80)));
    }
    doc.resolve_layout(1440.0, 900.0);
    doc.resolve_layout(1440.0, 900.0);
    doc.tree.perf.reset();
    (doc, counts)
}

/// One card's count edited, same width, in [`probed_card_grid`] (#2136's live
/// trigger). Each card is asked ten distinct sizes a layout — its min- and
/// max-content widths, and its height under a min- and a max-content
/// constraint at four column widths (the min-content probe's, the
/// max-content probe's, the narrower panel probe's and the final one) — and
/// Taffy kept nine per node, with clock eviction: every card missed every
/// size on every layout that recomputed the grid, and measured its text
/// again (Playweft, 430 cards: 15,242 `shape_measure_text`, 63,369
/// `taffy_measure_calls`, 402 ms; the count at 24 and 48 cards here is in the
/// PR). The taffy fork keeps sixteen now (`dependencies.md`, "Taffy Fork",
/// item 6): the edit measures that card's text, at either number of cards.
///
/// The second edit is a checked write (#3313): the first armed the count's
/// measure log. Its new text is wider ("89" against "88" in Inter's
/// proportional figures), so the check finds a changed answer and the
/// compute runs; the answers the check took are put in the leaf's cache, so
/// nothing is shaped twice, and the check, which replays the box's final
/// layout last, stops at the first changed answer: two shapes and two
/// measure calls fewer than the first edit. It forgets no IFC root's measures:
/// the count is a text leaf, and the first edit's two invalidations were of
/// its parent, `.meta`, which holds no IFC.
#[test]
fn a_label_edit_in_a_grid_probed_at_four_widths_measures_one_card() {
    for cards in [24, 48] {
        let (mut doc, counts) = probed_card_grid(cards);
        // Twice: the second edit is the steady state, where the thrash was.
        for (label, shapes, hits, calls, checked) in [
            ("88 uses", 24, 17, 114, false),
            ("89 uses", 22, 16, 111, true),
        ] {
            doc.set_text_content(counts[10], label);
            doc.resolve_layout(1440.0, 900.0);
            let s = doc.tree.perf.end_frame();
            let mut frame = vec![
                (ShapeMeasureText, shapes),
                (IfcMeasureCacheHits, hits),
                (LayoutResolves, 1),
                (TaffyRootComputes, 1),
                (TaffyMeasureCalls, calls),
                (AbsBoxesVisited, 1),
            ];
            frame.push(if checked {
                (TextWritesRelaidOut, 1)
            } else {
                (IfcMeasureInvalidations, 2)
            });
            expect(
                &format!("a count edited to {label:?} among {cards}"),
                &s,
                &frame,
            );
        }
    }
}

// ── inline_block_computes: keyword atomic inlines (#691) ─────────────────────

/// A `fit-content` atomic inline is sized by three computes (its max-content,
/// its min-content, and the pinned pass) and a `stretch` one by one, once its
/// containing block has a width (`resolve_percentage_inline_blocks`). Before
/// the review of #1281 that ran after **every** root compute, so twenty such
/// boxes cost 60 + 20 detached computes on a frame that changed something
/// else entirely. They are cached on the containing block's width now: the
/// unrelated change pays **none**, and a change of that width (the second
/// frame, the positive control) pays them all again.
#[test]
fn fit_content_inline_blocks_are_not_remeasured_for_an_unrelated_change() {
    const N: usize = 10;
    let mut doc = doc_with(
        ".cb { width: 300px; font-size: 0; line-height: 0 }
         .fit { display: inline-block; width: fit-content }
         .str { display: inline-block; width: stretch }
         .c { display: inline-block; width: 100px; height: 20px }
         .other { height: 10px }",
    );
    let body = doc.body();
    let cb = el(&mut doc, body, "div", "cb");
    for class in ["fit", "str"] {
        for _ in 0..N {
            let k = el(&mut doc, cb, "span", class);
            el(&mut doc, k, "span", "c");
            el(&mut doc, k, "span", "c");
        }
    }
    let other = el(&mut doc, body, "div", "other");
    doc.resolve_layout(VP.0, VP.1);
    doc.resolve_layout(VP.0, VP.1);
    doc.tree.perf.reset();

    doc.set_style(other, "width", "50px");
    doc.resolve_layout(VP.0, VP.1);
    let s = doc.tree.perf.end_frame();
    expect(
        "an unrelated width change",
        &s,
        &[
            (StyleResolves, 1),
            (ElementsCascaded, 1),
            (StyleNodesVisited, 1),
            (StyleInvalidations, 1),
            (TaffyStyleSyncs, 1),
            (TaffyStyleChanges, 1),
            (LayoutResolves, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 1),
        ],
    );

    doc.set_style(cb, "width", "150px");
    doc.resolve_layout(VP.0, VP.1);
    let s = doc.tree.perf.end_frame();
    // 10 fit-content boxes x 3 + 10 stretch boxes x 1.
    expect(
        "the containing block's width changes",
        &s,
        &[
            (StyleResolves, 1),
            (ElementsCascaded, 1),
            (StyleNodesVisited, 21),
            (StyleInvalidations, 1),
            (TaffyStyleSyncs, 1),
            (TaffyStyleChanges, 1),
            (ShapeMeasureIfc, 2),
            (ShapeIfcBuild, 21),
            (ShapeAtomicInline, 40),
            (IfcMeasureInvalidations, 20),
            (LayoutResolves, 1),
            (TaffyRootComputes, 2),
            // 4 → 2 and the 2 cache hits gone with #1260: `<body>`'s flex
            // basis is no longer measured, so the content is asked once.
            (TaffyMeasureCalls, 2),
            (InlineBlockComputes, 40),
        ],
    );
}

/// `shape_form_control_label`: `form_control.rs` `cached_label_width` (a
/// `submit`/`reset`/`button` label's or a date/time/`file` picker's
/// representative-string shape, #1195, review of #1302). A colour-only
/// restyle reshapes neither; a font-size change reshapes both.
#[test]
fn a_form_control_label_is_shaped_only_when_the_font_changes() {
    let mut doc = doc_with("");
    let body = doc.body();
    let submit = el(&mut doc, body, "input", "");
    doc.set_attribute(submit, "type", "submit");
    let date = el(&mut doc, body, "input", "");
    doc.set_attribute(date, "type", "date");
    doc.resolve_layout(VP.0, VP.1);
    doc.resolve_layout(VP.0, VP.1);
    doc.tree.perf.reset();

    doc.set_style(submit, "color", "red");
    doc.set_style(date, "color", "red");
    doc.resolve_layout(VP.0, VP.1);
    let s = doc.tree.perf.end_frame();
    expect(
        "form control label colour restyle",
        &s,
        &[
            (StyleResolves, 1),
            (ElementsCascaded, 2),
            (StyleNodesVisited, 2),
            (StyleInvalidations, 2),
            (TaffyStyleSyncs, 2),
            (ShapeIfcBuild, 1),
            (IfcMeasureInvalidations, 2),
            (LayoutResolves, 1),
            (LayoutSkippedTextOnly, 1),
        ],
    );

    doc.set_style(submit, "font-size", "20px");
    doc.set_style(date, "font-size", "20px");
    doc.resolve_layout(VP.0, VP.1);
    let s = doc.tree.perf.end_frame();
    expect(
        "form control label font-size change",
        &s,
        &[
            (StyleResolves, 1),
            (ElementsCascaded, 2),
            (StyleNodesVisited, 2),
            (StyleInvalidations, 2),
            (TaffyStyleSyncs, 2),
            (ShapeMeasureIfc, 1),
            (ShapeIfcBuild, 1),
            (ShapeFormControlLabel, 2),
            (IfcMeasureInvalidations, 4),
            (LayoutResolves, 1),
            (TaffyRootComputes, 1),
            // 3 → 1 and no cache hits since #1260: `<body>`'s flex basis is
            // no longer measured.
            (TaffyMeasureCalls, 1),
            (InlineBlockComputes, 2),
        ],
    );
}

// ── inline_font_family_resolves ─────────────────────────────────────────────

/// A `<span>` that declares no `font-family` of its own inherits the root's
/// unchanged — `inline_style_props` skips `fonts::parley_font_family`
/// entirely for it (review of #1326's perf finding). `inline_font_family_resolves`
/// is absent from the baseline below, i.e. `0`.
#[test]
fn a_spans_unchanged_font_family_resolves_nothing() {
    let mut doc = doc_with("");
    doc.tree.perf.reset();
    let body = doc.body();
    let p = el(&mut doc, body, "div", "");
    let span = el(&mut doc, p, "span", "");
    text(&mut doc, span, "hello");
    let s = cold_frame(&mut doc);
    expect(
        "unchanged font-family span",
        &s,
        &[
            (StyleResolves, 3),
            (ElementsCascaded, 4),
            (StyleNodesVisited, 4),
            (FullStyleWalks, 1),
            (TaffyStyleSyncs, 4),
            (TaffyStyleChanges, 3),
            (ShapeMeasureIfc, 1),
            (ShapeIfcBuild, 1),
            (IfcMeasureInvalidations, 3),
            (IfcSignatureChanges, 1),
            (LayoutResolves, 2),
            (LayoutSkippedPaintOnly, 1),
            (IfcSetupPasses, 1),
            (IfcFullPasses, 1),
            (IfcFullInitial, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 1),
            (PaintNodesVisited, 2),
            (StackingOrderBuilds, 1),
        ],
    );
}

/// A `<span style="font-family: monospace">` whose family differs from the
/// root's resolves it exactly once per `build_inline_layout` rebuild (one for
/// the measure, one for the painted layout) — the counter this PR adds to
/// prove the skip above is not a tautology: something still fires when the
/// family actually changes.
#[test]
fn a_spans_changed_font_family_resolves_once_per_rebuild() {
    let mut doc = doc_with("");
    doc.tree.perf.reset();
    let body = doc.body();
    let p = el(&mut doc, body, "div", "");
    let span = el(&mut doc, p, "span", "");
    doc.set_attribute(span, "style", "font-family: monospace");
    text(&mut doc, span, "hello");
    let s = cold_frame(&mut doc);
    expect(
        "changed font-family span",
        &s,
        &[
            (StyleResolves, 3),
            (ElementsCascaded, 5),
            (StyleNodesVisited, 5),
            (StyleInvalidations, 1),
            (FullStyleWalks, 1),
            (TaffyStyleSyncs, 5),
            (TaffyStyleChanges, 3),
            (InlineFontFamilyResolves, 2),
            (ShapeMeasureIfc, 1),
            (ShapeIfcBuild, 1),
            (IfcMeasureInvalidations, 3),
            (IfcSignatureChanges, 1),
            (LayoutResolves, 2),
            (LayoutSkippedPaintOnly, 1),
            (IfcSetupPasses, 1),
            (IfcFullPasses, 1),
            (IfcFullInitial, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 1),
            (PaintNodesVisited, 2),
            (StackingOrderBuilds, 1),
        ],
    );
}

// ── abs_containing_block_passes ────────────────────────────────────────────

/// `.cb` (positioned, 200x100) > `.mid` (static, 100x50) > `.abs`, whose
/// containing block is therefore an ancestor Taffy does not lay it out in
/// (#386). Returns the document and `.cb`.
fn absolute_under_a_grandparent(abs_css: &str) -> (RinchDocument, NodeId) {
    let mut doc = doc_with(&format!(
        ".cb {{ position: relative; width: 200px; height: 100px; }}
         .mid {{ width: 100px; height: 50px; margin-left: 20px; }}
         .abs {{ position: absolute; {abs_css} }}
         .kid {{ width: 50%; height: 50%; }}"
    ));
    doc.tree.perf.reset();
    let body = doc.body();
    let cb = el(&mut doc, body, "div", "cb");
    let mid = el(&mut doc, cb, "div", "mid");
    let abs = el(&mut doc, mid, "div", "abs");
    el(&mut doc, abs, "div", "kid");
    (doc, cb)
}

/// The only site of `abs_containing_block_passes`: `resolve_layout`'s
/// fixpoint, when `resolve_ancestor_absolutes` rewrote a Taffy style.
///
/// A box sized by its containing block (`inset: 0`) pays **one** extra root
/// compute when that block comes out of a compute at a size the box was not
/// baked for: the document's first layout (the block had no size yet), and a
/// resize of the block. A pass in which the block keeps its size — here a
/// viewport-height change, which re-syncs every absolute box's Taffy style —
/// pays none: the style site bakes the size the block already has.
#[test]
fn an_absolute_box_under_a_non_parent_containing_block_pays_one_compute_per_resize() {
    let (mut doc, cb) = absolute_under_a_grandparent("inset: 0;");
    let s = cold_frame(&mut doc);
    expect(
        "abs under a grandparent, cold",
        &s,
        &[
            (StyleResolves, 5),
            (ElementsCascaded, 6),
            (StyleNodesVisited, 6),
            (FullStyleWalks, 1),
            (TaffyStyleSyncs, 7),
            (TaffyStyleChanges, 6),
            (IfcMeasureInvalidations, 4),
            (LayoutResolves, 2),
            (LayoutSkippedPaintOnly, 1),
            (IfcSetupPasses, 1),
            (IfcFullPasses, 1),
            (IfcFullInitial, 1),
            (TaffyRootComputes, 2),
            (TaffyMeasureCalls, 2),
            (AbsContainingBlockPasses, 1),
            (AbsBoxesVisited, 3),
            (PaintNodesVisited, 5),
            (StackingOrderBuilds, 1),
        ],
    );

    doc.tree.perf.reset();
    doc.resolve_layout(VP.0, VP.1 + 20.0);
    let s = doc.tree.perf.end_frame();
    expect(
        "abs under a grandparent, a pass that leaves the block alone",
        &s,
        &[
            (StyleResolves, 1),
            (TaffyStyleSyncs, 1),
            (LayoutResolves, 1),
            (TaffyRootComputes, 1),
            (AbsBoxesVisited, 2),
        ],
    );

    doc.set_attribute(cb, "style", "width: 240px");
    doc.tree.perf.reset();
    doc.resolve_layout(VP.0, VP.1 + 20.0);
    let s = doc.tree.perf.end_frame();
    expect(
        "abs under a grandparent, the block resized",
        &s,
        &[
            (StyleResolves, 1),
            (ElementsCascaded, 1),
            (StyleNodesVisited, 2),
            (StyleInvalidations, 1),
            (TaffyStyleSyncs, 1),
            (TaffyStyleChanges, 2),
            (LayoutResolves, 1),
            (TaffyRootComputes, 2),
            (TaffyMeasureCalls, 1),
            (AbsContainingBlockPasses, 1),
            (AbsBoxesVisited, 3),
        ],
    );
}

/// The same document with a box whose **size** does not depend on its
/// containing block: it is placed against the block and never re-sized, so
/// neither the first layout nor a resize of the block runs a second compute.
#[test]
fn a_position_only_absolute_box_under_a_grandparent_pays_no_compute() {
    let (mut doc, cb) =
        absolute_under_a_grandparent("right: 5px; bottom: 5px; width: 40px; height: 20px;");
    let s = cold_frame(&mut doc);
    expect(
        "position-only abs under a grandparent, cold",
        &s,
        &[
            (StyleResolves, 5),
            (ElementsCascaded, 6),
            (StyleNodesVisited, 6),
            (FullStyleWalks, 1),
            (TaffyStyleSyncs, 7),
            (TaffyStyleChanges, 5),
            (IfcMeasureInvalidations, 4),
            (LayoutResolves, 2),
            (LayoutSkippedPaintOnly, 1),
            (IfcSetupPasses, 1),
            (IfcFullPasses, 1),
            (IfcFullInitial, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 1),
            (AbsBoxesVisited, 2),
            (PaintNodesVisited, 5),
            (StackingOrderBuilds, 1),
        ],
    );

    doc.set_attribute(cb, "style", "width: 240px");
    doc.tree.perf.reset();
    doc.resolve_layout(VP.0, VP.1);
    let s = doc.tree.perf.end_frame();
    expect(
        "position-only abs under a grandparent, the block resized",
        &s,
        &[
            (StyleResolves, 1),
            (ElementsCascaded, 1),
            (StyleNodesVisited, 2),
            (StyleInvalidations, 1),
            (TaffyStyleSyncs, 1),
            (TaffyStyleChanges, 1),
            (LayoutResolves, 1),
            (TaffyRootComputes, 1),
            (AbsBoxesVisited, 2),
        ],
    );
}

// ── abs_boxes_visited ──────────────────────────────────────────────────────

/// A 100px-high scroller of twenty 20px rows, each holding a 4px leaf and one
/// absolute badge. Returns the document, the scroller and the first leaf.
///
/// - `direct`: each row is `position: relative` and the badge is its child —
///   Taffy's own answer, the ordinary badge;
/// - `ancestor`: the same row with a static wrapper around the badge, so the
///   row is a containing block Taffy does not know (#386);
/// - `icb`: nothing is positioned, so every badge resolves against the
///   initial containing block from inside the scroller (#204).
fn badge_rows(variant: &str) -> (RinchDocument, NodeId, NodeId) {
    let row_position = if variant == "icb" {
        ""
    } else {
        "position: relative;"
    };
    let mut doc = doc_with(&format!(
        ".s {{ height: 100px; width: 300px; overflow: auto; }}
         .row {{ {row_position} height: 20px; }}
         .leaf {{ height: 4px; }}
         .badge {{ position: absolute; right: 5px; top: 2px; width: 10px; height: 10px; }}"
    ));
    let body = doc.body();
    let s = el(&mut doc, body, "div", "s");
    let mut first_leaf = None;
    for _ in 0..20 {
        let row = el(&mut doc, s, "div", "row");
        let leaf = el(&mut doc, row, "div", "leaf");
        first_leaf.get_or_insert(leaf);
        let holder = if variant == "ancestor" {
            el(&mut doc, row, "div", "")
        } else {
            row
        };
        el(&mut doc, holder, "div", "badge");
    }
    doc.resolve_layout(VP.0, VP.1);
    doc.resolve_layout(VP.0, VP.1);
    (doc, s, first_leaf.unwrap())
}

/// One leaf's margin changes and the document is laid out: no containing
/// block resizes, so no badge is re-sized or moves.
fn badge_relayout(doc: &mut RinchDocument, leaf: NodeId) -> FrameStats {
    doc.tree.perf.reset();
    let next = if doc.get_attribute(leaf, "style").is_some() {
        "margin-right: 3px"
    } else {
        "margin-left: 3px"
    };
    doc.set_attribute(leaf, "style", next);
    doc.resolve_layout(VP.0, VP.1);
    doc.tree.perf.end_frame()
}

/// The scroller scrolls by 7px; no layout runs.
fn badge_scroll(doc: &mut RinchDocument, scroller: NodeId) -> FrameStats {
    doc.tree.perf.reset();
    doc.set_scroll_top(scroller, 7.0);
    doc.tree.perf.end_frame()
}

/// The contract the review of #1409 asked for: the passes that resolve an
/// absolute box against a containing block Taffy does not know cost
/// **nothing** where there is no such box. Twenty badges that are children of
/// their own positioned row are looked at by none of them — not by a layout,
/// not by a scroll (`abs_boxes_visited` is absent from both frames). When
/// every absolute node was in one registry, each was classified twice per
/// layout and once per scroll.
#[test]
fn absolute_children_of_their_positioned_parent_are_in_no_out_of_flow_pass() {
    let (mut doc, scroller, leaf) = badge_rows("direct");
    let s = badge_relayout(&mut doc, leaf);
    expect(
        "direct badges, a leaf restyled",
        &s,
        &[
            (StyleResolves, 1),
            (ElementsCascaded, 1),
            (StyleNodesVisited, 1),
            (StyleInvalidations, 1),
            (TaffyStyleSyncs, 1),
            (TaffyStyleChanges, 1),
            (LayoutResolves, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 1),
        ],
    );
    let s = badge_scroll(&mut doc, scroller);
    expect("direct badges, the scroller scrolled", &s, &[]);
}

/// Twenty badges each resolved against a non-parent ancestor (its row). A
/// layout looks at each twice — the size check after the compute and the
/// placement as it is read back — and re-sizes none; nothing on the way to a
/// row moved late, so there is no second placement. A scroll of the scroller
/// looks at none: it holds the rows, and lies between no badge and its
/// containing block.
#[test]
fn ancestor_resolved_boxes_are_visited_twice_per_layout_and_not_by_an_outer_scroll() {
    let (mut doc, scroller, leaf) = badge_rows("ancestor");
    let s = badge_relayout(&mut doc, leaf);
    expect(
        "ancestor badges, a leaf restyled",
        &s,
        &[
            (StyleResolves, 1),
            (ElementsCascaded, 1),
            (StyleNodesVisited, 1),
            (StyleInvalidations, 1),
            (TaffyStyleSyncs, 1),
            (TaffyStyleChanges, 1),
            (LayoutResolves, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 1),
            (AbsBoxesVisited, 40),
        ],
    );
    let s = badge_scroll(&mut doc, scroller);
    expect("ancestor badges, the scroller scrolled", &s, &[]);
}

/// Twenty badges with no positioned ancestor, written inside a scroller: the
/// initial containing block is theirs, and the scroller is between each and
/// it. A layout looks at each once (the placement as it is read back; there
/// is no size check, the viewport's size is known before the compute), and a
/// scroll of the scroller at each once — every one of them has to be written
/// again to stay where it is. A layout that clamps the scroller's offset
/// looks at each twice: the read-back placed them against the old offset.
#[test]
fn icb_boxes_inside_a_scroller_are_visited_once_per_layout_and_once_per_scroll() {
    let (mut doc, scroller, leaf) = badge_rows("icb");
    let s = badge_relayout(&mut doc, leaf);
    expect(
        "icb badges, a leaf restyled",
        &s,
        &[
            (StyleResolves, 1),
            (ElementsCascaded, 1),
            (StyleNodesVisited, 1),
            (StyleInvalidations, 1),
            (TaffyStyleSyncs, 1),
            (TaffyStyleChanges, 1),
            (LayoutResolves, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 1),
            (AbsBoxesVisited, 20),
        ],
    );
    let s = badge_scroll(&mut doc, scroller);
    expect(
        "icb badges, the scroller scrolled",
        &s,
        &[(AbsBoxesVisited, 20)],
    );

    // Scrolled to the end, then the content shrinks: the clamp pulls the
    // offset in after the boxes were placed.
    doc.set_scroll_top(scroller, 300.0);
    doc.tree.perf.reset();
    let row = NodeId(doc.tree.get(leaf.0).unwrap().parent.unwrap());
    doc.set_attribute(row, "style", "height: 5px");
    doc.resolve_layout(VP.0, VP.1);
    let s = doc.tree.perf.end_frame();
    assert_eq!(doc.tree.get(scroller.0).unwrap().scroll_offset.1, 285.0);
    expect(
        "icb badges, a layout that clamps the scroll",
        &s,
        &[
            (StyleResolves, 1),
            (ElementsCascaded, 1),
            (StyleNodesVisited, 3),
            (StyleInvalidations, 1),
            (TaffyStyleSyncs, 1),
            (TaffyStyleChanges, 1),
            (LayoutResolves, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 2),
            (AbsBoxesVisited, 40),
        ],
    );

    // The next layout clamps nothing, and is back to one look per box.
    let s = badge_relayout(&mut doc, leaf);
    expect(
        "icb badges, the layout after the clamp",
        &s,
        &[
            (StyleResolves, 1),
            (ElementsCascaded, 1),
            (StyleNodesVisited, 1),
            (StyleInvalidations, 1),
            (TaffyStyleSyncs, 1),
            (TaffyStyleChanges, 1),
            (LayoutResolves, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 1),
            (AbsBoxesVisited, 20),
        ],
    );

    // The scroller becomes positioned: it is every badge's containing block
    // now, so its own scroll carries them and it lies between none of them
    // and their containing block any more. Its flag from the layouts above
    // must not outlive them.
    doc.set_attribute(scroller, "style", "position: relative");
    doc.resolve_layout(VP.0, VP.1);
    doc.tree.perf.reset();
    doc.set_scroll_top(scroller, 40.0);
    let s = doc.tree.perf.end_frame();
    expect(
        "icb badges, their scroller now the containing block",
        &s,
        &[],
    );
}

/// A box that stops being ancestor-resolved — its static parent becomes
/// positioned, so Taffy's own answer is right again — leaves
/// `OutOfFlowState::ancestor_absolutes` on the next layout and is looked at by no
/// pass after it.
#[test]
fn a_box_that_stops_being_ancestor_resolved_leaves_the_passes() {
    let (mut doc, cb) =
        absolute_under_a_grandparent("right: 5px; bottom: 5px; width: 40px; height: 20px;");
    cold_frame(&mut doc);
    let mid = NodeId(doc.tree.get(cb.0).unwrap().children[0]);
    doc.set_attribute(mid, "style", "position: relative");
    doc.resolve_layout(VP.0, VP.1);

    doc.tree.perf.reset();
    doc.resolve_layout(VP.0, VP.1 + 20.0);
    let s = doc.tree.perf.end_frame();
    expect(
        "once ancestor-resolved, now its parent's: a later layout",
        &s,
        &[
            (StyleResolves, 1),
            (TaffyStyleSyncs, 1),
            (LayoutResolves, 1),
            (TaffyRootComputes, 1),
        ],
    );
}

// ── a containing block that is an inline span (#631) ───────────────────────

/// Twenty 20px lines in a 100px-high scroller, each `a <span rel>b[badge]</span>`
/// with a 4px leaf under the last. The span is each badge's containing block
/// and has no box: it is measured in its line. Returns the document, the
/// scroller, the leaf and the first span's text.
fn span_badge_rows(badge_css: &str) -> (RinchDocument, NodeId, NodeId, NodeId) {
    let mut doc = doc_with(&format!(
        ".s {{ height: 100px; width: 300px; overflow: auto; }}
         .line {{ height: 20px; }}
         .rel {{ position: relative; }}
         .leaf {{ height: 4px; }}
         .badge {{ position: absolute; {badge_css} }}"
    ));
    let body = doc.body();
    let s = el(&mut doc, body, "div", "s");
    let mut first_text = None;
    for _ in 0..20 {
        let line = el(&mut doc, s, "div", "line");
        text(&mut doc, line, "a ");
        let span = el(&mut doc, line, "span", "rel");
        let t = text(&mut doc, span, "b");
        first_text.get_or_insert(t);
        el(&mut doc, span, "div", "badge");
    }
    let leaf = el(&mut doc, s, "div", "leaf");
    doc.resolve_layout(VP.0, VP.1);
    doc.resolve_layout(VP.0, VP.1);
    (doc, s, leaf, first_text.unwrap())
}

/// A badge hung from a span by its position alone. A layout looks at each
/// four times — the size check after the compute, the placement as it is
/// read back, and both again once the lines the span is measured in are
/// built — and runs **one** compute: no size depends on the span. A scroll of
/// the scroller looks at none (it holds the lines; each badge's chain ends at
/// its own line's block).
#[test]
fn position_only_boxes_hung_from_a_span_cost_no_compute() {
    let (mut doc, scroller, leaf, _) =
        span_badge_rows("right: 2px; top: 2px; width: 6px; height: 6px;");
    let s = badge_relayout(&mut doc, leaf);
    expect(
        "span badges, a leaf restyled",
        &s,
        &[
            (StyleResolves, 1),
            (ElementsCascaded, 1),
            (StyleNodesVisited, 1),
            (StyleInvalidations, 1),
            (TaffyStyleSyncs, 1),
            (TaffyStyleChanges, 1),
            (LayoutResolves, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 1),
            (AbsBoxesVisited, 80),
        ],
    );
    let s = badge_scroll(&mut doc, scroller);
    expect("span badges, the scroller scrolled", &s, &[]);
}

/// A badge **sized** from its span (`inset: 0`). While no span changes size
/// a layout is the same as above. When one span's text grows, the compute
/// runs with that badge baked for the old fragment, the lines are built, the
/// check after them finds the new size, and the layout goes round once:
/// `abs_containing_block_passes` 1, two computes, one style rewritten, the
/// line shaped once to measure and once to paint as for any text edit (the
/// second round re-shapes nothing), and every badge looked at four times per
/// round.
#[test]
fn a_box_sized_from_a_span_costs_one_more_compute_when_the_span_resizes() {
    let (mut doc, _, leaf, first_text) = span_badge_rows("inset: 0;");
    let s = badge_relayout(&mut doc, leaf);
    expect(
        "sized span badges, a leaf restyled",
        &s,
        &[
            (StyleResolves, 1),
            (ElementsCascaded, 1),
            (StyleNodesVisited, 1),
            (StyleInvalidations, 1),
            (TaffyStyleSyncs, 1),
            (TaffyStyleChanges, 1),
            (LayoutResolves, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 1),
            (AbsBoxesVisited, 80),
        ],
    );

    doc.tree.perf.reset();
    doc.set_text_content(first_text, "bbbb");
    doc.resolve_layout(VP.0, VP.1);
    let s = doc.tree.perf.end_frame();
    expect(
        "sized span badges, one span's text grows",
        &s,
        &[
            (TaffyStyleChanges, 1),
            (ShapeMeasureIfc, 1),
            (ShapeIfcBuild, 1),
            (IfcMeasureInvalidations, 3),
            (LayoutResolves, 1),
            (TaffyRootComputes, 2),
            (TaffyMeasureCalls, 2),
            (AbsContainingBlockPasses, 1),
            (AbsBoxesVisited, 160),
            (AbsInlineMeasures, 1),
            (AbsInlineMeasureSteps, 23),
        ],
    );
}

/// `n` badges, each hung from its own span, in **one** paragraph:
/// `w <span rel>x[badge]</span> ` n times. Returns the document and the
/// paragraph.
fn span_badges_in_one_paragraph(n: usize) -> (RinchDocument, NodeId) {
    let mut doc = doc_with(
        ".p { width: 380px; }
         .rel { position: relative; }
         .badge { position: absolute; inset: 0; }",
    );
    let body = doc.body();
    let p = el(&mut doc, body, "div", "p");
    for _ in 0..n {
        text(&mut doc, p, "w ");
        let span = el(&mut doc, p, "span", "rel");
        text(&mut doc, span, "x");
        el(&mut doc, span, "div", "badge");
        text(&mut doc, p, " ");
    }
    doc.resolve_layout(VP.0, VP.1);
    doc.resolve_layout(VP.0, VP.1);
    (doc, p)
}

/// The measurement of the spans boxes hang from is **linear in the
/// paragraph**, however many of them it holds (review of #1434, F1: it was
/// one walk of the whole paragraph per box per pass, so 100 boxes in one
/// paragraph cost four times what 50 did, and no counter moved with it).
/// A text edit rebuilds the paragraph's lines; they are measured once, for
/// every span together, and `abs_inline_measure_steps` — entries, ancestors,
/// line items and clusters looked at — doubles when the paragraph does: 854
/// steps for 50 badges, 1,708 for 100 (about 17 a badge).
#[test]
fn spans_in_one_paragraph_are_measured_in_one_linear_walk() {
    let frame = |n: usize| {
        let (mut doc, p) = span_badges_in_one_paragraph(n);
        let first = NodeId(doc.tree.get(p.0).unwrap().children[0]);
        doc.tree.perf.reset();
        doc.set_text_content(first, "ww ");
        doc.resolve_layout(VP.0, VP.1);
        doc.tree.perf.end_frame()
    };
    let (small, large) = (frame(50), frame(100));
    expect(
        "50 span badges in one paragraph, its text edited",
        &small,
        &[
            (ShapeMeasureIfc, 1),
            (ShapeIfcBuild, 1),
            (IfcMeasureInvalidations, 3),
            (LayoutResolves, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 1),
            (AbsBoxesVisited, 200),
            (AbsInlineMeasures, 1),
            (AbsInlineMeasureSteps, 854),
        ],
    );
    expect(
        "100 span badges in one paragraph, its text edited",
        &large,
        &[
            (ShapeMeasureIfc, 1),
            (ShapeIfcBuild, 1),
            (IfcMeasureInvalidations, 3),
            (LayoutResolves, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 1),
            (AbsBoxesVisited, 400),
            (AbsInlineMeasures, 1),
            (AbsInlineMeasureSteps, 1708),
        ],
    );
}

/// `n` words in one paragraph, each followed by an out-of-flow span with no
/// insets — a box at its static position in the line (#634). The paragraph
/// is unpositioned, so each box is placed against the initial containing
/// block: read back, and looked up in the lines, every layout.
fn static_boxes_in_one_paragraph(n: usize) -> RinchDocument {
    let mut doc = doc_with(
        ".p { width: 380px; }
         .s { position: absolute; width: 4px; height: 4px; }",
    );
    let body = doc.body();
    let p = el(&mut doc, body, "div", "p");
    for _ in 0..n {
        text(&mut doc, p, "w ");
        el(&mut doc, p, "span", "s");
    }
    doc.resolve_layout(VP.0, VP.1);
    doc.resolve_layout(VP.0, VP.1);
    doc
}

/// Finding a box's static position in its lines is **one look per box**,
/// however many boxes the paragraph holds (review of #1494, F6: it was a
/// search of the paragraph's notes per box, so 8000 boxes cost 10.4 ms a
/// relayout where 1.9 was owed). The box carries the index of its note
/// (`RareLayout::static_ifc_root`); `abs_static_lookup_steps` doubles when the
/// paragraph does. A relayout that rebuilds no line: each box is read back
/// once.
#[test]
fn static_boxes_in_one_paragraph_are_looked_up_by_index() {
    let frame = |n: usize| {
        let mut doc = static_boxes_in_one_paragraph(n);
        doc.tree.perf.reset();
        doc.resolve_layout(VP.0, VP.1 + 40.0);
        doc.tree.perf.end_frame()
    };
    let (small, large) = (frame(50), frame(100));
    expect(
        "50 static boxes in one paragraph, laid out again",
        &small,
        &[
            (StyleResolves, 1),
            (TaffyStyleSyncs, 50),
            (LayoutResolves, 1),
            (TaffyRootComputes, 1),
            (AbsBoxesVisited, 50),
            (AbsStaticLookupSteps, 50),
        ],
    );
    expect(
        "100 static boxes in one paragraph, laid out again",
        &large,
        &[
            (StyleResolves, 1),
            (TaffyStyleSyncs, 100),
            (LayoutResolves, 1),
            (TaffyRootComputes, 1),
            (AbsBoxesVisited, 100),
            (AbsStaticLookupSteps, 100),
        ],
    );
}

/// A row of a list, as an app writes one: a flex row holding a chip in a
/// cell, a label, and a second chip in a cell. The chips are atomic inlines
/// on the lines of **flex items**, whose automatic minimum size is a
/// min-content measure — so each chip is asked for its min-content width
/// (#1476), once.
fn chip_rows() -> (RinchDocument, NodeId, NodeId) {
    let mut doc = doc_with(
        ".list { width: 380px; } .row { display: flex; } .row.hot { color: rgb(200, 10, 10); } \
         .chip { display: inline-flex; padding: 0 4px; } .tag { display: inline-block; }",
    );
    let body = doc.body();
    let list = el(&mut doc, body, "div", "list");
    let mut first = None;
    for _ in 0..10 {
        let row = el(&mut doc, list, "div", "row");
        let cell = el(&mut doc, row, "div", "");
        let chip = el(&mut doc, cell, "span", "chip");
        let chip_text = text(&mut doc, chip, "Needs review");
        let label = el(&mut doc, row, "div", "");
        text(&mut doc, label, "a label");
        let cell = el(&mut doc, row, "div", "");
        let tag = el(&mut doc, cell, "span", "tag");
        text(&mut doc, tag, "two words");
        first.get_or_insert((row, chip_text));
    }
    let (row, chip_text) = first.unwrap();
    (doc, row, chip_text)
}

/// The first layout of ten such rows: each of the twenty chips is measured,
/// then measured at min-content and as `auto` again when its flex item asks
/// (three computes a chip where main has one), and the root is computed a
/// second time with the real widths. main: `inline_block_computes` 20,
/// `taffy_root_computes` 1, `shape_atomic_inline` 50, `shape_measure_ifc` 90,
/// `taffy_measure_calls` 120.
#[test]
fn chips_in_flex_items_first_layout() {
    let (mut doc, _, _) = chip_rows();
    doc.resolve_layout(VP.0, VP.1);
    let s = doc.tree.perf.end_frame();
    expect(
        "chips in flex items, first layout",
        &s,
        &[
            (StyleResolves, 62),
            (ElementsCascaded, 63),
            (StyleNodesVisited, 63),
            (FullStyleWalks, 1),
            (TaffyStyleSyncs, 63),
            (TaffyStyleChanges, 62),
            (ShapeMeasureIfc, 150),
            (IfcRebreakAtWidth, 50),
            (ShapeIfcBuild, 40),
            (ShapeAtomicInline, 100),
            (IfcMeasureCacheHits, 50),
            (IfcMeasureInvalidations, 131),
            (IfcSignatureChanges, 40),
            (LayoutResolves, 1),
            (IfcSetupPasses, 1),
            (IfcFullPasses, 1),
            (IfcFullInitial, 1),
            // A flex or grid item's own text gets its Taffy leaf on its first
            // layout, not at creation (`text_leaf.rs`).
            (TextLeavesMade, 10),
            (TaffyRootComputes, 2),
            (TaffyMeasureCalls, 200),
            (InlineBlockComputes, 60),
        ],
    );
}

/// A colour-only hover of one row costs what it costs with no chip in a
/// flex item: the chips are measured again (their glyphs are new), their
/// min-content widths stand, and nothing asks for them — no min-content
/// compute, no second root compute.
#[test]
fn a_colour_hover_on_a_row_of_chips_in_flex_items() {
    let (mut doc, row, _) = chip_rows();
    doc.resolve_layout(VP.0, VP.1);
    doc.resolve_layout(VP.0, VP.1);
    doc.tree.perf.reset();
    doc.set_attribute(row, "class", "row hot");
    doc.resolve_layout(VP.0, VP.1);
    let s = doc.tree.perf.end_frame();
    expect(
        "colour hover on a row of chips in flex items",
        &s,
        &[
            (StyleResolves, 1),
            // 6 → 1 + 5 recascaded (#2571): only the hovered row matches.
            (ElementsCascaded, 1),
            (ElementsRecascaded, 5),
            (StyleNodesVisited, 6),
            (StyleInvalidations, 1),
            (TaffyStyleSyncs, 6),
            (ShapeIfcBuild, 4),
            (IfcMeasureInvalidations, 6),
            (LayoutResolves, 1),
            (LayoutSkippedTextOnly, 1),
        ],
    );
}

/// The same hover in a frame that also lays out (the list is resized by a
/// pixel): the row's two chips are measured again, once each, as on main.
/// Their min-content widths stand, since a colour re-wraps nothing — dropped,
/// each chip paid the min-content compute and the `auto` measure after it
/// (6 computes) and the root was computed twice (review of #1488).
#[test]
fn a_colour_hover_with_a_relayout_on_a_row_of_chips_in_flex_items() {
    let (mut doc, row, _) = chip_rows();
    doc.resolve_layout(VP.0, VP.1);
    doc.resolve_layout(VP.0, VP.1);
    doc.tree.perf.reset();
    doc.set_attribute(row, "class", "row hot");
    let list = doc.tree.get(row.0).unwrap().parent.unwrap();
    doc.set_style(NodeId(list), "width", "379px");
    doc.resolve_layout(VP.0, VP.1);
    let s = doc.tree.perf.end_frame();
    expect(
        "colour hover with a relayout on a row of chips in flex items",
        &s,
        &[
            (StyleResolves, 1),
            // 7 → 2 + 5 recascaded (#2571): the row and the list (its style
            // attribute) match; the row's descendants only inherit.
            (ElementsCascaded, 2),
            (ElementsRecascaded, 5),
            (StyleNodesVisited, 16),
            (StyleInvalidations, 2),
            (TaffyStyleSyncs, 7),
            (TaffyStyleChanges, 1),
            (ShapeMeasureIfc, 9),
            (IfcRebreakAtWidth, 3),
            (ShapeIfcBuild, 4),
            (ShapeAtomicInline, 5),
            (IfcMeasureCacheHits, 57),
            (IfcMeasureInvalidations, 6),
            (LayoutResolves, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 66),
            (InlineBlockComputes, 2),
        ],
    );
}

/// A text edit in one chip: its min-content width is measured again (the
/// compute, and the `auto` measure after it), and the root computed twice.
/// main: `inline_block_computes` 1, `taffy_root_computes` 1,
/// `shape_atomic_inline` 4, `shape_measure_ifc` 3, `taffy_measure_calls` 4.
#[test]
fn a_text_edit_in_a_chip_in_a_flex_item() {
    let (mut doc, _, chip_text) = chip_rows();
    doc.resolve_layout(VP.0, VP.1);
    doc.resolve_layout(VP.0, VP.1);
    doc.tree.perf.reset();
    doc.set_text_content(chip_text, "Was reviewed");
    doc.resolve_layout(VP.0, VP.1);
    let s = doc.tree.perf.end_frame();
    expect(
        "text edit in a chip in a flex item",
        &s,
        &[
            (ShapeMeasureIfc, 6),
            (IfcRebreakAtWidth, 2),
            (ShapeIfcBuild, 1),
            (ShapeAtomicInline, 7),
            (IfcMeasureCacheHits, 2),
            (IfcMeasureInvalidations, 6),
            (LayoutResolves, 1),
            (TaffyRootComputes, 2),
            (TaffyMeasureCalls, 8),
            (InlineBlockComputes, 3),
        ],
    );
}

/// A one-pixel resize of the list while every chip is **capped** (the list
/// is narrower than a row's content, so each cell is narrower than its
/// chip): each chip is resolved against a cell that moved, which is one
/// layout at the new width (its min- and max-content widths are remembered;
/// it was two computes until the max-content probe was skipped for a box
/// still resolved) and a second root compute — a cost per chip per pixel,
/// where main (whose chips are never capped, so the layout is not Chrome's)
/// measures and shapes nothing: `inline_block_computes` 0,
/// `taffy_root_computes` 1, no shape.
///
/// `shape_ifc_build` is 10 of the 20 wrapped roots: each chip and tag is
/// capped, so its text wraps, and wrapped lines are broken at the root's
/// unrounded width, the width its measure broke them at (#3202), which moves
/// by a fraction of a pixel. A wrapped root whose breaks all hold at the new
/// width is kept (`ifc::WidthKeep`, #3249: parley reports the widths its
/// breaking holds at), and so is the label's one line, which fits both
/// widths (#3243); the roots whose breaks move are built again. It was 30 once
/// paint broke at the unrounded width and built again on any move of it, 20
/// with #3243's keep, and 10 before #3202, when paint broke at the rounded
/// width (the roots whose rounded box moved).
#[test]
fn a_one_pixel_resize_with_every_chip_capped() {
    let (mut doc, row, _) = chip_rows();
    let list = NodeId(doc.tree.get(row.0).unwrap().parent.unwrap());
    doc.set_style(list, "width", "150px");
    doc.resolve_layout(VP.0, VP.1);
    doc.resolve_layout(VP.0, VP.1);
    doc.tree.perf.reset();
    doc.set_style(list, "width", "149px");
    doc.resolve_layout(VP.0, VP.1);
    let s = doc.tree.perf.end_frame();
    expect(
        "one-pixel resize with every chip capped",
        &s,
        &[
            (StyleResolves, 1),
            (ElementsCascaded, 1),
            (StyleNodesVisited, 11),
            (StyleInvalidations, 1),
            (TaffyStyleSyncs, 1),
            (TaffyStyleChanges, 1),
            (ShapeMeasureIfc, 50),
            (IfcRebreakAtWidth, 10),
            (ShapeIfcBuild, 10),
            (ShapeAtomicInline, 30),
            (IfcMeasureCacheHits, 50),
            (IfcMeasureInvalidations, 10),
            (LayoutResolves, 1),
            (TaffyRootComputes, 2),
            (TaffyMeasureCalls, 100),
            (InlineBlockComputes, 20),
        ],
    );
}

/// `body > [p > "a paragraph", div > ["first run ", li, " second run"]]`: two
/// anonymous block boxes in one container, beside an ordinary IFC root.
fn anon_box_doc() -> (RinchDocument, NodeId) {
    let mut doc = doc_with("li { width: 40px; }");
    let body = doc.body();
    let p = el(&mut doc, body, "p", "");
    text(&mut doc, p, "a paragraph");
    let div = el(&mut doc, body, "div", "");
    text(&mut doc, div, "first run of text beside a block ");
    let li = el(&mut doc, div, "li", "");
    text(&mut doc, li, "item");
    text(&mut doc, div, " second run of text after it");
    doc.resolve_layout(VP.0, VP.1);
    doc.resolve_layout(VP.0, VP.1);
    paint(&mut doc);
    (doc, div)
}

/// A whole-document IFC pass (a theme change whose variables reach no text)
/// over a container holding two anonymous block boxes (#964). The pass
/// re-mints every box, and used to drop each box's measures and paint layout
/// with the old one, so both boxes were shaped again though nothing they draw
/// had changed: `shape_measure_ifc` 2 → 0, `shape_ifc_build` 2 → 0,
/// `ifc_signature_changes` 2 → 0, and the fresh Taffy leaf of each box is
/// answered from the measures it kept, `ifc_measure_cache_hits` 0 → 2. The box
/// keeps its slab id, its measures, its layout and what it was last painted at
/// when it is minted for the same run in the same container. The `p` kept its
/// layout before and after.
#[test]
fn a_whole_document_pass_keeps_an_anonymous_boxs_layout() {
    let (mut doc, div) = anon_box_doc();
    // What a host's paint does after drawing: record where each node was.
    doc.tree.consume_paint_dirty();
    let boxes = doc.tree.get(div.0).unwrap().run_boxes.clone();
    assert_eq!(boxes.len(), 2, "precondition: two anonymous boxes");
    let painted: Vec<_> = boxes
        .iter()
        .map(|&b| rinch_dom::paint::previous_painted_rect(&doc.tree, b, 1.0))
        .collect();
    assert!(
        painted.iter().all(Option::is_some),
        "precondition: both boxes were painted: {painted:?}"
    );
    doc.recompute_all_styles_full();
    doc.tree.perf.reset();
    doc.resolve_layout(VP.0, VP.1);
    let s = doc.tree.perf.end_frame();
    // The same boxes, still knowing where they were painted (the damage of
    // their next change clears that), in the same order.
    assert_eq!(doc.tree.get(div.0).unwrap().run_boxes, boxes);
    let after: Vec<_> = boxes
        .iter()
        .map(|&b| rinch_dom::paint::previous_painted_rect(&doc.tree, b, 1.0))
        .collect();
    assert_eq!(after, painted, "a kept box forgot where it was painted");
    expect(
        "anonymous boxes: whole-document pass",
        &s,
        &[
            (StyleResolves, 1),
            (IfcMeasureCacheHits, 2),
            (LayoutResolves, 1),
            (IfcSetupPasses, 1),
            (IfcFullPasses, 1),
            (IfcFullTheme, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 2),
        ],
    );
}

/// The scoped arm of the same thing: a block appended to the container after
/// its second run puts the container in the scope, whose pass re-mints both
/// of its boxes. Neither run changed, so neither box is shaped again:
/// `shape_measure_ifc` 2 → 0, `shape_ifc_build` 2 → 0, `ifc_signature_changes`
/// 2 → 0, `ifc_measure_cache_hits` 0 → 2 (#964).
#[test]
fn a_scoped_pass_keeps_the_layout_of_an_unchanged_anonymous_box() {
    let (mut doc, div) = anon_box_doc();
    let tail = doc.create_element("li");
    doc.append_child(div, tail);
    doc.tree.perf.reset();
    doc.resolve_layout(VP.0, VP.1);
    let s = doc.tree.perf.end_frame();
    expect(
        "anonymous boxes: scoped pass",
        &s,
        &[
            (StyleResolves, 1),
            (IfcMeasureCacheHits, 2),
            (LayoutResolves, 1),
            (IfcSetupPasses, 1),
            (IfcScopedPasses, 1),
            (IfcScopeContainers, 2),
            (IfcScopeNodes, 7),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 3),
        ],
    );
}

/// The key a re-minted box is matched by is its **run**, not its container:
/// with the container's first run gone, the second and third runs are still
/// what they were, and each gets its own old box back (its slab id, which an
/// out-of-flow box's `static_ifc_root` names). Matched by container alone,
/// each would take the box before it (#964). Both are still shaped again: a
/// member's index in the container is part of the content signature, and
/// every later member's moved.
#[test]
fn a_removed_first_run_keeps_the_later_runs_boxes() {
    let (mut doc, div) = anon_box_doc();
    let li2 = el(&mut doc, div, "li", "");
    text(&mut doc, li2, "item two");
    text(&mut doc, div, " a third run after the second block");
    doc.resolve_layout(VP.0, VP.1);
    doc.resolve_layout(VP.0, VP.1);
    let before = doc.tree.get(div.0).unwrap().run_boxes.clone();
    assert_eq!(before.len(), 3, "precondition: three anonymous boxes");
    let first = doc.tree.get(div.0).unwrap().children[0];
    doc.remove_child(div, NodeId(first));
    doc.tree.perf.reset();
    doc.resolve_layout(VP.0, VP.1);
    let s = doc.tree.perf.end_frame();
    assert_eq!(
        doc.tree.get(div.0).unwrap().run_boxes,
        before[1..].to_vec(),
        "the later runs did not get their own boxes back"
    );
    expect(
        "anonymous boxes: first run removed",
        &s,
        &[
            (ShapeMeasureIfc, 2),
            (ShapeIfcBuild, 2),
            (IfcSignatureChanges, 2),
            (LayoutResolves, 1),
            (IfcSetupPasses, 1),
            (IfcScopedPasses, 1),
            (IfcScopeContainers, 1),
            (IfcScopeNodes, 8),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 2),
        ],
    );
}

/// The stale mark an atomic inline's resize puts on its IFC root's signature
/// (review of #1627) is **cleared** by the pass that signs the root: a chip's
/// text edit resizes it outside a structural pass, the first whole-document
/// pass after it treats the paragraph as changed and shapes it once, and the
/// second shapes nothing. Without the clear, every structural pass that signs
/// the paragraph would shape it again for good.
#[test]
fn a_chip_resize_marks_its_paragraph_stale_for_one_structural_pass() {
    let mut doc = doc_with(".chip { display: inline-flex; padding: 0 4px; }");
    let body = doc.body();
    let p = el(&mut doc, body, "p", "");
    text(&mut doc, p, "Status: ");
    let chip = el(&mut doc, p, "span", "chip");
    let t = text(&mut doc, chip, "Needs review");
    text(&mut doc, p, " and a little more text after it");
    doc.resolve_layout(VP.0, VP.1);
    doc.resolve_layout(VP.0, VP.1);
    doc.set_text_content(t, "Was reviewed by everyone");
    doc.resolve_layout(VP.0, VP.1);
    doc.recompute_all_styles_full();
    doc.tree.perf.reset();
    doc.resolve_layout(VP.0, VP.1);
    let s = doc.tree.perf.end_frame();
    expect(
        "stale paragraph: first whole-document pass",
        &s,
        &[
            (StyleResolves, 1),
            (ShapeMeasureIfc, 1),
            (ShapeIfcBuild, 1),
            (IfcSignatureChanges, 1),
            (LayoutResolves, 1),
            (IfcSetupPasses, 1),
            (IfcFullPasses, 1),
            (IfcFullTheme, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 1),
            (InlineBlockComputes, 1),
        ],
    );
    doc.recompute_all_styles_full();
    doc.tree.perf.reset();
    doc.resolve_layout(VP.0, VP.1);
    let s = doc.tree.perf.end_frame();
    expect(
        "stale paragraph: second whole-document pass",
        &s,
        &[
            (StyleResolves, 1),
            (LayoutResolves, 1),
            (IfcSetupPasses, 1),
            (IfcFullPasses, 1),
            (IfcFullTheme, 1),
            (TaffyRootComputes, 1),
            (InlineBlockComputes, 1),
        ],
    );
}

/// What the stale mark costs a whole-document pass over percentage-width
/// atomic inlines (round 2 of the review of #1627): 500 rows, each a line of
/// text holding a `width: 20%` `inline-block`, in a 380px list resized to
/// 300px. Every whole-document pass measures each chip as `auto` before it
/// signs the rows, and resolves it to its percentage after the compute,
/// through `invalidate_ifc_of_atomic_inline`, which marks its row stale; so
/// the next whole-document pass treats every row as changed. That is 1000 IFC
/// measure shapes per pass where `main` shapes 500 (and 501 on the first) —
/// the price of the seed-1118 fix, accepted: on `main` the first compute was
/// handed measures made at the resolved size while the chip was `auto`, which
/// in a content-sized container stayed wrong.
#[test]
fn a_whole_document_pass_over_percentage_chips_measures_each_row_twice() {
    let mut doc = doc_with(".list { width: 380px; } .pct { display: inline-block; width: 20%; }");
    let body = doc.body();
    let list = el(&mut doc, body, "div", "list");
    for _ in 0..500 {
        let row = el(&mut doc, list, "div", "row");
        text(&mut doc, row, "Status: ");
        let chip = el(&mut doc, row, "span", "pct");
        text(&mut doc, chip, "Needs review");
        text(&mut doc, row, " and a little more text after it");
    }
    doc.resolve_layout(VP.0, VP.1);
    doc.resolve_layout(VP.0, VP.1);
    doc.set_style(list, "width", "300px");
    doc.resolve_layout(VP.0, VP.1);
    doc.recompute_all_styles_full();
    doc.resolve_layout(VP.0, VP.1);
    doc.recompute_all_styles_full();
    doc.tree.perf.reset();
    doc.resolve_layout(VP.0, VP.1);
    let s = doc.tree.perf.end_frame();
    expect(
        "percentage chips: a later whole-document pass",
        &s,
        &[
            (StyleResolves, 1),
            (ShapeMeasureIfc, 1000),
            (ShapeIfcBuild, 500),
            (ShapeAtomicInline, 1000),
            (IfcMeasureInvalidations, 500),
            (IfcSignatureChanges, 500),
            (LayoutResolves, 1),
            (IfcSetupPasses, 1),
            (IfcFullPasses, 1),
            (IfcFullTheme, 1),
            (TaffyRootComputes, 2),
            (TaffyMeasureCalls, 1000),
            (InlineBlockComputes, 1000),
        ],
    );
}

// ── paint_nodes_visited, stacking_order_builds: a scroller's rows (#1719) ────

/// A 200x200 scroller at the window's top left holding 500 20px rows of
/// `row_css`, each with `kids` 10x5 children of `kid_css`.
fn scroller_rows(scroller_css: &str, row_css: &str, kids: usize, kid_css: &str) -> RinchDocument {
    let mut doc = doc_with("");
    let body = doc.body();
    let s = doc.create_element("div");
    doc.set_attribute(
        s,
        "style",
        &format!("width: 200px; height: 200px; overflow-y: auto; {scroller_css}"),
    );
    doc.append_child(body, s);
    for _ in 0..500 {
        let r = doc.create_element("div");
        doc.set_attribute(
            r,
            "style",
            &format!("height: 20px; background-color: rgb(0, 0, 200); {row_css}"),
        );
        doc.append_child(s, r);
        for _ in 0..kids {
            let k = doc.create_element("div");
            doc.set_attribute(
                k,
                "style",
                &format!("width: 10px; height: 5px; background-color: rgb(0, 200, 0); {kid_css}"),
            );
            doc.append_child(r, k);
        }
    }
    doc
}

/// Rows `position: relative` (`z-index: auto`, hoisted to the body's sequence
/// with the scroller in their chain), each holding three `position: relative;
/// z-index: 1` children — stacking contexts, entries of the same sequence.
/// Paint visits the rows the clip and its ink margin let through, with their
/// children, and the chain above them: **56**. On main it entered every
/// child of every row to cull it on arrival (**1516**), and built a sequence
/// for each of the 40 children it drew, though they have none (**41** builds;
/// now the body's alone). The scroller's bars are drawn by the body's
/// sequence after its last row, over the rows (#1717): **1** deferred
/// scroller.
#[test]
fn positioned_rows_with_layered_children_paint_the_rows_on_screen() {
    let mut doc = scroller_rows(
        "",
        "position: relative",
        3,
        "position: relative; z-index: 1",
    );
    let s = repaint_frame(&mut doc);
    expect(
        "500 relative rows with three z-index children each, full repaint",
        &s,
        &[
            (LayoutResolves, 1),
            (LayoutSkippedPaintOnly, 1),
            (PaintNodesVisited, 56),
            (StackingOrderBuilds, 1),
            (DeferredScrollbarsPainted, 1),
        ],
    );
}

/// Rows that are stacking contexts (`position: relative; z-index: 0`) in a
/// scroller that is one too: each is an entry of the scroller's sequence, and
/// paint entered every one to cull it on arrival (**516** visits on main). Now
/// the loop asks `subtree_is_entirely_outside` itself: **30**. Each row drawn
/// still builds its sequence, as do the scroller and the body (16).
#[test]
fn stacking_context_rows_paint_the_rows_on_screen() {
    let mut doc = scroller_rows(
        "position: relative; z-index: 0",
        "position: relative; z-index: 0",
        1,
        "",
    );
    let s = repaint_frame(&mut doc);
    expect(
        "500 stacking-context rows in a stacking-context scroller, full repaint",
        &s,
        &[
            (LayoutResolves, 1),
            (LayoutSkippedPaintOnly, 1),
            (PaintNodesVisited, 30),
            (StackingOrderBuilds, 16),
        ],
    );
}

// ── inline_span_line_visits ────────────────────────────────────────────────

/// A paragraph of `pills` padded inline backgrounds wrapped over many lines,
/// painted and consumed once, its counters zeroed.
fn pill_paragraph(pills: usize) -> (RinchDocument, Vec<NodeId>) {
    let mut doc = doc_with(
        ".p { width: 380px; font-size: 14px; line-height: 18px; } \
         .pill { background: rgb(0, 128, 0); padding: 2px 3px; }",
    );
    let body = doc.body();
    let p = el(&mut doc, body, "div", "p");
    let mut texts = Vec::new();
    for _ in 0..pills {
        text(&mut doc, p, "lorem ipsum ");
        let s = el(&mut doc, p, "span", "pill");
        texts.push(text(&mut doc, s, "pill"));
    }
    let _ = cold_frame(&mut doc);
    doc.tree.consume_paint_dirty();
    doc.tree.perf.reset();
    (doc, texts)
}

/// One text edit inside one of a paragraph's pills (review of #1837). The
/// paragraph's ink — what it draws past its box, inline backgrounds among it
/// (#1815) — is measured where paint, the clip proof, damage and the
/// painted-state refresh ask, each span over the lines it is on. The refresh
/// used to run once per dirty member of the paragraph (the edited text node
/// and its span) and every span walked every line: 500 pills, one edit took
/// 253 ms of damage and consume (release). Now a pill costs the lines it is on
/// in each walk — about six walks a frame (damage, paint and its prune, the
/// refresh) — at two sizes: the visits grow with the pills (255 → 525), not
/// their square.
#[test]
fn a_text_edit_in_a_paragraph_of_pills_walks_each_pill_s_lines_once() {
    // `culled`: the 80-pill paragraph runs past the window (#2314).
    for (pills, visits, hang_lines, css_scans, culled) in
        [(40, 255, 22, 22, 0), (80, 525, 50, 50, 6)]
    {
        let (mut doc, texts) = pill_paragraph(pills);
        doc.set_text_content(texts[pills / 2], "pilx");
        doc.resolve_layout(VP.0, VP.1);
        let _ = rinch_dom::paint::compute_damage(&doc.tree, 1.0, VP.0 as f64, VP.1 as f64);
        paint(&mut doc);
        doc.tree.consume_paint_dirty();
        let s = doc.tree.perf.end_frame();
        expect(
            &format!("one text edit among {pills} pills"),
            &s,
            &[
                (ShapeMeasureIfc, 1),
                (ShapeIfcBuild, 1),
                (IfcMeasureInvalidations, 3),
                (IfcHangPasses, 2),
                (IfcHangLines, hang_lines),
                (IfcCssLineScans, css_scans),
                (LayoutResolves, 1),
                (TaffyRootComputes, 1),
                (TaffyMeasureCalls, 1),
                (InlineSpanLineVisits, visits),
                (PaintNodesVisited, 2),
                (TextLinesCulled, culled),
                (StackingOrderBuilds, 1),
            ],
        );
    }
}

/// Every pill of a paragraph mid-way through a `background-color`
/// transition: a tick writes each span's colour with no re-shape, so each
/// span is dirty and the paragraph is not (#679). The paragraph's painted ink
/// is refreshed once for all its spans, not once per span — once per span
/// was quadratic (review of #1837: recolouring 500 pills, 704 ms of damage
/// and consume). A span still costs the lines it is on in each walk.
#[test]
fn a_colour_tick_on_every_pill_refreshes_the_paragraph_once() {
    // `culled`: the 80-pill paragraph runs past the window (#2314).
    for (pills, visits, culled) in [(40, 255, 0), (80, 525, 6)] {
        let (mut doc, texts) = pill_paragraph(pills);
        let spans: Vec<NodeId> = texts
            .iter()
            .map(|t| NodeId(doc.tree.get(t.0).unwrap().parent.unwrap()))
            .collect();
        for s in &spans {
            doc.set_attribute(*s, "style", "transition: background-color 100000s linear");
        }
        let _ = cold_frame(&mut doc);
        doc.tree.consume_paint_dirty();
        for s in &spans {
            doc.set_attribute(
                *s,
                "style",
                "transition: background-color 100000s linear; background-color: rgb(0, 0, 200)",
            );
        }
        doc.resolve_layout(VP.0, VP.1);
        let _ = rinch_dom::paint::compute_damage(&doc.tree, 1.0, VP.0 as f64, VP.1 as f64);
        paint(&mut doc);
        doc.tree.consume_paint_dirty();
        // Half-way through, where each tick's colour is a visible one: a
        // tick that would draw every span unchanged writes nothing (#3344).
        let now = doc.animation_now_ms();
        doc.set_animation_clock_ms(Some(now + 50_000_000.0));
        doc.tree.perf.reset();
        assert!(doc.tick_transitions(), "precondition: the transitions run");
        doc.resolve_layout(VP.0, VP.1);
        let _ = rinch_dom::paint::compute_damage(&doc.tree, 1.0, VP.0 as f64, VP.1 as f64);
        paint(&mut doc);
        doc.tree.consume_paint_dirty();
        let s = doc.tree.perf.end_frame();
        expect(
            &format!("a colour tick on {pills} pills"),
            &s,
            &[
                (LayoutResolves, 1),
                (LayoutSkippedPaintOnly, 1),
                (InlineSpanLineVisits, visits),
                (PaintNodesVisited, 2),
                (TextLinesCulled, culled),
                (StackingOrderBuilds, 1),
            ],
        );
    }
}

// ── paint_nodes_visited: hidden subtrees (#2137) ───────────────────────────

/// A `visibility: hidden` block of 30 rows in flow (a collapsed panel), and a
/// hidden `inline-block` of 10 spans in a visible paragraph: neither holds
/// anything visible, so paint skips both. The panel is skipped from its
/// parent's child loop and costs no visit; the chip is entered by its IFC
/// root, which paints atomic inlines directly, and costs the one visit that
/// refuses it. The repaint visits the body, the panel's visible wrapper, the
/// paragraph and the chip: 4. Walked (before #2137) it was 4 + 30 rows + the
/// panel + 10 spans' worth of the chip's own IFC.
#[test]
fn a_closed_panel_and_a_hidden_chip_cost_paint_one_visit() {
    let mut doc = doc_with(
        ".hidden { visibility: hidden; } .row { height: 10px; background: rgb(0, 0, 200); } \
         .chip { display: inline-block; visibility: hidden; padding: 2px; \
                 background: rgb(200, 0, 0); }",
    );
    let body = doc.body();
    let wrapper = el(&mut doc, body, "div", "");
    let panel = el(&mut doc, wrapper, "div", "hidden");
    for i in 0..30 {
        let row = el(&mut doc, panel, "div", "row");
        text(&mut doc, row, &format!("row {i}"));
    }
    let p = el(&mut doc, body, "p", "");
    text(&mut doc, p, "before ");
    let chip = el(&mut doc, p, "span", "chip");
    for i in 0..10 {
        let span = el(&mut doc, chip, "span", "");
        text(&mut doc, span, &format!("s{i} "));
    }
    let s = repaint_frame(&mut doc);
    expect(
        "hidden panel and chip repaint",
        &s,
        &[
            (LayoutResolves, 1),
            (LayoutSkippedPaintOnly, 1),
            (PaintNodesVisited, 4),
            (StackingOrderBuilds, 1),
        ],
    );
}

/// A table with a width of its own shares it between its columns by their
/// max-content widths. Those came from a detached layout of the whole table
/// on every layout it was dirty in — a second root compute — which asked
/// every cell, and evicted the layout each cell kept, so the root compute
/// asked every cell again: a one-cell edit cost about six measure calls per
/// row (#2141). Each column's width is now its cells' widest, each asked
/// size-only and only once it changed: the frame asks the edited cell, the
/// same at 12 rows and at 24. The edit changes no width (the same letters),
/// so the root compute too asks only that cell's row. Since the rows are
/// sized as a table's (#2312, the Taffy fork's `table_rows`), each cell is
/// asked its height once, where the grid's row sizing asked twice (its
/// minimum and its max-content contribution; the second a cache hit): five
/// measure calls, two of them hits, where it was six and three.
#[test]
fn a_cell_edit_in_a_table_with_a_width_asks_that_cell_alone() {
    for rows in [12, 24] {
        let mut doc = doc_with(
            "table { width: 380px; border-spacing: 0 } td { padding: 0 }
             .pill { display: inline-flex; max-width: 100% }",
        );
        let body = doc.body();
        let table = el(&mut doc, body, "table", "");
        let tbody = el(&mut doc, table, "tbody", "");
        let mut uses = Vec::new();
        for i in 0..rows {
            let tr = el(&mut doc, tbody, "tr", "");
            let a = el(&mut doc, tr, "td", "");
            text(&mut doc, a, &format!("Item {i}"));
            let b = el(&mut doc, tr, "td", "");
            let pill = el(&mut doc, b, "span", "pill");
            text(&mut doc, pill, "3d");
            let c = el(&mut doc, tr, "td", "");
            uses.push(text(&mut doc, c, "3 uses"));
        }
        doc.resolve_layout(VP.0, VP.1);
        doc.resolve_layout(VP.0, VP.1);
        doc.tree.perf.reset();
        doc.set_text_content(uses[rows / 2], "3 sues");
        doc.resolve_layout(VP.0, VP.1);
        let s = doc.tree.perf.end_frame();
        expect(
            &format!("one cell's text in a table of {rows} rows"),
            &s,
            &[
                (ShapeMeasureIfc, 3),
                (IfcRebreakAtWidth, 1),
                (ShapeIfcBuild, 1),
                (IfcMeasureCacheHits, 2),
                (IfcMeasureInvalidations, 3),
                (LayoutResolves, 1),
                (TaffyRootComputes, 1),
                (TaffyMeasureCalls, 5),
            ],
        );

        // Positive control: a wider text widens its column, and every row
        // is laid out at the new widths.
        doc.set_text_content(uses[rows / 2], "3 uses and many more uses");
        doc.resolve_layout(VP.0, VP.1);
        let s = doc.tree.perf.end_frame();
        assert!(
            s.get(TaffyMeasureCalls) > rows as u64,
            "positive control: a moved column lays every row out again ({})",
            s.get(TaffyMeasureCalls)
        );
    }
}

/// The same edit in a table whose first row is one cell spanning its three
/// columns, and in one with a caption: the shapes whose cells could not be
/// asked one by one, so the column measure laid the whole table out detached
/// — a second root compute on every layout the table was dirty in, which
/// asked every row — for weights nothing had read since #2306. Deleting it
/// (#2327) took the frame from 2 root computes, 79 measure calls, 4 shapes
/// and 75 cache hits to the plain table's 1, 5, 3 and 2.
#[test]
fn a_cell_edit_in_a_spanning_table_costs_one_root_compute() {
    for caption in [false, true] {
        let mut doc =
            doc_with("table { width: 380px; border-spacing: 0 } td, caption { padding: 0 }");
        let body = doc.body();
        let table = el(&mut doc, body, "table", "");
        if caption {
            let c = el(&mut doc, table, "caption", "");
            text(&mut doc, c, "Assets");
        }
        let tbody = el(&mut doc, table, "tbody", "");
        let mut uses = Vec::new();
        if !caption {
            let tr = el(&mut doc, tbody, "tr", "");
            let wide = el(&mut doc, tr, "td", "");
            doc.set_attribute(wide, "colspan", "3");
            text(&mut doc, wide, "All assets");
        }
        for i in 0..12 {
            let tr = el(&mut doc, tbody, "tr", "");
            let a = el(&mut doc, tr, "td", "");
            text(&mut doc, a, &format!("Item {i}"));
            let b = el(&mut doc, tr, "td", "");
            text(&mut doc, b, "3d");
            let c = el(&mut doc, tr, "td", "");
            uses.push(text(&mut doc, c, "3 uses"));
        }
        doc.resolve_layout(VP.0, VP.1);
        doc.resolve_layout(VP.0, VP.1);
        doc.tree.perf.reset();
        doc.set_text_content(uses[6], "3 sues");
        doc.resolve_layout(VP.0, VP.1);
        let s = doc.tree.perf.end_frame();
        expect(
            &format!("one cell's text in a spanning table (caption: {caption})"),
            &s,
            &[
                (ShapeMeasureIfc, 3),
                (IfcRebreakAtWidth, 1),
                (ShapeIfcBuild, 1),
                (IfcMeasureCacheHits, 2),
                (IfcMeasureInvalidations, 3),
                (LayoutResolves, 1),
                (TaffyRootComputes, 1),
                (TaffyMeasureCalls, 5),
            ],
        );
    }
}

// ── text_lines_culled ──────────────────────────────────────────────────────

/// One long paragraph in a 100px scroller, scrolled into its middle, painted
/// again with the glyph cache warm. The paint cull works per node and the
/// paragraph is one node, so every one of its lines used to be drawn — 3089
/// glyph-atlas lookups, nearly all clipped away by the scroller (#2314).
/// Paint now skips a line whose ink cannot reach the open clips (grown by the
/// ink margin), the window or the damage: 64 lines skipped, 520 lookups.
#[test]
fn a_long_paragraph_in_a_scroller_draws_only_its_visible_lines() {
    let mut doc =
        doc_with(".s { height: 100px; overflow-y: auto } .s p { margin: 0; width: 380px }");
    let body = doc.body();
    let s = el(&mut doc, body, "div", "s");
    let p = el(&mut doc, s, "p", "");
    let words: String = (0..400).map(|i| format!("word{i} ")).collect();
    text(&mut doc, p, &words);
    doc.resolve_layout(VP.0, VP.1);
    doc.resolve_layout(VP.0, VP.1);
    doc.set_scroll_top(s, 700.0);
    doc.resolve_layout(VP.0, VP.1);
    let mut painter = TinySkiaPainter::new(VP.0 as u32, VP.1 as u32);
    let mut frame = |doc: &mut RinchDocument| {
        rinch_dom::paint::paint_document(
            &doc.tree,
            &mut painter,
            1.0,
            VP,
            &mut doc.font_cx,
            &mut doc.layout_cx,
        );
        painter.take_stats().add_to(&doc.tree.perf);
    };
    frame(&mut doc);
    doc.tree.perf.reset();
    doc.resolve_layout(VP.0, VP.1);
    frame(&mut doc);
    let s = doc.tree.perf.end_frame();
    expect(
        "a scrolled long paragraph, repainted",
        &s,
        &[
            (LayoutResolves, 1),
            (LayoutSkippedPaintOnly, 1),
            (PaintNodesVisited, 3),
            (TextLinesCulled, 64),
            (StackingOrderBuilds, 1),
            (GlyphAtlasHits, 520),
            (ClipMasks, 1),
            (ClipMaskPx, 40800),
        ],
    );
}

// ── read_only_selection_writes ─────────────────────────────────────────────

/// A read-only selection's highlight written on one paragraph of three: one
/// write and a paint-only frame: layout is skipped, as for any other
/// paint-only attribute (#2229).
#[test]
fn a_read_only_selection_writes_one_root_and_repaints_it() {
    let mut doc = doc_with(".p { line-height: 20px; }");
    let body = doc.body();
    let mut paragraphs = Vec::new();
    for t in ["first paragraph", "second paragraph", "third paragraph"] {
        let p = el(&mut doc, body, "div", "p");
        text(&mut doc, p, t);
        paragraphs.push(p);
    }
    let _ = cold_frame(&mut doc);
    doc.set_read_only_selection(paragraphs[1].0, &[(0, 6)]);
    doc.resolve_layout(VP.0, VP.1);
    paint(&mut doc);
    let s = doc.tree.perf.end_frame();
    expect(
        "a read-only selection on one paragraph",
        &s,
        &[
            (ReadOnlySelectionWrites, 1),
            (LayoutResolves, 1),
            (LayoutSkippedPaintOnly, 1),
            (PaintNodesVisited, 4),
            (StackingOrderBuilds, 1),
        ],
    );
}

// ── spelling_mark_writes ──────────────────────────────────────────────────

/// The spellchecker's marks written on one textarea of three (#2862): one
/// write and a paint-only frame (layout skipped), as for a read-only
/// selection.
#[test]
fn a_spelling_mark_write_repaints_one_control() {
    let mut doc = doc_with(".f { display: block; width: 200px; height: 30px; }");
    let body = doc.body();
    let mut fields = Vec::new();
    for _ in 0..3 {
        let f = el(&mut doc, body, "textarea", "f");
        doc.set_attribute(f, "value", "helo wrld");
        fields.push(f);
    }
    let _ = cold_frame(&mut doc);
    let marks = || {
        Some(rinch_dom::SpellingMarks {
            text: "helo wrld".to_string(),
            ranges: vec![0..4, 5..9],
            show_when_blurred: false,
        })
    };
    doc.set_spelling_marks(fields[1].0, marks());
    doc.resolve_layout(VP.0, VP.1);
    paint(&mut doc);
    let s = doc.tree.perf.end_frame();
    expect(
        "spelling marks on one textarea",
        &s,
        &[
            (SpellingMarkWrites, 1),
            // `paint` draws the whole document, and a control's value is
            // shaped by every paint of it: three controls, three shapes.
            (ShapePaint, 3),
            (LayoutResolves, 1),
            (LayoutSkippedPaintOnly, 1),
            (PaintNodesVisited, 4),
            (StackingOrderBuilds, 1),
        ],
    );
}

// ── list_markers_placed ────────────────────────────────────────────────────

/// Twenty `<li><p>` items (#1356; review of #2271). The marker pass places a
/// marker only when it can have moved: all twenty on the first layout, none
/// when a box after the list or before it changes height (the items only
/// move), one when an item is appended (its new marker), one when an item's
/// text changes (its paragraph got new lines).
#[test]
fn outside_list_markers_are_placed_only_when_they_can_have_moved() {
    let mut doc = doc_with("p { margin: 0 } ul { margin: 0 }");
    doc.tree.perf.reset();
    let body = doc.body();
    let above = el(&mut doc, body, "div", "");
    let ul = el(&mut doc, body, "ul", "");
    let mut paras = Vec::new();
    for i in 0..20 {
        let li = el(&mut doc, ul, "li", "");
        let p = el(&mut doc, li, "p", "");
        paras.push(text(&mut doc, p, &format!("item {i}")));
    }
    let below = el(&mut doc, body, "div", "");
    text(&mut doc, below, "below");
    let s = cold_frame(&mut doc);
    expect(
        "markers: first frame",
        &s,
        &[
            (StyleResolves, 44),
            (ElementsCascaded, 65),
            (StyleNodesVisited, 65),
            (FullStyleWalks, 1),
            (TaffyStyleSyncs, 85),
            (TaffyStyleChanges, 64),
            (ShapeMeasureIfc, 61),
            (ShapeIfcBuild, 41),
            (IfcMeasureInvalidations, 84),
            (IfcSignatureChanges, 41),
            (LayoutResolves, 2),
            (LayoutSkippedPaintOnly, 1),
            (IfcSetupPasses, 1),
            (IfcFullPasses, 1),
            (IfcFullInitial, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 62),
            (ListMarkersPlaced, 20),
            (PaintNodesVisited, 60),
            (StackingOrderBuilds, 1),
            // Below the 300px window, so not drawn: the last item, its
            // marker and the box below, evicted by the pass after the paint
            // (`text_residency`).
            (TextLayoutsEvicted, 3),
        ],
    );

    doc.set_attribute(below, "style", "height: 37px");
    doc.resolve_layout(VP.0, VP.1);
    paint(&mut doc);
    let s = doc.tree.perf.end_frame();
    expect(
        "markers: a box below grows",
        &s,
        &[
            (StyleResolves, 1),
            (ElementsCascaded, 1),
            (StyleNodesVisited, 1),
            (StyleInvalidations, 1),
            (TaffyStyleSyncs, 1),
            (TaffyStyleChanges, 1),
            (IfcMeasureCacheHits, 1),
            (LayoutResolves, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 1),
            (PaintNodesVisited, 60),
            (StackingOrderBuilds, 1),
        ],
    );

    doc.set_attribute(above, "style", "height: 23px");
    doc.resolve_layout(VP.0, VP.1);
    paint(&mut doc);
    let s = doc.tree.perf.end_frame();
    expect(
        "markers: a box above grows",
        &s,
        &[
            (StyleResolves, 1),
            (ElementsCascaded, 1),
            (StyleNodesVisited, 1),
            (StyleInvalidations, 1),
            (TaffyStyleSyncs, 1),
            (TaffyStyleChanges, 1),
            (LayoutResolves, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 1),
            (PaintNodesVisited, 57),
            (StackingOrderBuilds, 1),
        ],
    );

    let li = el(&mut doc, ul, "li", "");
    let p = el(&mut doc, li, "p", "");
    text(&mut doc, p, "appended");
    doc.resolve_layout(VP.0, VP.1);
    paint(&mut doc);
    let s = doc.tree.perf.end_frame();
    expect(
        "markers: an item appended",
        &s,
        &[
            (StyleResolves, 3),
            (ElementsCascaded, 3),
            (StyleNodesVisited, 3),
            (TaffyStyleSyncs, 4),
            (TaffyStyleChanges, 3),
            (ShapeMeasureIfc, 3),
            (ShapeIfcBuild, 2),
            (IfcMeasureInvalidations, 4),
            (IfcSignatureChanges, 2),
            (LayoutResolves, 1),
            (IfcSetupPasses, 1),
            (IfcScopedPasses, 1),
            (IfcScopeContainers, 4),
            (IfcScopeNodes, 26),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 3),
            (ListMarkersPlaced, 1),
            (PaintNodesVisited, 57),
            (StackingOrderBuilds, 1),
            // The new item and its marker, shaped below the window and not
            // drawn, are evicted by the pass after the paint
            // (`text_residency`).
            (TextLayoutsEvicted, 2),
        ],
    );

    doc.set_text_content(paras[3], "item three, edited");
    doc.resolve_layout(VP.0, VP.1);
    paint(&mut doc);
    let s = doc.tree.perf.end_frame();
    expect(
        "markers: an item's text edited",
        &s,
        &[
            (ShapeMeasureIfc, 1),
            (ShapeIfcBuild, 1),
            (IfcMeasureInvalidations, 3),
            (LayoutResolves, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 1),
            (ListMarkersPlaced, 1),
            (PaintNodesVisited, 57),
            (StackingOrderBuilds, 1),
            // The item and its marker the box above pushed out of the
            // window three frames ago, not drawn since, are evicted by the
            // pass after the paint (`text_residency`, `EVICT_AFTER`).
            (TextLayoutsEvicted, 2),
        ],
    );
}

// ── relative_span_refreshes ────────────────────────────────────────────────

/// A change of `top` on a relative inline element moves its text and its
/// inline-block on the lines it already has (#2412): no reshape
/// (`shape_ifc_build` 0, where it was 2) and no compute
/// (`taffy_root_computes` 0): the span's lines are kept and their offsets
/// resolved again (`relative_span_refreshes` 1), on the text-only path.
#[test]
fn a_relative_spans_new_top_moves_it_without_a_reshape() {
    let mut doc = doc_with(".ib { display: inline-block; width: 30px; height: 20px; }");
    let body = doc.body();
    let p = el(&mut doc, body, "div", "");
    text(&mut doc, p, "lead ");
    let span = el(&mut doc, p, "span", "");
    doc.set_attribute(span, "style", "position: relative; top: 5px");
    text(&mut doc, span, "text");
    let ib = el(&mut doc, span, "span", "ib");
    text(&mut doc, p, " tail");
    cold_frame(&mut doc);
    let y = doc.tree.get(ib.0).unwrap().layout.y;

    doc.set_attribute(span, "style", "position: relative; top: 9px");
    doc.resolve_layout(VP.0, VP.1);
    paint(&mut doc);
    let s = doc.tree.perf.end_frame();
    assert_eq!(doc.tree.get(ib.0).unwrap().layout.y - y, 4.0, "moved");
    expect(
        "relative span: top changed",
        &s,
        &[
            (StyleResolves, 1),
            (ElementsCascaded, 1),
            (StyleNodesVisited, 2),
            (StyleInvalidations, 1),
            (TaffyStyleSyncs, 1),
            (RelativeSpanRefreshes, 1),
            (LayoutResolves, 1),
            (LayoutSkippedTextOnly, 1),
            (InlineSpanLineVisits, 2),
            (PaintNodesVisited, 3),
            (StackingOrderBuilds, 1),
        ],
    );
}

// ── ifc_rebreak_at_width ───────────────────────────────────────────────────

const LABEL_CSS: &str = ".row { display: flex; width: 300px; }
     .label { flex: 0 1 auto; }";

/// A label in a flex row: the row, the label (an IFC root) and its text.
fn flex_label(s: &str) -> (RinchDocument, NodeId, NodeId, NodeId) {
    let mut doc = doc_with(LABEL_CSS);
    let body = doc.body();
    let row = el(&mut doc, body, "div", "row");
    let label = el(&mut doc, row, "div", "label");
    let t = text(&mut doc, label, s);
    doc.resolve_layout(VP.0, VP.1);
    doc.resolve_layout(VP.0, VP.1);
    doc.tree.perf.reset();
    (doc, row, label, t)
}

/// The label's border box and its paint layout's line count.
fn label_geometry(doc: &RinchDocument, label: NodeId) -> ((f32, f32, f32, f32), usize) {
    let n = doc.tree.get(label.0).unwrap();
    let l = &n.layout;
    let lines = n.text_layout.as_ref().map_or(0, |tl| tl.layout.len());
    ((l.x, l.y, l.width, l.height), lines)
}

/// #2540: a flex item's min-content measure offers it no room, so a label
/// sized by its content is wider than its room, and #2425 broke its lines
/// again at its own width — on every change of its text (a clock), though a
/// single word has the same one line at any width. The room's lines have no
/// soft break and no atomic inline, so they are those lines, and the measure
/// keeps them: no second build (`ifc_rebreak_at_width` was 1 per change),
/// and the label's box and lines are the ones the re-break gave.
#[test]
fn a_one_line_flex_label_is_not_broken_again_at_its_width() {
    let (mut doc, row, label, t) = flex_label("12:34");
    let before = label_geometry(&doc, label);

    doc.set_text_content(t, "12:35");
    doc.resolve_layout(VP.0, VP.1);
    let s = doc.tree.perf.end_frame();
    // The geometry first: the box the re-break gave (the same before the fix).
    let after = label_geometry(&doc, label);
    assert_eq!(after.1, 1, "one line");
    assert_eq!(after.0.3, before.0.3, "the same height");
    assert_eq!(
        after,
        ((0.0, 0.0, 40.0, 20.0), 1),
        "the label's box and lines"
    );
    expect(
        "a one-word flex label's text changes",
        &s,
        &[
            (ShapeMeasureIfc, 3),
            (ShapeIfcBuild, 1),
            (IfcMeasureCacheHits, 1),
            (IfcMeasureInvalidations, 3),
            (LayoutResolves, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 4),
        ],
    );

    // The lines kept stand for the at-width ones in the measure cache: a
    // layout asking the same sizes again is served, not broken again.
    doc.set_style(row, "width", "250px");
    doc.resolve_layout(VP.0, VP.1);
    let s = doc.tree.perf.end_frame();
    expect(
        "the row's width changes",
        &s,
        &[
            (StyleResolves, 1),
            (ElementsCascaded, 1),
            (StyleNodesVisited, 2),
            (StyleInvalidations, 1),
            (TaffyStyleSyncs, 1),
            (TaffyStyleChanges, 1),
            (IfcMeasureCacheHits, 2),
            (LayoutResolves, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 2),
        ],
    );
    assert_eq!(label_geometry(&doc, label), ((0.0, 0.0, 40.0, 20.0), 1));
}

/// The re-break is still made where the room's lines wrapped: two words at
/// a min-content room are two lines, and the box is laid out with the lines
/// of its own width. Kept in the measure cache with the room's answer, it is
/// not built again for a layout that measures the label again at the same
/// widths (the row's width changes), and is built again when the label's
/// width does (longer words). One word again builds none.
#[test]
fn a_wrapped_flex_label_is_broken_again_only_when_its_width_changes() {
    let (mut doc, row, label, t) = flex_label("12 34");
    assert_eq!(label_geometry(&doc, label), ((0.0, 0.0, 41.0, 20.0), 1));

    doc.set_style(row, "width", "250px");
    doc.resolve_layout(VP.0, VP.1);
    let s = doc.tree.perf.end_frame();
    expect(
        "the row's width changes",
        &s,
        &[
            (StyleResolves, 1),
            (ElementsCascaded, 1),
            (StyleNodesVisited, 2),
            (StyleInvalidations, 1),
            (TaffyStyleSyncs, 1),
            (TaffyStyleChanges, 1),
            // The min-content measure is served its at-width lines too.
            (IfcMeasureCacheHits, 2),
            (LayoutResolves, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 2),
        ],
    );
    assert_eq!(label_geometry(&doc, label), ((0.0, 0.0, 41.0, 20.0), 1));

    doc.set_text_content(t, "1234 5678");
    doc.resolve_layout(VP.0, VP.1);
    let s = doc.tree.perf.end_frame();
    expect(
        "the label's words get longer",
        &s,
        &[
            (ShapeMeasureIfc, 3),
            // Two lines at the min-content room: broken again at its width.
            (IfcRebreakAtWidth, 1),
            (ShapeIfcBuild, 1),
            (IfcMeasureCacheHits, 1),
            (IfcMeasureInvalidations, 3),
            (LayoutResolves, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 4),
        ],
    );
    assert_eq!(label_geometry(&doc, label), ((0.0, 0.0, 79.0, 20.0), 1));

    // A checked write (#3313; the last one armed the label's log): its
    // answers change, so the compute runs, served the one the check took
    // from the label's cache. It forgets the label's measures once, where
    // the unchecked path forgot them three times over (the text's root, its
    // parent and the root again, all the label).
    doc.set_text_content(t, "12345678");
    doc.resolve_layout(VP.0, VP.1);
    let s = doc.tree.perf.end_frame();
    expect(
        "one word again",
        &s,
        &[
            (ShapeMeasureIfc, 3),
            (ShapeIfcBuild, 1),
            (IfcMeasureCacheHits, 1),
            (IfcMeasureInvalidations, 1),
            (TextWritesRelaidOut, 1),
            (LayoutResolves, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 4),
        ],
    );
    assert_eq!(label_geometry(&doc, label), ((0.0, 0.0, 75.0, 20.0), 1));
}

/// A grid's `auto` track asks its items' min-content sizes again on a later
/// layout, from the measure cache: the one-line label's kept lines are its
/// at-width answer there (#2540), so the label is served, not shaped, when
/// a sibling's text changes. (Without that answer stored the cached entry,
/// wider than its room, would be refused and the label shaped again.) When
/// the label's own text changes, only its paint layout is built: the
/// sibling's track moves by a fraction of a pixel, and its one line fits
/// both widths (`ifc::WidthKeep`, #3243; it was built too until then), and
/// the same for the label when the sibling's text changes.
#[test]
fn a_one_line_grid_label_is_served_its_kept_lines_from_the_cache() {
    let mut doc =
        doc_with(".grid { display: grid; grid-template-columns: auto auto; width: 300px; }");
    let body = doc.body();
    let grid = el(&mut doc, body, "div", "grid");
    let label = el(&mut doc, grid, "div", "");
    let t = text(&mut doc, label, "12:34");
    let other = el(&mut doc, grid, "div", "");
    let o = text(&mut doc, other, "a b");
    doc.resolve_layout(VP.0, VP.1);
    doc.resolve_layout(VP.0, VP.1);
    doc.tree.perf.reset();

    doc.set_text_content(t, "12:35");
    doc.resolve_layout(VP.0, VP.1);
    let s = doc.tree.perf.end_frame();
    assert_eq!(label_geometry(&doc, label), ((0.0, 0.0, 158.0, 20.0), 1));
    expect(
        "the grid label's text changes",
        &s,
        &[
            (ShapeMeasureIfc, 4),
            (ShapeIfcBuild, 1),
            (IfcMeasureCacheHits, 5),
            (IfcMeasureInvalidations, 3),
            (LayoutResolves, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 9),
        ],
    );

    doc.set_text_content(o, "a c");
    doc.resolve_layout(VP.0, VP.1);
    let s = doc.tree.perf.end_frame();
    assert_eq!(label_geometry(&doc, label), ((0.0, 0.0, 159.0, 20.0), 1));
    // Every shape is the sibling's: its two words wrap at its min-content
    // room, so its own re-break is made. The label's box grows a pixel and
    // its one line fits both widths, so its paint layout is kept
    // (`ifc::WidthKeep`, #3243; it was built again until then).
    expect(
        "a sibling's text changes",
        &s,
        &[
            (ShapeMeasureIfc, 4),
            (IfcRebreakAtWidth, 1),
            (ShapeIfcBuild, 1),
            (IfcMeasureCacheHits, 5),
            (IfcMeasureInvalidations, 3),
            (LayoutResolves, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 9),
        ],
    );
}
