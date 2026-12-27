//! The pointer lock, and a surface that goes while it holds input.

use super::*;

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
    let asked = std::rc::Rc::new(std::cell::Cell::new(0));
    let count = asked.clone();
    let ask = Closure::<dyn Fn()>::new(move || count.set(count.get() + 1));
    js_sys::Reflect::set(&m.canvas, &"requestPointerLock".into(), ask.as_ref()).unwrap();
    let exit = Closure::<dyn Fn()>::new(|| browser_holds(None));
    js_sys::Reflect::set(&document(), &"exitPointerLock".into(), exit.as_ref()).unwrap();
    m.control.request_lock();
    a_turn().await;
    assert_eq!(asked.get(), 1, "asked for with no event to follow");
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
