//! The two handles of a selection, and the magnifier over the one being
//! dragged.
//!
//! They are views beside winit's, over it, each as large as a finger needs, so
//! a touch on one never reaches the document. What a drag selects is the app's
//! to say (`RinchApp::drag_handle_to`): a handle tells where the finger has
//! gone ([`Ask::Handle`]) and is put where the selection's end then is, on the
//! loop's next turn.

use std::cell::{Cell, OnceCell, RefCell};

use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, NSObjectProtocol};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_core_foundation::{CGFloat, CGPoint, CGRect, CGSize};
use objc2_foundation::NSSet;
use objc2_ui_kit::{UIEvent, UIResponder, UITextLoupeSession, UITouch, UIView, UIWindow};

use super::text_input::{Ask, ask};

/// What a finger does to a handle. Points are the window's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum HandleDrag {
    /// It took the one at the selection's start, or its end, where the caret
    /// is at this point.
    Began {
        at_start: bool,
        caret: (f64, f64),
    },
    /// The caret there is to go here.
    Moved(f64, f64),
    Ended,
}

/// The knob's diameter and the bar's width.
const KNOB: CGFloat = 12.0;
const BAR: CGFloat = 2.0;
/// How far a touch may be from the caret: away from the selected text, towards
/// it, and past the knob. Little of the text, whose tap opens the menu.
const OUTWARDS: CGFloat = 28.0;
const INWARDS: CGFloat = 8.0;
const PAST: CGFloat = 26.0;

struct Ivars {
    at_start: bool,
    /// The caret it is at.
    caret: Cell<CGRect>,
    /// While a finger has it: from the caret's middle to the finger.
    grab: Cell<Option<(f64, f64)>>,
    bar: Retained<UIView>,
    knob: Retained<UIView>,
}

define_class!(
    // SAFETY: a `UIView` may be subclassed; a view that handles its touches
    // implements all four methods and calls no `super`; there is no `Drop`.
    #[unsafe(super(UIView, UIResponder))]
    #[name = "RinchSelectionHandle"]
    #[ivars = Ivars]
    struct Handle;

    impl Handle {
        #[unsafe(method(touchesBegan:withEvent:))]
        fn began(&self, touches: &NSSet<UITouch>, _event: Option<&UIEvent>) {
            let Some(finger) = self.finger(touches) else {
                return;
            };
            let caret = middle(self.ivars().caret.get());
            let grab = (finger.x - caret.0, finger.y - caret.1);
            self.ivars().grab.set(Some(grab));
            let at_start = self.ivars().at_start;
            ask(Ask::Handle(HandleDrag::Began { at_start, caret }));
        }

        #[unsafe(method(touchesMoved:withEvent:))]
        fn moved(&self, touches: &NSSet<UITouch>, _event: Option<&UIEvent>) {
            let (Some(finger), Some(grab)) = (self.finger(touches), self.ivars().grab.get())
            else {
                return;
            };
            let to = (finger.x - grab.0, finger.y - grab.1);
            magnify(self, to);
            ask(Ask::Handle(HandleDrag::Moved(to.0, to.1)));
        }

        #[unsafe(method(touchesEnded:withEvent:))]
        fn ended(&self, _touches: &NSSet<UITouch>, _event: Option<&UIEvent>) {
            self.let_go();
        }

        #[unsafe(method(touchesCancelled:withEvent:))]
        fn cancelled(&self, _touches: &NSSet<UITouch>, _event: Option<&UIEvent>) {
            self.let_go();
        }
    }

    unsafe impl NSObjectProtocol for Handle {}
);

