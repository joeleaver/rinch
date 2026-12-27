//! A raw input handler's slot, shared by the surface, the router and the
//! app's control: the handler itself, and what the control asked for.
//!
//! The slot is `Send + Sync` and holds nothing of the interface's. Whose the
//! handler is, the delivering thread's or the one's that takes it off, is
//! decided by one atomic ([`RUNNING`], [`REMOVED`]), so neither ever waits for
//! the other: `remove` may be called from inside the handler, and the page's
//! thread may not wait at all (`docs/design/interface-threads.md`, "On the
//! web").

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::{RawInput, RawInputOptions, RawKeys};
use crate::render_surface::SurfaceEvent;

/// A handler that takes longer than this is logged, once.
const SLOW: Duration = Duration::from_millis(4);

pub(crate) type Handler = Box<dyn FnMut(&RawInput) + Send>;

/// What a control asked of the pointer lock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LockWish {
    Request,
    Release,
}

const NO_WISH: u8 = 0;
const WISH_REQUEST: u8 = 1;
const WISH_RELEASE: u8 = 2;

/// The handler is running: it is the running thread's.
const RUNNING: u8 = 1;
/// The app took the handler off, or replaced it: it is not called again.
/// Whoever finds the other's bit leaves the handler to it, so that exactly one
/// drops it.
const REMOVED: u8 = 2;

pub(crate) struct RawSlot {
    /// The surface's id.
    pub(crate) surface: usize,
    pub(crate) options: RawInputOptions,
    /// Touched only by who `state` says owns it, so its lock is always free.
    handler: Mutex<Option<Handler>>,
    /// [`RUNNING`] and [`REMOVED`].
    state: AtomicU8,
    /// The last lock request or release not yet acted on.
    wish: AtomicU8,
    slow_logged: AtomicBool,
    /// The last size read, for when it cannot be: width in the high half.
    size: AtomicU64,
    /// The thread the surface is on, woken for a wish or a removal.
    home: rinch_core::HostThread,
    /// Wakes the thread that routes, where that is not the surface's.
    #[cfg(feature = "windowing")]
    router: std::sync::OnceLock<Box<dyn Fn() + Send + Sync>>,
    /// A wake waits in the page's queue.
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    host_woken: Arc<AtomicBool>,
}

impl RawSlot {
    pub(crate) fn new(surface: usize, options: RawInputOptions, handler: Handler) -> Self {
        Self {
            surface,
            options,
            handler: Mutex::new(Some(handler)),
            state: AtomicU8::new(0),
            wish: AtomicU8::new(NO_WISH),
            slow_logged: AtomicBool::new(false),
            size: AtomicU64::new(0),
            home: rinch_core::HostThread::current(),
            #[cfg(feature = "windowing")]
            router: std::sync::OnceLock::new(),
            #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
            host_woken: Arc::default(),
        }
    }

    /// The app took the handler off, or replaced it.
    pub(crate) fn is_removed(&self) -> bool {
        self.state.load(Ordering::Acquire) & REMOVED != 0
    }

    /// Whether the handler hears keys and keyboard focus changes.
    pub(crate) fn hears_keys(&self) -> bool {
        self.options.keys != RawKeys::None
    }

    /// Whether the raw stream of a surface carries what `event` says, so that
    /// the ordinary handler must not hear it too.
    pub(crate) fn carries(hears_keys: bool, event: &SurfaceEvent) -> bool {
        match event {
            SurfaceEvent::KeyDown(_)
            | SurfaceEvent::KeyUp(_)
            | SurfaceEvent::TextInput(_)
            | SurfaceEvent::FocusGained
            | SurfaceEvent::FocusLost => hears_keys,
            SurfaceEvent::MouseDown { .. }
            | SurfaceEvent::MouseMove { .. }
            | SurfaceEvent::MouseUp { .. }
            | SurfaceEvent::MouseWheel { .. }
            | SurfaceEvent::MouseEnter { .. }
            | SurfaceEvent::MouseLeave
            | SurfaceEvent::PointerDown { .. }
            | SurfaceEvent::PointerMove { .. }
            | SurfaceEvent::PointerUp { .. }
            | SurfaceEvent::PointerCancel { .. }
            | SurfaceEvent::PointerMotion { .. } => true,
            // Not in the stream: the ordinary handler's still.
            SurfaceEvent::Pinch { .. }
            | SurfaceEvent::DragEnter { .. }
            | SurfaceEvent::DragOver { .. }
            | SurfaceEvent::DragLeave
            | SurfaceEvent::Drop { .. } => false,
        }
    }

    /// The surface's size, or the last one read while another thread has
    /// `size` locked: the page's thread may not wait for it, and the next
    /// event brings the new one.
    pub(crate) fn size(&self, size: &Mutex<(u32, u32)>) -> (u32, u32) {
        let now = match size.try_lock() {
            Ok(now) => *now,
            Err(std::sync::TryLockError::Poisoned(now)) => *now.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => {
                let last = self.size.load(Ordering::Relaxed);
                return ((last >> 32) as u32, last as u32);
            }
        };
        let packed = (u64::from(now.0) << 32) | u64::from(now.1);
        self.size.store(packed, Ordering::Relaxed);
        now
    }

    /// Ask for the lock or its release: the last wish wins. The loop acts on
    /// it once the event in hand has been handled, or woken for it.
    pub(crate) fn wish(&self, wish: LockWish) {
        if self.is_removed() {
            return;
        }
        let wish = match wish {
            LockWish::Request => WISH_REQUEST,
            LockWish::Release => WISH_RELEASE,
        };
        self.wish.store(wish, Ordering::Release);
        self.wake();
    }

