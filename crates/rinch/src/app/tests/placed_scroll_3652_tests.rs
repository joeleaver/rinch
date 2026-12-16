//! #3652: a placed scroll (`scroll_to_fraction`) through a scroller inside
//! the placed one, and with the page as the placed scroller, on desktop: the
//! twin of `rinch-web/tests/it/document/placed_scroll_3652.rs`, so both
//! backends are pinned to one answer.
//!
//! The placement is measured after the scrollers inside the placed one have
//! brought the target into view, and from the target clipped to their
//! scrollports. Such an inner scroller scrolls only sideways
//! (`overflow-x: auto; overflow-y: hidden`): one that scrolls vertically is
//! the placed scroller itself. Its vertical axis is left alone, as desktop's
//! walk skips an `overflow: hidden` axis (#2013), so every fixture keeps the
//! target where the browser's `nearest` would not move that axis either.
use super::*;

const VP: (f32, f32) = (800.0, 656.0);

/// Mount `html` (with `body { margin: 0 }` and no scrollbars), place `#t` at
/// `fraction` with `margin`, run the frame that applies it, and answer the
/// `(scrollLeft, scrollTop)` of each id in `ids` (`body` for the page).
fn placed(html: &str, fraction: f32, margin: f32, ids: &[&str]) -> Vec<(f64, f64)> {
    let html = html.to_string();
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
        .load_css("body { margin: 0 } * { scrollbar-width: none }");
    app.resolve_and_repaint(VP.0, VP.1);
    let (t, nodes) = {
        use rinch_core::dom::DomTree;
        let d = app.doc.as_ref().unwrap().borrow();
        let id = |sel: &str| match sel {
            "body" => d.tree.body_id,
            _ => d.query_selector(&format!("#{sel}")).unwrap().0,
        };
        (id("t"), ids.iter().map(|s| id(s)).collect::<Vec<_>>())
    };
    {
        use rinch_core::dom::DomScroll;
        let mut d = app.doc.as_ref().unwrap().borrow_mut();
        d.request_scroll_to_fraction(rinch_core::dom::NodeId(t), fraction, margin);
        d.tree.invalidation.dirty_nodes.insert(t);
    }
    app.resolve_and_repaint(VP.0, VP.1);
    let d = app.doc.as_ref().unwrap().borrow();
    nodes
        .iter()
        .map(|&n| d.tree.nodes[n].scroll_offset)
        .collect()
}

/// A sideways scroller inside the placed one clips the target before it is
/// placed: the 300px-tall target in a 100px-tall `#x`, 500px down a 200x200
/// scroller, placed at the bottom (fraction 1) is measured 100px tall, so its
/// top goes 100px down (scrollTop 400; unclipped it would be 0px down, 500).
/// `#x` brings the target, 300px along it, into its 150px width: 200.
#[test]
fn an_inner_sideways_scroller_clips_the_placed_target() {
    let got = placed(
        "<div id=s style=\"width:200px;height:200px;overflow:auto\">\
         <div style=\"height:500px\"></div>\
         <div id=x style=\"width:150px;height:100px;overflow-x:auto;overflow-y:hidden\">\
         <div id=t style=\"width:50px;height:300px;margin-left:300px\"></div>\
         <div style=\"width:1000px;height:0\"></div></div>\
         <div style=\"height:1000px\"></div></div>",
        1.0,
        0.0,
        &["s", "x"],
    );
    assert_eq!(got[0].1, 400.0, "placed 100px down");
    assert_eq!(got[1].0, 200.0, "the inner scroller brought the target in");
}

/// The placement is measured after the inner scroller has moved the target:
/// `#x` is turned a quarter (`translateX(100px) rotate(90deg)` about its top
/// left), so its sideways scroll moves the target down the screen. The target
/// is 600..650px along `#x` (300px long), which brings it in at 350, putting
/// it 250px down `#x`, whose top is 500px down `#s`: placed at the top,
/// scrollTop 750. Measured before that move, the target was 1,100px down.
#[test]
fn the_placement_is_measured_after_the_inner_scroller_moves() {
    let got = placed(
        "<div id=s style=\"width:200px;height:200px;overflow:auto\">\
         <div style=\"height:500px\"></div>\
         <div style=\"height:300px\">\
         <div id=x style=\"width:300px;height:100px;overflow-x:auto;overflow-y:hidden;\
         transform-origin:0 0;transform:translateX(100px) rotate(90deg)\">\
         <div id=t style=\"width:50px;height:20px;margin-left:600px\"></div>\
         <div style=\"width:1000px;height:0\"></div></div></div>\
         <div style=\"height:1000px\"></div></div>",
        0.0,
        0.0,
        &["s", "x"],
    );
    assert_eq!(got[1].0, 350.0, "the inner scroller brought the target in");
    assert_eq!(got[0].1, 750.0, "placed where the inner scroller left it");
}

/// The page as the placed scroller: the 300px-tall target in a 100px-tall
/// sideways `#x` 3,000px down the page, placed at the window's bottom
/// (fraction 1), is measured 100px tall, so the page stops with `#x`'s top
/// 100px above the window's bottom: 3,000 - (656 - 100) = 2,444 (unclipped,
/// 2,644). `#x` brings the target, 500px along it, into its 200px: 350.
#[test]
fn the_page_measures_the_target_clipped_and_brought_in() {
    let got = placed(
        "<div style=\"height:3000px\"></div>\
         <div id=x style=\"width:200px;height:100px;overflow-x:auto;overflow-y:hidden\">\
         <div id=t style=\"width:50px;height:300px;margin-left:500px\"></div>\
         <div style=\"width:1000px;height:0\"></div></div>\
         <div style=\"height:3000px\"></div>",
        1.0,
        0.0,
        &["body", "x"],
    );
    assert_eq!(got[1].0, 350.0, "the inner scroller brought the target in");
    assert_eq!(got[0].1, 2444.0, "the page placed the clipped target");
}
