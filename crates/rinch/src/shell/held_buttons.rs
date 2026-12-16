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
//! | X11 | XInput 2 `XIQueryPointer` on each master pointer, over rinch's own connection: buttons 1–3 and 8 and up (4–7 are the wheels); without XInput 2, core `QueryPointer`'s `Button1`–`Button3` | `Some` |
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
    use x11rb::protocol::xinput::{ConnectionExt as _, Device, DeviceType};
    use x11rb::protocol::xproto::{ConnectionExt as _, KeyButMask};
    use x11rb::rust_connection::RustConnection;

    /// rinch's own connection: the root window it asks about, and the master
    /// pointers' XInput 2 devices where the server has XInput 2 (empty: ask
    /// the core pointer instead).
    pub(crate) struct Probe<C> {
        pub(crate) conn: C,
        pub(crate) root: u32,
        pub(crate) xi_pointers: Vec<u16>,
    }

    thread_local! {
        /// Kept: the question is asked once per turn while a press is held.
        static CONN: RefCell<Option<Probe<RustConnection>>> = const { RefCell::new(None) };
    }

    /// The core pointer's buttons that count as held: 4 and 5 are the wheel,
    /// and a wheel "button" is pressed and released in the same instant. The
    /// core mask has no bit for buttons 6 and up, which is why XInput 2 is
    /// asked first.
    pub(crate) fn core_mask() -> u16 {
        u16::from(KeyButMask::BUTTON1 | KeyButMask::BUTTON2 | KeyButMask::BUTTON3)
    }

    /// Whether an XInput 2 button mask (bit `n` is button `n`) holds a button
    /// that counts: 1–3, and 8 and up (back, forward and the rest). 4–7 are
    /// the vertical and horizontal wheel.
    pub(crate) fn xi_mask_holds(buttons: &[u32]) -> bool {
        const WHEEL_AND_UNUSED: u32 = 0b1111_0001; // bit 0 (no button 0), 4–7
        buttons.iter().enumerate().any(|(i, word)| {
            let counted = if i == 0 { !WHEEL_AND_UNUSED } else { u32::MAX };
            word & counted != 0
        })
    }

    impl<C: Connection> Probe<C> {
        /// Opens the probe on `conn`, negotiating XInput 2.0 for the master
        /// pointers' full button masks; without it, the core mask is used.
        /// Every master pointer is asked (there is one unless the user made
        /// more, with `xinput create-master`), since the window's events may
        /// come from any of them.
        pub(crate) fn new(conn: C, screen: usize) -> Option<Self> {
            let root = conn.setup().roots.get(screen)?.root;
            let xi_pointers = conn
                .xinput_xi_query_version(2, 0)
                .ok()
                .and_then(|c| c.reply().ok())
                .filter(|v| v.major_version >= 2)
                .and_then(|_| conn.xinput_xi_query_device(Device::ALL_MASTER).ok())
                .and_then(|c| c.reply().ok())
                .map(|reply| {
                    reply
                        .infos
                        .iter()
                        .filter(|d| d.type_ == DeviceType::MASTER_POINTER)
                        .map(|d| d.deviceid)
                        .collect()
                })
                .unwrap_or_default();
            Some(Self {
                conn,
                root,
                xi_pointers,
            })
        }

        /// Whether the server holds a button that counts.
        pub(crate) fn any_button_held(&self) -> Option<bool> {
            if !self.xi_pointers.is_empty() {
                let mut held = false;
                for &device in &self.xi_pointers {
                    let reply = self
                        .conn
                        .xinput_xi_query_pointer(self.root, device)
                        .ok()?
                        .reply()
                        .ok()?;
                    held |= xi_mask_holds(&reply.buttons);
                }
                return Some(held);
            }
            let reply = self.conn.query_pointer(self.root).ok()?.reply().ok()?;
            Some(u16::from(reply.mask) & core_mask() != 0)
        }
    }

    /// The pointer's buttons, on rinch's own connection; a connection that
    /// failed is dropped so the next question reconnects.
    pub(super) fn any_button_held() -> Option<bool> {
        CONN.with(|cell| {
            let mut slot = cell.borrow_mut();
            if slot.is_none() {
                let (conn, screen) = x11rb::connect(None).ok()?;
                *slot = Some(Probe::new(conn, screen)?);
            }
            let answer = slot.as_ref().expect("just connected").any_button_held();
            if answer.is_none() {
                *slot = None;
            }
            answer
        })
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// Bit `n` of the XInput 2 mask is button `n`: 1–3 and 8 and up count,
        /// the wheels (4–7) and the unused bit 0 do not.
        #[test]
        fn the_xi_mask_counts_buttons_but_not_wheels() {
            let one = |n: u32| {
                let mut words = vec![0u32; n as usize / 32 + 1];
                words[n as usize / 32] = 1 << (n % 32);
                words
            };
            for n in [1, 2, 3, 8, 9, 10, 31, 32, 40] {
                assert!(xi_mask_holds(&one(n)), "button {n} held");
            }
            for n in [0, 4, 5, 6, 7] {
                assert!(!xi_mask_holds(&one(n)), "bit {n} is no held button");
            }
            assert!(!xi_mask_holds(&[]));
            assert!(!xi_mask_holds(&[0, 0]));
        }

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
            let xi = Probe::new(RustConnection::connect(None).unwrap().0, screen).unwrap();
            assert!(!xi.xi_pointers.is_empty(), "Xvfb has XInput 2");
            let core = Probe {
                xi_pointers: Vec::new(),
                ..Probe::new(RustConnection::connect(None).unwrap().0, screen).unwrap()
            };
            let buttons_on = |_: &RustConnection, _: u32| {
                let answer = xi.any_button_held();
                assert_eq!(core.any_button_held(), answer, "core agrees on 1-5");
                answer
            };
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
            // Back and forward (8, 9): only XInput 2 has a bit for them.
            for button in [8, 9] {
                fake(button, true);
                assert_eq!(xi.any_button_held(), Some(true), "button {button} held");
                fake(button, false);
                assert_eq!(
                    xi.any_button_held(),
                    Some(false),
                    "button {button} released"
                );
            }
            // A horizontal wheel notch (6) holds nothing either.
            fake(6, true);
            assert_eq!(
                xi.any_button_held(),
                Some(false),
                "the side wheel holds nothing"
            );
            fake(6, false);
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
    /// about every button needs no mapping. It answers "up" for every button
    /// while another desktop is active (a UAC secure desktop); that desktop
    /// takes focus as well, and the blur heal ends the gesture first.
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
