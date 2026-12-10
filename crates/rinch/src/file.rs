//! Files from the user, on the desktop and the web (issue #1771): a file
//! picker and OS file drops that hand the app `LocalFile`s — a name, a size,
//! the path where there is one, and the bytes on demand.
//!
//! ```ignore
//! use rinch::prelude::*;
//! use rinch::file::FilePicker;
//!
//! // A picker, opened from a click (the web requires a user gesture).
//! button {
//!     onclick: move || {
//!         FilePicker::new()
//!             .add_filter("glTF", &["glb", "gltf"])
//!             .open(move |files| {
//!                 for file in files {
//!                     file.read(move |bytes| { /* … */ });
//!                 }
//!             });
//!     },
//!     "Import…"
//! }
//!
//! // A drop zone: the same `LocalFile`s.
//! div { ondropfiles: move |files: Vec<LocalFile>| { /* … */ }, "Drop a model here" }
//! ```
//!
//! The picker is on the web always and on native builds with the
//! `file-dialogs` feature (it is `rinch::dialogs`' asynchronous `rfd` dialog:
//! modal to its window, with the event loop running while it is up). `ondropfiles` works wherever an OS drop reaches rinch: the desktop
//! window and, on the web, a page under `rinch-web`.

pub use rinch_core::file::{FileSource, LocalFile, ReadFuture};

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub use web::from_web_file;

/// A file picker: one or more files, read on demand.
///
/// Start it from an event handler with [`pick`](Self::pick) (await the files)
/// or [`open`](Self::open) (a callback). Cancelling the picker gives no files.
#[cfg(any(
    all(target_arch = "wasm32", target_os = "unknown"),
    feature = "file-dialogs"
))]
#[derive(Debug, Clone, Default)]
pub struct FilePicker {
    filters: Vec<(String, Vec<String>)>,
    multiple: bool,
    title: Option<String>,
}

/// [`FilePicker::new`].
#[cfg(any(
    all(target_arch = "wasm32", target_os = "unknown"),
    feature = "file-dialogs"
))]
pub fn pick_files() -> FilePicker {
    FilePicker::new()
}

#[cfg(any(
    all(target_arch = "wasm32", target_os = "unknown"),
    feature = "file-dialogs"
))]
impl FilePicker {
    /// A picker for one file of any type.
    pub fn new() -> Self {
        Self::default()
    }

    /// Offer files with these extensions (no dot: `&["glb", "gltf"]`). On the
    /// web every filter's extensions together are the input's `accept`, which
    /// a browser treats as a suggestion; check what you get.
    pub fn add_filter(mut self, name: impl Into<String>, extensions: &[&str]) -> Self {
        self.filters.push((
            name.into(),
            extensions.iter().map(|e| e.to_string()).collect(),
        ));
        self
    }

    /// Let the user pick several files (default: one).
    pub fn multiple(mut self, multiple: bool) -> Self {
        self.multiple = multiple;
        self
    }

