//! Dynamic children inside an `<svg>` (issue #3274).
//!
//! A `Vec` or `Option` of nodes, a multi-node `if`/`for`/`match` body, and a
//! component or `rsx!` with control flow at its root all used to reach the
//! `<svg>` inside an HTML `<div style="display:contents">`. SVG does not render
//! a `<div>` — the browser leaves it out, and `rinch-dom`'s SVG painter only
//! descends into `<g>` — so every shape inside was in the DOM and never drawn.
//! Now a list of nodes goes into its parent bare, and a wrapper that must exist
//! is a `<g>` in SVG content and a `display:contents` div in HTML, including
//! the HTML inside a `<foreignObject>`.
//!
//! The paint test renders the real desktop document through the software
//! painter: every shape is a blue square, sampled at its centre.

use rinch::prelude::*;
use rinch_core::dom::DomTree;
use rinch_dom::RinchDocument;
use rinch_dom::paint::skia_painter::TinySkiaPainter;
use std::cell::RefCell;
use std::rc::Rc;

const W: u32 = 200;
const H: u32 = 20;

/// Mount `build` under `<body>` in a real desktop document.
fn mount(
    build: impl FnOnce(&mut RenderScope) -> NodeHandle,
) -> (Rc<RefCell<RinchDocument>>, RenderScope, NodeHandle) {
    let doc = Rc::new(RefCell::new(RinchDocument::new()));
    doc.borrow_mut()
        .load_css("html, body { margin: 0; background: #fff } svg { display: block }");
    let body = doc.borrow().body();
    let mut scope = RenderScope::new(doc.clone(), body);
    let root = build(&mut scope);
    scope.parent().append_child(&root);
    (doc, scope, root)
}

/// The software painter's frame, RGBA rows of `W`.
fn paint(doc: &Rc<RefCell<RinchDocument>>) -> Vec<u8> {
    let mut d = doc.borrow_mut();
    d.resolve_layout(W as f32, H as f32);
    let mut painter = TinySkiaPainter::new(W, H);
    painter.fill_white();
    let mut layout_cx = parley::LayoutContext::new();
    let d = &mut *d;
    rinch_dom::paint::paint_document(
        &d.tree,
        &mut painter,
        1.0,
        (W as f32, H as f32),
        &mut d.font_cx,
        &mut layout_cx,
    );
    painter.take_pixels()
}

/// The squares `0..n` that did not paint blue at their centre.
fn unpainted(px: &[u8], n: u32) -> Vec<u32> {
    (0..n)
        .filter(|j| {
            let (x, y) = (10 * j + 5, 10);
            let i = ((y * W + x) * 4) as usize;
            px[i..i + 3] != [0, 0, 255]
        })
        .collect()
}

/// Every element under `node`, depth first.
fn elements(node: &NodeHandle) -> Vec<NodeHandle> {
    let mut out = Vec::new();
    for c in node.children() {
        if c.node_type() == Some(1) {
            out.push(c.clone());
            out.extend(elements(&c));
        }
    }
    out
}

fn tags(nodes: &[NodeHandle]) -> Vec<String> {
    nodes.iter().filter_map(|n| n.tag_name()).collect()
}

/// Square `j`: `x` from `10j + 1`, 8 wide, `y` 6..14.
fn square(__scope: &mut RenderScope, j: u32) -> NodeHandle {
    let x = (10 * j + 1).to_string();
    rsx! { rect { x: {x.clone()}, y: "6", width: "8", height: "8", fill: "blue" } }
}

/// A component whose `rsx!` has control flow at its root, used directly
/// inside the `<svg>`: its wrapper is made through the caller's scope.
#[derive(Debug)]
struct Pair {
    shown: Signal<bool>,
}

impl Default for Pair {
    fn default() -> Self {
        Self {
            shown: Signal::new(false),
        }
    }
}

impl Component for Pair {
    fn render(&self, __scope: &mut RenderScope, _children: &[NodeHandle]) -> NodeHandle {
        let on = self.shown;
        rsx! {
            if on.get() {
                rect { x: "111", y: "6", width: "8", height: "8", fill: "blue" }
                rect { x: "121", y: "6", width: "8", height: "8", fill: "blue" }
            }
        }
    }
}

/// Squares 0..15, one way of reaching the `<svg>` per pair.
fn chart(scope: &mut RenderScope, on: Signal<bool>, arm: Signal<u32>) -> NodeHandle {
    let __scope = scope;
    let list: Vec<NodeHandle> = (0..2).map(|j| square(__scope, j)).collect();
    let maybe: Option<NodeHandle> = Some(square(__scope, 2));
    let rows = vec![5u32, 7];
    rsx! {
        svg { width: "200", height: "20", viewBox: "0 0 200 20",
            // 0, 1: a Vec of nodes
            {list}
            // 2: an Option of a node
            {maybe}
            // 3, 4: a two-node `if` branch
            if on.get() {
                rect { x: "31", y: "6", width: "8", height: "8", fill: "blue" }
                rect { x: "41", y: "6", width: "8", height: "8", fill: "blue" }
            }
            // 5..9: two-node `for` rows
            for j in rows.clone() {
                rect { key: j, x: {(10 * j + 1).to_string()}, y: "6", width: "8", height: "8", fill: "blue" }
                rect { x: {(10 * j + 11).to_string()}, y: "6", width: "8", height: "8", fill: "blue" }
            }
            // 9, 10: a two-node `match` arm
            match arm.get() {
                0 => {
                    rect { x: "91", y: "6", width: "8", height: "8", fill: "blue" }
                    rect { x: "101", y: "6", width: "8", height: "8", fill: "blue" }
                },
                _ => { rect { x: "91", y: "6", width: "8", height: "8", fill: "red" } },
            }
            // 11, 12: a component with control flow at its root
            Pair { shown: on }
            // 13, 14: an expression that is an `rsx!` with control flow at its root
            {rsx! {
                if on.get() {
                    rect { x: "131", y: "6", width: "8", height: "8", fill: "blue" }
                    rect { x: "141", y: "6", width: "8", height: "8", fill: "blue" }
                }
            }}
        }
    }
}

