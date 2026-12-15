//! What a primary click on the icon does.

use rinch_core::reactive::Owner;
use std::rc::Rc;

/// What [`TrayIconBuilder::on_activate`](super::TrayIconBuilder::on_activate) was given.
pub(super) struct ActivateCallback {
    pub(super) cb: Rc<dyn Fn()>,
    pub(super) owner: Option<Owner>,
    /// The document and context root current at `on_activate` (issue #1032).
    pub(super) frame: rinch_core::CallbackFrame,
}

/// Source of the registry ids the activate callbacks are registered under.
pub(super) static ACTIVATE_COUNTER: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);

/// Register `activate` under a fresh id, in a registration of its own.
pub(super) fn register_activate(
    activate: Option<ActivateCallback>,
) -> (Option<String>, Option<crate::menu::MenuRegistration>) {
    let Some(ActivateCallback { cb, owner, frame }) = activate else {
        return (None, None);
    };
    let id = format!(
        "tray-activate-{}",
        ACTIVATE_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    );
    let mut registration = crate::menu::MenuRegistration::default();
    registration.register_callback(&id, cb, owner, frame);
    (Some(id), Some(registration))
}

/// Run what a primary click on the icon does, on the main thread: the
/// [`on_activate`](super::TrayIconBuilder::on_activate) callback registered under
/// `id`, or — with none — show the window, which is what a tray did before the
/// option existed.
///
/// `token` is the click's xdg-activation token, if the host sent one (Linux,
/// #3115): the callback runs with it as the input's
/// ([`input_activation_token`](crate::windows::input_activation_token)), so
/// the default click, and an `on_activate` that shows or focuses the window,
/// raise the window with it.
pub(super) fn run_activate(id: Option<String>, token: Option<String>) {
    crate::shell::rinch_runtime::run_on_main_thread(move || {
        crate::input_token::with_input_token(token, || match id {
            Some(id) => {
                crate::menu::dispatch_menu_event(&id);
            }
            None => crate::windows::show_current_window(),
        });
    });
}

/// Which activate callback each live tray runs on a left click, by the
/// tray-icon id. `tray-icon`'s click handler is one global, `Send` function, so
/// it carries only the id strings across; the callback itself stays in the
/// main thread's registry. A tray with no `on_activate` maps to `None`.
#[cfg(not(target_os = "linux"))]
pub(super) static ACTIVATE_IDS: std::sync::Mutex<
    Option<std::collections::HashMap<String, Option<String>>>,
> = std::sync::Mutex::new(None);

#[cfg(not(target_os = "linux"))]
pub(super) fn remember_activate(tray_id: String, activate_id: Option<String>) {
    let mut ids = ACTIVATE_IDS.lock().unwrap_or_else(|p| p.into_inner());
    ids.get_or_insert_with(Default::default)
        .insert(tray_id, activate_id);
}

#[cfg(not(target_os = "linux"))]
pub(super) fn forget_activate(tray_id: &str) {
    let mut ids = ACTIVATE_IDS.lock().unwrap_or_else(|p| p.into_inner());
    if let Some(ids) = ids.as_mut() {
        ids.remove(tray_id);
    }
}

/// The activate id for a click on `tray_id`; `None` when the tray has no
/// `on_activate`, or is not ours (then the click shows the window, as before).
#[cfg(not(target_os = "linux"))]
pub(super) fn activate_for(tray_id: &str) -> Option<String> {
    let ids = ACTIVATE_IDS.lock().unwrap_or_else(|p| p.into_inner());
    ids.as_ref()
        .and_then(|ids| ids.get(tray_id).cloned().flatten())
}

#[cfg(not(target_os = "linux"))]
pub(super) fn install_tray_click_handler() {
    use tray_icon::{MouseButton, MouseButtonState, TrayIconEvent};
    tray_icon::TrayIconEvent::set_event_handler(Some(|event: TrayIconEvent| {
        if let TrayIconEvent::Click {
            id,
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
            ..
        } = event
        {
            run_activate(activate_for(&id.0), None);
        }
    }));
}
