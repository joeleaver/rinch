//! #2346: an `inline-block` inside a `position: relative` inline span is hit
//! where the span's offset moved it — where it is painted and where Chrome
//! 156's `elementFromPoint` finds it — and the place it would have been
//! without the offset is not it any more.

use super::hit_test;
use rinch_core::dom::{DomContent, DomTree, NodeId};
use rinch_dom::RinchDocument;

/// `(doc, container, box)`: `lead <span rel {offset}><ib></span>` in a block
/// at `(100, 50)`.
fn case(offset: &str) -> (RinchDocument, NodeId, NodeId) {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let c = doc.create_element("div");
    doc.set_attribute(
        c,
        "style",
        "position: absolute; left: 100px; top: 50px; width: 300px; height: 100px; \
         font: 16px/20px sans-serif",
    );
    doc.append_child(body, c);
    doc.set_inner_html(
        c,
        &format!(
            r#"lead <span style="position: relative; {offset}"><span id="ib" style="display: inline-block; width: 30px; height: 20px"></span></span>"#
        ),
    );
    doc.resolve_layout(800.0, 600.0);
    let ib = rinch_dom::testing::query_selector(&doc.tree, "#ib")[0];
    (doc, c, NodeId(ib))
}

fn center(doc: &RinchDocument, id: NodeId) -> (f32, f32) {
    let r = rinch_dom::paint::painted_border_box(&doc.tree, id.0, 1.0);
    (((r.x0 + r.x1) / 2.0) as f32, ((r.y0 + r.y1) / 2.0) as f32)
}

/// Moved 40px right and 12px down (more than the box's own size, so the two
/// places do not overlap): its new centre hits it, its old one hits the
/// container.
///
/// Before the fix the box was laid out, painted and hit at its unmoved place.
#[test]
fn the_moved_inline_block_is_hit_where_it_moved() {
    let (twin, _, twin_ib) = case("");
    let (old_x, old_y) = center(&twin, twin_ib);
    assert_eq!(
        hit_test(&twin.tree, old_x, old_y),
        Some(twin_ib.0),
        "positive control: the unmoved box is hit at its centre"
    );

    let (doc, c, ib) = case("left: 40px; top: 12px");
    let (x, y) = center(&doc, ib);
    assert_eq!(
        (x - old_x, y - old_y),
        (40.0, 12.0),
        "painted 40px right, 12px down"
    );
    assert_eq!(
        hit_test(&doc.tree, x, y),
        Some(ib.0),
        "hit where it is painted"
    );
    assert_eq!(
        hit_test(&doc.tree, old_x, old_y),
        Some(c.0),
        "not where it was: that point is the container's"
    );
}

/// A point on the span's moved **text** finds the span's text node (#2404),
/// which link hover and the editor's link click ask: moved 40px right, its
/// drawn text overlaps where the unmoved lines have ` tail`, which the
/// point used to find.
#[test]
fn the_moved_text_is_found_where_it_is_drawn() {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let c = doc.create_element("div");
    doc.set_attribute(
        c,
        "style",
        "position: absolute; left: 100px; top: 50px; width: 300px; height: 100px; \
         font: 16px/20px sans-serif",
    );
    doc.append_child(body, c);
    doc.set_inner_html(
        c,
        r#"lead <span id="s" style="position: relative; left: 40px; top: 4px">text</span> tail"#,
    );
    doc.resolve_layout(800.0, 600.0);
    let s = rinch_dom::testing::query_selector(&doc.tree, "#s")[0];
    let span_text = doc.tree.get(s).unwrap().children[0];
    // The drawn `e` (flat byte 6), from where its glyph is drawn.
    let g = rinch_dom::text_query::glyph_bounds_for_offset(&doc, c.0, 6).unwrap();
    let (cx, cy) = rinch_dom::paint::compute_absolute_position(&doc.tree, c.0, 1.0);
    let (x, y) = (
        cx as f32 + g.x + g.width / 2.0,
        cy as f32 + g.y + g.height / 2.0,
    );
    assert_eq!(
        super::text_node_at(&doc.tree, c.0, x, y),
        Some(span_text),
        "the span's text is under the point"
    );
}

