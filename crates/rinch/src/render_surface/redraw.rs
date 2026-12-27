//! Direct window redraws: which window a surface's frame repaints.

use super::*;
#[cfg(feature = "gpu-renderer")]
use crate::shell::presenter::Mailbox;

// ── Direct redraw callback ──────────────────────────────────────────────────

/// A window's direct redraw (`window.request_redraw()`), with the window it
/// is (`None` the main window, `Some(doc)` another, #2416).
#[cfg(feature = "windowing")]
type WindowRedraw = (Option<u64>, Arc<dyn Fn() + Send + Sync>);

/// Each window's callback that calls its `window.request_redraw()` directly.
///
/// Updated by the runtime whenever a window is (re)created. This lets render
/// surfaces trigger a repaint from any thread without routing through the
/// event loop queue, eliminating the extra event-loop iteration of latency.
#[cfg(feature = "windowing")]
static REDRAW_CALLBACKS: Mutex<Vec<WindowRedraw>> = Mutex::new(Vec::new());

/// Which window shows each surface, as that window's last paint found it
/// (#2416): what a surface's wake, from any thread, redraws. A surface no
/// window has shown wakes the main window.
#[cfg(feature = "windowing")]
static SURFACE_WINDOWS: Mutex<Vec<(usize, Option<u64>)>> = Mutex::new(Vec::new());

/// Register `window`'s direct redraw callback. Called by the runtime on window
/// create.
#[cfg(feature = "windowing")]
pub(crate) fn set_redraw_callback(window: Option<u64>, cb: Arc<dyn Fn() + Send + Sync>) {
    let mut callbacks = REDRAW_CALLBACKS.lock().unwrap();
    callbacks.retain(|(w, _)| *w != window);
    callbacks.push((window, cb));
}

/// Clear `window`'s redraw callback (e.g., when the window is hidden or
/// destroyed).
#[cfg(feature = "windowing")]
pub(crate) fn clear_redraw_callback(window: Option<u64>) {
    REDRAW_CALLBACKS
        .lock()
        .unwrap()
        .retain(|(w, _)| *w != window);
}

/// `window` shows the surfaces `ids` (its paint's [`RinchApp::window_surface_ids`](crate::app::RinchApp::window_surface_ids)),
/// and no longer any it showed before.
#[cfg(feature = "windowing")]
pub(crate) fn note_window_surfaces(window: Option<u64>, ids: &[usize]) {
    let shared: Vec<(usize, Option<u64>)> = {
        let mut shown = SURFACE_WINDOWS.lock().unwrap();
        let shared = shown
            .iter()
            .filter(|&&(id, w)| w != window && ids.contains(&id))
            .copied()
            .collect();
        shown.retain(|&(id, w)| w != window && !ids.contains(&id));
        shown.extend(ids.iter().map(|&id| (id, window)));
        shared
    };
    #[cfg(feature = "gpu-renderer")]
    if !ids.is_empty() {
        free_waiting_of_shown(ids);
    }
    if !shared.is_empty() {
        warn_viewports_in_two_windows(window, &shared);
    }
}

/// A named viewport this window's paint shows that another window's last
/// paint showed too: a viewport name names one surface in the whole app, so
/// both windows lay out and draw the one surface (#2416). Warned once per
/// surface. A surface moved from one window to another can be warned of
/// once, before the window it left paints again.
#[cfg(feature = "windowing")]
fn warn_viewports_in_two_windows(window: Option<u64>, shared: &[(usize, Option<u64>)]) {
    let names: Vec<(usize, String)> = viewport_surfaces();
    for &(id, other) in shared {
        let Some((_, name)) = names.iter().find(|(n, _)| *n == id) else {
            continue; // a component surface: its element is in one document
        };
        let first = {
            let mut warned = VIEWPORTS_WARNED.lock().unwrap();
            let first = !warned.contains(&id);
            if first {
                warned.push(id);
            }
            first
        };
        if first {
            tracing::warn!(
                "the viewport \"{name}\" is laid out by two windows, {} and {}: a viewport \
                 name names one surface in the whole app, so both lay out and draw that one \
                 surface. Give each window's viewports their own names.",
                crate::window_handle::describe(other),
                crate::window_handle::describe(window),
            );
        }
    }
}

/// The named surfaces [`warn_viewports_in_two_windows`] has warned of, while
/// they are registered (`unregister_render_surface` drops one).
#[cfg(feature = "windowing")]
pub(super) static VIEWPORTS_WARNED: Mutex<Vec<usize>> = Mutex::new(Vec::new());

/// Whether the viewport-in-two-windows warning was given for surface `id`.
#[cfg(all(test, feature = "windowing"))]
pub(crate) fn viewport_in_two_windows_warned(id: usize) -> bool {
    VIEWPORTS_WARNED.lock().unwrap().contains(&id)
}

