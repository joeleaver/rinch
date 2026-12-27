//! Raw input in a browser: the page's events, for the surfaces whose
//! `RenderSurface` is a `<canvas>` of the page.
//!
//! Capture-phase listeners on `window` hear each event before any other
//! listener of the page's elements, so a raw handler is ahead of rinch-web's
//! dispatch as it is ahead of the app's on the desktop. rinch-web offers keys
//! through [`route_key`], from the listener that already orders them.
//!
//! The browser says what is where: an event's target, or
//! `elementFromPoint`. There is one keyboard, one pointer lock and one router
//! for the page, however many roots are mounted. Everything is on the page's
//! thread, and nothing waits on a lock.
//!
//! Hidden: `pub` for rinch-web.

use std::cell::{Cell, RefCell};

use wasm_bindgen::prelude::*;
use wasm_bindgen::{JsCast, closure::Closure};
use web_sys::{Element, KeyboardEvent, MouseEvent, PointerEvent, WheelEvent};

use super::route::{Facts, KeyInput, Member, Place, Router};
use super::state::deliver;
use super::{RawButton, RawModifiers, RawTouchPhase};
use crate::render_surface::{
    SurfacePointerKind, apply_raw_wishes, focused_surface_id, pointer_of, raw_members,
};

thread_local! {
    static ROUTER: RefCell<Router> = RefCell::default();
    static INSTALLED: Cell<bool> = const { Cell::new(false) };
    /// An event is being routed.
    static ROUTING: Cell<bool> = const { Cell::new(false) };
    /// What had the page's focus when a surface was pressed. The browser
    /// takes the focus off it a moment later (at `mousedown`), so until some
    /// focus moves it does not count against the surface.
    static BEFORE_PRESS: RefCell<Option<Element>> = const { RefCell::new(None) };
}

fn document() -> Option<web_sys::Document> {
    web_sys::window()?.document()
}

/// The surface whose canvas `el` is.
fn surface_of(el: &Element) -> Option<usize> {
    if !el.is_instance_of::<web_sys::HtmlCanvasElement>() {
        return None;
    }
    el.get_attribute("data-render-surface")?.parse().ok()
}

fn canvas_of(surface: usize) -> Option<web_sys::HtmlElement> {
    let id = format!("rinch-surface-{surface}");
    document()?.get_element_by_id(&id)?.dyn_into().ok()
}

fn target_of(event: &MouseEvent) -> Option<Element> {
    event.target()?.dyn_into().ok()
}

/// A point, in the viewport or in a surface.
type Point = (f32, f32);

/// The page, as the browser tells it around one event.
#[derive(Default)]
struct Page {
    /// The event's own point (in the viewport), the surface it is on, and
    /// where in it: exact under any transform.
    event: Option<(Point, usize, Point)>,
    /// The event's target is what is under the point: no captured pointer's
    /// move, no release.
    target: Option<(Point, Option<usize>)>,
}

fn point(event: &MouseEvent) -> (f32, f32) {
    (event.client_x() as f32, event.client_y() as f32)
}

impl Page {
    fn of(event: &MouseEvent, under_point: bool) -> Self {
        let at = point(event);
        let surface = target_of(event).as_ref().and_then(surface_of);
        Self {
            event: surface.map(|s| (at, s, (event.offset_x() as f32, event.offset_y() as f32))),
            target: under_point.then_some((at, surface)),
        }
    }
}

impl Place for Page {
    fn surface_at(&self, at: (f32, f32)) -> Option<usize> {
        if let Some((point, surface)) = self.target
            && point == at
        {
            return surface;
        }
        surface_of(&document()?.element_from_point(at.0, at.1)?)
    }

    fn local(&self, surface: usize, (x, y): (f32, f32)) -> Option<(f32, f32)> {
        let canvas = canvas_of(surface)?;
        let rect = canvas.get_bounding_client_rect();
        // The canvas's own pixels to the viewport's, under a `scale`.
        let ratio = |own: i32, shown: f64| match shown > 0.0 {
            true => (f64::from(own) / shown) as f32,
            false => 1.0,
        };
        let sx = ratio(canvas.offset_width(), rect.width());
        let sy = ratio(canvas.offset_height(), rect.height());
        let ((from_x, from_y), (lx, ly)) = match self.event {
            // A coalesced step is measured from its event.
            Some((point, s, local)) if s == surface => (point, local),
            _ => ((rect.left() as f32, rect.top() as f32), (0.0, 0.0)),
        };
        Some((lx + (x - from_x) * sx, ly + (y - from_y) * sy))
    }
}

