//! CSS `transform`, `transform-origin` and `transform-box` on SVG content
//! (#3308, part 3), and `opacity` on shapes and groups.
//!
//! Before part 3 the painter read a shape's or a group's `transform`
//! attribute and nothing else: a rule or the `style` attribute did nothing,
//! and no transition or animation turned a shape. Now the attribute is a
//! presentational hint of the CSS property, resolved about
//! `transform-origin` (initially `0 0` on SVG content) against
//! `transform-box` (initially `view-box`).
//!
//! Every document is one `<svg viewBox="0 0 100 100">` drawn 100x100 at the
//! origin (`svg_3308_support`), so a user unit is a pixel. Each probe sits
//! at least 3px from an edge, where the plausible breakage (the attribute
//! read instead of the property, the wrong origin or reference box, a value
//! stuck at either end of a transition) paints the other answer. The Vello
//! copy is `#[ignore]`d for hosts without a GPU adapter:
//! `cargo test -p rinch-dom --test it -- svg_transform_3308 --ignored`.

#[cfg(feature = "software-renderer")]
use rinch_core::dom::{DomContent, DomTree};
#[cfg(feature = "software-renderer")]
use rinch_dom::RinchDocument;
use rinch_dom::transition::types::TransitionProperty;

use super::svg_3308_support::{E, G, Render, doc, probes, start, vello};
#[cfg(feature = "software-renderer")]
use super::svg_3308_support::{T0, VP, full_paint, repaint_matches_full, tiny_skia};

#[cfg(feature = "software-renderer")]
const B: [u8; 4] = [0, 0, 255, 255];

// ---------------------------------------------------------------------------
// The cascade: attribute < rule < `style`, in each grammar
// ---------------------------------------------------------------------------

/// Six 10x10 squares (one 20x4 bar), each moved by its `transform`:
///
/// - y 0..10: `translate(20 0)` and the rule's `translate(60px, 0px)`: the
///   rule wins, at x 60..70.
/// - y 20..30: the attribute, the rule's `translate(40px, …)`, and the
///   `style` attribute's `translate(80px, …)`: the `style` wins.
/// - y 40..50: the attribute alone, in SVG's grammar (unitless, a comma):
///   x 20..30.
/// - y 40..50, x 70: `style="transform: translate(5, 0)"` is no CSS (a
///   length needs a unit there, as in a browser), so the attribute's
///   `translate(10 0)` applies: x 80..90.
/// - the bar: `rotate(90 30 60)`, SVG's turn about a point, from x 30..50,
///   y 60..64 to x 26..30, y 60..80.
/// - y 85..95: a `<g transform="translate(50 0)">` moves its square to x
///   50..60.
#[cfg(feature = "software-renderer")]
#[test]
fn the_attribute_is_a_hint_beneath_rules_and_style() {
    let mut d = doc(
        ".a { transform: translate(60px, 0px) } .b { transform: translate(40px, 0px) }",
        r#"<rect class="a" width="10" height="10" transform="translate(20 0)" fill="green"/>
           <rect class="b" y="20" width="10" height="10" transform="translate(20 0)"
                 style="transform: translate(80px, 0px)" fill="green"/>
           <rect y="40" width="10" height="10" transform="translate(20, 0)" fill="green"/>
           <rect x="70" y="40" width="10" height="10" transform="translate(10 0)"
                 style="transform: translate(5, 0)" fill="green"/>
           <rect x="30" y="60" width="20" height="4" transform="rotate(90 30 60)" fill="green"/>
           <g transform="translate(50 0)">
             <rect y="85" width="10" height="10" fill="green"/>
           </g>"#,
    );
    probes(
        "the cascade",
        &*tiny_skia(&mut d),
        &[
            (65, 5, G),
            (25, 5, E),
            (5, 5, E),
            (85, 25, G),
            (45, 25, E),
            (25, 25, E),
            (25, 45, G),
            (5, 45, E),
            (85, 45, G),
            (76, 45, E),
            (28, 70, G),
            (40, 62, E),
            (55, 90, G),
            (5, 90, E),
        ],
    );
}

// ---------------------------------------------------------------------------
// transform-origin and transform-box
// ---------------------------------------------------------------------------

