//! A `RenderSurface`'s raw input in the browser (issue #3893): one stream, in
//! order, ahead of everything rinch and the page do with the events.
//!
//! The events are scripted, so the browser's own half is played as in
//! `pointer_lock_2092.rs`: no trusted gesture, no real capture. What each
//! stream should be is the router's own tables (`crates/rinch/src/raw_input/
//! tests`); here it is that the page's events reach it, whole and first.
//!
//! ```text
//! CHROMEDRIVER=/path/to/chromedriver \
//!   cargo test -p rinch-web --target wasm32-unknown-unknown --test it -- pointer::raw_input_3893::
//! ```

use std::sync::{Arc, Mutex};

use crate::page_frame::page_test;
use rinch::raw_input::{RawInput, RawInputControl, RawInputOptions, RawKeys};
use rinch::render_surface::{RenderSurface, SurfaceEvent, create_render_surface};
use rinch_core::Component;
use rinch_core::dom::RenderScope;
use rinch_core::element::ThemeProviderProps;
use rinch_web::RootHandle;
use wasm_bindgen::prelude::*;

type Log = Arc<Mutex<Vec<String>>>;

fn window() -> web_sys::Window {
    web_sys::window().unwrap()
}

fn document() -> web_sys::Document {
    window().document().unwrap()
}

fn body() -> web_sys::HtmlElement {
    document().body().unwrap()
}

fn say(input: &RawInput) -> Option<String> {
    Some(match input {
        RawInput::PointerMoved { at, .. } => format!("move {},{}", at.0, at.1),
        RawInput::Motion { delta, .. } => format!("motion {},{}", delta.0, delta.1),
        RawInput::Button {
            button,
            pressed,
            at,
            ..
        } => {
            let way = if *pressed { "down" } else { "up" };
            format!("{way} {button:?} {},{}", at.0, at.1)
        }
        RawInput::Wheel { delta, at, .. } => format!("wheel {} at {},{}", delta.1, at.0, at.1),
        RawInput::Touch { id, phase, at, .. } => format!("touch {id} {phase:?} {},{}", at.0, at.1),
        RawInput::Key {
            code,
            text,
            repeat,
            pressed,
            ..
        } => match (pressed, repeat) {
            (true, false) => format!("keydown {code} {}", text.as_deref().unwrap_or("-")),
            (true, true) => format!("keyrepeat {code}"),
            (false, _) => format!("keyup {code}"),
        },
        // Its first size comes when the browser's observer says so.
        RawInput::Resized { .. } => return None,
        other => format!("{other:?}"),
    })
}

/// A 200×100 surface at (50, 50), what its raw handler heard, and in the same
/// log, marked, what everyone after it heard.
struct Mounted {
    root: Option<RootHandle>,
    host: web_sys::Element,
    canvas: web_sys::Element,
    control: RawInputControl,
    log: Log,
}

