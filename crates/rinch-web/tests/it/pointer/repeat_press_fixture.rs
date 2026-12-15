//! The `ContextMenu` fixture and press helpers shared by the repeated-press
//! tests (`context_menu_repeat_press_3488`, `context_menu_press_kinds_3509`).
//! Its events are synthetic, so the browser runs no default of its own:
//! whatever focus moves and caret placement a test sees is rinch's
//! (`event_delegation/repeat_press.rs`), and a `contextmenu` left unprevented
//! is the one for which the browser would open its own menu.

use rinch_core::dom::{NodeHandle, RenderScope};
use rinch_core::element::ThemeProviderProps;
use rinch_core::{Component, Signal};
use rinch_web::RootHandle;
use std::cell::Cell;
use std::rc::Rc;
use wasm_bindgen::JsCast;

const HOST_MARKER: &str = "data-ctxmenu-3488-host";
const OVERLAY_CLASS: &str = "rinch-context-menu__overlay";

pub(crate) fn document() -> web_sys::Document {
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

pub(crate) fn by_id(id: &str) -> web_sys::HtmlElement {
    document()
        .get_element_by_id(id)
        .unwrap_or_else(|| panic!("no #{id}"))
        .dyn_into()
        .unwrap()
}

pub(crate) fn centre(el: &web_sys::Element) -> (i32, i32) {
    let r = el.get_bounding_client_rect();
    (
        (r.x() + r.width() / 2.0) as i32,
        (r.y() + r.height() / 2.0) as i32,
    )
}

pub(crate) fn active_id() -> String {
    document()
        .active_element()
        .map(|e| e.id())
        .unwrap_or_default()
}

pub(crate) fn is_overlay(el: &web_sys::Element) -> bool {
    el.class_name()
        .split_whitespace()
        .any(|c| c == OVERLAY_CLASS)
}

/// A menu `a` on a button, a menu `b` on a text field (`#menu-field`), and
/// outside both: a text field (`#field`), a plain block (`#plain`) and a block
/// with an `onmousedown` handler (`#downer`) and a block with an `onclick`
/// (`#clicker`, a `data-rid`). All fixed, so the points do not
/// depend on the page's flow.
pub(crate) struct Fixture {
    root: RootHandle,
    host: web_sys::Element,
    pub(crate) a: Signal<bool>,
    pub(crate) b: Signal<bool>,
    /// `#downer`'s `onmousedown` runs, and the button the press reported.
    pub(crate) downs: Rc<Cell<u32>>,
    /// `#clicker`'s `onclick` runs (a `data-rid`).
    pub(crate) clicks: Rc<Cell<u32>>,
}

/// The `opened` signals of menus `a` and `b`.
type MenuSignals = (Signal<bool>, Signal<bool>);

/// Shorter than the fields, so none scrolls its text and an offset read once
/// stays under its point.
pub(crate) const FIELD_TEXT: &str = "hello world, behind";

impl Fixture {
    pub(crate) fn mount(reopen: bool) -> Self {
        purge();
        rinch_web::set_suppress_native_context_menu(false);
        let host = document().create_element("div").unwrap();
        host.set_attribute(HOST_MARKER, "").unwrap();
        document().body().unwrap().append_child(&host).unwrap();
        let signals: Rc<Cell<Option<MenuSignals>>> = Rc::new(Cell::new(None));
        let out = signals.clone();
        let downs = Rc::new(Cell::new(0));
        let downs_in = downs.clone();
        let clicks = Rc::new(Cell::new(0));
        let clicks_in = clicks.clone();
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
                let clicker = fixed(scope, "div", "clicker", 270, 20);
                let id = scope.register_handler(move || clicks_in.set(clicks_in.get() + 1));
                clicker.set_attribute("data-rid", &id.0.to_string());
                wrap.append_child(&clicker);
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
            clicks,
        }
    }

    pub(crate) fn teardown(self) {
        self.a.set(false);
        self.b.set(false);
        self.root.unmount();
        self.host.remove();
        purge();
    }
}