    /// The dialog's title, on the desktop. A browser's picker has none.
    pub fn set_title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Open the picker **now** and resolve to the files picked, empty when it
    /// was cancelled.
    ///
    /// The picker opens when `pick` is called, not when the future is first
    /// polled, so call it in the event handler (a browser opens a picker only
    /// during a user gesture, and ignores the request otherwise — rinch then
    /// logs a warning and resolves to no files). Await it inside
    /// [`spawn_local`](crate::task::spawn_local):
    ///
    /// ```ignore
    /// onclick: move || {
    ///     let picked = FilePicker::new().pick();
    ///     spawn_local(async move {
    ///         for file in picked.await {
    ///             let bytes = file.bytes().await;
    ///             // …
    ///         }
    ///     });
    /// }
    /// ```
    ///
    /// On the desktop `pick` returns at once too, and the event loop keeps
    /// running while the dialog is up (#3146): the app paints, animates and
    /// runs its timers, and the window it was opened from ignores input until
    /// the dialog closes (on macOS it is a sheet on that window). Dropping the
    /// future drops the answer; the dialog stays up until the user closes it
    /// (see [`rinch::dialogs`](crate::dialogs#asynchronous-dialogs)).
    pub fn pick(self) -> impl std::future::Future<Output = Vec<LocalFile>> + 'static {
        self.start()
    }

    /// Open the picker now and call `on_picked` with the files picked (none
    /// when it was cancelled), later, on the UI thread, in one batch. Called
    /// during a render, `on_picked` is dropped unrun if that component
    /// unmounts first (it is [`pick`](Self::pick) in a
    /// [`spawn_local`](crate::task::spawn_local)).
    pub fn open(self, on_picked: impl FnOnce(Vec<LocalFile>) + 'static) {
        let picked = self.pick();
        rinch_core::task::spawn_local(async move { on_picked(picked.await) });
    }

    #[cfg(all(
        not(all(target_arch = "wasm32", target_os = "unknown")),
        feature = "file-dialogs"
    ))]
    fn start(self) -> impl std::future::Future<Output = Vec<LocalFile>> + 'static {
        use crate::dialogs::request::{FileDialogKind, Request};
        let mut request = Request::new(if self.multiple {
            FileDialogKind::PickFiles
        } else {
            FileDialogKind::PickFile
        });
        request.title = self.title;
        request.filters = self.filters;
        // Shown beside the event loop, not inside this call (#3146).
        let picked = crate::dialogs::pending::start(request);
        async move {
            picked
                .await
                .unwrap_or_default()
                .into_iter()
                .filter_map(|p| LocalFile::from_path(p).ok())
                .collect()
        }
    }

    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    fn start(self) -> impl std::future::Future<Output = Vec<LocalFile>> + 'static {
        let accept = self
            .filters
            .iter()
            .flat_map(|(_, exts)| exts.iter())
            .map(|e| format!(".{}", e.trim_start_matches('.')))
            .collect::<Vec<_>>()
            .join(",");
        web::pick(accept, self.multiple)
    }
}

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
mod web {
    //! The browser half: a hidden `<input type=file>` for the picker, a
    //! `FileReader` for a read.

    use super::LocalFile;
    use rinch_core::file::{FileSource, ReadFuture};
    use std::cell::{Cell, RefCell};
    use std::io;
    use std::rc::Rc;
    use std::task::{Poll, Waker};
    use wasm_bindgen::JsCast;
    use wasm_bindgen::prelude::*;

    /// A browser `File` as a [`LocalFile`]: its name and size, no path, read
    /// with a `FileReader` when asked. `rinch-web` makes the files of a drop
    /// with it; an app holding a `File` of its own can too.
    pub fn from_web_file(file: web_sys::File) -> LocalFile {
        let name = file.name();
        let size = file.size().max(0.0) as u64;
        LocalFile::from_source(name, size, None, Rc::new(WebFile(file)))
    }

    struct WebFile(web_sys::File);

    type Slot<T> = Rc<RefCell<(Option<T>, Option<Waker>)>>;

    fn fill<T>(slot: &Slot<T>, value: T) {
        let waker = {
            let mut s = slot.borrow_mut();
            s.0 = Some(value);
            s.1.take()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }

    fn wait<T: 'static>(slot: Slot<T>) -> impl std::future::Future<Output = T> + 'static {
        std::future::poll_fn(move |cx| {
            let mut s = slot.borrow_mut();
            match s.0.take() {
                Some(value) => Poll::Ready(value),
                None => {
                    s.1 = Some(cx.waker().clone());
                    Poll::Pending
                }
            }
        })
    }

    impl FileSource for WebFile {
        fn read(&self) -> ReadFuture {
            let file = self.0.clone();
            Box::pin(async move {
                let reader =
                    web_sys::FileReader::new().map_err(|e| io::Error::other(format!("{e:?}")))?;
                let slot: Slot<io::Result<Vec<u8>>> = Rc::default();
                let filled = slot.clone();
                // `loadend` fires once, after a success or a failure; the
                // closure frees itself when it has run.
                let loaded = {
                    let reader = reader.clone();
                    Closure::once_into_js(move || {
                        let result = match reader.result() {
                            Ok(result) => match result.dyn_into::<js_sys::ArrayBuffer>() {
                                Ok(buffer) => Ok(js_sys::Uint8Array::new(&buffer).to_vec()),
                                Err(_) => Err(read_error(&reader)),
                            },
                            Err(_) => Err(read_error(&reader)),
                        };
                        fill(&filled, result);
                    })
                };
                reader.set_onloadend(Some(loaded.unchecked_ref()));
                reader
                    .read_as_array_buffer(&file)
                    .map_err(|e| io::Error::other(format!("{e:?}")))?;
                wait(slot).await
            })
        }
    }

    fn read_error(reader: &web_sys::FileReader) -> io::Error {
        match reader.error() {
            Some(e) => io::Error::other(format!("{}: {}", e.name(), e.message())),
            None => io::Error::other("the file could not be read"),
        }
    }

    thread_local! {
        static REQUIRE_ACTIVATION: Cell<bool> = const { Cell::new(true) };
        static FORCE_FOCUS_RETURN: Cell<bool> = const { Cell::new(false) };
        static WARNED: Cell<bool> = const { Cell::new(false) };
        static LAST_OUTCOME: Cell<&'static str> = const { Cell::new("") };
    }

    /// Tests only: open the picker input with `click()`, which needs no user
    /// gesture to put the input in the page (a test has none), so a test can
    /// answer it itself.
    #[doc(hidden)]
    pub fn __set_require_user_activation(require: bool) {
        REQUIRE_ACTIVATION.with(|r| r.set(require));
    }

    /// Tests only: watch for the window's focus coming back even where the
    /// browser fires `cancel` (see [`Session::watch_focus_return`]).
    #[doc(hidden)]
    pub fn __force_focus_return_watch(on: bool) {
        FORCE_FOCUS_RETURN.with(|r| r.set(on));
    }

    /// Tests only: how the last picker was opened — `"shown"` (the browser
    /// took `showPicker()`), `"clicked"`, `"deferred"` (waiting for a touch
    /// release), `"refused"` (no gesture: resolved empty).
    #[doc(hidden)]
    pub fn __last_picker_outcome() -> &'static str {
        LAST_OUTCOME.with(Cell::get)
    }

