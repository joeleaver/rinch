//! Pointer capture drag API.
//!
//! Use `Drag::absolute()` or `Drag::percent()` to start tracking mouse
//! movement from a click handler until mouseup.

use std::cell::RefCell;
use std::rc::Rc;

use crate::events::{ClickContext, MouseButton, get_click_context};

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
mod tests {
    use super::*;
    use crate::events::set_click_context;
    use std::cell::Cell;

    #[test]
    fn test_cancel_fires_on_cancel_not_on_end() {
        let end_fired = Rc::new(Cell::new(false));
        let cancel_pos: Rc<Cell<Option<(f32, f32)>>> = Rc::new(Cell::new(None));

        let end = end_fired.clone();
        let cancel = cancel_pos.clone();
        Drag::absolute()
            .on_end(move |_, _| end.set(true))
            .on_cancel(move |x, y| cancel.set(Some((x, y))))
            .start();
        update_drag(42.0, 17.0);
        Drag::cancel();

        assert_eq!(cancel_pos.get(), Some((42.0, 17.0)));
        assert!(!end_fired.get());
        assert!(!Drag::is_active());
    }

    #[test]
    fn test_cancel_before_any_move_delivers_start_position() {
        let cancel_pos: Rc<Cell<Option<(f32, f32)>>> = Rc::new(Cell::new(None));

        set_click_context(ClickContext {
            mouse_x: 10.0,
            mouse_y: 20.0,
            ..Default::default()
        });
        let cancel = cancel_pos.clone();
        Drag::absolute()
            .on_cancel(move |x, y| cancel.set(Some((x, y))))
            .start();
        Drag::cancel();

        assert_eq!(cancel_pos.get(), Some((10.0, 20.0)));
        set_click_context(ClickContext::default());
    }

    #[test]
    fn test_cancel_percent_mode_delivers_percent_coords() {
        let cancel_pos: Rc<Cell<Option<(f32, f32)>>> = Rc::new(Cell::new(None));

        set_click_context(ClickContext {
            element_x: 0.0,
            element_y: 0.0,
            element_width: 100.0,
            element_height: 200.0,
            ..Default::default()
        });
        let cancel = cancel_pos.clone();
        Drag::percent()
            .on_cancel(move |x, y| cancel.set(Some((x, y))))
            .start();
        update_drag(25.0, 100.0);
        Drag::cancel();

        assert_eq!(cancel_pos.get(), Some((0.25, 0.5)));
        set_click_context(ClickContext::default());
    }

    #[test]
    fn test_finish_fires_on_end_not_on_cancel() {
        let end_pos: Rc<Cell<Option<(f32, f32)>>> = Rc::new(Cell::new(None));
        let cancel_fired = Rc::new(Cell::new(false));

        let end = end_pos.clone();
        let cancel = cancel_fired.clone();
        Drag::absolute()
            .on_end(move |x, y| end.set(Some((x, y))))
            .on_cancel(move |_, _| cancel.set(true))
            .start();
        finish_drag(5.0, 6.0);

        assert_eq!(end_pos.get(), Some((5.0, 6.0)));
        assert!(!cancel_fired.get());
        assert!(!Drag::is_active());
    }

    #[test]
    fn test_cancel_with_no_active_drag_is_noop() {
        assert!(!Drag::is_active());
        Drag::cancel(); // must not panic
        assert!(!Drag::is_active());
    }

    #[test]
    fn test_on_cancel_reentrancy_does_not_panic() {
        // The state is taken and the borrow released before on_cancel runs,
        // so the callback may query or re-cancel without panicking.
        let saw_inactive = Rc::new(Cell::new(false));

        let saw = saw_inactive.clone();
        Drag::absolute()
            .on_cancel(move |_, _| {
                saw.set(!Drag::is_active());
                Drag::cancel();
            })
            .start();
        Drag::cancel();

        assert!(saw_inactive.get());
    }

