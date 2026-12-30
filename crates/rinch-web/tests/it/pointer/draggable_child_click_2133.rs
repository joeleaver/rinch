//! A press on a child of a `draggable="true"` element clicks what was
//! pressed, not the draggable (#2133).
//!
//! A draggable's click waits for the release, so that a drag can still start
//! from the press. When no drag starts, the release dispatches the click. It
//! used to walk up from the *draggable*, so a `data-rid` on a descendant was
//! never reached: a draggable `Tree` row's chevron selected the row, and a
//! card's `onclick` inside a `SortableItem` never ran. The click is for the
//! element Chrome would click (`release_click_target`, as on desktop), and the
//! nearest live handler from it up runs (only that one: rinch's
//! click does not bubble to an outer `data-rid` on either backend).
//!
//! ```text
//! CHROMEDRIVER=/path/to/chromedriver \
//!   cargo test -p rinch-web --target wasm32-unknown-unknown --test it -- pointer::draggable_child_click_2133::
//! ```

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::page_frame::page_test;
use rinch::prelude::*;
use rinch_core::dom::NodeHandle;
use rinch_core::element::ThemeProviderProps;
use wasm_bindgen::JsCast;

const HOST_ATTR: &str = "data-test-host-2133";

thread_local! {
    static PREVIOUS: RefCell<Option<rinch_web::RootHandle>> = const { RefCell::new(None) };
}

fn document() -> web_sys::Document {
    web_sys::window().unwrap().document().unwrap()
}

/// Mount `build` into a fresh host, unmounting the previous test's.
fn mount(build: impl FnOnce(&mut RenderScope) -> NodeHandle + 'static) {
    rinch_web::__reset_activation_state();
    PREVIOUS.with(|p| {
        if let Some(h) = p.borrow_mut().take() {
            h.unmount();
        }
    });
    while let Ok(Some(el)) = document().query_selector(&format!("[{HOST_ATTR}]")) {
        el.remove();
    }
    let host = document().create_element("div").unwrap();
    host.set_attribute(HOST_ATTR, "true").unwrap();
    host.set_attribute(
        "style",
        "position: fixed; left: 0px; top: 0px; width: 400px",
    )
    .unwrap();
    document().body().unwrap().append_child(&host).unwrap();
    let handle = rinch_web::mount_into(&host, ThemeProviderProps::default(), build);
    PREVIOUS.with(|p| *p.borrow_mut() = Some(handle));
}

fn el(id: &str) -> web_sys::HtmlElement {
    document()
        .get_element_by_id(id)
        .unwrap_or_else(|| panic!("no element #{id}"))
        .dyn_into()
        .unwrap()
}

fn centre(el: &web_sys::Element) -> (i32, i32) {
    let r = el.get_bounding_client_rect();
    (
        (r.x() + r.width() / 2.0) as i32,
        (r.y() + r.height() / 2.0) as i32,
    )
}

fn pointer(el: &web_sys::Element, name: &str, (x, y): (i32, i32), kind: &str) {
    let init = web_sys::PointerEventInit::new();
    init.set_bubbles(true);
    init.set_cancelable(true);
    init.set_pointer_id(1);
    init.set_is_primary(true);
    init.set_pointer_type(kind);
    init.set_button(if name == "pointermove" { -1 } else { 0 });
    init.set_buttons(if name == "pointerup" { 0 } else { 1 });
    init.set_client_x(x);
    init.set_client_y(y);
    let ev = web_sys::PointerEvent::new_with_event_init_dict(name, &init).unwrap();
    el.dispatch_event(&ev).unwrap();
}

/// A mouse press and release at the centre of `el`, dispatched on it.
fn tap(el: &web_sys::Element, kind: &str) {
    let p = centre(el);
    pointer(el, "pointerdown", p, kind);
    pointer(el, "pointerup", p, kind);
}

/// The browser's trailing `click` (trusted under `__force_trusted_clicks`).
fn click(el: &web_sys::Element, detail: i32) {
    let init = web_sys::MouseEventInit::new();
    init.set_bubbles(true);
    init.set_cancelable(true);
    init.set_detail(detail);
    let ev = web_sys::MouseEvent::new_with_mouse_event_init_dict("click", &init).unwrap();
    el.dispatch_event(&ev).unwrap();
}

