//! SVG's paint properties through the cascade, transitions and `pathLength`
//! (#3308), on both renderers.
//!
//! A gauge eases its arc with
//! `stroke-dasharray: 100; stroke-dashoffset: 58; transition:
//! stroke-dashoffset 250ms ease-out` on a `pathLength="100"` path. Before
//! #3308 the painter read only the presentation attribute and the `style`
//! attribute's own text: a stylesheet rule did nothing, no transition ran on
//! any SVG property, `pathLength` was ignored, and every stroke change damaged
//! the whole `<svg>` box.
//!
//! Each probe sits well inside or well outside the geometry (at least 2px from
//! an edge), and each is placed where the plausible breakage paints the
//! opposite answer. The software painter runs everywhere; the Vello copies
//! are `#[ignore]`d for hosts without a GPU adapter:
//! `cargo test -p rinch-dom --test it -- svg_stroke_cascade_3308 --ignored`.

use peniko::Brush;
use peniko::kurbo::Point;
use rinch_core::dom::{DomContent, DomTree, NodeId};
use rinch_dom::RinchDocument;
use rinch_dom::paint::painter::Painter;
use rinch_dom::transition::types::TransitionProperty;

const G: [u8; 4] = [0, 128, 0, 255];
const E: [u8; 4] = [0, 0, 0, 0];

/// A 100x100 document holding one `<svg viewBox="0 0 100 100">` at the
/// origin with `markup` inside, under the stylesheet `css`, with transitions
/// on and the clock pinned.
fn doc(css: &str, markup: &str) -> RinchDocument {
    let mut d = RinchDocument::new();
    d.set_animation_clock_ms(Some(1_000_000.0));
    d.load_css(css);
    let body = d.body();
    let host = d.create_element("div");
    d.append_child(body, host);
    d.set_inner_html(
        host,
        &format!(
            "<svg viewBox=\"0 0 100 100\" style=\"position: absolute; left: 0; top: 0; \
             display: block; width: 100px; height: 100px\">{markup}</svg>"
        ),
    );
    d.tree.animations.transitions_enabled = true;
    d.resolve_layout(100.0, 100.0);
    d
}

/// A renderer: paints a 100x100 document and answers each pixel, RGBA.
type Render<'a> = &'a dyn Fn(&mut RinchDocument) -> Box<dyn Fn(u32, u32) -> [u8; 4]>;

fn paint_into(d: &mut RinchDocument, painter: &mut dyn Painter) {
    let mut cx: parley::LayoutContext<Brush> = parley::LayoutContext::new();
    rinch_dom::paint::paint_document(
        &d.tree,
        painter,
        1.0,
        (100.0, 100.0),
        &mut d.font_cx,
        &mut cx,
    );
}

#[cfg(feature = "software-renderer")]
fn tiny_skia(d: &mut RinchDocument) -> Box<dyn Fn(u32, u32) -> [u8; 4]> {
    let mut p = rinch_dom::paint::skia_painter::TinySkiaPainter::new(100, 100);
    paint_into(d, &mut p);
    let data = p.pixels().to_vec();
    Box::new(move |x, y| {
        let i = ((y * 100 + x) * 4) as usize;
        [data[i], data[i + 1], data[i + 2], data[i + 3]]
    })
}

fn vello(
    gpu: &crate::svg_stroke_properties_tests::gpu::Gpu,
    d: &mut RinchDocument,
) -> Box<dyn Fn(u32, u32) -> [u8; 4]> {
    let mut vp = rinch_dom::paint::vello_painter::VelloPainter::new();
    paint_into(d, &mut vp);
    let px = gpu.render(vp.scene());
    Box::new(move |x, y| px[(y * 100 + x) as usize])
}

/// Assert every probe, reporting all that differ.
fn probes(what: &str, pixel: &dyn Fn(u32, u32) -> [u8; 4], want: &[(u32, u32, [u8; 4])]) {
    let wrong: Vec<String> = want
        .iter()
        .filter(|&&(x, y, w)| pixel(x, y) != w)
        .map(|&(x, y, w)| format!("({x},{y}) want {w:?} got {:?}", pixel(x, y)))
        .collect();
    assert!(wrong.is_empty(), "{what}: {wrong:#?}");
}