/// A 20x20 square at (10, 10) under `scale(2)`, in each frame:
///
/// - initially (`transform-origin: 0 0`, `view-box`): about the user
///   space's origin, x 20..60;
/// - `transform-origin: 50% 50%` of the view box: about (50, 50), x -30..10;
/// - `transform-box: fill-box`, origin `50% 50%`: about the square's own
///   centre (20, 20), x 0..40.
#[cfg(feature = "software-renderer")]
#[test]
fn transform_origin_resolves_against_transform_box() {
    let square = |style: &str| {
        format!(
            r#"<rect x="10" y="10" width="20" height="20" fill="green"
                     style="transform: scale(2); {style}"/>"#
        )
    };
    let mut d = doc("", &square(""));
    probes(
        "about the origin, by default",
        &*tiny_skia(&mut d),
        &[(50, 50, G), (22, 22, G), (15, 15, E), (5, 5, E)],
    );
    let mut d = doc("", &square("transform-origin: 50% 50%"));
    probes(
        "about the view box's centre",
        &*tiny_skia(&mut d),
        &[(5, 5, G), (15, 15, E), (50, 50, E)],
    );
    let mut d = doc(
        "",
        &square("transform-box: fill-box; transform-origin: 50% 50%"),
    );
    probes(
        "about its own centre",
        &*tiny_skia(&mut d),
        &[(5, 5, G), (35, 35, G), (50, 50, E)],
    );
}

/// A percentage translate is of the reference box: `translateX(50%)` moves
/// a 20-wide square at x 10 by 50 of the view box, by 10 of its fill box.
/// With a 10-wide stroke its stroke box is 30 wide: `translateX(100%)`
/// moves it 30, its fill to x 50..70 under a stroke over 45..55 and 65..75
/// (by its fill box, 20: fill 40..60, stroke 35..45 and 55..65).
#[cfg(feature = "software-renderer")]
#[test]
fn a_percentage_translate_is_of_the_reference_box() {
    let mut d = doc(
        "#r { transform: translateX(50%) }",
        r#"<rect id="r" x="10" y="10" width="20" height="20" fill="green"/>"#,
    );
    probes(
        "of the view box",
        &*tiny_skia(&mut d),
        &[(70, 20, G), (35, 20, E), (15, 20, E)],
    );
    let mut d = doc(
        "#r { transform: translateX(50%); transform-box: fill-box }",
        r#"<rect id="r" x="10" y="10" width="20" height="20" fill="green"/>"#,
    );
    probes(
        "of the fill box",
        &*tiny_skia(&mut d),
        &[(35, 20, G), (15, 20, E), (70, 20, E)],
    );
    let mut d = doc(
        "#r { transform: translateX(100%); transform-box: stroke-box }",
        r#"<rect id="r" x="20" y="20" width="20" height="20" fill="green"
                 stroke="blue" stroke-width="10"/>"#,
    );
    probes(
        "of the stroke box",
        &*tiny_skia(&mut d),
        &[(60, 30, G), (52, 30, B), (72, 30, B), (40, 30, E)],
    );
}

/// A group's fill box is its children's, each under its own transform: a
/// green bar at x 10..20 and a blue one drawn at 10 but translated to
/// 30..40, turned 180deg about the group's centre (25, 50), swap places.
/// About the view box's centre the green one would be at 80..90; with the
/// blue bar's own transform left out of the box (centre (15, 50)) the green
/// one would stay at 10..20 under the blue.
#[cfg(feature = "software-renderer")]
#[test]
fn a_groups_fill_box_is_its_contents() {
    let mut d = doc(
        "g { transform-box: fill-box; transform-origin: center; transform: rotate(180deg) }",
        r#"<g><rect x="10" y="40" width="10" height="20" fill="green"/>
              <rect x="10" y="40" width="10" height="20" transform="translate(20 0)"
                    fill="blue"/></g>"#,
    );
    probes(
        "turned about its contents' centre",
        &*tiny_skia(&mut d),
        &[(35, 50, G), (15, 50, B), (85, 50, E)],
    );
}

// ---------------------------------------------------------------------------
// Transitions and @keyframes
// ---------------------------------------------------------------------------

/// An 80x4 bar through (50, 50) turning from `rotate(0deg)` to
/// `rotate(90deg)` about its centre: half-way it lies on the diagonal, down
/// to the right (y is down).
const TURN_CSS: &str = "
    #r { transform-box: fill-box; transform-origin: center; transform: rotate(0deg);
         transition: transform 200ms linear }
    #r.on { transform: rotate(90deg) }";
