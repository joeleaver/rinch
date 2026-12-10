//! SVG's geometry properties through the cascade and transitions (#3308,
//! part 2): `cx`, `cy`, `r`, `rx`, `ry`, `x`, `y`, `d`, and a `<rect>`'s
//! `width` and `height`.
//!
//! Before part 2 the painter read each shape's geometry from its attributes:
//! a stylesheet rule or the `style` attribute did nothing, and no transition
//! or animation moved a shape. Now each is a CSS property, the attribute a
//! presentational hint beneath every rule.
//!
//! Every document is one `<svg viewBox="0 0 100 100">` drawn 100x100 at the
//! origin, so a user unit is a pixel. Each probe sits at least 3px from an
//! edge, where the plausible breakage (the attribute read instead of the
//! property, a value stuck at either end of a transition) paints the other
//! answer. The Vello copy is `#[ignore]`d for hosts without a GPU adapter:
//! `cargo test -p rinch-dom --test it -- svg_geometry_3308 --ignored`.

use peniko::Brush;
use rinch_core::dom::{DomContent, DomTree, NodeId};
use rinch_dom::RinchDocument;
use rinch_dom::paint::painter::Painter;
use rinch_dom::transition::types::TransitionProperty;

const G: [u8; 4] = [0, 128, 0, 255];
const E: [u8; 4] = [0, 0, 0, 0];

/// The clock every document starts at.
const T0: f64 = 1_000_000.0;