    /// A drag armed inside a component that is then unmounted mid-gesture is
    /// dropped rather than driven (issue #141).
    ///
    /// The callbacks close over the component's signals, which disposal has
    /// freed, so `on_move` would panic on the first read — and `ACTIVE_DRAG` is
    /// a process-lifetime global the dispose fixpoint cannot reach into.
    #[test]
    fn a_drag_whose_scope_was_disposed_stops_being_driven() {
        use crate::reactive::{Scope, Signal};

        let moves = Rc::new(Cell::new(0));
        let ends = Rc::new(Cell::new(0));

        let scope = Scope::new();
        let m = moves.clone();
        let e = ends.clone();
        scope.run(|| {
            let owned = Signal::new(0);
            Drag::absolute()
                .on_move(move |x, _| {
                    // Reads freed state if this is allowed to run post-dispose.
                    let _ = owned.get();
                    m.set(m.get() + 1);
                    owned.set(x as i32);
                })
                .on_end(move |_, _| e.set(e.get() + 1))
                .start();
        });

        assert!(Drag::is_active(), "the drag is armed");
        update_drag(10.0, 10.0);
        assert_eq!(moves.get(), 1, "and driven normally while mounted");

        scope.dispose();

        assert!(
            !Drag::is_active(),
            "an abandoned drag is not reported active"
        );
        update_drag(20.0, 20.0);
        finish_drag(20.0, 20.0);

        assert_eq!(moves.get(), 1, "no further on_move after the scope died");
        assert_eq!(ends.get(), 0, "and an abandoned drag must not commit");
    }

    /// `heal_missed_release` (issue #381) ends a live drag through `on_cancel`
    /// at its last move, and never runs the `on_cancel` of a drag whose scope
    /// was disposed — that belongs to the same dead component.
    #[test]
    fn healing_a_missed_release_cancels_a_live_drag_but_not_an_abandoned_one() {
        use crate::reactive::Scope;

        let cancels = Rc::new(RefCell::new(Vec::new()));
        let c = cancels.clone();
        Drag::absolute()
            .on_cancel(move |x, y| c.borrow_mut().push((x, y)))
            .start();
        update_drag(37.0, 91.0);
        assert!(heal_missed_release());
        assert_eq!(*cancels.borrow(), vec![(37.0, 91.0)]);
        assert!(!Drag::is_active());
        assert!(!heal_missed_release(), "nothing left to heal");

        let scope = Scope::new();
        let c = cancels.clone();
        scope.run(|| {
            Drag::absolute()
                .on_cancel(move |x, y| c.borrow_mut().push((x, y)))
                .start();
        });
        scope.dispose();
        assert!(!heal_missed_release());
        assert_eq!(
            cancels.borrow().len(),
            1,
            "an abandoned drag is dropped silently"
        );
    }

    /// The other half: a drag armed outside any render keeps app lifetime, so
    /// an unrelated scope being disposed must not disturb it.
    #[test]
    fn a_drag_armed_outside_a_render_is_never_abandoned() {
        use crate::reactive::Scope;

        let moves = Rc::new(Cell::new(0));
        let m = moves.clone();
        Drag::absolute()
            .on_move(move |_, _| m.set(m.get() + 1))
            .start();

        // An unrelated component unmounts.
        Scope::new().dispose();

        assert!(Drag::is_active(), "an ownerless drag survives");
        update_drag(5.0, 5.0);
        assert_eq!(moves.get(), 1, "and is still driven");
        Drag::cancel();
    }

    // ── per-document routing (issue #139) ────────────────────────────────────

