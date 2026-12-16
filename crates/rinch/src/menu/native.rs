//! The native (muda) menu bar: building muda menus from a `Menu`, the event
//! handler, and attaching the bar to a window.

#[cfg(feature = "native-menus")]
use super::*;

// ── Build functions (Menu → muda types) ─────────────────────────────────────

/// Build a native menu bar from a list of `(label, Menu)` pairs.
///
/// Each pair becomes a top-level submenu in the menu bar. Callbacks are
/// registered in the thread-local registry, and the ids are recorded in
/// [`MENU_BAR_REGISTRATION`] — so building a new bar releases the previous
/// build's, instead of leaving it in the registry forever.
#[cfg(feature = "native-menus")]
pub(crate) fn build_native_menu_bar(menus: Vec<(&str, Menu)>) -> muda::Menu {
    let mut registration = MenuRegistration::default();
    let menu_bar = muda::Menu::new();
    for (label, menu) in menus {
        let submenu = muda::Submenu::new(label, true);
        // `true`: this bar is attached to the window (`attach_menu_to_window`)
        // on macOS and Windows, so the OS already matches each item's
        // accelerator — see `build_muda_item`'s `native_bar` param (#1170, B).
        build_muda_entries(&submenu, menu, &mut registration, true);
        let _ = menu_bar.append(&submenu);
    }
    // Bound outside the borrow: dropping the displaced token drops user
    // callbacks, whose `Drop` may re-enter the registry.
    let _previous = MENU_BAR_REGISTRATION.with(|slot| slot.borrow_mut().replace(registration));
    menu_bar
}

/// Build a muda `Menu` from a unified `Menu` (for tray context menus).
///
/// Returns the token holding this build's ids alongside the menu; the caller
/// keeps it for as long as the menu is live (see [`MenuRegistration`]).
#[cfg(feature = "native-menus")]
// Its callers are the tray (`system-tray`, not on Linux, which uses ksni) and
// the tests.
#[cfg_attr(any(freedesktop, not(feature = "system-tray")), allow(dead_code))]
pub(crate) fn build_muda_menu(menu: Menu) -> (muda::Menu, MenuRegistration) {
    let mut registration = MenuRegistration::default();
    let muda_menu = muda::Menu::new();
    for entry in menu.entries {
        match entry {
            MenuEntryInner::Item(item) => {
                // `false`: a tray context menu is never attached to a window
                // (`attach_menu_to_window`), so its accelerators are shown
                // only while the menu is open and are not the OS-wide
                // interception a window menu bar's are — rinch's own chord
                // matching is the only thing that fires these from the
                // keyboard (#1170, B).
                let muda_item = build_muda_item(&item, &mut registration, false);
                let _ = muda_menu.append(&*muda_item);
            }
            MenuEntryInner::Separator => {
                let _ = muda_menu.append(&muda::PredefinedMenuItem::separator());
            }
            MenuEntryInner::Submenu { label, menu } => {
                let submenu = muda::Submenu::new(&label, true);
                build_muda_entries(&submenu, menu, &mut registration, false);
                let _ = muda_menu.append(&submenu);
            }
        }
    }
    (muda_menu, registration)
}

/// Recursively populate a muda Submenu from a unified Menu.
///
/// `native_bar` says whether this submenu ends up in the window menu bar built
/// by [`build_native_menu_bar`] (and so attached to the window with
/// [`attach_menu_to_window`]) rather than a tray context menu's — see
/// [`build_muda_item`].
#[cfg(feature = "native-menus")]
pub(super) fn build_muda_entries(
    submenu: &muda::Submenu,
    menu: Menu,
    registration: &mut MenuRegistration,
    native_bar: bool,
) {
    for entry in menu.entries {
        match entry {
            MenuEntryInner::Item(item) => {
                let muda_item = build_muda_item(&item, registration, native_bar);
                let _ = submenu.append(&*muda_item);
            }
            MenuEntryInner::Separator => {
                let _ = submenu.append(&muda::PredefinedMenuItem::separator());
            }
            MenuEntryInner::Submenu { label, menu } => {
                let nested = muda::Submenu::new(&label, true);
                build_muda_entries(&nested, menu, registration, native_bar);
                let _ = submenu.append(&nested);
            }
        }
    }
}

