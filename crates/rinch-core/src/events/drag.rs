//! Pointer capture drag API.
//!
//! Use `Drag::absolute()` or `Drag::percent()` to start tracking mouse
//! movement from a click handler until mouseup.

use std::cell::RefCell;
use std::rc::Rc;

use crate::events::{ClickContext, MouseButton, get_click_context};

#[path = "drag_pointer.rs"]
mod pointer;
pub use pointer::{drag_follows_pointer, forget_press_pointer, note_press_pointer};

/// How coordinates are delivered to the `on_move` callback.
enum DragMode {
    /// Raw viewport pixel coordinates.
    Absolute,
    /// Normalized 0.0–1.0 relative to element bounds captured at start.
    Percent {
        element_x: f32,
        element_y: f32,
        element_width: f32,
        element_height: f32,
    },
}

impl DragMode {
    /// Map raw viewport coordinates into this mode's delivery space
    /// (raw pixels for `Absolute`, clamped 0.0–1.0 for `Percent`).
    fn map(&self, mouse_x: f32, mouse_y: f32) -> (f32, f32) {
        match self {
            DragMode::Absolute => (mouse_x, mouse_y),
            DragMode::Percent {
                element_x,
                element_y,
                element_width,
                element_height,
            } => {
                let px = if *element_width > 0.0 {
                    ((mouse_x - element_x) / element_width).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let py = if *element_height > 0.0 {
                    ((mouse_y - element_y) / element_height).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                (px, py)
            }
        }
    }
}

/// Internal state for an active drag.
struct ActiveDrag {
    mode: DragMode,
    on_move: Rc<dyn Fn(f32, f32) + 'static>,
    on_end: Option<Box<dyn FnOnce(f32, f32) + 'static>>,
    on_cancel: Option<Box<dyn FnOnce(f32, f32) + 'static>>,
    /// The ClickContext captured at drag start.
    start_context: ClickContext,
    /// The button of the last reported press when the drag started: the only
    /// release [`finish_drag_for_button`] ends it on.
    armed_by: MouseButton,
    /// The pointer of that press, where the backend names one: the only one
    /// [`drag_follows_pointer`] lets drive the drag.
    pointer: Option<u64>,
    /// The last coordinates delivered to `on_move`, in the drag's mode-specific
    /// coordinate space. `None` until the first move; `cancel()` then falls
    /// back to the start position mapped through the same mode.
    last_pos: Option<(f32, f32)>,
    /// Whether to continue dispatching surface events during this drag.
    forward_surface_events: bool,
    /// The scope that was rendering when `start()` was called, if any.
    ///
    /// A drag lives in a process-lifetime global, so it can outlive the
    /// component that armed it: an `on_move` that writes a signal can flip a
    /// branch, switch a tab, or reconcile the very list item the drag belongs
    /// to. Disposing that scope frees the signals these callbacks close over
    /// (issue #141), and the fixpoint cannot reach the callbacks themselves —
    /// they sit in no scope's owned bucket and are reachable from no effect. So
    /// the drag carries its owner and checks it before every dispatch.
    ///
    /// `Option`, not the `Owner::none()` sentinel: a *dangling* `Weak` is what a
    /// dropped scope also looks like, and the two must not be confused. `None`
    /// means the drag was armed outside any render and has app lifetime; `Some`
    /// that died means stop.
    ///
    /// Identity, not a flag: `ACTIVE_DRAG` is a single global slot, so a bool
    /// could not say *whose* drag was abandoned. `Owner` is a `Weak`, so this
    /// does not keep the scope — or anything it will free — alive.
    owner: Option<crate::reactive::Owner>,
    /// The document whose event stream armed this drag, if any (issue #139).
    ///
    /// `ACTIVE_DRAG` is one thread-local slot, but a thread can pump several
    /// documents' pointer streams through it: two embedded `RinchContext`s
    /// driven from one host event loop, or a desktop app and its DevTools panel
    /// (two `RinchApp`s on one thread). Unscoped, the *other* document's
    /// `MouseMove` drives this drag with its own window's coordinates and its
    /// `MouseUp` **commits** it.
    ///
    /// Two desktop *windows* do not cross-feed a plain mouse drag — the pointer
    /// is grabbed to the pressing window while a button is held — but an embed
    /// host feeding several contexts does, and so does any drag left live past a
    /// missed `MouseUp`.
    ///
    /// Same `Option` semantics as [`ActiveDrag::owner`], for the same reason —
    /// but answering a different question. `owner` asks "is the arming component
    /// still alive"; this asks "is this event stream the one that armed me".
    /// Both documents in the bug have live owners.
    ///
    /// `None` means the drag was armed outside any document — a timer armed
    /// from `main` (one armed inside a document runs as that document's code,
    /// issue #963), a menu callback — and is
    /// drivable by anybody. A drag is refused **only** when both keys are `Some`
    /// and differ; anything stricter would wedge hover, surface events and text
    /// selection in the drag's *own* document, since all three gate on
    /// [`Drag::is_active`].
    doc: Option<u64>,
}

impl ActiveDrag {
    /// Whether the scope that armed this drag has since been disposed.
    fn is_abandoned(&self) -> bool {
        self.owner.as_ref().is_some_and(|o| !o.is_alive())
    }

    /// Whether this drag belongs to a *different* document than the one
    /// currently dispatching (issue #139). Permissive by construction: only two
    /// known-and-different keys count as foreign.
    fn is_foreign(&self) -> bool {
        !crate::context::doc_matches(self.doc, crate::context::current_dispatching_doc())
    }
}

/// Whether the active drag (if any) belongs to another document's event stream.
///
/// `false` when no drag is active — "there is nothing of anybody else's here".
fn active_drag_is_foreign() -> bool {
    ACTIVE_DRAG.with(|drag| drag.borrow().as_ref().is_some_and(ActiveDrag::is_foreign))
}

/// Drop the active drag if the scope that armed it is gone.
///
/// Returns `true` if a drag was discarded. Deliberately silent: `on_cancel` is
/// not fired, because it belongs to the same dead component and would be the
/// next thing to read a freed signal. There is nothing left to restore.
fn discard_if_abandoned() -> bool {
    let abandoned = ACTIVE_DRAG.with(|drag| {
        let mut slot = drag.borrow_mut();
        match slot.as_ref() {
            Some(state) if state.is_abandoned() => slot.take(),
            _ => None,
        }
    });
    // Dropped out here: the callbacks it owns are arbitrary user closures.
    if abandoned.is_some() {
        tracing::debug!("dropping an in-flight drag whose owning scope was disposed");
        drop(abandoned);
        return true;
    }
    false
}

/// What a platform's pointer-move event says about the button (or touch
/// contact) that armed a pointer-capture drag.
///
/// A drag ends when its release arrives, and if the release is *swallowed* —
/// a native context menu opening over the surface, a modal dialog, a
/// window-manager grab, the pointer leaving a non-capturing surface — nothing
/// ever clears `ACTIVE_DRAG` and the app keeps dragging under a pointer the
/// user is no longer pressing (issue #189). A backend that can see the button
/// state on a move can say so, and the drag heals itself.
///
/// Three states, not a bool, because a backend that *cannot* see the button
/// state is a real case and must not be made to spell it as a lie. Desktop's
/// `PlatformEvent::MouseMove` carries no button mask (winit 0.31's
/// `PointerMoved` gives position and `PointerSource::Mouse`, nothing else), so
/// it answers [`Unknown`](Self::Unknown) — which reads as the gap it is, rather
/// than as a claim that the button is still held — and heals through
/// [`heal_missed_release`] instead, on the proofs listed there.
///
/// [`Unknown`](Self::Unknown) and [`Down`](Self::Down) behave identically: the
/// drag is only healed on a *positive* report of release. Nothing is ever ended
/// on a guess.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrimaryButton {
    /// The move event says the primary button/contact is still held.
    Down,
    /// The move event says the primary button/contact is no longer held, so the
    /// release that should have ended this drag was missed.
    Up,
    /// The move event carries no button state at all. Not a claim either way.
    Unknown,
}

/// End an in-flight drag whose release was never delivered (issue #189).
///
/// Returns `true` if a drag was healed. Goes through [`Drag::cancel`], not
/// [`finish_drag`]: `on_end` is the *commit* callback and a release nobody saw
/// has no trustworthy commit position, so the honest ending is the teardown one
/// — `on_cancel`, with the last coordinates actually delivered to `on_move`.
///
/// `Drag::cancel` takes the state out and drops the borrow before invoking the
/// callback, so an `on_cancel` that queries or re-arms a drag is safe here too.
fn heal_released_drag() -> bool {
    if !ACTIVE_DRAG.with(|drag| drag.borrow().is_some()) {
        return false;
    }
    tracing::debug!("healing an in-flight drag whose release was never delivered");
    Drag::cancel();
    true
}

/// End this document's live drag because the backend judges that its release
/// was missed (issue #381), through `on_cancel` — never
/// `on_end` — with the last coordinates `on_move` was given.
///
/// For a backend whose move events carry no button state (desktop), the
/// counterpart of [`update_drag_with_button`]'s [`PrimaryButton::Up`] heal. The
/// proof is the caller's to judge; desktop offers three:
///
/// - a **primary press** arriving while the drag is live — a button cannot be
///   pressed again without being released in between, so the release went
///   elsewhere. Called *before* the press is dispatched, so the press's own
///   handlers never see the stranded drag, and a drag the press arms is not
///   the one this ends. Without it the next unrelated click's release ran
///   [`finish_drag`] and **committed** the stranded drag at that click's
///   position.
/// - the window **losing focus**. On Windows the release then goes to another
///   window. On X11/Wayland the implicit pointer grab still delivers it, and a
///   blur can come from a transient keyboard grab (a global hotkey, Alt+Tab)
///   in the middle of a healthy drag, which is cancelled too: an accepted cost,
///   since a cancel never commits a wrong position.
/// - the **OS saying no mouse button is held** (X11, Windows, macOS; Wayland
///   has no such query), confirmed against the event stream so that a release
///   still on its way commits rather than finding the drag cancelled. The
///   desktop shell judges it at the end of a turn and heals on the next move.
///
/// The press proof assumes the drag was armed by the primary button, and does
/// not ask: a middle- or right-button drag (see [`finish_drag_for_button`]), or
/// one armed with no button held, is also ended by the next primary press.
///
/// Scoped like the #189 heal: a drag belonging to another document (#139) is
/// left alone, since another window's press says nothing about this pointer; an
/// abandoned drag is discarded silently. Returns whether a drag was cancelled.
pub fn heal_missed_release() -> bool {
    discard_if_abandoned();
    if active_drag_is_foreign() {
        return false;
    }
    heal_released_drag()
}

/// How many live drags one [`Drag::start`] cancels before it gives up and
/// drops the rest silently: the first, plus any an `on_cancel` armed in turn.
/// A bound, not a policy — one pass is the real case; more means an
/// `on_cancel` that re-arms a drag every time it is superseded.
const MAX_SUPERSEDE_PASSES: usize = 8;

thread_local! {
    static ACTIVE_DRAG: RefCell<Option<ActiveDrag>> = const { RefCell::new(None) };
    /// The button of the last pointer press a backend reported through
    /// [`note_pointer_press`] — every press, whether or not it reached a
    /// handler. `Left` until one is reported.
    static LAST_PRESS_BUTTON: std::cell::Cell<MouseButton> =
        const { std::cell::Cell::new(MouseButton::Left) };
}

/// Record that a pointer button was pressed (issue #1087).
///
/// A [`Drag`] belongs to the button of the last press reported here when it is
/// started, and [`finish_drag_for_button`] ends it only on that button's
/// release. A backend whose releases say which button came up calls this for
/// **every** press, before the press is dispatched — not only for one that hits
/// a handler — so a drag armed outside any press (a timer, a keyboard shortcut)
/// belongs to the button most recently pressed rather than to whichever press
/// last reached a handler.
pub fn note_pointer_press(button: MouseButton) {
    LAST_PRESS_BUTTON.with(|b| b.set(button));
}

/// Builder for starting a pointer capture drag.
///
/// # Examples
///
/// ```ignore
/// // Drag a panel with absolute coordinates
/// let ctx = get_click_context();
/// let offset_x = ctx.mouse_x - panel_x.get();
/// Drag::absolute()
///     .on_move(move |x, y| panel_x.set(x - offset_x))
///     .on_end(move |x, y| save_position(x, y))
///     .on_cancel(move |_x, _y| restore_position())
///     .start();
///
/// // Slider with percentage coordinates
/// Drag::percent()
///     .on_move(move |px, _| slider.set(px * 100.0))
///     .start();
///
/// // Access element position at drag start
/// let start = Drag::start_context().unwrap();
/// println!("Drag started on element at ({}, {})", start.element_x, start.element_y);
/// ```
pub struct Drag {
    mode: DragMode,
    on_move: Option<Box<dyn Fn(f32, f32) + 'static>>,
    on_end: Option<Box<dyn FnOnce(f32, f32) + 'static>>,
    on_cancel: Option<Box<dyn FnOnce(f32, f32) + 'static>>,
    forward_surface_events: bool,
}

impl Drag {
    /// Start building a drag that delivers raw viewport pixel coordinates.
    pub fn absolute() -> Self {
        Self {
            mode: DragMode::Absolute,
            on_move: None,
            on_end: None,
            on_cancel: None,
            forward_surface_events: false,
        }
    }