// ---------------------------------------------------------------------------
// A stylesheet rule's stroke-dashoffset paints, with CSS precedence
// ---------------------------------------------------------------------------

/// Three green lines dashed `50` (dash 0..50, gap 50..100 at offset 0). The
/// rule sets `stroke-dashoffset: 25`, which moves the dash to 0..25 and
/// 75..100.
///
/// - y=20: the rule alone.
/// - y=50: the rule against a presentation attribute of `0`; the rule wins
///   (an attribute is a presentational hint, below every author rule).
/// - y=80: the rule against the `style` attribute's `0`; the `style` wins.
const DASHOFFSET_CSS: &str = ".off { stroke-dashoffset: 25 }";

fn dashoffset_markup() -> String {
    let line = |y: u32, extra: &str| {
        format!(
            r#"<line class="off" x1="0" y1="{y}" x2="100" y2="{y}" stroke="green"
                stroke-width="10" stroke-dasharray="50" {extra}/>"#
        )
    };
    [
        line(20, ""),
        line(50, r#"stroke-dashoffset="0""#),
        line(80, r#"style="stroke-dashoffset: 0""#),
    ]
    .concat()
}

/// Offset 25 at x = 12, 37, 62, 88: dash, gap, gap, dash. Offset 0 (the rule
/// ignored): dash, dash, gap, gap.
fn dashoffset_case(pixel: &dyn Fn(u32, u32) -> [u8; 4]) {
    let at = |y| [(12, y, G), (37, y, E), (62, y, E), (88, y, G)];
    let zero = |y| [(12, y, G), (37, y, G), (62, y, E), (88, y, E)];
    probes("the rule's offset", pixel, &at(20));
    probes("the rule over the presentation attribute", pixel, &at(50));
    probes("the style attribute over the rule", pixel, &zero(80));
}

#[cfg(feature = "software-renderer")]
#[test]
fn a_stylesheet_dashoffset_paints_on_the_software_painter() {
    dashoffset_case(&*tiny_skia(&mut doc(DASHOFFSET_CSS, &dashoffset_markup())));
}

#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_a_stylesheet_dashoffset_paints_on_vello() {
    let gpu = crate::svg_stroke_properties_tests::gpu::Gpu::new();
    dashoffset_case(&*vello(
        &gpu,
        &mut doc(DASHOFFSET_CSS, &dashoffset_markup()),
    ));
}

// ---------------------------------------------------------------------------
// A stroke-dashoffset transition is at its midpoint at half its duration
// ---------------------------------------------------------------------------

/// A 100-long line dashed `100` (dash 100, gap 100). At offset 100 the dash
/// lies before the line's start: nothing paints. At offset 0 the whole line
/// does. Half-way, at offset 50, the left half does.
const TRANSITION_CSS: &str = "
    .arc { stroke-dasharray: 100; stroke-dashoffset: 100;
           transition: stroke-dashoffset 200ms linear }
    .arc.full { stroke-dashoffset: 0 }";
const TRANSITION_MARKUP: &str = r#"<line id="l" class="arc" x1="0" y1="50" x2="100" y2="50"
    stroke="green" stroke-width="10"/>"#;

/// Start the transition: returns the document and the transition's start.
fn started_transition() -> (RinchDocument, NodeId, f64) {
    let mut d = doc(TRANSITION_CSS, TRANSITION_MARKUP);
    let line = d.query_selector("#l").expect("#l");
    d.set_attribute(line, "class", "arc full");
    d.resolve_layout(100.0, 100.0);
    let start = d
        .tree
        .animations
        .active_transitions
        .get(&line.0)
        .and_then(|t| t.get(&TransitionProperty::StrokeDashoffset))
        .expect("the class change should have started a stroke-dashoffset transition")
        .start_time_ms;
    (d, line, start)
}

fn transition_case(render: Render) {
    let (mut d, _, start) = started_transition();
    let empty = [(25, 50, E), (75, 50, E)];
    probes("at the start", &*render(&mut d), &empty);

    rinch_dom::transition::tick_transitions(&mut d.tree, start + 100.0);
    probes(
        "half-way: the left half",
        &*render(&mut d),
        &[(25, 50, G), (45, 50, G), (55, 50, E), (75, 50, E)],
    );

    rinch_dom::transition::tick_transitions(&mut d.tree, start + 200.0);
    probes("at the end", &*render(&mut d), &[(25, 50, G), (75, 50, G)]);
}

#[cfg(feature = "software-renderer")]
#[test]
fn a_dashoffset_transition_is_half_way_at_half_its_duration_on_the_software_painter() {
    transition_case(&tiny_skia);
}

#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_a_dashoffset_transition_is_half_way_at_half_its_duration_on_vello() {
    let gpu = crate::svg_stroke_properties_tests::gpu::Gpu::new();
    transition_case(&|d| vello(&gpu, d));
}