/// A context press, as one engine and device send it.
#[derive(Clone, Copy)]
pub(crate) struct Press {
    pub(crate) pointer_type: &'static str,
    /// The press's `button`, and `buttons` while it is held.
    pub(crate) button: i16,
    pub(crate) buttons: u16,
    pub(crate) ctrl: bool,
    /// Made while another button was held: a `pointermove` (Pointer Events'
    /// chorded press) in place of the `pointerdown`.
    pub(crate) chorded: bool,
}

impl Press {
    /// A mouse's right button.
    pub(crate) const RIGHT: Press = Press {
        pointer_type: "mouse",
        button: 2,
        buttons: 2,
        ctrl: false,
        chorded: false,
    };
}

/// What a right press at `(x, y)` sends ([`press`]).
pub(crate) fn right_press(x: i32, y: i32) -> (web_sys::Element, web_sys::MouseEvent) {
    press(x, y, Press::RIGHT)
}

fn pointer_init(x: i32, y: i32, p: Press) -> web_sys::PointerEventInit {
    let init = web_sys::PointerEventInit::new();
    init.set_bubbles(true);
    init.set_cancelable(true);
    init.set_composed(true);
    init.set_pointer_id(1);
    init.set_is_primary(true);
    init.set_pointer_type(p.pointer_type);
    init.set_button(p.button);
    init.set_buttons(p.buttons);
    init.set_ctrl_key(p.ctrl);
    init.set_client_x(x);
    init.set_client_y(y);
    init
}

/// What a context press `p` at `(x, y)` sends, as the browser sends it: the
/// press to what is under the point (no `mousedown` when a `pointerdown`
/// was prevented), then `contextmenu` to what is under it after the press's
/// handlers. That second hit test is the browser's (measured, #3488's module
/// docs), so it is assumed here, not tested. Then the release, a `pointerup`
/// with no button held. Returns where the press landed and the `contextmenu`.
pub(crate) fn press(x: i32, y: i32, p: Press) -> (web_sys::Element, web_sys::MouseEvent) {
    let pressed = document()
        .element_from_point(x as f32, y as f32)
        .expect("something under the point");
    let kind = if p.chorded {
        "pointermove"
    } else {
        "pointerdown"
    };
    let down =
        web_sys::PointerEvent::new_with_event_init_dict(kind, &pointer_init(x, y, p)).unwrap();
    pressed.dispatch_event(&down).unwrap();
    // A prevented `pointerdown` sends no `mousedown`; a chorded press's
    // `pointermove` has no such default.
    if p.chorded || !down.default_prevented() {
        let init = web_sys::MouseEventInit::new();
        init.set_bubbles(true);
        init.set_cancelable(true);
        init.set_composed(true);
        init.set_button(p.button);
        init.set_buttons(p.buttons);
        init.set_ctrl_key(p.ctrl);
        init.set_client_x(x);
        init.set_client_y(y);
        let ev = web_sys::MouseEvent::new_with_mouse_event_init_dict("mousedown", &init).unwrap();
        pressed.dispatch_event(&ev).unwrap();
    }
    let menu_target = document()
        .element_from_point(x as f32, y as f32)
        .expect("something under the point after the press");
    let menu =
        web_sys::PointerEvent::new_with_event_init_dict("contextmenu", &pointer_init(x, y, p))
            .unwrap();
    menu_target.dispatch_event(&menu).unwrap();
    // The release, as a browser ends every press: the pointer holds no button
    // after it, so the next press is the press it is (`repeat_press` keeps
    // each pointer's held buttons, #3516).
    let release = pointer_init(x, y, p);
    release.set_buttons(0);
    let up = web_sys::PointerEvent::new_with_event_init_dict("pointerup", &release).unwrap();
    document()
        .element_from_point(x as f32, y as f32)
        .expect("something under the point at the release")
        .dispatch_event(&up)
        .unwrap();
    (pressed, menu.into())
}

/// Open menu `a` with a right press on its button, and check it is open with
/// its overlay over the whole page.
pub(crate) fn open_a(f: &Fixture) {
    let (x, y) = centre(&by_id("target-a"));
    right_press(x, y);
    assert!(f.a.get(), "positive control: a opened");
}

/// The offset `document.caretPositionFromPoint` names in `field` at `(x, y)`,
/// read while nothing covers it.
pub(crate) fn offset_at(field: &web_sys::Element, x: i32, y: i32) -> u32 {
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
