//! The browser side of the window facts, vsync and `open_url`.

use super::{Initial, OpenUrlError, Presentation, WindowFacts, publish};
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::Closure;

fn size(window: &web_sys::Window) -> (f64, f64) {
    let read = |v: Result<wasm_bindgen::JsValue, _>| v.ok().and_then(|v| v.as_f64());
    (
        read(window.inner_width()).unwrap_or(0.0),
        read(window.inner_height()).unwrap_or(0.0),
    )
}

/// The page's size in device pixels: there is no buffer of rinch's on
/// the web, so its CSS size times `devicePixelRatio`, rounded.
fn physical(window: &web_sys::Window) -> (u32, u32) {
    let (w, h) = size(window);
    let dpr = window.device_pixel_ratio();
    ((w * dpr).round() as u32, (h * dpr).round() as u32)
}

pub(super) fn initial_state() -> Initial {
    let Some(window) = web_sys::window() else {
        return Initial {
            scale: 1.0,
            size: (0.0, 0.0),
            physical: (0, 0),
            focused: false,
        };
    };
    let focused = window
        .document()
        .and_then(|d| d.has_focus().ok())
        .unwrap_or(false);
    Initial {
        scale: window.device_pixel_ratio(),
        size: size(&window),
        physical: physical(&window),
        focused,
    }
}

/// Install the page listeners, once per thread (the signals are made
/// once). The closures live as long as the page.
pub(super) fn watch() {
    let Some(window) = web_sys::window() else {
        return;
    };
    let on_resize = Closure::<dyn Fn()>::new(|| {
        if let Some(window) = web_sys::window() {
            // A zoom changes `devicePixelRatio` and fires `resize` too.
            publish(WindowFacts {
                scale: Some(window.device_pixel_ratio()),
                size: Some(size(&window)),
                physical_size: Some(physical(&window)),
                focused: None,
                // A page reads CSS's own `env(safe-area-inset-*)`.
                safe_area: None,
                // Zero on the web (`keyboard_inset`).
                keyboard: None,
            });
        }
    });
    let _ = window.add_event_listener_with_callback("resize", on_resize.as_ref().unchecked_ref());
    on_resize.forget();
    for (event, focused) in [("focus", true), ("blur", false)] {
        // Bubble phase on `window`: an element's focus and blur do not
        // bubble, so only the window's own reach here.
        let listener = Closure::<dyn Fn(web_sys::Event)>::new(move |e: web_sys::Event| {
            let at_window = e
                .target()
                .is_some_and(|t| t.dyn_ref::<web_sys::Window>().is_some());
            if at_window {
                publish(WindowFacts {
                    focused: Some(focused),
                    ..WindowFacts::default()
                });
            }
        });
        let _ = window.add_event_listener_with_callback(event, listener.as_ref().unchecked_ref());
        listener.forget();
    }
    watch_resolution(&window);
}

/// `devicePixelRatio` changes without a `resize` when the window moves to
/// a display with another scale: watch a media query for the current
/// value, and arm a new one at the new value each time it stops matching.
fn watch_resolution(window: &web_sys::Window) {
    let dpr = window.device_pixel_ratio();
    let Ok(Some(query)) = window.match_media(&format!("(resolution: {dpr}dppx)")) else {
        return;
    };
    let options = web_sys::AddEventListenerOptions::new();
    options.set_once(true);
    let on_change = Closure::once_into_js(move || {
        if let Some(window) = web_sys::window() {
            publish(WindowFacts {
                scale: Some(window.device_pixel_ratio()),
                physical_size: Some(physical(&window)),
                ..WindowFacts::default()
            });
            watch_resolution(&window);
        }
    });
    let _ = query.add_event_listener_with_callback_and_add_event_listener_options(
        "change",
        on_change.unchecked_ref(),
        &options,
    );
}

/// The browser paces frames with `requestAnimationFrame`: nothing to switch.
pub(super) fn set_vsync(_on: bool) -> Presentation {
    Presentation::Unsupported
}

pub(super) fn vsync() -> bool {
    true
}

pub(super) fn initial_presentation() -> Presentation {
    Presentation::Unsupported
}

pub(super) fn set_window_title(title: &str) {
    if let Some(document) = web_sys::window().and_then(|w| w.document()) {
        document.set_title(title);
    }
}

pub(super) fn open_url(url: &str) -> Result<(), OpenUrlError> {
    let window = web_sys::window().ok_or(OpenUrlError::Unsupported)?;
    match window.open_with_url_and_target(url, "_blank") {
        Ok(Some(opened)) => {
            // The new page cannot reach back through `window.opener`
            // (what `rel="noopener"` does for a link; the `noopener`
            // feature would make `open` answer null, hiding a block).
            let _ = opened.set_opener(&wasm_bindgen::JsValue::NULL);
            Ok(())
        }
        Ok(None) => Err(OpenUrlError::Blocked),
        Err(e) => Err(OpenUrlError::Launch(format!("{e:?}"))),
    }
}