    /// Start building a drag that delivers 0.0–1.0 percentage coordinates.
    ///
    /// Reads element bounds from the current `ClickContext` automatically.
    pub fn percent() -> Self {
        let ctx = get_click_context();
        Self {
            mode: DragMode::Percent {
                element_x: ctx.element_x,
                element_y: ctx.element_y,
                element_width: ctx.element_width,
                element_height: ctx.element_height,
            },
            on_move: None,
            on_end: None,
            on_cancel: None,
            forward_surface_events: false,
        }
    }

    /// Set the callback invoked on each mouse move during the drag.
    pub fn on_move<F: Fn(f32, f32) + 'static>(mut self, f: F) -> Self {
        self.on_move = Some(Box::new(f));
        self
    }

    /// Set the callback invoked once when the drag ends (mouseup).
    pub fn on_end<F: FnOnce(f32, f32) + 'static>(mut self, f: F) -> Self {
        self.on_end = Some(Box::new(f));
        self
    }

    /// Set the callback invoked once if the drag is cancelled via
    /// [`Drag::cancel`] (e.g. the web backend's `pointercancel` — a
    /// touch-scroll takeover, system gesture, or pointer-capture loss), healed
    /// after a missed release (issue #189), or superseded by another
    /// [`Drag::start`] while still live (issue #293).
    ///
    /// Receives the last coordinates delivered to `on_move`, in the same
    /// coordinate space (raw pixels for `absolute`, 0.0–1.0 for `percent`);
    /// if the pointer never moved, the start position mapped into that space
    /// is delivered instead. `on_end` does **not** fire on cancellation, so
    /// use `on_cancel` for teardown (timers, hover state, overlays) and keep
    /// commit logic in `on_end`.
    pub fn on_cancel<F: FnOnce(f32, f32) + 'static>(mut self, f: F) -> Self {
        self.on_cancel = Some(Box::new(f));
        self
    }

    /// Allow surface events to continue dispatching during this drag.
    ///
    /// By default, active drags suppress all other event handling (hover,
    /// surface events, etc.). Set this to `true` if a `RenderSurface` needs
    /// to receive `MouseMove` events alongside the drag callback.
    pub fn forward_surface_events(mut self, forward: bool) -> Self {
        self.forward_surface_events = forward;
        self
    }

    /// Activate the drag. Call from a mousedown/click handler.
    ///
    /// **A drag already live is ended first, through its `on_cancel`** (issue
    /// #293) — whichever document armed it. There is one drag slot, so a
    /// new press arming a drag while another is live usually means the
    /// earlier drag's release was never delivered (on a touch screen it can
    /// also be a second finger, whose drag then ends the first's): a `MouseUp` swallowed in its
    /// own document (#189), or — since the pointer is grabbed to the pressing
    /// window while a button is held — in another document on the same thread
    /// (a DevTools window, a second embedded `RinchContext`). That is the #189
    /// ending: no trustworthy commit position, so `on_end` does not run and
    /// `on_cancel` gets the last coordinates the old drag delivered. A drag
    /// whose arming scope has been disposed is dropped silently instead, as
    /// everywhere else — its `on_cancel` would read freed state.
    ///
    /// `on_cancel` runs before the new drag is armed and with no drag active,
    /// so it may query the drag API or arm a drag of its own; a drag it arms
    /// is superseded by this one in turn, through its own `on_cancel`, up to
    /// `MAX_SUPERSEDE_PASSES` (8) cancels, after which the leftover is dropped
    /// silently with a warning. It runs under the superseded drag's own owner
    /// and document, as every `on_cancel` does (see [`Drag::cancel`]).
    pub fn start(self) {
        let on_move: Rc<dyn Fn(f32, f32)> = match self.on_move {
            Some(f) => Rc::from(f),
            None => Rc::new(|_, _| {}),
        };
        let start_context = get_click_context();
        // Captured here rather than at dispatch: `start()` runs inside the
        // handler that armed the drag, so the registering scope is ambient
        // (`register_handler` re-enters it on dispatch). By the time `on_move`
        // fires, the owner stack is unrelated.
        let owner = crate::reactive::current_owner();
        // Captured here for the same reason as `owner`, and from the same
        // vantage point: `start()` runs inside the dispatch that armed it, so
        // the dispatching document is ambient right now and gone by the time
        // `on_move` fires (issue #139).
        let doc = crate::context::current_dispatching_doc();
        // Every drag live at this point is superseded, after the context above
        // was captured so no `on_cancel` can disturb it. The loop covers a
        // drag armed from inside a superseded drag's `on_cancel`.
        // Bounded: an `on_cancel` that re-arms a drag every time it is
        // superseded would otherwise never let this return. What is left after
        // the last pass is dropped silently.
        for _ in 0..MAX_SUPERSEDE_PASSES {
            discard_if_abandoned();
            if !ACTIVE_DRAG.with(|drag| drag.borrow().is_some()) {
                break;
            }
            tracing::debug!("a new drag supersedes a live one; cancelling it");
            Drag::cancel();
        }
        let leftover = ACTIVE_DRAG.with(|drag| drag.borrow_mut().take());
        if leftover.is_some() {
            tracing::warn!(
                "Drag::start: a superseded drag's on_cancel kept arming new drags; \
                 dropping the last one after {MAX_SUPERSEDE_PASSES} cancels"
            );
            drop(leftover);
        }
        // Nothing can sit in the slot here — the loop above emptied it and
        // nothing since has run user code — but a replace keeps the drop of
        // anything that did outside the borrow.
        let previous = ACTIVE_DRAG.with(|drag| {
            drag.borrow_mut().replace(ActiveDrag {
                mode: self.mode,
                on_move,
                on_end: self.on_end,
                on_cancel: self.on_cancel,
                start_context,
                armed_by: LAST_PRESS_BUTTON.with(|b| b.get()),
                pointer: pointer::last_press_pointer(),
                last_pos: None,
                forward_surface_events: self.forward_surface_events,
                owner,
                doc,
            })
        });
        debug_assert!(previous.is_none(), "the supersede loop emptied the slot");
        drop(previous);
    }

    /// Cancel the active drag, firing `on_cancel` (but **not** `on_end` — a
    /// cancelled drag must not commit).
    ///
    /// `on_cancel` receives the last coordinates delivered to `on_move`, or
    /// the start position mapped into the drag's coordinate space if the
    /// pointer never moved. A no-op when no drag is active.
    ///
    /// Unlike [`update_drag`]/[`finish_drag`]/[`Drag::is_active`], this is
    /// **not** scoped to the dispatching document (issue #139): its callers are
    /// the two backends' pointer-cancel paths — the web `pointercancel`
    /// listener, on a backend that marks no dispatching document at all, and
    /// desktop's `PlatformEvent::PointerCancel` — and "abandon the gesture" is
    /// the one operation another surface might legitimately want to perform on
    /// a drag it does not own.
    ///
    /// The #189 self-heal in [`update_drag_with_button`] also ends here, but it
    /// is scoped: it makes the document check *before* calling this, so another
    /// document's idle pointer cannot tear this drag down. Any new caller owes
    /// the same judgement — this function will not make it for you.
    pub fn cancel() {
        // Take the state and release the borrow before invoking the callback
        // (mirrors `finish_drag`) so an `on_cancel` that queries or starts a
        // drag doesn't hit a re-entrant borrow.
        let cancelled = ACTIVE_DRAG.with(|drag| drag.borrow_mut().take());
        if let Some(state) = cancelled
            && let Some(on_cancel) = state.on_cancel
        {
            let (x, y) = state.last_pos.unwrap_or_else(|| {
                state
                    .mode
                    .map(state.start_context.mouse_x, state.start_context.mouse_y)
            });
            // Under the drag's own owner and document, not whatever is ambient:
            // a superseding `start()` calls this from another component's
            // handler (review of #942, F1), and state `on_cancel` creates — or a
            // store it looks up — must belong to the component that armed it.
            let _doc = state.doc.map(crate::context::push_dispatching_doc);
            // Untracked (#931): `Drag::cancel` is public and may be called from
            // inside an effect, which must not subscribe to what `on_cancel` reads.
            let run = || {
                crate::reactive::batch(|| crate::reactive::untracked_handler(|| on_cancel(x, y)))
            };
            match &state.owner {
                Some(owner) => owner.run(run),
                None => crate::reactive::unowned(run),
            }
        }
    }

    /// Check if a drag is currently active.
    ///
    /// A drag whose owning scope has been disposed is discarded here rather
    /// than reported as active — the runtime gates hover, surface events and
    /// text selection on this, and a stale `true` would wedge all three.
    ///
    /// Answers `false` while *another* document's events are being dispatched
    /// (issue #139): a drag held in one document must not freeze hover, surface
    /// events or text selection in a second document sharing the thread. The
    /// drag itself is left intact — this is a question about the caller's event
    /// stream, not about the drag's validity.
    pub fn is_active() -> bool {
        discard_if_abandoned();
        ACTIVE_DRAG.with(|drag| {
            drag.borrow()
                .as_ref()
                .is_some_and(|state| !state.is_foreign())
        })
    }

    /// Get the [`ClickContext`] captured when the active drag started.
    ///
    /// Returns `None` if no drag is active. The context contains the element
    /// bounds and mouse position at the moment `start()` was called, which is
    /// useful for computing offsets in `Drag::absolute()` mode.
    ///
    /// Also `None` while *another* document's events are being dispatched, for
    /// the same reason [`Drag::is_active`] answers `false` there (issue #139):
    /// every field of this context — `element_x/y`, `mouse_x/y` — is in the
    /// arming window's coordinate space, so handing it to a second window is
    /// not a near-miss but a number from a surface it has never seen.
    ///
    /// ```ignore
    /// // In an on_move callback or elsewhere while drag is active:
    /// if let Some(ctx) = Drag::start_context() {
    ///     let elem_x = ctx.element_x;
    ///     let elem_y = ctx.element_y;
    /// }
    /// ```
    pub fn start_context() -> Option<ClickContext> {
        ACTIVE_DRAG.with(|drag| {
            drag.borrow()
                .as_ref()
                .filter(|state| !state.is_foreign())
                .map(|d| d.start_context)
        })
    }
}

