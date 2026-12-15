//! `<html>`'s stored `computed_style` is its cascaded style (issue #3190).
//!
//! The Taffy sync skipped `<html>` (its Taffy style is set by hand), so its
//! `computed_style` stayed `ComputedStyle::default()`: `display: Flex`, a 16px
//! font, a `text-indent` of `Zero` where Stylo's initial `0` converts to
//! `Length(0.0)`, and none of the declarations on `html`. Every reader of a
//! parent's style that reached `<html>` read that default. #3187 patched one
//! reader (the #2870 pass, re-converting `<html>`'s style for each child);
//! another was a `<body>` keyframe stop's `em` font size, resolved against a
//! 16px parent whatever `html { font-size }` said.
//!
//! Every fixture declares values on `html` that differ from the default, so a
//! stored default cannot pass.

use rinch_core::dom::{DomContent, DomTree, NodeId};
use rinch_dom::RinchDocument;
use rinch_dom::computed_style::DisplayValue;

fn html(doc: &RinchDocument) -> &rinch_dom::node::Node {
    doc.tree.get(doc.tree.html_id).unwrap()
}

/// The stored style is what the cascade gave `<html>`: the UA sheet's
/// `display: block`, the author's `font-size` and `scroll-behavior`, and the
/// `text-indent` Stylo's initial value converts to, which is what any element
/// with no `text-indent` of its own stores.
#[test]
fn htmls_stored_style_is_its_cascaded_style() {
    let mut doc = RinchDocument::new();
    doc.load_css("html { font-size: 20px; scroll-behavior: smooth; }");
    let body = doc.body();
    let div = doc.create_element("div");
    doc.append_child(body, div);
    doc.resolve_layout(800.0, 600.0);

    let style = &html(&doc).computed_style;
    assert_eq!(style.display, DisplayValue::Block, "the UA sheet's display");
    assert_eq!(style.font_size, 20.0, "the author's font-size");
    assert!(style.scroll_behavior_smooth, "the author's scroll-behavior");
    let div_indent = doc.tree.get(div.0).unwrap().computed_style.text_indent;
    assert_eq!(
        style.text_indent, div_indent,
        "the initial text-indent, as an element that declares none stores it"
    );
    // The page scroller takes the root element's `scroll-behavior` (#2291).
    assert!(doc.tree.scroll_behavior_smooth(doc.tree.body_id));
}

/// A restyle of `<html>` stores its new style.
#[test]
fn htmls_stored_style_follows_its_restyle() {
    let mut doc = RinchDocument::new();
    doc.load_css("html { font-size: 20px; } html.big { font-size: 30px; }");
    doc.resolve_layout(800.0, 600.0);
    assert_eq!(html(&doc).computed_style.font_size, 20.0);

    doc.set_attribute(NodeId(doc.tree.html_id), "class", "big");
    doc.resolve_layout(800.0, 600.0);
    assert_eq!(html(&doc).computed_style.font_size, 30.0);
}

/// A `font-size` keyframe stop in `em` on `<body>` resolves against its
/// parent's font size, `<html>`'s: `html { font-size: 10px }`, `to {
/// font-size: 2em }` runs from 10px to 20px, so 15px halfway. Against the
/// stored default's 16px it ran to 32px, 21px halfway.
#[test]
fn a_body_em_font_size_stop_resolves_against_htmls_font_size() {
    let mut doc = RinchDocument::new();
    doc.set_animation_clock_ms(Some(1_000_000.0));
    doc.load_css(
        "html { font-size: 10px; }
         body { animation: k 1000ms linear; }
         @keyframes k { to { font-size: 2em; } }",
    );
    let body = doc.body();
    let t = doc.create_text("x");
    doc.append_child(body, t);
    doc.tree.animations.transitions_enabled = true;
    doc.resolve_layout(800.0, 600.0);
    assert!(
        doc.tree.animations.active_animations.contains_key(&body.0),
        "positive control: the animation must be running after the first layout"
    );

    let now = doc.animation_now_ms();
    for anim in doc
        .tree
        .animations
        .active_animations
        .get_mut(&body.0)
        .unwrap()
    {
        anim.start_time_ms = now - 500.0;
    }
    doc.tick_animations();
    doc.resolve_layout(800.0, 600.0);
    let fs = doc.tree.get(body.0).unwrap().computed_style.font_size;
    assert!(
        (fs - 15.0).abs() <= 0.01,
        "font-size halfway from 10px to 2em of 10px: want 15, got {fs}"
    );
}
