//! Text far from view (`rinch_dom::text_residency`): the shaped lines of an
//! IFC root several views away from what can be seen are dropped, and shaped
//! again — glyph for glyph the same — when it comes near or something reads
//! them. These tests pin that eviction happens, that it is bounded by what
//! is near rather than by the document's length, and that nothing read from
//! an evicted root (glyphs, carets, selection, a hit's byte, a new width)
//! differs from a root that was never evicted.

use rinch_core::dom::{CaretAffinity, DomContent, DomLayout, DomScroll, DomTree, NodeId};
use rinch_dom::RinchDocument;
use rinch_dom::node::RawNodeId;
use rinch_dom::perf::Counter;
use rinch_dom::text_residency::ensure_shaped;

const FACE: &[u8] = include_bytes!("../assets/fonts/Inter-Regular.ttf");

/// The text of paragraph `i`: long enough to wrap in the 400px scroller.
fn words(i: usize) -> String {
    let w = [
        "alpha", "beta", "gamma", "delta", "epsilon", "zeta", "eta", "theta", "iota", "kappa",
    ];
    (0..30 + i % 17)
        .map(|k| w[(i * 7 + k * 3) % w.len()])
        .collect::<Vec<_>>()
        .join(" ")
}

/// A 200px-tall, 400px-wide scroller holding `n` paragraphs `p0`..; the
/// window is 420x300.
fn page(n: usize) -> RinchDocument {
    page_in(n, "ProbeFace", false)
}

/// Register `face` as family `family` on `doc`'s fonts.
fn register(doc: &mut RinchDocument, face: &'static [u8], family: &'static str) {
    use parley::fontique::{Blob, FontInfoOverride};
    doc.font_cx.collection.register_fonts(
        Blob::new(std::sync::Arc::new(face)),
        Some(FontInfoOverride {
            family_name: Some(family),
            ..Default::default()
        }),
    );
}

/// [`page`] with the paragraphs set in the font stack `families`, and
/// [`LATE`] registered as `LateFace` from the start when `late`.
fn page_in(n: usize, families: &str, late: bool) -> RinchDocument {
    let mut doc = RinchDocument::new();
    register(&mut doc, FACE, "ProbeFace");
    if late {
        register(&mut doc, LATE, "LateFace");
    }
    doc.load_css(&format!(
        "body {{ margin: 0; }} #sc {{ height: 200px; width: 400px; overflow: auto; }} \
         p {{ margin: 0 0 8px; font: 14px/18px {families}; }}"
    ));
    let html: String = (0..n)
        .map(|i| format!("<p id=\"p{i}\">{}</p>", words(i)))
        .collect();
    let body = doc.body();
    doc.set_inner_html(body, &format!("<div id=\"sc\">{html}</div>"));
    doc.resolve_layout(420.0, 300.0);
    doc
}

fn id(doc: &RinchDocument, selector: &str) -> RawNodeId {
    doc.query_selector(selector).expect(selector).0
}

/// Whether paragraph `root`'s glyphs are here.
fn resident(doc: &RinchDocument, root: RawNodeId) -> bool {
    doc.tree
        .get(root)
        .unwrap()
        .text_layout
        .as_ref()
        .unwrap()
        .layout
        .is_resident()
}

/// Every glyph of `root`'s lines: `(line, glyph id, x, y, advance)`, after
/// shaping it again if it was evicted.
fn glyphs(doc: &RinchDocument, root: RawNodeId) -> Vec<(usize, u32, f32, f32, f32)> {
    assert!(ensure_shaped(&doc.tree, root));
    let inline = doc.tree.get(root).unwrap().text_layout.as_ref().unwrap();
    let mut out = Vec::new();
    for (n, line) in inline.layout.lines().enumerate() {
        for item in line.items() {
            if let parley::layout::PositionedLayoutItem::GlyphRun(run) = item {
                let mut x = run.offset();
                for g in run.glyphs() {
                    out.push((n, g.id, x + g.x, run.baseline() + g.y, g.advance));
                    x += g.advance;
                }
            }
        }
    }
    out
}

