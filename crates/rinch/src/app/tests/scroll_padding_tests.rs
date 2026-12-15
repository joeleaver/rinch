//! A scroll into view reads `scroll-padding` and `scroll-margin`
//! (css-scroll-snap-1 §5): `nearest` brings the target, grown by its
//! `scroll-margin`, into the scrollport less the scroller's `scroll-padding`
//! (the "optimal viewing region"). The page scroller's `scroll-padding` is
//! `<html>`'s, as the viewport's is, and `<body>`'s own is not.
//!
//! Stylo 0.22's servo build dropped both properties at parse, so rinch read
//! neither and every case below scrolled as if they were unset. rinch's Stylo
//! fork parses them behind `layout.unimplemented`.
//!
//! Every expected offset is **Chrome 159's** (`google-chrome --headless=new
//! --window-size=800,743`, an 800x656 viewport, `* { scrollbar-width: none
//! }`), read off `scrollLeft`/`scrollTop` after `t.scrollIntoView({block:
//! "nearest", inline: "nearest"})`. Each scroller is a 200x200 `overflow:
//! auto` box with no padding or border. A vertical fixture is
//! `<div style="height:{at}px"></div><div id=t style="height:20px;
//! width:50px;{target}"></div><div style="height:1000px"></div>` in it; a
//! horizontal one is `<div style="width:1500px;height:20px;
//! padding-left:{at}px;box-sizing:border-box"><div id=t style="width:50px;
//! height:20px;{target}"></div></div>`.
use super::*;

const VP: (f32, f32) = (800.0, 656.0);

/// A mounted app holding `html` in `<body>`, with `css` loaded.
fn mount(html: impl Into<String>, css: &str) -> RinchApp {
    let html: String = html.into();
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        root.set_inner_html(&html);
        root
    });
    app.mount_component(VP.0, VP.1);
    app.doc.as_ref().unwrap().borrow_mut().load_css(&format!(
        "body {{ margin: 0 }} .sc {{ width: 200px; height: 200px; overflow: auto }} {css}"
    ));
    app.resolve_and_repaint(VP.0, VP.1);
    app
}

fn id(app: &RinchApp, selector: &str) -> u64 {
    use rinch_core::dom::DomTree;
    let doc = app.doc.as_ref().unwrap().borrow();
    doc.query_selector(selector)
        .unwrap_or_else(|| panic!("no {selector}"))
        .0
}

/// Set `scroller`'s offset, request a scroll of `#t` into view, run the
/// frame that applies it, and answer `scroller`'s new offset.
fn reveal(app: &mut RinchApp, scroller: u64, from: (f64, f64)) -> (f64, f64) {
    let t = id(app, "#t");
    {
        let doc = app.doc.as_ref().unwrap();
        let mut d = doc.borrow_mut();
        d.tree.nodes[scroller].scroll_offset = from;
        d.request_scroll_into_view(rinch_core::dom::NodeId(t));
        d.tree.invalidation.dirty_nodes.insert(t);
    }
    app.resolve_and_repaint(VP.0, VP.1);
    app.doc.as_ref().unwrap().borrow().tree.nodes[scroller].scroll_offset
}

/// One vertical fixture: the scroller styled `padding`, the target `at` px
/// down and styled `target`, the scroller at `scrollTop: from`.
fn vertical(padding: &str, at: u32, target: &str, from: f64) -> f64 {
    let html = format!(
        "<div class=sc id=s style=\"{padding}\"><div style=\"height:{at}px\"></div>\
         <div id=t style=\"height:20px;width:50px;{target}\"></div>\
         <div style=\"height:1000px\"></div></div>"
    );
    let mut app = mount(html, "");
    let s = id(&app, "#s");
    reveal(&mut app, s, (0.0, from)).1
}

/// One horizontal fixture, as [`vertical`] across.
fn horizontal(padding: &str, at: u32, from: f64) -> f64 {
    let html = format!(
        "<div class=sc id=s style=\"{padding}\"><div style=\"width:1500px;height:20px;\
         padding-left:{at}px;box-sizing:border-box\">\
         <div id=t style=\"width:50px;height:20px\"></div></div></div>"
    );
    let mut app = mount(html, "");
    let s = id(&app, "#s");
    reveal(&mut app, s, (from, 0.0)).0
}

