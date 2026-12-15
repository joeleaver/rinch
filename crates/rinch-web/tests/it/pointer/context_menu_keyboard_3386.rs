//! Which `contextmenu` the keyboard sent, and the repeat of a right press
//! outside an open `ContextMenu`, in a real browser (#3386, after #2170).
//!
//! The menu key and Shift+F10 send `contextmenu` to the focused element. The
//! event rarely says so (Chrome's has `button` -1; Firefox's and WebKit's look
//! like a press of a button, with none held; a page script's, or an older
//! WebKit's, is a plain `MouseEvent`). So the press of the key just before it
//! counts too
//! (`event_delegation/context_menu.rs`): a `ContextMenu` opened so focuses its
//! first item, and one with `open_on_menu_key: false` ignores it, while a
//! pointer press in between, another key, or a press the page prevented leaves
//! the `contextmenu` the pointer's.
//!
//! A right press outside an open menu closes it and is delivered again to what
//! is under the point (`events::repeat_press`), so a second target opens its
//! own menu there, as Chrome re-opens its menu on the new target
//! (`context_menu_repeat_press_3488.rs` has the rest of that press). These are synthetic events, so the browser opens no menu of its own
//! and sends no `contextmenu` for a key: each test sends the one it would.

use crate::page_frame::page_test;
use rinch_core::dom::{NodeHandle, RenderScope};
use rinch_core::element::ThemeProviderProps;
use rinch_core::{Component, Signal};
use rinch_web::RootHandle;
use std::cell::Cell;
use std::rc::Rc;
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::Closure;

const HOST_MARKER: &str = "data-ctxmenu-3386-host";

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

/// The id of the focused element, or `""`.
fn active_id() -> String {
    document()
        .active_element()
        .map(|e| e.id())
        .unwrap_or_default()
}

/// The `opened` signals of the two menus, `a` and `b`.
type MenuSignals = (Signal<bool>, Signal<bool>);

/// Two menus, `a` and `b`, each a focusable target (a button, fixed in the
/// top-left of the page) and two items. The rest of the page is empty.
struct Fixture {
    root: RootHandle,
    host: web_sys::Element,
    a: Signal<bool>,
    b: Signal<bool>,
}

impl Fixture {
    fn mount(open_on_menu_key: bool) -> Self {
        purge();
        rinch_web::set_suppress_native_context_menu(false);
        let host = document().create_element("div").unwrap();
        host.set_attribute(HOST_MARKER, "").unwrap();
        document().body().unwrap().append_child(&host).unwrap();
        let signals: Rc<Cell<Option<MenuSignals>>> = Rc::new(Cell::new(None));
        let out = signals.clone();
        let root = rinch_web::mount_into(
            &host,
            ThemeProviderProps::default(),
            move |scope: &mut RenderScope| -> NodeHandle {
                let wrap = scope.create_element("div");
                let mut opened = Vec::new();
                for (name, left) in [("a", 20), ("b", 200)] {
                    let target = scope.create_element("button");
                    target.set_attribute("id", &format!("target-{name}"));
                    target.set_attribute(
                        "style",
                        &format!(
                            "position: fixed; top: 20px; left: {left}px; width: 120px; height: 40px"
                        ),
                    );
                    let items = scope.create_element("div");
                    for i in 1..=2 {
                        let item = scope.create_element("button");
                        item.set_attribute("id", &format!("{name}-{i}"));
                        item.set_attribute("class", "rinch-dropdown-menu__item");
                        item.set_attribute("style", "display: block; width: 100px; height: 24px");
                        items.append_child(&item);
                    }
                    let cm = rinch::components::ContextMenu {
                        open_on_menu_key,
                        ..Default::default()
                    };
                    opened.push(cm.opened);
                    wrap.append_child(&cm.render(scope, &[target, items]));
                }
                out.set(Some((opened[0], opened[1])));
                wrap
            },
        );
        let (a, b) = signals.get().unwrap();
        Self { root, host, a, b }
    }

    fn close_all(&self) {
        self.a.set(false);
        self.b.set(false);
    }

    fn teardown(self) {
        self.close_all();
        self.root.unmount();
        self.host.remove();
        purge();
    }
}