/// A 100x100 document holding one `<svg viewBox="0 0 100 100">` at the
/// origin with `markup` inside, under the stylesheet `css`, with transitions
/// on and the clock pinned at [`T0`].
fn doc(css: &str, markup: &str) -> RinchDocument {
    let mut d = RinchDocument::new();
    d.set_animation_clock_ms(Some(T0));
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

/// Set `id`'s class to `class`, resolve, and answer when the transition of
/// `prop` it started began.
fn start(d: &mut RinchDocument, id: &str, class: &str, prop: TransitionProperty) -> (NodeId, f64) {
    let node = d.query_selector(id).expect(id);
    d.set_attribute(node, "class", class);
    d.resolve_layout(100.0, 100.0);
    let start = d
        .tree
        .animations
        .active_transitions
        .get(&node.0)
        .and_then(|t| t.get(&prop))
        .unwrap_or_else(|| panic!("{class:?} should have started a {prop:?} transition"))
        .start_time_ms;
    (node, start)
}

// ---------------------------------------------------------------------------
// The cascade: attribute < rule < `style`; a bad attribute is dropped
// ---------------------------------------------------------------------------

/// Four circles, one per column, each centred at y=50.
///
/// - x=12: `r="10"` and the rule's `r: 6px`: the rule wins, so (12, 41) is
///   outside it (9 from the centre).
/// - x=37: `r="6"` and the `style` attribute's `r: 10px` over the rule's
///   `r: 6px`: the `style` wins, so (37, 41) is inside.
/// - x=62: `r="-4"`, a value `r` cannot take, dropped: the initial `0`
///   draws nothing.
/// - x=0: `cx="abc"` is dropped and the circle's other attributes still
///   apply: it is drawn at the initial `cx: 0`.
/// - x=88: `cx="50%"` of the 100-wide viewBox would put it at 50; its
///   `cx: 88px` comes from the `style` attribute over the hint.
#[cfg(feature = "software-renderer")]
const CASCADE_CSS: &str = ".small { r: 6px }";
#[cfg(feature = "software-renderer")]
const CASCADE_MARKUP: &str = r#"
    <circle class="small" cx="12" cy="50" r="10" fill="green"/>
    <circle class="small" cx="37" cy="50" r="6" style="r: 10px" fill="green"/>
    <circle cx="62" cy="50" r="-4" fill="green"/>
    <circle cx="abc" cy="50" r="4" fill="green"/>
    <circle cx="50%" cy="50" r="5" style="cx: 88px" fill="green"/>"#;

#[cfg(feature = "software-renderer")]
fn cascade_case(pixel: &dyn Fn(u32, u32) -> [u8; 4]) {
    probes(
        "the rule over the presentation attribute",
        pixel,
        &[(12, 50, G), (12, 41, E)],
    );
    probes("the style attribute over the rule", pixel, &[(37, 41, G)]);
    probes(
        "an invalid attribute is dropped",
        pixel,
        &[(62, 50, E), (60, 48, E), (2, 50, G), (2, 40, E)],
    );
    probes(
        "a percentage hint, then the style attribute",
        pixel,
        &[(88, 50, G), (50, 50, E)],
    );
}

#[cfg(feature = "software-renderer")]
#[test]
fn geometry_cascades_with_css_precedence_on_the_software_painter() {
    cascade_case(&*tiny_skia(&mut doc(CASCADE_CSS, CASCADE_MARKUP)));
}

/// A `<rect>`'s `x`, `y`, `width` and `height` from a rule, and a percentage
/// `rx` of the viewBox: the rect covers 20..80 x 30..70 with corners of
/// radius 10 (so (22, 32), 2px in from the corner, is outside it).
#[cfg(feature = "software-renderer")]
#[test]
fn a_rects_position_and_size_come_from_a_rule() {
    let mut d = doc(
        "#r { x: 20px; y: 30px; width: 60px; height: 40px }",
        r#"<rect id="r" x="0" y="0" width="10" height="10" rx="10%" fill="green"/>"#,
    );
    probes(
        "the rule's rect",
        &*tiny_skia(&mut d),
        &[
            (50, 50, G),
            (78, 68, E),
            (5, 5, E),
            (22, 32, E),
            (30, 33, G),
            (77, 50, G),
        ],
    );
}

/// Percentages are of the viewBox, which here is twice as wide as it is
/// tall (`0 0 200 100`, drawn 100x50): `cx` and `rx` are of its width, `cy`
/// of its height, `r` of its normalized diagonal, `sqrt((200² + 100²) / 2)`
/// = 158.1. In pixels (half a user unit each): the circle is at (25, 25)
/// radius 7.9; the ellipse at (75, 25) with radii 10 and 5.
#[cfg(feature = "software-renderer")]
#[test]
fn percentages_are_of_the_viewbox() {
    let mut d = RinchDocument::new();
    d.load_css("");
    let body = d.body();
    let host = d.create_element("div");
    d.append_child(body, host);
    d.set_inner_html(
        host,
        r#"<svg viewBox="0 0 200 100" style="position: absolute; left: 0; top: 0;
            display: block; width: 100px; height: 50px">
           <circle cx="25%" cy="50%" r="10%" fill="green"/>
           <ellipse cx="75%" cy="50%" rx="10%" ry="10" fill="green"/>
           <rect x="0" y="60" width="25%" height="20%" fill="green"/></svg>"#,
    );
    d.resolve_layout(100.0, 100.0);
    probes(
        "the circle",
        &*tiny_skia(&mut d),
        &[
            (25, 25, G),
            (31, 25, G),
            (25, 31, G),
            (35, 25, E),
            (25, 36, E),
        ],
    );
    probes(
        "the ellipse",
        &*tiny_skia(&mut d),
        &[
            (75, 25, G),
            (83, 25, G),
            (75, 28, G),
            (88, 25, E),
            (75, 33, E),
        ],
    );
    // A rect's `width` is of the viewBox's width (200: 50 units, 25px) and
    // its `height` of its height (100: 20 units, 10px); the other axis would
    // make it 12.5px wide and 20px tall.
    probes(
        "the rect",
        &*tiny_skia(&mut d),
        &[(20, 35, G), (27, 35, E), (12, 38, G), (12, 43, E)],
    );
}

/// Every SVG element whose geometry is all initial (a group, a `<line>`,
/// the `<svg>` itself) shares one allocation of it; a shape with its own has
/// its own.
#[test]
fn the_initial_geometry_is_shared() {
    let d = doc(
        "",
        r#"<g id="a"></g><g id="b"><line id="l" x2="5"/></g><circle id="c" r="5"/>"#,
    );
    let geometry = |sel: &str| {
        let id = d.query_selector(sel).expect(sel);
        d.tree.nodes[id.0]
            .computed_style
            .svg_geometry
            .clone()
            .unwrap_or_else(|| panic!("{sel} is an SVG element"))
    };
    let a = geometry("#a");
    for sel in ["#b", "#l", "svg"] {
        assert!(
            std::sync::Arc::ptr_eq(&a, &geometry(sel)),
            "{sel} should share the initial geometry"
        );
    }
    assert!(!std::sync::Arc::ptr_eq(&a, &geometry("#c")));
}

// ---------------------------------------------------------------------------
// Transitions of `r` and `cx`
// ---------------------------------------------------------------------------

/// A circle at (20, 50) radius 10 moving to (60, 50) radius 30 over 200ms:
/// half-way it is at (40, 50) radius 20.
///
/// - (55, 50): 15 from the half-way centre, inside; outside at r stuck at
///   10, and 35 from a centre stuck at 20.
/// - (65, 50): 25 away, outside; inside at r stuck at 30.
/// - (23, 50): 17 away, inside; 37 from a centre stuck at 60.
/// - (40, 70): 28.3 from the half-way centre, outside radius 20; as far
///   from the end's centre (60, 50), inside radius 30.
const MOVE_CSS: &str = "
    #c { cx: 20px; r: 10px; transition: cx 200ms linear, r 200ms linear }
    #c.on { cx: 60px; r: 30px }";
const MOVE_MARKUP: &str = r#"<circle id="c" cy="50" fill="green"/>"#;

fn move_case(render: Render) {
    let mut d = doc(MOVE_CSS, MOVE_MARKUP);
    let (_, start) = start(&mut d, "#c", "on", TransitionProperty::Cx);
    probes(
        "at the start",
        &*render(&mut d),
        &[(20, 50, G), (27, 50, G), (33, 50, E), (55, 50, E)],
    );
    rinch_dom::transition::tick_transitions(&mut d.tree, start + 100.0);
    probes(
        "half-way",
        &*render(&mut d),
        &[(55, 50, G), (65, 50, E), (23, 50, G), (40, 70, E)],
    );
    rinch_dom::transition::tick_transitions(&mut d.tree, start + 200.0);
    probes(
        "at the end",
        &*render(&mut d),
        &[(87, 50, G), (25, 50, E), (40, 70, G)],
    );
}

#[cfg(feature = "software-renderer")]
#[test]
fn r_and_cx_transitions_are_half_way_at_half_their_duration_on_the_software_painter() {
    move_case(&tiny_skia);
}

#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_r_and_cx_transitions_are_half_way_at_half_their_duration_on_vello() {
    let gpu = crate::svg_stroke_properties_tests::gpu::Gpu::new();
    move_case(&|d| vello(&gpu, d));
}