const TURN_MARKUP: &str = r#"<rect id="r" x="10" y="48" width="80" height="4" fill="green"/>"#;

fn turn_case(render: Render) {
    let mut d = doc(TURN_CSS, TURN_MARKUP);
    let (_, start) = start(&mut d, "#r", "on", TransitionProperty::Transform);
    probes(
        "at the start",
        &*render(&mut d),
        &[(85, 50, G), (15, 50, G), (50, 85, E), (78, 78, E)],
    );
    rinch_dom::transition::tick_transitions(&mut d.tree, start + 100.0);
    probes(
        "half-way",
        &*render(&mut d),
        &[(70, 70, G), (30, 30, G), (85, 50, E), (50, 85, E)],
    );
    rinch_dom::transition::tick_transitions(&mut d.tree, start + 200.0);
    probes(
        "at the end",
        &*render(&mut d),
        &[(50, 85, G), (50, 15, G), (85, 50, E), (78, 78, E)],
    );
}

#[cfg(feature = "software-renderer")]
#[test]
fn a_rotate_transition_is_half_way_at_half_its_duration_on_the_software_painter() {
    turn_case(&tiny_skia);
}

#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_a_rotate_transition_is_half_way_at_half_its_duration_on_vello() {
    let gpu = crate::svg_stroke_properties_tests::gpu::Gpu::new();
    turn_case(&|d| vello(&gpu, d));
}

/// `@keyframes` translating a square from x 10 to x 70: half-way it is at
/// 40..60. The animation's value replaces the attribute's whole list, so
/// its `translate(0 30)` moves nothing.
#[cfg(feature = "software-renderer")]
#[test]
fn keyframes_move_a_square() {
    let mut d = doc(
        "@keyframes slide { from { transform: translate(0px, 0px) }
                            to { transform: translate(60px, 0px) } }
         #k { animation: slide 200ms linear }",
        r#"<rect id="k" x="10" y="40" width="20" height="20" transform="translate(0 30)"
                 fill="green"/>"#,
    );
    d.set_animation_clock_ms(Some(T0 + 100.0));
    d.tick_animations();
    probes(
        "half-way",
        &*tiny_skia(&mut d),
        &[(50, 50, G), (20, 50, E), (75, 50, E), (50, 80, E)],
    );
}

// ---------------------------------------------------------------------------
// opacity on shapes and groups
// ---------------------------------------------------------------------------

/// The alpha of `pixel` at (`x`, `y`), within 2 of `want`.
#[cfg(feature = "software-renderer")]
fn alpha(what: &str, pixel: &dyn Fn(u32, u32) -> [u8; 4], (x, y): (u32, u32), want: u8) {
    let got = pixel(x, y)[3];
    assert!(
        got.abs_diff(want) <= 2,
        "{what}: alpha at ({x},{y}) is {got}, want {want}"
    );
}

/// A square's `opacity` from its attribute's `0.2` to a rule's `1`: the
/// attribute is the hint the transition starts from, half-way is `0.6`, and
/// at the end the rule's `1` beats the attribute. A group's from `1` to `0`
/// fades its square with it.
#[cfg(feature = "software-renderer")]
#[test]
fn opacity_transitions_fade_shapes_and_groups() {
    let mut d = doc(
        "#s { transition: opacity 200ms linear } #s.on { opacity: 1 }",
        r#"<rect id="s" x="10" y="10" width="30" height="30" opacity="0.2" fill="green"/>"#,
    );
    alpha("the attribute", &*tiny_skia(&mut d), (25, 25), 51);
    let (_, shape) = start(&mut d, "#s", "on", TransitionProperty::Opacity);
    rinch_dom::transition::tick_transitions(&mut d.tree, shape + 100.0);
    alpha("the shape half-way", &*tiny_skia(&mut d), (25, 25), 153);
    rinch_dom::transition::tick_transitions(&mut d.tree, shape + 200.0);
    alpha("the rule's 1", &*tiny_skia(&mut d), (25, 25), 255);

    let mut d = doc(
        "#g { transition: opacity 200ms linear } #g.on { opacity: 0 }",
        r#"<g id="g"><rect x="50" y="50" width="30" height="30" fill="green"/></g>"#,
    );
    alpha("the group, opaque", &*tiny_skia(&mut d), (65, 65), 255);
    let (_, group) = start(&mut d, "#g", "on", TransitionProperty::Opacity);
    rinch_dom::transition::tick_transitions(&mut d.tree, group + 100.0);
    alpha("the group half-way", &*tiny_skia(&mut d), (65, 65), 128);
    rinch_dom::transition::tick_transitions(&mut d.tree, group + 200.0);
    alpha("the group at the end", &*tiny_skia(&mut d), (65, 65), 0);
}