fn counter(scope: &mut RenderScope, el: &NodeHandle, attr: &str) -> Rc<Cell<u32>> {
    let n = Rc::new(Cell::new(0u32));
    let c = n.clone();
    let id = scope.register_handler(move || c.set(c.get() + 1));
    el.set_attribute(attr, &id.0.to_string());
    n
}

/// Counters of the fixture below, in the order the fields are listed.
#[derive(Clone, Default)]
struct Counts {
    row: Rc<Cell<u32>>,
    child: Rc<Cell<u32>>,
    other: Rc<Cell<u32>>,
    fresh: Rc<Cell<u32>>,
    dragstart: Rc<Cell<u32>>,
}

impl Counts {
    fn get(&self) -> (u32, u32, u32, u32) {
        (
            self.row.get(),
            self.child.get(),
            self.other.get(),
            self.fresh.get(),
        )
    }
}

/// A draggable row (`#row`, its own click and `data-ondragstart`) holding
/// side by side: `#child` (a button with its own click), `#other` (another
/// clickable), `#plain` (no handler) and a hidden `#fresh` (a clickable that
/// a test swaps in for `#child`, as a re-render would).
fn draggable_row() -> Counts {
    let counts = Rc::new(RefCell::new(Counts::default()));
    let out = counts.clone();
    mount(move |scope| {
        let row = scope.create_element("div");
        row.set_attribute("id", "row");
        row.set_attribute("draggable", "true");
        row.set_attribute(
            "style",
            "display: flex; width: 360px; height: 40px; padding: 4px",
        );
        let mut c = counts.borrow_mut();
        c.row = counter(scope, &row, "data-rid");
        c.dragstart = counter(scope, &row, "data-ondragstart");
        let cell = |scope: &mut RenderScope, tag: &str, id: &str| {
            let e = scope.create_element(tag);
            e.set_attribute("id", id);
            e.set_attribute("style", "width: 60px; height: 30px; margin: 0; padding: 0");
            e.append_child(&scope.create_text(id));
            row.append_child(&e);
            e
        };
        let child = cell(scope, "button", "child");
        c.child = counter(scope, &child, "data-rid");
        let other = cell(scope, "span", "other");
        c.other = counter(scope, &other, "data-rid");
        cell(scope, "span", "plain");
        let fresh = cell(scope, "button", "fresh");
        fresh.set_attribute("style", "display: none");
        c.fresh = counter(scope, &fresh, "data-rid");
        row
    });
    out.borrow().clone()
}

#[page_test]
fn a_click_on_a_child_of_a_draggable_runs_the_childs_handler() {
    let c = draggable_row();
    rinch_web::__force_trusted_clicks(true);
    let child = el("child");
    let p = centre(&child);
    pointer(&child, "pointerdown", p, "mouse");
    assert_eq!(c.get(), (0, 0, 0, 0), "the click waits for the release");
    pointer(&child, "pointerup", p, "mouse");
    click(&child, 1);
    assert_eq!(
        c.get(),
        (0, 1, 0, 0),
        "(row, child, other, fresh): the pressed child's handler, once, and not the row's"
    );
    assert_eq!(c.dragstart.get(), 0, "no drag started");
}

#[page_test]
fn a_click_on_the_draggable_or_a_plain_child_runs_the_draggables_handler() {
    let c = draggable_row();
    rinch_web::__force_trusted_clicks(true);
    tap(&el("plain"), "mouse");
    click(&el("plain"), 1);
    assert_eq!(c.get(), (1, 0, 0, 0), "a child with no handler: the row's");
    let row = el("row");
    let r = row.get_bounding_client_rect();
    // The row's own padding, right of its children.
    let p = ((r.right() - 6.0) as i32, (r.y() + r.height() / 2.0) as i32);
    pointer(&row, "pointerdown", p, "mouse");
    pointer(&row, "pointerup", p, "mouse");
    click(&row, 1);
    assert_eq!(c.get(), (2, 0, 0, 0), "the draggable itself");
}

