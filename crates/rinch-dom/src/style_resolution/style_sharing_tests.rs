//! Nodes with equal computed styles share one allocation, and a write to one
//! never reaches the others (`style_sharing`, `SharedComputedStyle`).

use rinch_core::dom::{DomContent, DomTree, NodeId};

use crate::RinchDocument;
use crate::computed_style::SharedComputedStyle;

/// A document with `css` and, in `<body>`, `count` `<p class="p">` siblings
/// holding text, laid out at 800x600.
fn paragraphs(css: &str, count: usize) -> (RinchDocument, Vec<NodeId>) {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let style_el = doc.create_element("style");
    let sheet = doc.create_text(css);
    doc.append_child(style_el, sheet);
    doc.append_child(body, style_el);
    let ps = (0..count)
        .map(|i| {
            let p = doc.create_element("p");
            doc.set_attribute(p, "class", "p");
            let text = doc.create_text(&format!("paragraph {i}"));
            doc.append_child(p, text);
            doc.append_child(body, p);
            p
        })
        .collect();
    doc.tree.animations.transitions_enabled = true;
    doc.resolve_layout(800.0, 600.0);
    (doc, ps)
}

fn style(doc: &RinchDocument, id: NodeId) -> &SharedComputedStyle {
    &doc.tree.get(id.0).unwrap().computed_style
}

fn shared(doc: &RinchDocument, a: NodeId, b: NodeId) -> bool {
    SharedComputedStyle::ptr_eq(style(doc, a), style(doc, b))
}

#[test]
fn siblings_with_one_style_share_one_allocation() {
    let (doc, ps) = paragraphs(".p { color: rgb(10, 20, 30); margin: 4px; }", 3);
    assert!(shared(&doc, ps[0], ps[1]));
    assert!(shared(&doc, ps[1], ps[2]));
    // Their text nodes hold the initial style, one allocation for all.
    let text = |p: NodeId| doc.tree.get(p.0).unwrap().children[0];
    assert!(SharedComputedStyle::ptr_eq(
        &doc.tree.nodes[text(ps[0])].computed_style,
        &doc.tree.nodes[text(ps[2])].computed_style,
    ));
    // Eleven nodes, five styles: the paragraphs' one, the initial style the
    // document node and every text node holds, and `<html>`'s, `<body>`'s
    // and the `<style>` element's own (#3190: `<html>` held the initial
    // style, unfilled from the cascade).
    let sharing = doc.computed_style_sharing();
    assert_eq!(
        (sharing.nodes, sharing.styles),
        (11, 5),
        "{sharing:?}: the paragraphs and texts should share"
    );
}

#[test]
fn siblings_with_different_styles_do_not_share() {
    let (mut doc, ps) = paragraphs(".p { color: rgb(10, 20, 30); } .q { color: red; }", 2);
    doc.set_attribute(ps[1], "class", "p q");
    doc.resolve_layout(800.0, 600.0);
    assert!(!shared(&doc, ps[0], ps[1]));
    assert_ne!(style(&doc, ps[0]).color, style(&doc, ps[1]).color);
}

#[test]
fn a_restyle_back_to_the_siblings_style_shares_it_again() {
    let (mut doc, ps) = paragraphs(".p { color: rgb(10, 20, 30); } .q { color: red; }", 3);
    doc.set_attribute(ps[1], "class", "p q");
    doc.resolve_layout(800.0, 600.0);
    assert!(!shared(&doc, ps[0], ps[1]));
    doc.set_attribute(ps[1], "class", "p");
    doc.resolve_layout(800.0, 600.0);
    assert!(shared(&doc, ps[0], ps[1]), "the persistent map finds it");
}

#[test]
fn a_paragraph_inserted_later_shares_its_siblings_style() {
    let (mut doc, ps) = paragraphs(".p { color: rgb(10, 20, 30); margin: 4px; }", 2);
    let body = doc.body();
    let p = doc.create_element("p");
    doc.set_attribute(p, "class", "p");
    let text = doc.create_text("late");
    doc.append_child(p, text);
    doc.append_child(body, p);
    doc.resolve_layout(800.0, 600.0);
    assert!(shared(&doc, ps[0], p));
}

#[test]
fn a_transition_on_one_sibling_leaves_the_other_alone() {
    let css = ".p { width: 100px; transition: width 100ms linear; } .p.wide { width: 300px; }";
    let (mut doc, ps) = paragraphs(css, 2);
    assert!(shared(&doc, ps[0], ps[1]));

    doc.set_animation_clock_ms(Some(1_000_000.0));
    doc.set_attribute(ps[1], "class", "p wide");
    doc.resolve_layout(800.0, 600.0);
    doc.set_animation_clock_ms(Some(1_000_050.0));
    doc.tick_transitions();
    doc.resolve_layout(800.0, 600.0);

    let px = |doc: &RinchDocument, id: NodeId| match style(doc, id).width {
        crate::computed_style::DimensionValue::Length(px) => px,
        other => panic!("width {other:?}"),
    };
    let mid = px(&doc, ps[1]);
    assert!(mid > 150.0 && mid < 250.0, "mid-transition width {mid}");
    assert_eq!(px(&doc, ps[0]), 100.0, "the transition reached its sibling");
    assert!(!shared(&doc, ps[0], ps[1]));

    doc.set_animation_clock_ms(Some(1_000_200.0));
    doc.tick_transitions();
    doc.resolve_layout(800.0, 600.0);
    assert_eq!(px(&doc, ps[1]), 300.0);
    assert_eq!(px(&doc, ps[0]), 100.0);
}

