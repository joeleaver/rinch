//! A surface drawn on a thread of its own (`rinch::surface_worker`), the same
//! app on the desktop and in a browser: `app.rs` has all of it.
//!
//! ```text
//! cargo run -p surface-worker                       # the desktop
//! cd examples/surface-worker && trunk serve         # a browser
//! ```
//!
//! "Keep the interface busy" makes the page's thread, or the window's, do
//! nothing else for two seconds: the triangle goes on turning.

mod app;

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    use rinch::prelude::*;
    // The window shows the worker's frames while the interface is busy, and
    // hears input for the worker meanwhile, too. (Not run yet on Windows or
    // macOS: docs/src/guide/interface-thread.md.)
    rinch::run_on_interface_thread(|| {
        App::new(app::app)
            .title("Surface worker")
            .size(720, 560)
            .presenter_thread(true)
    });
}

#[cfg(target_arch = "wasm32")]
fn main() {
    // This runs in the worker's instance too, which has no page.
    if rinch::worker::is_worker() {
        return;
    }
    let loading = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.get_element_by_id("loading"));
    rinch_web::mount(rinch::prelude::ThemeProviderProps::default(), app::app);
    if let Some(loading) = loading {
        loading.remove();
    }
}