    /// A drag armed while document A was dispatching is neither driven nor
    /// committed by document B's events.
    ///
    /// Both documents are live — this is not the #141 lifetime question. The
    /// coordinates B delivers are in B's own window space, and `on_end` is the
    /// *commit*, so an unscoped release over the second window writes a value
    /// taken from a surface the user never touched.
    #[test]
    fn a_drag_is_not_driven_or_committed_by_another_document() {
        use crate::context::push_dispatching_doc;

        let moves: Rc<RefCell<Vec<(f32, f32)>>> = Rc::new(RefCell::new(Vec::new()));
        let end: Rc<Cell<Option<(f32, f32)>>> = Rc::new(Cell::new(None));

        {
            let _a = push_dispatching_doc(1);
            let m = moves.clone();
            let e = end.clone();
            Drag::absolute()
                .on_move(move |x, y| m.borrow_mut().push((x, y)))
                .on_end(move |x, y| e.set(Some((x, y))))
                .start();
        }

        {
            let _b = push_dispatching_doc(2);
            assert!(
                !Drag::is_active(),
                "document B must not see another document's drag — is_active \
                 gates hover, surface events and text selection in B"
            );
            assert!(
                Drag::start_context().is_none(),
                "nor may B read A's start context — every field of it (element \
                 bounds, mouse position) is in A's window's coordinate space"
            );
            assert_eq!(update_drag(999.0, 999.0), (false, false));
            finish_drag(999.0, 999.0);
        }

        assert!(
            moves.borrow().is_empty(),
            "B's motion never reached on_move"
        );
        assert_eq!(end.get(), None, "and B's release never committed");

        // The counterfactual: A still owns it, still drives it, still commits it.
        {
            let _a = push_dispatching_doc(1);
            assert!(Drag::is_active(), "the drag is still A's, and still live");
            assert!(
                Drag::start_context().is_some(),
                "and A still reads its own start context"
            );
            assert_eq!(update_drag(10.0, 20.0), (true, false));
            finish_drag(30.0, 40.0);
        }
        assert_eq!(*moves.borrow(), vec![(10.0, 20.0)]);
        assert_eq!(end.get(), Some((30.0, 40.0)));
        assert!(!Drag::is_active());
    }

    // ── a swallowed release heals the drag (issue #189) ─────────────────────

    /// A move that reports the primary button released ends the drag through
    /// `on_cancel`, not `on_end`.
    ///
    /// The release was never delivered — a native context menu, a modal dialog,
    /// a window-manager grab, the pointer leaving a non-capturing surface — so
    /// there is no trustworthy commit position. `on_end` is the commit callback;
    /// firing it here would write a value taken from a pointer the user stopped
    /// pressing at some unknown earlier point.
    #[test]
    fn a_move_with_the_button_released_cancels_the_drag_instead_of_committing() {
        let moves = Rc::new(Cell::new(0));
        let end_fired = Rc::new(Cell::new(false));
        let cancel_pos: Rc<Cell<Option<(f32, f32)>>> = Rc::new(Cell::new(None));

        let m = moves.clone();
        let e = end_fired.clone();
        let c = cancel_pos.clone();
        Drag::absolute()
            .on_move(move |_, _| m.set(m.get() + 1))
            .on_end(move |_, _| e.set(true))
            .on_cancel(move |x, y| c.set(Some((x, y))))
            .start();

        // One honest move with the button held.
        assert_eq!(
            update_drag_with_button(42.0, 17.0, PrimaryButton::Down),
            (true, false)
        );
        assert_eq!(moves.get(), 1);

        // The release was swallowed; the next move reports no button held.
        assert_eq!(
            update_drag_with_button(900.0, 900.0, PrimaryButton::Up),
            (false, false),
            "the healed move drives nothing, so the caller falls through to its \
             ordinary hover work"
        );

        assert_eq!(
            cancel_pos.get(),
            Some((42.0, 17.0)),
            "on_cancel receives the last coordinates actually delivered to \
             on_move — not the position of the phantom move that healed it"
        );
        assert!(!end_fired.get(), "a missed release must not commit");
        assert_eq!(moves.get(), 1, "and the phantom move never reached on_move");
        assert!(!Drag::is_active());
    }

    /// The heal is keyed on a *positive* report of release. A move that says the
    /// button is still down, and a move from a backend that cannot see the
    /// button state at all, both drive the drag exactly as before.
    #[test]
    fn a_drag_is_not_healed_while_the_button_is_still_down() {
        let moves: Rc<RefCell<Vec<(f32, f32)>>> = Rc::new(RefCell::new(Vec::new()));
        let cancel_fired = Rc::new(Cell::new(false));

        let m = moves.clone();
        let c = cancel_fired.clone();
        Drag::absolute()
            .on_move(move |x, y| m.borrow_mut().push((x, y)))
            .on_cancel(move |_, _| c.set(true))
            .start();

        assert_eq!(
            update_drag_with_button(1.0, 2.0, PrimaryButton::Down),
            (true, false)
        );
        // `update_drag` is exactly `PrimaryButton::Unknown` — the shape a
        // backend with no button state (desktop) calls, and never a heal.
        assert_eq!(
            update_drag_with_button(3.0, 4.0, PrimaryButton::Unknown),
            (true, false)
        );
        assert_eq!(update_drag(5.0, 6.0), (true, false));

        assert_eq!(*moves.borrow(), vec![(1.0, 2.0), (3.0, 4.0), (5.0, 6.0)]);
        assert!(!cancel_fired.get(), "nothing is ended on a guess");
        assert!(Drag::is_active(), "and the drag is still armed");

        finish_drag(5.0, 6.0);
    }

