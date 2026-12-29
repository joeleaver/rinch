//! Ink measured for an IFC root whose shaped lines are evicted
//! (`crate::text_residency`), from the line metrics its summary keeps.
//!
//! The whole-document walks that measure ink without painting (the clip
//! proof, `layer_bounds`, and damage, `paint::ink_outsets_in`) find an inline
//! element's fragments in the glyphs. Paint is the only reader that shapes an
//! evicted root again, so for one of those walks reaching an evicted root an
//! answer is made here from what the summary keeps, larger than the exact one
//! and never smaller. Only roots `text_residency::lines_evictable` lets go
//! reach it, and it relies on what that keeps out: inline boxes, text moved
//! off its line, a relative offset.

use super::text::{inline_border_widths, line_reach};
use crate::node::{Node, RawNodeId};
use peniko::kurbo::Rect;

/// A rect holding every fragment border box of the element `span` describes
/// (its bytes, padding) in an **evicted** IFC root, in device px relative to
/// the root's content origin, from the line metrics the summary keeps: every
/// line, as wide as it reaches ([`line_reach`]) and from its ascent above
/// the baseline to its descent below, grown by the element's top and bottom
/// padding and border, then widened to whole device pixels.
///
/// It holds each fragment `text::span_box_rects` would measure because what an
/// evicted root's lines can hold is narrow (`text_residency`): no inline box
/// (so no edge box: the element's sides are its glyphs), no text moved off
/// its line and no relative offset, so each fragment is its clusters'
/// extent, inside the line's reach, between the line's ascent and descent
/// grown by the padding and border; and a fragment's edges snap to the
/// nearest device pixel, inside the whole pixels round them. It is larger
/// than the fragments, never smaller: the ink it stands for is measured
/// generously while the root is not drawn, and exactly once paint shapes it
/// again. An element the exact walk finds no fragment for (one whose text
/// is all collapsed away) still gets a rect here: more ink, never less.
///
/// `layers` are the elements with a paint layer of their own under it, whose
/// fragments join its outline (#3838). In an evicted root those are only
/// `position: sticky` ones (a relative or stacking-context span keeps its
/// root resident, `relative_spans_resting`), which no offset moves; their
/// fragments are on the same lines, so the reach grows by the largest
/// padding and border among them and the element.
pub(super) fn outline_reach<'a, 's>(
    get: impl Fn(RawNodeId) -> Option<&'a Node>,
    inline_layout: &crate::node::InlineLayout,
    span: &'s crate::node::InlineBackgroundSpan,
    layers: impl Iterator<Item = &'s crate::node::InlineBackgroundSpan>,
    scale: f64,
) -> Option<Rect> {
    let (mut above, mut below) = (0.0f64, 0.0f64);
    for s in std::iter::once(span).chain(layers) {
        let [bt, _, bb, _] =
            get(s.owner).map_or([0.0; 4], |o| inline_border_widths(&o.computed_style));
        above = above.max(s.padding_top.max(0.0) as f64 + bt);
        below = below.max(s.padding_bottom.max(0.0) as f64 + bb);
    }
    let mut reach: Option<Rect> = None;
    for m in &inline_layout.layout.lines_metrics() {
        let baseline = m.baseline as f64;
        let (x0, x1) = line_reach(m);
        let r = Rect::new(
            x0,
            baseline - crate::ifc::line_ascent(m) as f64 - above,
            x1,
            baseline + crate::ifc::line_descent(m) as f64 + below,
        );
        reach = Some(reach.map_or(r, |a| a.union(r)));
    }
    let r = reach?;
    Some(Rect::new(
        (r.x0 * scale).floor(),
        (r.y0 * scale).floor(),
        (r.x1 * scale).ceil(),
        (r.y1 * scale).ceil(),
    ))
}

#[cfg(test)]
mod tests {
    use crate::RinchDocument;
    use crate::node::RawNodeId;
    use peniko::kurbo::Rect;
    use rinch_core::dom::DomTree;

    const INTER: &[u8] = include_bytes!("../../assets/fonts/Inter-Regular.ttf");

    /// A document whose body holds `<p id="r">` with `html` in it, set in
    /// the bundled Inter (`ProbeFace`) with `css`, laid out in a 300px-wide
    /// window.
    fn doc(css: &str, html: &str) -> (RinchDocument, RawNodeId) {
        use parley::fontique::{Blob, FontInfoOverride};
        let mut doc = RinchDocument::new();
        doc.font_cx.collection.register_fonts(
            Blob::new(std::sync::Arc::new(INTER)),
            Some(FontInfoOverride {
                family_name: Some("ProbeFace"),
                ..Default::default()
            }),
        );
        doc.load_css(&format!(
            "body {{ margin: 0; }} p {{ margin: 0; width: 220px; font: 15px/20px ProbeFace; }} \
             .o {{ outline: 2px solid red; }} {css}"
        ));
        let body = doc.body();
        doc.set_inner_html(body, &format!("<p id=\"r\">{html}</p>"));
        doc.resolve_layout(300.0, 600.0);
        let r = doc.query_selector("#r").unwrap().0;
        (doc, r)
    }

