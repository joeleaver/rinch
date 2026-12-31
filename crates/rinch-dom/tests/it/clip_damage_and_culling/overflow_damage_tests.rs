//! A change to a box repaints what overflows it: one case per cause that
//! `partial_repaint_fuzz_tests` (whose painting these share) turned up. Each
//! is a partial frame against a whole one, at three scales, with a control
//! that the change shows past the box.

use rinch_core::dom::{DomContent, DomScroll, DomTree, NodeId};
use rinch_dom::RinchDocument;
use rinch_dom::paint::{UNBOUNDED, compute_damage};

use super::partial_repaint_fuzz_tests::{H, Painted, SCALES, Screen, W};

/// Paint `html`, change it, and hold the partial frame to a whole one.
/// `#p` is the box that changes, given to `change`.
fn repaints(what: &str, html: &str, change: impl Fn(&mut RinchDocument, NodeId)) {
    for scale in SCALES {
        let mut screen = Screen::new(scale);
        let page = screen.doc.query_selector("#page").expect("the page");
        screen.doc.set_inner_html(page, html);
        screen.frame(true);
        let p = screen.doc.query_selector("#p").expect("the box");
        change(&mut screen.doc, p);
        // What the frame on screen shows of the change.
        screen.doc.resolve_layout(W, H);
        assert!(
            screen.stale().len() > 60,
            "{what} at {scale}: the change shows"
        );
        assert_eq!(screen.frame(false), Painted::Part, "{what} at {scale}");
        let stale = screen.stale();
        assert!(
            stale.is_empty(),
            "{what} at {scale}: {} stale pixels, from {:?} to {:?}",
            stale.len(),
            stale.first(),
            stale.last()
        );
    }
}

const TALL: &str = "<div style='width: 90px; height: 70px; background: rgb(200, 40, 40)'></div>";

/// A box with a definite height holds fewer lines than it draws.
#[test]
fn text_past_a_short_box_is_repainted() {
    for height in ["8px", "0"] {
        repaints(
            &format!("text in a box {height} tall"),
            &format!("<div id='p' style='width: 50px; height: {height}'>one two three four</div>"),
            |doc, p| doc.set_text_content(p, "five six"),
        );
        repaints(
            &format!("colour in a box {height} tall"),
            &format!("<div id='p' style='width: 50px; height: {height}'>one two three four</div>"),
            |doc, p| doc.set_style(p, "color", "rgb(230, 0, 0)"),
        );
        repaints(
            &format!("a span's colour in a box {height} tall"),
            &format!(
                "<div style='width: 50px; height: {height}'>one two <span id='p'>three four</span></div>"
            ),
            |doc, p| doc.set_style(p, "color", "rgb(230, 0, 0)"),
        );
    }
}

/// Clipped on one axis, a box still draws its lines past it on the other.
#[test]
fn text_past_a_box_clipped_across_only_is_repainted() {
    repaints(
        "overflow-x: clip",
        "<div id='p' style='width: 50px; height: 8px; overflow-x: clip'>one two three four</div>",
        |doc, p| doc.set_text_content(p, "five six"),
    );
}

/// The children of a box whose `opacity`, `filter` or mask changes are
/// composited anew with it, past it too (#1395).
#[test]
fn what_overflows_a_recomposited_box_is_repainted() {
    let changes = [
        ("opacity: 0.9", "opacity", "0.3"),
        ("opacity: 0.9", "opacity", "0"),
        ("opacity: 0", "opacity", "0.9"),
        ("filter: brightness(0.9)", "filter", "brightness(0.4)"),
        ("filter: brightness(0.9)", "filter", "invert(1)"),
        (
            "opacity: 0.9",
            "mask-image",
            "linear-gradient(black, black)",
        ),
    ];
    for (from, property, to) in changes {
        for size in [
            "width: 40px; height: 10px",
            "width: 40px; height: 0",
            "display: inline-block; width: 40px; height: 0",
        ] {
            // A box of no area is drawn without its `filter` and mask.
            if size.ends_with(" 0") && property != "opacity" {
                continue;
            }
            repaints(
                &format!("{from} to {property}: {to}, {size}"),
                &format!("<div><div id='p' style='{size}; {from}'>{TALL}</div></div>"),
                |doc, p| doc.set_style(p, property, to),
            );
        }
    }
}

