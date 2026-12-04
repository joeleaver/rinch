//! A node moved inside the document keeps its state where the browser has
//! `moveBefore` (issue #1483).
//!
//! `insertBefore` / `appendChild` of a node that is already in the document is
//! a removal and an insertion: the browser drops the focus inside it (firing
//! `blur` / `focusout` inside the call), reloads an `<iframe>` and resets a
//! scroll position. A keyed `for` reorder is exactly that call, so typing in a
//! list that re-sorted under the user lost the keyboard on the web alone;
//! desktop's focus is the runtime's own state and a move never touched it.
//!
//! `Node.moveBefore` is the DOM's state-preserving move. Measured in plain
//! Chrome 153, on a row holding the focused `<input>`:
//!
//! | call | `activeElement` after | focus events inside the call |
//! |---|---|---|
//! | `insertBefore(row, ref)` / `appendChild(row)` | `BODY` | `blur`, `focusout` |
//! | `moveBefore(row, ref)` / `moveBefore(row, null)` | the same input | none |
//!
//! `WebDocument`'s insertion verbs use it when the method exists and the child
//! and the parent are both connected, in one document; the `NodeHandle` verbs
//! then ask for no focus release (`DomFocus::moves_keeping_focus`). Anything
//! else — a browser without the method, a move into or out of a detached
//! subtree — takes the #1478 path: blur first, then `insertBefore`.
//!
//! **Engines.** Each fixture branches on the *feature*, read from the page
//! (`Element.prototype.moveBefore`), never on an engine name. The "kept"
//! answers are Chrome 153's, measured here; the method is specified to keep
//! the focus, so an engine that has it is held to the same answers, and one
//! that lacks it is held to #1478's (the focus goes, and its listeners hear
//! it). Firefox 157 (CI) has the method and gives Chrome's answers for the
//! focus, the events, the selection and the `<iframe>`; it does **not** keep a
//! moved scroller's offset, which the scroll fixture states.
//!
//! ```text
//! CHROMEDRIVER=/path/to/chromedriver \
//!   cargo test -p rinch-web --target wasm32-unknown-unknown --test it -- focus::move_keeps_focus_1483::
//! ```

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::page_frame::page_test;
use rinch::components::{Modal, Select, SelectOption};
use rinch::prelude::*;
use rinch_core::element::ThemeProviderProps;
use rinch_core::for_each_dom_typed;
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;

use crate::engine;

mod widgets;

fn document() -> web_sys::Document {
    web_sys::window().unwrap().document().unwrap()
}

fn host() -> web_sys::Element {
    // A test that left focus on a control of its own would hand it to the next.
    if let Some(active) = document()
        .active_element()
        .and_then(|el| el.dyn_into::<web_sys::HtmlElement>().ok())
    {
        active.blur().ok();
    }
    install_counters();
    let host = document().create_element("div").unwrap();
    document().body().unwrap().append_child(&host).unwrap();
    host
}

/// Wraps the three DOM calls that can move a node, once per page and before
/// the first mount (the product looks `moveBefore` up once, at its first
/// insertion): `__mb` counts `moveBefore` calls, `__mbThrew` the ones that
/// threw, and `__oldMoves` the `insertBefore` / `appendChild` calls whose
/// child was connected, which is a move made the state-dropping way.
fn install_counters() {
    js_sys::eval(
        "(function () {
            if (window.__mb !== undefined) return;
            window.__mb = 0; window.__mbThrew = 0; window.__oldMoves = 0;
            const mb = Element.prototype.moveBefore;
            if (typeof mb === 'function') {
                Element.prototype.moveBefore = function (n, r) {
                    window.__mb++;
                    try { return mb.call(this, n, r); }
                    catch (e) { window.__mbThrew++; throw e; }
                };
            }
            const ib = Node.prototype.insertBefore;
            Node.prototype.insertBefore = function (n, r) {
                if (n && n.isConnected) window.__oldMoves++;
                return ib.call(this, n, r);
            };
            const ac = Node.prototype.appendChild;
            Node.prototype.appendChild = function (n) {
                if (n && n.isConnected) window.__oldMoves++;
                return ac.call(this, n);
            };
        })()",
    )
    .unwrap();
}

fn counter(name: &str) -> u32 {
    js_sys::eval(&format!("window.{name}"))
        .unwrap()
        .as_f64()
        .unwrap() as u32
}

fn reset_counters() {
    js_sys::eval("window.__mb = 0; window.__mbThrew = 0; window.__oldMoves = 0;").unwrap();
}