/// A `<rect>`'s `width` is its geometry, not a box's size: a transition of it
/// repaints the rect half-way and runs no layout, from the class change to
/// the end, nor does setting it outright. The rect is `display: block`, which a browser ignores on a shape
/// and under which rinch's Taffy style would take the width (as an inline
/// box's ignores it).
#[cfg(feature = "software-renderer")]
#[test]
fn a_rects_width_transition_paints_and_runs_no_layout() {
    let mut d = doc(
        "#r { display: block; width: 20px; transition: width 200ms linear }
         #r.on { width: 80px }",
        r#"<rect id="r" x="0" y="0" height="100" fill="green"/>"#,
    );
    let computes = d.tree.taffy_computes;
    let taffy_styles = rinch_dom::perf::Counter::TaffyStyleChanges;
    let changes = d.tree.perf.total().get(taffy_styles);
    let (r, start) = start(&mut d, "#r", "on", TransitionProperty::Width);
    // What the frame itself flags, from clean.
    d.tree.nodes[r.0].dirty = rinch_dom::DirtyFlags::empty();
    d.tree.invalidation.dirty_nodes.clear();
    rinch_dom::transition::tick_transitions(&mut d.tree, start + 100.0);
    assert!(
        !d.tree.nodes[r.0]
            .dirty
            .contains(rinch_dom::DirtyFlags::LAYOUT)
            && !d.tree.invalidation.dirty_nodes.contains(&r.0),
        "a frame of a <rect>'s width should only repaint it"
    );
    assert!(
        d.tree.nodes[r.0]
            .dirty
            .contains(rinch_dom::DirtyFlags::PAINT),
        "positive control: the frame repaints the rect"
    );
    d.set_animation_clock_ms(Some(start + 100.0));
    d.resolve_layout(100.0, 100.0);
    probes(
        "half-way: 50 wide",
        &*tiny_skia(&mut d),
        &[(45, 50, G), (55, 50, E)],
    );
    rinch_dom::transition::tick_transitions(&mut d.tree, start + 200.0);
    d.set_animation_clock_ms(Some(start + 200.0));
    d.resolve_layout(100.0, 100.0);
    probes(
        "at the end",
        &*tiny_skia(&mut d),
        &[(75, 50, G), (85, 50, E)],
    );
    // And a width set outright, with no transition: the restyle writes the
    // rect's Taffy style, which must not take it.
    d.set_attribute(r, "style", "width: 90px; transition: none");
    d.resolve_layout(100.0, 100.0);
    probes(
        "set outright",
        &*tiny_skia(&mut d),
        &[(85, 50, G), (95, 50, E)],
    );
    assert_eq!(
        d.tree.taffy_computes, computes,
        "a <rect>'s width is no box size: nothing should have been laid out"
    );
    assert_eq!(
        d.tree.perf.total().get(taffy_styles),
        changes,
        "a <rect>'s width should change no Taffy style"
    );
}

