//! An animated `color` or `font-size` goes through the cascade (#777, #787),
//! and a CSS animation's clock starts at the first frame that renders its
//! element (#768).
//!
//! A transition or animation used to write its sample into the node's own
//! `ComputedStyle` only. Stylo had already resolved the node's `em` lengths
//! and every descendant's inherited `color` / `font-size` against the
//! *unanimated* value, so a `transition: color` on a button whose label is a
//! child span snapped the label to the end colour, and an animated
//! `font-size` moved neither the node's own `em` width nor its children's
//! text.
//!
//! # The oracle
//!
//! Chrome 157, headless (`--dump-dom`): every animation paused, then seeked
//! with `currentTime`, then `getComputedStyle` read.
//!
//! | case | at 500ms of 1000ms linear |
//! |---|---|
//! | `.p { color: rgb(0,0,0); transition: color }` → `rgb(200,100,0)`, child `<span>` | parent and span `rgb(100, 50, 0)` (250ms: `rgb(50, 25, 0)`) |
//! | `font-size: 16px; width: 6em; animation: f` with `from { font-size: 32px } to { font-size: 48px }` | `40px`, width `240px`; child span `40px`; child `width: 2em` → `80px` |
//! | `font-size: 16px; width: 6em; transition: font-size` → `32px` | `24px`, width `144px`; child span `24px`; child `width: 2em` → `48px` |
//!
//! #768 is the Web Animations rule rather than a measurement: a CSS
//! animation is *pending* until the first frame its element is rendered in,
//! and its start time is that frame's, so the first frame shows it at t = 0.

use rinch_core::dom::{DomContent, DomTree, NodeId};
use rinch_dom::RinchDocument;
use rinch_dom::computed_style::BackgroundValue;
use rinch_dom::transition::TransitionProperty as P;

const T0: f64 = 1_000_000.0;

type Rgb = (u8, u8, u8);

fn colour_of(doc: &RinchDocument, id: NodeId) -> Rgb {
    let c = doc
        .tree
        .get(id.0)
        .unwrap()
        .computed_style
        .color
        .expect("a cascaded element has a colour")
        .to_rgba8();
    (c.r, c.g, c.b)
}

fn font_size_of(doc: &RinchDocument, id: NodeId) -> f32 {
    doc.tree.get(id.0).unwrap().computed_style.font_size
}

fn width_of(doc: &RinchDocument, id: NodeId) -> f32 {
    doc.tree.get(id.0).unwrap().layout.width
}

/// One frame as the shell runs it: the ticks, then the layout.
fn frame(doc: &mut RinchDocument, at_ms: f64) {
    doc.set_animation_clock_ms(Some(at_ms));
    doc.tick_transitions();
    doc.tick_animations();
    doc.resolve_layout(800.0, 600.0);
}

fn new_doc(css: &str) -> RinchDocument {
    let mut doc = RinchDocument::new();
    doc.set_animation_clock_ms(Some(T0));
    doc.load_css(&format!(
        "html, body {{ margin: 0; }} body {{ font-size: 16px; line-height: 20px; }} {css}"
    ));
    doc
}

fn child(doc: &mut RinchDocument, parent: NodeId, tag: &str, class: &str, text: &str) -> NodeId {
    let el = doc.create_element(tag);
    if !class.is_empty() {
        doc.set_attribute(el, "class", class);
    }
    let t = doc.create_text(text);
    doc.append_child(el, t);
    doc.append_child(parent, el);
    el
}

// ---------------------------------------------------------------------------
// #777 — a colour transition reaches the children that inherit it
// ---------------------------------------------------------------------------

fn colour_transition() -> (RinchDocument, NodeId, NodeId) {
    let mut doc = new_doc(
        ".p { color: rgb(0, 0, 0); transition: color 1000ms linear; }
         .p.on { color: rgb(200, 100, 0); }",
    );
    let body = doc.body();
    let p = doc.create_element("button");
    doc.set_attribute(p, "class", "p");
    doc.append_child(body, p);
    let label = child(&mut doc, p, "span", "", "label");
    doc.resolve_layout(800.0, 600.0);
    doc.tree.animations.transitions_enabled = true;
    doc.resolve_layout(800.0, 600.0);
    assert_eq!(
        colour_of(&doc, label),
        (0, 0, 0),
        "positive control: start colour"
    );

    doc.set_attribute(p, "class", "p on");
    frame(&mut doc, T0);
    assert!(
        doc.tree.animations.active_transitions.contains_key(&p.0),
        "positive control: the class change starts a colour transition"
    );
    (doc, p, label)
}

