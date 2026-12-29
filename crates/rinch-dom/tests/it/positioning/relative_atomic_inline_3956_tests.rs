//! An atomic inline's **own** `position: relative` offset moves its box and
//! leaves its place in the line (#3956): an `<img>`, an `inline-block`,
//! `inline-flex`, `inline-grid` or `inline-table` box and a form control.
//! Numbers are Chrome 159's (`--headless`), from `getBoundingClientRect` with
//! and without the offset, `scrollWidth`/`scrollHeight`, and pixels for the
//! caret and the selection.

use rinch_core::dom::{DomContent, DomLayout, DomTree, NodeId};
use rinch_dom::RinchDocument;

const VW: f32 = 500.0;
const VH: f32 = 300.0;
const B: &str = "display: inline-block; width: 20px; height: 20px; background: rgb(255, 0, 0)";

fn doc(html: &str) -> RinchDocument {
    let mut d = RinchDocument::new();
    let body = d.body();
    d.set_attribute(
        body,
        "style",
        "margin: 0; font: 20px/30px sans-serif; background: white",
    );
    d.set_inner_html(body, html);
    d.resolve_layout(VW, VH);
    d
}

fn id(d: &RinchDocument, sel: &str) -> NodeId {
    d.query_selector(sel).unwrap_or_else(|| panic!("{sel}"))
}

fn at(d: &RinchDocument, sel: &str) -> [f64; 2] {
    let r = rinch_dom::paint::painted_border_box(&d.tree, id(d, sel).0, 1.0);
    [r.x0, r.y0]
}

fn set(d: &mut RinchDocument, sel: &str, style: &str) {
    let n = id(d, sel);
    d.set_attribute(n, "style", style);
    d.resolve_layout(VW, VH);
}

/// How far `position: relative; {offset}` moves `#b` in `html` (whose `REL`
/// it replaces), and that nothing else moved: `#after` stands where it was.
fn moved(html: &str, offset: &str) -> [f64; 2] {
    let rel = doc(&html.replace("REL", &format!("position: relative; {offset}")));
    let still = doc(&html.replace("REL", ""));
    assert_eq!(at(&rel, "#after"), at(&still, "#after"), "the line: {html}");
    let (a, b) = (at(&rel, "#b"), at(&still, "#b"));
    [a[0] - b[0], a[1] - b[1]].map(|v| (v * 100.0).round() / 100.0)
}

const AFTER: &str = "<b id=after style='display: inline-block; width: 5px; height: 5px'></b>";

#[test]
fn every_kind_of_atomic_inline_is_moved_by_its_own_offset() {
    let size = "width: 20px; height: 20px";
    for tag in [
        format!("<img id=b style='{size}; REL'>"),
        format!("<b id=b style='display: inline-block; {size}; REL'></b>"),
        format!("<b id=b style='display: inline-flex; {size}; REL'></b>"),
        format!("<b id=b style='display: inline-grid; {size}; REL'></b>"),
        format!("<b id=b style='display: inline-table; {size}; REL'></b>"),
        format!("<input id=b style='{size}; REL'>"),
        format!("<button id=b style='{size}; REL'></button>"),
    ] {
        let line = format!("<p>text {tag} t {AFTER}</p>");
        assert_eq!(moved(&line, "left: 20px; top: 7px"), [20.0, 7.0], "{tag}");
        assert_eq!(moved(&line, "right: 7px; bottom: 9px"), [-7.0, -9.0]);
        // Beside a block, its line is an anonymous box's.
        let mixed = format!("<div>text {tag} t {AFTER}<div>k</div></div>");
        assert_eq!(moved(&mixed, "left: 20px; top: 7px"), [20.0, 7.0], "{tag}");
    }
}

