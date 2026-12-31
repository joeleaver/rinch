//! A `z-index: -1` box is over its stacking context's background and under
//! all of its content, the context's own lines included (CSS 2.1 Appendix E,
//! #3982): its text, the backgrounds of its inline elements and its atomic
//! inlines. Chrome 159 draws every page here so.

use peniko::Brush;
use rinch_core::dom::{DomContent, DomTree};
use rinch_dom::RinchDocument;
use rinch_dom::paint::skia_painter::TinySkiaPainter;

const VP: (f32, f32) = (300.0, 200.0);
const RED: [u8; 3] = [255, 0, 0];
const LIME: [u8; 3] = [0, 255, 0];
const BLUE: [u8; 3] = [0, 0, 255];
/// Under everything in its context, over the area the page's content is in.
const NEG: &str = "<b id=n style='position: absolute; z-index: -1; left: 0; top: 0; \
                   width: 200px; height: 60px; background: rgb(255, 0, 0)'></b>";
/// An empty inline element, 40px wide, and an atomic inline.
const LINE: &str = "<i style='background: rgb(0, 255, 0); padding: 5px 20px'></i>\
                    <b style='display: inline-block; width: 30px; height: 20px; \
                    background: rgb(0, 0, 255)'></b>";

fn laid_out(html: &str) -> RinchDocument {
    let mut d = RinchDocument::new();
    let body = d.body();
    d.set_attribute(body, "style", "margin: 0; font: 20px/30px sans-serif");
    d.set_inner_html(body, html);
    d.resolve_layout(VP.0, VP.1);
    d
}

fn paint(html: &str) -> TinySkiaPainter {
    paint_document(laid_out(html))
}

fn paint_document(mut d: RinchDocument) -> TinySkiaPainter {
    let mut p = TinySkiaPainter::new(VP.0 as u32, VP.1 as u32);
    p.fill_white();
    let mut cx: parley::LayoutContext<Brush> = parley::LayoutContext::new();
    rinch_dom::paint::paint_document(&d.tree, &mut p, 1.0, VP, &mut d.font_cx, &mut cx);
    p
}

fn rgb(p: &TinySkiaPainter, x: u32, y: u32) -> [u8; 3] {
    let at = ((y * p.width() + x) * 4) as usize;
    p.pixels()[at..at + 3].try_into().unwrap()
}

/// The page's stacking context: a box with lines of its own, one that clips,
/// one with no height.
#[test]
fn a_negative_box_is_under_the_lines_of_its_stacking_context() {
    for (what, open, close) in [
        (
            "block",
            "<div style='position: relative; z-index: 0'>",
            "</div>",
        ),
        (
            "clipping block",
            "<div style='position: relative; z-index: 0; overflow: hidden; height: 100px'>",
            "</div>",
        ),
        (
            "block of no height",
            "<div style='position: relative; z-index: 0; height: 0'>",
            "</div>",
        ),
    ] {
        for (order, inner) in [
            ("first", format!("{NEG}{LINE}")),
            ("last", format!("{LINE}{NEG}")),
        ] {
            let p = paint(&format!("{open}{inner}{close}"));
            let got = [rgb(&p, 20, 15), rgb(&p, 55, 15), rgb(&p, 150, 15)];
            assert_eq!(got, [LIME, BLUE, RED], "{what}, negative box {order}");
        }
    }
}

/// So for an inline element that is a stacking context, whose lines are its
/// IFC root's: the negative box here is an atomic inline, moved over the rest.
#[test]
fn a_negative_atomic_is_under_the_lines_of_its_inline_stacking_context() {
    let neg = |left: i32| {
        format!(
            "<b style='display: inline-block; vertical-align: top; position: relative; \
             z-index: -1; left: {left}px; width: 100px; height: 30px; \
             background: rgb(255, 0, 0)'></b>"
        )
    };
    for style in ["position: relative; z-index: 0", "opacity: 0.999"] {
        for (inner, at) in [
            (format!("{}{LINE}", neg(70)), [120, 155, 85]),
            (format!("{LINE}{}", neg(-50)), [30, 55, 100]),
        ] {
            let p = paint(&format!(
                "<p style='margin: 0'><span style='{style}'>{inner}</span></p>"
            ));
            let got = at.map(|x| rgb(&p, x, 15));
            assert_eq!(got, [LIME, BLUE, RED], "{style}: {inner}");
        }
    }
}