/// The surface that has the page's keys: the focused one, unless the browser
/// gave the focus to an element since.
fn keyboard() -> Option<usize> {
    let surface = focused_surface_id()?;
    let Some(active) = document().and_then(|d| d.active_element()) else {
        return Some(surface);
    };
    let theirs = matches!(active.tag_name().as_str(), "BODY" | "HTML")
        || surface_of(&active) == Some(surface)
        || BEFORE_PRESS.with(|b| b.borrow().as_ref() == Some(&active));
    theirs.then_some(surface)
}

fn members() -> Vec<Member> {
    let dpr = web_sys::window()
        .map(|w| w.device_pixel_ratio())
        .filter(|d| *d > 0.0)
        .unwrap_or(1.0);
    raw_members(None, dpr)
}

/// Hand the router the page's facts as they are now, and tell the surfaces
/// what changed.
fn publish(page: &Page) -> Vec<Member> {
    let mut members = members();
    // Taken off since the last event, with nothing down any more.
    if members.iter().any(|m| m.slot.is_removed()) {
        wishes(&members);
        members = self::members();
    }
    let facts = Facts {
        keyboard: keyboard(),
        lock: crate::pointer_lock::is_locked().then(crate::pointer_lock::locked_surface),
        keys_elsewhere: false,
        members: members.clone(),
    };
    let told = ROUTER.with(|r| {
        let mut router = r.borrow_mut();
        router.publish(facts, page);
        router.take()
    });
    deliver(told);
    members
}

fn wishes(members: &[Member]) {
    apply_raw_wishes(members, |id| ROUTER.with(|r| r.borrow().holds(id)));
}

/// Run `f` when the event in hand is over: a timer's turn, as a microtask
/// would run between two of its listeners.
pub(super) fn later(f: impl FnOnce() + 'static) {
    let f = Closure::once_into_js(f);
    if let Some(window) = web_sys::window() {
        let _ = window.set_timeout_with_callback(f.unchecked_ref());
    }
}

/// Something of the page's changed outside an input event: tell the surfaces,
/// and act on what their controls asked for. From inside a handler, once the
/// event it hears is over: until the page's own listeners have had it, the
/// facts are those from before it.
pub(crate) fn sync() {
    if !super::in_use() {
        return;
    }
    if ROUTING.with(Cell::get) {
        return later(|| {
            // No event is in hand in a timer: still set, a handler panicked.
            ROUTING.with(|r| r.set(false));
            sync();
        });
    }
    wishes(&publish(&Page::default()));
}

/// Route one event with `f`. Answers what `f` does. One a handler makes (it
/// blurs the page) is told behind what is being told.
fn route(page: &Page, f: impl FnOnce(&mut Router, &Page) -> bool) -> bool {
    struct Done(bool);
    impl Drop for Done {
        fn drop(&mut self) {
            ROUTING.with(|r| r.set(self.0));
        }
    }
    let members = if ROUTING.with(Cell::get) {
        sync();
        members()
    } else {
        publish(page)
    };
    let _done = Done(ROUTING.with(|r| r.replace(true)));
    let (taken, told) = ROUTER.with(|r| {
        let router = &mut *r.borrow_mut();
        let taken = f(router, page);
        (taken, router.take())
    });
    deliver(told);
    // The lock now, not when the event is over: the browser grants one only
    // while the user's gesture is handled. A handler taken off stays until
    // the next event, so that the page's own listeners, which are yet to run,
    // do not hear this one. The facts wait for them as well: they have not
    // moved the focus yet.
    apply_raw_wishes(&members, |_| true);
    taken
}

/// Motion under the page's pointer lock.
pub(crate) fn motion(dx: f64, dy: f64) {
    if crate::pointer_lock::is_locked() {
        route(&Page::default(), |router, _| {
            router.motion((dx, dy));
            false
        });
    }
}

