//! The native (muda) menus as the interface thread sees them: a handle to a
//! menu the event thread holds, the way its clicks come back, and attaching
//! the bar to a window.
//!
//! [`super::plan`] makes what is sent, [`super::host`] is the other side.

#[cfg(feature = "native-menus")]
use super::plan::{MenuPlan, Planned, PlannedMark};
#[cfg(feature = "native-menus")]
use super::*;
#[cfg(feature = "native-menus")]
use crate::shell::event_host::on_event_thread;

/// A muda menu on the event thread. Dropping this lets go of it there.
///
/// It holds a key and nothing else, so it may be sent anywhere; the callbacks
/// of the menu's items are in the [`MenuRegistration`] made with it.
#[cfg(feature = "native-menus")]
#[derive(Debug)]
pub(crate) struct NativeMenu {
    key: host::MenuKey,
}

#[cfg(feature = "native-menus")]
impl NativeMenu {
    fn next_key() -> host::MenuKey {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(0);
        host::MenuKey(NEXT.fetch_add(1, Ordering::Relaxed))
    }

    /// Have the event thread build `plan`. Posted: nothing waits for it, and
    /// whatever is sent about this menu later comes after it.
    fn build(plan: MenuPlan) -> Self {
        let key = Self::next_key();
        on_event_thread(move |_| host::build(key, plan));
        Self { key }
    }

    /// A menu the app built with muda itself, on the thread that built it:
    /// the event thread, the only one muda's objects work on.
    pub(crate) fn adopt(menu: muda::Menu) -> Self {
        let key = Self::next_key();
        host::adopt(key, menu);
        Self { key }
    }

    /// Its name on the event thread.
    #[cfg_attr(
        all(any(freedesktop, not(feature = "system-tray")), not(test)),
        allow(dead_code, reason = "only a tray's menu is named to others")
    )]
    pub(crate) fn key(&self) -> host::MenuKey {
        self.key
    }
}

#[cfg(feature = "native-menus")]
impl Drop for NativeMenu {
    fn drop(&mut self) {
        let key = self.key;
        on_event_thread(move |_| host::remove(key));
    }
}

/// Send `planned` to the event thread, and have each mark follow its signal.
///
/// A write of the signal sends one command per item it marks, whatever the
/// item shows: muda flips a check item's native mark itself when it is
/// clicked, and the command puts it where the signal says, which is what keeps
/// an already-selected radio option checked when it is clicked again.
#[cfg(feature = "native-menus")]
fn send(planned: Planned) -> (NativeMenu, MenuRegistration) {
    let Planned {
        plan,
        mut registration,
        marks,
    } = planned;
    let menu = NativeMenu::build(plan);
    let key = menu.key;
    for PlannedMark { id, checked, is_on } in marks {
        // The first run is the effect's own start: the item is built with the
        // mark it had when it was planned, and that is sent already.
        let mut sent = Some(checked);
        registration.watch(move || {
            let Some(on) = is_on() else { return };
            if sent.take() == Some(on) {
                return;
            }
            let id = id.clone();
            on_event_thread(move |_| host::set_checked(key, &id, on));
        });
    }
    (menu, registration)
}

/// Build a native menu bar from a list of `(label, Menu)` pairs.
///
/// Each pair becomes a top-level submenu in the menu bar. Callbacks are
/// registered in the thread-local registry, and the ids are recorded in
/// [`MENU_BAR_REGISTRATION`] — so building a new bar releases the previous
/// build's, instead of leaving it in the registry forever.
#[cfg(feature = "native-menus")]
pub(crate) fn build_native_menu_bar(menus: Vec<(&str, Menu)>) -> NativeMenuBar {
    let (menu_bar, registration) = send(Planned::bar(menus));
    // Bound outside the borrow: dropping the displaced token drops user
    // callbacks, whose `Drop` may re-enter the registry.
    let _previous = MENU_BAR_REGISTRATION.with(|slot| slot.borrow_mut().replace(registration));
    menu_bar
}

/// Build a tray's context menu from a unified `Menu`.
///
/// Returns the token holding this build's ids alongside the menu; the caller
/// keeps it for as long as the menu is live (see [`MenuRegistration`]).
#[cfg(feature = "native-menus")]
#[cfg_attr(
    all(any(freedesktop, not(feature = "system-tray")), not(test)),
    allow(dead_code, reason = "Linux's tray menus are ksni's")
)]
pub(crate) fn build_native_menu(menu: Menu) -> (NativeMenu, MenuRegistration) {
    send(Planned::tray(menu))
}

/// Set up the global muda event handler. Call once during app init.
///
/// This single handler covers both native menu events and tray context
/// menu events (tray-icon re-exports this muda, so they share one static).
#[cfg(feature = "native-menus")]
pub(crate) fn install_menu_event_handler() {
    muda::MenuEvent::set_event_handler(Some(std::sync::Arc::new(|event: muda::MenuEvent| {
        let id = event.id().0.clone();
        crate::shell::rinch_runtime::run_on_main_thread(move || {
            dispatch_menu_event(&id);
        });
    })));
}

// ── Platform-specific menu attachment ───────────────────────────────────────

