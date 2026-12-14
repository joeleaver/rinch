//! The web: the browser's `prefers-color-scheme` (#3277).
//!
//! The browser answers the media query in the page's CSS itself; this is the
//! reactive getter's and a following theme's half. The first read of the
//! scheme asks `matchMedia("(prefers-color-scheme: dark)")` and listens to its
//! `change` event for the life of the page.

use std::cell::Cell;

use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;

use super::ColorScheme;

thread_local! {
    static WATCHING: Cell<bool> = const { Cell::new(false) };
}

fn scheme_of(matches_dark: bool) -> ColorScheme {
    if matches_dark {
        ColorScheme::Dark
    } else {
        ColorScheme::Light
    }
}

/// Read the browser's scheme and start following it, the first time only.
///
/// The first reading is stored without telling anyone: it runs inside the
/// first read of the scheme, which nothing read before (every read comes
/// through here), and it may run inside an effect, which must not write a
/// signal.
pub(super) fn ensure_watching() {
    if WATCHING.with(|w| w.replace(true)) {
        return;
    }
    let Some(query) = web_sys::window()
        .and_then(|w| w.match_media("(prefers-color-scheme: dark)").ok())
        .flatten()
    else {
        return;
    };
    if super::store_system(Some(scheme_of(query.matches()))) {
        super::hand_to_documents();
    }
    let on_change =
        Closure::<dyn Fn(web_sys::MediaQueryListEvent)>::new(|e: web_sys::MediaQueryListEvent| {
            super::set_system_color_scheme_here(Some(scheme_of(e.matches())));
        });
    let _ = query.add_event_listener_with_callback("change", on_change.as_ref().unchecked_ref());
    on_change.forget();
}
