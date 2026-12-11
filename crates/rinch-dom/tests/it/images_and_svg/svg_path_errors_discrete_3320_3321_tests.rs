//! A path with a syntax error is drawn up to the error (#3321), and a `d`
//! transition between paths that cannot interpolate changes the path at
//! once, delay or not (#3320).
//!
//! The documents are `svg_3308_support`'s: one `<svg viewBox="0 0 100
//! 100">` drawn 100x100 at the origin, a user unit a pixel.

use rinch_core::dom::{DomContent, DomTree};
use rinch_dom::RinchDocument;
use rinch_dom::transition::types::TransitionProperty;

use super::svg_3308_support::{E, G, T0, doc, probes, start, tiny_skia};

/// `id`'s computed `d`, as the computed style's JSON spells it (#3333).
fn d_of(d: &RinchDocument, id: &str) -> String {
    let node = d.query_selector(id).expect(id);
    let style = serde_json::to_value(&d.tree.get(node.0).unwrap().computed_style).unwrap();
    style["d"]
        .as_str()
        .expect("an SVG element has a d")
        .to_owned()
}

fn running(d: &RinchDocument, id: &str, prop: TransitionProperty) -> bool {
    let node = d.query_selector(id).expect(id);
    d.tree
        .animations
        .active_transitions
        .get(&node.0)
        .is_some_and(|t| t.contains_key(&prop))
}

/// A bar 20 wide followed by an error: the bar is drawn. `#b`'s error is in
/// the middle of a command (an `L` with one number), `#c`'s is its first
/// character, so nothing is.
#[test]
fn a_path_is_drawn_up_to_its_syntax_error() {
    let mut d = doc(
        "",
        r#"<path id="a" d="M0 0 H20 V50 H0 Z M60 0 oops" fill="green"/>
           <path id="b" d="M0 50 H20 V100 H0 Z L 5" fill="green"/>
           <path id="c" d="oops M50 0 H100 V100 H50 Z" fill="green"/>"#,
    );
    assert_eq!(d_of(&d, "#a"), r#"path("M 0 0 H 20 V 50 H 0 Z M 60 0")"#);
    assert_eq!(d_of(&d, "#b"), r#"path("M 0 50 H 20 V 100 H 0 Z")"#);
    assert_eq!(d_of(&d, "#c"), r#"path("")"#);
    probes(
        "the valid prefixes",
        &*tiny_skia(&mut d),
        &[(10, 25, G), (10, 75, G), (25, 50, E), (75, 50, E)],
    );
}

const BAR_20: &str = r#"path("M0 0 H20 V100 H0 Z")"#;
const BAR_80_L: &str = r#"path("M0 0 L80 0 L80 100 L0 100 Z")"#;

/// `H`/`V` against `L`: no interpolation, so no transition, and the delay
/// holds nothing back: 10ms in, the new path is drawn.
#[test]
fn a_delayed_d_transition_that_cannot_interpolate_switches_at_once() {
    let mut d = doc(
        &format!(
            "#p {{ d: {BAR_20}; transition: d 200ms linear 100ms }} \
             #p.on {{ d: {BAR_80_L} }}"
        ),
        r#"<path id="p" fill="green"/>"#,
    );
    let p = d.query_selector("#p").unwrap();
    d.set_attribute(p, "class", "on");
    d.resolve_layout(100.0, 100.0);
    assert!(!running(&d, "#p", TransitionProperty::D));
    d.set_animation_clock_ms(Some(T0 + 10.0));
    rinch_dom::transition::tick_transitions(&mut d.tree, T0 + 10.0);
    assert_eq!(d_of(&d, "#p"), r#"path("M 0 0 L 80 0 L 80 100 L 0 100 Z")"#);
    probes(
        "the new path, in the delay",
        &*tiny_skia(&mut d),
        &[(45, 50, G), (75, 50, G), (85, 50, E)],
    );
}

/// A running `d` transition (20 → 80 wide, same commands) retargeted half-way
/// to a path of other commands: the current path cannot interpolate with
/// it, so the transition is cancelled and the new path stands.
#[test]
fn a_running_d_transition_retargeted_to_another_structure_is_cancelled() {
    let mut d = doc(
        &format!(
            "#p {{ d: {BAR_20}; transition: d 200ms linear }} \
             #p.on {{ d: path(\"M0 0 H80 V100 H0 Z\") }} \
             #p.alt {{ d: path(\"M0 0 L60 0 L60 100 L0 100 Z\") }}"
        ),
        r#"<path id="p" fill="green"/>"#,
    );
    let (p, start) = start(&mut d, "#p", "on", TransitionProperty::D);
    d.set_animation_clock_ms(Some(start + 100.0));
    rinch_dom::transition::tick_transitions(&mut d.tree, start + 100.0);
    assert_eq!(d_of(&d, "#p"), r#"path("M 0 0 H 50 V 100 H 0 Z")"#);

    d.set_attribute(p, "class", "alt");
    d.resolve_layout(100.0, 100.0);
    assert!(!running(&d, "#p", TransitionProperty::D));
    assert_eq!(d_of(&d, "#p"), r#"path("M 0 0 L 60 0 L 60 100 L 0 100 Z")"#);
    probes(
        "the new path at once",
        &*tiny_skia(&mut d),
        &[(55, 50, G), (65, 50, E)],
    );
}