fn residents(doc: &RinchDocument) -> usize {
    doc.tree
        .nodes
        .iter()
        .filter(|(_, n)| {
            n.text_layout
                .as_ref()
                .is_some_and(|l| l.layout.is_resident())
        })
        .count()
}

/// The far paragraphs of a long scroller are evicted at layout, the near
/// ones are not, and how many stay shaped does not grow with the document.
#[test]
fn far_paragraphs_are_evicted_and_what_stays_is_bounded_by_the_view() {
    let short = page(200);
    let long = page(800);
    assert!(
        resident(&short, id(&short, "#p0")),
        "the first paragraph is in view"
    );
    assert!(
        !resident(&long, id(&long, "#p700")),
        "a paragraph far below is evicted"
    );
    assert!(rinch_dom::text_residency::evicted_count(&long.tree) > 700);
    assert_eq!(
        residents(&short),
        residents(&long),
        "what stays shaped is what is near the view, whatever the length"
    );
    assert!(residents(&long) < 60, "{} shaped", residents(&long));
    assert_eq!(long.tree.perf.get(Counter::TextRestoreMismatches), 0);
}

/// Scrolling an evicted paragraph into view shapes it again before paint,
/// glyph for glyph as a paragraph never evicted, and scrolling away evicts
/// what was at the top.
#[test]
fn scrolling_in_restores_the_same_glyphs_and_scrolling_away_evicts() {
    // `p0` of `fresh` has the text of `p600`; its lines are laid out at the
    // same width, so its glyphs are where `p600`'s are.
    let mut doc = page(800);
    let far = id(&doc, "#p600");
    assert!(!resident(&doc, far));
    let mut fresh = RinchDocument::new();
    {
        use parley::fontique::{Blob, FontInfoOverride};
        fresh.font_cx.collection.register_fonts(
            Blob::new(std::sync::Arc::new(FACE)),
            Some(FontInfoOverride {
                family_name: Some("ProbeFace"),
                ..Default::default()
            }),
        );
        fresh.load_css(
            "body { margin: 0; } #sc { height: 200px; width: 400px; overflow: auto; } \
             p { margin: 0 0 8px; font: 14px/18px ProbeFace; }",
        );
        let body = fresh.body();
        fresh.set_inner_html(
            body,
            &format!("<div id=\"sc\"><p id=\"x\">{}</p></div>", words(600)),
        );
        fresh.resolve_layout(420.0, 300.0);
    }
    let never_evicted = glyphs(&fresh, id(&fresh, "#x"));

    let sc = NodeId(id(&doc, "#sc"));
    let top = doc.tree.get(far).unwrap().layout.y as f64;
    doc.set_scroll_top(sc, top);
    doc.resolve_layout(420.0, 300.0);
    assert!(
        resident(&doc, far),
        "the paragraph scrolled into view is shaped again"
    );
    assert!(
        !resident(&doc, id(&doc, "#p0")),
        "the top, now far, is evicted"
    );
    assert_eq!(glyphs(&doc, far), never_evicted);
    assert!(doc.tree.perf.get(Counter::TextLayoutsRestored) > 0);
    assert_eq!(doc.tree.perf.get(Counter::TextRestoreMismatches), 0);
}