/// Attach a native menu bar to a window (Windows).
///
/// Waits for the event thread's answer, since the chords rinch matches itself
/// depend on it: marks [`NATIVE_ACCELERATOR_ATTACHED`] only on the success path this
/// already has: `window.window_handle()` answering `Ok`, that handle being
/// `Win32`, and `init_for_hwnd` itself returning `Ok` — not on `target_os`
/// alone (review of #1304). Any other window never marks it, so
/// `skips_rinch_chord` keeps matching a `native_bar` item's chord through
/// rinch's own registry on one, rather than losing it to neither path.
#[cfg(all(feature = "native-menus", target_os = "windows"))]
pub(crate) fn attach_menu_to_window(menu: &NativeMenuBar, window: &dyn winit::window::Window) {
    if MENU_BAR_IN_DOCUMENT.with(|f| f.get()) {
        return;
    }
    let key = menu.key;
    let attached = crate::shell::event_host::ask_window(window, move |window| {
        let hwnd = crate::shell::event_host::platform::win32_hwnd(window)?;
        // Safety: hwnd is a valid window handle from winit, and we're on its thread.
        Some(unsafe { host::menu(key)?.init_for_hwnd(hwnd) }.is_ok())
    });
    match attached {
        Ok(Some(true)) => mark_native_accelerator_attached(),
        Ok(Some(false)) => clear_native_accelerator_attached(),
        // No Win32 window, or none any more: nothing was tried.
        Ok(None) | Err(_) => {}
    }
}

/// Take the native menu bar off a window that is about to be destroyed
/// (Windows): muda keeps the HWNDs it serves and refuses one it already
/// has, and Windows may hand the destroyed window's HWND to the next one.
#[cfg(all(feature = "native-menus", target_os = "windows"))]
pub(crate) fn detach_menu_from_window(menu: &NativeMenuBar, window: &dyn winit::window::Window) {
    let key = menu.key;
    crate::shell::event_host::on_window(window, move |window| {
        let hwnd = crate::shell::event_host::platform::win32_hwnd(window);
        if let (Some(hwnd), Some(menu)) = (hwnd, host::menu(key)) {
            // Safety: the HWND is still valid (the window is dropped after
            // this), and we are on its thread.
            let _ = unsafe { menu.remove_for_hwnd(hwnd) };
        }
    });
    clear_native_accelerator_attached();
}

/// Nothing to take off: on macOS the bar belongs to the application, and on
/// Linux and the BSDs nothing was attached.
#[cfg(all(feature = "native-menus", any(target_os = "macos", freedesktop)))]
pub(crate) fn detach_menu_from_window(_menu: &NativeMenuBar, _window: &dyn winit::window::Window) {}

/// Attach a native menu bar to the application (macOS).
///
/// `init_for_nsapp` reports no failure (it returns `()`), so nothing waits for
/// it, and this marks [`NATIVE_ACCELERATOR_ATTACHED`] right after sending it — still gated on
/// this function actually running, which is what review of #1304 asked for
/// in place of a bare `target_os` guess.
#[cfg(all(feature = "native-menus", target_os = "macos"))]
pub(crate) fn attach_menu_to_window(menu: &NativeMenuBar, _window: &dyn winit::window::Window) {
    let key = menu.key;
    on_event_thread(move |_| {
        if let Some(menu) = host::menu(key) {
            menu.init_for_nsapp();
        }
    });
    mark_native_accelerator_attached();
}

/// Attach a native menu bar to a window (Linux and the BSDs: nothing to
/// attach, every window there wears the DOM bar, `with_menu_bar_in_document`).
#[cfg(all(feature = "native-menus", freedesktop))]
pub(crate) fn attach_menu_to_window(_menu: &NativeMenuBar, _window: &dyn winit::window::Window) {}

/// The native menu bar a window wears: a menu of muda's, with `native-menus`.
///
/// The shell holds one as an `Option` and hands it to
/// [`attach_menu_to_window`] and [`detach_menu_from_window`] as a window is
/// made and taken down.
#[cfg(feature = "native-menus")]
pub(crate) type NativeMenuBar = NativeMenu;

/// Without `native-menus` there is no native menu bar (#2435), and this type
/// has no values: the shell's `Option<NativeMenuBar>` is always `None`, and
/// the compiler, not a runtime check, is what says no attach or detach below
/// can run. A window's [`Menu`] is the DOM bar instead, its chords armed by
/// [`register_menu_shortcuts`].
#[cfg(all(feature = "windowing", not(feature = "native-menus")))]
pub(crate) enum NativeMenuBar {}

/// No native menu bar exists to attach (see the uninhabited [`NativeMenuBar`]).
#[cfg(all(feature = "windowing", not(feature = "native-menus")))]
pub(crate) fn attach_menu_to_window(menu: &NativeMenuBar, _window: &dyn winit::window::Window) {
    match *menu {}
}

/// No native menu bar exists to take off (see the uninhabited [`NativeMenuBar`]).
#[cfg(all(feature = "windowing", not(feature = "native-menus")))]
pub(crate) fn detach_menu_from_window(menu: &NativeMenuBar, _window: &dyn winit::window::Window) {
    match *menu {}
}