/// An inline element composites the boxes on its lines with it.
#[test]
fn what_overflows_a_box_in_a_recomposited_inline_is_repainted() {
    repaints(
        "opacity of a span round an inline-block",
        &format!(
            "<div>ab <span id='p' style='opacity: 0.9'>cd \
             <div style='display: inline-block; width: 30px; height: 9px'>{TALL}</div></span></div>"
        ),
        |doc, p| doc.set_style(p, "opacity", "0.3"),
    );
}

/// A fade reads the reach its last frame recorded: every step of it is a
/// partial frame, though the box holds more than a walk may visit, and one
/// that has a fixed box in it repaints that too.
#[test]
fn each_step_of_a_fade_is_repainted() {
    let row = "<i style='display: block; height: 1px'></i>".repeat(30);
    let many = format!("<div>{row}</div>").repeat(30);
    let mut screen = Screen::new(1.0);
    let page = screen.doc.query_selector("#page").expect("the page");
    screen.doc.set_inner_html(
        page,
        &format!(
            "<div id='p' style='width: 40px; height: 10px; opacity: 0.9'>\
             <div style='width: 60px; height: 50px; background: teal; overflow: hidden'>{many}</div></div>"
        ),
    );
    screen.frame(true);
    let p = screen.doc.query_selector("#p").expect("the box");
    for opacity in ["0.7", "0.5", "0.2"] {
        screen.doc.set_style(p, "opacity", opacity);
        assert_eq!(screen.frame(false), Painted::Part, "opacity {opacity}");
        assert_eq!(screen.stale(), [], "opacity {opacity}");
    }

    let mut screen = Screen::new(1.0);
    let page = screen.doc.query_selector("#page").expect("the page");
    screen.doc.set_inner_html(
        page,
        "<div id='p' style='width: 40px; height: 10px; opacity: 0.9'>\
         <div style='position: fixed; left: 200px; top: 150px; width: 60px; height: 50px; background: teal'></div></div>",
    );
    screen.frame(true);
    let p = screen.doc.query_selector("#p").expect("the box");
    for opacity in ["0.7", "0.5", "0.2"] {
        screen.doc.set_style(p, "opacity", opacity);
        assert_eq!(screen.frame(false), Painted::Part, "opacity {opacity}");
        assert_eq!(screen.stale(), [], "opacity {opacity}, a fixed box inside");
    }
}

/// A fade of more than a walk may visit, unclipped, with a box in it that
/// changes at every step: what did not change is read from its last paint, so
/// the step stays a partial frame (#3955).
#[test]
fn a_fade_with_a_changing_box_in_it_is_repainted_in_part() {
    let row = "<i style='display: block; height: 1px'></i>".repeat(60);
    let many = format!("<div style='height: 1px'>{row}</div>").repeat(80);
    let mut screen = Screen::new(1.25);
    let page = screen.doc.query_selector("#page").expect("the page");
    screen.doc.set_inner_html(
        page,
        &format!(
            "<div id='p' style='width: 40px; height: 10px; opacity: 0.9'>\
             <div><div id='c' style='width: 20px; height: 9px'>{TALL}</div></div>{many}</div>"
        ),
    );
    screen.frame(true);
    let p = screen.doc.query_selector("#p").expect("the box");
    let c = screen.doc.query_selector("#c").expect("the changing box");
    for (opacity, color, shadow) in [
        ("0.7", "teal", "none"),
        ("0.5", "navy", "90px 0 0 5px rgb(200, 40, 40)"),
        ("0.2", "teal", "none"),
    ] {
        screen.doc.set_style(p, "opacity", opacity);
        screen.doc.set_style(c, "background", color);
        screen.doc.set_style(c, "box-shadow", shadow);
        assert_eq!(screen.frame(false), Painted::Part, "opacity {opacity}");
        assert_eq!(screen.stale(), [], "opacity {opacity}");
    }
}

