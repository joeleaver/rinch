//! Cross-platform, callback-based WebSocket client for rinch.
//!
//! One [`connect`] function works on both targets and returns a [`WsHandle`] on
//! which the consumer registers callbacks and issues sends:
//!
//! - **Native** (`cfg(not(target_arch = "wasm32"))`): a synchronous
//!   [`tungstenite`] client runs its read/write loop on a spawned `std::thread`.
//! - **Web** (`cfg(target_arch = "wasm32")`): a browser `web_sys::WebSocket`
//!   runs on the single web thread.
//!
//! On **both** platforms every callback (`on_open`, `on_message`, `on_close`,
//! `on_error`) is invoked on the interface (UI) thread
//! that opened the connection, so consumers can update rinch
//! [`Signal`](rinch_core::Signal)s directly with `.set()` from inside them. On
//! native this is arranged by hopping each event back to that thread via
//! [`rinch_core::HostThread::run`] — the same transport `rinch-http` uses for
//! its `fetch` result — where it is dispatched into a thread-local registry
//! of the (`!Send`) callbacks. Only the connection id and the `Send` event
//! payload cross the thread boundary; the callbacks never leave their thread,
//! so they need not be `Send` and may capture `!Send` UI state (`Rc`, `Signal`,
//! an editor handle). On web the callbacks already run on the UI thread.
//!
//! Unlike `rinch-http`'s one-shot `fetch` (a `FnOnce` parked with
//! [`park_main_callback`](rinch_core::park_main_callback)), a WebSocket is a
//! long-lived connection that fires its callbacks repeatedly, so `rinch-ws` keeps
//! its own persistent registry of `FnMut` callbacks keyed by connection id rather
//! than parking a single continuation.
//!
//! # Threading
//!
//! [`connect`] must be called on the main (UI) thread — that is where the
//! callback registry lives and where events are delivered. On native, delivery
//! relies on the rinch runtime's cross-thread dispatcher (installed at startup);
//! outside a running rinch app you must register one yourself (see the crate's
//! integration test).
//!
//! # Lifetime
//!
//! Callbacks registered from inside a render belong to the component that
//! registered them. A [`WsHandle`] kept past its component — parked in a store,
//! a global, or simply leaked — would otherwise keep firing callbacks that hold
//! that component's freed `Signal`s, and reading a freed signal panics (issue
//! #183). So the ambient owner is recorded at registration and checked at
//! dispatch: once it is gone the callback is dropped instead of called, and it
//! is not put back.
//!
//! The owner is recorded per **callback**, not per connection, so one handle may
//! be shared by more than one component — a message list registering
//! `on_message`, a connection-status badge registering `on_close` — and each
//! callback stops firing on its own component's unmount. A per-connection owner
//! would let the badge's live registration keep the unmounted list's
//! `on_message` armed, which is the very panic this guards against.
//!
//! The check happens at dispatch rather than through a cleanup registered on the
//! scope, because registration here is per-`on_message` call and a component may
//! re-register freely — one cleanup per call would grow without bound. This is
//! the same trade-off
//! [`park_main_callback`](rinch_core::park_main_callback) makes, and the
//! opposite of the one
//! [`install_scoped_slot`](rinch_core::reactive::install_scoped_slot) makes for
//! write-once interceptor slots.
//!
//! Registering with **no ambient owner** — from `main`, from startup code, from
//! a detached callback — records no owner and keeps app lifetime, unchanged.
//! Dropping the handle still deregisters everything, and remains the ordinary
//! way a connection ends.
//!
//! # URLs
//!
//! The URL must be absolute and use the `ws://` or `wss://` scheme. There is no
//! `base_url` notion (unlike relative HTTP fetches on web): a browser
//! `WebSocket` already requires an absolute URL, and the native client has no
//! page origin to resolve against.
//!
//! # Example
//!
//! ```ignore
//! use rinch_ws::{connect, WsMessage};
//!
//! let ws = connect("ws://127.0.0.1:3000/feed")?;
//! ws.on_open(|| { /* connection is up */ })
//!   .on_message(|msg| match msg {
//!       WsMessage::Text(t) => { /* handle t */ }
//!       WsMessage::Binary(b) => { /* handle b */ }
//!   })
//!   .on_close(|c| { /* c.code, c.reason */ })
//!   .on_error(|e| { /* e: WsError */ });
//!
//! ws.send_text("hello");
//! // Dropping `ws` closes the connection.
//! ```

