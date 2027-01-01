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
//! | X11 (Linux and the BSDs) | XInput 2 `XIQueryPointer` on each master pointer, over rinch's own connection: buttons 1–3 and 8 and up (4–7 are the wheels); without XInput 2, core `QueryPointer`'s `Button1`–`Button3` | `Some` |
//! | Windows | `GetAsyncKeyState` on `VK_LBUTTON`, `VK_RBUTTON`, `VK_MBUTTON`, `VK_XBUTTON1`, `VK_XBUTTON2` (the physical buttons; any held counts, so a swapped mouse needs no mapping) | `Some` |
//! | macOS | `+[NSEvent pressedMouseButtons]` | `Some` |
//! | Wayland, everything else | — a Wayland client knows only what the compositor sends it | `None` |
//!
//! `None` means "cannot tell" and heals nothing. The answer is the state *now*,
//! which can be ahead of the event being handled (a release the OS has
//! processed but not yet delivered); the caller,
//! `rinch_runtime::release_watch`, is what makes that safe.

use winit::window::Window;

use super::event_host::ask_window;
#[cfg(any(freedesktop, target_os = "windows", target_os = "macos"))]
use super::event_host::platform::WindowSystem;
use super::event_host::platform::window_system_of;

/// Whether any mouse button is held right now, by the OS's account; `None`
/// where the platform (or this window's backend) cannot answer, or there is
/// no OS window to say which backend it is.
pub(crate) fn any_mouse_button_held(window: Option<&dyn Window>) -> Option<bool> {
    #[cfg(test)]
    if let Some(answer) = fake::answer() {
        fake::count_question();
        return answer;
    }
    ask_window(window?, |window| match window_system_of(window) {
        #[cfg(any(
            target_os = "linux",
            target_os = "freebsd",
            target_os = "dragonfly",
            target_os = "netbsd",
            target_os = "openbsd"
        ))]
        WindowSystem::X11 => x11::any_button_held(),
        #[cfg(target_os = "windows")]
        WindowSystem::Win32 => Some(windows::any_button_held()),
        #[cfg(target_os = "macos")]
        WindowSystem::AppKit => Some(macos::any_button_held()),
        // Wayland (no query exists), and anything else.
        _ => None,
    })
    .unwrap_or(None)
}

/// A test's stand-in for the OS's answer, for the shell's own tests, which
/// drive the runtime with no OS window at all.
#[cfg(test)]
pub(crate) mod fake {
    use std::cell::Cell;

    thread_local! {
        static ANSWER: Cell<Option<Option<bool>>> = const { Cell::new(None) };
        static ASKED: Cell<u32> = const { Cell::new(0) };
    }

    /// How many times the OS has been asked on this thread while a fake
    /// answer was set: each is a round trip to the X server on X11 (#3661).
    pub(crate) fn questions() -> u32 {
        ASKED.with(Cell::get)
    }

    pub(super) fn count_question() {
        ASKED.with(|n| n.set(n.get() + 1));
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

#[cfg(any(
    target_os = "linux",
    target_os = "freebsd",
    target_os = "dragonfly",
    target_os = "netbsd",
    target_os = "openbsd"
))]
mod x11;

#[cfg(all(
    test,
    any(
        target_os = "linux",
        target_os = "freebsd",
        target_os = "dragonfly",
        target_os = "netbsd",
        target_os = "openbsd"
    )
))]
mod x11_tests;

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