/// Build a single muda MenuItem, register its callback and shortcut.
///
/// `native_bar` is issue #1170's "B": on macOS and Windows, a window menu bar
/// is wired into the OS (`attach_menu_to_window` calls `init_for_nsapp` /
/// `init_for_hwnd`), so the OS itself resolves and matches each item's
/// `Accelerator` against the live keyboard layout before winit ever sees the
/// key — matching muda's own accelerator through rinch's chord registry too
/// would risk firing the callback twice for one keystroke on those platforms.
///
/// This item is tagged `native_bar` either way and **always** gets a
/// [`MENU_SHORTCUTS`] entry — the skip is decided later, at match time, by
/// [`skips_rinch_chord`] reading [`native_accelerator_attached`] (review of
/// #1304: deciding it here from `target_os` alone would leave the chord
/// unreachable by *either* path whenever the attach itself did not actually
/// succeed — a non-Win32 window handle, a failed `init_for_hwnd`, a
/// borderless window whose chrome is the DOM bar instead). So a `native_bar`
/// item's chord fires through rinch's own registry right up until
/// `attach_menu_to_window` records a real success, and is silent only from
/// that point on — never unconditionally. Linux has no such integration
/// (`attach_menu_to_window` is a no-op there — see the module's
/// platform-attachment section) and never marks the flag, so its window bar,
/// every tray menu item (`native_bar: false` — a tray's accelerator is shown
/// only while the menu is open, not an OS-wide interception) and the DOM
/// menu bar ([`register_menu_shortcuts_into`], unaffected by this parameter)
/// all keep matching through the registry exactly as before #1170.
#[cfg(feature = "native-menus")]
pub(super) fn build_muda_item(
    item: &MenuItem,
    registration: &mut MenuRegistration,
    native_bar: bool,
) -> Box<dyn muda::IsMenuItem> {
    // A window-bar chord a focused control could keep gets no native
    // accelerator: the OS would match it ahead of the control (#1284, #1291).
    // rinch's registry matches it instead, and the label carries the key.
    let native_ok = !native_bar
        || item
            .shortcut
            .as_deref()
            .and_then(parse_shortcut_for_matching)
            .is_none_or(|p| native_accelerator_allowed(p.ctrl_or_cmd, p.alt, p.code));
    let accelerator = if native_ok {
        item.shortcut.as_ref().and_then(|s| parse_shortcut(s))
    } else {
        None
    };
    let label = native_item_label(
        &item.label,
        (!native_ok).then_some(item.shortcut.as_deref()).flatten(),
    );
    let label = label.as_str();
    // A checkbox or radio item is a muda `CheckMenuItem` (muda has no radio
    // item; a radio option is a check item whose mark the group's signal moves).
    // Its mark follows the item's signal through a watcher, so a write from the
    // app moves it, and so does the click: muda flips a check item's native
    // state itself, and the watcher then puts it where the signal says — which
    // is what keeps an already-selected radio option checked when clicked again.
    let (muda_item, id): (Box<dyn muda::IsMenuItem>, String) = match &item.toggle {
        Some(toggle) => {
            let check = muda::CheckMenuItem::new(
                label,
                item.enabled,
                item.checked_now().unwrap_or(false),
                accelerator,
            );
            let id = check.id().0.clone();
            let is_on = Rc::clone(&toggle.is_on);
            let mark = check.clone();
            registration.watch(move || {
                if let Some(on) = is_on() {
                    mark.set_checked(on);
                }
            });
            (Box::new(check), id)
        }
        None => {
            let plain = muda::MenuItem::new(label, item.enabled, accelerator);
            let id = plain.id().0.clone();
            (Box::new(plain), id)
        }
    };

    // A disabled item fires nothing. muda will not emit a `MenuEvent` for one,
    // and the in-app menu bar already skips its click handler — but registering
    // its chord anyway let `match_shortcut` run the callback the greyed-out item
    // refuses to run, *and* swallow the keystroke on the way.
    if !item.enabled {
        return muda_item;
    }

    // Register callback, owned by the scope that created it rather than by
    // whoever is building this menu.
    if let Some(cb) = item.activation() {
        registration.register_callback(&id, cb, item.callback_owner.clone(), item.callback_frame);
    }

    // Register the shortcut unconditionally; whether it ever matches is
    // decided at dispatch time by `skips_rinch_chord` — see this function's
    // doc.
    if let Some(shortcut_str) = &item.shortcut {
        registration.register_shortcut_native_bar(shortcut_str, &id, native_bar && native_ok);
    }

    muda_item
}