mod callbacks;
mod error;

pub use error::WsError;

#[cfg(not(target_arch = "wasm32"))]
mod native;
#[cfg(not(target_arch = "wasm32"))]
use native as backend;

#[cfg(target_arch = "wasm32")]
mod wasm;
#[cfg(target_arch = "wasm32")]
use wasm as backend;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::Ordering;

pub(crate) use callbacks::dispatch;
use callbacks::{HANDLERS, Handlers, NEXT_ID, install};
use rinch_core::reactive::unowned;

/// A message received over a WebSocket, or ready to be sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WsMessage {
    /// A UTF-8 text frame.
    Text(String),
    /// A binary frame.
    Binary(Vec<u8>),
}

impl WsMessage {
    /// The text of a [`WsMessage::Text`], or `None` for a binary frame.
    pub fn as_text(&self) -> Option<&str> {
        match self {
            WsMessage::Text(t) => Some(t),
            WsMessage::Binary(_) => None,
        }
    }

    /// The bytes of a [`WsMessage::Binary`], or `None` for a text frame.
    pub fn as_bytes(&self) -> Option<&[u8]> {
        match self {
            WsMessage::Binary(b) => Some(b),
            WsMessage::Text(_) => None,
        }
    }
}

/// Details of a WebSocket close, delivered to [`WsHandle::on_close`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WsClose {
    /// The WebSocket close code (RFC 6455). `1006` denotes an abnormal closure
    /// where no close frame was received.
    pub code: u16,
    /// The close reason, if the peer supplied one (often empty).
    pub reason: String,
}

/// Something that happened on a connection: what the four callbacks are told,
/// as one value. A [`WsStream`] yields these (issue #1767).
///
/// Plain data and `Send`; the backend also uses it to carry an event from the
/// native worker thread to the thread that opened the connection.
#[derive(Debug, Clone)]
pub enum WsEvent {
    /// The connection is open (`on_open`).
    Open,
    /// A frame arrived (`on_message`).
    Message(WsMessage),
    /// The connection closed (`on_close`).
    Close(WsClose),
    /// Something failed (`on_error`).
    Error(WsError),
}

/// Open a WebSocket connection to `url` (an absolute `ws://` or `wss://` URL).
///
/// Returns a [`WsHandle`] immediately; the connection is established
/// asynchronously and its outcome is reported through the callbacks (`on_open`
/// on success, `on_error` on failure). Register callbacks on the returned handle
/// right away — events are only delivered once control returns to the event loop,
/// so no event can be missed between `connect` and callback registration.
///
/// A synchronous `Err` is returned only when the request is rejected outright
/// (a non-`ws`/`wss` URL, or one the platform cannot parse: the browser's
/// constructor, or on native the `http` crate — `ws://` with no host).
///
/// To offer subprotocols (or, on native, send headers) build a [`WsRequest`]
/// instead; `connect(url)` is `WsRequest::new(url).connect()`.
///
/// Must be called on the main (UI) thread; see the [module docs](crate).
pub fn connect(url: impl Into<String>) -> Result<WsHandle, WsError> {
    WsRequest::new(url).connect()
}

/// A WebSocket connection request: the URL, the subprotocols to offer and, on
/// native, extra handshake headers (issue #1773).
///
/// ```ignore
/// let mut feed = rinch_ws::WsRequest::new("wss://example.com/feed")
///     .protocol("feed.v2")
///     .protocol(format!("token.{token}"))
///     .connect()?
///     .into_stream();
/// if let Some(WsEvent::Open) = feed.next().await {
///     assert_eq!(feed.protocol(), "feed.v2");
/// }
/// ```
///
/// With callbacks, `on_open` reads it through the handle, held weakly so the
/// callback does not keep the connection alive:
///
/// ```ignore
/// let ws = Rc::new(WsRequest::new(url).protocol("feed.v2").connect()?);
/// let weak = Rc::downgrade(&ws);
/// ws.on_open(move || if let Some(ws) = weak.upgrade() { chosen.set(ws.protocol()) });
/// ```
///
/// The subprotocols are sent in the `Sec-WebSocket-Protocol` header in the order
/// given; the server picks at most one, which [`WsHandle::protocol`] reports
/// once the connection is open.
#[derive(Debug, Clone)]
pub struct WsRequest {
    url: String,
    protocols: Vec<String>,
    #[cfg(not(target_arch = "wasm32"))]
    headers: Vec<(String, String)>,
}