#[test]
fn the_offset_is_resolved_as_a_relative_inline_elements_is() {
    let p = |style: &str| {
        format!("<p style='width: 400px; {style}'>t <b id=b style='{B}; REL'></b>{AFTER}</p>")
    };
    assert_eq!(moved(&p(""), "top: 25%; left: 10%"), [40.0, 0.0]);
    assert_eq!(
        moved(&p("height: 100px"), "top: 25%; left: 10%"),
        [40.0, 25.0]
    );
    assert_eq!(moved(&p(""), "top: 10px; bottom: 4px"), [0.0, 10.0]);
    assert_eq!(moved(&p(""), "left: 10px; right: 30px"), [10.0, 0.0]);
    assert_eq!(
        moved(&p("direction: rtl"), "left: 10px; right: 30px"),
        [-30.0, 0.0]
    );
    let nested = format!(
        "<p>t <span style='position: relative; left: 5px; top: 3px'>q<b id=b style='{B}; REL'></b></span>{AFTER}</p>"
    );
    assert_eq!(moved(&nested, "left: 10px; top: 4px"), [10.0, 4.0]);
    // An absolute child hangs from the moved box.
    let d = doc(&format!(
        "<p>t <b id=b style='{B}; position: relative; left: 10px; top: 4px'><i id=i style='position: absolute; left: 2px; top: 3px; width: 5px; height: 5px'></i></b></p>"
    ));
    let (b, i) = (at(&d, "#b"), at(&d, "#i"));
    assert_eq!([i[0] - b[0], i[1] - b[1]], [2.0, 3.0]);
}

/// The offset set, changed, cleared, and `position` alone changed, on kept
/// lines: each layout places the box as a new document would.
#[test]
fn a_change_of_the_offset_or_the_height_it_is_a_part_of_moves_the_box() {
    let mut d = doc(&format!(
        "<p id=p style='height: 100px'>t <b id=b style='{B}'></b></p>"
    ));
    let still = at(&d, "#b");
    for (style, want) in [
        ("position: relative; left: 30px", [30.0, 0.0]),
        ("position: relative; left: 30px; top: 10%", [30.0, 10.0]),
        ("position: static; left: 30px; top: 10%", [0.0, 0.0]),
        ("position: relative; left: 30px; top: 10%", [30.0, 10.0]),
        ("position: relative", [0.0, 0.0]),
        ("position: relative; top: 10%", [0.0, 10.0]),
    ] {
        set(&mut d, "#b", &format!("{B}; {style}"));
        let b = at(&d, "#b");
        assert_eq!([b[0] - still[0], b[1] - still[1]], want, "{style}");
    }
    set(&mut d, "#p", "height: 200px");
    assert_eq!(at(&d, "#b")[1] - still[1], 20.0);
    set(&mut d, "#p", "");
    assert_eq!(at(&d, "#b")[1] - still[1], 0.0, "an auto height");
}

/// Chrome: `scrollWidth`/`scrollHeight` reach the moved box's border box,
/// with no end padding, whatever its line is in.
#[test]
fn a_moved_box_is_scrollable_overflow_where_it_is_drawn() {
    let b = format!("<b id=b style='{B}; position: relative; left: 200px; top: 100px'></b>");
    for inner in [
        format!("t {b}"),
        format!("t <span>x{b}</span>"),
        format!("<div>t <span>x{b}</span></div>"),
        format!("t {b}<div>k</div>"),
    ] {
        let d = doc(&format!(
            "<div id=s style='overflow: auto; width: 100px; height: 40px; padding: 5px'>{inner}</div>"
        ));
        let (s, b) = (at(&d, "#s"), at(&d, "#b"));
        let (w, h) = rinch_dom::paint::scrollbar::content_extents(&d.tree, id(&d, "#s").0);
        assert_eq!(
            [w + 10.0, h + 10.0].map(f64::round),
            [b[0] + 20.0 - s[0], b[1] + 20.0 - s[1]].map(f64::round),
            "{inner}"
        );
    }
}