/// The frame the transition starts in already shows the child at the start
/// colour — not one frame of the end colour first.
#[test]
fn a_child_inherits_the_start_colour_on_the_frame_a_transition_starts() {
    let (doc, p, label) = colour_transition();
    assert_eq!(colour_of(&doc, p), (0, 0, 0));
    assert_eq!(colour_of(&doc, label), (0, 0, 0));
}

#[test]
fn a_child_inherits_the_animated_colour_of_a_transition() {
    let (mut doc, p, label) = colour_transition();
    frame(&mut doc, T0 + 250.0);
    assert_eq!(colour_of(&doc, p), (50, 25, 0));
    assert_eq!(
        colour_of(&doc, label),
        (50, 25, 0),
        "Chrome: rgb(50, 25, 0)"
    );
    frame(&mut doc, T0 + 500.0);
    assert_eq!(colour_of(&doc, p), (100, 50, 0));
    assert_eq!(
        colour_of(&doc, label),
        (100, 50, 0),
        "Chrome: rgb(100, 50, 0)"
    );
}

/// The end of the run hands the child the cascaded end colour, and nothing
/// is left overriding the cascade.
#[test]
fn a_child_lands_on_the_end_colour_when_the_transition_ends() {
    let (mut doc, p, label) = colour_transition();
    frame(&mut doc, T0 + 500.0);
    frame(&mut doc, T0 + 1500.0);
    assert!(
        !doc.tree.animations.active_transitions.contains_key(&p.0),
        "{:?}",
        doc.tree.animations.active_transitions.get(&p.0)
    );
    assert_eq!(colour_of(&doc, p), (200, 100, 0));
    assert_eq!(colour_of(&doc, label), (200, 100, 0));
}

/// A colour *animation* is inherited the same way.
#[test]
fn a_child_inherits_the_animated_colour_of_an_animation() {
    let mut doc = new_doc(
        ".a { color: rgb(0, 0, 0); animation: c 1000ms linear; }
         @keyframes c { from { color: rgb(0, 0, 0); } to { color: rgb(200, 100, 0); } }",
    );
    let body = doc.body();
    let a = doc.create_element("div");
    doc.set_attribute(a, "class", "a");
    doc.append_child(body, a);
    let label = child(&mut doc, a, "span", "", "label");
    doc.resolve_layout(800.0, 600.0);
    assert!(
        doc.tree.animations.active_animations.contains_key(&a.0),
        "positive control"
    );
    frame(&mut doc, T0 + 500.0);
    assert_eq!(colour_of(&doc, a), (100, 50, 0));
    assert_eq!(colour_of(&doc, label), (100, 50, 0));
}

// ---------------------------------------------------------------------------
// #787 — an animated font-size reaches the node's own `em` and its children
// ---------------------------------------------------------------------------

fn font_size_animation() -> (RinchDocument, NodeId, NodeId, NodeId) {
    let mut doc = new_doc(
        ".tb { font-size: 16px; line-height: 1; width: 6em; animation: f 1000ms linear; }
         .w2 { display: block; width: 2em; }
         @keyframes f { from { font-size: 32px; } to { font-size: 48px; } }",
    );
    let body = doc.body();
    let tb = doc.create_element("div");
    doc.set_attribute(tb, "class", "tb");
    doc.append_child(body, tb);
    let span = child(&mut doc, tb, "span", "", "x");
    let w2 = child(&mut doc, tb, "span", "w2", "y");
    doc.resolve_layout(800.0, 600.0);
    assert!(
        doc.tree.animations.active_animations.contains_key(&tb.0),
        "positive control"
    );
    (doc, tb, span, w2)
}

#[test]
fn an_animated_font_size_resolves_the_nodes_own_em_width() {
    let (mut doc, tb, _, _) = font_size_animation();
    // The first frame: the `from` stop, 32px, and 6em of it.
    assert_eq!(font_size_of(&doc, tb), 32.0);
    assert_eq!(width_of(&doc, tb), 192.0, "6em of the animated 32px");
    frame(&mut doc, T0 + 500.0);
    assert_eq!(font_size_of(&doc, tb), 40.0);
    assert_eq!(width_of(&doc, tb), 240.0, "Chrome: 240px");
}