/// The damage of a recomposited box is what it draws, no more: a box that
/// holds its content is damaged as before.
#[test]
fn a_fade_damages_only_what_the_box_draws() {
    let damage = |child: &str| {
        let mut screen = Screen::new(1.0);
        let page = screen.doc.query_selector("#page").expect("the page");
        screen.doc.set_inner_html(
            page,
            &format!("<div id='p' style='width: 100px; height: 50px; opacity: 0.9'>{child}</div>"),
        );
        screen.frame(true);
        let p = screen.doc.query_selector("#p").expect("the box");
        screen.doc.set_style(p, "opacity", "0.5");
        screen.doc.resolve_layout(W, H);
        let damage = compute_damage(&screen.doc.tree, 1.0, W as f64, H as f64);
        assert!(!damage.is_full());
        damage
            .rects()
            .iter()
            .fold((0.0_f64, 0.0_f64), |m, r| (m.0.max(r.x1), m.1.max(r.y1)))
    };
    assert_eq!(damage("held"), (104.0, 54.0));
    assert_eq!(damage(TALL), (104.0, 74.0));
    assert!(UNBOUNDED.width() > W as f64);
}

/// A scroll offset stands as written on a box that does not clip, and moves
/// its text and its children where they are drawn, past it.
#[test]
fn what_a_scroll_offset_moves_past_a_box_is_repainted() {
    for (what, inner) in [("a child", TALL), ("text", "one two three four")] {
        for overflow in ["visible", "clip visible"] {
            let html = |top: &str| {
                format!(
                    "<div style='height: {top}'></div>\
                     <div id='p' style='width: 50px; height: 20px; overflow: {overflow}'>{inner}</div>"
                )
            };
            repaints(
                &format!("scrolling {what}, overflow {overflow}"),
                &html("60px"),
                |doc, p| doc.set_scroll_top(p, 30.0),
            );
        }
        repaints(
            &format!("{what} scrolled, no longer clipped"),
            &format!(
                "<div style='height: 60px'></div><div id='p' style='width: 50px; height: 20px; overflow: auto'>{inner}</div>"
            ),
            |doc, p| {
                doc.set_scroll_top(p, 15.0);
                doc.set_style(p, "overflow", "visible");
            },
        );
    }
}

/// Text that stops overflowing below the window shortens the page's range,
/// with no box moved and nothing on screen but the bar changed.
#[test]
fn a_bar_follows_what_a_box_stops_overflowing() {
    repaints(
        "clipping a box below the window",
        "<div style='height: 250px'></div>\
         <div id='p' style='width: 50px; height: 4px'>one two three four five six</div>",
        |doc, p| doc.set_style(p, "overflow", "clip"),
    );
}

/// A block in a span splits its text into anonymous boxes. The span's end,
/// and what a run's boxes hold, are cleared where they were when a change
/// takes those boxes away.
#[test]
fn what_an_anonymous_box_drew_is_cleared_when_it_goes() {
    repaints(
        "a block in a short box's text made inline",
        "<div style='width: 60px; height: 8px'>one \
         <div id='p' style='width: 30px; height: 30px; background: teal'></div>two three</div>",
        |doc, p| doc.set_style(p, "display", "inline-block"),
    );
}

/// An absolute box in a span on a later line is painted from the container.
/// When the span is no longer an inline, and its line's anonymous box goes
/// with it, the box is cleared where it was painted.
#[test]
fn an_absolute_box_in_a_span_that_leaves_its_line_is_cleared() {
    for position in ["fixed", "absolute"] {
        repaints(
            &format!("a span with an absolute box made {position}"),
            "<div style='position: relative'><div style='height: 90px'></div>one \
             <span id='p'>two <div style='position: absolute; left: 30px; top: 10px; \
             width: 60px; height: 50px; background: teal'></div></span></div>",
            |doc, p| {
                doc.set_style(p, "position", position);
                doc.set_style(p, "left", "200px");
                doc.set_style(p, "top", "150px");
            },
        );
    }
}