/// A `keydown` or `keyup`, from rinch-web's `window` capture listener, ahead
/// of everything rinch does with a key. Answers whether it is a surface's
/// alone, for the caller to stop.
pub fn route_key(event: &KeyboardEvent) -> bool {
    if !super::in_use() {
        return false;
    }
    let pressed = event.type_() == "keydown";
    // The input method's, not a key's.
    if pressed && (event.is_composing() || event.key() == "Process") {
        return false;
    }
    let (code, key) = (event.code(), event.key());
    let types = !event.meta_key()
        && (!(event.ctrl_key() || event.alt_key())
            || event.get_modifier_state("AltGraph")
            // Option types; Ctrl does not.
            || (event.alt_key() && !event.ctrl_key()));
    let text = (pressed && types && key.chars().count() == 1).then(|| key.clone());
    let lock_escape =
        pressed && !event.repeat() && key == "Escape" && crate::pointer_lock::is_locked();
    let meta_up = !pressed && key == "Meta" && on_a_mac();
    let input = KeyInput {
        code,
        key,
        text,
        pressed,
        repeat: Some(event.repeat()),
        modifiers: RawModifiers {
            shift: event.shift_key(),
            ctrl: event.ctrl_key(),
            alt: event.alt_key(),
            meta: event.meta_key(),
        },
    };
    let taken = route(&Page::default(), |router, page| {
        let taken = router.key(input, page);
        if meta_up {
            router.meta_released_on_mac();
        }
        taken
    });
    // The browser ends its lock itself; a scripted one is ended here, as the
    // desktop's interface ends its own.
    if lock_escape {
        crate::pointer_lock::release();
    }
    taken
}

fn on_a_mac() -> bool {
    web_sys::window()
        .and_then(|w| w.navigator().platform().ok())
        .is_some_and(|p| p.starts_with("Mac"))
}

fn modifiers_of(event: &MouseEvent) -> RawModifiers {
    RawModifiers {
        shift: event.shift_key(),
        ctrl: event.ctrl_key(),
        alt: event.alt_key(),
        meta: event.meta_key(),
    }
}

/// `PointerEvent.button`, and the bit of `buttons` that says it is down.
fn button_of(button: i16) -> (RawButton, u16) {
    match button {
        0 => (RawButton::Left, 1),
        1 => (RawButton::Middle, 4),
        2 => (RawButton::Right, 2),
        3 => (RawButton::Back, 8),
        4 => (RawButton::Forward, 16),
        // A pen's eraser tip.
        5 => (RawButton::Left, 32),
        n => (RawButton::Other(n as u16), 1 << n.clamp(0, 15)),
    }
}

/// Every step a `pointermove` stands for, where the browser tells them.
fn steps(event: &PointerEvent) -> Vec<PointerEvent> {
    let steps = js_sys::Reflect::get(event, &JsValue::from_str("getCoalescedEvents"))
        .ok()
        .and_then(|f| f.dyn_into::<js_sys::Function>().ok())
        .and_then(|f| f.call0(event).ok())
        .and_then(|list| list.dyn_into::<js_sys::Array>().ok())
        .map(|list| {
            list.iter()
                .filter_map(|e| e.dyn_into().ok())
                .collect::<Vec<PointerEvent>>()
        })
        .unwrap_or_default();
    match steps.is_empty() {
        true => vec![event.clone()],
        false => steps,
    }
}