/// A `keydown` of `key` on `el`, with Shift when `shift`.
fn key(el: &web_sys::Element, name: &str, key: &str, shift: bool) -> web_sys::KeyboardEvent {
    let init = web_sys::KeyboardEventInit::new();
    init.set_bubbles(true);
    init.set_cancelable(true);
    init.set_key(key);
    init.set_code(key);
    init.set_shift_key(shift);
    let ev = web_sys::KeyboardEvent::new_with_keyboard_event_init_dict(name, &init).unwrap();
    el.dispatch_event(&ev).unwrap();
    ev
}

/// A plain `MouseEvent` `contextmenu` on `el` at its centre: what Safari sends
/// for the menu key, and for a right press too.
fn plain_contextmenu(el: &web_sys::Element) -> web_sys::MouseEvent {
    contextmenu_at(el, centre(el), 2)
}

fn contextmenu_at(el: &web_sys::Element, (x, y): (i32, i32), button: i16) -> web_sys::MouseEvent {
    let init = web_sys::MouseEventInit::new();
    init.set_bubbles(true);
    init.set_cancelable(true);
    init.set_button(button);
    init.set_client_x(x);
    init.set_client_y(y);
    let ev = web_sys::MouseEvent::new_with_mouse_event_init_dict("contextmenu", &init).unwrap();
    el.dispatch_event(&ev).unwrap();
    ev
}

/// The press half of a right press at `(x, y)` on `el`: `pointerdown`, then
/// `mousedown`, as a browser sends them ahead of its `contextmenu`.
fn right_press_down(el: &web_sys::Element, (x, y): (i32, i32)) {
    let init = web_sys::PointerEventInit::new();
    init.set_bubbles(true);
    init.set_cancelable(true);
    init.set_pointer_id(1);
    init.set_is_primary(true);
    init.set_pointer_type("mouse");
    init.set_button(2);
    init.set_buttons(2);
    init.set_client_x(x);
    init.set_client_y(y);
    let ev = web_sys::PointerEvent::new_with_event_init_dict("pointerdown", &init).unwrap();
    el.dispatch_event(&ev).unwrap();
    let init = web_sys::MouseEventInit::new();
    init.set_bubbles(true);
    init.set_cancelable(true);
    init.set_button(2);
    init.set_buttons(2);
    init.set_client_x(x);
    init.set_client_y(y);
    let ev = web_sys::MouseEvent::new_with_mouse_event_init_dict("mousedown", &init).unwrap();
    el.dispatch_event(&ev).unwrap();
}

/// A whole right press at `(x, y)`: the press on what is under the point,
/// then its `contextmenu` on what is under it after the press's handlers, as
/// the browser hit-tests it again (#3488). Returns where the press landed.
fn right_click_at(point: (i32, i32)) -> web_sys::Element {
    let el = document()
        .element_from_point(point.0 as f32, point.1 as f32)
        .expect("something under the point");
    right_press_down(&el, point);
    let menu_target = document()
        .element_from_point(point.0 as f32, point.1 as f32)
        .expect("something under the point after the press");
    contextmenu_at(&menu_target, point, 2);
    el
}

/// The menu key or Shift+F10, then the browser's plain `MouseEvent`
/// `contextmenu` for it, on the focused target: the menu opens with its first
/// item focused. Before #3386 only a `PointerEvent` with an empty
/// `pointerType` was the keyboard's, so here the target kept the focus. On
/// Windows the menu key's menu comes after its release instead, which marks it
/// too. Kills: not marking on the key; marking only one of the two chords; not
/// marking on the release.
#[page_test]
fn a_plain_mouse_event_after_the_menu_key_is_the_keyboards() {
    let f = Fixture::mount(true);
    let target = by_id("target-a");
    for (k, shift) in [("ContextMenu", false), ("F10", true)] {
        f.close_all();
        target.focus().unwrap();
        assert_eq!(active_id(), "target-a", "{k}: positive control, focused");
        key(&target, "keydown", k, shift);
        let ev = plain_contextmenu(&target);
        assert!(f.a.get(), "{k}: the menu opened");
        assert!(ev.default_prevented(), "{k}: the handler took the event");
        assert_eq!(
            active_id(),
            "a-1",
            "{k}: a menu the keyboard opened focuses its first item"
        );
    }
    // Windows: press, release, then the menu. A pointer press in between drops
    // the press's mark, so only the release can make it the keyboard's.
    f.close_all();
    target.focus().unwrap();
    key(&target, "keydown", "ContextMenu", false);
    right_press_down(&target, centre(&target));
    target.focus().unwrap();
    key(&target, "keyup", "ContextMenu", false);
    plain_contextmenu(&target);
    assert!(f.a.get(), "release: the menu opened");
    assert_eq!(
        active_id(),
        "a-1",
        "release: the menu key's release marks the menu that follows it"
    );
    f.teardown();
}

