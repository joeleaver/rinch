//! The macOS half of overlay windows (the non-activating panel and its
//! placement), and a window drag asked for from another thread.

use objc2::encode::{Encode, Encoding};
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use winit::error::RequestError;
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

use super::late_drag::{LEFT_DOWN, LateDrag, late_drag};

/// winit made a non-activating `NSPanel`; keep it from becoming the key
/// window on a click (`becomesKeyOnlyIfNeeded`: only a view that asks for
/// the keyboard makes it key, and winit's view does not), and keep it on
/// screen while its application is inactive, which for an overlay is
/// always (`hidesOnDeactivate` is `YES` by default on a panel).
pub(crate) fn configure_panel(window: &dyn Window) {
    let Ok(handle) = window.window_handle() else {
        return;
    };
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        return;
    };
    let view = handle.ns_view.as_ptr() as *mut AnyObject;
    // SAFETY: `ns_view` is winit's live `NSView`, on the main thread
    // (window creation runs there); `window` answers its `NSWindow`, which
    // winit created as an `NSPanel` (`with_panel(true)`), so both setters
    // exist on it.
    unsafe {
        let ns_window: *mut AnyObject = msg_send![view, window];
        if ns_window.is_null() {
            return;
        }
        let _: () = msg_send![ns_window, setBecomesKeyOnlyIfNeeded: true];
        let _: () = msg_send![ns_window, setHidesOnDeactivate: false];
    }
}

/// Set an exact window level and add collection behavior bits (#1549).
/// The bits are merged into what the window has ([`crate::shell::overlay_window::mac::merge`]),
/// dropping the ones they exclude, which AppKit would raise on.
pub(crate) fn place(window: &dyn Window, level: Option<isize>, collection: u64) {
    let Ok(handle) = window.window_handle() else {
        return;
    };
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        return;
    };
    let view = handle.ns_view.as_ptr() as *mut AnyObject;
    // SAFETY: as in `configure_panel`: winit's live `NSView` on the main
    // thread, and its `NSWindow`. `level` is an `NSWindowLevel`
    // (`NSInteger`), the collection behavior an `NSUInteger` bit set.
    unsafe {
        let ns_window: *mut AnyObject = msg_send![view, window];
        if ns_window.is_null() {
            return;
        }
        if let Some(level) = level {
            let _: () = msg_send![ns_window, setLevel: level];
        }
        if collection != 0 {
            let current: usize = msg_send![ns_window, collectionBehavior];
            let merged =
                crate::shell::overlay_window::mac::merge(current as u64, collection) as usize;
            let _: () = msg_send![ns_window, setCollectionBehavior: merged];
        }
    }
}

/// AppKit's `NSPoint`.
#[repr(C)]
#[derive(Clone, Copy)]
struct Point {
    x: f64,
    y: f64,
}

// SAFETY: `NSPoint` is `CGPoint`, a C struct of two `CGFloat`s, `f64` on every
// macOS rinch builds for.
unsafe impl Encode for Point {
    const ENCODING: Encoding = Encoding::Struct("CGPoint", &[f64::ENCODING, f64::ENCODING]);
}

/// Drag `window` for an interface that asked from its own thread
/// ([`late_drag`]). winit's `drag_window` takes AppKit's current event
/// whatever it is, and panics when there is none.
pub(super) fn drag_window(window: &dyn Window) -> Result<(), RequestError> {
    // SAFETY: class getters and a getter on the live application object, on
    // the main thread.
    let (current, held) = unsafe {
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        let event: *mut AnyObject = msg_send![app, currentEvent];
        let current = (!event.is_null()).then(|| -> usize { msg_send![event, type] });
        let pressed: usize = msg_send![class!(NSEvent), pressedMouseButtons];
        (current, pressed & 1 != 0)
    };
    match late_drag(current, held) {
        LateDrag::CurrentEvent => window.drag_window(),
        LateDrag::NewPress => {
            drag_from_a_new_press(window);
            Ok(())
        }
        LateDrag::Over => {
            tracing::debug!("the button was released before the window could be dragged");
            Ok(())
        }
    }
}

fn drag_from_a_new_press(window: &dyn Window) {
    let Ok(handle) = window.window_handle() else {
        return;
    };
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        return;
    };
    let view = handle.ns_view.as_ptr() as *mut AnyObject;
    // SAFETY: as in `configure_panel`: winit's live `NSView` on the main
    // thread, and its `NSWindow`. The event is made with AppKit's own
    // constructor, for a left press where the pointer is, and released by the
    // autorelease pool of the run loop's turn.
    unsafe {
        let ns_window: *mut AnyObject = msg_send![view, window];
        if ns_window.is_null() {
            return;
        }
        let at: Point = msg_send![ns_window, mouseLocationOutsideOfEventStream];
        let number: isize = msg_send![ns_window, windowNumber];
        let process: *mut AnyObject = msg_send![class!(NSProcessInfo), processInfo];
        let now: f64 = msg_send![process, systemUptime];
        let press: *mut AnyObject = msg_send![
            class!(NSEvent),
            mouseEventWithType: LEFT_DOWN,
            location: at,
            modifierFlags: 0usize,
            timestamp: now,
            windowNumber: number,
            context: std::ptr::null_mut::<AnyObject>(),
            eventNumber: 0isize,
            clickCount: 1isize,
            pressure: 1.0f32,
        ];
        if !press.is_null() {
            let _: () = msg_send![ns_window, performWindowDragWithEvent: press];
        }
    }
}