#[page_test]
fn a_drag_from_a_child_starts_and_clicks_nothing() {
    let c = draggable_row();
    rinch_web::__force_trusted_clicks(true);
    let child = el("child");
    let p = centre(&child);
    pointer(&child, "pointerdown", p, "mouse");
    pointer(&child, "pointermove", (p.0 + 30, p.1), "mouse");
    assert_eq!(c.dragstart.get(), 1, "positive control: the drag started");
    pointer(&child, "pointerup", (p.0 + 30, p.1), "mouse");
    click(&row_el(), 1);
    assert_eq!(c.get(), (0, 0, 0, 0), "a drag clicks nothing");
}

fn row_el() -> web_sys::Element {
    el("row").into()
}

/// Released on a different child, short of the drag threshold. Chrome 158 with
/// real input: a mouse and a pen click the two children's common ancestor, a
/// finger the child it lifts from.
#[page_test]
fn a_release_on_another_child_clicks_what_chrome_clicks() {
    for (kind, want) in [
        ("mouse", (1, 0, 0, 0)),
        ("pen", (1, 0, 0, 0)),
        ("touch", (0, 0, 1, 0)),
    ] {
        let c = draggable_row();
        rinch_web::__force_trusted_clicks(true);
        let child = el("child");
        let other = el("other");
        let cr = child.get_bounding_client_rect();
        let or = other.get_bounding_client_rect();
        let y = (cr.y() + cr.height() / 2.0) as i32;
        let down = (cr.right() as i32 - 1, y);
        let up = (or.x() as i32 + 1, y);
        assert!(up.0 - down.0 < 5, "the release is short of the threshold");
        pointer(&child, "pointerdown", down, kind);
        // A finger's events all go to what it landed on.
        let to = if kind == "touch" { &child } else { &other };
        pointer(to, "pointermove", up, kind);
        pointer(to, "pointerup", up, kind);
        assert_eq!(c.dragstart.get(), 0, "no drag");
        assert_eq!(c.get(), want, "{kind}: (row, child, other, fresh)");
    }
}

/// The pressed child is replaced before the release (a re-render). Chrome 158
/// with real input: a mouse and a pen click nothing, a finger what is under it
/// as it lifts.
#[page_test]
fn a_child_replaced_before_the_release_clicks_what_chrome_clicks() {
    for (kind, want) in [
        ("mouse", (0, 0, 0, 0)),
        ("pen", (0, 0, 0, 0)),
        ("touch", (0, 0, 0, 1)),
    ] {
        let c = draggable_row();
        rinch_web::__force_trusted_clicks(true);
        let child = el("child");
        let fresh = el("fresh");
        let p = centre(&child);
        pointer(&child, "pointerdown", p, kind);
        fresh
            .set_attribute("style", "width: 60px; height: 30px; margin: 0; padding: 0")
            .unwrap();
        child.replace_with_with_node_1(&fresh).unwrap();
        assert!(
            document()
                .element_from_point(p.0 as f32, p.1 as f32)
                .is_some_and(|e| e.is_same_node(Some(&fresh))),
            "control: the replacement is at the press point"
        );
        pointer(&fresh, "pointerup", p, kind);
        assert_eq!(c.get(), want, "{kind}: (row, child, other, fresh)");
    }
}