/// A block inside a relative split inline (#2408) is hit across the whole
/// area it is drawn in, even where it overlaps the unmoved anonymous block
/// box of the run after it (review of #2497): Chrome 157's
/// `elementFromPoint` answers the block there, the inline being positioned.
/// Moved `left: 40px; top: 30px`, the block covers `y 50..70` of the
/// container and the `b` run's box `y 40..60`; with `top: 5px` on a link,
/// the block's `y 5..25` overlaps the `more` run's `20..40`. Both with the
/// container in flow and as a stacking context of its own.
#[test]
fn a_moved_block_in_a_split_inline_is_hit_over_the_next_runs_box() {
    for container in ["", "position: relative; z-index: 1;"] {
        for (inner, probe) in [
            (
                r#"lead <span style="position: relative; left: 40px; top: 30px">a<div id="d" style="width: 30px; height: 20px"></div>b</span>"#,
                5.0,
            ),
            (
                r#"<a href="x" style="position: relative; top: 5px"><div id="d" style="width: 30px; height: 20px"></div>more</a>"#,
                17.0,
            ),
        ] {
            let mut doc = RinchDocument::new();
            let body = doc.body();
            let c = doc.create_element("div");
            doc.set_attribute(
                c,
                "style",
                &format!("{container} width: 300px; font: 16px/20px sans-serif"),
            );
            doc.append_child(body, c);
            doc.set_inner_html(c, inner);
            doc.resolve_layout(800.0, 600.0);
            let d = rinch_dom::testing::query_selector(&doc.tree, "#d")[0];
            let r = rinch_dom::paint::painted_border_box(&doc.tree, d, 1.0);
            for dy in [probe, 18.0] {
                let (x, y) = ((r.x0 + 15.0) as f32, (r.y0 + dy) as f32);
                assert_eq!(
                    hit_test(&doc.tree, x, y),
                    Some(d),
                    "{container:?} {inner}: {dy}px into the block"
                );
            }
        }
    }
}

/// #2819: a `position: relative` span after an absolute box is painted over
/// it, so it is hit over it: a point on the span's text answers the IFC root
/// (whose text it is, as for any text in its lines) and the span's text
/// node under it, not the box. With the span `static`, or the span
/// `pointer-events: none`, the box is hit.
///
/// Before #2819 the span was drawn with its IFC's lines, under the box, and
/// the box was hit.
#[test]
fn a_relative_span_over_an_earlier_absolute_box_is_hit_over_it() {
    let case = |span_style: &str| {
        let mut doc = RinchDocument::new();
        let body = doc.body();
        let c = doc.create_element("div");
        doc.set_attribute(
            c,
            "style",
            "position: absolute; left: 100px; top: 50px; width: 400px; height: 100px; \
             font: 40px/100px sans-serif",
        );
        doc.append_child(body, c);
        doc.set_inner_html(
            c,
            &format!(
                r#"<div id="abs" style="position: absolute; left: 0; top: 0; width: 300px; height: 100px"></div><span id="s" style="{span_style}">MM</span>"#
            ),
        );
        doc.resolve_layout(800.0, 600.0);
        let abs = rinch_dom::testing::query_selector(&doc.tree, "#abs")[0];
        let s = rinch_dom::testing::query_selector(&doc.tree, "#s")[0];
        (doc, c, abs, s)
    };
    // On the first `M`, inside the line, off the fixed point of the box's
    // corner.
    let (x, y) = (100.0 + 13.0, 50.0 + 47.0);

    let (doc, _, abs, _) = case("");
    assert_eq!(
        hit_test(&doc.tree, x, y),
        Some(abs),
        "positive control: a static span is under the box"
    );
    let (doc, _, abs, _) = case("position: relative; pointer-events: none");
    assert_eq!(
        hit_test(&doc.tree, x, y),
        Some(abs),
        "a span that takes no pointer passes it to the box"
    );

    let (doc, c, _, s) = case("position: relative");
    assert_eq!(
        hit_test(&doc.tree, x, y),
        Some(c.0),
        "the span's text, over the box"
    );
    let span_text = doc.tree.get(s).unwrap().children[0];
    assert_eq!(
        super::text_node_at(&doc.tree, c.0, x, y),
        Some(span_text),
        "the span's text is under the point"
    );
    let (doc, c, _, _) = case("position: relative; left: 7px; top: 5px");
    assert_eq!(
        hit_test(&doc.tree, x, y),
        Some(c.0),
        "a moved span is hit where it is drawn"
    );
}