    fn outcome(o: &'static str) {
        LAST_OUTCOME.with(|c| c.set(o));
    }

    /// The attribute the picker's hidden input carries.
    pub const PICKER_ATTR: &str = "data-rinch-file-picker";

    /// How long after the window's focus comes back, with no `change`, a
    /// picker is taken as cancelled where the browser has no `cancel` event.
    const FOCUS_RETURN_MS: i32 = 1000;

    type EventClosure = Closure<dyn FnMut(web_sys::Event)>;

    /// One open picker: its input, where its answer goes, and the listeners
    /// that end it. [`finish`](Self::finish) runs once.
    struct Session {
        input: web_sys::HtmlInputElement,
        slot: Slot<Vec<LocalFile>>,
        done: Cell<bool>,
        /// `change` / `cancel` on the input.
        input_listener: RefCell<Option<EventClosure>>,
        /// `pointerup` / `pointercancel` on the document, while a touch press
        /// waits for its release.
        release_listener: RefCell<Option<EventClosure>>,
        /// `focus` on the window, where the browser has no `cancel`.
        focus_listener: RefCell<Option<EventClosure>>,
    }

    impl Session {
        fn finish(&self, files: Vec<LocalFile>) {
            if self.done.replace(true) {
                return;
            }
            self.detach();
            fill(&self.slot, files);
            // The closures may be the ones running: wasm-bindgen frees a
            // closure dropped during its own call when that call returns. Each
            // is off its target already (`detach`), so nothing calls it after.
            self.input_listener.borrow_mut().take();
            self.release_listener.borrow_mut().take();
            self.focus_listener.borrow_mut().take();
        }

        /// Take the input out of the page and every listener off its target.
        ///
        /// The input's own listener comes off too (#1855): the input outlives
        /// the session (the browser still holds it for its picker, a caller
        /// may hold it), and an event fired at it later — a `cancel` after the
        /// `change`, the answer to a picker whose future was dropped — would
        /// call a closure already freed, which throws "closure invoked
        /// recursively or after being dropped".
        fn detach(&self) {
            if let Some(l) = self.input_listener.borrow().as_ref() {
                for name in ["change", "cancel"] {
                    let _ = self
                        .input
                        .remove_event_listener_with_callback(name, l.as_ref().unchecked_ref());
                }
            }
            self.input.remove();
            if let Some(doc) = web_sys::window().and_then(|w| w.document())
                && let Some(l) = self.release_listener.borrow().as_ref()
            {
                for name in ["pointerup", "pointercancel"] {
                    let _ = doc.remove_event_listener_with_callback_and_bool(
                        name,
                        l.as_ref().unchecked_ref(),
                        true,
                    );
                }
            }
            if let (Some(w), Some(l)) = (web_sys::window(), self.focus_listener.borrow().as_ref()) {
                let _ = w.remove_event_listener_with_callback("focus", l.as_ref().unchecked_ref());
            }
        }