// ---------------------------------------------------------------------------
// Damage: a transform repaints the old and the new ink, and lays nothing out
// ---------------------------------------------------------------------------

/// A document of `VP` holding an `<svg viewBox="0 0 100 100">` at (100, 100)
/// with a grey backdrop and `markup`, painted once, its paint consumed.
#[cfg(feature = "software-renderer")]
fn placed(
    css: &str,
    markup: &str,
) -> (
    RinchDocument,
    rinch_dom::paint::skia_painter::TinySkiaPainter,
) {
    let mut d = RinchDocument::new();
    d.set_animation_clock_ms(Some(T0));
    d.load_css(css);
    let body = d.body();
    let host = d.create_element("div");
    d.append_child(body, host);
    d.set_inner_html(
        host,
        &format!(
            r#"<svg viewBox="0 0 100 100" style="position: absolute; left: 100px;
                top: 100px; display: block; width: 100px; height: 100px">
               <rect x="0" y="0" width="100" height="100" fill="rgb(230, 230, 230)"/>
               {markup}</svg>"#
        ),
    );
    d.tree.animations.transitions_enabled = true;
    d.resolve_layout(VP.0, VP.1);
    let mut p = rinch_dom::paint::skia_painter::TinySkiaPainter::new(VP.0 as u32, VP.1 as u32);
    full_paint(&mut d, &mut p);
    d.tree.consume_paint_dirty();
    (d, p)
}

/// A 20x20 square at (10, 40) translating 60 to the right: each frame
/// damages only the band it crosses, between its old and its new ink, never
/// the whole `<svg>` box, flags no layout, runs none, and a repaint of the
/// damage equals a full paint.
#[cfg(feature = "software-renderer")]
#[test]
fn a_transform_transition_damages_only_its_old_and_new_ink() {
    use peniko::kurbo::{Point, Rect};

    let (mut d, mut p) = placed(
        "#r { transform: translate(0px, 0px); transition: transform 200ms ease-out }
         #r.on { transform: translate(60px, 0px) }",
        r#"<rect id="r" x="10" y="40" width="20" height="20" fill="green"/>"#,
    );
    let computes = d.tree.taffy_computes;
    let r = d.query_selector("#r").unwrap();
    d.set_attribute(r, "class", "on");
    d.resolve_layout(VP.0, VP.1);
    let start =
        d.tree.animations.active_transitions[&r.0][&TransitionProperty::Transform].start_time_ms;
    // The square's ink in the window: the `<svg>` maps a user unit to a
    // pixel from (100, 100).
    let ink = |d: &RinchDocument| {
        let tx = d.tree.nodes[r.0].computed_style.transform.matrix[4];
        Rect::new(110.0 + tx, 140.0, 130.0 + tx, 160.0)
    };
    for ms in [50.0, 100.0, 150.0, 200.0] {
        d.tree.consume_paint_dirty();
        d.tree.nodes[r.0].dirty = rinch_dom::DirtyFlags::empty();
        d.tree.invalidation.dirty_nodes.clear();
        let old = ink(&d);
        rinch_dom::transition::tick_transitions(&mut d.tree, start + ms);
        let new = ink(&d);
        assert!(
            new.x0 > old.x0,
            "{ms}ms: positive control: the square moved"
        );
        assert!(
            !d.tree.nodes[r.0]
                .dirty
                .contains(rinch_dom::DirtyFlags::LAYOUT)
                && !d.tree.invalidation.dirty_nodes.contains(&r.0),
            "{ms}ms: a frame of a shape's transform should only repaint it"
        );
        let damage = rinch_dom::paint::compute_damage(&d.tree, 1.0, VP.0 as f64, VP.1 as f64);
        assert!(!damage.is_full(), "{ms}ms: the frame repainted in full");
        assert!(
            !damage.rects().is_empty(),
            "{ms}ms: positive control: damage"
        );
        // Damage covers an ink with the margin every damage rect gets.
        let bounds = old.union(new).inflate(5.0, 5.0);
        for rect in damage.rects() {
            assert!(
                bounds.contains(rect.origin()) && bounds.contains(Point::new(rect.x1, rect.y1)),
                "{ms}ms: {rect:?} reaches past the old and the new ink {old:?}, {new:?} \
                 (the <svg> box is (100, 100)–(200, 200))"
            );
        }
        repaint_matches_full(&mut d, &mut p, &damage, &format!("{ms}ms"));
    }
    assert_eq!(
        d.tree.taffy_computes, computes,
        "a transform on SVG content should repaint, never lay out"
    );
}