/// A `filter` on a static inline span (#2869) makes it a stacking context
/// painted in its own entry, but does not change what a point hits (Chrome
/// 158: filters do not affect hit testing): the inline-block in it is hit at
/// its box, and the span's shadow 30px under it is the container's, as with
/// no filter.
#[test]
fn a_filtered_span_is_hit_as_without_its_filter() {
    let place = |filter: &str| {
        let mut doc = RinchDocument::new();
        let body = doc.body();
        let c = doc.create_element("div");
        doc.set_attribute(
            c,
            "style",
            "position: absolute; left: 100px; top: 50px; width: 300px; height: 100px; \
             font: 16px/20px sans-serif",
        );
        doc.append_child(body, c);
        doc.set_inner_html(
            c,
            &format!(
                r#"lead <span style="{filter}">text <span id="ib" style="display: inline-block; width: 30px; height: 20px"></span></span>"#
            ),
        );
        doc.resolve_layout(800.0, 600.0);
        let ib = rinch_dom::testing::query_selector(&doc.tree, "#ib")[0];
        (doc, c, NodeId(ib))
    };
    for filter in ["", "filter: drop-shadow(0 30px 0 red)"] {
        let (doc, c, ib) = place(filter);
        assert_eq!(
            rinch_dom::paint::paints_in_own_entry(
                doc.tree
                    .get(doc.tree.get(ib.0).unwrap().parent.unwrap())
                    .unwrap()
            ),
            !filter.is_empty(),
            "the filtered span paints in its own entry"
        );
        let (x, y) = center(&doc, ib);
        assert_eq!(hit_test(&doc.tree, x, y), Some(ib.0), "{filter:?}: the box");
        assert_eq!(
            hit_test(&doc.tree, x, y + 30.0),
            Some(c.0),
            "{filter:?}: the shadow is not the span's"
        );
    }
}

/// An `inline-block` moved by its **own** offset (#3956) is hit there, and
/// not where its line left its place; inside a clipping box, only where the
/// box shows it.
#[test]
fn a_box_moved_by_its_own_offset_is_hit_where_it_is_painted() {
    let build = |clip: &str, offset: &str| {
        let mut doc = RinchDocument::new();
        let body = doc.body();
        doc.set_inner_html(
            body,
            &format!(
                r#"<div id="c" style="position: absolute; left: 100px; top: 50px; width: 300px; height: 40px; font: 16px/20px sans-serif; {clip}">lead <b id="ib" style="display: inline-block; width: 30px; height: 20px; {offset}"></b></div>"#
            ),
        );
        doc.resolve_layout(800.0, 600.0);
        let find = |s| rinch_dom::testing::query_selector(&doc.tree, s)[0];
        let ids = (NodeId(find("#c")), NodeId(find("#ib")));
        (doc, ids.0, ids.1)
    };
    let (still, _, still_ib) = build("", "");
    let (old_x, old_y) = center(&still, still_ib);
    // The second is outside the container's box altogether.
    for (dx, dy) in [(40.0, 12.0), (60.0, 90.0)] {
        let offset = format!("position: relative; left: {dx}px; top: {dy}px");
        let (doc, c, ib) = build("", &offset);
        assert_eq!(center(&doc, ib), (old_x + dx, old_y + dy));
        assert_eq!(hit_test(&doc.tree, old_x + dx, old_y + dy), Some(ib.0));
        assert_eq!(hit_test(&doc.tree, old_x, old_y), Some(c.0));
    }
    let (doc, _, ib) = build("overflow: hidden", "position: relative; top: 90px");
    assert_ne!(hit_test(&doc.tree, old_x, old_y + 90.0), Some(ib.0));
    // In a filtered span, whose own sequence holds its entry.
    let (mut doc, c, _) = build("", "");
    doc.set_inner_html(
        c,
        r#"lead <span style="filter: blur(1px)">x<b id="ib" style="display: inline-block; width: 30px; height: 20px; position: relative; top: 90px"></b></span>"#,
    );
    doc.resolve_layout(800.0, 600.0);
    let ib = NodeId(rinch_dom::testing::query_selector(&doc.tree, "#ib")[0]);
    let (x, y) = center(&doc, ib);
    assert_eq!(hit_test(&doc.tree, x, y), Some(ib.0));
}