/// The focused element's id, or its tag name when it has none (`BODY`).
fn active() -> String {
    document()
        .active_element()
        .map(|el| {
            if el.id().is_empty() {
                el.tag_name()
            } else {
                el.id()
            }
        })
        .unwrap_or_default()
}

fn by_id(id: &str) -> web_sys::HtmlElement {
    document()
        .get_element_by_id(id)
        .unwrap_or_else(|| panic!("no #{id}"))
        .dyn_into()
        .unwrap()
}

/// Whether this browser has the state-preserving move.
fn has_move_before() -> bool {
    js_sys::eval("typeof Element.prototype.moveBefore === 'function'")
        .unwrap()
        .as_bool()
        .unwrap()
}

/// Counts `blur` and `focusout` reaching the document (capture), until dropped.
struct FocusEvents {
    n: Rc<Cell<u32>>,
    cb: Closure<dyn FnMut(web_sys::Event)>,
}

impl FocusEvents {
    fn watch() -> Self {
        let n = Rc::new(Cell::new(0));
        let c = n.clone();
        let cb = Closure::<dyn FnMut(web_sys::Event)>::new(move |_| c.set(c.get() + 1));
        for name in ["blur", "focusout"] {
            document()
                .add_event_listener_with_callback_and_bool(name, cb.as_ref().unchecked_ref(), true)
                .unwrap();
        }
        Self { n, cb }
    }

    fn count(&self) -> u32 {
        self.n.get()
    }
}

impl Drop for FocusEvents {
    fn drop(&mut self) {
        for name in ["blur", "focusout"] {
            document()
                .remove_event_listener_with_callback_and_bool(
                    name,
                    self.cb.as_ref().unchecked_ref(),
                    true,
                )
                .unwrap();
        }
    }
}

fn keydown(el: &web_sys::Element, key: &str) {
    let init = web_sys::KeyboardEventInit::new();
    init.set_bubbles(true);
    init.set_cancelable(true);
    init.set_key(key);
    let ev = web_sys::KeyboardEvent::new_with_keyboard_event_init_dict("keydown", &init).unwrap();
    el.dispatch_event(&ev).unwrap();
}