#[test]
fn an_animated_font_size_is_inherited() {
    let (mut doc, _, span, w2) = font_size_animation();
    frame(&mut doc, T0 + 500.0);
    assert_eq!(font_size_of(&doc, span), 40.0, "Chrome: 40px");
    assert_eq!(font_size_of(&doc, w2), 40.0);
    assert_eq!(width_of(&doc, w2), 80.0, "Chrome: 2em of 40px = 80px");
}

#[test]
fn a_font_size_transition_reaches_em_and_children() {
    let mut doc = new_doc(
        ".ft { font-size: 16px; line-height: 1; width: 6em; transition: font-size 1000ms linear; }
         .ft.on { font-size: 32px; }
         .w2 { display: block; width: 2em; }",
    );
    let body = doc.body();
    let ft = doc.create_element("div");
    doc.set_attribute(ft, "class", "ft");
    doc.append_child(body, ft);
    let span = child(&mut doc, ft, "span", "", "x");
    let w2 = child(&mut doc, ft, "span", "w2", "y");
    doc.resolve_layout(800.0, 600.0);
    doc.tree.animations.transitions_enabled = true;
    doc.resolve_layout(800.0, 600.0);

    doc.set_attribute(ft, "class", "ft on");
    frame(&mut doc, T0);
    assert!(
        doc.tree.animations.active_transitions.contains_key(&ft.0),
        "positive control"
    );
    // The start frame keeps the before-change size everywhere.
    assert_eq!(width_of(&doc, ft), 96.0);
    assert_eq!(font_size_of(&doc, span), 16.0);

    frame(&mut doc, T0 + 500.0);
    assert_eq!(font_size_of(&doc, ft), 24.0);
    assert_eq!(width_of(&doc, ft), 144.0, "Chrome: 144px");
    assert_eq!(font_size_of(&doc, span), 24.0, "Chrome: 24px");
    assert_eq!(width_of(&doc, w2), 48.0, "Chrome: 48px");

    frame(&mut doc, T0 + 1500.0);
    assert_eq!(width_of(&doc, ft), 192.0);
    assert_eq!(font_size_of(&doc, span), 32.0);
    assert_eq!(width_of(&doc, w2), 64.0);
}

// ---------------------------------------------------------------------------
// #768 — the clock starts at the first frame that renders the element
// ---------------------------------------------------------------------------

#[test]
fn an_animation_starts_at_the_first_frame_that_renders_its_element() {
    let mut doc = new_doc(
        ".g { height: 10px; animation: g 1000ms linear; }
         @keyframes g { from { width: 100px; } to { width: 200px; } }",
    );
    doc.resolve_layout(800.0, 600.0);
    let body = doc.body();
    let g = doc.create_element("div");
    doc.set_attribute(g, "class", "g");
    doc.append_child(body, g);
    // The component goes on building for 300ms before the frame that shows
    // the element.
    doc.set_animation_clock_ms(Some(T0 + 300.0));
    doc.resolve_layout(800.0, 600.0);
    assert!(
        doc.tree.animations.active_animations.contains_key(&g.0),
        "positive control"
    );
    assert_eq!(width_of(&doc, g), 100.0, "the first frame shows t = 0");

    frame(&mut doc, T0 + 300.0 + 500.0);
    assert_eq!(width_of(&doc, g), 150.0, "500ms after the first frame");
}

/// A percentage `letter-spacing` resolves against the animated `font-size`
/// (#1363), as Chrome resolves it against the current size each frame.
#[test]
fn a_percentage_letter_spacing_tracks_an_animated_font_size() {
    let mut doc = new_doc(
        ".ls { font-size: 16px; letter-spacing: 50%; animation: f 1000ms linear; }
         @keyframes f { from { font-size: 32px; } to { font-size: 48px; } }",
    );
    let body = doc.body();
    let ls = child(&mut doc, body, "div", "ls", "abc");
    doc.resolve_layout(800.0, 600.0);
    frame(&mut doc, T0 + 500.0);
    let cs = &doc.tree.get(ls.0).unwrap().computed_style;
    assert_eq!(cs.font_size, 40.0);
    assert_eq!(cs.letter_spacing, 20.0, "50% of the animated 40px");
}

// A child's own transitions under a value from above that is on its way
// (#3984). Chrome 159, headless, sampled on every `requestAnimationFrame`.