/// Update the drag position from a backend that cannot see the button state.
///
/// Equivalent to [`update_drag_with_button`] with [`PrimaryButton::Unknown`].
/// A backend whose move events *do* carry the button state must call
/// `update_drag_with_button` instead, or a swallowed release leaves the drag
/// armed forever (issue #189).
///
/// Returns `(handled, forward_surface_events)`:
/// - `handled`: true if a drag callback was invoked
/// - `forward_surface_events`: true if surface events should still be dispatched
pub fn update_drag(mouse_x: f32, mouse_y: f32) -> (bool, bool) {
    update_drag_with_button(mouse_x, mouse_y, PrimaryButton::Unknown)
}

/// Update the drag position. Called by the runtime on mouse move.
///
/// `primary` is what this move event says about the button that armed the drag.
/// On [`PrimaryButton::Up`] the release that should have ended the drag was
/// swallowed, and the drag is healed here — through `on_cancel`, not `on_end`
/// (issue #189). Reported as unhandled, because after the heal there is no drag
/// left for this move to drive: the caller goes on to do its ordinary hover work.
///
/// Returns `(handled, forward_surface_events)`:
/// - `handled`: true if a drag callback was invoked
/// - `forward_surface_events`: true if surface events should still be dispatched
pub fn update_drag_with_button(mouse_x: f32, mouse_y: f32, primary: PrimaryButton) -> (bool, bool) {
    // A drag whose component was unmounted mid-gesture is dropped rather than
    // driven: its callbacks close over signals the dispose fixpoint has freed
    // (issue #141), so `on_move` would panic on the first read.
    //
    // Ordered before the #189 heal on purpose: an abandoned drag is discarded
    // *silently*, and its `on_cancel` belongs to the same dead component that
    // would be the next thing to read a freed signal.
    discard_if_abandoned();

    // Another document's pointer stream must not drive this drag: its
    // coordinates are in a different window's space (issue #139). Reported as
    // unhandled so the dispatching document goes on to do its own hover work.
    if active_drag_is_foreign() {
        return (false, false);
    }

    // The release was swallowed (issue #189). Deliberately *after* the
    // document check: a foreign stream reporting "no button held" is reporting
    // about its own pointer, and must no more cancel this drag than drive it.
    if primary == PrimaryButton::Up && heal_released_drag() {
        return (false, false);
    }

    // Map coords + record last_pos under a short borrow, then release it
    // before invoking `on_move` (which may itself query or cancel the drag).
    let pending = ACTIVE_DRAG.with(|drag| {
        drag.borrow_mut().as_mut().map(|state| {
            let (x, y) = state.mode.map(mouse_x, mouse_y);
            state.last_pos = Some((x, y));
            (state.on_move.clone(), x, y, state.forward_surface_events)
        })
    });
    if let Some((on_move, x, y, forward)) = pending {
        // One transaction per callback (`crate::reactive::batch`): a slider's
        // `on_move` that writes a value and a label flushes once.
        crate::reactive::batch(|| on_move(x, y));
        (true, forward)
    } else {
        (false, false)
    }
}