        fn refuse(&self) {
            outcome("refused");
            if !WARNED.with(|w| w.replace(true)) {
                tracing::warn!(
                    "FilePicker opened outside a user gesture; the browser shows no picker. \
                     Call pick()/open() from an event handler."
                );
            }
            self.finish(Vec::new());
        }

        /// Show the picker. `showPicker()` where the browser has it: it
        /// refuses outright (`NotAllowedError`) without user activation,
        /// where `click()` is ignored silently and no `change` or `cancel`
        /// would ever come.
        fn show(self: &Rc<Self>) {
            if !REQUIRE_ACTIVATION.with(Cell::get) {
                self.click();
                return;
            }
            let show_picker = js_sys::Reflect::get(&self.input, &JsValue::from_str("showPicker"))
                .ok()
                .and_then(|f| f.dyn_into::<js_sys::Function>().ok());
            let Some(show_picker) = show_picker else {
                self.click();
                return;
            };
            match show_picker.call0(&self.input) {
                Ok(_) => {
                    outcome("shown");
                    self.watch_focus_return();
                }
                Err(e) => {
                    let name = js_sys::Reflect::get(&e, &JsValue::from_str("name"))
                        .ok()
                        .and_then(|n| n.as_string())
                        .unwrap_or_default();
                    if name != "NotAllowedError" {
                        // Any other refusal: the old way may still work.
                        self.click();
                    } else if let Some(pointer) = rinch_core::events::press_without_activation() {
                        // A touch or pen press runs its click on contact,
                        // which grants no activation; its release does.
                        self.show_on_release(pointer);
                    } else {
                        self.refuse();
                    }
                }
            }
        }

        /// `click()`, unless the browser says the page has no user
        /// activation, in which case it would be ignored with no event.
        fn click(self: &Rc<Self>) {
            if REQUIRE_ACTIVATION.with(Cell::get) && !has_user_activation() {
                self.refuse();
                return;
            }
            outcome("clicked");
            self.input.click();
            self.watch_focus_return();
        }

        /// Open the picker at `pointer`'s `pointerup` (a release grants
        /// activation for touch and pen); a `pointercancel` (the press became
        /// a pan) gives no files.
        fn show_on_release(self: &Rc<Self>, pointer: i32) {
            let Some(doc) = web_sys::window().and_then(|w| w.document()) else {
                self.finish(Vec::new());
                return;
            };
            outcome("deferred");
            let session = Rc::downgrade(self);
            let listener: EventClosure = Closure::wrap(Box::new(move |event: web_sys::Event| {
                let Some(session) = session.upgrade() else {
                    return;
                };
                let Some(event) = event.dyn_ref::<web_sys::PointerEvent>() else {
                    return;
                };
                if event.pointer_id() != pointer || session.done.get() {
                    return;
                }
                if let Some(doc) = web_sys::window().and_then(|w| w.document())
                    && let Some(l) = session.release_listener.borrow().as_ref()
                {
                    for name in ["pointerup", "pointercancel"] {
                        let _ = doc.remove_event_listener_with_callback_and_bool(
                            name,
                            l.as_ref().unchecked_ref(),
                            true,
                        );
                    }
                }
                if event.type_() == "pointerup" {
                    // No pointer to wait for any more: a second refusal ends it.
                    session.show();
                } else {
                    session.finish(Vec::new());
                }
            })
                as Box<dyn FnMut(web_sys::Event)>);
            for name in ["pointerup", "pointercancel"] {
                let _ = doc.add_event_listener_with_callback_and_bool(
                    name,
                    listener.as_ref().unchecked_ref(),
                    true,
                );
            }
            *self.release_listener.borrow_mut() = Some(listener);
        }