/// Its entries above the lines stay above them, under one clip with the
/// negative one or not: clip grouping keeps the lines' place.
#[test]
fn what_is_not_negative_stays_over_the_lines() {
    let clipped = |z: &str, colour: &str, left: u32| {
        format!(
            "<b style='position: absolute; z-index: {z}; left: {left}px; top: 0; width: 30px; \
             height: 30px; background: {colour}'></b>"
        )
    };
    // Two scrollers' boxes, alternating by `z-index`, so their chains are
    // worth bringing together.
    let scroller = |left: u32| {
        format!(
            "<div style='position: absolute; left: {left}px; top: 0; width: 60px; height: 40px; \
             overflow: hidden'>{}{}</div>",
            clipped("-1", "rgb(255, 0, 0)", 0),
            clipped("1", "rgb(0, 0, 255)", 10),
        )
    };
    let p = paint(&format!(
        "<div style='position: relative; z-index: 0'>\
         <i style='background: rgb(0, 255, 0); padding: 5px 100px'></i>{}{}</div>",
        scroller(0),
        scroller(100),
    ));
    let got = [5, 20, 105, 120].map(|x| rgb(&p, x, 15));
    assert_eq!(got, [LIME, BLUE, LIME, BLUE]);
}

/// An atomic inline that is a stacking context is measured where it is
/// drawn, from its line's content box and not the border box, also inside an
/// inline element that is one: the layer around it is no larger.
#[test]
fn a_layer_is_as_large_as_the_stacking_context_atomics_in_it() {
    let atomic = "<b style='display: inline-block; opacity: 0.9; position: relative; \
                  left: -60px; width: 20px; height: 20px; background: red'></b>";
    for inner in [
        atomic.to_string(),
        format!("<span style='opacity: 0.9'>{atomic}</span>"),
    ] {
        let d = laid_out(&format!(
            "<div id=g style='opacity: 0.5; padding-left: 50px'>{inner}</div>"
        ));
        let g = d.query_selector("#g").unwrap();
        let r = rinch_dom::paint::opacity_layer_bounds(&d.tree, g.0, 1.0, 0.0, 0.0);
        // Drawn from 50 - 60; the rest is the box's own.
        assert_eq!((r.x0, r.x1), (-10.0, 300.0), "{inner}: {r:?}");
    }
}

/// A selection over text in a negative inline element is under that text and
/// drawn once, as over the same element in flow: a page's own selection, and
/// the box an editor draws one with (#2666), whichever comes first. The
/// element's text is painted before the lines the rest of the wash is under.
#[test]
fn a_selection_is_under_the_text_of_a_negative_inline_element() {
    const RED_BOX: &str = "background: rgb(255, 0, 0)";
    let boxed = |id: &str, style: &str, inner: &str| {
        format!("<span id={id} style='{style}; {RED_BOX}'>{inner}</span>")
    };
    // The element's `z-index` to the page.
    let pages: [&dyn Fn(&str) -> String; 3] = [
        &|z| format!("mm{}mm", boxed("s", z, "MMMM")),
        // On two lines, and moved.
        &|z| {
            format!(
                "mm{}mm",
                boxed("s", &format!("{z}; top: 4px"), "MMMM<br>MM")
            )
        },
        // One in another, whose own background would cover it (Chrome 159).
        &|z| {
            let inner = boxed("t", z, "MM");
            format!("mm<span id=s style='{z}; color: blue'>M{inner}M</span>mm")
        },
    ];
    let mut wrong = Vec::new();
    for (k, page) in pages.iter().enumerate() {
        for owned in [false, true] {
            let [negative, in_flow] = ["-1", "auto"].map(|z| {
                let inner = page(&format!("position: relative; z-index: {z}"));
                let wash = "<div id=w style='position: absolute; z-index: -1; left: 0; top: 0; \
                            width: 200px; height: 60px; background: rgba(0, 0, 255, 0.4)'></div>";
                let select = "data-text-sel=true data-text-sel-start=1 data-text-sel-end=7";
                let mut d = laid_out(&if owned {
                    format!(
                        "<div style='position: relative; z-index: 0'><p id=p \
                             style='margin: 0'>{inner}</p>{wash}</div>"
                    )
                } else {
                    format!(
                        "<div style='position: relative; z-index: 0'><p {select} \
                             style='margin: 0'>{inner}</p></div>"
                    )
                });
                if owned {
                    let [w, p] = ["#w", "#p"].map(|s| d.query_selector(s).unwrap());
                    d.set_highlight_owner(w, Some(p));
                    d.resolve_layout(VP.0, VP.1 + 1.0);
                }
                paint_document(d)
            });
            let differ: Vec<_> = (0..VP.1 as u32)
                .flat_map(|y| (0..VP.0 as u32).map(move |x| (x, y)))
                .filter(|&(x, y)| {
                    let (a, b) = (rgb(&negative, x, y), rgb(&in_flow, x, y));
                    // Where two pieces of a wash meet inside a pixel, it is
                    // up to a tenth of its alpha short.
                    (0..3).any(|i| a[i].abs_diff(b[i]) > 16)
                })
                .collect();
            if !differ.is_empty() {
                wrong.push((k, owned, differ.len(), differ[0]));
            }
        }
    }
    assert!(wrong.is_empty(), "(page, owned, pixels, first): {wrong:?}");
}