/// A box that gains a shadow in place reaches further: a fade of the box that
/// holds it, frames later, repaints the shadow too. In a run of text beside a
/// block, an anonymous box is between the two. So does a text that gains its
/// parent's `text-shadow`: a flex item, and a run in a `display: contents` box.
/// So do its lines, and a shadow that shrinks with the text is cleared. So does
/// text that moves in its box, by its shadow and the box's `filter` together.
#[test]
fn a_shadow_gained_in_place_fades_with_the_box_around_it() {
    let block = "<div style='width: 60px; height: 9px'></div>";
    let size = "width: 60px; height: 50px; background: teal";
    let boxed: &[_] = &[("box-shadow", "0 0 0 14px rgb(200, 40, 40)")];
    let text: &[_] = &[("text-shadow", "60px 60px 0 rgb(200, 40, 40)")];
    for (what, inner, changes) in [
        (
            "a block",
            format!("<div id='c' style='{size}'></div>"),
            boxed,
        ),
        (
            "an inline-block beside a block",
            format!("<div id='c' style='display: inline-block; {size}'></div>{block}"),
            boxed,
        ),
        (
            "an absolute box in a span beside a block",
            format!(
                "<span>ab <div id='c' style='position: absolute; left: 0; top: 0; {size}'></div></span>{block}"
            ),
            boxed,
        ),
        (
            "a label in a flex box",
            "<div id='c' style='display: flex; width: 40px; height: 12px'>abc</div>".into(),
            text,
        ),
        (
            "a run in a contents box",
            format!("<div id='c' style='display: contents'>abc{block}</div>"),
            text,
        ),
        (
            "a label with taller lines than its flex box",
            "<div id='c' style='display: flex; width: 40px; height: 20px; line-height: 20px'>abc def</div>".into(),
            &[("line-height", "30px")],
        ),
        (
            "a label that shrinks with its shadow",
            "<div style='display: flex; width: 40px; height: 12px'>\
             <div id='c' style='display: contents'>abc def</div></div>"
                .into(),
            &[("text-shadow", "3em 2em 0 red"), ("font-size", "10px")],
        ),
        (
            "a label with a shadow and a filter, moved in its box",
            "<div id='c' style='width: 60px; height: 48px; box-sizing: border-box; \
             line-height: 14px; filter: drop-shadow(30px 0 0 blue); \
             text-shadow: 30px 0 0 red'>abc</div>"
                .into(),
            &[("padding-left", "34px")],
        ),
    ] {
        let mut screen = Screen::new(1.25);
        let page = screen.doc.query_selector("#page").expect("the page");
        screen.doc.set_inner_html(
            page,
            &format!(
                "<div id='p' style='position: relative; margin: 40px; width: 60px; height: 50px'>{inner}</div>"
            ),
        );
        screen.frame(true);
        let p = screen.doc.query_selector("#p").expect("the box");
        let c = screen.doc.query_selector("#c").expect("its child");
        for (property, value) in changes {
            screen.doc.set_style(c, property, value);
            screen.frame(false);
            assert_eq!(screen.stale(), [], "{what}: {property}");
        }
        for opacity in ["0.7", "0.4", "0.2"] {
            screen.doc.set_style(p, "opacity", opacity);
            assert_eq!(
                screen.frame(false),
                Painted::Part,
                "{what}, opacity {opacity}"
            );
            assert_eq!(screen.stale(), [], "{what}, opacity {opacity}");
        }
    }
}

/// A flex or grid box's raw text is a box of its own, and draws past it: out of
/// an indent, a `line-height` less than the font's, a last glyph pulled past
/// its own advance (#3979). Its ink moves with a change to the box around it.
#[test]
fn a_flex_items_glyphs_past_its_lines_are_repainted() {
    let box_of = |style: &str| {
        format!(
            "<div style='margin: 60px; width: 100px; height: 40px'>\
             <div id='p' style='width: 40px; height: 12px; {style}'>gjp Unbreakablelongword</div></div>"
        )
    };
    for (style, property, to) in [
        ("display: flex", "text-indent", "-30px"),
        ("display: grid; text-indent: -30px", "text-indent", "0"),
        ("display: flex; font-size: 24px", "line-height", "3px"),
        ("display: flex", "letter-spacing", "-6px"),
        ("display: grid; letter-spacing: -6px", "letter-spacing", "0"),
        ("display: flex; text-indent: -30px", "color", "red"),
        (
            "display: flex; letter-spacing: -6px",
            "visibility",
            "hidden",
        ),
        ("display: grid", "visibility", "hidden"),
    ] {
        repaints(
            &format!("{style}, then {property}: {to}"),
            &box_of(style),
            |doc, p| doc.set_style(p, property, to),
        );
    }
}

