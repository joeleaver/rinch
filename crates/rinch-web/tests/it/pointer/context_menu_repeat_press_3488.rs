//! A right press outside an open `ContextMenu`, delivered again to what was
//! under its overlay, in a real browser (#3488, after #2170 and #3386).
//!
//! The browser hit-tests a press once for its `pointerdown` and `mousedown`,
//! and again for its `contextmenu` (Chrome 159 and Firefox 162, measured with
//! trusted input). So these tests send what it sends: `pointerdown` and
//! `mousedown` to what was under the point when the press landed (the overlay),
//! then `contextmenu` to what is under it after the press's handlers ran. They
//! are synthetic, so the browser runs no default of its own: whatever focus
//! moves and caret placement they see is rinch's
//! (`event_delegation/repeat_press.rs`), and a `contextmenu` left unprevented is
//! the one for which the browser would open its own menu.

use crate::page_frame::page_test;
use rinch_core::dom::{NodeHandle, RenderScope};
use rinch_core::element::ThemeProviderProps;
use rinch_core::{Component, Signal};
use rinch_web::RootHandle;
use std::cell::Cell;
use std::rc::Rc;
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::Closure;

const HOST_MARKER: &str = "data-ctxmenu-3488-host";
const OVERLAY_CLASS: &str = "rinch-context-menu__overlay";

fn document() -> web_sys::Document {
    web_sys::window().unwrap().document().unwrap()
}

fn purge() {
    for selector in [
        &format!("[{HOST_MARKER}]") as &str,
        ".rinch-context-menu__portal",
    ] {
        if let Ok(stale) = document().query_selector_all(selector) {
            for i in 0..stale.length() {
                if let Some(node) = stale.item(i)
                    && let Ok(el) = node.dyn_into::<web_sys::Element>()
                {
                    el.remove();
                }
            }
        }
    }
}