fn on_pointer(event: &PointerEvent) {
    let kind = event.type_();
    let pointer = pointer_of(event);
    let at = point(event);
    if kind == "pointerdown" && target_of(event).as_ref().and_then(surface_of).is_some() {
        let active = document().and_then(|d| d.active_element());
        BEFORE_PRESS.with(|b| *b.borrow_mut() = active);
    }
    // A captured pointer's events name the canvas wherever it is.
    let under_point = match kind.as_str() {
        "pointerdown" => true,
        "pointermove" => event.buttons() == 0,
        _ => false,
    };
    let pressed = kind == "pointerdown";
    route(&Page::of(event, under_point), |router, page| {
        // A press gives the page the focus, whose own event comes after it.
        if pressed {
            router.window_focus(true, page);
        }
        router.set_modifiers(modifiers_of(event));
        let touch = pointer.kind == SurfacePointerKind::Touch;
        match kind.as_str() {
            "pointercancel" => router.cancelled(Some(pointer.id), page),
            _ if touch => {
                let phase = match kind.as_str() {
                    "pointerdown" => RawTouchPhase::Started,
                    "pointermove" => RawTouchPhase::Moved,
                    _ => RawTouchPhase::Ended,
                };
                if phase == RawTouchPhase::Moved {
                    for step in steps(event) {
                        let pressure = pointer_of(&step).pressure;
                        router.touch(pointer.id, phase, point(&step), pressure, page);
                    }
                } else {
                    router.touch(pointer.id, phase, at, pointer.pressure, page);
                }
            }
            "pointermove" => {
                // Nothing is down: a release the page never got.
                if event.buttons() == 0 && event.button() < 0 {
                    router.cancelled(Some(pointer.id), page);
                }
                for step in steps(event) {
                    let pointer = pointer_of(&step);
                    router.pointer_moved(pointer, point(&step), page);
                }
                // A second button of a chord comes as a move. Some engines
                // name a button on every move, so only a change counts.
                if event.button() >= 0 {
                    let (button, bit) = button_of(event.button());
                    let pressed = event.buttons() & bit != 0;
                    if pressed != router.is_down(pointer.id, button) {
                        router.button(pointer, button, pressed, at, page);
                    }
                }
            }
            _ => {
                let (button, _) = button_of(event.button());
                router.button(pointer, button, kind == "pointerdown", at, page);
            }
        }
        false
    });
}

fn on_wheel(event: &WheelEvent) {
    // Lines (Firefox's mouse wheel) and pages as pixels.
    let unit = match event.delta_mode() {
        WheelEvent::DOM_DELTA_LINE => 40.0,
        WheelEvent::DOM_DELTA_PAGE => web_sys::window()
            .and_then(|w| w.inner_height().ok()?.as_f64())
            .unwrap_or(800.0),
        _ => 1.0,
    };
    let delta = (
        (event.delta_x() * unit) as f32,
        (event.delta_y() * unit) as f32,
    );
    route(&Page::of(event, true), |router, page| {
        router.set_modifiers(modifiers_of(event));
        router.wheel(delta, point(event), page);
        false
    });
}

/// `window` or something in the page gained or lost the focus.
fn on_focus(event: &web_sys::Event) {
    let window = web_sys::window().map(js_sys::Object::from);
    let is_window = event.target().map(js_sys::Object::from) == window;
    let focused = event.type_() == "focus";
    if is_window {
        route(&Page::default(), |router, page| {
            router.window_focus(focused, page);
            false
        });
        return;
    }
    // Only a gain says where the focus went: during a loss nothing has it.
    if focused {
        BEFORE_PRESS.with(|b| b.borrow_mut().take());
        sync();
    }
}

/// The first raw handler: the page's listeners go in, for good.
pub(super) fn handler_installed() {
    if INSTALLED.with(|i| i.replace(true)) {
        return;
    }
    let Some(window) = web_sys::window() else {
        return;
    };
    let options = web_sys::AddEventListenerOptions::new();
    options.set_capture(true);
    options.set_passive(true);
    let listen = |names: &[&str], f: fn(&web_sys::Event)| {
        let listener =
            Closure::<dyn Fn(web_sys::Event)>::new(move |event: web_sys::Event| f(&event));
        for name in names {
            let _ = window.add_event_listener_with_callback_and_add_event_listener_options(
                name,
                listener.as_ref().unchecked_ref(),
                &options,
            );
        }
        listener.forget();
    };
    // A page's script can dispatch anything under these names (#811).
    listen(
        &["pointerdown", "pointermove", "pointerup", "pointercancel"],
        |event| {
            if let Some(event) = event.dyn_ref::<PointerEvent>() {
                on_pointer(event);
            }
        },
    );
    listen(&["pointerout"], |event| {
        // Out of the page, not from one element to the next.
        if let Some(event) = event.dyn_ref::<PointerEvent>()
            && event.related_target().is_none()
            && event.pointer_type() != "touch"
        {
            route(&Page::default(), |router, page| {
                router.pointer_left(page);
                false
            });
        }
    });
    listen(&["wheel"], |event| {
        if let Some(event) = event.dyn_ref::<WheelEvent>() {
            on_wheel(event);
        }
    });
    listen(&["focus", "blur"], on_focus);
    let focused = document().is_none_or(|d| d.has_focus().unwrap_or(true));
    ROUTER.with(|r| r.borrow_mut().window_focus(focused, &Page::default()));
}
