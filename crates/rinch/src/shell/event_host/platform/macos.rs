//! The macOS half of overlay windows: the non-activating panel and its placement.

use objc2::msg_send;
use objc2::runtime::AnyObject;
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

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