/// The colour of a stroke transitions too, and its width; `@keyframes` reach
/// the same properties. One probe each, half-way.
#[cfg(feature = "software-renderer")]
#[test]
fn stroke_colour_width_and_keyframes_interpolate() {
    let mut d = doc(
        "#c { stroke: rgb(0, 0, 0); stroke-width: 2; transition: stroke 200ms linear, \
              stroke-width 200ms linear }
         #c.on { stroke: rgb(200, 100, 0); stroke-width: 20 }
         @keyframes grow { from { stroke-dashoffset: 100 } to { stroke-dashoffset: 0 } }
         #k { stroke-dasharray: 100; animation: grow 200ms linear }",
        r#"<line id="c" x1="0" y1="20" x2="100" y2="20"/>
           <line id="k" x1="0" y1="80" x2="100" y2="80" stroke="green" stroke-width="10"/>"#,
    );
    let c = d.query_selector("#c").unwrap();
    d.set_attribute(c, "class", "on");
    d.resolve_layout(100.0, 100.0);
    let start =
        d.tree.animations.active_transitions[&c.0][&TransitionProperty::Stroke].start_time_ms;
    rinch_dom::transition::tick_transitions(&mut d.tree, start + 100.0);
    d.set_animation_clock_ms(Some(start + 100.0));
    d.tick_animations();
    let px = tiny_skia(&mut d);
    // Width 11 half-way paints y 14.5..25.5: width 2 would leave y=24 empty,
    // width 20 would paint y=27.
    assert_eq!(
        px(50, 24),
        [100, 50, 0, 255],
        "half-way colour, inside width 11"
    );
    assert_eq!(px(50, 27)[3], 0, "half-way width 11 ends before y=27");
    // The animation at half its duration: the left half of the lower line.
    probes("@keyframes half-way", &*px, &[(25, 80, G), (75, 80, E)]);
}

/// A `<g>`'s transition reaches its shapes, which inherit the animated
/// value, as in a browser (the sample goes through the cascade,
/// `animated_cascade.rs`). Without that the line inherits the group's end
/// colour and offset from the first frame.
#[cfg(feature = "software-renderer")]
#[test]
fn a_groups_transition_is_inherited_by_its_shapes() {
    let mut d = doc(
        "#g { stroke: rgb(0, 0, 0); stroke-dasharray: 100; stroke-dashoffset: 100; \
              transition: stroke 200ms linear, stroke-dashoffset 200ms linear }
         #g.on { stroke: rgb(200, 100, 0); stroke-dashoffset: 0 }",
        r#"<g id="g"><line x1="0" y1="50" x2="100" y2="50" stroke-width="10"/></g>"#,
    );
    let g = d.query_selector("#g").unwrap();
    d.set_attribute(g, "class", "on");
    d.resolve_layout(100.0, 100.0);
    let start =
        d.tree.animations.active_transitions[&g.0][&TransitionProperty::Stroke].start_time_ms;
    rinch_dom::transition::tick_transitions(&mut d.tree, start + 100.0);
    d.set_animation_clock_ms(Some(start + 100.0));
    d.resolve_layout(100.0, 100.0);
    let px = tiny_skia(&mut d);
    // Offset 50 half-way: the dash covers x 0..50.
    assert_eq!(px(25, 50), [100, 50, 0, 255], "the group's half-way colour");
    assert_eq!(px(75, 50)[3], 0, "the group's half-way offset");
}