/// The press's own `onmousedown` replaces the draggable: a move drags what
/// took its place, if that is draggable, and nothing is clicked (#3980).
#[page_test]
fn a_draggable_replaced_by_its_own_onmousedown_is_dragged() {
    // (the new row is draggable, the pointer moves, drags started)
    for (draggable, moves, want) in [(true, true, 1), (true, false, 0), (false, true, 0)] {
        let started = Rc::new(Cell::new(None));
        let out = started.clone();
        mount(move |scope| {
            let root = scope.create_element("div");
            let row = |scope: &mut RenderScope, id: &str| {
                let row = scope.create_element("div");
                row.set_attribute("id", id);
                row.set_attribute("draggable", "true");
                row.set_attribute("style", "width: 200px; height: 40px");
                row
            };
            let (old, new) = (row(scope, "old"), row(scope, "new"));
            if !draggable {
                new.remove_attribute("draggable");
            }
            let counts = [
                counter(scope, &new, "data-ondragstart"),
                counter(scope, &old, "data-ondragstart"),
                counter(scope, &old, "data-rid"),
                counter(scope, &new, "data-rid"),
            ];
            out.set(Some(counts));
            root.append_child(&old);
            let replaced = old.clone();
            let id = scope.register_handler(move || replaced.replace_with(&new));
            old.set_attribute("data-onmousedown", &id.0.to_string());
            root
        });
        rinch_web::__force_trusted_clicks(true);
        let old = el("old");
        let p = centre(&old);
        pointer(&old, "pointerdown", p, "mouse");
        let new = el("new");
        let up = if moves { (p.0 + 30, p.1) } else { p };
        pointer(&new, "pointermove", up, "mouse");
        pointer(&new, "pointerup", up, "mouse");
        let counts = started.take().unwrap().map(|c| c.get());
        assert_eq!(
            counts,
            [want, 0, 0, 0],
            "draggable {draggable}, moved {moves}: (new dragged, old dragged, clicks)"
        );
    }
}

/// A new text in the pressed child is still a click on it, and a child
/// disabled during the press clicks nothing, with every pointer.
#[page_test]
fn a_child_relabelled_or_disabled_before_the_release() {
    for kind in ["mouse", "pen", "touch"] {
        let c = draggable_row();
        rinch_web::__force_trusted_clicks(true);
        let child = el("child");
        let p = centre(&child);
        pointer(&child, "pointerdown", p, kind);
        child.set_text_content(Some("new"));
        pointer(&child, "pointerup", p, kind);
        assert_eq!(c.get(), (0, 1, 0, 0), "{kind}, relabelled");

        let c = draggable_row();
        rinch_web::__force_trusted_clicks(true);
        let child = el("child");
        pointer(&child, "pointerdown", p, kind);
        child.set_attribute("disabled", "").unwrap();
        pointer(&row_el(), "pointerup", p, kind);
        assert_eq!(c.get(), (0, 0, 0, 0), "{kind}, disabled");
    }
}

/// A tap on a row of a scroller waits for the release too (`PendingClick`,
/// touch and pen), and follows the same rule when the row's button is
/// replaced or removed during it.
#[page_test]
fn a_deferred_tap_in_a_scroller_clicks_what_chrome_clicks() {
    // (kind, removed rather than replaced, the click)
    for (kind, removed, want) in [
        ("touch", false, (0, 0, 0, 1)),
        ("pen", false, (0, 0, 0, 0)),
        ("touch", true, (1, 0, 0, 0)),
        ("pen", true, (0, 0, 0, 0)),
    ] {
        let c = draggable_row();
        rinch_web::__force_trusted_clicks(true);
        let row = row_el();
        row.remove_attribute("draggable").unwrap();
        row.set_attribute(
            "style",
            "width: 360px; height: 60px; padding: 0; overflow-y: scroll",
        )
        .unwrap();
        let tall = document().create_element("div").unwrap();
        tall.set_attribute("style", "height: 500px").unwrap();
        row.append_child(&tall).unwrap();
        let (child, fresh) = (el("child"), el("fresh"));
        let block = "display: block; width: 60px; height: 30px; margin: 0; padding: 0";
        child.set_attribute("style", block).unwrap();
        el("other").set_attribute("style", "display: none").unwrap();
        el("plain").set_attribute("style", "display: none").unwrap();
        let p = centre(&child);
        pointer(&child, "pointerdown", p, kind);
        assert_eq!(c.get(), (0, 0, 0, 0), "{kind}: waits for the release");
        if removed {
            child.remove();
        } else {
            fresh.set_attribute("style", block).unwrap();
            child.replace_with_with_node_1(&fresh).unwrap();
        }
        pointer(&row, "pointerup", p, kind);
        assert_eq!(c.get(), want, "{kind}, removed {removed}");
    }
}

/// A touch tap (long-press activation) on a child clicks the child.
#[page_test]
fn a_touch_tap_on_a_child_of_a_draggable_runs_the_childs_handler() {
    let c = draggable_row();
    rinch_web::__force_trusted_clicks(true);
    tap(&el("child"), "touch");
    click(&el("child"), 1);
    assert_eq!(c.get(), (0, 1, 0, 0), "(row, child, other, fresh)");
}