/// `.p` in transition to `.p.on`, with a child `.c` of `child_css`; the child
/// after a frame every 10 ms up to `until`, with the transitions it started:
/// property and target.
struct Under {
    doc: RinchDocument,
    parent: NodeId,
    child: NodeId,
    at: f64,
    seen: Vec<(P, f64)>,
    started: Vec<String>,
}

impl Under {
    fn new(css: &str) -> Self {
        let mut doc = new_doc(css);
        let body = doc.body();
        let parent = child(&mut doc, body, "div", "p", "");
        let c = child(&mut doc, parent, "div", "c", "text");
        doc.resolve_layout(800.0, 600.0);
        doc.resolve_layout(800.0, 600.0);
        Self {
            doc,
            parent,
            child: c,
            at: 0.0,
            seen: Vec::new(),
            started: Vec::new(),
        }
    }

    fn set(&mut self, id: NodeId, class: &str) {
        self.doc.set_attribute(id, "class", class);
        self.doc.resolve_layout(800.0, 600.0);
        self.note();
    }

    /// [`Self::set`] in the next frame: after its ticks, as an app's own
    /// frame has it.
    fn set_in_next_frame(&mut self, id: NodeId, class: &str) {
        self.at += 10.0;
        self.doc.set_animation_clock_ms(Some(T0 + self.at));
        self.doc.tick_transitions();
        self.doc.tick_animations();
        self.set(id, class);
    }

    fn note(&mut self) {
        let running = self
            .doc
            .tree
            .animations
            .active_transitions
            .get(&self.child.0);
        let mut now: Vec<(P, f64, String)> = running
            .into_iter()
            .flatten()
            .map(|(p, t)| (*p, t.start_time_ms, format!("{p:?} to {:?}", t.to)))
            .collect();
        now.sort_by(|a, b| a.2.cmp(&b.2));
        for (p, start, to) in &now {
            if !self.seen.contains(&(*p, *start)) {
                self.started.push(to.clone());
            }
        }
        self.seen = now.into_iter().map(|(p, start, _)| (p, start)).collect();
    }

    fn run_to(&mut self, until: f64) {
        while self.at < until {
            self.at += 10.0;
            frame(&mut self.doc, T0 + self.at);
            self.note();
        }
    }

    fn style(&self) -> &rinch_dom::computed_style::ComputedStyle {
        &self.doc.tree.get(self.child.0).unwrap().computed_style
    }

    fn border_red(&self) -> u8 {
        let c = self.style().border_top_color.expect("a border colour");
        c.to_rgba8().r
    }
}

const COLOUR: &str = ".p { color: rgb(0,0,0); transition: color 1s linear; } \
                      .p.on { color: rgb(200,0,0); }";
const SIZE: &str = ".p { font-size: 10px; transition: font-size 1s linear; } \
                    .p.on { font-size: 30px; }";

/// It heads for the value the parent's transition ends at, once, from the
/// first frame the parent has moved in; it used to turn to each frame's sample
/// and get there a second late, on another curve. Turned round half way, it
/// turns once too.
#[test]
fn a_child_transitions_once_to_where_its_parents_transition_ends() {
    let mut t = Under::new(&format!("{COLOUR} .c {{ transition: color 1s linear; }}"));
    t.set(t.parent, "p on");
    assert!(t.started.is_empty(), "the parent has not moved yet");
    t.run_to(510.0);
    assert_eq!(t.started.len(), 1, "{:?}", t.started);
    assert_eq!(colour_of(&t.doc, t.parent), (102, 0, 0));
    assert_eq!(colour_of(&t.doc, t.child).0, 100, "a frame behind");
    t.set_in_next_frame(t.parent, "p");
    assert_eq!(
        t.started.len(),
        2,
        "turned with the parent: {:?}",
        t.started
    );
    t.run_to(800.0);
    assert_eq!(t.started.len(), 2, "{:?}", t.started);
    assert!(colour_of(&t.doc, t.child).0 < 100, "on its way back");
    t.run_to(3000.0);
    assert_eq!(colour_of(&t.doc, t.child), (0, 0, 0));
}