// ---------------------------------------------------------------------------
// @keyframes, and `d`
// ---------------------------------------------------------------------------

/// `@keyframes` moving a circle's `cx` from 20 to 80: half-way it is at 50.
#[cfg(feature = "software-renderer")]
#[test]
fn keyframes_move_a_circle() {
    let mut d = doc(
        "@keyframes slide { from { cx: 20px } to { cx: 80px } }
         #k { animation: slide 200ms linear }",
        r#"<circle id="k" cx="5" cy="50" r="10" fill="green"/>"#,
    );
    d.set_animation_clock_ms(Some(T0 + 100.0));
    d.tick_animations();
    probes(
        "half-way",
        &*tiny_skia(&mut d),
        &[
            (50, 50, G),
            (57, 50, G),
            (25, 50, E),
            (75, 50, E),
            (5, 50, E),
        ],
    );
}

/// A bar 20 wide grows to 80 wide; written with `H` and `V`, relative in
/// the second, so the two have the same commands once made absolute and
/// interpolate number by number: half-way it is 50 wide.
#[cfg(feature = "software-renderer")]
#[test]
fn d_interpolates_between_paths_with_the_same_commands() {
    let mut d = doc(
        r#"#p { d: path("M0 0 H20 V100 H0 Z"); transition: d 200ms linear }
           #p.on { d: path("m0 0 h80 v100 h-80 z") }"#,
        r#"<path id="p" d="M0 0 H5 V5 Z" fill="green"/>"#,
    );
    probes(
        "the rule's path over the attribute's",
        &*tiny_skia(&mut d),
        &[(15, 50, G), (25, 50, E)],
    );
    let (_, start) = start(&mut d, "#p", "on", TransitionProperty::D);
    rinch_dom::transition::tick_transitions(&mut d.tree, start + 100.0);
    probes(
        "half-way: 50 wide",
        &*tiny_skia(&mut d),
        &[(45, 50, G), (55, 50, E)],
    );
}