/// The text of a native menu item whose chord was kept off the OS
/// accelerator table ([`native_accelerator_allowed`]): on Windows the label,
/// a tab and the shortcut as written — the tab is how a Win32 menu right-aligns
/// an accelerator's text, which is what muda writes for one it installs. macOS
/// has no such column without a key equivalent, so the label stays bare there
/// (and on Linux, whose window bar is never shown natively).
#[cfg(feature = "native-menus")]
pub(super) fn native_item_label(label: &str, unbound_shortcut: Option<&str>) -> String {
    native_item_label_for(cfg!(target_os = "windows"), label, unbound_shortcut)
}

#[cfg(feature = "native-menus")]
pub(super) fn native_item_label_for(
    windows: bool,
    label: &str,
    unbound_shortcut: Option<&str>,
) -> String {
    match unbound_shortcut {
        Some(shortcut) if windows => format!("{label}\t{shortcut}"),
        _ => label.to_string(),
    }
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
/// Marks [`NATIVE_ACCELERATOR_ATTACHED`] only on the success path this
/// already has: `window.window_handle()` answering `Ok`, that handle being
/// `Win32`, and `init_for_hwnd` itself returning `Ok` — not on `target_os`
/// alone (review of #1304). Any other window never marks it, so
/// `skips_rinch_chord` keeps matching a `native_bar` item's chord through
/// rinch's own registry on one, rather than losing it to neither path.
#[cfg(all(feature = "native-menus", target_os = "windows"))]
pub(crate) fn attach_menu_to_window(menu: &muda::Menu, window: &dyn winit::window::Window) {
    use winit::raw_window_handle::HasWindowHandle;
    if MENU_BAR_IN_DOCUMENT.with(|f| f.get()) {
        return;
    }
    if let Ok(handle) = window.window_handle() {
        if let winit::raw_window_handle::RawWindowHandle::Win32(win32) = handle.as_raw() {
            let hwnd = win32.hwnd.get();
            // Safety: hwnd is a valid window handle from winit, and we're on the main thread.
            let attached = unsafe { menu.init_for_hwnd(hwnd) };
            if attached.is_ok() {
                mark_native_accelerator_attached();
            } else {
                clear_native_accelerator_attached();
            }
        }
    }
}

/// Take the native menu bar off a window that is about to be destroyed
/// (Windows): muda keeps the HWNDs it serves and refuses one it already
/// has, and Windows may hand the destroyed window's HWND to the next one.
#[cfg(all(feature = "native-menus", target_os = "windows"))]
pub(crate) fn detach_menu_from_window(menu: &muda::Menu, window: &dyn winit::window::Window) {
    use winit::raw_window_handle::HasWindowHandle;
    if let Ok(handle) = window.window_handle()
        && let winit::raw_window_handle::RawWindowHandle::Win32(win32) = handle.as_raw()
    {
        // Safety: the HWND is still valid (the window is dropped after this),
        // and we are on the main thread.
        let _ = unsafe { menu.remove_for_hwnd(win32.hwnd.get()) };
        clear_native_accelerator_attached();
    }
}

/// Nothing to take off: on macOS the bar belongs to the application, and on
/// Linux and the BSDs nothing was attached.
#[cfg(all(feature = "native-menus", any(target_os = "macos", freedesktop)))]
pub(crate) fn detach_menu_from_window(_menu: &muda::Menu, _window: &dyn winit::window::Window) {}

/// Attach a native menu bar to the application (macOS).
///
/// `init_for_nsapp` reports no failure (it returns `()`), so this marks
/// [`NATIVE_ACCELERATOR_ATTACHED`] right after calling it — still gated on
/// this function actually running, which is what review of #1304 asked for
/// in place of a bare `target_os` guess.
#[cfg(all(feature = "native-menus", target_os = "macos"))]
pub(crate) fn attach_menu_to_window(menu: &muda::Menu, _window: &dyn winit::window::Window) {
    menu.init_for_nsapp();
    mark_native_accelerator_attached();
}

/// Attach a native menu bar to a window (Linux and the BSDs: nothing to
/// attach, every window there wears the DOM bar, `with_menu_bar_in_document`).
#[cfg(all(feature = "native-menus", freedesktop))]
pub(crate) fn attach_menu_to_window(_menu: &muda::Menu, _window: &dyn winit::window::Window) {}

/// The native menu bar a window wears: muda's, with `native-menus`.
///
/// The shell holds one as an `Option` and hands it to
/// [`attach_menu_to_window`] and [`detach_menu_from_window`] as a window is
/// made and taken down.
#[cfg(feature = "native-menus")]
pub(crate) type NativeMenuBar = muda::Menu;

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