    /// Healing is idempotent: the moves that follow it — the rest of a session
    /// of ordinary mouse motion with no button held — find nothing to end and
    /// fire nothing a second time.
    #[test]
    fn healing_a_released_drag_happens_once_and_only_once() {
        let cancels = Rc::new(Cell::new(0));
        let ends = Rc::new(Cell::new(0));

        let c = cancels.clone();
        let e = ends.clone();
        Drag::absolute()
            .on_cancel(move |_, _| c.set(c.get() + 1))
            .on_end(move |_, _| e.set(e.get() + 1))
            .start();

        update_drag_with_button(10.0, 10.0, PrimaryButton::Up);
        assert_eq!(cancels.get(), 1);

        for _ in 0..5 {
            assert_eq!(
                update_drag_with_button(20.0, 20.0, PrimaryButton::Up),
                (false, false)
            );
        }
        // Nor does a release that finally does arrive resurrect a commit.
        finish_drag(20.0, 20.0);

        assert_eq!(cancels.get(), 1, "on_cancel fires once");
        assert_eq!(ends.get(), 0, "and on_end never");
        assert!(!Drag::is_active());
    }

    /// An `on_cancel` fired by the heal may re-enter the drag API freely: the
    /// heal goes through `Drag::cancel`, which takes the state out and drops the
    /// borrow before invoking user code.
    #[test]
    fn a_heal_may_re_enter_the_drag_api_from_on_cancel() {
        let saw_inactive = Rc::new(Cell::new(false));

        let saw = saw_inactive.clone();
        Drag::absolute()
            .on_cancel(move |_, _| {
                saw.set(!Drag::is_active());
                // Re-entrant queries and a re-cancel must not panic.
                let _ = Drag::start_context();
                Drag::cancel();
            })
            .start();

        update_drag_with_button(1.0, 1.0, PrimaryButton::Up);

        assert!(saw_inactive.get());
    }

    /// A second document reporting "no button held" is reporting about *its*
    /// pointer, and must no more cancel this drag than drive it (issue #139).
    ///
    /// The failure this guards is the mirror of the one #139 fixed for `on_end`:
    /// two `RinchApp`s or two embedded `RinchContext`s on one thread share the
    /// single `ACTIVE_DRAG` slot, and a bare hover in the *other* window — no
    /// button anywhere near it, `buttons == 0` on every move — would otherwise
    /// tear down a drag the user is actively holding in this one.
    #[test]
    fn another_documents_released_pointer_does_not_heal_this_documents_drag() {
        use crate::context::push_dispatching_doc;

        let cancel_fired = Rc::new(Cell::new(false));
        let end: Rc<Cell<Option<(f32, f32)>>> = Rc::new(Cell::new(None));

        {
            let _a = push_dispatching_doc(1);
            let c = cancel_fired.clone();
            let e = end.clone();
            Drag::absolute()
                .on_cancel(move |_, _| c.set(true))
                .on_end(move |x, y| e.set(Some((x, y))))
                .start();
            update_drag_with_button(10.0, 20.0, PrimaryButton::Down);
        }

        {
            let _b = push_dispatching_doc(2);
            // B's pointer is merely hovering: buttons == 0 on every move.
            for _ in 0..3 {
                assert_eq!(
                    update_drag_with_button(999.0, 999.0, PrimaryButton::Up),
                    (false, false)
                );
            }
        }

        assert!(
            !cancel_fired.get(),
            "B's idle pointer must not tear down A's live drag"
        );

        // The counterfactual: A still owns it, and still commits it normally.
        {
            let _a = push_dispatching_doc(1);
            assert!(Drag::is_active());
            finish_drag(30.0, 40.0);
        }
        assert_eq!(end.get(), Some((30.0, 40.0)));
    }