/// Carets, selection rectangles, line boxes and the byte under a point read
/// from an evicted paragraph (a shared borrow, as a query holds) are those of
/// the paragraph before it was evicted.
#[test]
fn queries_on_an_evicted_paragraph_answer_as_before() {
    let doc = page(800);
    let far = id(&doc, "#p650");
    assert!(!resident(&doc, far));
    let ask = |doc: &RinchDocument| {
        let caret = doc.query_caret_position_with_affinity(far, 40, CaretAffinity::Downstream);
        let line = doc.query_line_box(far, 40, CaretAffinity::Upstream);
        let rects = doc.query_selection_rects(far, 5, 120);
        let inline = doc.tree.get(far).unwrap().text_layout.as_ref().unwrap();
        let byte = rinch_dom::text_query::grapheme_offset_in_inline(inline, 150.0, 25.0);
        (caret, line, rects, byte)
    };
    let evicted = ask(&doc);
    // The same document with every paragraph shaped from the start: the
    // answers of a root that was never evicted.
    let shaped = page(800);
    let all: Vec<RawNodeId> = shaped
        .tree
        .nodes
        .iter()
        .filter(|(_, n)| n.text_layout.is_some())
        .map(|(i, _)| i)
        .collect();
    for root in all {
        ensure_shaped(&shaped.tree, root);
    }
    assert_eq!(evicted, ask(&shaped));
    assert!(evicted.0.is_some() && !evicted.2.is_empty());
    assert_eq!(doc.tree.perf.get(Counter::TextRestoreMismatches), 0);
}

/// A new width while a paragraph is evicted lays it out afresh at that
/// width: its lines are those of a document laid out at the new width.
#[test]
fn a_width_change_while_evicted_breaks_the_lines_at_the_new_width() {
    let mut doc = page(800);
    let far = id(&doc, "#p500");
    assert!(!resident(&doc, far));
    let narrow = "#sc { width: 250px; }";
    doc.load_css(narrow);
    doc.resolve_layout(420.0, 300.0);
    let mut fresh = page(800);
    fresh.load_css(narrow);
    fresh.resolve_layout(420.0, 300.0);
    let (a, b) = (id(&doc, "#p500"), id(&fresh, "#p500"));
    assert_eq!(
        doc.tree.get(a).unwrap().layout.height,
        fresh.tree.get(b).unwrap().layout.height
    );
    assert_eq!(glyphs(&doc, a), glyphs(&fresh, b));
    assert_eq!(doc.tree.perf.get(Counter::TextRestoreMismatches), 0);
}

/// A paragraph holding an inline element, an atomic inline or a read-only
/// selection is not evicted: the whole-document walks read their glyphs.
#[test]
fn roots_whose_glyphs_the_walks_read_are_not_evicted() {
    let mut doc = page(800);
    let body = doc.body();
    let sc = NodeId(id(&doc, "#sc"));
    let _ = body;
    let tail = (0..3)
        .map(|i| match i {
            0 => format!("<p id=\"span\">{} <b>bold</b></p>", words(1)),
            1 => format!(
                "<p id=\"box\">{} <img style=\"width:4px;height:4px\"></p>",
                words(2)
            ),
            _ => format!("<p id=\"plain\">{}</p>", words(3)),
        })
        .collect::<String>();
    let html: String = (0..800)
        .map(|i| format!("<p id=\"p{i}\">{}</p>", words(i)))
        .collect();
    doc.set_inner_html(sc, &format!("{html}{tail}"));
    doc.resolve_layout(420.0, 300.0);
    assert!(resident(&doc, id(&doc, "#span")));
    assert!(resident(&doc, id(&doc, "#box")));
    assert!(!resident(&doc, id(&doc, "#plain")));
    // A read-only selection set on an evicted paragraph shapes it again, and
    // it stays shaped while it carries the selection.
    let far = NodeId(id(&doc, "#p700"));
    assert!(!resident(&doc, far.0));
    doc.set_attribute(far, "data-text-sel", "true");
    doc.set_attribute(far, "data-text-sel-start", "0");
    doc.set_attribute(far, "data-text-sel-end", "10");
    assert!(resident(&doc, far.0));
    doc.resolve_layout(420.0, 300.0);
    assert!(resident(&doc, far.0));
}