/// A `PointerEvent` `contextmenu` on the focused target with no key seen (a
/// page's earlier `window` listener hid it from rinch), built with `init`.
fn pointer_contextmenu(
    target: &web_sys::Element,
    init: &web_sys::PointerEventInit,
) -> web_sys::PointerEvent {
    let (x, y) = centre(target);
    init.set_bubbles(true);
    init.set_cancelable(true);
    init.set_client_x(x);
    init.set_client_y(y);
    let ev = web_sys::PointerEvent::new_with_event_init_dict("contextmenu", init).unwrap();
    target.dispatch_event(&ev).unwrap();
    ev
}

/// Chrome's key, as Chrome 159 sends it (measured with trusted input): a
/// `PointerEvent` whose `pointerType` is `"mouse"`, with `button` -1 and no
/// button held. With no key seen it is still the keyboard's: no pointer
/// sends `button` -1. Before #3491 only an empty `pointerType` counted, which
/// no engine sends, so here the menu focused nothing. Kills: not reading
/// `button` -1.
#[page_test]
fn chromes_key_contextmenu_is_the_keyboards_with_no_key_seen() {
    let f = Fixture::mount(true);
    let target = by_id("target-a");
    target.focus().unwrap();
    let init = web_sys::PointerEventInit::new();
    init.set_pointer_type("mouse");
    init.set_pointer_id(1);
    init.set_button(-1);
    pointer_contextmenu(&target, &init);
    assert!(f.a.get(), "the menu opened");
    assert_eq!(active_id(), "a-1", "and its first item has the focus");
    f.teardown();
}

/// A right-click whose button is still held (Linux, macOS: the menu follows
/// the press) is the pointer's, whatever the mark says. A mark stays armed by
/// a chord that sends no menu (Shift+ContextMenu in Chrome); if a page's
/// earlier `window` listener then hides the right-click's press from rinch,
/// nothing drops the mark. Before #3491 that right-click read as the
/// keyboard's and focused the menu's first item. Firefox's key, `button` 0
/// with nothing held after the key, is still the keyboard's. Kills: the mark
/// beating a held button; reading a held button where none is.
#[page_test]
fn a_held_button_beats_a_stale_mark() {
    let f = Fixture::mount(true);
    let target = by_id("target-a");
    for (case, init) in [
        ("PointerEvent", {
            let i = web_sys::PointerEventInit::new();
            i.set_pointer_type("mouse");
            i.set_pointer_id(1);
            i.set_button(2);
            i.set_buttons(2);
            Some(i)
        }),
        ("plain MouseEvent", None),
    ] {
        f.close_all();
        target.focus().unwrap();
        key(&target, "keydown", "ContextMenu", true);
        match init {
            Some(init) => {
                pointer_contextmenu(&target, &init);
            }
            None => {
                let init = web_sys::MouseEventInit::new();
                init.set_bubbles(true);
                init.set_cancelable(true);
                init.set_button(2);
                init.set_buttons(2);
                let ev = web_sys::MouseEvent::new_with_mouse_event_init_dict("contextmenu", &init)
                    .unwrap();
                target.dispatch_event(&ev).unwrap();
            }
        }
        assert!(f.a.get(), "{case}: positive control, the menu opened");
        assert_eq!(
            active_id(),
            "target-a",
            "{case}: a right-click with its button held focuses nothing"
        );
    }
    f.close_all();
    target.focus().unwrap();
    key(&target, "keydown", "ContextMenu", false);
    let init = web_sys::PointerEventInit::new();
    init.set_pointer_type("mouse");
    init.set_pointer_id(1);
    init.set_button(0);
    pointer_contextmenu(&target, &init);
    assert_eq!(
        active_id(),
        "a-1",
        "Firefox's key after the key is the keyboard's"
    );
    f.teardown();
}