/// Enter on a focused button inside a draggable: the browser's own click,
/// no pointer gesture. Unaffected by the pointer path.
#[page_test]
fn a_keyboard_click_on_a_button_inside_a_draggable_runs_the_button_once() {
    let c = draggable_row();
    rinch_web::__force_trusted_clicks(true);
    let child = el("child");
    child.focus().unwrap();
    let init = web_sys::KeyboardEventInit::new();
    init.set_bubbles(true);
    init.set_cancelable(true);
    init.set_key("Enter");
    let ev = web_sys::KeyboardEvent::new_with_keyboard_event_init_dict("keydown", &init).unwrap();
    child.dispatch_event(&ev).unwrap();
    click(&child, 0);
    assert_eq!(c.get(), (0, 1, 0, 0), "(row, child, other, fresh)");
}

// ── Tree ──────────────────────────────────────────────────────────────────

fn tree() -> UseTreeReturn {
    let state = UseTreeReturn::new(UseTreeOptions::default());
    mount(move |scope| {
        Tree {
            data: vec![
                TreeNodeData::new("a", "Apples").with_child(TreeNodeData::new("a1", "Avocado")),
                TreeNodeData::new("b", "Beets"),
            ],
            tree: Some(state),
            select_on_click: true,
            draggable: true,
            ..Default::default()
        }
        .render(scope, &[])
    });
    state
}

fn tree_part(value: &str, part: &str) -> web_sys::Element {
    document()
        .query_selector(&format!(
            "[{HOST_ATTR}] li[data-value='{value}'] > .rinch-tree__node-content {part}"
        ))
        .unwrap()
        .unwrap_or_else(|| panic!("no {part} in row {value}"))
}

/// A draggable `Tree` row's chevron expands the row and does not select it,
/// as on desktop (`tree_drop_tests`); a press on the label selects.
#[page_test]
fn a_draggable_tree_rows_chevron_expands_without_selecting() {
    let state = tree();
    let content = document()
        .query_selector(&format!(
            "[{HOST_ATTR}] li[data-value='a'] > .rinch-tree__node-content"
        ))
        .unwrap()
        .unwrap();
    assert_eq!(
        content.get_attribute("draggable").as_deref(),
        Some("true"),
        "control: the row is draggable"
    );
    tap(&tree_part("a", ".rinch-tree__chevron"), "mouse");
    assert!(
        state.expanded.get().contains("a"),
        "the chevron expands: {:?}",
        state.expanded.get()
    );
    assert!(
        state.selected.get().is_empty(),
        "the chevron selects nothing: {:?}",
        state.selected.get()
    );
    tap(&tree_part("b", ".rinch-tree__label"), "mouse");
    assert!(
        state.selected.get().contains("b"),
        "positive control: the label selects"
    );
}

// ── SortableItem ──────────────────────────────────────────────────────────

/// A card inside a `SortableItem` (no handle: the item is the draggable)
/// runs its own `onclick`.
#[page_test]
fn a_card_inside_a_sortable_item_runs_its_onclick() {
    let clicks = Rc::new(Cell::new(0u32));
    let c = clicks.clone();
    mount(move |__scope| {
        let c = c.clone();
        rsx! {
            SortableList {
                group: "cards", id: "list",
                for key in vec!["x".to_string(), "y".to_string()] {
                    SortableItem {
                        key: key.clone(), value: key.clone(),
                        div {
                            class: "card-2133",
                            style: "height: 30px",
                            onclick: {
                                let c = c.clone();
                                move || c.set(c.get() + 1)
                            },
                            {key.clone()}
                        }
                    }
                }
            }
        }
    });
    let card = document()
        .query_selector(&format!("[{HOST_ATTR}] .card-2133"))
        .unwrap()
        .unwrap();
    assert!(
        card.closest("[draggable=\"true\"]").unwrap().is_some(),
        "control: the card is inside a draggable"
    );
    tap(&card, "mouse");
    assert_eq!(clicks.get(), 1, "the card's onclick ran");
}