#[test]
fn every_way_of_putting_shapes_in_an_svg_paints_them_with_no_html_inside() {
    let on = Signal::new(true);
    let arm = Signal::new(0u32);
    let (doc, _scope, svg) = mount(|s| chart(s, on, arm));

    let inside = tags(&elements(&svg));
    assert!(
        !inside.iter().any(|t| t == "div"),
        "no HTML element inside the <svg>: {inside:?}"
    );
    assert_eq!(inside.iter().filter(|t| *t == "rect").count(), 15);
    let bare: Vec<String> = tags(&svg.children()).into_iter().take(3).collect();
    assert_eq!(
        bare,
        ["rect", "rect", "rect"],
        "a Vec and an Option go in bare"
    );

    let px = paint(&doc);
    assert_eq!(unpainted(&px, 15), Vec::<u32>::new());
}

/// A branch rebuilt by its effect, long after the first render, is built in a
/// scope whose parent is the `<svg>` too.
#[test]
fn shapes_rebuilt_by_a_toggle_paint_again() {
    let on = Signal::new(true);
    let arm = Signal::new(0u32);
    let (doc, _scope, svg) = mount(|s| chart(s, on, arm));

    on.set(false);
    arm.set(1);
    assert_eq!(
        unpainted(&paint(&doc), 15),
        [3, 4, 9, 10, 11, 12, 13, 14],
        "positive control: the hidden branches are gone and arm 1 is one red square"
    );

    on.set(true);
    arm.set(0);
    let inside = tags(&elements(&svg));
    assert!(!inside.iter().any(|t| t == "div"), "{inside:?}");
    assert_eq!(unpainted(&paint(&doc), 15), Vec::<u32>::new());
}

/// Inside a `<foreignObject>` the content is HTML again, and so is a wrapper;
/// an `<svg>` nested in it, or in another `<svg>`, is SVG content.
#[test]
fn foreign_object_content_takes_an_html_wrapper_and_nested_svg_a_g() {
    let on = Signal::new(true);
    let (_doc, _scope, root) = mount(|__scope| {
        let items: Vec<NodeHandle> = (0..2).map(|_| rsx! { p { "item" } }).collect();
        rsx! {
            svg { width: "200", height: "20",
                foreignObject { width: "200", height: "20",
                    {items}
                    if on.get() { p { "a" } p { "b" } }
                    svg { width: "10", height: "10",
                        if on.get() { rect { width: "1", height: "1" } rect { width: "1", height: "1" } }
                    }
                }
                svg { width: "10", height: "10",
                    if on.get() { rect { width: "1", height: "1" } rect { width: "1", height: "1" } }
                }
            }
        }
    });

    let fo = &root.children()[0];
    let fo_children = elements(fo);
    let wrappers: Vec<&NodeHandle> = fo_children
        .iter()
        .filter(|n| matches!(n.tag_name().as_deref(), Some("div" | "g")))
        .collect();
    assert_eq!(
        tags(&fo.children()[..2]),
        ["p", "p"],
        "the Vec goes in bare"
    );
    assert_eq!(wrappers.len(), 2, "{:?}", tags(&fo_children));
    assert_eq!(wrappers[0].tag_name().as_deref(), Some("div"));
    assert_eq!(
        wrappers[0].get_attribute("style").as_deref(),
        Some("display:contents")
    );
    assert_eq!(tags(&wrappers[0].children()), ["p", "p"]);
    assert_eq!(wrappers[1].tag_name().as_deref(), Some("g"), "svg in HTML");
    assert_eq!(tags(&wrappers[1].children()), ["rect", "rect"]);

    let nested = elements(&root.children()[1]);
    assert_eq!(tags(&nested), ["g", "rect", "rect"], "svg in svg");
}

thread_local! {
    /// What [`Spy`] was handed, one entry per child: its tag, or `#text`.
    static SEEN: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// A component that records its `children` slice, the way `ContextMenu`
/// reads it: by position.
#[derive(Debug, Default)]
struct Spy;

impl Component for Spy {
    fn render(&self, scope: &mut RenderScope, children: &[NodeHandle]) -> NodeHandle {
        let seen = children
            .iter()
            .map(|c| c.tag_name().unwrap_or_else(|| "#text".into()))
            .collect();
        SEEN.with(|s| *s.borrow_mut() = seen);
        scope.create_element("div")
    }
}

/// A `{vec}` or `{option}` is still **one** of a component's children: a
/// component that splits its children by position (`ContextMenu`'s target is
/// `children[0]`) must get the same slice it always did. Only an element's
/// children go in bare (review of #3274).
#[test]
fn a_list_stays_one_child_of_a_component() {
    let saw = |build: fn(&mut RenderScope) -> NodeHandle| {
        SEEN.with(|s| s.borrow_mut().clear());
        let _ = mount(build);
        SEEN.with(|s| s.borrow().clone())
    };
    let pair = saw(|__scope| {
        let items: Vec<NodeHandle> = vec![rsx! { p {} }, rsx! { p {} }];
        rsx! { Spy { {items.clone()} span {} } }
    });
    assert_eq!(pair, ["div", "span"], "a Vec is one wrapper");
    let none = saw(|__scope| {
        let target: Option<NodeHandle> = None;
        rsx! { Spy { {target.clone()} span {} } }
    });
    assert_eq!(none, ["div", "span"], "None is one empty wrapper");
}