/// In a group turned 180deg about its fill box's centre, moving one child
/// moves the centre, so the other child moves too though nothing about it
/// changed: the green bar's `x` going from 10 to 0 takes the centre from
/// (25, 50) to (20, 50) and the blue bar from x 10..20 to 0..10, while the
/// green one stays at 30..40. The damage names the group's ink.
#[cfg(feature = "software-renderer")]
#[test]
fn a_child_moving_a_fill_box_group_damages_the_group() {
    let (mut d, mut p) = placed(
        "g { transform-box: fill-box; transform-origin: center; transform: rotate(180deg) }",
        r#"<g><rect id="a" x="10" y="40" width="10" height="20" fill="green"/>
              <rect x="30" y="40" width="10" height="20" fill="blue"/></g>"#,
    );
    let a = d.query_selector("#a").unwrap();
    d.set_attribute(a, "x", "0");
    d.resolve_layout(VP.0, VP.1);
    let damage = rinch_dom::paint::compute_damage(&d.tree, 1.0, VP.0 as f64, VP.1 as f64);
    assert!(!damage.is_full(), "the frame repainted in full");
    assert!(
        damage
            .rects()
            .iter()
            .any(|r| r.x0 <= 101.0 && r.x1 >= 119.0),
        "the blue bar's old and new places (window x 100..120) should be damaged: {:?}",
        damage.rects()
    );
    repaint_matches_full(&mut d, &mut p, &damage, "after the child moved");
    probes(
        "positive control: the blue bar moved",
        &*{
            let mut q =
                rinch_dom::paint::skia_painter::TinySkiaPainter::new(VP.0 as u32, VP.1 as u32);
            full_paint(&mut d, &mut q);
            let data = q.pixels().to_vec();
            Box::new(move |x: u32, y: u32| {
                let i = ((y * VP.0 as u32 + x) * 4) as usize;
                [data[i], data[i + 1], data[i + 2], data[i + 3]]
            }) as Box<dyn Fn(u32, u32) -> [u8; 4]>
        },
        &[(105, 150, B), (135, 150, G)],
    );
}

/// While a `font-size` transition runs, the element's style is cascaded with
/// its samples (#777, #787) and converted again: that style must keep its
/// own `transform-box`. Before (#3323 review), it lost it for the length of
/// the transition, and a bar turned about its own centre jumped to turn
/// about the view box's: from x 18..22, y -10..30 to x 88..92, y 0..40.
#[cfg(feature = "software-renderer")]
#[test]
fn transform_box_holds_while_font_size_transitions() {
    let mut d = doc(
        "#r { transform-box: fill-box; transform-origin: center;
              transform: rotate(90deg); transition: font-size 200ms linear;
              font-size: 10px }
         #r.on { font-size: 20px }",
        r#"<rect id="r" x="0" y="8" width="40" height="4" fill="green"/>"#,
    );
    let at_rest = [(20, 25, G), (20, 5, G), (35, 10, E), (90, 20, E)];
    probes("before", &*tiny_skia(&mut d), &at_rest);
    let (_, t) = start(&mut d, "#r", "on", TransitionProperty::FontSize);
    rinch_dom::transition::tick_transitions(&mut d.tree, t + 100.0);
    // Cascaded again with the half-way sample.
    d.resolve_layout(100.0, 100.0);
    probes("half-way through font-size", &*tiny_skia(&mut d), &at_rest);
}