#[test]
fn an_animation_on_one_sibling_leaves_the_other_alone() {
    let css = "@keyframes fade { from { opacity: 0.2; } to { opacity: 0.6; } } \
               .p { opacity: 1; } .p.anim { animation: fade 100ms linear infinite; }";
    let (mut doc, ps) = paragraphs(css, 3);
    doc.set_animation_clock_ms(Some(1_000_000.0));
    doc.set_attribute(ps[1], "class", "p anim");
    doc.resolve_layout(800.0, 600.0);
    doc.set_animation_clock_ms(Some(1_000_050.0));
    doc.tick_animations();
    doc.resolve_layout(800.0, 600.0);
    let animated = style(&doc, ps[1]).opacity;
    assert!(animated > 0.2 && animated < 0.6, "opacity {animated}");
    assert_eq!(style(&doc, ps[0]).opacity, 1.0);
    assert_eq!(style(&doc, ps[2]).opacity, 1.0);
    assert!(shared(&doc, ps[0], ps[2]));
}

#[test]
fn an_inline_style_write_stays_on_its_node() {
    let (mut doc, ps) = paragraphs(".p { position: relative; left: 0px; }", 2);
    assert!(shared(&doc, ps[0], ps[1]));
    doc.set_style(ps[1], "left", "7px");
    doc.resolve_layout(800.0, 600.0);
    assert!(!shared(&doc, ps[0], ps[1]));
    assert_ne!(style(&doc, ps[0]).left, style(&doc, ps[1]).left);
}

#[test]
fn the_map_drops_styles_no_node_holds() {
    let (mut doc, ps) = paragraphs(".p { color: rgb(1, 2, 3); }", 1);
    let body = doc.body();
    // Many distinct styles (font sizes are fingerprinted), each held by a
    // node, then removed.
    let mut extra = Vec::new();
    for i in 0..(super::PRUNE_FLOOR + 50) {
        let d = doc.create_element("div");
        doc.set_style(d, "font-size", &format!("{}px", 10 + i));
        doc.append_child(body, d);
        extra.push(d);
    }
    doc.resolve_layout(800.0, 600.0);
    let full = doc.style_sharing.len();
    assert!(full > super::PRUNE_FLOOR);
    for d in extra {
        doc.discard_node(d);
    }
    // Growing past the threshold again prunes the styles of removed nodes.
    for i in 0..(full + 10) {
        let d = doc.create_element("div");
        doc.set_style(d, "font-size", &format!("{}.5px", 10 + i));
        doc.append_child(body, d);
    }
    doc.resolve_layout(800.0, 600.0);
    let live = doc.computed_style_sharing().styles;
    assert!(
        doc.style_sharing.len() <= live + super::PRUNE_FLOOR,
        "{} map entries for {live} live styles",
        doc.style_sharing.len()
    );
    // The prunes kept the style a live node still holds: a paragraph added
    // now is given that allocation, not a new one.
    let late = doc.create_element("p");
    doc.set_attribute(late, "class", "p");
    doc.append_child(body, late);
    doc.resolve_layout(800.0, 600.0);
    assert!(shared(&doc, ps[0], late));
}

#[test]
fn a_cleared_document_lets_its_styles_go() {
    let (mut doc, ps) = paragraphs(".p { color: rgb(1, 2, 3); }", 1);
    let body = doc.body();
    let container = doc.create_element("div");
    doc.append_child(body, container);
    // Fewer distinct styles than the growth trigger's floor, so only the
    // trigger on freed nodes can drop them.
    let count = super::PRUNE_FLOOR / 2;
    for i in 0..count {
        let d = doc.create_element("div");
        doc.set_style(d, "font-size", &format!("{}px", 10 + i));
        doc.append_child(container, d);
    }
    doc.resolve_layout(800.0, 600.0);
    assert!(
        doc.style_sharing.len() >= count,
        "{}",
        doc.style_sharing.len()
    );
    doc.discard_node(container);
    doc.resolve_layout(800.0, 600.0);
    let live = doc.computed_style_sharing().styles;
    assert!(
        doc.style_sharing.len() <= live,
        "{} map entries for {live} live styles",
        doc.style_sharing.len()
    );
    let late = doc.create_element("p");
    doc.set_attribute(late, "class", "p");
    doc.append_child(body, late);
    doc.resolve_layout(800.0, 600.0);
    assert!(shared(&doc, ps[0], late));
}
