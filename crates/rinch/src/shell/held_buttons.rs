//! Whether any mouse button is physically held, asked of the operating
//! system rather than read off the event stream (issue #381).
//!
//! A desktop pointer-capture drag whose release was swallowed — by a native
//! context menu's grab, a modal dialog, a window manager — cannot be told from
//! a live one by the events rinch receives: winit's `PointerMoved` carries no
//! button mask, and a flag kept from the press and release events is cleared
//! by exactly the release that went missing. The OS knows, independent of the
//! events it delivered:
//!
//! | Platform | Query | Answers |
//! |---|---|---|
//! | X11 | `QueryPointer` on the root window, over rinch's own connection: the core pointer's `Button1`–`Button3` mask | `Some` |
//! | Windows | `GetAsyncKeyState` on `VK_LBUTTON`, `VK_RBUTTON`, `VK_MBUTTON`, `VK_XBUTTON1`, `VK_XBUTTON2` (the physical buttons; any held counts, so a swapped mouse needs no mapping) | `Some` |
//! | macOS | `+[NSEvent pressedMouseButtons]` | `Some` |
//! | Wayland, everything else | — a Wayland client knows only what the compositor sends it | `None` |
//!
//! `None` means "cannot tell" and heals nothing. The answer is the state *now*,
//! which can be ahead of the event being handled (a release the OS has
//! processed but not yet delivered); the caller,
//! `rinch_runtime::release_watch`, is what makes that safe.

use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

/// Whether any mouse button is held right now, by the OS's account; `None`
/// where the platform (or this window's backend) cannot answer, or there is
/// no OS window to say which backend it is.
pub(crate) fn any_mouse_button_held(window: Option<&dyn Window>) -> Option<bool> {
    #[cfg(test)]
    if let Some(answer) = fake::answer() {
        return answer;
    }
    let handle = window?.window_handle().ok()?;
    match handle.as_raw() {
        #[cfg(target_os = "linux")]
        RawWindowHandle::Xlib(_) | RawWindowHandle::Xcb(_) => x11::any_button_held(),
        #[cfg(target_os = "windows")]
        RawWindowHandle::Win32(_) => Some(windows::any_button_held()),
        #[cfg(target_os = "macos")]
        RawWindowHandle::AppKit(_) => Some(macos::any_button_held()),
        // Wayland (no query exists), and anything else.
        _ => None,
    }
}

/// A test's stand-in for the OS's answer, for the shell's own tests, which
/// drive the runtime with no OS window at all.
#[cfg(test)]
pub(crate) mod fake {
    use std::cell::Cell;

    thread_local! {
        static ANSWER: Cell<Option<Option<bool>>> = const { Cell::new(None) };
    }

    /// What the OS says from now until the guard drops.
    pub(crate) fn set(answer: Option<bool>) -> Guard {
        ANSWER.with(|a| a.set(Some(answer)));
        Guard
    }

    pub(super) fn answer() -> Option<Option<bool>> {
        ANSWER.with(Cell::get)
    }

    /// Forgets the fake answer when dropped.
    pub(crate) struct Guard;

    impl Drop for Guard {
        fn drop(&mut self) {
            ANSWER.with(|a| a.set(None));
        }
    }
}

#[cfg(target_os = "linux")]
mod x11 {
    use std::cell::RefCell;

    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{ConnectionExt as _, KeyButMask};
    use x11rb::rust_connection::RustConnection;

    thread_local! {
        /// rinch's own connection and the root window it asks about. Kept:
        /// the question is asked once per turn while a press is held.
        static CONN: RefCell<Option<(RustConnection, u32)>> = const { RefCell::new(None) };
    }

    /// The buttons that count as held: 4 and 5 are the wheel, and a wheel
    /// "button" is pressed and released in the same instant.
    pub(crate) fn held_mask() -> u16 {
        u16::from(KeyButMask::BUTTON1 | KeyButMask::BUTTON2 | KeyButMask::BUTTON3)
    }

    /// The core pointer's buttons, on a connection that failed dropped so the
    /// next question reconnects.
    pub(super) fn any_button_held() -> Option<bool> {
        CONN.with(|cell| {
            let mut slot = cell.borrow_mut();
            if slot.is_none() {
                let (conn, screen) = x11rb::connect(None).ok()?;
                let root = conn.setup().roots.get(screen)?.root;
                *slot = Some((conn, root));
            }
            let (conn, root) = slot.as_ref().expect("just connected");
            let answer = buttons_on(conn, *root);
            if answer.is_none() {
                *slot = None;
            }
            answer
        })
    }