/// The caret beside the moved box is at its drawn edge, on its line's rows;
/// a selected box's highlight is a column at the box from the line's top to
/// the box's bottom, with a gap where the box would have been.
#[test]
fn the_caret_and_the_selection_are_at_the_moved_box() {
    let html = |rel: &str| {
        format!(
            "<p id=p style='margin: 0'>aa<img id=b style='width: 20px; height: 20px; {rel}'>bb<img id=c style='width: 20px; height: 20px'></p>"
        )
    };
    let d = doc(&html("position: relative; left: 60px; top: 40px"));
    let still = doc(&html(""));
    let (p, b, c) = (id(&d, "#p").0, id(&d, "#b").0, id(&d, "#c").0);
    for after in [false, true] {
        let m = d.query_inline_box_caret(p, b, after).unwrap();
        let s = still
            .query_inline_box_caret(id(&still, "#p").0, id(&still, "#b").0, after)
            .unwrap();
        assert_eq!((m.0 - s.0, m.1, m.2), (60.0, s.1, s.2));
    }
    let [x, y] = at(&d, "#b").map(|v| v as f32);
    let rest = at(&still, "#b")[0] as f32;
    let near = |a: f32, b: f32| (a - b).abs() < 0.6;
    for rects in [
        d.query_selection_rects(p, 0, 4),
        d.query_selection_rects_with_boxes(p, 0, 4, &[b]),
        d.query_selection_rects_with_boxes(p, 2, 2, &[b, c]),
    ] {
        assert!(
            rects.iter().any(|r| near(r.0, x)
                && near(r.1, 0.0)
                && near(r.2, 20.0)
                && near(r.1 + r.3, y + 20.0)),
            "the column at {x}..{}, 0..{}: {rects:?}",
            x + 20.0,
            y + 20.0
        );
        let mid = rest + 10.0;
        assert!(
            !rects.iter().any(|r| r.0 < mid && mid < r.0 + r.2),
            "a gap at {mid}: {rects:?}"
        );
    }
    let cx = at(&d, "#c")[0] as f32;
    let both = d.query_selection_rects_with_boxes(p, 2, 2, &[b, c]);
    assert!(both.iter().any(|r| near(r.0, cx)), "the other: {both:?}");
}

#[cfg(feature = "software-renderer")]
mod pixels {
    use super::*;
    use rinch_dom::image_cache::DecodedImage;
    use rinch_dom::paint::skia_painter::TinySkiaPainter;
    use rinch_dom::paint::{
        MAX_SOFTWARE_DAMAGE_RECTS, compute_damage_with_max_rects, paint_document_damage,
    };

    fn paint(d: &mut RinchDocument, p: &mut TinySkiaPainter) {
        let mut cx: parley::LayoutContext<peniko::Brush> = parley::LayoutContext::new();
        rinch_dom::paint::paint_document(&d.tree, p, 1.0, (VW, VH), &mut d.font_cx, &mut cx);
    }

    fn full(d: &mut RinchDocument) -> Vec<u8> {
        let mut p = TinySkiaPainter::new(VW as u32, VH as u32);
        p.fill_white();
        paint(d, &mut p);
        p.pixels().to_vec()
    }

    /// The bounds of the pixels that are red.
    fn red(px: &[u8]) -> Option<[usize; 4]> {
        let mut r: Option<[usize; 4]> = None;
        for (i, p) in px.as_chunks::<4>().0.iter().enumerate() {
            if p[0] > 200 && p[1] < 40 && p[2] < 40 {
                let (x, y) = (i % VW as usize, i / VW as usize);
                let b = r.get_or_insert([x, y, x + 1, y + 1]);
                *b = [b[0].min(x), b[1].min(y), b[2].max(x + 1), b[3].max(y + 1)];
            }
        }
        r
    }

    /// The first frame of `html`, painted whole.
    fn shown(html: &str) -> (RinchDocument, TinySkiaPainter) {
        let mut d = doc(html);
        let mut p = TinySkiaPainter::new(VW as u32, VH as u32);
        p.fill_white();
        paint(&mut d, &mut p);
        d.tree.consume_paint_dirty();
        (d, p)
    }

    /// One frame drawn over the last as the software shell does, a pass per
    /// damage rect; it is the full frame, and the damage is not the whole
    /// window.
    fn step(d: &mut RinchDocument, p: &mut TinySkiaPainter, what: &str) -> Option<[usize; 4]> {
        let (w, h) = (VW as f64, VH as f64);
        let damage = compute_damage_with_max_rects(&d.tree, 1.0, w, h, MAX_SOFTWARE_DAMAGE_RECTS);
        d.tree.consume_paint_dirty();
        assert!(!damage.is_full(), "{what}: the whole frame");
        for r in damage.rects() {
            let [x, y, w, h] = [r.x0, r.y0, r.width(), r.height()].map(|v| v as u32);
            p.clear_rect_white(x, y, w, h);
        }
        let mut cx: parley::LayoutContext<peniko::Brush> = parley::LayoutContext::new();
        paint_document_damage(&d.tree, p, 1.0, (VW, VH), &mut d.font_cx, &mut cx, &damage);
        let px = p.pixels().to_vec();
        assert!(px == full(d), "{what}: a partial frame unlike the full one");
        red(&px)
    }

