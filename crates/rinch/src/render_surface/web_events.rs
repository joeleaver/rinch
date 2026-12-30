//! The browser canvas path: canvas events and the resize observer.

use super::*;

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub(crate) fn pointer_of(event: &web_sys::PointerEvent) -> SurfacePointer {
    let kind = match event.pointer_type().as_str() {
        "mouse" => SurfacePointerKind::Mouse,
        // The eraser end of a pen sets `buttons` bit 5 (Pointer Events §
        // "The button property": 32 is the eraser button).
        "pen" if event.buttons() & 32 != 0 => SurfacePointerKind::Eraser,
        "pen" => SurfacePointerKind::Pen,
        "touch" => SurfacePointerKind::Touch,
        _ => SurfacePointerKind::Unknown,
    };
    SurfacePointer {
        id: event.pointer_id() as u32 as u64,
        kind,
        pressure: event.pressure().clamp(0.0, 1.0),
        primary: event.is_primary(),
    }
}

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
fn mouse_button_from_i16(button: i16) -> SurfaceMouseButton {
    match button {
        0 => SurfaceMouseButton::Left,
        1 => SurfaceMouseButton::Middle,
        2 => SurfaceMouseButton::Right,
        _ => SurfaceMouseButton::Left,
    }
}

/// A canvas listener that runs `handler` only for an event of interface `E`
/// (issue #811). A closure registered with a typed parameter is handed
/// whatever the browser dispatches under the name, cast **unchecked**: a plain
/// `Event("pointerdown")` from page script read `offsetX`, `pointerId` and
/// `pointerType` as `undefined`, which threw (a string read in any build, a
/// number read under wasm-bindgen's debug glue) or reached the surface as input
/// at (0, 0). An event of another interface is not pointer input, so it is
/// ignored.
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
fn only<E: wasm_bindgen::JsCast + 'static>(
    mut handler: impl FnMut(E) + 'static,
) -> wasm_bindgen::closure::Closure<dyn FnMut(web_sys::Event)> {
    use wasm_bindgen::JsCast;
    wasm_bindgen::closure::Closure::wrap(Box::new(move |event: web_sys::Event| {
        if let Ok(event) = event.dyn_into::<E>() {
            handler(event);
        }
    }) as Box<dyn FnMut(web_sys::Event)>)
}

/// A held pointer moved to `at`; any other is not recorded.
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
fn note_move(held: &HeldPresses, id: i32, at: (f32, f32)) {
    if let Some(press) = held.borrow_mut().iter_mut().find(|h| h.id == id) {
        press.at = at;
    }
}