/// Shift+F10's release marks the menu that follows it when its press sent
/// none, as the menu key's does (Windows can send it after the release). A
/// pointer press in between drops the press's mark; Shift may be up before
/// F10 is. F10 pressed without Shift marks nothing on its release. Before
/// #3491 only the menu key's release marked. Kills: not marking on F10's
/// release; marking every F10 release.
#[page_test]
fn shift_f10s_release_marks_the_menu_after_it() {
    let f = Fixture::mount(true);
    let target = by_id("target-a");
    target.focus().unwrap();
    key(&target, "keydown", "F10", true);
    right_press_down(&target, centre(&target));
    target.focus().unwrap();
    key(&target, "keyup", "F10", false);
    plain_contextmenu(&target);
    assert!(f.a.get(), "positive control: the menu opened");
    assert_eq!(active_id(), "a-1", "the release marked it the keyboard's");

    // F10 alone, after another key: its release marks nothing.
    f.close_all();
    target.focus().unwrap();
    key(&target, "keydown", "F10", false);
    key(&target, "keyup", "F10", false);
    plain_contextmenu(&target);
    assert!(f.a.get(), "positive control: the menu opened");
    assert_eq!(
        active_id(),
        "target-a",
        "a plain F10's release marks nothing"
    );
    f.teardown();
}

/// An empty `pointerType` still counts with no key seen: what the Pointer
/// Events spec asks of a key's `contextmenu` (a menu key whose `keydown` a
/// page's earlier `window` listener hid from rinch).
#[page_test]
fn a_pointer_event_with_no_pointer_type_is_the_keyboards() {
    let f = Fixture::mount(true);
    let target = by_id("target-a");
    target.focus().unwrap();
    let (x, y) = centre(&target);
    let init = web_sys::PointerEventInit::new();
    init.set_bubbles(true);
    init.set_cancelable(true);
    init.set_pointer_type("");
    init.set_client_x(x);
    init.set_client_y(y);
    let ev = web_sys::PointerEvent::new_with_event_init_dict("contextmenu", &init).unwrap();
    target.dispatch_event(&ev).unwrap();
    assert!(f.a.get(), "the menu opened");
    assert_eq!(active_id(), "a-1", "and its first item has the focus");
    f.teardown();
}

/// What leaves a `contextmenu` the pointer's: no key at all; a pointer press
/// after the key (the user moved on to the mouse, and the `contextmenu` is that
/// press's); another key after it; a key whose `keydown` the page prevented
/// (the browser sends no menu for it); and a `contextmenu` after one that
/// already spent the key, or after the release of a press that sent its menu.
/// A pointer's menu focuses nothing. Kills: a mark that survives a pointer
/// press, another key, a prevented press, or its own `contextmenu`; a release
/// that marks after its press's menu.
#[page_test]
fn a_pointer_press_another_key_or_a_prevented_key_leaves_it_the_pointers() {
    let f = Fixture::mount(true);
    let target = by_id("target-a");
    let at = centre(&target);
    let opened_by_pointer = |case: &str| {
        assert!(f.a.get(), "{case}: positive control, the menu opened");
        assert_eq!(
            active_id(),
            "target-a",
            "{case}: a menu the pointer opened focuses nothing"
        );
        f.close_all();
        target.focus().unwrap();
    };
    target.focus().unwrap();

    plain_contextmenu(&target);
    opened_by_pointer("no key");

    key(&target, "keydown", "ContextMenu", false);
    right_press_down(&target, at);
    target.focus().unwrap();
    plain_contextmenu(&target);
    opened_by_pointer("a pointer press after the key");

    key(&target, "keydown", "ContextMenu", false);
    key(&target, "keydown", "a", false);
    plain_contextmenu(&target);
    opened_by_pointer("another key after it");

    let prevent = Closure::<dyn Fn(web_sys::Event)>::new(|e: web_sys::Event| e.prevent_default());
    target
        .add_event_listener_with_callback("keydown", prevent.as_ref().unchecked_ref())
        .unwrap();
    let pressed = key(&target, "keydown", "ContextMenu", false);
    target
        .remove_event_listener_with_callback("keydown", prevent.as_ref().unchecked_ref())
        .unwrap();
    assert!(pressed.default_prevented(), "positive control: prevented");
    plain_contextmenu(&target);
    opened_by_pointer("a prevented key");

    key(&target, "keydown", "ContextMenu", false);
    plain_contextmenu(&target);
    assert_eq!(active_id(), "a-1", "positive control: the key's own menu");
    f.close_all();
    target.focus().unwrap();
    plain_contextmenu(&target);
    opened_by_pointer("a second contextmenu after the key's");

    // Linux and macOS: the press sends the menu, so its release marks nothing.
    key(&target, "keydown", "ContextMenu", false);
    plain_contextmenu(&target);
    assert_eq!(active_id(), "a-1", "positive control: the press's menu");
    f.close_all();
    target.focus().unwrap();
    key(&target, "keyup", "ContextMenu", false);
    plain_contextmenu(&target);
    opened_by_pointer("a contextmenu after the release of a press that sent one");
    f.teardown();
}