    fn fragments(doc: &RinchDocument, root: RawNodeId, scale: f64) -> Vec<(RawNodeId, Vec<Rect>)> {
        let inline = doc.tree.get(root).unwrap().text_layout.as_ref().unwrap();
        super::super::text::inline_outline_fragments(
            |i| doc.tree.get(i),
            inline,
            scale,
            None,
            |_| true,
        )
    }

    fn holds(outer: Rect, inner: Rect) -> bool {
        outer.x0 <= inner.x0 && outer.y0 <= inner.y0 && outer.x1 >= inner.x1 && outer.y1 >= inner.y1
    }

    /// The rect an evicted root answers for an outlined element holds every
    /// fragment the shaped lines give it: wrapped over lines, aligned,
    /// indented out of the box, a line box shorter than its glyphs, `pre`
    /// text past the box, right to left, with vertical padding (which takes
    /// no room on the line), at several device scales. A border is not a
    /// case: it is painted as a background span, which keeps its root
    /// resident (`text_residency`), so the reach's border terms only keep it
    /// the same shape as the exact fragment.
    #[test]
    fn an_evicted_roots_outline_reach_holds_every_fragment() {
        let long = "alpha beta gamma delta epsilon zeta eta theta iota kappa lambda mu";
        let cases = [
            ("", format!("lead <span class=\"o\">{long}</span> tail")),
            (
                "p { text-align: center; }",
                format!("x <a class=\"o\" href=\"#\">{long}</a> y"),
            ),
            (
                "p { text-align: right; }",
                format!("<b class=\"o\">{long}</b> end"),
            ),
            (
                "p { text-indent: -30px; }",
                format!("<em class=\"o\">{long}</em>"),
            ),
            (
                "p { line-height: 6px; }",
                format!("a <span class=\"o\">{long}</span> b"),
            ),
            (
                "p { white-space: pre; }",
                format!("<span class=\"o\">{long}</span>"),
            ),
            (
                "p { direction: rtl; }",
                format!("a <span class=\"o\">{long}</span> b"),
            ),
            (
                ".o { padding: 5px 0 3px; }",
                format!("a <span class=\"o\">{long}</span> b"),
            ),
            (
                ".big { font-size: 26px; }",
                format!("a <span class=\"o big\">{long}</span> b"),
            ),
            // A sticky span's fragments join the outline round the span
            // holding it (#3838), with its own vertical padding.
            (
                ".s { position: sticky; padding: 9px 0 7px; }",
                format!("a <span class=\"o\">x <span class=\"s\">{long}</span> y</span> b"),
            ),
            // A hidden one's still do (#3851, #3872).
            (
                ".s { position: sticky; padding: 9px 0 7px; visibility: hidden; }",
                format!("a <span class=\"o\">x <span class=\"s\">{long}</span> y</span> b"),
            ),
        ];
        for (css, html) in &cases {
            for scale in [1.0, 1.25, 2.0] {
                let (mut doc, root) = doc(css, html);
                let exact = fragments(&doc, root, scale);
                assert!(
                    !exact.is_empty() && exact.iter().all(|(_, r)| !r.is_empty()),
                    "{css}"
                );
                doc.tree.text_residency.set_evict_everything(true);
                doc.settle_text_residency();
                assert!(
                    !doc.tree
                        .get(root)
                        .unwrap()
                        .text_layout
                        .as_ref()
                        .unwrap()
                        .layout
                        .is_resident(),
                    "{css}: the root is evicted"
                );
                let evicted = fragments(&doc, root, scale);
                assert_eq!(evicted.len(), exact.len(), "{css}: one answer per element");
                for ((owner, rects), (e_owner, reach)) in exact.iter().zip(&evicted) {
                    assert_eq!(owner, e_owner);
                    let [reach] = reach.as_slice() else {
                        panic!("{css}: one rect per element, got {reach:?}");
                    };
                    for r in rects {
                        assert!(holds(*reach, *r), "{css} at {scale}: {reach:?} holds {r:?}");
                    }
                }
            }
        }
    }

    /// A hidden outlined element draws no outline, so an evicted root answers
    /// no reach for it (#3872), while its visible neighbour has one.
    #[test]
    fn an_evicted_roots_hidden_outlined_element_has_no_reach() {
        let (mut doc, root) = doc(
            "",
            "a <span class=\"o\" style=\"visibility: hidden\">hidden</span> \
             <span class=\"o\" id=\"v\">seen</span>",
        );
        let seen = doc.query_selector("#v").unwrap().0;
        doc.tree.text_residency.set_evict_everything(true);
        doc.settle_text_residency();
        let inline = doc.tree.get(root).unwrap().text_layout.as_ref().unwrap();
        assert!(!inline.layout.is_resident(), "the root is evicted");
        let owners: Vec<_> = fragments(&doc, root, 1.0).iter().map(|f| f.0).collect();
        assert_eq!(owners, [seen]);
    }
}