/// A class change on a `<g>` restyles its shapes: `inherited_svg` is one of
/// the structs whose change re-cascades the children (`child_cascade.rs`).
/// Before #3308 it was not, so a shape kept the group's old stroke.
#[cfg(feature = "software-renderer")]
#[test]
fn a_groups_changed_stroke_reaches_its_shapes() {
    let mut d = doc(
        "#g { stroke: rgb(0, 0, 0) } #g.on { stroke: rgb(0, 128, 0) }",
        r#"<g id="g"><line x1="0" y1="50" x2="100" y2="50" stroke-width="10"/></g>"#,
    );
    let g = d.query_selector("#g").unwrap();
    d.set_attribute(g, "class", "on");
    d.resolve_layout(100.0, 100.0);
    assert_eq!(tiny_skia(&mut d)(50, 50), G);
}

// ---------------------------------------------------------------------------
// pathLength scales the dashes
// ---------------------------------------------------------------------------

/// A circle of radius 40 with `pathLength="100"` dashed `25 75`: a quarter of
/// its path, from its start at 3 o'clock clockwise to 6 o'clock. Without
/// `pathLength` the dash is 25 user units, about 36° of the circle's 251, and
/// the probe at 45° is empty.
const PATH_LENGTH_MARKUP: &str = r#"<circle cx="50" cy="50" r="40" fill="none" stroke="green"
    stroke-width="10" pathLength="100" style="stroke-dasharray: 25 75"/>"#;

fn path_length_case(pixel: &dyn Fn(u32, u32) -> [u8; 4]) {
    probes(
        "a quarter of the circle",
        pixel,
        &[
            (78, 78, G), // 45°
            (22, 78, E), // 135°
            (22, 22, E), // 225°
            (78, 22, E), // 315°
            (88, 56, G), // just past 3 o'clock
            (44, 88, E), // just past 6 o'clock
        ],
    );
}

#[cfg(feature = "software-renderer")]
#[test]
fn path_length_scales_the_dashes_on_the_software_painter() {
    path_length_case(&*tiny_skia(&mut doc("", PATH_LENGTH_MARKUP)));
}

#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_path_length_scales_the_dashes_on_vello() {
    let gpu = crate::svg_stroke_properties_tests::gpu::Gpu::new();
    path_length_case(&*vello(&gpu, &mut doc("", PATH_LENGTH_MARKUP)));
}

// ---------------------------------------------------------------------------
// A transitioning stroke damages its stroke bounds, not its <svg>
// ---------------------------------------------------------------------------