    /// A drag armed outside any document — a timer armed from `main`, a menu
    /// callback, or rinch-web's pointer stream after a press, which pushes no
    /// marker (a gesture may cross roots, #2811) — belongs to nobody and stays
    /// drivable by everybody.
    #[test]
    fn a_drag_armed_outside_any_dispatch_is_drivable_by_any_document() {
        use crate::context::push_dispatching_doc;

        let moves = Rc::new(Cell::new(0));
        let m = moves.clone();
        Drag::absolute()
            .on_move(move |_, _| m.set(m.get() + 1))
            .start();

        {
            let _some_doc = push_dispatching_doc(3);
            assert!(Drag::is_active());
            update_drag(1.0, 1.0);
        }
        update_drag(2.0, 2.0);

        assert_eq!(moves.get(), 2);
        Drag::cancel();
    }

    // ── a new drag ends the live one through on_cancel (issue #293) ─────────

    /// Document B arming a drag while document A's is live ends A's drag
    /// through `on_cancel` — it is not dropped with its teardown unrun.
    ///
    /// One pointer, one drag: B's press means A's release was missed (the
    /// pointer is grabbed to A's window while its button is held), so this is
    /// the #189 ending — no trustworthy commit position, `on_cancel` with the
    /// last position A actually delivered.
    #[test]
    fn a_drag_armed_in_another_document_cancels_the_live_one() {
        use crate::context::push_dispatching_doc;

        let a_cancel: Rc<Cell<Option<(f32, f32)>>> = Rc::new(Cell::new(None));
        let a_end = Rc::new(Cell::new(false));
        let b_end: Rc<Cell<Option<(f32, f32)>>> = Rc::new(Cell::new(None));

        {
            let _a = push_dispatching_doc(1);
            let c = a_cancel.clone();
            let e = a_end.clone();
            Drag::absolute()
                .on_cancel(move |x, y| c.set(Some((x, y))))
                .on_end(move |_, _| e.set(true))
                .start();
            update_drag(13.0, 17.0);
        }
        {
            let _b = push_dispatching_doc(2);
            let e = b_end.clone();
            Drag::absolute()
                .on_end(move |x, y| e.set(Some((x, y))))
                .start();
        }

        assert_eq!(
            a_cancel.get(),
            Some((13.0, 17.0)),
            "A's teardown ran, at the last position A delivered"
        );
        {
            let _a = push_dispatching_doc(1);
            assert!(!Drag::is_active(), "A no longer has a drag");
            finish_drag(50.0, 50.0);
        }
        assert!(!a_end.get(), "and a superseded drag never commits");
        {
            let _b = push_dispatching_doc(2);
            assert!(Drag::is_active(), "B's drag is the live one");
            finish_drag(7.0, 9.0);
        }
        assert_eq!(b_end.get(), Some((7.0, 9.0)));
    }

    /// The same rule inside one document: a second press arming a drag while
    /// one is live (its `MouseUp` was swallowed, #189) cancels the first.
    #[test]
    fn a_second_drag_in_the_same_document_cancels_the_first() {
        let cancels = Rc::new(Cell::new(0));
        let c = cancels.clone();
        Drag::absolute()
            .on_cancel(move |_, _| c.set(c.get() + 1))
            .start();
        update_drag(3.0, 4.0);
        Drag::absolute().start();
        assert_eq!(cancels.get(), 1, "the superseded drag's on_cancel ran once");
        assert!(Drag::is_active(), "and the new drag is armed");
        Drag::cancel();
        assert_eq!(cancels.get(), 1, "the new drag's end is not the old one's");
    }

    /// A superseded drag whose arming scope is gone is dropped silently, as
    /// everywhere else: its `on_cancel` would read freed signals.
    #[test]
    fn superseding_an_abandoned_drag_does_not_run_its_cancel() {
        use crate::reactive::{Scope, Signal};

        let cancels = Rc::new(Cell::new(0));
        let scope = Scope::new();
        let c = cancels.clone();
        scope.run(|| {
            let owned = Signal::new(0);
            Drag::absolute()
                .on_cancel(move |_, _| {
                    let _ = owned.get();
                    c.set(c.get() + 1);
                })
                .start();
        });
        scope.dispose();

        Drag::absolute().start();
        assert_eq!(cancels.get(), 0);
        Drag::cancel();
    }

