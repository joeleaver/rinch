//! Text out of view (`rinch_dom::text_residency`) for IFC roots holding
//! inline elements: links, `<b>`, `<em>`, plain spans. Their shaped lines are
//! evicted like a plain paragraph's once paint stops drawing them, and shaped
//! again glyph for glyph; the whole-document walks that look at their
//! elements (hit testing's reach for padding, the ink of an outline) answer
//! from what an evicted root keeps. The elements whose fragments those walks
//! find in the glyphs keep their root resident.

#![cfg(feature = "software-renderer")]

#[path = "support/text_residency.rs"]
mod support;

use rinch_core::dom::{CaretAffinity, DomContent, DomLayout, NodeId};
use rinch_dom::RinchDocument;
use rinch_dom::node::RawNodeId;
use rinch_dom::perf::Counter;
use rinch_dom::text_residency::ensure_shaped;
use support::*;

/// Paragraph `i` with inline elements through it: a `<b>`, a link, an
/// `<em>` and a span with vertical padding (which takes no room on the line,
/// so it is no edge box), each with an id `b{i}`, `a{i}`, `em{i}`, `s{i}`.
fn marked_up(i: usize) -> String {
    let w = words(i);
    let (head, tail) = w.split_at(w.len() / 2);
    format!(
        "<p id=\"p{i}\">{head} <b id=\"b{i}\">bold words</b> and \
         <a id=\"a{i}\" href=\"#x\">a link that wraps along</a> {tail} \
         <em id=\"em{i}\">emphasis</em> <span id=\"s{i}\" class=\"pad\">padded</span> end</p>"
    )
}

const CSS: &str = ".pad { padding-top: 3px; padding-bottom: 2px; }";

/// `n` [`marked_up`] paragraphs in `#sc`, painted until what paint does not
/// draw is evicted.
fn page(n: usize) -> RinchDocument {
    let html: String = (0..n).map(marked_up).collect();
    let mut doc = mount(CSS, &format!("<div id=\"sc\">{html}</div>"));
    settle(&mut doc);
    doc
}