impl WsRequest {
    /// A request for `url` (an absolute `ws://` or `wss://` URL), offering no
    /// subprotocol.
    pub fn new(url: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            protocols: Vec::new(),
            #[cfg(not(target_arch = "wasm32"))]
            headers: Vec::new(),
        }
    }

    /// Offer one more subprotocol, after those already offered (the order is
    /// the order of preference the server sees).
    ///
    /// Each must be a non-empty HTTP token (no spaces, commas or other
    /// separators) and appear once; otherwise [`connect`](Self::connect) fails
    /// with [`WsError::InvalidUrl`], on both targets, as a browser's `WebSocket`
    /// constructor does.
    pub fn protocol(mut self, protocol: impl Into<String>) -> Self {
        self.protocols.push(protocol.into());
        self
    }

    /// Offer several subprotocols, after those already offered.
    pub fn protocols<I, S>(mut self, protocols: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.protocols.extend(protocols.into_iter().map(Into::into));
        self
    }

    /// Add a header to the opening handshake. **Native only**: a browser's
    /// `WebSocket` cannot send headers, so this method does not exist on
    /// `wasm32` (authenticate with a subprotocol, a cookie or the URL there).
    ///
    /// A name given twice is sent twice, in order. An invalid header name or
    /// value makes [`connect`](Self::connect) fail with
    /// [`WsError::InvalidUrl`], and so does a header the handshake writes
    /// itself (`Host`, `Upgrade`, `Connection`, `Sec-WebSocket-Key`,
    /// `Sec-WebSocket-Version`, `Sec-WebSocket-Protocol`, in any case): offer
    /// subprotocols with [`protocol`](Self::protocol).
    ///
    /// Headers go to the URL's host only: a redirect answer is not followed (a
    /// browser does not follow one for a WebSocket either); it fails the
    /// connect.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn header(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.headers.push((name.into(), value.into()));
        self
    }

    /// Open the connection; see [`connect`] for how it is
    /// reported. Fails synchronously for a URL that is not `ws://`/`wss://`, an
    /// invalid or repeated subprotocol, an invalid or reserved header, or a URL
    /// the platform cannot parse — the browser's `WebSocket` constructor, or on
    /// native the `http` crate's URI parser (`ws://` with no host, say), which
    /// before #1773 was reported later through `on_error`.
    ///
    /// Must be called on the main (UI) thread; see the [module docs](crate).
    pub fn connect(self) -> Result<WsHandle, WsError> {
        if !(self.url.starts_with("ws://") || self.url.starts_with("wss://")) {
            return Err(WsError::InvalidUrl(format!(
                "URL must be absolute and start with ws:// or wss:// (got {:?})",
                self.url
            )));
        }
        validate_protocols(&self.protocols)?;

        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        HANDLERS.with(|h| h.borrow_mut().insert(id, Handlers::default()));

        match backend::connect(&self, id) {
            Ok(backend) => Ok(WsHandle { id, backend }),
            Err(e) => {
                HANDLERS.with(|h| {
                    h.borrow_mut().remove(&id);
                });
                Err(e)
            }
        }
    }
}

/// The browser's rule for the subprotocol list (the WHATWG `WebSocket`
/// constructor's `SyntaxError`), applied on both targets so a request is
/// refused the same way everywhere: each a non-empty RFC 7230 token, none
/// repeated (compared exactly).
fn validate_protocols(protocols: &[String]) -> Result<(), WsError> {
    for (i, p) in protocols.iter().enumerate() {
        if p.is_empty() || !p.bytes().all(is_tchar) {
            return Err(WsError::InvalidUrl(format!(
                "subprotocol {p:?} is not an HTTP token"
            )));
        }
        if protocols[..i].contains(p) {
            return Err(WsError::InvalidUrl(format!(
                "subprotocol {p:?} is offered twice"
            )));
        }
    }
    Ok(())
}