    /// `on_cancel` runs with the slot empty and may arm a drag of its own;
    /// the start that superseded it still wins, and the drag the callback
    /// armed is itself ended through its `on_cancel`, not dropped.
    #[test]
    fn a_superseded_drags_cancel_may_re_enter_start() {
        let inner_cancels = Rc::new(Cell::new(0));
        let saw_inactive = Rc::new(Cell::new(false));
        let ic = inner_cancels.clone();
        let saw = saw_inactive.clone();
        Drag::absolute()
            .on_cancel(move |_, _| {
                saw.set(!Drag::is_active());
                let ic = ic.clone();
                Drag::absolute()
                    .on_cancel(move |_, _| ic.set(ic.get() + 1))
                    .start();
            })
            .start();

        let outer_end = Rc::new(Cell::new(false));
        let oe = outer_end.clone();
        Drag::absolute().on_end(move |_, _| oe.set(true)).start();

        assert!(saw_inactive.get(), "on_cancel ran with no drag active");
        assert_eq!(
            inner_cancels.get(),
            1,
            "the re-armed drag was cancelled too"
        );
        finish_drag(0.0, 0.0);
        assert!(outer_end.get(), "the superseding drag is the live one");
    }

    /// A superseded drag's `on_cancel` runs under the owner of the component
    /// that armed *that* drag, not the one whose press superseded it (review
    /// of #942, F1). Otherwise state it creates belongs to the superseding
    /// component and is freed when that one unmounts.
    #[test]
    fn a_superseded_drags_cancel_runs_under_its_own_owner() {
        use crate::reactive::{Scope, Signal};

        let stash: Rc<Cell<Option<Signal<i32>>>> = Rc::new(Cell::new(None));
        let st = stash.clone();
        Drag::absolute()
            .on_cancel(move |_, _| st.set(Some(Signal::new(7))))
            .start();
        let b = Scope::new();
        b.run(|| Drag::absolute().start());
        Drag::cancel();
        b.dispose();

        let sig = stash.take().expect("on_cancel ran");
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| sig.get()));
        assert!(
            r.is_ok(),
            "A's on_cancel state must not be owned by B and freed with it"
        );
    }

    /// The same, for an owned drag: its `on_cancel` runs inside its own scope,
    /// so what it creates is freed with *that* scope.
    #[test]
    fn a_superseded_owned_drags_cancel_runs_inside_its_scope() {
        use crate::reactive::{Scope, Signal, current_owner};

        let ran_in_a = Rc::new(Cell::new(false));
        let a = Scope::new();
        let r = ran_in_a.clone();
        let a_owner = a.run(current_owner);
        a.run(|| {
            Drag::absolute()
                .on_cancel(move |_, _| {
                    let _ = Signal::new(0);
                    r.set(current_owner() == a_owner);
                })
                .start();
        });
        let b = Scope::new();
        b.run(|| Drag::absolute().start());
        assert!(ran_in_a.get(), "on_cancel ran under the arming scope");
        Drag::cancel();
        b.dispose();
        a.dispose();
    }

    /// An `on_cancel` that always arms a fresh drag cannot make `start()` loop
    /// forever (review of #942, F2): after `MAX_SUPERSEDE_PASSES` cancels the
    /// leftover drag is dropped silently and the new drag is armed.
    #[test]
    fn a_self_rearming_cancel_does_not_loop_forever() {
        thread_local! { static N: Cell<u32> = const { Cell::new(0) }; }
        fn arm() {
            Drag::absolute()
                .on_cancel(|_, _| {
                    let n = N.with(|n| {
                        n.set(n.get() + 1);
                        n.get()
                    });
                    assert!(n <= 1000, "start() looped {n} times");
                    arm();
                })
                .start();
        }
        arm();
        let armed = Rc::new(Cell::new(false));
        let a = armed.clone();
        Drag::absolute().on_end(move |_, _| a.set(true)).start();
        assert_eq!(N.with(Cell::get), MAX_SUPERSEDE_PASSES as u32);
        finish_drag(0.0, 0.0);
        assert!(armed.get(), "the superseding drag is the live one");
    }
}