    pub(crate) fn take_wish(&self) -> Option<LockWish> {
        match self.wish.swap(NO_WISH, Ordering::AcqRel) {
            WISH_REQUEST => Some(LockWish::Request),
            WISH_RELEASE => Some(LockWish::Release),
            _ => None,
        }
    }

    /// [`RawInputControl::remove`](super::RawInputControl::remove): any
    /// thread. The surface's thread forgets the slot at its next turn.
    pub(crate) fn remove(&self) {
        if self.detach() {
            self.wake();
        }
    }

    /// The handler is not called again once this returns, unless it is running
    /// now. It is dropped here, or, when it is running (it may have asked for
    /// this itself), by the thread that runs it. Answers whether it was still
    /// on.
    pub(crate) fn detach(&self) -> bool {
        let was = self.state.fetch_or(REMOVED, Ordering::AcqRel);
        if was == 0 {
            drop(self.take_handler());
        }
        was & REMOVED == 0
    }

    /// The handler, out of its cell. Only for who `state` says owns it.
    fn take_handler(&self) -> Option<Handler> {
        let mut handler = self
            .handler
            .try_lock()
            .unwrap_or_else(|_| unreachable!("one owner at a time"));
        handler.take()
    }

    /// Wake the surface's thread for a turn, at whose end the wishes and
    /// removals are acted on.
    pub(crate) fn wake(&self) {
        #[cfg(feature = "windowing")]
        if let Some(router) = self.router.get() {
            router();
        }
        self.at_home(|| ());
    }

    /// Another thread routes this surface's input and acts on its wishes:
    /// `wake` wakes it. The first call counts.
    #[cfg(feature = "windowing")]
    pub(crate) fn route_elsewhere(&self, wake: impl Fn() + Send + Sync + 'static) {
        if self.router.get().is_none() {
            let _ = self.router.set(Box::new(wake));
        }
    }

    /// Run `f` on the surface's thread, in a turn of its own that then acts
    /// on the wishes.
    fn at_home(&self, f: impl FnOnce() + Send + 'static) {
        // Nothing runs a page's queue but an embedded context's host, which
        // is woken (once until it has run); the page's own timer does the
        // rest. A worker has no timer of the page's: there the next event
        // finds the wish.
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        if web_sys::window().is_some() {
            if !self.host_woken.swap(true, Ordering::AcqRel) {
                let woken = self.host_woken.clone();
                self.home.run(move || woken.store(false, Ordering::Release));
            }
            return super::web::later(move || {
                f();
                super::web::sync();
            });
        }
        self.home.run(f);
    }

    pub(super) fn deliver(&self, input: &RawInput) {
        // One step from idle to running: a removal is before it, and then the
        // handler is not called, or after it, and leaves the handler to this
        // thread.
        if self
            .state
            .compare_exchange(0, RUNNING, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return;
        }
        // Out of its cell while it runs: no lock is held around the app's
        // code. One that panics is gone, and the slot stays "running".
        let Some(mut handler) = self.take_handler() else {
            return;
        };
        let started = now();
        rinch_core::untracked_handler(|| handler(input));
        let took = now().saturating_sub(started);
        if took > SLOW && !self.slow_logged.swap(true, Ordering::Relaxed) {
            tracing::warn!(
                surface = self.surface,
                "a raw input handler took {:.1} ms for one event. It holds up every other \
                 event: hand the input to another thread and return. (Logged once.)",
                took.as_secs_f64() * 1000.0
            );
        }
        if let Ok(mut cell) = self.handler.try_lock() {
            *cell = Some(handler);
        }
        if self
            .state
            .compare_exchange(RUNNING, 0, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            // Removed while it ran, by someone who left it here.
            drop(self.take_handler());
        }
    }
}

/// A monotonic time. `std::time::Instant` is not there in a browser.
fn now() -> Duration {
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    {
        let ms = web_sys::window()
            .and_then(|w| w.performance())
            .map_or(0.0, |p| p.now());
        Duration::from_secs_f64(ms.max(0.0) / 1000.0)
    }
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    {
        static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
        START.get_or_init(std::time::Instant::now).elapsed()
    }
}

/// One event and the slot it is for.
pub(crate) type Delivery = (Arc<RawSlot>, RawInput);

thread_local! {
    /// A raw handler was set on this thread: nothing of this module runs
    /// until one is.
    static IN_USE: Cell<bool> = const { Cell::new(false) };
    static QUEUE: RefCell<VecDeque<Delivery>> = const { RefCell::new(VecDeque::new()) };
    static DELIVERING: Cell<bool> = const { Cell::new(false) };
}

pub(crate) fn set_in_use() {
    IN_USE.with(|u| u.set(true));
}

/// Whether a raw input handler was ever set on this thread.
pub(crate) fn in_use() -> bool {
    IN_USE.with(Cell::get)
}

/// Run the handlers for `events`, in order. Called with nothing of rinch's
/// borrowed. An event routed while a handler runs (a handler that moves the
/// browser's focus) waits its turn behind the ones already here.
pub(crate) fn deliver(events: Vec<Delivery>) {
    if events.is_empty() {
        return;
    }
    QUEUE.with(|q| q.borrow_mut().extend(events));
    if DELIVERING.with(|d| d.replace(true)) {
        return;
    }
    struct Done;
    impl Drop for Done {
        fn drop(&mut self) {
            DELIVERING.with(|d| d.set(false));
        }
    }
    let _done = Done;
    while let Some((slot, input)) = QUEUE.with(|q| q.borrow_mut().pop_front()) {
        slot.deliver(&input);
    }
}