/// Going down, the target's end meets the scrollport's end less its bottom
/// padding; going up, its start meets the scrollport's start plus its top
/// padding. Before the fork both were the plain scrollport: 320 and 100.
#[test]
fn nearest_stops_short_of_the_padding() {
    assert_eq!(
        vertical("scroll-padding-top:50px", 500, "", 0.0),
        320.0,
        "Chrome: 320"
    );
    assert_eq!(
        vertical("scroll-padding-top:50px", 100, "", 300.0),
        50.0,
        "Chrome: 50"
    );
    assert_eq!(
        vertical("scroll-padding-bottom:30px", 500, "", 0.0),
        350.0,
        "Chrome: 350"
    );
    assert_eq!(
        vertical("scroll-padding-block-start:50px", 100, "", 300.0),
        50.0,
        "Chrome: 50 (the logical longhand)"
    );
    assert_eq!(
        vertical("scroll-padding:auto", 500, "", 0.0),
        320.0,
        "Chrome: 320 (auto is 0)"
    );
}

/// A percentage is of the scrollport's height (200px here), in `calc()`
/// too.
#[test]
fn a_percentage_is_of_the_scrollport() {
    assert_eq!(
        vertical("scroll-padding-top:25%", 100, "", 300.0),
        50.0,
        "Chrome: 50"
    );
    assert_eq!(
        vertical("scroll-padding-top:calc(12.5% + 25px)", 100, "", 300.0),
        50.0,
        "Chrome: 50"
    );
}

/// A target in view but inside the padding is not in the optimal viewing
/// region, so it moves: at 60..80 under `scrollTop: 30` it is 30px down, in
/// the 50px top padding.
#[test]
fn a_target_under_the_padding_moves() {
    assert_eq!(
        vertical("scroll-padding:50px", 60, "", 30.0),
        10.0,
        "Chrome: 10"
    );
}

/// Padding that leaves less than nothing (150 + 150 of 200) is an empty
/// region at the top padding: the target's start is aligned there.
#[test]
fn padding_past_the_scrollport_aligns_the_start() {
    assert_eq!(
        vertical(
            "scroll-padding-top:150px;scroll-padding-bottom:150px",
            500,
            "",
            0.0
        ),
        350.0,
        "Chrome: 350"
    );
}

/// The target's `scroll-margin` grows what is brought into view.
#[test]
fn the_targets_scroll_margin_is_brought_into_view() {
    assert_eq!(
        vertical(
            "scroll-padding-top:50px",
            100,
            "scroll-margin-top:10px",
            300.0
        ),
        40.0,
        "Chrome: 40"
    );
    assert_eq!(
        vertical("", 500, "scroll-margin-bottom:15px", 0.0),
        335.0,
        "Chrome: 335"
    );
    assert_eq!(
        vertical(
            "scroll-padding:20px",
            500,
            "scroll-margin:5px 6px 7px 8px",
            0.0
        ),
        347.0,
        "Chrome: 347"
    );
}

/// Across: the left padding going left, the right padding going right.
#[test]
fn the_inline_axis_reads_its_own_sides() {
    assert_eq!(
        horizontal("scroll-padding-left:40px", 500, 600.0),
        460.0,
        "Chrome: 460"
    );
    assert_eq!(
        horizontal("scroll-padding-right:30px", 500, 0.0),
        380.0,
        "Chrome: 380"
    );
}

/// In an rtl scroller the scroll runs from the right edge (`scrollLeft`
/// 0..=-range): the target 500px in from the right, brought in leftwards
/// from 0, stops 30px inside the left padding; brought in rightwards from
/// -600, 40px inside the right padding. Chrome 159: -380 and -460, with
/// `<div class=sc style="direction:rtl;{padding}"><div style="width:1500px;
/// height:20px;padding-right:500px;box-sizing:border-box"><div id=t
/// style="width:50px;height:20px"></div></div></div>`.
#[test]
fn an_rtl_scroller_reads_its_sides_from_the_right() {
    let rtl = |padding: &str, from: f64| {
        let html = format!(
            "<div class=sc id=s style=\"direction:rtl;{padding}\"><div style=\"width:1500px;\
             height:20px;padding-right:500px;box-sizing:border-box\">\
             <div id=t style=\"width:50px;height:20px\"></div></div></div>"
        );
        let mut app = mount(html, "");
        let s = id(&app, "#s");
        reveal(&mut app, s, (from, 0.0)).0
    };
    assert_eq!(rtl("scroll-padding-left:30px", 0.0), -380.0, "Chrome: -380");
    assert_eq!(
        rtl("scroll-padding-right:40px", -600.0),
        -460.0,
        "Chrome: -460"
    );
}