    /// Whether `conn`'s server holds any of [`held_mask`]'s buttons.
    pub(crate) fn buttons_on<C: Connection>(conn: &C, root: u32) -> Option<bool> {
        let reply = conn.query_pointer(root).ok()?.reply().ok()?;
        Some(u16::from(reply.mask) & held_mask() != 0)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// Live: XTEST presses and releases each button on a private X
        /// server, and the query follows the server's state — not any event
        /// a client received. Needs a **private** Xvfb (`Xvfb :99`), never
        /// the session's own server, since it presses real buttons there. A
        /// rootless Xwayland does not do: its XTEST leaves the server's button
        /// state alone, and the test fails. Run alone:
        /// `DISPLAY=:99 cargo test -p rinch --lib
        /// shell::held_buttons::x11::tests::xtest_ -- --ignored --exact`.
        #[test]
        #[ignore = "needs a private X server; see the doc comment"]
        fn xtest_buttons_are_seen_held_and_released() {
            use x11rb::protocol::xproto;
            use x11rb::protocol::xtest::ConnectionExt as _;
            use x11rb::wrapper::ConnectionExt as _;

            let (conn, screen) = RustConnection::connect(None).unwrap();
            let root = conn.setup().roots[screen].root;
            let fake = |button: u8, down: bool| {
                let ty = if down {
                    xproto::BUTTON_PRESS_EVENT
                } else {
                    xproto::BUTTON_RELEASE_EVENT
                };
                conn.xtest_fake_input(ty, button, 0, root, 0, 0, 0).unwrap();
                conn.sync().unwrap();
            };
            assert_eq!(
                buttons_on(&conn, root),
                Some(false),
                "nothing held at the start"
            );
            for button in 1..=3 {
                fake(button, true);
                assert_eq!(buttons_on(&conn, root), Some(true), "button {button} held");
                fake(button, false);
                assert_eq!(
                    buttons_on(&conn, root),
                    Some(false),
                    "button {button} released"
                );
            }
            // A wheel notch is a press and release of button 4: never "held".
            fake(4, true);
            assert_eq!(
                buttons_on(&conn, root),
                Some(false),
                "the wheel holds nothing"
            );
            fake(4, false);
            // A chord: one button still held after the other's release.
            fake(1, true);
            fake(3, true);
            fake(3, false);
            assert_eq!(
                buttons_on(&conn, root),
                Some(true),
                "the left is still held"
            );
            fake(1, false);
            assert_eq!(buttons_on(&conn, root), Some(false));
            // The shared connection answers the same.
            assert_eq!(any_button_held(), Some(false));
        }
    }
}

#[cfg(target_os = "windows")]
mod windows {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, VK_LBUTTON, VK_MBUTTON, VK_RBUTTON, VK_XBUTTON1, VK_XBUTTON2,
    };

    /// Whether any physical mouse button is down. `GetAsyncKeyState` reads the
    /// physical buttons (a swapped mouse's left is `VK_RBUTTON`), so asking
    /// about every button needs no mapping.
    pub(super) fn any_button_held() -> bool {
        [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON, VK_XBUTTON1, VK_XBUTTON2]
            .into_iter()
            // SAFETY: a plain query of the async key state; no pointers.
            .any(|vk| unsafe { GetAsyncKeyState(i32::from(vk)) } as u16 & 0x8000 != 0)
    }
}

#[cfg(target_os = "macos")]
mod macos {
    use objc2::{class, msg_send};

    /// Whether any mouse button is down: `pressedMouseButtons` is the
    /// hardware's state (bit 0 the left button, 1 the right, 2 and up the
    /// others), not the state the app's event stream implies.
    pub(super) fn any_button_held() -> bool {
        // SAFETY: `+[NSEvent pressedMouseButtons]` is a class getter answering
        // an `NSUInteger` (macOS 10.6+), callable from any thread.
        let pressed: usize = unsafe { msg_send![class!(NSEvent), pressedMouseButtons] };
        pressed != 0
    }
}
