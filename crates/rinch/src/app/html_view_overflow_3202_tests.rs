//! #3202: wrapped text in an `HtmlView` ran up to a pixel past its box, so the
//! view (`overflow-x: auto`) showed a horizontal scrollbar under text that
//! fits.
//!
//! A paragraph's lines are broken twice: by its measure, which sizes the box,
//! and again for paint. Paint broke every `width: auto` box's lines at its
//! content width plus a pixel of slack, which only a shrink-to-fit box (whose
//! width was floored from its text's) needs. A `<p>` that stretches to its
//! container was measured at the container's width, then painted with a word
//! more on some line: the box kept the measure's height, and a line of the
//! paint layout was up to a pixel wider than it. Chrome 158 breaks the same
//! paragraph so that no line passes the box at any of these widths.
//!
//! The widths are every whole pixel from 300 to 699, so no single lucky width
//! decides it; at 21 of them the slack fitted a word the measure had wrapped.

// `rsx!` writes absolute `rinch::` paths, and this *is* the rinch crate.
use super::*;
use rinch_core::Component;
use rinch_core::dom::{DomScroll, NodeId};

const TEXT: &str = "Ah bummer, it felt like I did more. I got to the shard on the care \
on the wall shared with the starting area, through the right hand side of the pipe maze. \
And I got the shard on the left side of the pipe maze by doing the ring puzzle thing.";

/// The first node whose `class` names `class`, or whose tag is `tag`.
fn find(app: &RinchApp, pred: impl Fn(&rinch_dom::node::Node) -> bool) -> u64 {
    let d = app.doc.as_ref().unwrap().borrow();
    let mut stack = vec![d.tree.root_id];
    while let Some(id) = stack.pop() {
        let Some(n) = d.tree.get(id) else { continue };
        if pred(n) {
            return id;
        }
        stack.extend(n.children.iter().rev().copied());
    }
    panic!("no such node")
}

#[test]
fn wrapped_text_in_a_view_never_overflows_it() {
    let mut overflowing = Vec::new();
    for width in 300..700u32 {
        let doc = format!("<p>{TEXT}</p>");
        let mut app = RinchApp::new(move |__scope: &mut RenderScope| {
            rinch_html::HtmlView {
                document: doc.clone(),
                ..Default::default()
            }
            .render(__scope, &[])
        });
        let (w, h) = (width as f32, 400.0);
        app.mount_component(w, h);
        for _ in 0..3 {
            app.resolve_and_repaint(w, h);
        }
        let view = find(&app, |n| {
            n.attributes()
                .get("class")
                .is_some_and(|c| c.split_whitespace().any(|c| c == "rinch-html-view"))
        });
        let p = find(&app, |n| n.tag() == Some("p"));
        let d = app.doc.as_ref().unwrap().borrow();
        let (scroll, client) = (d.scroll_width(NodeId(view)), d.client_width(NodeId(view)));
        let node = d.tree.get(p).unwrap();
        let lines = node.text_layout.as_ref().expect("the <p> is laid out");
        // The lines paint draws are the lines its measure sized the box for:
        // none is wider than the box, and together they are as tall as it.
        let widest = lines.layout.width();
        let tall = lines.layout.height();
        if scroll > client || widest > node.layout.width || (tall - node.layout.height).abs() > 1.0
        {
            overflowing.push(format!(
                "{width}: view scroll {scroll} > client {client}? widest line {widest} in a \
                 {}px box; lines {tall}px tall in a {}px box",
                node.layout.width, node.layout.height
            ));
        }
    }
    assert!(
        overflowing.is_empty(),
        "{} of 400 widths overflow:\n{}",
        overflowing.len(),
        overflowing.join("\n")
    );
}