/// `window` is gone: it shows no surface and has no redraw callback, so a
/// surface it showed wakes as one no window has shown.
#[cfg(feature = "windowing")]
pub(crate) fn forget_window_surfaces(window: Option<u64>) {
    note_window_surfaces(window, &[]);
    clear_redraw_callback(window);
}

/// The window whose last paint showed surface `surface`, `None` when no
/// window's has.
#[cfg(feature = "windowing")]
fn window_of_surface(surface: usize) -> Option<Option<u64>> {
    SURFACE_WINDOWS
        .lock()
        .unwrap()
        .iter()
        .find(|&&(id, _)| id == surface)
        .map(|&(_, w)| w)
}

/// The mailbox of each window's presenter thread (#3894), for the windows
/// that have one.
#[cfg(feature = "gpu-renderer")]
static PRESENTERS: Mutex<Vec<(Option<u64>, Arc<Mailbox>)>> = Mutex::new(Vec::new());

/// `window` is presented by the thread that reads `mailbox` from now on, or
/// (`None`) in line.
#[cfg(feature = "gpu-renderer")]
pub(crate) fn set_presenter(window: Option<u64>, mailbox: Option<Arc<Mailbox>>) {
    let mut presenters = PRESENTERS.lock().unwrap();
    presenters.retain(|(w, _)| *w != window);
    presenters.extend(mailbox.map(|m| (window, m)));
}

#[cfg(feature = "gpu-renderer")]
fn presenter_of(window: Option<u64>) -> Option<Arc<Mailbox>> {
    PRESENTERS
        .lock()
        .unwrap()
        .iter()
        .find(|(w, _)| *w == window)
        .map(|(_, m)| m.clone())
}

/// Have the presenter thread of the window that shows `surface` show its new
/// frame. `false` when the window has to be painted for it: it has no
/// presenter thread, its frames do not place the surface, or place it for a
/// frame of the other `kind`, or of another size (shown stretched until that
/// paint).
#[cfg(feature = "gpu-renderer")]
pub(super) fn present_frame(surface: usize, kind: FrameKind) -> bool {
    // A render callback's frame is shown by the paint that runs it.
    if IN_RENDER_CALLBACK.with(|f| f.get()) {
        return false;
    }
    window_of_surface(surface)
        .and_then(presenter_of)
        .is_some_and(|presenter| presenter.surface_frame(surface, kind))
}

/// `surface` sets the pace of its window from now on, or no longer.
#[cfg(feature = "gpu-renderer")]
pub(super) fn pace_changed(surface: usize) {
    if let Some(presenter) = window_of_surface(surface).and_then(presenter_of) {
        presenter.pace_changed();
    }
}

/// Whether `window` has not been hidden.
#[cfg(feature = "windowing")]
fn has_window(window: Option<u64>) -> bool {
    REDRAW_CALLBACKS
        .lock()
        .unwrap()
        .iter()
        .any(|(w, _)| *w == window)
}

/// The status of `surface` in the window that shows it; `None` when no
/// window's last paint did.
#[cfg(feature = "windowing")]
pub(super) fn status_in_window(surface: usize) -> Option<SurfaceStatus> {
    let window = window_of_surface(surface)?;
    if !has_window(window) {
        return Some(SurfaceStatus::Hidden);
    }
    #[cfg(feature = "gpu-renderer")]
    if let Some(presenter) = presenter_of(window) {
        return Some(presenter.status(surface));
    }
    Some(SurfaceStatus::InScene(InSceneReason::NoPresenterThread))
}

/// Whether the window whose last paint showed `surface` is shown: a hidden
/// one has no redraw callback, and one with a presenter thread is not shown
/// while the system says it is minimised or covered.
#[cfg(feature = "gpu-renderer")]
pub(super) fn surface_shown(surface: usize) -> bool {
    window_of_surface(surface).is_some_and(|window| {
        has_window(window) && presenter_of(window).is_none_or(|p| p.is_visible())
    })
}

/// Request a repaint of the window that shows `surface`.
#[cfg(feature = "windowing")]
pub(crate) fn repaint_window(surface: usize) {
    // Suppress during invoke_render_callbacks — the paint cycle is already
    // in progress, so requesting another redraw would create an infinite loop.
    if IN_RENDER_CALLBACK.with(|f| f.get()) {
        return;
    }
    // A surface no window has shown yet wakes the main window. One a window
    // shows wakes that window only: none while it is hidden (no callback),
    // as a hidden window paints nothing.
    let window = window_of_surface(surface).unwrap_or(None);
    let callback = REDRAW_CALLBACKS
        .lock()
        .unwrap()
        .iter()
        .find(|(w, _)| *w == window)
        .map(|(_, cb)| cb.clone());
    // Called outside the lock: a redraw can re-enter the registry.
    if let Some(cb) = callback {
        cb();
    }
}

#[cfg(feature = "windowing")]
thread_local! {
    /// Guard flag: true while `invoke_render_callbacks` is running.
    pub(super) static IN_RENDER_CALLBACK: Cell<bool> = const { Cell::new(false) };
}