/// Damage that reaches into a neighbour's raw text, and not into the box that
/// text overflows, draws the text there again: what paint culls by is the ink
/// the damage is made of (#3979's review).
#[test]
fn damage_over_a_neighbours_overflowing_text_keeps_the_text() {
    let page = |p: &str| {
        format!(
            "<div style='position: absolute; left: 180px; top: 0; width: 50px; height: 12px; \
             display: flex'>four words hang down here</div>\
             <div id='p' style='position: absolute; height: 12px; {p}</div>"
        )
    };
    for (what, p) in [
        (
            "its own text reaches there",
            "left: 100px; top: 40px; width: 40px; display: flex; white-space: nowrap'>\
             some long text on one line",
        ),
        ("it lies there", "left: 170px; top: 40px; width: 70px'>"),
    ] {
        repaints(what, &page(p), |doc, p| {
            doc.set_style(p, "background", "gold")
        });
    }
}

/// A moved box of more nodes than one walk visits, one of them changed since
/// the last paint: the rest are read from what that paint recorded, so the
/// frame stays a partial one (#3979).
#[test]
fn a_large_moved_box_with_a_change_in_it_is_repainted_in_part() {
    let row = "<i style='display: block; height: 1px'></i>".repeat(60);
    let many = format!("<div style='height: 1px'>{row}</div>").repeat(80);
    repaints(
        "a move of 4,900 nodes",
        &format!(
            "<div id='p' style='width: 40px; height: 10px'>\
             <div id='c' style='width: 20px; height: 9px'>{TALL}</div>{many}</div>"
        ),
        |doc, p| {
            let c = doc.query_selector("#c").expect("the changed box");
            doc.set_style(c, "background", "teal");
            doc.set_style(p, "margin-left", "30px");
        },
    );
}

/// A block drawn after a line covers its `text-shadow` or not, in a partial
/// frame as in a whole one. Here the last line, outside the damage, is what
/// the block's own child reaches into, so only a whole repaint saw the run
/// overlap, and drew the shadow over the block (#3976). A box taken away is a
/// layout, after which the partial frame is the first to ask.
#[test]
fn a_shadow_over_a_later_block_is_drawn_alike_in_a_partial_frame() {
    let html = "<div style='position: relative; margin: 20px; width: 60px; height: 20px'>\
         <div id='p' style='position: absolute; left: 11px; top: 66px; width: 72px; height: 19px; background: teal'></div>\
         <div style='position: absolute; left: 19px; top: 65px; width: 41px; height: 71px'>\
         <span><b style='text-shadow: 6px 9px 0 red'>in </b><div style='height: 9px; background: orange'>\
         <div style='height: 40px; width: 90px; background: purple'></div></div> out</span></div></div>";
    let mut wrong = Vec::new();
    for scale in SCALES {
        let mut screen = Screen::new(scale);
        let page = screen.doc.query_selector("#page").expect("the page");
        screen.doc.set_inner_html(page, html);
        let p = screen.doc.query_selector("#p").expect("the box");
        screen.frame(true);
        // Not asking what the screen shows before the frame: a whole paint
        // would answer for the partial one.
        screen.doc.remove_node(p);
        assert_eq!(screen.frame(false), Painted::Part, "at {scale}");
        let stale = screen.stale().len();
        if stale > 0 {
            wrong.push((scale, stale));
        }
    }
    assert!(wrong.is_empty(), "(scale, stale pixels): {wrong:?}");
}
