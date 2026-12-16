//! The callback types the event handler registry (`handlers.rs`) stores:
//! click, input, OS file-drop and key callbacks.

use std::path::PathBuf;
use std::rc::Rc;

/// Type alias for event handler callbacks (click events).
/// Uses `Rc` for cloneability, allowing handlers to be extracted from the
/// registry before invocation (prevents RefCell borrow conflicts).
pub type EventCallback = Rc<dyn Fn() + 'static>;

/// Cloneable callback for input events.
///
/// Uses `Rc` for `Clone` support, allowing callbacks to be stored and invoked.
#[derive(Clone)]
pub struct InputCallback(pub Rc<dyn Fn(String)>);

impl InputCallback {
    /// Create a new input callback from a function.
    ///
    /// Bound to the ambient owner, as [`Callback`](crate::element::Callback)
    /// is (issue #3027).
    pub fn new<F: Fn(String) + 'static>(f: F) -> Self {
        let owner = crate::reactive::CreatorOwner::capture();
        Self(Rc::new(move |value| owner.run(|| f(value))))
    }

    /// Invoke the callback with the input value.
    ///
    /// Runs untracked (issue #285): called from inside an effect, the
    /// handler's signal reads do not subscribe that effect.
    pub fn invoke(&self, value: String) {
        crate::reactive::untracked_handler(|| (self.0)(value))
    }
}

impl<F: Fn(String) + 'static> From<F> for InputCallback {
    fn from(f: F) -> Self {
        Self::new(f)
    }
}

impl std::fmt::Debug for InputCallback {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("InputCallback(...)")
    }
}

impl crate::element::IntoEventHandler<InputCallback> for InputCallback {
    fn into_event_handler(self) -> InputCallback {
        self
    }
}

impl<F: Fn(String) + 'static> crate::element::IntoEventHandler<InputCallback> for F {
    fn into_event_handler(self) -> InputCallback {
        InputCallback::from(self)
    }
}

/// Cloneable callback for OS file-drop events.
///
/// Receives the list of file paths dropped onto the element.
#[derive(Clone)]
pub struct FileDropCallback(pub Rc<dyn Fn(Vec<PathBuf>)>);

impl FileDropCallback {
    /// Create a new file-drop callback from a function.
    ///
    /// Bound to the ambient owner, as [`Callback`](crate::element::Callback)
    /// is (issue #3027).
    pub fn new<F: Fn(Vec<PathBuf>) + 'static>(f: F) -> Self {
        let owner = crate::reactive::CreatorOwner::capture();
        Self(Rc::new(move |paths| owner.run(|| f(paths))))
    }

    /// Invoke the callback with the dropped file paths.
    ///
    /// Runs untracked (issue #285): called from inside an effect, the
    /// handler's signal reads do not subscribe that effect.
    pub fn invoke(&self, paths: Vec<PathBuf>) {
        crate::reactive::untracked_handler(|| (self.0)(paths))
    }
}

impl<F: Fn(Vec<PathBuf>) + 'static> From<F> for FileDropCallback {
    fn from(f: F) -> Self {
        Self::new(f)
    }
}

impl std::fmt::Debug for FileDropCallback {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("FileDropCallback(...)")
    }
}

impl Default for FileDropCallback {
    fn default() -> Self {
        Self(Rc::new(|_| {}))
    }
}

impl crate::element::IntoEventHandler<FileDropCallback> for FileDropCallback {
    fn into_event_handler(self) -> FileDropCallback {
        self
    }
}

impl<F: Fn(Vec<PathBuf>) + 'static> crate::element::IntoEventHandler<FileDropCallback> for F {
    fn into_event_handler(self) -> FileDropCallback {
        FileDropCallback::from(self)
    }
}

/// Cloneable callback for an element's `onkeydown` / `onkeyup` (issue #1678).
///
/// Receives the key as [`KeyEventData`](super::KeyEventData) and answers
/// whether it **consumed** the key: `true` is the browser's `preventDefault()`
/// plus `stopPropagation()` — the element's own handling of the key (inserting
/// a line break, submitting, moving focus) does not happen, no ancestor's
/// handler is offered it, and neither the document-level keyboard interceptor
/// nor the dismiss stack sees the press. `false` lets the key go on as if the
/// handler were not there.
#[derive(Clone)]
pub struct KeyCallback(pub Rc<dyn Fn(&super::KeyEventData) -> bool>);

impl KeyCallback {
    /// Create a new key callback from a function.
    pub fn new<F: Fn(&super::KeyEventData) -> bool + 'static>(f: F) -> Self {
        Self(Rc::new(f))
    }

    /// Invoke the callback with a key event; answers whether it consumed it.
    ///
    /// Runs untracked (issue #285), like every other app callback.
    pub fn invoke(&self, key: &super::KeyEventData) -> bool {
        crate::reactive::untracked_handler(|| (self.0)(key))
    }
}

impl std::fmt::Debug for KeyCallback {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("KeyCallback(...)")
    }
}
