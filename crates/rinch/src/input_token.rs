//! The xdg-activation token of the input a callback answers (#3115).
//!
//! On Wayland an app may raise its own window only with a token from the
//! input that asked for it. Input on the app's own windows reaches the
//! compositor through the window, and the shell takes the token itself
//! (`request_activation_token`).
//! Input on things rinch shows *outside* its windows does not: a click on a
//! tray icon or one of its menu items, or on a notification, goes to the
//! desktop's shell, which asks the compositor for a token and hands it to the
//! app over D-Bus (`ProvideXdgActivationToken` on the StatusNotifierItem, the
//! `ActivationToken` signal of `org.freedesktop.Notifications`, the
//! `activation-token` platform data of the notification portal's
//! `ActionInvoked`).
//!
//! The backends that receive such a token run the app's callback for that
//! input inside `with_input_token`. While it runs,
//! `input_activation_token` answers the token, and the window requests that
//! bring a window forward (`show_current_window`, `focus_current_window`,
//! `WindowHandle::show` and `WindowHandle::focus`) carry it to the shell, as
//! `activate_current_window_with_token` does. So a tray's "Open" item or a
//! notification's click raises the window with no code of the app's own.
//!
//! The token lives on the thread the callbacks run on (the main thread), for
//! exactly as long as the callback: a timer or an effect started there runs
//! later, outside the input, and has none, as a browser's user activation
//! does not outlive its event either.

use std::cell::RefCell;

thread_local! {
    static CURRENT: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// The xdg-activation token of the input the running callback answers, if
/// the desktop sent one (#3115).
///
/// `Some` only inside a callback rinch runs for input outside the app's
/// windows that came with a token: on Linux, a tray icon's
/// `TrayIconBuilder::on_activate` (and its default click), a tray menu item's `on_click`, and a notification's
/// `on_click` and action buttons. Elsewhere, and on a desktop that sends no
/// token (a tray on X11 or GNOME's AppIndicator extension, Windows, macOS),
/// it is `None`. A notification server may send one on X11 too (Plasma sends
/// the X11 startup id): there `show_current_window()` inside `on_click`
/// focuses a shown window as `focus_current_window()` does.
///
/// The window requests read it themselves: inside such a callback,
/// `show_current_window()` and `focus_current_window()` raise the window with
/// the token (as `activate_current_window_with_token` does), so an app needs
/// this only to hand the token on, for instance to a program it starts
/// (`XDG_ACTIVATION_TOKEN`), so that the program's window gets the focus. A
/// token is meant for one activation.
///
/// # Example
///
/// ```ignore
/// MenuItem::new("Open terminal").on_click(|| {
///     let mut child = std::process::Command::new("foot");
///     if let Some(token) = input_activation_token() {
///         child.env("XDG_ACTIVATION_TOKEN", token);
///     }
///     let _ = child.spawn();
/// })
/// ```
pub fn input_activation_token() -> Option<String> {
    CURRENT
        .try_with(|current| current.borrow().clone())
        .ok()
        .flatten()
}

/// Run `f` as the answer to an input that came with `token`
/// ([`input_activation_token`] answers it while `f` runs). The token that was
/// current before is put back afterwards, also when `f` panics, so a
/// callback run from inside another sees its own input's token and the outer
/// one gets its own back.
#[cfg_attr(
    not(any(feature = "system-tray", feature = "notifications")),
    allow(dead_code)
)]
pub(crate) fn with_input_token<R>(token: Option<String>, f: impl FnOnce() -> R) -> R {
    struct Restore(Option<Option<String>>);
    impl Drop for Restore {
        fn drop(&mut self) {
            if let Some(previous) = self.0.take() {
                let _ = CURRENT.try_with(|current| *current.borrow_mut() = previous);
            }
        }
    }
    let previous = CURRENT
        .try_with(|current| std::mem::replace(&mut *current.borrow_mut(), token))
        .ok();
    let _restore = Restore(previous);
    f()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_token_is_the_callbacks_and_only_while_it_runs_3115() {
        assert_eq!(input_activation_token(), None);
        let seen = with_input_token(Some("kwin-41".into()), input_activation_token);
        assert_eq!(seen.as_deref(), Some("kwin-41"));
        assert_eq!(input_activation_token(), None, "gone once it returns");
    }

    #[test]
    fn a_nested_callback_sees_its_own_token_and_the_outer_gets_its_back_3115() {
        with_input_token(Some("outer".into()), || {
            with_input_token(None, || assert_eq!(input_activation_token(), None));
            assert_eq!(input_activation_token().as_deref(), Some("outer"));
            with_input_token(Some("inner".into()), || {
                assert_eq!(input_activation_token().as_deref(), Some("inner"));
            });
            assert_eq!(input_activation_token().as_deref(), Some("outer"));
        });
        assert_eq!(input_activation_token(), None);
    }

    #[test]
    fn a_panicking_callback_leaves_no_token_behind_3115() {
        let caught = std::panic::catch_unwind(|| {
            with_input_token(Some("t".into()), || panic!("the app's callback"));
        });
        assert!(caught.is_err());
        assert_eq!(input_activation_token(), None);
    }
}