/// [`page`] with every IFC root shaped again: the answers of roots that were
/// never evicted.
fn shaped_page(n: usize) -> RinchDocument {
    let doc = page(n);
    let roots: Vec<RawNodeId> = doc
        .tree
        .nodes
        .iter()
        .filter(|(_, n)| n.text_layout.is_some())
        .map(|(i, _)| i)
        .collect();
    for root in roots {
        ensure_shaped(&doc.tree, root);
    }
    doc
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

/// Paragraphs holding inline elements are evicted once paint stops drawing
/// them, the ones it draws are not, and the number kept does not grow with
/// the document.
#[test]
fn paragraphs_holding_inline_elements_are_evicted_out_of_view() {
    let doc = page(400);
    assert!(
        resident(&doc, id(&doc, "#p0")),
        "the first paragraph is drawn"
    );
    for far in ["#p200", "#p399"] {
        assert!(!resident(&doc, id(&doc, far)), "{far} is out of view");
    }
    let kept = residents(&doc);
    assert!(kept < 20, "{kept} roots kept shaped");
    let longer = page(800);
    assert_eq!(residents(&longer), kept, "bounded by the view");
    assert_eq!(doc.tree.perf.get(Counter::TextRestoreMismatches), 0);
}

/// What is read from an evicted paragraph holding inline elements — its
/// glyphs, carets, selection rects, line boxes, the byte under a point and
/// each element's bounding rect — is what a paragraph never evicted answers.
#[test]
fn an_evicted_paragraph_with_inline_elements_answers_as_before() {
    let mut doc = page(400);
    let mut shaped = shaped_page(400);
    let far = id(&doc, "#p300");
    assert!(!resident(&doc, far));
    let ask = |doc: &mut RinchDocument| {
        let root = id(doc, "#p300");
        let caret = doc.query_caret_position_with_affinity(root, 60, CaretAffinity::Downstream);
        let line = doc.query_line_box(root, 60, CaretAffinity::Upstream);
        let rects = doc.query_selection_rects(root, 5, 200);
        let byte = {
            ensure_shaped(&doc.tree, root);
            let inline = doc.tree.get(root).unwrap().text_layout.as_ref().unwrap();
            rinch_dom::text_query::grapheme_offset_in_inline(inline, 150.0, 25.0)
        };
        let bounds: Vec<_> = ["#b300", "#a300", "#em300", "#s300"]
            .iter()
            .map(|sel| {
                let el = NodeId(id(doc, sel));
                doc.bounding_rect(el).map(|b| (b.x, b.y, b.width, b.height))
            })
            .collect();
        (caret, line, rects, byte, bounds, glyphs(doc, root))
    };
    // The element's bounds first: measuring an element's fragments reads the
    // glyphs, so it must shape an evicted root itself.
    let bounds_first = {
        let el = NodeId(id(&doc, "#a300"));
        doc.bounding_rect(el).map(|b| (b.x, b.y, b.width, b.height))
    };
    assert!(resident(&doc, far), "measuring the link shaped its root");
    let evicted = ask(&mut doc);
    let never = ask(&mut shaped);
    assert_eq!(evicted, never);
    assert_eq!(bounds_first, never.4[1]);
    assert!(evicted.0.is_some() && !evicted.2.is_empty());
    assert!(evicted.4.iter().all(Option::is_some));
    assert_eq!(doc.tree.perf.get(Counter::TextRestoreMismatches), 0);
}

/// Scrolling a paragraph with inline elements back into view shapes it again
/// with the glyphs it had, and scrolling away evicts it again.
#[test]
fn scrolling_back_restores_the_same_glyphs_and_away_evicts_again() {
    let mut doc = page(200);
    let shaped = shaped_page(200);
    let p = id(&doc, "#p120");
    assert!(!resident(&doc, p));
    let top = doc.tree.get(p).unwrap().layout.y as f64;
    scroll_to(&mut doc, top);
    frame_with(&mut doc, |_, _| {});
    assert!(resident(&doc, p), "paint drew it, so it is shaped");
    assert!(doc.tree.perf.get(Counter::TextLayoutsRestored) > 0);
    assert_eq!(glyphs(&doc, p), glyphs(&shaped, id(&shaped, "#p120")));
    scroll_to(&mut doc, 0.0);
    settle(&mut doc);
    assert!(!resident(&doc, p), "out of view again");
    assert_eq!(doc.tree.perf.get(Counter::TextRestoreMismatches), 0);
}

/// Hit testing grows an IFC root's extent by its inline elements' padding
/// and border (`paint::inline_box_reach`, #2647), on every root its walk
/// meets: an evicted root answers it from its kept line metrics, as it did
/// shaped.
#[test]
fn the_hit_reach_of_an_evicted_root_is_the_shaped_one() {
    let doc = page(400);
    let shaped = shaped_page(400);
    let reach = |doc: &RinchDocument| {
        let root = doc.tree.get(id(doc, "#p250")).unwrap();
        rinch_dom::paint::inline_box_reach(|i| doc.tree.get(i), root.text_layout.as_ref().unwrap())
    };
    assert!(!resident(&doc, id(&doc, "#p250")));
    let evicted = reach(&doc);
    assert!(evicted.is_some(), "the padded span reaches past its lines");
    assert!(
        !resident(&doc, id(&doc, "#p250")),
        "answered without the glyphs"
    );
    assert_eq!(evicted, reach(&shaped));
}

/// An outline round an element of an evicted paragraph — there before it was
/// evicted, or given to it after — is measured by the clip proof and damage
/// from the lines the paragraph keeps, without its glyphs (a read of them
/// panics in a debug build), and drawn once the paragraph is scrolled back.
#[test]
fn an_outline_in_an_evicted_paragraph_is_measured_without_its_glyphs() {
    let mut doc = page(200);
    let shaped = shaped_page(200);
    let p = id(&doc, "#p150");
    assert!(!resident(&doc, p));
    // Turns on paint's and the walks' look for inline outlines, then puts
    // one on an element of an evicted root: its style changes, damage and
    // the clip proof measure it.
    let link = NodeId(id(&doc, "#a150"));
    doc.set_attribute(link, "style", "outline: 2px solid red; outline-offset: 1px");
    settle(&mut doc);
    assert!(doc.tree.paint_features.inline_outlines);
    assert!(!resident(&doc, p), "measured without shaping it");
    let top = doc.tree.get(p).unwrap().layout.y as f64;
    scroll_to(&mut doc, top);
    frame_with(&mut doc, |_, _| {});
    assert!(resident(&doc, p));
    assert_eq!(glyphs(&doc, p), glyphs(&shaped, id(&shaped, "#p150")));
    // And the other way: evicted with the outline on, then measured.
    scroll_to(&mut doc, 0.0);
    settle(&mut doc);
    assert!(
        !resident(&doc, p),
        "an outlined element does not keep its root"
    );
    let em = NodeId(id(&doc, "#em150"));
    doc.set_attribute(em, "style", "outline: 1px dotted blue");
    settle(&mut doc);
    assert!(!resident(&doc, p));
    assert_eq!(doc.tree.perf.get(Counter::TextRestoreMismatches), 0);
}

/// The inline elements whose fragments a whole-document walk finds in the
/// glyphs keep their root resident: a background, horizontal padding,
/// border or margin (edge boxes), a top or bottom border, text moved off its
/// line, a relative or layered element, a wavy underline, an atomic inline.
/// Elements with none of that do not.
#[test]
fn inline_elements_the_walks_find_in_the_glyphs_keep_their_root() {
    let kept = [
        ("bg", "<span style=\"background: yellow\">x</span>"),
        ("pl", "<span style=\"padding-left: 2px\">x</span>"),
        ("bl", "<span style=\"border-left: 1px solid\">x</span>"),
        ("ml", "<span style=\"margin-right: 3px\">x</span>"),
        ("sup", "<sup>x</sup>"),
        (
            "rel",
            "<span style=\"position: relative; top: 2px\">x</span>",
        ),
        ("rest", "<span style=\"position: relative\">x</span>"),
        ("layer", "<span style=\"opacity: 0.5\">x</span>"),
        (
            "wavy",
            "<span style=\"text-decoration: underline wavy\">x</span>",
        ),
        ("img", "<img style=\"width: 4px; height: 4px\">"),
        // An inline border is drawn with the background's fragments.
        ("bb", "<span style=\"border-bottom: 1px solid\">x</span>"),
    ];
    let evicted = [
        ("b", "<b>x</b>"),
        ("link", "<a href=\"#y\">x</a>"),
        ("u", "<u>x</u>"),
        ("color", "<span style=\"color: red\">x</span>"),
        (
            "vpad",
            "<span style=\"padding-top: 4px; padding-bottom: 1px\">x</span>",
        ),
        ("outline", "<span style=\"outline: 1px solid\">x</span>"),
        ("nested", "<b><i><a href=\"#z\">x</a></i></b>"),
        ("br", "one<br>two"),
    ];
    let tail: String = kept
        .iter()
        .chain(&evicted)
        .map(|(name, html)| format!("<p id=\"{name}\">{} {html} end</p>", words(7)))
        .collect();
    let lead: String = (0..300).map(|i| format!("<p>{}</p>", words(i))).collect();
    let mut doc = mount(CSS, &format!("<div id=\"sc\">{lead}{tail}</div>"));
    settle(&mut doc);
    for (name, _) in kept {
        assert!(
            resident(&doc, id(&doc, &format!("#{name}"))),
            "{name} is kept"
        );
    }
    for (name, _) in evicted {
        assert!(
            !resident(&doc, id(&doc, &format!("#{name}"))),
            "{name} is evicted"
        );
    }
}
