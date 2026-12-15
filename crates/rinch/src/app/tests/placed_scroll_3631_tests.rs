//! #3631: a placed scroll (`scroll_to_fraction`) on desktop, the twin of
//! `rinch-web/tests/it/document/placed_scroll_3631.rs`, so both backends are
//! pinned to one answer. The placed scroller's vertical axis reads neither
//! `scroll-padding` nor `scroll-margin` and keeps the placement; the scrollers
//! further out bring in the target grown by its `scroll-margin`, clipped to the
//! placed scroller's scrollport. (`scroll_padding_tests.rs`'s
//! `a_placed_scroll_reads_neither` has the single-property cases.)
//!
//! The fixture: a 200x200 `overflow: auto` scroller with no padding or border,
//! holding a 500px block, the 50px-wide target and a 1,000px block, with
//! `page` px of page above and below it, in an 800x656 viewport.
use super::*;

const VP: (f32, f32) = (800.0, 656.0);

/// Mount the fixture, place `#t` at `fraction` with `margin`, run the frame
/// that applies it, and answer the scroller's and the page's `scrollTop`.
fn placed(scroller: &str, target: &str, page: u32, fraction: f32, margin: f32) -> (f64, f64) {
    let html = format!(
        "<div style=\"height:{page}px\"></div>\
         <div id=s style=\"width:200px;height:200px;overflow:auto;{scroller}\">\
         <div style=\"height:500px\"></div>\
         <div id=t style=\"height:20px;width:50px;{target}\"></div>\
         <div style=\"height:1000px\"></div></div>\
         <div style=\"height:{page}px\"></div>"
    );
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        root.set_inner_html(&html);
        root
    });
    app.mount_component(VP.0, VP.1);
    app.doc
        .as_ref()
        .unwrap()
        .borrow_mut()
        .load_css("body { margin: 0 }");
    app.resolve_and_repaint(VP.0, VP.1);
    let (s, t, body) = {
        use rinch_core::dom::DomTree;
        let d = app.doc.as_ref().unwrap().borrow();
        let id = |sel: &str| d.query_selector(sel).unwrap().0;
        (id("#s"), id("#t"), d.tree.body_id)
    };
    {
        use rinch_core::dom::DomScroll;
        let mut d = app.doc.as_ref().unwrap().borrow_mut();
        d.request_scroll_to_fraction(rinch_core::dom::NodeId(t), fraction, margin);
        d.tree.invalidation.dirty_nodes.insert(t);
    }
    app.resolve_and_repaint(VP.0, VP.1);
    let d = app.doc.as_ref().unwrap().borrow();
    (
        d.tree.nodes[s].scroll_offset.1,
        d.tree.nodes[body].scroll_offset.1,
    )
}

/// Both properties at once: still 500 (the browser's `nearest` alone answers
/// 450 here; the web used to).
#[test]
fn a_placed_scroll_reads_neither_together() {
    let (s, _) = placed(
        "scroll-padding-top:30px",
        "scroll-margin-top:20px",
        0,
        0.0,
        0.0,
    );
    assert_eq!(s, 500.0);
}

/// A target taller than the scrollport placed 10px below its top keeps its
/// top 10px down (490), where `nearest` would align it to the top (500).
#[test]
fn a_tall_target_stays_margin_below_the_top() {
    let (s, _) = placed("", "height:300px", 0, 0.0, 10.0);
    assert_eq!(s, 490.0);
}

/// A placed scroller below the fold: the page brings in the target's 40px
/// `scroll-margin-bottom`, and its `scroll-margin-top` is clipped away by the
/// scroller's scrollport, so the scroller's top stops 60px above the window's
/// bottom: 3,000 + 60 - 656 = 2,404.
#[test]
fn the_page_brings_in_the_placed_targets_clipped_margin() {
    let (s, page) = placed(
        "",
        "scroll-margin-top:20px;scroll-margin-bottom:40px",
        3000,
        0.0,
        0.0,
    );
    assert_eq!(s, 500.0);
    assert_eq!(page, 2404.0);
}

/// The outer scrollers read each side of the target's `scroll-margin`: a
/// placed scroller 1,000px along a 300px-wide sideways scroller (2,000px of
/// content), the target 100px into it with 30px of margin left and 20px
/// right, so the area is 1,070..1,170: from the left the outer scroller goes
/// to 1,170 - 300 = 870, from the right (1,700) to 1,070. The web's twin
/// answers the same.
#[test]
fn the_outer_scrollers_read_each_side_of_the_margin() {
    for (from, want) in [(0.0, 870.0), (1700.0, 1070.0)] {
        let html = "<div id=o style=\"width:300px;height:400px;overflow:auto\">\
             <div id=s style=\"width:200px;height:200px;overflow:auto;margin-left:1000px\">\
             <div style=\"height:500px\"></div>\
             <div id=t style=\"height:20px;width:50px;margin-left:100px;\
             scroll-margin:20px 20px 0 30px\"></div>\
             <div style=\"height:1000px\"></div></div>\
             <div style=\"height:0;width:2000px\"></div></div>";
        let mut app = RinchApp::new(move |scope: &mut RenderScope| {
            let root = scope.create_element("div");
            root.set_inner_html(html);
            root
        });
        app.mount_component(VP.0, VP.1);
        app.doc
            .as_ref()
            .unwrap()
            .borrow_mut()
            .load_css("body { margin: 0 }");
        app.resolve_and_repaint(VP.0, VP.1);
        let (o, s, t) = {
            use rinch_core::dom::DomTree;
            let d = app.doc.as_ref().unwrap().borrow();
            let id = |sel: &str| d.query_selector(sel).unwrap().0;
            (id("#o"), id("#s"), id("#t"))
        };
        {
            use rinch_core::dom::DomScroll;
            let mut d = app.doc.as_ref().unwrap().borrow_mut();
            d.tree.nodes[o].scroll_offset = (from, 0.0);
            d.request_scroll_to_fraction(rinch_core::dom::NodeId(t), 0.0, 0.0);
            d.tree.invalidation.dirty_nodes.insert(t);
        }
        app.resolve_and_repaint(VP.0, VP.1);
        let d = app.doc.as_ref().unwrap().borrow();
        assert_eq!(d.tree.nodes[s].scroll_offset.1, 500.0, "placed at 500");
        assert_eq!(d.tree.nodes[o].scroll_offset.0, want, "from {from}");
    }
}