/// A span that is a layer is hit through its whole sequence: a box on its
/// line, one moved by its own offset, one in a layered span inside it, and an
/// absolute box (#3956).
#[test]
fn every_box_in_a_layered_span_is_hit_where_it_is_painted() {
    for span in [
        "position: sticky; top: 0",
        "position: relative; z-index: 1",
        "opacity: 0.9",
        "filter: blur(0.1px)",
    ] {
        for (outer, own) in [
            ("", ""),
            ("", "position: relative; left: 40px; top: 60px"),
            ("position: relative", "position: relative; top: 60px"),
            ("position: sticky", ""),
            ("", "position: absolute; left: 40px; top: 60px"),
        ] {
            let mut doc = RinchDocument::new();
            let body = doc.body();
            doc.set_inner_html(
                body,
                &format!(
                    "<p id=p style='margin: 20px; padding: 10px; position: relative; font: 16px/20px sans-serif'>t <span style='{span}'>x <i style='{outer}'><b id=ib style='display: inline-block; width: 30px; height: 20px; {own}'></b></i></span></p>"
                ),
            );
            doc.resolve_layout(800.0, 600.0);
            let id = |s: &str| NodeId(rinch_dom::testing::query_selector(&doc.tree, s)[0]);
            let (x, y) = center(&doc, id("#ib"));
            let hit = hit_test(&doc.tree, x, y);
            assert_eq!(hit, Some(id("#ib").0), "{span} | {outer} | {own}");
        }
    }
}

/// Of two boxes one over the other in a span that is a stacking context, the
/// one painted last is hit: the higher `z-index`, not the later on the line.
#[test]
fn boxes_in_a_layered_span_are_hit_in_paint_order() {
    let b = "display: inline-block; width: 30px; height: 20px; position: relative";
    for span in ["position: sticky; top: 0", "opacity: 0.9"] {
        for (z, top) in [("z-index: 1", "#one"), ("", "#two")] {
            let mut doc = RinchDocument::new();
            let body = doc.body();
            doc.set_inner_html(
                body,
                &format!(
                    "<p style='font-size: 0'><span style='{span}'><b id=one style='{b}; {z}'></b><b id=two style='{b}; left: -30px'></b></span></p>"
                ),
            );
            doc.resolve_layout(800.0, 600.0);
            let id = |s: &str| NodeId(rinch_dom::testing::query_selector(&doc.tree, s)[0]);
            let (x, y) = center(&doc, id("#one"));
            assert_eq!(center(&doc, id("#two")), (x, y), "one over the other");
            assert_eq!(hit_test(&doc.tree, x, y), Some(id(top).0), "{span} | {z}");
        }
    }
}

/// Of two atomic inlines one over the other, the one painted on top is hit,
/// whatever makes it a layer (#3956): `rinch-dom`'s
/// `every_layered_atomic_inline_is_painted_in_tree_order` paints these.
#[test]
fn layered_atomic_inlines_are_hit_in_paint_order() {
    const LAYERS: [&str; 8] = [
        "position: relative",
        "position: sticky; top: 0",
        "transform: rotate(0deg)",
        "opacity: 0.99",
        "filter: brightness(1)",
        "backdrop-filter: brightness(1)",
        "mask-image: linear-gradient(red, red)",
        "opacity: 0.99; z-index: -1",
    ];
    let b = "display: inline-block; width: 30px; height: 20px";
    let hit = |one: &str, two: &str| {
        let mut doc = RinchDocument::new();
        let body = doc.body();
        doc.set_inner_html(
            body,
            &format!(
                "<p style='font-size: 0'><b id=one style='{b}; {one}'></b><i style='margin-left: -30px'><b id=two style='{b}; {two}'></b></i></p>"
            ),
        );
        doc.resolve_layout(800.0, 600.0);
        let id = |s: &str| NodeId(rinch_dom::testing::query_selector(&doc.tree, s)[0]);
        let (x, y) = center(&doc, id("#one"));
        assert_eq!(center(&doc, id("#two")), (x, y), "one over the other");
        let at = hit_test(&doc.tree, x, y);
        [("one", "#one"), ("two", "#two")]
            .into_iter()
            .find(|(_, s)| at == Some(id(s).0))
            .map(|(name, _)| name)
    };
    for later in LAYERS {
        for earlier in LAYERS {
            assert_eq!(hit(earlier, later), Some("two"), "{later} after {earlier}");
        }
        assert_eq!(
            hit(later, "z-index: 1"),
            Some("one"),
            "in flow after {later}"
        );
    }
}