/// Paths of different commands (`H` against `L`) cannot interpolate: an
/// animation between them switches at 50%, and a transition jumps to the
/// new path at once (no `transition-behavior: allow-discrete`).
#[cfg(feature = "software-renderer")]
#[test]
fn d_switches_between_paths_of_different_commands() {
    let mut d = doc(
        r#"@keyframes swap {
               from { d: path("M0 0 H20 V100 H0 Z") }
               to { d: path("M0 0 L80 0 L80 100 L0 100 Z") } }
           #k { animation: swap 200ms linear }"#,
        r#"<path id="k" fill="green"/>"#,
    );
    d.set_animation_clock_ms(Some(T0 + 80.0));
    d.tick_animations();
    probes(
        "40%: still the first",
        &*tiny_skia(&mut d),
        &[(15, 50, G), (25, 50, E), (45, 50, E)],
    );
    d.set_animation_clock_ms(Some(T0 + 120.0));
    d.tick_animations();
    probes(
        "60%: the second",
        &*tiny_skia(&mut d),
        &[(15, 50, G), (45, 50, G), (75, 50, G), (85, 50, E)],
    );

    let mut d = doc(
        r#"#p { d: path("M0 0 H20 V100 H0 Z"); transition: d 200ms linear }
           #p.on { d: path("M0 0 L80 0 L80 100 L0 100 Z") }"#,
        r#"<path id="p" fill="green"/>"#,
    );
    let p = d.query_selector("#p").unwrap();
    d.set_attribute(p, "class", "on");
    d.resolve_layout(100.0, 100.0);
    d.set_animation_clock_ms(Some(T0 + 40.0));
    rinch_dom::transition::tick_transitions(&mut d.tree, T0 + 40.0);
    probes(
        "a transition jumps at once",
        &*tiny_skia(&mut d),
        &[(45, 50, G), (75, 50, G)],
    );
}

// ---------------------------------------------------------------------------
// Damage: a moving circle repaints only where it was and where it is
// ---------------------------------------------------------------------------

#[cfg(feature = "software-renderer")]
const VP: (f32, f32) = (300.0, 300.0);

#[cfg(feature = "software-renderer")]
fn full_paint(d: &mut RinchDocument, p: &mut rinch_dom::paint::skia_painter::TinySkiaPainter) {
    p.fill_white();
    let mut cx: parley::LayoutContext<Brush> = parley::LayoutContext::new();
    rinch_dom::paint::paint_document(&d.tree, p, 1.0, VP, &mut d.font_cx, &mut cx);
}

/// Repaint `damage` into `p` as the shell's frame does (each rect cleared to
/// white, the paint clipped to the damage) and assert the result is a full
/// paint's, within 1 per channel: the clip's own anti-aliasing rounds an
/// edge's blend a step differently.
#[cfg(feature = "software-renderer")]
fn repaint_matches_full(
    d: &mut RinchDocument,
    p: &mut rinch_dom::paint::skia_painter::TinySkiaPainter,
    damage: &rinch_dom::paint::DamageRegion,
    what: &str,
) {
    use peniko::kurbo::Rect;
    let rects = damage.rects().to_vec();
    for r in &rects {
        let r = r
            .intersect(Rect::new(0.0, 0.0, VP.0 as f64, VP.1 as f64))
            .expand();
        p.clear_rect_white(
            r.x0 as u32,
            r.y0 as u32,
            r.width() as u32,
            r.height() as u32,
        );
    }
    p.push_damage_clip(damage);
    rinch_dom::paint::set_dirty_rects(Some(&rects));
    let mut cx: parley::LayoutContext<Brush> = parley::LayoutContext::new();
    rinch_dom::paint::paint_document(&d.tree, p, 1.0, VP, &mut d.font_cx, &mut cx);
    rinch_dom::paint::set_dirty_region(None);
    p.pop_layer();
    let mut q = rinch_dom::paint::skia_painter::TinySkiaPainter::new(VP.0 as u32, VP.1 as u32);
    full_paint(d, &mut q);
    let bad: Vec<(usize, usize)> = p
        .pixels()
        .chunks(4)
        .zip(q.pixels().chunks(4))
        .enumerate()
        .filter(|(_, (a, b))| a.iter().zip(b.iter()).any(|(x, y)| x.abs_diff(*y) > 1))
        .map(|(i, _)| (i % VP.0 as usize, i / VP.0 as usize))
        .collect();
    assert!(
        bad.is_empty(),
        "{what}: {} pixels of the partial repaint are not the full paint's, first {:?} \
         (damage {rects:?})",
        bad.len(),
        &bad[..bad.len().min(5)]
    );
}