/// Finish the drag, firing `on_end` if set. Called by the runtime on mouseup.
///
/// A drag whose owning scope was disposed mid-gesture does not commit: `on_end`
/// is the *commit* callback, and there is nothing left to commit to.
pub fn finish_drag(mouse_x: f32, mouse_y: f32) {
    if discard_if_abandoned() {
        return;
    }
    // Nor may another document's mouseup end it. This half is worse than the
    // move half: `on_end` is the *commit*, so a release over a second window
    // commits the drag at that window's coordinates (issue #139).
    if active_drag_is_foreign() {
        return;
    }
    let on_end = ACTIVE_DRAG.with(|drag| drag.borrow_mut().take().and_then(|s| s.on_end));
    if let Some(cb) = on_end {
        crate::reactive::batch(|| cb(mouse_x, mouse_y));
    }
}

/// Finish the drag on the release of `button`, which ends it only if `button`
/// is the one that armed it (issue #1087).
///
/// A gesture ends on the release of the button that started it: a right or
/// middle release while a left-button drag is live is a chord, not the end of
/// the drag, and must not commit it at wherever the pointer happens to be. The
/// arming button is the one of the last press reported through
/// [`note_pointer_press`] when [`Drag::start`] ran — the press that armed it,
/// for a drag armed from a press's handler; the most recent press, for one
/// armed outside any (a timer, a keyboard shortcut); `Left` if none was ever
/// reported.
///
/// For a backend whose release events say which button came up (desktop). One
/// that ends a gesture only when **every** button is up — a browser's
/// `pointerup` — calls [`finish_drag`].
pub fn finish_drag_for_button(mouse_x: f32, mouse_y: f32, button: MouseButton) {
    let armed_by = ACTIVE_DRAG.with(|drag| drag.borrow().as_ref().map(|state| state.armed_by));
    if armed_by.is_some_and(|armed_by| armed_by != button) {
        return;
    }
    finish_drag(mouse_x, mouse_y);
}

#[cfg(test)]
#[path = "drag_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "drag_release_tests.rs"]
mod release_tests;