    /// Set, moved, transitioned and cleared: drawn where the box is, the old
    /// place cleared.
    #[test]
    fn a_move_is_painted_and_its_damage_reaches_both_places() {
        let (mut d, mut p) = shown(&format!(
            "<p style='margin: 40px'>text <b id=b style='{B}'></b> more</p>"
        ));
        let still = red(p.pixels()).expect("painted");
        let by =
            |x: usize, y: usize| Some([still[0] + x, still[1] + y, still[2] + x, still[3] + y]);
        for (style, want) in [
            ("position: relative; left: 90px; top: 60px", by(90, 60)),
            ("position: relative; left: 200px; top: 100px", by(200, 100)),
            ("position: relative", by(0, 0)),
            ("position: relative; left: 90px", by(90, 0)),
            ("", by(0, 0)),
        ] {
            set(&mut d, "#b", &format!("{B}; {style}"));
            assert_eq!(step(&mut d, &mut p, style), want, "{style}");
        }
        d.set_animation_clock_ms(Some(1000.0));
        let run = "position: relative; transition: left 100ms linear; left";
        set(&mut d, "#b", &format!("{B}; {run}: 0px"));
        step(&mut d, &mut p, "at rest");
        set(&mut d, "#b", &format!("{B}; {run}: 100px"));
        d.tick_transitions();
        d.resolve_layout(VW, VH);
        step(&mut d, &mut p, "the start");
        d.advance_animation_clock_ms(50.0);
        d.tick_transitions();
        d.resolve_layout(VW, VH);
        assert_eq!(step(&mut d, &mut p, "half way"), by(50, 0));
        d.advance_animation_clock_ms(150.0);
        d.tick_transitions();
        d.resolve_layout(VW, VH);
        assert_eq!(step(&mut d, &mut p, "the end"), by(100, 0));
    }

    /// What is behind the moved box repaints while the box's paragraph is
    /// outside the damage: the box is drawn again over it.
    #[test]
    fn a_partial_frame_away_from_its_paragraph_keeps_the_box() {
        let (mut d, mut p) = shown(&format!(
            "<div id=bg style='position: absolute; top: 90px; width: 300px; height: 80px'></div><p style='margin: 0'>text <b id=b style='{B}; position: relative; top: 100px'></b></p>"
        ));
        let drawn = red(p.pixels());
        assert!(drawn.is_some_and(|r| r[1] >= 100), "{drawn:?}");
        let bg = "position: absolute; top: 90px; width: 300px; height: 80px; background: silver";
        set(&mut d, "#bg", bg);
        assert_eq!(step(&mut d, &mut p, "behind it"), drawn);
    }

    /// It is a positioned box: over a later block's background.
    #[test]
    fn a_later_blocks_background_is_under_the_moved_box() {
        for top in [35, 100] {
            let mut d = doc(&format!(
                "<p style='margin: 0'>text <b id=b style='{B}; position: relative; top: {top}px'></b></p><p style='margin: 0; height: 200px; background: blue'></p>"
            ));
            let [x, y] = at(&d, "#b").map(|v| v.round() as usize);
            assert_eq!(red(&full(&mut d)), Some([x, y, x + 20, y + 20]), "{top}");
        }
    }

    /// A blue box, then `red`, taken back over it by the inline element round it.
    fn overlapping(blue: &str, red: &str) -> String {
        format!(
            "<p style='margin: 20px; font-size: 0'><b id=a style='{B}; background: blue; {blue}'></b><i style='margin-left: -20px'>{red}</i></p>"
        )
    }