/// What the handler does itself when it hears the event `say` words so.
type Act = (&'static str, fn(&RawInputControl));

async fn mount_with(options: RawInputOptions, style: &str, act: Option<Act>) -> Mounted {
    let surface = create_render_surface();
    let log = Log::default();
    let sink = log.clone();
    surface.set_event_handler(move |e| {
        if !matches!(
            e,
            SurfaceEvent::MouseEnter { .. } | SurfaceEvent::MouseLeave
        ) {
            sink.lock().unwrap().push(format!("ORDINARY {e:?}"));
        }
    });
    let sink = log.clone();
    let own: Arc<Mutex<Option<RawInputControl>>> = Arc::default();
    let mine = own.clone();
    let control = surface.set_raw_input_handler(options, move |input| {
        let Some(line) = say(input) else { return };
        if let Some((on, act)) = act
            && line == on
            && let Some(control) = &*mine.lock().unwrap()
        {
            act(control);
        }
        sink.lock().unwrap().push(line);
    });
    *own.lock().unwrap() = Some(control.clone());

    let host = document().create_element("div").unwrap();
    let style =
        format!("position: fixed; left: 50px; top: 50px; width: 200px; height: 100px; {style}");
    host.set_attribute("style", &style).unwrap();
    body().append_child(&host).unwrap();
    let id = surface.id();
    let sink = log.clone();
    let root = rinch_web::mount_into(
        &host,
        ThemeProviderProps::default(),
        move |scope: &mut RenderScope| {
            let sink = sink.clone();
            rinch_core::set_keyboard_interceptor(move |k| {
                sink.lock().unwrap().push(format!("INTERCEPTOR {}", k.code));
                false
            });
            RenderSurface {
                surface: Some(surface.clone()),
            }
            .render(scope, &[])
        },
    );
    let _ = wasm_bindgen_futures::JsFuture::from(js_sys::Promise::resolve(&JsValue::NULL)).await;
    let canvas = document()
        .get_element_by_id(&format!("rinch-surface-{id}"))
        .expect("the surface's canvas");
    Mounted {
        root: Some(root),
        host,
        canvas,
        control,
        log,
    }
}

async fn mount() -> Mounted {
    mount_with(RawInputOptions::default(), "", None).await
}

/// A pointer event to be: `mouse("pointerdown", (60, 70)).buttons(0, 1)`.
struct Pointer {
    name: &'static str,
    init: web_sys::PointerEventInit,
}

fn pointer(name: &'static str, kind: &str, id: i32, (x, y): (i32, i32)) -> Pointer {
    let init = web_sys::PointerEventInit::new();
    init.set_bubbles(true);
    init.set_cancelable(true);
    init.set_pointer_type(kind);
    init.set_pointer_id(id);
    init.set_is_primary(true);
    init.set_client_x(x);
    init.set_client_y(y);
    init.set_button(-1);
    Pointer { name, init }
}

fn mouse(name: &'static str, at: (i32, i32)) -> Pointer {
    pointer(name, "mouse", 1, at)
}

impl Pointer {
    fn buttons(self, button: i16, buttons: u16) -> Self {
        self.init.set_button(button);
        self.init.set_buttons(buttons);
        self
    }

    fn event(&self) -> web_sys::PointerEvent {
        web_sys::PointerEvent::new_with_event_init_dict(self.name, &self.init).unwrap()
    }

    fn at(&self, target: &web_sys::EventTarget) {
        target.dispatch_event(&self.event()).unwrap();
    }
}

fn key_event(name: &str, code: &str, key: &str, init: web_sys::KeyboardEventInit) -> bool {
    init.set_bubbles(true);
    init.set_cancelable(true);
    init.set_code(code);
    init.set_key(key);
    let ev = web_sys::KeyboardEvent::new_with_keyboard_event_init_dict(name, &init).unwrap();
    let target = document().active_element().unwrap_or_else(|| body().into());
    target.dispatch_event(&ev).unwrap();
    ev.default_prevented()
}

/// Whether the page's default for the key was prevented.
fn key(name: &str, code: &str, key: &str) -> bool {
    key_event(name, code, key, web_sys::KeyboardEventInit::new())
}

/// The window's own focus change.
fn window_focus(name: &str) {
    let ev = web_sys::FocusEvent::new(name).unwrap();
    window().dispatch_event(&ev).unwrap();
}

impl Mounted {
    fn take(&self) -> Vec<String> {
        std::mem::take(&mut *self.log.lock().unwrap())
    }

    /// What was heard, without the interceptor's half.
    fn heard(&self) -> Vec<String> {
        let mut all = self.take();
        all.retain(|l| !l.starts_with("INTERCEPTOR"));
        all
    }

    /// A left press at (60, 70), the surface's (10, 20), and its telling.
    fn press(&self) {
        self.press_hears(&["Entered", "KeyboardGained", "down Left 10,20"]);
    }

    fn press_hears(&self, want: &[&str]) {
        mouse("pointerdown", (60, 70))
            .buttons(0, 1)
            .at(&self.canvas);
        assert_eq!(self.heard(), want);
    }

    fn teardown(mut self) {
        if let Some(root) = self.root.take() {
            root.unmount();
        }
        rinch_core::clear_keyboard_interceptor();
        // The module's tests share a page: the next finds no mouse in it, and
        // no button down.
        mouse("pointercancel", (0, 0)).at(&body());
        mouse("pointerout", (0, 0)).at(&body());
        self.host.remove();
    }
}

/// Everything in one order, each event ahead of rinch's own dispatch, and
/// none of it again to the ordinary handler.
#[page_test]
async fn one_stream_in_order_and_the_ordinary_handler_hears_none_of_it() {
    let m = mount().await;
    mouse("pointermove", (55, 60)).at(&m.canvas);
    mouse("pointerdown", (60, 70)).buttons(0, 1).at(&m.canvas);
    key("keydown", "KeyW", "w");
    mouse("pointermove", (80, 70)).buttons(-1, 1).at(&m.canvas);
    let wheel = web_sys::WheelEventInit::new();
    wheel.set_bubbles(true);
    wheel.set_cancelable(true);
    wheel.set_client_x(80);
    wheel.set_client_y(70);
    wheel.set_delta_y(3.0);
    wheel.set_delta_mode(web_sys::WheelEvent::DOM_DELTA_LINE);
    let wheel = web_sys::WheelEvent::new_with_event_init_dict("wheel", &wheel).unwrap();
    m.canvas.dispatch_event(&wheel).unwrap();
    assert!(wheel.default_prevented(), "the page does not scroll");
    key("keyup", "KeyW", "w");
    mouse("pointerup", (80, 70)).buttons(0, 0).at(&m.canvas);
    assert_eq!(
        m.take(),
        [
            "Entered",
            "move 5,10",
            "KeyboardGained",
            "down Left 10,20",
            "keydown KeyW w",
            "INTERCEPTOR KeyW",
            "move 30,20",
            "wheel 120 at 30,20",
            "keyup KeyW",
            "INTERCEPTOR KeyW",
            "up Left 30,20",
        ]
    );
    m.teardown();
}

/// Without a raw handler nothing changes; with one taken off, the ordinary
/// handler hears again.
#[page_test]
async fn a_removed_handler_gives_the_surface_its_ordinary_events_back() {
    let m = mount().await;
    m.press();
    m.control.remove();
    mouse("pointerup", (60, 70)).buttons(0, 0).at(&m.canvas);
    assert_eq!(m.heard(), [""; 0], "the press was the raw handler's");
    mouse("pointerdown", (60, 70)).buttons(0, 1).at(&m.canvas);
    let heard = m.heard();
    assert_eq!(heard.len(), 1, "{heard:?}");
    assert!(heard[0].starts_with("ORDINARY MouseDown"), "{heard:?}");
    m.teardown();
}

/// Every step of a coalesced move, in the surface's own pixels under a
/// `scale`.
#[page_test]
async fn coalesced_moves_arrive_one_by_one_under_a_scale() {
    let m = mount_with(
        RawInputOptions::default(),
        "transform: scale(2); transform-origin: 0 0;",
        None,
    )
    .await;
    let steps = js_sys::Array::new();
    for x in [70, 80, 90] {
        steps.push(&mouse("pointermove", (x, 70)).event());
    }
    let whole = mouse("pointermove", (90, 70));
    js_sys::Reflect::set(&whole.init, &"coalescedEvents".into(), &steps).unwrap();
    whole.at(&m.canvas);
    assert_eq!(
        m.heard(),
        ["Entered", "move 10,10", "move 15,10", "move 20,10"]
    );
    m.teardown();
}

/// Something of the page's over the surface is not the surface, but a press
/// begun on the surface keeps the pointer across it.
#[page_test]
async fn an_element_over_the_surface_is_a_hole_until_a_press_holds_the_pointer() {
    let m = mount().await;
    let over = document().create_element("button").unwrap();
    over.set_attribute(
        "style",
        "position: fixed; left: 150px; top: 50px; width: 50px; height: 100px;",
    )
    .unwrap();
    body().append_child(&over).unwrap();

    mouse("pointermove", (60, 70)).at(&m.canvas);
    mouse("pointermove", (160, 70)).at(&over);
    mouse("pointerdown", (160, 70)).buttons(0, 1).at(&over);
    mouse("pointerup", (160, 70)).buttons(0, 0).at(&over);
    assert_eq!(m.heard(), ["Entered", "move 10,20", "Left"]);

    m.press();
    // Captured, the browser names the canvas; scripted, the button.
    mouse("pointermove", (160, 70)).buttons(-1, 1).at(&over);
    mouse("pointerup", (160, 70)).buttons(0, 0).at(&over);
    assert_eq!(m.heard(), ["move 110,20", "up Left 110,20", "Left"]);
    over.remove();
    m.teardown();
}

/// A press elsewhere takes the keyboard, and the held key comes up first.
#[page_test]
async fn a_press_elsewhere_takes_the_keyboard() {
    let m = mount().await;
    m.press();
    mouse("pointerup", (60, 70)).buttons(0, 0).at(&m.canvas);
    key("keydown", "KeyW", "w");
    m.take();
    mouse("pointerdown", (400, 300)).buttons(0, 1).at(&body());
    assert_eq!(m.heard(), ["keyup KeyW", "KeyboardLost", "Left"]);
    key("keyup", "KeyW", "w");
    key("keydown", "KeyA", "a");
    assert_eq!(m.heard(), [""; 0]);
    m.teardown();
}

/// So does an element of the page taking the browser's focus.
#[page_test]
async fn a_field_taking_the_focus_takes_the_keyboard() {
    let m = mount().await;
    let field: web_sys::HtmlElement = document()
        .create_element("input")
        .unwrap()
        .dyn_into()
        .unwrap();
    body().append_child(&field).unwrap();
    // It has the focus when the surface is pressed: the press still gives
    // the surface the keyboard, the browser's `mousedown` being yet to come.
    field.focus().unwrap();
    m.press();
    field.blur().unwrap();
    key("keydown", "KeyW", "w");
    assert_eq!(m.heard(), ["keydown KeyW w"]);

    field.focus().unwrap();
    // A browser window in the background fires no focus event of its own.
    field
        .dispatch_event(&web_sys::FocusEvent::new("focus").unwrap())
        .unwrap();
    assert_eq!(m.heard(), ["keyup KeyW", "KeyboardLost"]);
    key("keydown", "KeyA", "a");
    assert_eq!(m.heard(), [""; 0], "typed into the field");
    field.remove();
    m.teardown();
}

/// Exclusive keys stop at the surface: not rinch's, not the page's, no
/// default; and the release of one is as much its own.
#[page_test]
async fn exclusive_keys_reach_nobody_else() {
    let options = RawInputOptions {
        keys: RawKeys::Exclusive,
        ..Default::default()
    };
    let m = mount_with(options, "", None).await;
    assert!(!key("keydown", "KeyQ", "q"), "not the surface's yet");
    key("keyup", "KeyQ", "q");
    assert_eq!(m.take(), ["INTERCEPTOR KeyQ", "INTERCEPTOR KeyQ"]);
    m.press();
    assert!(key("keydown", "KeyW", "w"));
    let repeat = web_sys::KeyboardEventInit::new();
    repeat.set_repeat(true);
    assert!(key_event("keydown", "KeyW", "w", repeat));
    assert!(key("keyup", "KeyW", "w"));
    let ctrl = web_sys::KeyboardEventInit::new();
    ctrl.set_ctrl_key(true);
    assert!(key_event("keydown", "KeyS", "s", ctrl));
    assert_eq!(
        m.take(),
        [
            "keydown KeyW w",
            "keyrepeat KeyW",
            "keyup KeyW",
            "keydown KeyS -"
        ]
    );
    m.teardown();
}

/// A key an input method is composing with is the input method's.
#[page_test]
async fn a_composing_key_is_not_the_surfaces() {
    let m = mount().await;
    m.press();
    let composing = web_sys::KeyboardEventInit::new();
    composing.set_is_composing(true);
    key_event("keydown", "KeyA", "a", composing);
    key("keydown", "KeyA", "Process");
    assert!(!m.take().iter().any(|l| l.starts_with("key")));
    m.teardown();
}

/// The window's blur with a key and a button down: both come up, then the
/// keyboard goes; its focus gives the keyboard back, the key stays up.
#[page_test]
async fn a_blur_releases_what_is_held() {
    let m = mount().await;
    m.press();
    key("keydown", "KeyW", "w");
    m.take();
    window_focus("blur");
    let mut heard = m.heard();
    let lost = heard.iter().position(|l| l == "KeyboardLost").unwrap();
    assert!(heard.iter().position(|l| l == "keyup KeyW").unwrap() < lost);
    heard.sort();
    assert_eq!(heard, ["KeyboardLost", "keyup KeyW", "up Left 10,20"]);
    window_focus("focus");
    assert_eq!(m.heard(), ["KeyboardGained"]);
    key("keyup", "KeyW", "w");
    assert_eq!(m.heard(), [""; 0]);
    // The press that brings the page its focus comes before the focus event.
    window_focus("blur");
    m.heard();
    mouse("pointerdown", (60, 70)).buttons(0, 1).at(&m.canvas);
    assert_eq!(m.heard(), ["KeyboardGained", "down Left 10,20"]);
    m.teardown();
}

/// What a handler does to the page is told behind the event it is hearing, not
/// lost.
#[page_test]
async fn a_focus_lost_inside_a_handler_is_told_after_it() {
    let blur: Act = ("down Left 10,20", |_| window_focus("blur"));
    let m = mount_with(RawInputOptions::default(), "", Some(blur)).await;
    m.press_hears(&[
        "Entered",
        "KeyboardGained",
        "down Left 10,20",
        "up Left 10,20",
        "KeyboardLost",
    ]);
    m.teardown();
}

/// A chord's second button comes as a `pointermove`; a release the page never
/// got is made up at the next move with nothing down.
#[page_test]
async fn chorded_and_missed_buttons() {
    let m = mount().await;
    m.press();
    mouse("pointermove", (60, 70)).buttons(2, 3).at(&m.canvas);
    mouse("pointermove", (60, 70)).buttons(2, 1).at(&m.canvas);
    let mut heard = m.heard();
    heard.retain(|l| !l.starts_with("move"));
    assert_eq!(heard, ["down Right 10,20", "up Right 10,20"]);
    // An older WebKit names the left button on a plain move of its drag.
    mouse("pointermove", (62, 70)).buttons(0, 1).at(&m.canvas);
    mouse("pointermove", (60, 70)).buttons(0, 1).at(&m.canvas);
    assert_eq!(m.heard(), ["move 12,20", "move 10,20"]);
    mouse("pointermove", (70, 70)).at(&m.canvas);
    assert_eq!(m.heard(), ["up Left 10,20", "move 20,20"]);
    m.teardown();
}

/// Fingers are touches, never buttons; the browser taking one away cancels
/// it.
#[page_test]
async fn fingers_are_touches() {
    let m = mount().await;
    let finger = |name, id, at| pointer(name, "touch", id, at);
    finger("pointerdown", 10, (60, 70))
        .buttons(0, 1)
        .at(&m.canvas);
    finger("pointerdown", 11, (90, 70))
        .buttons(0, 1)
        .at(&m.canvas);
    finger("pointermove", 11, (300, 70))
        .buttons(-1, 1)
        .at(&m.canvas);
    finger("pointerup", 10, (60, 70))
        .buttons(0, 0)
        .at(&m.canvas);
    finger("pointercancel", 11, (300, 70)).at(&m.canvas);
    assert_eq!(
        m.heard(),
        [
            "KeyboardGained",
            "touch 10 Started 10,20",
            "touch 11 Started 40,20",
            "touch 11 Moved 250,20",
            "touch 10 Ended 10,20",
            "touch 11 Cancelled 250,20",
        ]
    );
    m.teardown();
}

/// Play the browser: `document.pointerLockElement` answers `element`, and a
/// `pointerlockchange` says it changed.
fn browser_holds(element: Option<&web_sys::Element>) {
    let held = element.map_or(JsValue::NULL, |e| e.into());
    let getter = Closure::<dyn Fn() -> JsValue>::new(move || held.clone());
    let descriptor = js_sys::Object::new();
    js_sys::Reflect::set(&descriptor, &"get".into(), getter.as_ref()).unwrap();
    js_sys::Reflect::set(&descriptor, &"configurable".into(), &JsValue::TRUE).unwrap();
    js_sys::Object::define_property(&document(), &"pointerLockElement".into(), &descriptor);
    getter.forget();
    let ev = web_sys::Event::new("pointerlockchange").unwrap();
    document().dispatch_event(&ev).unwrap();
}

fn mouse_motion(target: &web_sys::Element, dx: i32, dy: i32) {
    let init = web_sys::MouseEventInit::new();
    init.set_bubbles(true);
    init.set_movement_x(dx);
    init.set_movement_y(dy);
    let ev = web_sys::MouseEvent::new_with_mouse_event_init_dict("mousemove", &init).unwrap();
    target.dispatch_event(&ev).unwrap();
}

/// The lock asked for from the handler, inside the press (the browser grants
/// one only then), granted, moved under, and ended by the browser's Escape.
#[page_test]
async fn a_lock_asked_for_on_a_press_moves_and_ends_with_escape() {
    let asked = Arc::new(Mutex::new(Vec::<String>::new()));
    let m = mount_with(
        RawInputOptions::default(),
        "",
        Some(("down Right 10,20", RawInputControl::request_lock)),
    )
    .await;
    // The request reaches the browser before the page's own listeners run.
    let (sink, log) = (asked.clone(), m.log.clone());
    let spy = Closure::<dyn Fn()>::new(move || {
        let mut log = log.lock().unwrap();
        sink.lock().unwrap().append(&mut log);
    });
    js_sys::Reflect::set(&m.canvas, &"requestPointerLock".into(), spy.as_ref()).unwrap();
    mouse("pointerdown", (60, 70)).buttons(2, 2).at(&m.canvas);
    assert_eq!(
        *asked.lock().unwrap(),
        ["Entered", "KeyboardGained", "down Right 10,20"],
        "asked once, inside the event"
    );
    m.take();

    browser_holds(Some(&m.canvas));
    mouse_motion(&m.canvas, 7, -3);
    mouse("pointermove", (60, 70)).buttons(-1, 2).at(&m.canvas);
    assert_eq!(
        m.heard(),
        ["LockGained", "motion 7,-3"],
        "no positions under a lock"
    );
    key("keydown", "KeyW", "w");
    m.take();

    browser_holds(None);
    assert_eq!(m.heard(), ["up Right 10,20", "LockLost"]);
    key("keyup", "KeyW", "w");
    assert_eq!(m.heard(), ["keyup KeyW"], "the keyboard is still its own");
    js_sys::Reflect::delete_property(&document(), &"pointerLockElement".into()).unwrap();
    m.teardown();
}

/// An Escape the page does hear under a lock (the browser's own never gets
/// here) ends the lock, and is no key of the surface's.
#[page_test]
async fn an_escape_the_page_hears_ends_the_lock() {
    let m = mount().await;
    m.press();
    mouse("pointerup", (60, 70)).buttons(0, 0).at(&m.canvas);
    let noop = Closure::<dyn Fn()>::new(|| ());
    js_sys::Reflect::set(&m.canvas, &"requestPointerLock".into(), noop.as_ref()).unwrap();
    let exit = Closure::<dyn Fn()>::new(|| browser_holds(None));
    js_sys::Reflect::set(&document(), &"exitPointerLock".into(), exit.as_ref()).unwrap();
    m.control.request_lock();
    // From outside an event it is asked for at the page's next turn.
    mouse("pointermove", (60, 70)).at(&m.canvas);
    browser_holds(Some(&m.canvas));
    assert_eq!(m.heard().last().unwrap(), "LockGained");
    key("keydown", "Escape", "Escape");
    key("keyup", "Escape", "Escape");
    assert_eq!(m.heard(), ["LockLost"]);
    assert!(document().pointer_lock_element().is_none());
    key("keydown", "Escape", "Escape");
    assert_eq!(m.heard(), ["keydown Escape -"], "with no lock it is a key");
    for name in ["exitPointerLock", "pointerLockElement"] {
        js_sys::Reflect::delete_property(&document(), &name.into()).unwrap();
    }
    m.teardown();
}

/// Unmounted with a button and a key down: both come up, the keyboard goes,
/// and nothing comes after.
#[page_test]
async fn a_surface_removed_while_it_holds_input_is_told() {
    let mut m = mount().await;
    m.press();
    key("keydown", "KeyW", "w");
    m.take();
    m.root.take().unwrap().unmount();
    let mut heard = m.heard();
    assert_eq!(heard.pop().as_deref(), Some("Left"));
    heard.sort();
    assert_eq!(heard, ["KeyboardLost", "keyup KeyW", "up Left 10,20"]);
    mouse("pointerup", (60, 70)).buttons(0, 0).at(&body());
    key("keyup", "KeyW", "w");
    assert_eq!(m.heard(), [""; 0]);
    m.teardown();
}