/// An RFC 7230 `tchar`.
fn is_tchar(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b)
}

/// A handle to an open (or opening) WebSocket connection.
///
/// Register callbacks with [`on_open`](Self::on_open) /
/// [`on_message`](Self::on_message) / [`on_close`](Self::on_close) /
/// [`on_error`](Self::on_error) (chainable), send frames with
/// [`send_text`](Self::send_text) / [`send_bytes`](Self::send_bytes), and end the
/// connection with [`close`](Self::close). Dropping the handle closes the
/// connection and deregisters its callbacks.
///
/// A callback registered from inside a render also stops firing when that
/// component unmounts, even if the handle itself lives on — see the [module
/// docs](crate#lifetime).
///
/// Not `Send`: it lives on the main (UI) thread alongside its callbacks.
pub struct WsHandle {
    id: u64,
    backend: backend::Backend,
}

impl WsHandle {
    /// Register the connection-opened callback (replaces any previous one).
    pub fn on_open(&self, mut cb: impl FnMut() + 'static) -> &Self {
        install(self.id, |h| &mut h.on_open, Box::new(move |()| cb()));
        self
    }

    /// Register the message-received callback (replaces any previous one).
    pub fn on_message(&self, cb: impl FnMut(WsMessage) + 'static) -> &Self {
        install(self.id, |h| &mut h.on_message, Box::new(cb));
        self
    }

    /// Register the connection-closed callback (replaces any previous one).
    ///
    /// Fires once, whether the close was initiated locally, by the peer, or by an
    /// abnormal drop (reported with code `1006`). A connect that fails (nothing
    /// listening, a refused handshake) fires `on_error` and then `on_close` with
    /// `1006`, on both targets, as a browser does.
    pub fn on_close(&self, cb: impl FnMut(WsClose) + 'static) -> &Self {
        install(self.id, |h| &mut h.on_close, Box::new(cb));
        self
    }

    /// Register the error callback (replaces any previous one).
    pub fn on_error(&self, cb: impl FnMut(WsError) + 'static) -> &Self {
        install(self.id, |h| &mut h.on_error, Box::new(cb));
        self
    }

    /// Queue a text frame to be sent. A no-op if the connection is already gone.
    pub fn send_text(&self, text: impl Into<String>) {
        self.backend.send_text(text.into());
    }

    /// Queue a binary frame to be sent. A no-op if the connection is already gone.
    pub fn send_bytes(&self, bytes: Vec<u8>) {
        self.backend.send_bytes(bytes);
    }

    /// Begin a graceful close. The [`on_close`](Self::on_close) callback fires
    /// once the close completes. Dropping the handle does the same.
    pub fn close(&self) {
        self.backend.close();
    }

    /// The subprotocol the server chose from those the [`WsRequest`] offered,
    /// or `""` when none was offered or chosen, or before the connection is
    /// open — what a browser's `WebSocket.protocol` says. It is set before the
    /// open is delivered, so `on_open` (and a stream's [`WsEvent::Open`]) can
    /// read it.
    pub fn protocol(&self) -> String {
        self.backend.protocol()
    }
}

impl WsHandle {
    /// Read this connection's events by awaiting them instead of through
    /// callbacks (issue #1767).
    ///
    /// ```ignore
    /// let mut feed = rinch_ws::connect(url)?.into_stream();
    /// feed.send_text("subscribe");
    /// while let Some(event) = feed.next().await {
    ///     if let WsEvent::Message(msg) = event { log.update(|l| l.push(msg)) }
    /// }
    /// ```
    ///
    /// The stream takes the connection's four callback slots (whatever was
    /// registered on them is replaced) and owns the handle, so dropping the
    /// stream — or the task awaiting it, which is what a component's unmount
    /// does to a task it spawned — closes the connection.
    pub fn into_stream(self) -> WsStream {
        let queue: Rc<RefCell<StreamQueue>> = Rc::default();
        // Unowned: these only fill the queue; the stream's holder decides how
        // long the connection lives, and dropping the stream removes them.
        unowned(|| {
            let q = queue.clone();
            self.on_open(move || q.borrow_mut().push(WsEvent::Open));
            let q = queue.clone();
            self.on_message(move |m| q.borrow_mut().push(WsEvent::Message(m)));
            let q = queue.clone();
            self.on_close(move |c| q.borrow_mut().push(WsEvent::Close(c)));
            let q = queue.clone();
            self.on_error(move |e| q.borrow_mut().push(WsEvent::Error(e)));
        });
        WsStream {
            handle: self,
            queue,
        }
    }
}