    /// Whatever makes an atomic inline an entry of the sequence, it is painted
    /// from there: the later of two is on top, and a static one that is no
    /// stacking context is under both. An inline element is ordered as the
    /// atomic ones are.
    #[test]
    fn every_layered_atomic_inline_is_painted_in_tree_order() {
        const LAYERS: [&str; 8] = [
            "position: relative",
            "position: sticky; top: 0",
            "transform: rotate(0deg)",
            "opacity: 0.99",
            "filter: brightness(1)",
            "backdrop-filter: brightness(1)",
            "mask-image: linear-gradient(red, red)",
            // A `z-index` does nothing to a static box, in a layer or not.
            "opacity: 0.99; z-index: -1",
        ];
        let all = Some([20, 20, 40, 40]);
        for later in LAYERS {
            for earlier in LAYERS {
                let html = overlapping(earlier, &format!("<b style='{B}; {later}'></b>"));
                assert_eq!(red(&full(&mut doc(&html))), all, "{later} after {earlier}");
            }
            let html = overlapping(later, &format!("<b style='{B}; z-index: 1'></b>"));
            assert_eq!(red(&full(&mut doc(&html))), None, "in flow after {later}");
            // A `transform` does not apply to an inline element, and a mask on
            // one covers its own box, which has no height here.
            let html = overlapping(
                "position: relative",
                &format!("<span style='{later}'><b style='{B}'></b></span>"),
            );
            let want = all.filter(|_| !later.starts_with("transform"));
            if !later.starts_with("mask") {
                assert_eq!(red(&full(&mut doc(&html))), want, "in a span, {later}");
            }
        }
    }

    /// A box in an inline element that is a layer, on a line without text:
    /// the first one, and one after a line of text.
    #[test]
    fn a_box_alone_on_its_line_is_painted_in_a_span_that_is_a_layer() {
        for layer in [
            "position: relative",
            "position: sticky; top: 0",
            "opacity: 0.99",
        ] {
            for before in ["", "text<br>"] {
                let mut d = doc(&format!(
                    "<p style='margin: 0'>{before}<span style='{layer}'><b id=b style='{B}'></b></span></p>"
                ));
                let [x, y] = at(&d, "#b").map(|v| v.round() as usize);
                let want = Some([x, y, x + 20, y + 20]);
                assert_eq!(red(&full(&mut d)), want, "{layer} after {before:?}");
            }
        }
    }

    /// It is painted once: with its entry, not with its line too.
    #[test]
    fn a_translucent_atomic_inline_is_composited_once() {
        for own in ["", "position: relative", "transform: rotate(0deg)"] {
            let mut d = doc(&format!(
                "<p style='margin: 0; font-size: 0'><b style='{B}; opacity: 0.5; {own}'></b></p>"
            ));
            let px = full(&mut d);
            let i = (10 * VW as usize + 10) * 4;
            assert!(
                (126..=129).contains(&px[i + 1]),
                "{own}: {:?}",
                &px[i..i + 4]
            );
        }
    }

    /// Becoming a layer, or ceasing to be one, reorders the box in a partial
    /// frame as in a full one; so does each frame of a transition.
    #[test]
    fn a_change_that_layers_a_box_is_repainted_in_order() {
        let (mut d, mut p) = shown(&overlapping(
            "position: relative",
            &format!("<b id=b style='{B}'></b>"),
        ));
        assert_eq!(red(p.pixels()), None);
        let all = Some([20, 20, 40, 40]);
        for (style, want) in [
            ("opacity: 0.99", all),
            ("", None),
            ("transform: translateY(30px)", Some([20, 50, 40, 70])),
            ("transform: rotate(0deg)", all),
            ("filter: brightness(1)", all),
            ("position: sticky; top: 0", all),
            ("mask-image: linear-gradient(red, red)", all),
            ("", None),
        ] {
            set(&mut d, "#b", &format!("{B}; {style}"));
            assert_eq!(step(&mut d, &mut p, style), want, "{style}");
        }
        d.set_animation_clock_ms(Some(1000.0));
        for (from, to, half) in [
            ("opacity: 1", "opacity: 0.98", all),
            (
                "transform: none",
                "transform: translateY(40px)",
                Some([20, 40, 40, 60]),
            ),
        ] {
            let run = format!("{B}; transition: all 100ms linear");
            set(&mut d, "#b", &format!("{run}; {from}"));
            step(&mut d, &mut p, from);
            set(&mut d, "#b", &format!("{run}; {to}"));
            for (ms, want) in [(0.0, None), (50.0, Some(half)), (150.0, None)] {
                d.advance_animation_clock_ms(ms);
                d.tick_transitions();
                d.resolve_layout(VW, VH);
                let drawn = step(&mut d, &mut p, &format!("{to} at {ms}"));
                assert!(want.is_none_or(|w| w == drawn), "{to} at {ms}: {drawn:?}");
            }
            set(&mut d, "#b", B);
            assert_eq!(step(&mut d, &mut p, "cleared"), None);
        }
    }