/// A 300x300 page with a 100x100 `<svg>` at (100, 100), viewBox `0 0 100
/// 100`, holding the gauge's arc: a line from x 10 to 90 at y 50, 10 wide,
/// `pathLength="100"`, easing its `stroke-dashoffset` from 100 to 0. Its
/// stroke covers (110, 145)–(190, 155) on the page.
#[cfg(feature = "software-renderer")]
#[test]
fn a_transitioning_stroke_damages_only_its_stroke_bounds() {
    use peniko::kurbo::Rect;
    use rinch_dom::paint::skia_painter::TinySkiaPainter;

    let gauge = |d: &mut RinchDocument| {
        d.set_animation_clock_ms(Some(1_000_000.0));
        d.load_css(
            ".arc { stroke-dasharray: 100; stroke-dashoffset: 100;
                    transition: stroke-dashoffset 250ms ease-out }
             .arc.on { stroke-dashoffset: 42 }",
        );
        let body = d.body();
        let host = d.create_element("div");
        d.append_child(body, host);
        d.set_inner_html(
            host,
            r#"<svg viewBox="0 0 100 100" style="position: absolute; left: 100px;
                top: 100px; display: block; width: 100px; height: 100px">
               <rect x="0" y="0" width="100" height="100" fill="rgb(230, 230, 230)"/>
               <line id="l" class="arc" x1="30" y1="50" x2="70" y2="50" stroke="green"
                 stroke-width="10" pathLength="100"/></svg>"#,
        );
        d.tree.animations.transitions_enabled = true;
        d.resolve_layout(VP.0, VP.1);
    };
    let mut d = RinchDocument::new();
    gauge(&mut d);
    let mut p = TinySkiaPainter::new(VP.0 as u32, VP.1 as u32);
    full_paint(&mut d, &mut p);
    d.tree.consume_paint_dirty();

    let line = d.query_selector("#l").unwrap();
    d.set_attribute(line, "class", "arc on");
    d.resolve_layout(VP.0, VP.1);
    let start = d.tree.animations.active_transitions[&line.0]
        [&TransitionProperty::StrokeDashoffset]
        .start_time_ms;
    // The stroke's ink box, grown by the damage's anti-aliasing margin (4px)
    // and a pixel of snapping.
    let bounds = Rect::new(125.0, 145.0, 175.0, 155.0).inflate(5.0, 5.0);
    for ms in [50.0, 125.0, 200.0, 250.0] {
        d.tree.consume_paint_dirty();
        rinch_dom::transition::tick_transitions(&mut d.tree, start + ms);
        let damage = rinch_dom::paint::compute_damage(&d.tree, 1.0, VP.0 as f64, VP.1 as f64);
        assert!(!damage.is_full(), "{ms}ms: the frame repainted in full");
        assert!(
            !damage.rects().is_empty(),
            "{ms}ms: positive control: damage"
        );
        for r in damage.rects() {
            assert!(
                bounds.contains(r.origin()) && bounds.contains(Point::new(r.x1, r.y1)),
                "{ms}ms: {r:?} reaches past the stroke's bounds {bounds:?} \
                 (the <svg> box is (100, 100)–(200, 200))"
            );
        }

        // The damage is enough: repainting only it gives the full paint.
        repaint_matches_full(&mut d, &mut p, &damage, &format!("{ms}ms"));
    }
}

/// The page the damage tests paint: 300x300, so an `<svg>` can sit inside it.
#[cfg(feature = "software-renderer")]
const VP: (f32, f32) = (300.0, 300.0);

#[cfg(feature = "software-renderer")]
fn full_paint(d: &mut RinchDocument, p: &mut rinch_dom::paint::skia_painter::TinySkiaPainter) {
    p.fill_white();
    let mut cx: parley::LayoutContext<Brush> = parley::LayoutContext::new();
    rinch_dom::paint::paint_document(&d.tree, p, 1.0, VP, &mut d.font_cx, &mut cx);
}

/// Repaint only `damage` over `p` (last frame's pixels) and assert it gives
/// what a full paint gives: no stale pixel outside the damage.
#[cfg(feature = "software-renderer")]
fn repaint_matches_full(
    d: &mut RinchDocument,
    p: &mut rinch_dom::paint::skia_painter::TinySkiaPainter,
    damage: &rinch_dom::paint::DamageRegion,
    what: &str,
) {
    use peniko::Fill;
    use peniko::kurbo::{Affine, Rect};
    use rinch_dom::paint::painter::PaintShape;
    let rects = damage.rects().to_vec();
    for r in &rects {
        let r = r.intersect(Rect::new(0.0, 0.0, VP.0 as f64, VP.1 as f64));
        p.clear_rect_white(
            r.x0 as u32,
            r.y0 as u32,
            r.width().ceil() as u32,
            r.height().ceil() as u32,
        );
    }
    rinch_dom::paint::set_dirty_rects(Some(&rects));
    for r in &rects {
        p.push_clip(Fill::NonZero, Affine::IDENTITY, &PaintShape::Rect(*r));
        let mut cx: parley::LayoutContext<Brush> = parley::LayoutContext::new();
        rinch_dom::paint::paint_document(&d.tree, p, 1.0, VP, &mut d.font_cx, &mut cx);
        p.pop_layer();
    }
    rinch_dom::paint::set_dirty_region(None);
    let mut q = rinch_dom::paint::skia_painter::TinySkiaPainter::new(VP.0 as u32, VP.1 as u32);
    full_paint(d, &mut q);
    assert!(
        p.pixels() == q.pixels(),
        "{what}: the partial paint differs from the full one"
    );
}

