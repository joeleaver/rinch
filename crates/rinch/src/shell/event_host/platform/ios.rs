//! Where UIKit says its on-screen keyboard is, which winit does not report.
//!
//! UIKit posts its notifications from inside the calls that cause them: a
//! field's focus makes winit's view the first responder, in winit's event
//! handler, and the keyboard's "will show" comes before that call returns. So
//! the observer only keeps the rectangle and wakes the loop, whose next turn
//! reads it ([`keyboard_inset`]).

use std::cell::{Cell, RefCell};

use objc2::encode::{Encode, Encoding};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject};
use objc2::{AnyThread, class, define_class, msg_send, sel};
use peniko::kurbo::{Rect, Size};
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

use super::keyboard_cover::keyboard_cover;

pub(crate) mod handles;
pub(crate) mod text_input;

/// `CGRect`.
#[repr(C)]
#[derive(Clone, Copy)]
struct CgRect {
    origin: CgPair,
    size: CgPair,
}

/// `CGPoint` and `CGSize`, whose encodings differ in name alone.
#[repr(C)]
#[derive(Clone, Copy)]
struct CgPair(f64, f64);

// SAFETY: the fields and the layout of UIKit's own `CGRect` on a 64-bit
// system, the only kind iOS runs on.
unsafe impl Encode for CgRect {
    const ENCODING: Encoding = Encoding::Struct(
        "CGRect",
        &[
            Encoding::Struct("CGPoint", &[f64::ENCODING, f64::ENCODING]),
            Encoding::Struct("CGSize", &[f64::ENCODING, f64::ENCODING]),
        ],
    );
}

#[link(name = "UIKit", kind = "framework")]
unsafe extern "C" {
    static UIKeyboardWillShowNotification: *const AnyObject;
    static UIKeyboardWillChangeFrameNotification: *const AnyObject;
    static UIKeyboardWillHideNotification: *const AnyObject;
    static UIKeyboardFrameEndUserInfoKey: *const AnyObject;
}

thread_local! {
    /// Where the keyboard is going, in the screen's coordinates; `None` while
    /// it is away.
    static KEYBOARD: Cell<Option<CgRect>> = const { Cell::new(None) };
    /// Kept for the life of the process: the centre does not hold it.
    static OBSERVER: RefCell<Option<Retained<Observer>>> = const { RefCell::new(None) };
}

define_class!(
    // SAFETY: `NSObject` asks nothing of a subclass, and this one has no
    // `Drop`.
    #[unsafe(super(NSObject))]
    #[name = "RinchKeyboardObserver"]
    #[ivars = fn()]
    struct Observer;

    impl Observer {
        /// Will show, or will change its frame.
        #[unsafe(method(keyboardWillMove:))]
        fn will_move(&self, notification: &AnyObject) {
            // SAFETY: an `NSNotification`, whose `userInfo` is a dictionary or
            // nil, which is checked (objc2 refuses a message to nil in a debug
            // build); the key's value is an `NSValue` holding a `CGRect`, which
            // UIKit documents.
            let frame = unsafe {
                let info: *mut AnyObject = msg_send![notification, userInfo];
                if info.is_null() {
                    return;
                }
                let value: *mut AnyObject =
                    msg_send![info, objectForKey: UIKeyboardFrameEndUserInfoKey];
                if value.is_null() {
                    return;
                }
                msg_send![value, CGRectValue]
            };
            self.keep(Some(frame));
        }

        #[unsafe(method(keyboardWillHide:))]
        fn will_hide(&self, _notification: &AnyObject) {
            self.keep(None);
        }
    }
);

impl Observer {
    fn keep(&self, frame: Option<CgRect>) {
        use objc2::DefinedClass;
        KEYBOARD.set(frame);
        (self.ivars())();
    }
}

/// Follow the keyboard from now on, calling `wake` on the main thread for
/// each move. `wake` runs inside UIKit's own call, so it may only wake the
/// loop. Once per process; on the main thread, where UIKit posts.
pub(crate) fn watch_keyboard(wake: fn()) {
    if OBSERVER.with_borrow(Option::is_some) {
        return;
    }
    let observer = Observer::alloc().set_ivars(wake);
    // SAFETY: `NSObject`'s `init`.
    let observer: Retained<Observer> = unsafe { msg_send![super(observer), init] };
    // SAFETY: the selectors are the class's own and take the notification; the
    // names are constants of UIKit, and the observer is never freed.
    unsafe {
        let centre: *mut AnyObject = msg_send![class!(NSNotificationCenter), defaultCenter];
        let nil: *const AnyObject = std::ptr::null();
        for (name, selector) in [
            (UIKeyboardWillShowNotification, sel!(keyboardWillMove:)),
            (
                UIKeyboardWillChangeFrameNotification,
                sel!(keyboardWillMove:),
            ),
            (UIKeyboardWillHideNotification, sel!(keyboardWillHide:)),
        ] {
            let _: () = msg_send![
                centre,
                addObserver: &*observer,
                selector: selector,
                name: name,
                object: nil
            ];
        }
    }
    OBSERVER.set(Some(observer));
}

/// How much of the bottom of `window` the keyboard covers, in points.
pub(crate) fn keyboard_inset(window: &dyn Window) -> f64 {
    let Some(frame) = KEYBOARD.get() else {
        return 0.0;
    };
    let Ok(RawWindowHandle::UiKit(handle)) = window.window_handle().map(|h| h.as_raw()) else {
        return 0.0;
    };
    let view = handle.ui_view.as_ptr() as *mut AnyObject;
    // SAFETY: winit's live `UIView`, on the main thread. `window` and `screen`
    // are nil for a view on no screen, which is checked; the screen is a
    // coordinate space's owner, and both calls return a `CGRect`.
    let (bounds, frame): (CgRect, CgRect) = unsafe {
        let ui_window: *mut AnyObject = msg_send![view, window];
        if ui_window.is_null() {
            return 0.0;
        }
        let screen: *mut AnyObject = msg_send![ui_window, screen];
        if screen.is_null() {
            return 0.0;
        }
        let space: *mut AnyObject = msg_send![screen, coordinateSpace];
        (
            msg_send![view, bounds],
            msg_send![view, convertRect: frame, fromCoordinateSpace: space],
        )
    };
    let CgRect { origin, size } = frame;
    let keyboard = Rect::new(origin.0, origin.1, origin.0 + size.0, origin.1 + size.1);
    keyboard_cover(Size::new(bounds.size.0, bounds.size.1), keyboard)
}