    /// Past a `text-overflow` cut its entry draws nothing, though it is moved
    /// back into view.
    #[test]
    fn a_layered_box_past_an_ellipsis_cut_is_hidden() {
        for back in [
            "position: relative; left: -80px",
            "transform: translateX(-80px)",
        ] {
            for (cut, shown) in [("ellipsis", false), ("clip", true)] {
                let mut d = doc(&format!(
                    "<p style='margin: 0; width: 60px; overflow: hidden; white-space: nowrap; text-overflow: {cut}'>some words <b style='{B}; {back}'></b></p>"
                ));
                assert_eq!(red(&full(&mut d)).is_some(), shown, "{back} | {cut}");
            }
        }
    }

    /// The raster a filtered span is drawn through holds the moved box.
    #[test]
    fn a_filtered_span_draws_the_moved_box_whole() {
        for top in [35, 100] {
            let mut d = doc(&format!(
                "<p style='margin: 0'><span style='filter: blur(0.1px)'>x <b id=b style='{B}; position: relative; top: {top}px'></b></span></p>"
            ));
            let [x, y] = at(&d, "#b").map(|v| v.round() as usize);
            assert_eq!(red(&full(&mut d)), Some([x, y, x + 20, y + 20]), "{top}");
        }
    }

    /// Nor only a box on the span's own lines: one moved inside an
    /// `inline-block` of the span, or hung from it.
    #[test]
    fn a_filtered_span_draws_a_box_moved_further_down_in_it() {
        for top in [35, 100] {
            for inner in [
                format!(
                    "<i style='display: inline-block'>y <b id=b style='{B}; position: relative; top: {top}px'></b></i>"
                ),
                format!("<b id=b style='{B}; position: absolute; top: {top}px'></b>"),
            ] {
                let mut d = doc(&format!(
                    "<p style='margin: 0'><span style='filter: blur(0.1px)'>x {inner}</span></p>"
                ));
                let [x, y] = at(&d, "#b").map(|v| v.round() as usize);
                let want = Some([x, y, x + 20, y + 20]);
                assert_eq!(red(&full(&mut d)), want, "{top}: {inner}");
            }
        }
    }

    /// A box in a positioned or stacking-context span is painted once, where
    /// it is, whatever the span is and wherever the box's own offset puts it.
    #[test]
    fn a_box_is_painted_in_any_span_that_is_a_layer() {
        for span in [
            "position: sticky; top: 0",
            "position: sticky; top: 0; z-index: 2",
            "position: relative",
            "position: relative; z-index: 2",
            "opacity: 0.99",
        ] {
            for b in [
                "",
                "position: relative",
                "position: relative; left: 30px; top: 50px",
            ] {
                for inner in ["BOX", "<i>BOX</i>", "<i style='position: sticky'>BOX</i>"] {
                    let inner = inner.replace("BOX", &format!("<b id=b style='{B}; {b}'></b>"));
                    let mut d = doc(&format!(
                        "<p style='margin: 0'>t <span style='{span}'>x {inner}</span> y</p>"
                    ));
                    let [x, y] = at(&d, "#b").map(|v| v.round() as usize);
                    let want = Some([x, y, x + 20, y + 20]);
                    assert_eq!(red(&full(&mut d)), want, "{span} | {inner}");
                }
            }
        }
    }

    /// A drag snapshot of the paragraph draws the box too: with its line where
    /// the snapshot holds no sequence, though a span split round a block, a
    /// stacking context with no box, is between the two.
    #[test]
    fn a_snapshot_of_its_paragraph_draws_the_box() {
        let spans = ["", "opacity: 0.99", "position: relative; z-index: 1"];
        for (span, own) in spans.into_iter().flat_map(|s| {
            [
                "position: relative",
                "opacity: 0.99",
                "transform: rotate(0deg)",
            ]
            .map(|own| (s, own))
        }) {
            for block in ["", "<div>k</div>"] {
                let mut d = doc(&format!(
                    "<div id=p>t <span style='{span}'>x <b id=b style='{B}; {own}'></b>{block}</span></div>"
                ));
                let p = id(&d, "#p").0;
                let mut px = TinySkiaPainter::new(VW as u32, VH as u32);
                px.fill_white();
                let mut cx: parley::LayoutContext<peniko::Brush> = parley::LayoutContext::new();
                rinch_dom::paint::paint_subtree(&d.tree, &mut px, p, 1.0, &mut d.font_cx, &mut cx);
                let r = red(px.pixels()).map(|r| [r[2] - r[0], r[3] - r[1]]);
                assert_eq!(r, Some([20, 20]), "{span} | {own} | {block}");
            }
        }
    }