/// A placed scroll (`scroll_to_fraction`) puts the target's border box at
/// the fraction, as its web half does (a `scrollTop` write from
/// `getBoundingClientRect`): neither the target's `scroll-margin` nor the
/// scroller's `scroll-padding` moves it. The target is 500px down: at
/// fraction 0 the scroller scrolls to 500.
#[test]
fn a_placed_scroll_reads_neither() {
    let placed = |padding: &str, target: &str| {
        let html = format!(
            "<div class=sc id=s style=\"{padding}\"><div style=\"height:500px\"></div>\
             <div id=t style=\"height:20px;width:50px;{target}\"></div>\
             <div style=\"height:1000px\"></div></div>"
        );
        let mut app = mount(html, "");
        let (s, t) = (id(&app, "#s"), id(&app, "#t"));
        {
            use rinch_core::dom::DomScroll;
            let mut d = app.doc.as_ref().unwrap().borrow_mut();
            d.request_scroll_to_fraction(rinch_core::dom::NodeId(t), 0.0, 0.0);
            d.tree.invalidation.dirty_nodes.insert(t);
        }
        app.resolve_and_repaint(VP.0, VP.1);
        app.doc.as_ref().unwrap().borrow().tree.nodes[s]
            .scroll_offset
            .1
    };
    assert_eq!(placed("", ""), 500.0);
    assert_eq!(placed("", "scroll-margin:20px"), 500.0);
    assert_eq!(placed("scroll-padding-top:30px", ""), 500.0);
}

/// The page: a 20px target 1,000px down a 3,020px page, scrolled into view
/// from 1,500 (up) and from 0 (down). Answers `(up, down)`.
fn page(css: &str) -> (f64, f64) {
    let mut app = mount(
        "<div style=\"height:1000px\"></div><div id=t style=\"height:20px;width:20px\"></div>\
         <div style=\"height:2000px\"></div>",
        css,
    );
    let body = app.doc.as_ref().unwrap().borrow().tree.body_id;
    let up = reveal(&mut app, body, (0.0, 1500.0)).1;
    let down = reveal(&mut app, body, (0.0, 0.0)).1;
    (up, down)
}

/// `<html>`'s `scroll-padding` is the viewport's, percentages of the
/// viewport's height (65.6px of 656), and `<body>`'s is not.
#[test]
fn the_page_takes_the_roots_scroll_padding() {
    assert_eq!(page(""), (1000.0, 364.0), "Chrome: (1000, 364)");
    assert_eq!(
        page("html { scroll-padding-top: 60px }"),
        (940.0, 364.0),
        "Chrome: (940, 364)"
    );
    assert_eq!(
        page("html { scroll-padding-top: 10% }"),
        (934.0, 364.0),
        "Chrome: (934, 364)"
    );
    assert_eq!(
        page("html { scroll-padding-bottom: 40px }"),
        (1000.0, 404.0),
        "Chrome: (1000, 404)"
    );
    assert_eq!(
        page("body { scroll-padding-top: 60px }"),
        (1000.0, 364.0),
        "Chrome: (1000, 364), <body>'s does not reach the viewport"
    );
}

/// A `<body>` that is a scroll container of its own scrolls with its own
/// `scroll-padding`, not `<html>`'s (Chrome 159 with `html { height: 100% }`:
/// 980). rinch's `<html>` is always the viewport's size, so it needs no
/// `height` there.
#[test]
fn a_body_that_scrolls_itself_reads_its_own() {
    let (up, _) = page(
        "html { overflow: hidden; height: 100%; scroll-padding-top: 60px }
         body { overflow: auto; height: 100%; scroll-padding-top: 20px }",
    );
    assert_eq!(up, 980.0, "Chrome: 980");
}

/// A restyle of `<html>` alone reaches the page scroller.
#[test]
fn a_restyle_of_the_root_reaches_the_page() {
    let mut app = mount(
        "<div style=\"height:1000px\"></div><div id=t style=\"height:20px;width:20px\"></div>\
         <div style=\"height:2000px\"></div>",
        ".pad { scroll-padding-top: 60px }",
    );
    let (body, html) = {
        let d = app.doc.as_ref().unwrap().borrow();
        (d.tree.body_id, d.tree.html_id)
    };
    assert_eq!(reveal(&mut app, body, (0.0, 1500.0)).1, 1000.0);
    {
        use rinch_core::dom::DomContent;
        let doc = app.doc.as_ref().unwrap();
        doc.borrow_mut()
            .set_attribute(rinch_core::dom::NodeId(html), "class", "pad");
    }
    app.resolve_and_repaint(VP.0, VP.1);
    assert_eq!(reveal(&mut app, body, (0.0, 1500.0)).1, 940.0);
}