/// What a [`WsStream`] has received and not yet yielded.
#[derive(Default)]
struct StreamQueue {
    events: std::collections::VecDeque<WsEvent>,
    opened: bool,
    /// No event after this is yielded: a close arrived, or an error before the
    /// connection opened.
    ended: bool,
    waker: Option<std::task::Waker>,
}

impl StreamQueue {
    fn push(&mut self, event: WsEvent) {
        if self.ended {
            return;
        }
        match &event {
            WsEvent::Open => self.opened = true,
            WsEvent::Close(_) => self.ended = true,
            // A failed connect: the native backend reports only the error, the
            // browser an error and then a close. Ending at the error makes the
            // two the same stream.
            WsEvent::Error(_) if !self.opened => self.ended = true,
            _ => {}
        }
        self.events.push_back(event);
        if let Some(waker) = self.waker.take() {
            waker.wake();
        }
    }
}

/// A connection read by awaiting its events — made with
/// [`WsHandle::into_stream`].
///
/// Not `Send`: poll it on the main (UI) thread, inside
/// [`spawn_local`](rinch_core::spawn_local) say. Dropping it closes the
/// connection.
pub struct WsStream {
    handle: WsHandle,
    queue: Rc<RefCell<StreamQueue>>,
}

impl WsStream {
    /// The next event, in the order the callbacks would have seen them.
    ///
    /// `None` once the stream has ended: after the [`WsEvent::Close`], or after
    /// a [`WsEvent::Error`] that came before the connection opened (a failed
    /// connect; on the web the close that follows it is not yielded).
    pub async fn next(&mut self) -> Option<WsEvent> {
        std::future::poll_fn(|cx| {
            let mut queue = self.queue.borrow_mut();
            match queue.events.pop_front() {
                Some(event) => std::task::Poll::Ready(Some(event)),
                None if queue.ended => std::task::Poll::Ready(None),
                None => {
                    queue.waker = Some(cx.waker().clone());
                    std::task::Poll::Pending
                }
            }
        })
        .await
    }

    /// Queue a text frame; see [`WsHandle::send_text`].
    pub fn send_text(&self, text: impl Into<String>) {
        self.handle.send_text(text);
    }

    /// Queue a binary frame; see [`WsHandle::send_bytes`].
    pub fn send_bytes(&self, bytes: Vec<u8>) {
        self.handle.send_bytes(bytes);
    }

    /// Begin a graceful close; [`next`](Self::next) then yields the
    /// [`WsEvent::Close`] and ends.
    pub fn close(&self) {
        self.handle.close();
    }

    /// The subprotocol the server chose; see [`WsHandle::protocol`]. Set by the
    /// time [`next`](Self::next) yields [`WsEvent::Open`].
    pub fn protocol(&self) -> String {
        self.handle.protocol()
    }
}

impl Drop for WsHandle {
    fn drop(&mut self) {
        self.backend.close();
        // `try_with`: a handle dropped while the thread's locals are torn down
        // (held in an app's own `thread_local!`, or by another connection's
        // callback, which this table drops as it is destroyed) finds the table
        // gone and has nothing left to unregister. `with` panicked there, and a
        // panic in a thread-local destructor aborts the process (#1952).
        // The callbacks drop outside the borrow: they are user code whose
        // `Drop` may re-enter (a captured handle unregistering itself).
        let gone = HANDLERS
            .try_with(|h| h.borrow_mut().remove(&self.id))
            .ok()
            .flatten();
        drop(gone);
    }
}

#[cfg(test)]
mod tests;