impl Handle {
    fn new(at_start: bool, mtm: MainThreadMarker) -> Retained<Self> {
        let part = || {
            // SAFETY: `UIView`'s own initializer.
            unsafe { msg_send![UIView::alloc(mtm), initWithFrame: CGRect::ZERO] }
        };
        let (bar, knob): (Retained<UIView>, Retained<UIView>) = (part(), part());
        let this = Self::alloc(mtm).set_ivars(Ivars {
            at_start,
            caret: Cell::new(CGRect::ZERO),
            grab: Cell::new(None),
            bar,
            knob,
        });
        // SAFETY: `UIView`'s own initializer.
        let this: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: CGRect::ZERO] };
        let tint = this.tintColor();
        for (part, round) in [(&this.ivars().bar, BAR), (&this.ivars().knob, KNOB)] {
            part.setBackgroundColor(tint.as_deref());
            part.setUserInteractionEnabled(false);
            // SAFETY: a view always has a layer, a `CALayer`, whose
            // `cornerRadius` is a `CGFloat`.
            unsafe {
                let layer: *mut AnyObject = msg_send![&**part, layer];
                let _: () = msg_send![layer, setCornerRadius: round / 2.0];
            }
            this.addSubview(part);
        }
        this
    }

    /// Where the finger is, in the window.
    fn finger(&self, touches: &NSSet<UITouch>) -> Option<CGPoint> {
        Some(touches.anyObject()?.locationInView(None))
    }

    fn let_go(&self) {
        if self.ivars().grab.take().is_some() {
            stop_magnifying();
            ask(Ask::Handle(HandleDrag::Ended));
        }
    }

    fn place(&self, caret: Option<CGRect>, over: &UIWindow) {
        let Some(caret) = caret else {
            // A view that is hidden loses its touch.
            self.setHidden(self.ivars().grab.get().is_none());
            return;
        };
        if self.window().as_deref() != Some(over) {
            over.addSubview(self);
        }
        self.setHidden(false);
        if self.ivars().caret.replace(caret) == caret {
            return;
        }
        let at_start = self.ivars().at_start;
        let (left, above) = if at_start {
            (OUTWARDS, PAST)
        } else {
            (INWARDS, 0.0)
        };
        let rect = |x, y, width, height| CGRect {
            origin: CGPoint::new(x, y),
            size: CGSize::new(width, height),
        };
        let height = caret.size.height;
        self.setFrame(rect(
            caret.origin.x - left,
            caret.origin.y - above,
            OUTWARDS + INWARDS,
            height + PAST,
        ));
        let bar = rect(left - BAR / 2.0, above, BAR, height);
        // Touching the caret, so that the two are one shape.
        let knob = if at_start {
            above - KNOB + 1.0
        } else {
            height - 1.0
        };
        self.ivars().bar.setFrame(bar);
        let knob = rect(left - KNOB / 2.0, knob, KNOB, KNOB);
        self.ivars().knob.setFrame(knob);
    }
}

fn middle(caret: CGRect) -> (f64, f64) {
    (caret.origin.x, caret.origin.y + caret.size.height / 2.0)
}

thread_local! {
    /// The one at the start and the one at the end, made for the first
    /// selection and kept.
    static HANDLES: OnceCell<[Retained<Handle>; 2]> = const { OnceCell::new() };
    static LOUPE: RefCell<Option<Retained<UITextLoupeSession>>> = const { RefCell::new(None) };
}

fn handles() -> Option<[Retained<Handle>; 2]> {
    HANDLES.with(|handles| handles.get().cloned())
}

/// Have the handles at the carets a selection starts and ends with, over
/// `window`; one that is `None` is out of sight.
pub(super) fn place(window: &UIWindow, start: Option<CGRect>, end: Option<CGRect>) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let handles = HANDLES.with(|handles| {
        handles
            .get_or_init(|| [Handle::new(true, mtm), Handle::new(false, mtm)])
            .clone()
    });
    handles[0].place(start, window);
    handles[1].place(end, window);
}

/// No selection: no handles.
pub(super) fn remove() {
    for handle in handles().into_iter().flatten() {
        if handle.superview().is_some() {
            handle.ivars().grab.set(None);
            handle.ivars().caret.set(CGRect::ZERO);
            handle.removeFromSuperview();
            stop_magnifying();
        }
    }
}

/// Whether a finger has one.
pub(crate) fn held() -> bool {
    let handles = handles().into_iter().flatten();
    handles.into_iter().any(|h| h.ivars().grab.get().is_some())
}

/// The system's magnifier (iOS 17) over the end being dragged, `at` the
/// finger's caret.
fn magnify(handle: &Handle, at: (f64, f64)) {
    if AnyClass::get(c"UITextLoupeSession").is_none() {
        return;
    }
    let Some(window) = handle.window() else {
        return;
    };
    let point = CGPoint::new(at.0, at.1);
    // The dragged end may have passed the other, and the two handles changed
    // places.
    let far = |caret: &CGRect| {
        let (x, y) = middle(*caret);
        (x - at.0).powi(2) + (y - at.1).powi(2)
    };
    let carets = handles()
        .into_iter()
        .flatten()
        .map(|h| h.ivars().caret.get());
    let caret = carets.min_by(|a, b| far(a).total_cmp(&far(b)));
    let caret = caret.unwrap_or(handle.ivars().caret.get());
    let loupe = LOUPE.with_borrow(Clone::clone).or_else(|| {
        // winit's view, which is as large as the window. Over the window
        // itself there is no loupe.
        let text = window.rootViewController()?.view()?;
        UITextLoupeSession::beginLoupeSessionAtPoint_fromSelectionWidgetView_inView(
            point, None, &text,
        )
    });
    if let Some(loupe) = &loupe {
        loupe.moveToPoint_withCaretRect_trackingCaret(point, caret, true);
    }
    LOUPE.set(loupe);
}

fn stop_magnifying() {
    if let Some(loupe) = LOUPE.take() {
        loupe.invalidate();
    }
}