/// A shape's recorded ink follows changes around it: its `<g>`'s transform,
/// the `<svg>`'s `viewBox`, a sibling it shares a group with. Each step
/// repaints only its damage and must match a full paint. Before the record
/// was renewed per `<svg>` (#3308 review), the shape kept the ink it was
/// last painted with *itself*, and the step after a group or viewBox change
/// left its old pixels behind; and a removed shape was cleared by its
/// group's ink from before the shape moved.
#[cfg(feature = "software-renderer")]
#[test]
fn svg_damage_follows_group_viewbox_and_removal() {
    use rinch_dom::paint::skia_painter::TinySkiaPainter;
    let mut d = RinchDocument::new();
    let body = d.body();
    let host = d.create_element("div");
    d.append_child(body, host);
    d.set_inner_html(
        host,
        r#"<svg id="s" viewBox="0 0 100 100" style="position: absolute; left: 100px;
            top: 100px; display: block; width: 100px; height: 100px">
           <g id="g"><circle id="c" cx="20" cy="20" r="10" fill="red"/>
             <circle id="k" cx="20" cy="70" r="8" fill="blue"/></g></svg>"#,
    );
    d.resolve_layout(VP.0, VP.1);
    let mut p = TinySkiaPainter::new(VP.0 as u32, VP.1 as u32);
    full_paint(&mut d, &mut p);
    d.tree.consume_paint_dirty();
    let id = |d: &RinchDocument, sel: &str| d.query_selector(sel).unwrap();
    type Step<'a> = (&'a str, &'a dyn Fn(&mut RinchDocument));
    let steps: [Step; 6] = [
        ("move the group", &|d| {
            let g = id(d, "#g");
            d.set_attribute(g, "transform", "translate(50, 0)");
        }),
        ("shrink the circle", &|d| {
            let c = id(d, "#c");
            d.set_attribute(c, "r", "5");
        }),
        ("change the viewBox", &|d| {
            let s = id(d, "#s");
            // Content stays inside the box: what a viewBox scales past it paints
            // unclipped, which no damage of the box covers (#1990).
            d.set_attribute(s, "viewBox", "0 0 200 200");
        }),
        ("move the circle", &|d| {
            let c = id(d, "#c");
            d.set_attribute(c, "cx", "10");
        }),
        ("move the other circle", &|d| {
            let k = id(d, "#k");
            d.set_attribute(k, "cx", "5");
        }),
        ("remove the other circle", &|d| {
            let k = id(d, "#k");
            d.remove_node(k);
        }),
    ];
    for (what, step) in steps {
        step(&mut d);
        d.resolve_layout(VP.0, VP.1);
        let damage = rinch_dom::paint::compute_damage(&d.tree, 1.0, VP.0 as f64, VP.1 as f64);
        assert!(!damage.is_full(), "{what}: the frame repainted in full");
        repaint_matches_full(&mut d, &mut p, &damage, what);
        d.tree.consume_paint_dirty();
    }
}

/// An easing that overshoots below 0 gives a `<g>`'s shapes a negative
/// `stroke-width` sample, which the cascade would reject as text: it is
/// clamped to 0, as CSS clamps it. Before, the sample was dropped and the
/// shape took the group's end width.
#[cfg(feature = "software-renderer")]
#[test]
fn an_overshooting_group_stroke_width_clamps_at_zero() {
    let mut d = doc(
        "#g { stroke: green; stroke-width: 0; \
              transition: stroke-width 1000ms cubic-bezier(0.5, -2, 0.5, 1) }
         #g.on { stroke-width: 20 }",
        r#"<g id="g"><line x1="0" y1="50" x2="100" y2="50"/></g>"#,
    );
    let g = d.query_selector("#g").unwrap();
    d.set_attribute(g, "class", "on");
    d.resolve_layout(100.0, 100.0);
    let start =
        d.tree.animations.active_transitions[&g.0][&TransitionProperty::StrokeWidth].start_time_ms;
    rinch_dom::transition::tick_transitions(&mut d.tree, start + 150.0);
    d.set_animation_clock_ms(Some(start + 150.0));
    d.resolve_layout(100.0, 100.0);
    // The easing is below 0 here: the line draws nothing (width 0), where
    // the dropped sample left it 20 wide.
    assert_eq!(
        tiny_skia(&mut d)(50, 50)[3],
        0,
        "the clamped width paints nothing"
    );
}