/// The face registered late, as `LateFace`, in [`LATE_STACK`]: a different
/// font from [`FACE`], so text set in it shapes to other glyphs.
const LATE: &[u8] = include_bytes!("../assets/fonts/SpaceGrotesk-VariableFont_wght.ttf");
/// The paragraphs' font stack: `LateFace` until it is registered falls back
/// to `ProbeFace`.
const LATE_STACK: &str = "LateFace, ProbeFace";

/// The glyphs of paragraph `p0` in a page whose fonts were all registered
/// before its first layout: with [`LATE`] (`late`) or without.
fn never_evicted_p0(late: bool) -> Vec<(usize, u32, f32, f32, f32)> {
    let doc = page_in(60, LATE_STACK, late);
    glyphs(&doc, id(&doc, "#p0"))
}

/// A root evicted before a font registration is not restored with the fonts
/// it was frozen with: the registration drops every IFC root's lines,
/// evicted or not, and the next layout shapes it afresh with the new fonts.
/// Nothing is restored and nothing is counted as a mismatch. The new font
/// does change the paragraph's glyphs, so the comparison tells the two sets
/// of fonts apart.
#[test]
fn a_root_evicted_before_a_font_registration_is_shaped_afresh_with_the_new_fonts() {
    let mut doc = page_in(60, LATE_STACK, false);
    let first = id(&doc, "#p0");
    let sc = NodeId(id(&doc, "#sc"));
    doc.set_scroll_top(sc, 1.0e6);
    doc.resolve_layout(420.0, 300.0);
    assert!(doc.tree.get(sc.0).unwrap().scroll_offset.1 > 1000.0);
    assert!(!resident(&doc, first));
    register(&mut doc, LATE, "LateFace");
    doc.note_fonts_registered();
    assert!(
        doc.tree.get(first).unwrap().text_layout.is_none(),
        "nothing of the lines frozen with the old fonts is left to restore"
    );
    let restored = doc.tree.perf.get(Counter::TextLayoutsRestored);
    doc.set_scroll_top(sc, 0.0);
    doc.resolve_layout(420.0, 300.0);
    assert!(resident(&doc, first));
    assert_eq!(
        doc.tree.perf.get(Counter::TextLayoutsRestored),
        restored,
        "shaped afresh, not restored"
    );
    let new_glyphs = never_evicted_p0(true);
    assert_ne!(
        new_glyphs,
        never_evicted_p0(false),
        "LateFace shapes differently"
    );
    assert_eq!(glyphs(&doc, first), new_glyphs);
    assert_eq!(doc.tree.perf.get(Counter::TextRestoreMismatches), 0);
}

/// A root evicted after a font registration is frozen with the new fonts
/// and restored with them: its glyphs are those of a root never evicted, set
/// in the new font, and nothing is counted as a mismatch.
#[test]
fn a_root_evicted_after_a_font_registration_is_shaped_again_with_the_new_fonts() {
    let mut doc = page_in(60, LATE_STACK, false);
    let first = id(&doc, "#p0");
    let sc = NodeId(id(&doc, "#sc"));
    register(&mut doc, LATE, "LateFace");
    doc.note_fonts_registered();
    doc.resolve_layout(420.0, 300.0);
    assert!(resident(&doc, first));
    doc.set_scroll_top(sc, 1.0e6);
    doc.resolve_layout(420.0, 300.0);
    assert!(doc.tree.get(sc.0).unwrap().scroll_offset.1 > 1000.0);
    assert!(!resident(&doc, first));
    let restored = doc.tree.perf.get(Counter::TextLayoutsRestored);
    let new_glyphs = never_evicted_p0(true);
    assert_ne!(
        new_glyphs,
        never_evicted_p0(false),
        "LateFace shapes differently"
    );
    assert_eq!(glyphs(&doc, first), new_glyphs);
    assert_eq!(
        doc.tree.perf.get(Counter::TextLayoutsRestored),
        restored + 1
    );
    assert_eq!(doc.tree.perf.get(Counter::TextRestoreMismatches), 0);
}