/// A circle of radius 10 moving its `cx` from 20 to 80 in an `<svg>` at
/// (100, 100) with a grey backdrop: each frame damages only the band the
/// circle crosses, between its old and its new ink (y 140..160 in the
/// window, x 110..190), never the whole `<svg>` box, runs no layout, and a
/// repaint of that damage equals a full paint.
#[cfg(feature = "software-renderer")]
#[test]
fn a_moving_circle_damages_only_its_old_and_new_ink() {
    use peniko::kurbo::{Point, Rect};
    use rinch_dom::paint::skia_painter::TinySkiaPainter;

    let mut d = RinchDocument::new();
    d.set_animation_clock_ms(Some(T0));
    d.load_css("#c { cx: 20px; transition: cx 200ms ease-out } #c.on { cx: 80px }");
    let body = d.body();
    let host = d.create_element("div");
    d.append_child(body, host);
    d.set_inner_html(
        host,
        r#"<svg viewBox="0 0 100 100" style="position: absolute; left: 100px;
            top: 100px; display: block; width: 100px; height: 100px">
           <rect x="0" y="0" width="100" height="100" fill="rgb(230, 230, 230)"/>
           <circle id="c" cy="50" r="10" fill="green"/></svg>"#,
    );
    d.tree.animations.transitions_enabled = true;
    d.resolve_layout(VP.0, VP.1);
    let mut p = TinySkiaPainter::new(VP.0 as u32, VP.1 as u32);
    full_paint(&mut d, &mut p);
    d.tree.consume_paint_dirty();
    let computes = d.tree.taffy_computes;

    let c = d.query_selector("#c").unwrap();
    d.set_attribute(c, "class", "on");
    d.resolve_layout(VP.0, VP.1);
    let start = d.tree.animations.active_transitions[&c.0][&TransitionProperty::Cx].start_time_ms;
    // The circle's ink in the window at its current `cx`: the `<svg>` maps
    // a user unit to a pixel from (100, 100).
    let ink = |d: &RinchDocument| {
        let g = d.tree.nodes[c.0]
            .computed_style
            .svg_geometry
            .clone()
            .expect("a circle has SVG geometry");
        let cx = 100.0 + g.cx.resolve(100.0) as f64;
        Rect::new(cx - 10.0, 140.0, cx + 10.0, 160.0)
    };
    for ms in [50.0, 100.0, 150.0, 200.0] {
        d.tree.consume_paint_dirty();
        let old = ink(&d);
        rinch_dom::transition::tick_transitions(&mut d.tree, start + ms);
        let new = ink(&d);
        assert!(
            new.x0 > old.x0,
            "{ms}ms: positive control: the circle moved"
        );
        let damage = rinch_dom::paint::compute_damage(&d.tree, 1.0, VP.0 as f64, VP.1 as f64);
        assert!(!damage.is_full(), "{ms}ms: the frame repainted in full");
        assert!(
            !damage.rects().is_empty(),
            "{ms}ms: positive control: damage"
        );
        // Damage covers an ink with the margin every damage rect gets
        // (anti-aliasing and rounding out), up to 5px here.
        let bounds = old.union(new).inflate(5.0, 5.0);
        for r in damage.rects() {
            assert!(
                bounds.contains(r.origin()) && bounds.contains(Point::new(r.x1, r.y1)),
                "{ms}ms: {r:?} reaches past the old and the new ink {old:?}, {new:?} \
                 (the <svg> box is (100, 100)–(200, 200))"
            );
        }
        repaint_matches_full(&mut d, &mut p, &damage, &format!("{ms}ms"));
    }
    assert_eq!(
        d.tree.taffy_computes, computes,
        "a geometry change should repaint, never lay out"
    );
}