/// An `em` length and a `currentcolor` follow where the node's own `font-size`
/// and `color` go, not the parent's samples. A `currentcolor` is the same
/// value whatever the colour, so its property starts nothing.
#[test]
fn what_a_child_works_out_from_an_inherited_value_goes_to_its_end() {
    let mut t = Under::new(&format!(
        "{SIZE} .c {{ width: 10em; transition: all 1s linear; }}"
    ));
    t.set(t.parent, "p on");
    t.run_to(3000.0);
    let started = [
        "FontSize to Float(30.0)",
        "Width to Dimension(Length(300.0))",
    ];
    assert_eq!(t.started, started);
    assert_eq!(width_of(&t.doc, t.child), 300.0);

    let mut t = Under::new(&format!(
        "{COLOUR} .c {{ border: 1px solid; transition: border-color 1s linear; }}"
    ));
    t.set(t.parent, "p on");
    t.run_to(500.0);
    assert_eq!(t.border_red(), 100, "with the parent");
    t.run_to(3000.0);
    assert!(t.started.is_empty(), "{:?}", t.started);
    assert_eq!(t.border_red(), 200);
}

/// A child whose own rules change under an *animated* parent transitions what
/// they changed, and nothing that only the parent's sample moved.
#[test]
fn a_childs_own_change_under_an_animation_starts_only_itself() {
    let mut t = Under::new(
        "@keyframes k { from { color: rgb(0,0,0); font-size: 10px; } \
                        to { color: rgb(200,0,0); font-size: 30px; } } \
         .p { color: rgb(0,0,0); font-size: 10px; } .p.on { animation: k 1s linear; } \
         .c { border: 1px solid; width: 10em; transition: all 1s linear; } \
         .c.own { opacity: 0.5; }",
    );
    t.set(t.parent, "p on");
    t.run_to(490.0);
    // In the pass of a sample.
    t.set_in_next_frame(t.child, "c own");
    assert_eq!(t.started, ["Opacity to Float(0.5)"]);
    t.run_to(700.0);
    assert_eq!(t.started.len(), 1, "{:?}", t.started);
    assert_eq!(t.border_red(), 140, "with the animation");
    assert_eq!(width_of(&t.doc, t.child), 242.0, "10em and its borders");
}

/// A border that goes back to `currentcolor` while the parent's colour moves
/// goes to where that is on each frame, and is there when it is over. It went
/// to the colour of the frame it turned in, and jumped at its end. Chrome 159:
/// 114, 142 and 183 at these times.
#[test]
fn a_border_on_its_way_to_currentcolor_follows_the_colour() {
    let above = [
        COLOUR,
        "@keyframes k { from { color: rgb(0,0,0); } to { color: rgb(200,0,0); } } \
         .p.on { animation: k 1s linear; }",
    ];
    for css in above {
        let mut t = Under::new(&format!(
            "{css} .c {{ border: 1px solid; transition: border-color 300ms linear; }} \
             .c.own {{ border-color: rgb(100,0,0); }}"
        ));
        t.set(t.parent, "p on");
        t.run_to(290.0);
        t.set_in_next_frame(t.child, "c own");
        t.run_to(600.0);
        assert_eq!(t.border_red(), 100);
        t.set_in_next_frame(t.child, "c");
        let mut seen = Vec::new();
        for at in [700.0, 800.0, 900.0, 910.0] {
            t.run_to(at);
            seen.push(t.border_red());
        }
        // `100 + (colour - 100) * progress`.
        assert_eq!(seen, [112, 138, 177, 182], "{css}");
        assert_eq!(t.started.len(), 8, "{:?}", t.started);
    }
}

/// Under animations that fill, a child is half way to its own colour and size,
/// or back to the inherited ones, when its parent changes in something else.
/// The `currentcolor` border and the `em` width go on beside the colour and
/// the size they come from, and start nothing anew. They turned to the values
/// of that moment, and stayed there.
#[test]
fn what_follows_a_colour_and_a_size_is_not_turned_half_way() {
    for (from, to, settled) in [("c", "c own", (200, 202.0)), ("c own", "c", (0, 102.0))] {
        let mut t = Under::new(
            "@keyframes k { from { color: rgb(250,0,0); font-size: 30px; } \
                            to { color: rgb(0,0,0); font-size: 10px; } }
             .p { animation: k 100ms linear forwards; } .p.x { letter-spacing: 1px; }
             .c { border: 1px solid; width: 10em; }
             .c.go { transition: all 200ms linear; }
             .c.own { color: rgb(200,100,50); font-size: 20px; }",
        );
        t.set(t.child, from);
        t.run_to(200.0);
        t.set(t.child, &format!("{from} go"));
        t.run_to(300.0);
        t.set(t.child, &format!("{to} go"));
        t.run_to(380.0);
        let started = t.started.len();
        // Between two frames, as an event's own layout is.
        t.doc.set_animation_clock_ms(Some(T0 + 385.0));
        t.set(t.parent, "p x");
        while t.at < 600.0 {
            t.run_to(t.at + 10.0);
            let size = t.style().font_size;
            let is = (t.border_red(), width_of(&t.doc, t.child));
            assert_eq!(is.0, colour_of(&t.doc, t.child).0, "{to} at {}", t.at);
            assert!(
                (is.1 - 2.0 - 10.0 * size).abs() < 0.6,
                "{to}: {is:?}, {size}"
            );
        }
        assert_eq!(t.started.len(), started, "{to}: {:?}", t.started);
        assert_eq!((t.border_red(), width_of(&t.doc, t.child)), settled, "{to}");
    }
}