    /// The box's old place is where it was painted, whatever became of its
    /// paragraph's content origin, its line or its paragraph since.
    #[test]
    fn a_box_leaves_no_ghost_when_its_content_origin_changes() {
        let p = "margin: 0; width: 200px; padding: 30px 0 0 40px; border: 5px solid blue";
        let moved = format!("{B}; position: relative; left: 230px; top: 120px");
        for (what, sel, style) in [
            ("the box hidden", "#b", format!("{moved}; display: none")),
            ("the box unmoved", "#b", B.to_string()),
            (
                "the box out of flow",
                "#b",
                format!("{moved}; position: absolute"),
            ),
            ("its paragraph hidden", "#p", format!("{p}; display: none")),
            ("no padding", "#p", format!("{p}; padding: 0")),
            (
                "another padding",
                "#p",
                format!("{p}; padding: 10px 0 0 20px"),
            ),
            ("no border", "#p", format!("{p}; border: none")),
            ("a flex container", "#p", format!("{p}; display: flex")),
            ("a block beside it", "#k", "display: block".to_string()),
        ] {
            let (mut d, mut px) = shown(&format!(
                "<p id=p style='{p}'>text <b id=b style='{moved}'></b><i id=k style='display: none'>k</i></p>"
            ));
            let first = red(px.pixels());
            assert!(first.is_some_and(|r| r[0] > 245 && r[1] > 100), "{first:?}");
            let old = d
                .get_attribute(id(&d, sel), "style")
                .expect("each is styled");
            set(&mut d, sel, &style);
            step(&mut d, &mut px, what);
            set(&mut d, sel, &old);
            assert_eq!(step(&mut d, &mut px, &format!("{what}, undone")), first);
        }
    }

    /// The same border box, its padding and border traded: the lines are
    /// kept and no `layout` changes.
    #[test]
    fn a_padding_change_that_keeps_every_layout_repaints_the_box() {
        let p = "margin: 0; width: 200px; height: 80px; box-sizing: border-box";
        let b = format!("{B}; position: relative; left: 230px; top: 120px");
        let (mut d, mut px) = shown(&format!(
            "<p id=p style='{p}; padding: 30px 20px 0 20px'>text <b id=b style='{b}'></b></p>"
        ));
        let r = red(px.pixels()).expect("painted");
        set(&mut d, "#p", &format!("{p}; padding: 10px 30px 0 10px"));
        let want = Some([r[0] - 10, r[1] - 20, r[2] - 10, r[3] - 20]);
        assert_eq!(step(&mut d, &mut px, "traded"), want);
    }

    /// A read-only selection's tint over the image is painted with it.
    #[test]
    fn a_selected_images_tint_follows_it() {
        let mut d = doc(
            "<p id=p style='margin: 0'>aa<img id=b src=r.png style='width: 20px; height: 20px; position: relative; left: 60px; top: 40px'>bb</p>",
        );
        d.tree.image_cache.insert_decoded(
            "r.png".to_string(),
            DecodedImage::new([255, 0, 0, 255].repeat(400), 20, 20),
        );
        let none = full(&mut d);
        let p = id(&d, "#p").0;
        d.set_read_only_selection(p, &[(0, 4)]);
        d.resolve_layout(VW, VH);
        let px = full(&mut d);
        let [x, y] = at(&d, "#b").map(|v| v as usize);
        let changed = |x: usize, y: usize| {
            let i = (y * VW as usize + x) * 4;
            px[i..i + 4] != none[i..i + 4]
        };
        assert!(changed(x + 10, y + 10), "over the image");
        assert!(changed(x + 10, 5), "its column on the line");
        assert!(!changed(x + 10 - 60, 5), "not where it would have been");
        assert!(!changed(x + 10, y + 25), "nor below it");
    }
}