        /// Where the browser has no `cancel` event for a file input (or a
        /// test forces it): once the window's focus comes back from the
        /// picker, a picker with no `change` [`FOCUS_RETURN_MS`] later was
        /// cancelled. Without it a dismissed picker's future would never
        /// resolve and its input would stay in `<body>`.
        fn watch_focus_return(self: &Rc<Self>) {
            let has_cancel =
                js_sys::Reflect::has(&self.input, &JsValue::from_str("oncancel")).unwrap_or(false);
            if has_cancel && !FORCE_FOCUS_RETURN.with(Cell::get) {
                return;
            }
            let Some(window) = web_sys::window() else {
                return;
            };
            let session = Rc::downgrade(self);
            let listener: EventClosure = Closure::wrap(Box::new(move |_: web_sys::Event| {
                let session = session.clone();
                let later = Closure::once_into_js(move || {
                    if let Some(session) = session.upgrade() {
                        session.finish(Vec::new());
                    }
                });
                if let Some(w) = web_sys::window() {
                    let _ = w.set_timeout_with_callback_and_timeout_and_arguments_0(
                        later.unchecked_ref(),
                        FOCUS_RETURN_MS,
                    );
                }
            })
                as Box<dyn FnMut(web_sys::Event)>);
            let _ =
                window.add_event_listener_with_callback("focus", listener.as_ref().unchecked_ref());
            *self.focus_listener.borrow_mut() = Some(listener);
        }
    }

    impl Drop for Session {
        fn drop(&mut self) {
            if !self.done.get() {
                self.detach();
            }
        }
    }

    /// `navigator.userActivation.isActive`, or `true` where a browser does not
    /// say.
    fn has_user_activation() -> bool {
        let get = |o: &JsValue, k: &str| js_sys::Reflect::get(o, &JsValue::from_str(k)).ok();
        web_sys::window()
            .and_then(|w| get(&w, "navigator"))
            .and_then(|n| get(&n, "userActivation"))
            .filter(|a| a.is_object())
            .and_then(|a| get(&a, "isActive"))
            .and_then(|v| v.as_bool())
            .unwrap_or(true)
    }

    pub(super) fn pick(
        accept: String,
        multiple: bool,
    ) -> impl std::future::Future<Output = Vec<LocalFile>> + 'static {
        let slot: Slot<Vec<LocalFile>> = Rc::default();
        // The future holds the session; its listeners hold it weakly, so a
        // future dropped while the picker is up takes the input and the
        // listeners with it (`Drop for Session`).
        let session = open_input(&accept, multiple, &slot);
        if session.is_none() {
            fill(&slot, Vec::new());
        }
        let wait = wait(slot);
        async move {
            let files = wait.await;
            drop(session);
            files
        }
    }

    /// Put a hidden `<input type=file>` in the page and show its picker.
    /// `None` when there is no page to put it in.
    fn open_input(
        accept: &str,
        multiple: bool,
        slot: &Slot<Vec<LocalFile>>,
    ) -> Option<Rc<Session>> {
        let document = web_sys::window()?.document()?;
        let body = document.body()?;
        let input = document
            .create_element("input")
            .ok()?
            .unchecked_into::<web_sys::HtmlInputElement>();
        input.set_type("file");
        input.set_multiple(multiple);
        if !accept.is_empty() {
            input.set_accept(accept);
        }
        let _ = input.set_attribute(PICKER_ATTR, "");
        // Rendered but out of sight: `showPicker()` refuses an input that is
        // not being rendered (`display: none`).
        let _ = input.set_attribute(
            "style",
            "position: fixed; left: -10000px; top: 0; width: 1px; height: 1px; opacity: 0",
        );
        let session = Rc::new(Session {
            input: input.clone(),
            slot: slot.clone(),
            done: Cell::new(false),
            input_listener: RefCell::new(None),
            release_listener: RefCell::new(None),
            focus_listener: RefCell::new(None),
        });
        // One closure for `change` (files picked) and `cancel` (none).
        let weak = Rc::downgrade(&session);
        let listener: EventClosure = Closure::wrap(Box::new(move |event: web_sys::Event| {
            let Some(session) = weak.upgrade() else {
                return;
            };
            let files = if event.type_() == "change" {
                session
                    .input
                    .files()
                    .map(|list| {
                        (0..list.length())
                            .filter_map(|i| list.get(i))
                            .map(from_web_file)
                            .collect()
                    })
                    .unwrap_or_default()
            } else {
                Vec::new()
            };
            session.finish(files);
        }) as Box<dyn FnMut(web_sys::Event)>);
        for name in ["change", "cancel"] {
            let _ = input.add_event_listener_with_callback(name, listener.as_ref().unchecked_ref());
        }
        *session.input_listener.borrow_mut() = Some(listener);
        if body.append_child(&input).is_err() {
            session.finish(Vec::new());
            return Some(session);
        }
        session.show();
        Some(session)
    }
}

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
#[doc(hidden)]
pub use web::{
    __force_focus_return_watch, __last_picker_outcome, __set_require_user_activation,
    PICKER_ATTR as __PICKER_ATTR,
};
