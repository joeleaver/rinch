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

use std::sync::atomic::{AtomicU8, Ordering};
use std::time::{Duration, Instant};

/// How long a click with no token waits for one: ksni's grace period
/// (`TOKEN_GRACE_PERIOD`, 20 ms). A token that comes later goes to the next
/// click, so a longer wait would only delay this one.
pub(super) const TOKEN_WAIT: Duration = Duration::from_millis(20);

/// How often the wait looks again.
const POLL: Duration = Duration::from_millis(1);

/// The windowing system the shell's event loop runs on, as far as a click
/// needs it: [`NOT_RECORDED`] until the shell has said, else [`WAYLAND`] or
/// [`NOT_WAYLAND`].
static EVENT_LOOP: AtomicU8 = AtomicU8::new(NOT_RECORDED);
const NOT_RECORDED: u8 = 0;
const NOT_WAYLAND: u8 = 1;
const WAYLAND: u8 = 2;

/// The shell: its event loop runs on Wayland (`on`) or not (#3626). Set when
/// the loop can create surfaces, before any window or tray click.
pub(crate) fn set_event_loop_on_wayland(on: bool) {
    EVENT_LOOP.store(if on { WAYLAND } else { NOT_WAYLAND }, Ordering::Relaxed);
}

/// Whether the shell's event loop runs on Wayland, `None` before the shell
/// has said (no rinch event loop: an app that embeds rinch in its own).
fn event_loop_on_wayland() -> Option<bool> {
    match EVENT_LOOP.load(Ordering::Relaxed) {
        WAYLAND => Some(true),
        NOT_WAYLAND => Some(false),
        _ => None,
    }
}

/// How long a click with no token waits for one: [`TOKEN_WAIT`] when the
/// app's windows are Wayland surfaces, which a token can raise; none
/// otherwise (X11, XWayland under `App::prefer_x11`), where a token raises
/// nothing. `on_wayland` is the shell's event loop's backend; with none
/// recorded, the session's (`wayland_display`: `WAYLAND_DISPLAY` or
/// `WAYLAND_SOCKET` names one), which is the backend winit picks by default.
pub(super) fn token_wait(on_wayland: Option<bool>, wayland_display: bool) -> Duration {
    if on_wayland.unwrap_or(wayland_display) {
        TOKEN_WAIT
    } else {
        Duration::ZERO
    }
}

/// The token of the click ksni is handling, waited for as above. Called on
/// the tray's runtime, from inside `Tray::activate` or a menu item's closure:
/// anywhere else ksni answers `None`.
///
/// Waits only where a token can raise the app's window ([`token_wait`]), so
/// an app on X11 is not held up for one. A host that never sends one (GNOME's
/// AppIndicator extension) cannot be told from one that sends it late (KDE)
/// until the wait is over, so a click there waits the 20 ms.
pub(super) fn click_token() -> Option<String> {
    let wayland_display = ["WAYLAND_DISPLAY", "WAYLAND_SOCKET"]
        .iter()
        .any(|name| std::env::var_os(name).is_some_and(|v| !v.is_empty()));
    let wait = token_wait(event_loop_on_wayland(), wayland_display);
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