/// `open_on_menu_key: false` ignores the key's plain `MouseEvent`
/// `contextmenu`: nothing opens, and the event is still taken (the target
/// keeps its handler for the right press). A right press still opens it.
/// Before #3386 the key read as a right press here and opened the menu.
#[page_test]
fn open_on_menu_key_false_ignores_the_keys_plain_mouse_event() {
    let f = Fixture::mount(false);
    let target = by_id("target-a");
    target.focus().unwrap();
    for (k, shift) in [("ContextMenu", false), ("F10", true)] {
        key(&target, "keydown", k, shift);
        let ev = plain_contextmenu(&target);
        assert!(!f.a.get(), "{k}: the key opens nothing");
        assert!(ev.default_prevented(), "{k}: and the event is still taken");
    }
    right_click_at(centre(&target));
    assert!(f.a.get(), "positive control: a right press opens it");
    f.teardown();
}

/// The web repeat press: a right press outside an open menu lands on its
/// overlay, which closes the menu and runs the `data-oncontextmenu` under the
/// point, so the other target opens its own menu there. On an empty spot
/// nothing opens. From the keyboard there is no repeat: the menu only closes.
/// Kills: no repeat; a keyboard `contextmenu` read as the pointer's (the menu
/// then repeats). It does not pin the delegation's own `!from_keyboard`
/// guard: the ContextMenu component already takes no repeat press when its
/// menu came from the keyboard (`context_menu/render.rs`).
#[page_test]
fn a_right_press_outside_an_open_menu_reopens_on_what_is_under_it() {
    let f = Fixture::mount(true);
    let a = by_id("target-a");
    let b = by_id("target-b");
    let (a_at, b_at) = (centre(&a), centre(&b));

    right_click_at(a_at);
    assert!(f.a.get(), "positive control: a opened");
    let hit = right_click_at(b_at);
    assert!(
        hit.class_name()
            .split_whitespace()
            .any(|c| c == "rinch-context-menu__overlay"),
        "positive control: the press landed on a's overlay, found <{} class={:?}>",
        hit.tag_name(),
        hit.class_name()
    );
    assert!(!f.a.get(), "a closed");
    assert!(f.b.get(), "b opened under the point");

    let empty = (600, 400);
    let hit = right_click_at(empty);
    assert!(
        hit.class_name()
            .split_whitespace()
            .any(|c| c == "rinch-context-menu__overlay"),
        "positive control: on b's overlay"
    );
    assert!(!f.a.get() && !f.b.get(), "an empty spot opens nothing");

    right_click_at(a_at);
    assert!(f.a.get(), "positive control: a opened again");
    let overlay = document()
        .element_from_point(b_at.0 as f32, b_at.1 as f32)
        .unwrap();
    key(&overlay, "keydown", "ContextMenu", false);
    contextmenu_at(&overlay, b_at, 0);
    assert!(!f.a.get(), "the keyboard's contextmenu closes a");
    assert!(!f.b.get(), "and runs nothing under the point");
    f.teardown();
}