/// A child whose `font-size` is in `em` follows an animation above it also
/// through another change of its parent, as one that inherits it does (#4017).
/// It took the sample for a change of its own: 32px for 200 ms, then 41.
#[test]
fn an_em_size_goes_on_with_the_animation_above() {
    for css in [
        ".c { font-size: 2em; }",
        ".c { font-size: 200%; }",
        ".p { color: rgb(0,0,0); } .c { color: currentcolor; font-size: 2em; border: 1px solid; }",
    ] {
        let mut t = Under::new(&format!(
            "@keyframes k {{ from {{ color: rgb(0,0,0); font-size: 10px; }} \
                             to {{ color: rgb(200,0,0); font-size: 30px; }} }} \
             .p {{ font-size: 10px; }} .on {{ animation: k 1s linear forwards; }} \
             .x {{ letter-spacing: 1px; }} {css} .c {{ transition: all 200ms linear; }}"
        ));
        t.set(t.parent, "p on");
        t.run_to(290.0);
        t.set_in_next_frame(t.parent, "p on x");
        t.run_to(400.0);
        assert!(
            t.started.iter().all(|s| s.starts_with("LetterSpacing")),
            "{css}: {:?}",
            t.started
        );
        assert_eq!(t.style().font_size, 36.0, "{css}");
        t.run_to(1200.0);
        assert_eq!(t.style().font_size, 60.0, "{css}");
    }
}

/// An animation that starts on a parent half way through its own transition
/// of the property: the child follows it (#4017). It set out for the sample
/// of that frame, crept there for its whole second, and jumped at the end.
#[test]
fn a_child_follows_an_animation_that_covers_its_parents_transition() {
    let mut t = Under::new(&format!(
        "{COLOUR} @keyframes k {{ from {{ color: rgb(0,0,0); }} to {{ color: rgb(200,0,0); }} }} \
         .p.a {{ animation: k 1s linear; }} .c {{ transition: color 1s linear; }}"
    ));
    t.set(t.parent, "p on");
    t.run_to(290.0);
    t.set_in_next_frame(t.parent, "p on a");
    t.run_to(800.0);
    assert_eq!(colour_of(&t.doc, t.child).0, 158, "on its way to 200");
    t.run_to(3000.0);
    assert_eq!(colour_of(&t.doc, t.child), (200, 0, 0));
}

/// A border, an outline, a shadow or a background that names no colour takes
/// the node's own animated one, also with no element inside to inherit it, and
/// keeps it while the animation fills (#4017).
#[test]
fn a_box_without_children_shows_its_own_animated_colour() {
    let mut doc = new_doc(
        "@keyframes k { from { color: rgb(0,0,0); } to { color: rgb(200,0,0); } }
         .c { color: rgb(0,0,0); animation: k 1s linear forwards; }
         .border { border: 1px solid; } .outline { outline: 1px solid; }
         .fill { background-color: currentcolor; } .shadow { box-shadow: 0 0 1px; }",
    );
    let body = doc.body();
    let ids = ["border", "outline", "fill", "shadow"]
        .map(|c| child(&mut doc, body, "div", &format!("c {c}"), "text"));
    doc.resolve_layout(800.0, 600.0);
    for (at, red) in [(500.0, 100), (1_500.0, 200)] {
        frame(&mut doc, T0 + at);
        let [border, outline, fill, shadow] =
            ids.map(|id| &doc.tree.get(id.0).unwrap().computed_style);
        let seen = [
            border.border_top_color,
            outline.outline_color,
            match fill.background {
                BackgroundValue::Color(c) => Some(c),
                _ => None,
            },
            shadow.box_shadow[0].color,
        ];
        assert_eq!(seen.map(|c| c.unwrap().to_rgba8().r), [red; 4], "at {at}");
    }
}
