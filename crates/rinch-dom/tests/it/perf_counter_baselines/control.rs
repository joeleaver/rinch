//! The positive control: every counter rinch-dom owns fires on some path.

use super::*;

const AXIS_FACE: &[u8] = include_bytes!("../../../assets/fonts/axis-test/RinchAxisTest.ttf");
const INTER_FACE: &[u8] = include_bytes!("../../../assets/fonts/Inter-Regular.ttf");

// ── Positive control ───────────────────────────────────────────────────────

/// Every counter rinch-dom owns fires on *some* path. Without this, a
/// counter that no scenario reaches could lose its increment and every
/// baseline would still pass with it at 0.
///
/// The shell-only counters (paint frames, repaint reasons, repainted and
/// surface pixels, hit tests, the reactive deltas, present time) are pinned
/// by `crates/rinch/src/app/tests/perf_stats_tests/` instead.
#[test]
fn every_rinch_dom_counter_fires_somewhere() {
    let mut doc = RinchDocument::new();
    doc.set_animation_clock_ms(Some(1_000_000.0)); // pinned: exact samples (#2267)
    doc.load_css(
        "
        body { font-size: 16px; line-height: 20px; }
        .flex { display: flex; }
        .chip { display: inline-block; padding: 2px; }
        .clip { width: 60px; overflow: hidden; white-space: nowrap;
                text-overflow: ellipsis; }
        .calc { width: calc(50% - 10px); height: 10px; }
        .z { position: relative; z-index: 1; }
        .vw { width: 10vw; height: 4px; }
        .gen::before { content: \"*\"; }
        .inset { width: 20px; height: 20px; box-shadow: inset 0 0 4px rgb(0, 0, 0); }
        .hang { width: 1px; }
        .sized { width: 80px; height: 20px; }
        @media (min-width: 801px) { .mq { color: rgb(0, 0, 255); } }
        body:has(> .late) { --has: 1; }
        ",
    );
    let body = doc.body();
    // An IFC root holding an atomic inline.
    let p = doc.create_element("p");
    let t = doc.create_text("hello ");
    doc.append_child(p, t);
    let chip = doc.create_element("span");
    doc.set_attribute(chip, "class", "chip");
    let ct = doc.create_text("chip");
    doc.append_child(chip, ct);
    doc.append_child(p, chip);
    doc.append_child(body, p);
    // A text leaf that is a flex item (measured through `NodeContext::Text`).
    let flex = doc.create_element("div");
    doc.set_attribute(flex, "class", "flex");
    let ft = doc.create_text("flex item text");
    doc.append_child(flex, ft);
    doc.append_child(body, flex);
    // A flex item of a fixed size holding only text: a write to it is
    // checked (#3313), and its answers cannot change.
    let row = doc.create_element("div");
    doc.set_attribute(row, "class", "flex");
    let sized = doc.create_element("span");
    doc.set_attribute(sized, "class", "sized");
    let st = doc.create_text("1");
    doc.append_child(sized, st);
    doc.append_child(row, sized);
    doc.append_child(body, row);
    // Ellipsis truncation.
    let clip = doc.create_element("div");
    doc.set_attribute(clip, "class", "clip");
    let clt = doc.create_text("a line much too long for sixty pixels");
    doc.append_child(clip, clt);
    doc.append_child(body, clip);
    // A mixed calc() (the fixpoint), an input (painted text) and a stacking
    // context of its own.
    let calc = doc.create_element("div");
    doc.set_attribute(calc, "class", "calc z");
    doc.append_child(body, calc);
    let input = doc.create_element("input");
    doc.set_attribute(input, "value", "typed");
    doc.append_child(body, input);
    // A submit button (#1195, review of #1302): exercises
    // `shape_form_control_label`'s `cached_label_width`.
    let submit = doc.create_element("input");
    doc.set_attribute(submit, "type", "submit");
    doc.append_child(body, submit);
    // An auto-width select (sized from its option label, #1098).
    let select = doc.create_element("select");
    let option = doc.create_element("option");
    let ot = doc.create_text("option");
    doc.append_child(option, ot);
    doc.append_child(select, option);
    doc.append_child(body, select);
    // A viewport-unit user, generated content, and a media-query dependant.
    let vw = doc.create_element("div");
    doc.set_attribute(vw, "class", "vw gen mq");
    doc.append_child(body, vw);
    // A blurred inset shadow (painted as a mask).
    let inset = doc.create_element("div");
    doc.set_attribute(inset, "class", "inset");
    doc.append_child(body, inset);
    // An inline element's padding at a soft wrap (#1426): at 1px every word
    // overflows, and parley breaks after the span's start edge box, where CSS
    // does not, so the paragraph takes the hang pass. (Preserved spaces at a
    // soft wrap took it until parley 0.12, which hangs them itself.)
    let hang = doc.create_element("div");
    doc.set_attribute(hang, "class", "hang");
    doc.set_inner_html(hang, "a <span style=\"padding: 0 4px\">bb cc</span> d");
    doc.append_child(body, hang);

    // A `font-size-adjust`ed paragraph sized in `ch`: its used size is
    // searched for by the provider and by parley (#3781).
    let adjusted = doc.create_element("p");
    doc.set_attribute(
        adjusted,
        "style",
        "font-size-adjust: ex-height 0.5; width: 10ch",
    );
    doc.set_inner_html(adjusted, "adjusted");
    doc.append_child(body, adjusted);

    // A paragraph ending in a forced break: parley's empty line after it is
    // broken away (#1172).
    let trailing_br = doc.create_element("div");
    doc.set_inner_html(trailing_br, "x<br>");
    doc.append_child(body, trailing_br);

    doc.resolve_layout(VP.0, VP.1);
    // A text edit: cache retains, and hits on the second measure.
    doc.set_text_content(t, "hello again ");
    doc.resolve_layout(VP.0, VP.1);
    // Text writes checked against their box's measures (#3313): the first
    // write to each arms its log; the fixed-size item's second is cut off,
    // and the flex container's own text, longer again, is laid out again.
    doc.set_text_content(st, "2");
    doc.set_text_content(ft, "flex item text, longer");
    doc.resolve_layout(VP.0, VP.1);
    doc.set_text_content(st, "3");
    doc.set_text_content(ft, "flex item text, longer still");
    doc.resolve_layout(VP.0, VP.1);
    // A colour-only restyle: the text-only skip, and a paint-only one after.
    doc.set_style(p, "color", "rgb(255, 0, 0)");
    doc.resolve_layout(VP.0, VP.1);
    doc.resolve_layout(VP.0, VP.1);
    // A class write: an invalidation snapshot, which Stylo's invalidator
    // processes, and the `:has()` one too (`body:has(> .late)` searched `p`).
    // (A `style` write takes none since #3527: no rule names the attribute,
    // and the inline block restyles the element on its own.)
    doc.set_attribute(p, "class", "late");
    doc.resolve_layout(VP.0, VP.1);
    // A reader of the root's line height, for the restyle below (#3695).
    let rlh = doc.create_element("div");
    doc.set_attribute(rlh, "style", "width: 1rlh");
    doc.append_child(body, rlh);
    doc.resolve_layout(VP.0, VP.1);
    // Whole-document restyles by each reason rinch-dom can be asked for.
    // A `<style>` whose rule Stylo cannot bucket by id/class/tag (`:root`) is
    // one (a `.class` rule matching nothing restyles nothing since #884). It
    // goes first: after the device-pixel-ratio change below a whole-document
    // walk is already pending, and the sheet adds nothing to it.
    let style = doc.create_element("style");
    let css = doc.create_text(":root { --late: blue; }");
    doc.append_child(style, css);
    doc.append_child(body, style);
    doc.recompute_all_styles_full();
    doc.set_device_pixel_ratio(2.0);
    doc.load_css("html { font-size: 20px; }");
    // 800 -> 801 flips the `min-width: 801px` query: a full restyle.
    doc.resolve_layout(VP.0 + 1.0, VP.1);
    // 801 -> 802 flips nothing: only the `vw` user restyles.
    doc.resolve_layout(VP.0 + 2.0, VP.1);
    // The root's line height alone, which the `rlh` above read.
    doc.load_css("html { line-height: 30px; }");
    doc.resolve_layout(VP.0 + 2.0, VP.1);
    // The initial font registered twice, a 16px line then a 20px one: a
    // media query in `lh` flips between them (#3710), whatever the host's
    // own serif face.
    doc.load_css("@media (min-width: 45lh) { .mq { color: rgb(0, 128, 0); } }");
    for (bytes, family) in [(AXIS_FACE, "MqAxis"), (INTER_FACE, "MqInter")] {
        let registered = doc.font_cx.collection.register_fonts(
            parley::fontique::Blob::new(std::sync::Arc::new(bytes)),
            Some(parley::fontique::FontInfoOverride {
                family_name: Some(family),
                ..Default::default()
            }),
        );
        doc.font_cx.collection.set_generic_families(
            parley::fontique::GenericFamily::Serif,
            core::iter::once(registered[0].0),
        );
        doc.note_fonts_registered();
        doc.resolve_layout(VP.0 + 2.0, VP.1);
    }
    // A structural change (scoped), then a bare whole-document request.
    let extra = doc.create_element("div");
    doc.append_child(flex, extra);
    doc.resolve_layout(VP.0 + 2.0, VP.1);
    doc.tree.ifc.ifc_dirty = true;
    doc.tree.invalidation.layout_dirty = true;
    doc.resolve_layout(VP.0 + 2.0, VP.1);
    let mut painter = TinySkiaPainter::new(VP.0 as u32, VP.1 as u32);
    rinch_dom::paint::paint_document(
        &doc.tree,
        &mut painter,
        1.0,
        VP,
        &mut doc.font_cx,
        &mut doc.layout_cx,
    );
    let total = doc.tree.perf.end_frame();

    let rinch_dom_counters = [
        StyleResolves,
        ElementsCascaded,
        ElementsRecascaded,
        StyleNodesVisited,
        PseudoElementPasses,
        FullRestyles,
        FullRestyleViewport,
        FullRestyleTheme,
        FullRestyleStylesheet,
        FullRestyleDpr,
        FullRestyleRootFontSize,
        FullRestyleRootLineHeight,
        FullRestyleMediaFonts,
        StyleInvalidations,
        RelativeInvalidations,
        ViewportUnitRestyles,
        FullStyleWalks,
        TaffyStyleSyncs,
        TaffyStyleChanges,
        ShapeMeasureIfc,
        ShapeMeasureText,
        ShapeIfcBuild,
        ShapeAtomicInline,
        EllipsisBuilds,
        EllipsisShapes,
        ShapePaint,
        ShapeSelectLabel,
        ShapeFormControlMetrics,
        ShapeFormControlLabel,
        IfcMeasureCacheHits,
        IfcMeasureInvalidations,
        IfcSignatureChanges,
        IfcHangPasses,
        IfcHangLines,
        IfcPhantomRebreaks,
        LayoutResolves,
        LayoutSkippedPaintOnly,
        LayoutSkippedTextOnly,
        TextWritesCutOff,
        TextWritesRelaidOut,
        IfcSetupPasses,
        IfcFullPasses,
        IfcFullInitial,
        IfcFullTheme,
        IfcFullUnattributed,
        IfcScopedPasses,
        IfcScopeContainers,
        IfcScopeNodes,
        TaffyRootComputes,
        TaffyMeasureCalls,
        InlineBlockComputes,
        CalcFixpointPasses,
        PaintNodesVisited,
        StackingOrderBuilds,
        InsetShadowMaskPx,
        SizeAdjustSearches,
        TimeStyleNs,
        TimeLayoutNs,
        TimeIfcSetupNs,
        TimeTaffyComputeNs,
        TimeBuildIfcNs,
    ];
    let silent: Vec<&str> = rinch_dom_counters
        .iter()
        .filter(|&&c| total.get(c) == 0)
        .map(|c| c.name())
        .collect();
    assert!(
        silent.is_empty(),
        "these rinch-dom counters never fired: {silent:?}\n{total:?}"
    );
    assert_eq!(
        total.get(TaffyRootComputes),
        doc.tree.taffy_computes,
        "taffy_root_computes mirrors NodeTree::taffy_computes"
    );
    assert_eq!(
        total.get(IfcSetupPasses),
        doc.tree.ifc_setup_passes,
        "ifc_setup_passes mirrors NodeTree::ifc_setup_passes"
    );
}
