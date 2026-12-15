//! The xdg-activation token of a click on a Linux tray icon or menu item (#3115).
//!
//! A StatusNotifierHost on Wayland asks the compositor for a token for the
//! click and hands it to the item with `ProvideXdgActivationToken`; ksni
//! (0.3.7 on) gives it to the click being handled through
//! `ksni::current_xdg_activation_token`, from inside `Tray::activate` or a
//! menu item's closure. The specification has the host send it before the
//! click, but KDE sends the click at once and the token when KWin has
//! answered, a few milliseconds later. ksni gives a token that comes up to
//! its grace period (20 ms) after the click to that click, if the click is
//! still being handled; later, it keeps it for the next click. So a click
//! with no token yet waits up to [`TOKEN_WAIT`] for one, on the tray's
//! runtime ([`super::runtime`]), which reads the call meanwhile.

use std::time::{Duration, Instant};

/// How long a click with no token waits for one: ksni's grace period
/// (`TOKEN_GRACE_PERIOD`, 20 ms). A token that comes later goes to the next
/// click, so a longer wait would only delay this one.
pub(super) const TOKEN_WAIT: Duration = Duration::from_millis(20);

/// How often the wait looks again.
const POLL: Duration = Duration::from_millis(1);

/// The token of the click ksni is handling, waited for as above. Called on
/// the tray's runtime, from inside `Tray::activate` or a menu item's closure:
/// anywhere else ksni answers `None`.
///
/// Only on Wayland (`WAYLAND_DISPLAY` set): elsewhere a token raises nothing,
/// and no host sends one, so a click is not held up for it.
pub(super) fn click_token() -> Option<String> {
    let wait = if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        TOKEN_WAIT
    } else {
        Duration::ZERO
    };
    if wait.is_zero() {
        return ksni::current_xdg_activation_token();
    }
    // The wait blocks this worker thread: `block_in_place` hands the
    // worker's queued tasks to another thread first. Without it the call
    // that carries the token sat in this worker's queue until the click had
    // given up on it (measured: answered 20 ms after the click, at the end of
    // the wait, with two worker threads or four).
    tokio::task::block_in_place(|| wait_for_token(ksni::current_xdg_activation_token, wait))
}

/// What `read` answers, asked again every [`POLL`] until it answers `Some`
/// or `wait` has passed (asked once more at the end).
pub(super) fn wait_for_token(read: impl Fn() -> Option<String>, wait: Duration) -> Option<String> {
    let deadline = Instant::now() + wait;
    loop {
        if let Some(token) = read() {
            return Some(token);
        }
        let now = Instant::now();
        if now >= deadline {
            return None;
        }
        std::thread::sleep(POLL.min(deadline - now));
    }
}