/// The order of the `[data-row]` elements under `#list_id`.
fn order(list_id: &str) -> String {
    let rows = by_id(list_id).query_selector_all("[data-row]").unwrap();
    (0..rows.length())
        .map(|i| {
            rows.item(i)
                .unwrap()
                .unchecked_into::<web_sys::Element>()
                .get_attribute("data-row")
                .unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(",")
}

/// A keyed `for` reorder, `[1,2,3] → [3,2,1]`, with each row's `<input>`
/// focused in turn. The reconcile leaves one row where it is and moves the
/// other two, so at least two of the three runs move the focused row.
///
/// Red before the fix (Chrome 153): rows 2 and 3 end at `BODY`.
#[page_test]
fn a_keyed_for_reorder_keeps_the_focused_row_focused() {
    let host = host();
    let rows = Signal::new(vec![1u32, 2, 3]);
    let root = rinch_web::mount_into(
        &host,
        ThemeProviderProps::default(),
        move |__scope: &mut RenderScope| {
            rsx! {
                ul { id: "kf-list",
                    for n in rows.get() {
                        li { key: n, data-row: {n.to_string()},
                            input { id: {format!("kf-in-{n}")} }
                        }
                    }
                }
            }
        },
    );
    assert_eq!(order("kf-list"), "1,2,3", "positive control: rendered");
    let mut lost = 0;
    for k in 1..=3u32 {
        rows.set(vec![1, 2, 3]);
        assert_eq!(order("kf-list"), "1,2,3", "positive control: reset");
        let id = format!("kf-in-{k}");
        let input: web_sys::HtmlInputElement = by_id(&id).dyn_into().unwrap();
        input.focus().unwrap();
        assert_eq!(active(), id, "positive control: row {k} focused");
        // A caret that is not at an end, to see the field's own state survive.
        input.set_value("abcdef");
        input.set_selection_range(2, 4).unwrap();
        let events = FocusEvents::watch();
        rows.set(vec![3, 2, 1]);
        assert_eq!(order("kf-list"), "3,2,1", "positive control: reversed");
        if has_move_before() {
            assert_eq!(active(), id, "row {k}: the moved row kept the keyboard");
            assert_eq!(events.count(), 0, "row {k}: and no focus event fired");
            assert_eq!(
                (
                    input.selection_start().unwrap(),
                    input.selection_end().unwrap()
                ),
                (Some(2), Some(4)),
                "row {k}: with its selection"
            );
        } else if active() != id {
            lost += 1;
        }
    }
    if !has_move_before() {
        // Without the method the browser drops the focus of a row it moves.
        assert!(lost >= 2, "no moveBefore: the moved rows lost the focus");
    }
    root.unmount();
    host.remove();
}

/// `page > [wrap > button, other]`, the button focused and owning a live key
/// entry. `left` counts the entry's `on_focus_leave`.
struct Verbs {
    root: rinch_web::RootHandle,
    host: web_sys::Element,
    page: NodeHandle,
    wrap: NodeHandle,
    other: NodeHandle,
    /// A `<div>` of the same document that is attached to nothing.
    detached: NodeHandle,
    left: Rc<Cell<u32>>,
    n: &'static str,
    _keep: rinch_core::DismissHandle,
}

fn verbs(n: &'static str) -> Verbs {
    let host = host();
    let left = Rc::new(Cell::new(0));
    type Slots = (
        NodeHandle,
        NodeHandle,
        NodeHandle,
        NodeHandle,
        rinch_core::DismissHandle,
    );
    let slots: Rc<RefCell<Option<Slots>>> = Default::default();
    let (l, sl) = (left.clone(), slots.clone());
    let root = rinch_web::mount_into(&host, ThemeProviderProps::default(), move |s| {
        let page = s.create_element("div");
        let wrap = s.create_element("div");
        wrap.set_attribute("id", &format!("wrap-{n}"));
        let trigger = s.create_element("button");
        trigger.set_attribute("id", &format!("trigger-{n}"));
        wrap.append_child(&trigger);
        page.append_child(&wrap);
        let other = s.create_element("button");
        other.set_attribute("id", &format!("other-{n}"));
        page.append_child(&other);
        let l = l.clone();
        let keep = rinch_core::push_key_handler(&trigger, |_| false, move || l.set(l.get() + 1));
        let detached = s.create_element("div");
        *sl.borrow_mut() = Some((page.clone(), wrap, other, detached, keep));
        page
    });
    let (page, wrap, other, detached, keep) = slots.borrow_mut().take().unwrap();
    by_id(&format!("trigger-{n}")).focus().unwrap();
    assert_eq!(
        active(),
        format!("trigger-{n}"),
        "positive control: focused"
    );
    Verbs {
        root,
        host,
        page,
        wrap,
        other,
        detached,
        left,
        n,
        _keep: keep,
    }
}

impl Verbs {
    /// After a move inside the document: kept with `moveBefore`, and otherwise
    /// gone with the entry told once (#1478).
    fn assert_after_move(&self, moves: u32) {
        let trigger = format!("trigger-{}", self.n);
        if has_move_before() {
            assert_eq!(active(), trigger, "the moved owner kept the focus");
            assert_eq!(self.left.get(), 0, "and its key entry heard no leave");
        } else {
            assert_ne!(active(), trigger, "no moveBefore: the focus went");
            assert_eq!(self.left.get(), moves, "and the entry heard it");
        }
        // The document is free and nothing is left half done.
        self.other.set_attribute("data-after", "1");
        assert_eq!(
            by_id(&format!("other-{}", self.n))
                .get_attribute("data-after")
                .as_deref(),
            Some("1")
        );
    }

    fn done(self) {
        self.root.unmount();
        self.host.remove();
    }
}

/// The three insertion verbs, each moving the focused owner's parent.
#[page_test]
fn each_insertion_verb_moves_the_focused_owner_with_its_focus() {
    // `append_child`: [wrap, other] -> [other, wrap].
    let f = verbs("ap");
    f.page.append_child(&f.wrap);
    assert_eq!(
        by_id("other-ap").next_element_sibling().unwrap().id(),
        "wrap-ap",
        "it moved to the end"
    );
    f.assert_after_move(1);
    f.done();

    // `insert_after`, then `insert_before` back.
    let f = verbs("ia");
    f.other.insert_after(&f.wrap);
    assert_eq!(
        by_id("other-ia").next_element_sibling().unwrap().id(),
        "wrap-ia"
    );
    f.assert_after_move(1);
    by_id("trigger-ia").focus().unwrap();
    f.page.insert_before(&f.wrap, &f.other);
    assert_eq!(
        by_id("wrap-ia").next_element_sibling().unwrap().id(),
        "other-ia"
    );
    f.assert_after_move(2);
    f.done();
}

/// A move the state-preserving call does not cover: out of the document, into
/// a parent that is in no document. The focus goes as before, with the entry
/// told outside the borrow (#1478), whatever the browser has.
#[page_test]
fn a_move_out_of_the_document_still_releases_the_focus_first() {
    let f = verbs("out");
    f.detached.append_child(&f.wrap);
    assert!(!by_id_opt("trigger-out"), "it left the document");
    assert_ne!(active(), "trigger-out");
    assert_eq!(f.left.get(), 1, "the entry heard the focus leave, once");
    // And back in: an insertion of a node that is in no document, not a move.
    f.page.append_child(&f.wrap);
    assert!(by_id_opt("trigger-out"), "it is back");
    assert_eq!(f.left.get(), 1);
    f.done();
}

fn by_id_opt(id: &str) -> bool {
    document().get_element_by_id(id).is_some()
}

/// A text node and a comment are moved by the same call (`moveBefore` takes
/// an element or character data), and end where they were sent.
#[page_test]
fn text_and_comment_nodes_move_too() {
    let host = host();
    type Slots = (NodeHandle, NodeHandle, NodeHandle, NodeHandle);
    let slots: Rc<RefCell<Option<Slots>>> = Default::default();
    let sl = slots.clone();
    let root = rinch_web::mount_into(&host, ThemeProviderProps::default(), move |s| {
        let p = s.create_element("p");
        p.set_attribute("id", "tc-p");
        let a = s.create_text("a");
        let c = s.create_comment("c");
        let b = s.create_element("b");
        let t = s.create_text("B");
        b.append_child(&t);
        p.append_child(&a);
        p.append_child(&c);
        p.append_child(&b);
        *sl.borrow_mut() = Some((p.clone(), a, c, b));
        p
    });
    let (p, a, c, b) = slots.borrow_mut().take().unwrap();
    let html = || by_id("tc-p").inner_html();
    assert_eq!(html(), "a<!--c--><b>B</b>", "positive control");
    p.append_child(&a);
    assert_eq!(html(), "<!--c--><b>B</b>a");
    p.insert_before(&c, &a);
    assert_eq!(html(), "<b>B</b><!--c-->a");
    b.insert_after(&a);
    assert_eq!(html(), "<b>B</b>a<!--c-->");
    root.unmount();
    host.remove();
}

/// A mount inserts nodes that are in no document: it never tries `moveBefore`
/// (which would throw for them). A reorder moves each row it moves with
/// `moveBefore`, once, with no throw and no `insertBefore` / `appendChild` of
/// a connected node. Counted by wrapping the prototypes' methods.
#[page_test]
fn only_a_move_of_a_connected_node_uses_move_before() {
    // The product's one look at the method (at the page's first insertion)
    // calls it once on two scratch nodes, to tell a polyfill apart. Have that
    // happen before the counters are read, whichever test runs first.
    let warm = host();
    rinch_web::mount_into(&warm, ThemeProviderProps::default(), |s| {
        let d = s.create_element("div");
        let c = s.create_element("span");
        d.append_child(&c);
        d
    })
    .unmount();
    warm.remove();
    let host = host();
    reset_counters();
    let rows = Signal::new(vec![1u32, 2, 3]);
    let root = rinch_web::mount_into(
        &host,
        ThemeProviderProps::default(),
        move |__scope: &mut RenderScope| {
            rsx! {
                ul { id: "mb-list",
                    for n in rows.get() {
                        li { key: n, data-row: {n.to_string()}, {n.to_string()} }
                    }
                }
            }
        },
    );
    assert_eq!(order("mb-list"), "1,2,3", "positive control: mounted");
    assert_eq!(counter("__mb"), 0, "a mount moves nothing");
    reset_counters();
    rows.set(vec![3, 2, 1, 4]);
    assert_eq!(order("mb-list"), "3,2,1,4", "two rows moved, one added");
    if has_move_before() {
        assert_eq!(counter("__mb"), 2, "each moved row is one moveBefore");
        assert_eq!(counter("__mbThrew"), 0, "none of which threw");
        assert_eq!(counter("__oldMoves"), 0, "and nothing moved the old way");
    } else {
        assert_eq!(counter("__mb"), 0);
        assert_eq!(counter("__oldMoves"), 2, "no moveBefore: moved the old way");
    }
    root.unmount();
    host.remove();
}