fn by_id(id: &str) -> web_sys::HtmlElement {
    document()
        .get_element_by_id(id)
        .unwrap_or_else(|| panic!("no #{id}"))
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

fn active_id() -> String {
    document()
        .active_element()
        .map(|e| e.id())
        .unwrap_or_default()
}

fn is_overlay(el: &web_sys::Element) -> bool {
    el.class_name()
        .split_whitespace()
        .any(|c| c == OVERLAY_CLASS)
}

/// A menu `a` on a button, a menu `b` on a text field (`#menu-field`), and
/// outside both: a text field (`#field`), a plain block (`#plain`) and a block
/// with an `onmousedown` handler (`#downer`). All fixed, so the points do not
/// depend on the page's flow.
struct Fixture {
    root: RootHandle,
    host: web_sys::Element,
    a: Signal<bool>,
    b: Signal<bool>,
    /// `#downer`'s `onmousedown` runs, and the button the press reported.
    downs: Rc<Cell<u32>>,
}

/// The `opened` signals of menus `a` and `b`.
type MenuSignals = (Signal<bool>, Signal<bool>);

/// Shorter than the fields, so none scrolls its text and an offset read once
/// stays under its point.
const FIELD_TEXT: &str = "hello world, behind";

impl Fixture {
    fn mount(reopen: bool) -> Self {
        purge();
        rinch_web::set_suppress_native_context_menu(false);
        let host = document().create_element("div").unwrap();
        host.set_attribute(HOST_MARKER, "").unwrap();
        document().body().unwrap().append_child(&host).unwrap();
        let signals: Rc<Cell<Option<MenuSignals>>> = Rc::new(Cell::new(None));
        let out = signals.clone();
        let downs = Rc::new(Cell::new(0));
        let downs_in = downs.clone();
        let root = rinch_web::mount_into(
            &host,
            ThemeProviderProps::default(),
            move |scope: &mut RenderScope| -> NodeHandle {
                let wrap = scope.create_element("div");
                let fixed = |scope: &mut RenderScope, tag: &str, id: &str, top: i32, left: i32| {
                    let el = scope.create_element(tag);
                    el.set_attribute("id", id);
                    el.set_attribute(
                        "style",
                        &format!(
                            "position: fixed; top: {top}px; left: {left}px; width: 300px; \
                             height: 32px; margin: 0; padding: 0 4px; border: 1px solid; \
                             font: 16px monospace; box-sizing: border-box"
                        ),
                    );
                    el
                };
                let mut opened = Vec::new();
                for (name, tag, id, top) in [
                    ("a", "button", "target-a", 20),
                    ("b", "input", "menu-field", 70),
                ] {
                    let target = fixed(scope, tag, id, top, 20);
                    if tag == "input" {
                        target.set_attribute("value", FIELD_TEXT);
                    }
                    let items = scope.create_element("div");
                    let item = scope.create_element("button");
                    item.set_attribute("id", &format!("{name}-1"));
                    item.set_attribute("class", "rinch-dropdown-menu__item");
                    items.append_child(&item);
                    let cm = rinch::components::ContextMenu {
                        reopen_on_context_click: reopen,
                        ..Default::default()
                    };
                    opened.push(cm.opened);
                    wrap.append_child(&cm.render(scope, &[target, items]));
                }
                let field = fixed(scope, "input", "field", 120, 20);
                field.set_attribute("value", FIELD_TEXT);
                wrap.append_child(&field);
                let plain = fixed(scope, "div", "plain", 170, 20);
                wrap.append_child(&plain);
                let downer = fixed(scope, "div", "downer", 220, 20);
                let id = scope.register_handler(move || {
                    if rinch_core::events::get_click_context().button
                        == rinch_core::events::MouseButton::Right
                    {
                        downs_in.set(downs_in.get() + 1);
                    }
                });
                downer.set_attribute("data-onmousedown", &id.0.to_string());
                wrap.append_child(&downer);
                out.set(Some((opened[0], opened[1])));
                wrap
            },
        );
        let (a, b) = signals.get().unwrap();
        Self {
            root,
            host,
            a,
            b,
            downs,
        }
    }

    fn teardown(self) {
        self.a.set(false);
        self.b.set(false);
        self.root.unmount();
        self.host.remove();
        purge();
    }
}

/// What a right press at `(x, y)` sends, as the browser sends it: the press to
/// what is under the point (no `mousedown` when the `pointerdown` was
/// prevented), then `contextmenu` to what is under it after the press's
/// handlers. That second hit test is the browser's (measured, module docs),
/// so it is assumed here, not tested. Returns where the press landed and the
/// `contextmenu`.
fn right_press(x: i32, y: i32) -> (web_sys::Element, web_sys::MouseEvent) {
    let pressed = document()
        .element_from_point(x as f32, y as f32)
        .expect("something under the point");
    let init = web_sys::PointerEventInit::new();
    init.set_bubbles(true);
    init.set_cancelable(true);
    init.set_composed(true);
    init.set_pointer_id(1);
    init.set_is_primary(true);
    init.set_pointer_type("mouse");
    init.set_button(2);
    init.set_buttons(2);
    init.set_client_x(x);
    init.set_client_y(y);
    let down = web_sys::PointerEvent::new_with_event_init_dict("pointerdown", &init).unwrap();
    pressed.dispatch_event(&down).unwrap();
    if !down.default_prevented() {
        let init = web_sys::MouseEventInit::new();
        init.set_bubbles(true);
        init.set_cancelable(true);
        init.set_composed(true);
        init.set_button(2);
        init.set_buttons(2);
        init.set_client_x(x);
        init.set_client_y(y);
        let ev = web_sys::MouseEvent::new_with_mouse_event_init_dict("mousedown", &init).unwrap();
        pressed.dispatch_event(&ev).unwrap();
    }
    let menu_target = document()
        .element_from_point(x as f32, y as f32)
        .expect("something under the point after the press");
    let init = web_sys::PointerEventInit::new();
    init.set_bubbles(true);
    init.set_cancelable(true);
    init.set_composed(true);
    init.set_pointer_id(1);
    init.set_pointer_type("mouse");
    init.set_button(2);
    init.set_buttons(2);
    init.set_client_x(x);
    init.set_client_y(y);
    let menu = web_sys::PointerEvent::new_with_event_init_dict("contextmenu", &init).unwrap();
    menu_target.dispatch_event(&menu).unwrap();
    (pressed, menu.into())
}

/// Open menu `a` with a right press on its button, and check it is open with
/// its overlay over the whole page.
fn open_a(f: &Fixture) {
    let (x, y) = centre(&by_id("target-a"));
    right_press(x, y);
    assert!(f.a.get(), "positive control: a opened");
}

/// The offset `document.caretPositionFromPoint` names in `field` at `(x, y)`,
/// read while nothing covers it.
fn offset_at(field: &web_sys::Element, x: i32, y: i32) -> u32 {
    let pos = document()
        .caret_position_from_point(x as f32, y as f32)
        .expect("a caret position");
    assert!(
        pos.offset_node()
            .is_some_and(|n| n.is_same_node(Some(field))),
        "positive control: the point is in the field's text"
    );
    pos.offset()
}

/// A right press on a text field behind an open menu: the menu closes, the
/// field takes the focus with its caret at the point, the press's
/// `contextmenu` reaches the field, and nothing prevents it, so the browser
/// opens its own menu there (cut, copy, paste). Before #3488 the field stayed
/// unfocused and the overlay's handler took the event. Kills: no repeat on the
/// press; no focus; the caret not placed; the event prevented.
#[page_test]
fn a_repeated_right_press_on_a_field_focuses_it_with_the_caret_at_the_point() {
    let f = Fixture::mount(true);
    let field = by_id("field");
    let r = field.get_bounding_client_rect();
    let (x, y) = ((r.x() + 120.0) as i32, (r.y() + r.height() / 2.0) as i32);
    let expected = offset_at(&field, x, y);
    assert!(
        expected > 2,
        "positive control: off the field's start, {expected}"
    );
    by_id("target-a").focus().unwrap();
    open_a(&f);
    assert_eq!(
        active_id(),
        "target-a",
        "positive control: a pointer's menu moves no focus"
    );

    let (pressed, menu) = right_press(x, y);
    assert!(
        is_overlay(&pressed),
        "positive control: the press landed on a's overlay"
    );
    assert!(!f.a.get(), "a closed");
    assert_eq!(active_id(), "field", "the field took the focus");
    let input: web_sys::HtmlInputElement = field.clone().dyn_into().unwrap();
    assert_eq!(
        (
            input.selection_start().unwrap(),
            input.selection_end().unwrap()
        ),
        (Some(expected), Some(expected)),
        "the caret is at the point"
    );
    assert!(
        menu.target().is_some_and(|t| t
            .dyn_ref::<web_sys::Element>()
            .is_some_and(|e| e.id() == "field")),
        "the contextmenu reached the field"
    );
    assert!(
        !menu.default_prevented(),
        "and the browser's own menu opens there"
    );
    f.teardown();
}

/// A right press inside the selection of the field that has the focus keeps
/// the selection, as Chrome keeps it for its menu's Copy. Here the field is
/// menu `b`'s target, so its own menu opens again at the point.
#[page_test]
fn a_repeated_right_press_inside_the_focused_fields_selection_keeps_it() {
    let f = Fixture::mount(true);
    let field = by_id("menu-field");
    let input: web_sys::HtmlInputElement = field.clone().dyn_into().unwrap();
    let r = field.get_bounding_client_rect();
    let y = (r.y() + r.height() / 2.0) as i32;
    // The menu hangs right of where it opens, so the second press is left of it.
    let (x1, x2) = ((r.x() + 150.0) as i32, (r.x() + 60.0) as i32);
    let inside = offset_at(&field, x2, y);
    input.focus().unwrap();
    input.set_selection_range(1, inside + 3).unwrap();
    right_press(x1, y);
    assert!(f.b.get(), "positive control: b opened on its field");
    assert_eq!(
        active_id(),
        "menu-field",
        "positive control: the field kept the focus"
    );

    let (pressed, _) = right_press(x2, y);
    assert!(is_overlay(&pressed), "positive control: on b's overlay");
    assert!(f.b.get(), "b opened again at the new point");
    assert_eq!(active_id(), "menu-field");
    assert_eq!(
        (
            input.selection_start().unwrap(),
            input.selection_end().unwrap()
        ),
        (Some(1), Some(inside + 3)),
        "the selection is kept"
    );
    f.teardown();
}

/// The repeated press fires `onmousedown` where it lands, and the page's own
/// `mousedown` listener there hears it, once; no `mousedown` is left on the
/// overlay for the page. Before #3488 neither ran. Kills: the press not
/// delivered again to rinch's delegation; the `mousedown` not delivered again.
#[page_test]
fn a_repeated_right_press_fires_onmousedown_where_it_lands() {
    let f = Fixture::mount(true);
    let downer = by_id("downer");
    let heard = Rc::new(Cell::new(0u32));
    let on_overlay = Rc::new(Cell::new(0u32));
    let (h, o) = (heard.clone(), on_overlay.clone());
    let listen = Closure::<dyn Fn(web_sys::MouseEvent)>::new(move |e: web_sys::MouseEvent| {
        if e.button() != 2 {
            return;
        }
        let target = e
            .target()
            .and_then(|t| t.dyn_into::<web_sys::Element>().ok());
        match target {
            Some(t) if t.id() == "downer" => h.set(h.get() + 1),
            Some(t) if is_overlay(&t) => o.set(o.get() + 1),
            _ => {}
        }
    });
    document()
        .add_event_listener_with_callback("mousedown", listen.as_ref().unchecked_ref())
        .unwrap();
    open_a(&f);
    let (x, y) = centre(&downer);
    let (pressed, _) = right_press(x, y);
    document()
        .remove_event_listener_with_callback("mousedown", listen.as_ref().unchecked_ref())
        .unwrap();
    assert!(is_overlay(&pressed), "positive control: on a's overlay");
    assert!(!f.a.get(), "a closed");
    assert_eq!(
        f.downs.get(),
        1,
        "onmousedown ran once where the press landed"
    );
    assert_eq!(heard.get(), 1, "the page heard one mousedown there");
    assert_eq!(on_overlay.get(), 0, "and none on the overlay");
    f.teardown();
}

/// On plain content the repeated press takes the focus from what had it, as a
/// press there does, and its `contextmenu` is left to the browser (its own
/// page menu). Before #3488 the button kept the focus and the overlay took the
/// event.
#[page_test]
fn a_repeated_right_press_on_plain_content_takes_the_focus_away() {
    let f = Fixture::mount(true);
    by_id("target-a").focus().unwrap();
    open_a(&f);
    assert_eq!(active_id(), "target-a", "positive control: focused");
    let (x, y) = centre(&by_id("plain"));
    let (pressed, menu) = right_press(x, y);
    assert!(is_overlay(&pressed), "positive control: on a's overlay");
    assert!(!f.a.get(), "a closed");
    let body = document().body().unwrap();
    assert!(
        document()
            .active_element()
            .is_some_and(|a| a.is_same_node(Some(&body))),
        "the focus left the button, found #{}",
        active_id()
    );
    assert!(!menu.default_prevented(), "the browser's own menu opens");
    f.teardown();
}

/// `reopen_on_context_click: false`: the press only closes the menu. The
/// overlay is gone before the `contextmenu` comes, which then lands on what
/// was under it, and is taken there: no menu opens, the browser's included.
/// Pins the mark the press leaves (`repeat_press::take_press_answered`):
/// without it `b` would open.
#[page_test]
fn a_right_press_with_no_reopen_only_closes() {
    let f = Fixture::mount(false);
    open_a(&f);
    let (x, y) = centre(&by_id("menu-field"));
    let (pressed, menu) = right_press(x, y);
    assert!(is_overlay(&pressed), "positive control: on a's overlay");
    assert!(!f.a.get(), "a closed");
    assert!(!f.b.get(), "b did not open");
    assert!(
        menu.default_prevented(),
        "and no menu of the browser's either"
    );
    // The mark is spent: the next right press on b opens it.
    right_press(x, y);
    assert!(f.b.get(), "positive control: the next press opens b");
    f.teardown();
}