/// Pointer `id` is released or cancelled: the press of its this canvas held,
/// taken. `None`: it was pressed elsewhere, and its end is not this surface's
/// (#3951).
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
fn release(held: &HeldPresses, id: i32) -> Option<HeldPress> {
    let mut held = held.borrow_mut();
    let i = held.iter().position(|h| h.id == id)?;
    Some(held.remove(i))
}

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
#[allow(clippy::type_complexity)]
pub(super) fn setup_canvas_events(
    canvas: &web_sys::HtmlCanvasElement,
    surface_id: usize,
    held: HeldPresses,
) -> (
    Vec<(
        &'static str,
        wasm_bindgen::closure::Closure<dyn FnMut(web_sys::Event)>,
    )>,
    (
        &'static str,
        wasm_bindgen::closure::Closure<dyn FnMut(web_sys::Event)>,
    ),
) {
    use wasm_bindgen::JsCast;
    use wasm_bindgen::prelude::*;

    let target: &web_sys::EventTarget = canvas.as_ref();

    // Pointer closures are collected (not forgotten) so they can be removed on
    // unmount. Each is stored with its event-type string for removeEventListener.
    let mut pointer_listeners: Vec<(&'static str, Closure<dyn FnMut(web_sys::Event)>)> = Vec::new();

    // Pointer events (deref to MouseEvent) cover mouse, touch, and pen on one
    // path — so a game/custom-render surface receives input on touch devices too.
    // The canvas carries `touch-action: none` (set at creation) so a touch drag
    // drives the surface instead of scrolling the page.

    // pointerdown — grab pointer capture so a drag keeps delivering moves/up even
    // if the contact leaves the canvas (SurfaceEvent names stay Mouse* for API
    // stability).
    {
        let canvas = canvas.clone();
        let held = held.clone();
        let closure = only::<web_sys::PointerEvent>(move |event: web_sys::PointerEvent| {
            event.stop_propagation();
            let x = event.offset_x() as f32;
            let y = event.offset_y() as f32;
            let button = mouse_button_from_i16(event.button());
            set_focused_surface(Some(surface_id));
            let _ = canvas.set_pointer_capture(event.pointer_id());
            let pointer = pointer_of(&event);
            // A press still held under this id missed its release.
            if let Some(press) = release(&held, event.pointer_id()) {
                let (x, y) = press.at;
                let buttons = [press.button];
                dispatch_surface_pointer_cancel(surface_id, x, y, press.pointer, &buttons);
            }
            held.borrow_mut().push(HeldPress {
                id: event.pointer_id(),
                pointer,
                button,
                at: (x, y),
            });
            dispatch_surface_pointer(surface_id, PointerPhase::Down(button), x, y, pointer);
        });
        target
            .add_event_listener_with_callback("pointerdown", closure.as_ref().unchecked_ref())
            .unwrap();
        pointer_listeners.push(("pointerdown", closure));
    }

    // pointerup — release the capture taken on pointerdown.
    {
        let canvas = canvas.clone();
        let held = held.clone();
        let closure = only::<web_sys::PointerEvent>(move |event: web_sys::PointerEvent| {
            let x = event.offset_x() as f32;
            let y = event.offset_y() as f32;
            let _ = canvas.release_pointer_capture(event.pointer_id());
            // The button the surface heard pressed: `event.button()` is the
            // last of a chord to come up.
            let Some(press) = release(&held, event.pointer_id()) else {
                return;
            };
            dispatch_surface_pointer(
                surface_id,
                PointerPhase::Up(press.button),
                x,
                y,
                pointer_of(&event),
            );
        });
        target
            .add_event_listener_with_callback("pointerup", closure.as_ref().unchecked_ref())
            .unwrap();
        pointer_listeners.push(("pointerup", closure));
    }

    // pointercancel — the browser took the pointer away; release capture and end
    // the interaction (a `PointerCancel`, or like an up for a surface without
    // pointer events, so it isn't left mid-drag).
    {
        let canvas = canvas.clone();
        let held = held.clone();
        let closure = only::<web_sys::PointerEvent>(move |event: web_sys::PointerEvent| {
            let x = event.offset_x() as f32;
            let y = event.offset_y() as f32;
            let _ = canvas.release_pointer_capture(event.pointer_id());
            let Some(press) = release(&held, event.pointer_id()) else {
                return;
            };
            let buttons = [press.button];
            dispatch_surface_pointer_cancel(surface_id, x, y, pointer_of(&event), &buttons);
        });
        target
            .add_event_listener_with_callback("pointercancel", closure.as_ref().unchecked_ref())
            .unwrap();
        pointer_listeners.push(("pointercancel", closure));
    }

    // pointermove — none while the pointer is locked (#2092): its position
    // is held, and the motion arrives as `PointerMotion`, as on desktop.
    {
        let closure = only::<web_sys::PointerEvent>(move |event: web_sys::PointerEvent| {
            if crate::pointer_lock::is_locked() {
                return;
            }
            let x = event.offset_x() as f32;
            let y = event.offset_y() as f32;
            note_move(&held, event.pointer_id(), (x, y));
            dispatch_surface_pointer(surface_id, PointerPhase::Move, x, y, pointer_of(&event));
        });
        target
            .add_event_listener_with_callback("pointermove", closure.as_ref().unchecked_ref())
            .unwrap();
        pointer_listeners.push(("pointermove", closure));
    }

    // pointerenter
    {
        let closure = only::<web_sys::PointerEvent>(move |event: web_sys::PointerEvent| {
            let x = event.offset_x() as f32;
            let y = event.offset_y() as f32;
            dispatch_surface_event(surface_id, SurfaceEvent::MouseEnter { x, y });
        });
        target
            .add_event_listener_with_callback("pointerenter", closure.as_ref().unchecked_ref())
            .unwrap();
        pointer_listeners.push(("pointerenter", closure));
    }

    // pointerleave
    {
        let closure = only::<web_sys::PointerEvent>(move |_event: web_sys::PointerEvent| {
            dispatch_surface_event(surface_id, SurfaceEvent::MouseLeave);
        });
        target
            .add_event_listener_with_callback("pointerleave", closure.as_ref().unchecked_ref())
            .unwrap();
        pointer_listeners.push(("pointerleave", closure));
    }

    // wheel
    let wheel_listener = {
        let closure = only::<web_sys::WheelEvent>(move |event: web_sys::WheelEvent| {
            event.prevent_default();
            event.stop_propagation();
            let mouse: &web_sys::MouseEvent = event.as_ref();
            let x = mouse.offset_x() as f32;
            let y = mouse.offset_y() as f32;
            let delta_x = event.delta_x() as f32;
            let delta_y = event.delta_y() as f32;
            // Ctrl+wheel is how the browser reports a trackpad pinch (and a
            // mouse's zoom chord): a `Pinch` to a surface with pointer events.
            if mouse.ctrl_key() && !surface_is_raw(surface_id) {
                // Lines (Firefox's mouse wheel) as the desktop counts them.
                let px = if event.delta_mode() == web_sys::WheelEvent::DOM_DELTA_LINE {
                    delta_y * 40.0
                } else {
                    delta_y
                };
                if dispatch_surface_zoom(surface_id, x, y, wheel_zoom_scale(px)) {
                    return;
                }
            }
            dispatch_surface_event(
                surface_id,
                SurfaceEvent::MouseWheel {
                    x,
                    y,
                    delta_x,
                    delta_y,
                },
            );
        });
        // Use non-passive listener so we can preventDefault on wheel
        let opts = web_sys::AddEventListenerOptions::new();
        opts.set_passive(false);
        target
            .add_event_listener_with_callback_and_add_event_listener_options(
                "wheel",
                closure.as_ref().unchecked_ref(),
                &opts,
            )
            .unwrap();
        ("wheel", closure)
    };

    (pointer_listeners, wheel_listener)
}

#[cfg(all(surface_worker, web_gpu))]
fn surface_by_id(id: usize) -> Option<RenderSurfaceHandle> {
    SURFACE_REGISTRY.with(|reg| reg.borrow().iter().find(|s| s.id == id).cloned())
}

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
#[allow(clippy::type_complexity)]
pub(super) fn setup_resize_observer(
    canvas: &web_sys::HtmlCanvasElement,
    surface_id: usize,
) -> (
    web_sys::ResizeObserver,
    wasm_bindgen::closure::Closure<dyn FnMut(js_sys::Array, wasm_bindgen::JsValue)>,
) {
    use wasm_bindgen::JsCast;
    use wasm_bindgen::prelude::*;

    let canvas_for_cb = canvas.clone();
    let callback = Closure::wrap(Box::new(move |entries: js_sys::Array, _observer: JsValue| {
        if let Some(entry) = entries.get(0).dyn_ref::<web_sys::ResizeObserverEntry>() {
            let rect = entry.content_rect();
            // Physical backing px = CSS px × devicePixelRatio, matching the
            // desktop convention that layout_size is physical. This is what makes
            // HiDPI correct out of the box for GPU (wgpu / WebGL) apps.
            let dpr = web_sys::window()
                .map(|w| w.device_pixel_ratio())
                .filter(|d| *d > 0.0)
                .unwrap_or(1.0);
            let width = (rect.width() * dpr).round() as u32;
            let height = (rect.height() * dpr).round() as u32;
            #[cfg(all(surface_worker, web_gpu))]
            let taken = surface_by_id(surface_id)
                .and_then(|s| canvas_taker(&s))
                .is_some_and(|taker| {
                    taker.resized((width, height));
                    taker.has_taken()
                });
            #[cfg(not(all(surface_worker, web_gpu)))]
            let taken = false;
            if width > 0 && height > 0 {
                // Size the canvas backing store to physical px so an app-owned
                // GPU context renders sharp. Skip when rinch owns a 2D context for
                // CPU blitting — web_blit_surface manages that path's dimensions
                // from the submitted frame instead.
                let owns_2d_ctx = SURFACE_REGISTRY.with(|reg| {
                    reg.borrow()
                        .iter()
                        .find(|s| s.id == surface_id)
                        .map(|s| s.canvas_ctx.borrow().is_some())
                        .unwrap_or(false)
                });
                if !owns_2d_ctx && !taken {
                    if canvas_for_cb.width() != width {
                        canvas_for_cb.set_width(width);
                    }
                    if canvas_for_cb.height() != height {
                        canvas_for_cb.set_height(height);
                    }
                }
                // Update layout size + fire the surface's resize callback on
                // change (after the canvas is sized, so the app reconfigures its
                // GPU surface against the correct backing store).
                update_layout_size_by_id(surface_id, width, height);
            }
        }
    }) as Box<dyn FnMut(js_sys::Array, JsValue)>);

    let observer = web_sys::ResizeObserver::new(callback.as_ref().unchecked_ref()).unwrap();
    observer.observe(canvas);
    (observer, callback)
}
