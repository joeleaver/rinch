//! The outputs (monitors) connected to the desktop, and their changes
//! (issue #2414).
//!
//! [`outputs`] lists them, each with the platform's name for it, its place
//! and size on the desktop in logical pixels, and its scale. It is
//! **reactive**: it reads a signal, so a `{|| …}` expression, a [`Memo`] or an
//! [`Effect`] that calls it runs again when an output is connected or
//! disconnected, or one's position, size or scale changes. That is how an app
//! keeps one surface per monitor, or a window on a monitor, with no polling of
//! its own. `output_changes` says what changed between two lists, and
//! `output_tracking` whether this platform follows changes at all.
//!
//! ```ignore
//! use rinch::prelude::*;
//!
//! #[component]
//! fn monitors() -> NodeHandle {
//!     rsx! {
//!         ul {
//!             for output in outputs() {
//!                 // Keyed by every field, so a changed output's row is rebuilt.
//!                 li {
//!                     key: format!("{output:?}"),
//!                     {format!("{:?}: {:?} at {:?}, scale {}",
//!                         output.name, output.size, output.position, output.scale)}
//!                 }
//!             }
//!         }
//!     }
//! }
//! ```
//!
//! # A window per output
//!
//! A keyed `for` renders a row again when its *item* changes, not only its
//! key. A row whose item is the whole [`Output`](crate::outputs::Output) is built again at every
//! move, resize or rescale of that output, so a `Window` in it closes and a
//! new one opens (#2705). Iterate [`output_ids`](crate::outputs::output_ids) instead, which stays equal
//! while the same outputs are connected, and read the rest of the output
//! inside the row with [`output`](crate::outputs::output): the window then lives until its output is
//! unplugged. [`output`](crate::outputs::output) is `None` for one run as the output goes, before the
//! row does, so never unwrap it there.
//!
//! ```ignore
//! for id in output_ids() {
//!     Window {
//!         key: id,
//!         wayland_layer: Some(LayerSurface { output_id: Some(id), ..Default::default() }),
//!         PanelBar { output_id: id } // reads `output(output_id)`, never unwrapped
//!     }
//! }
//! ```
//!
//! To act on each change (open a panel on a new monitor, close the one whose
//! monitor went away), keep the last list and compare:
//!
//! ```ignore
//! let mut last: Vec<Output> = Vec::new();
//! Effect::new(move || {
//!     let now = outputs();
//!     for change in output_changes(&last, &now) {
//!         match change {
//!             OutputChange::Added(o) => { /* … */ }
//!             OutputChange::Removed(o) => { /* … */ }
//!             OutputChange::Changed { before, after } => { /* … */ }
//!             _ => {}
//!         }
//!     }
//!     last = now;
//! });
//! ```
//!
//! # Units
//!
//! The units rinch positions windows in ([`WindowProps::x`]/`y`,
//! [`current_window_position`]): logical pixels, where a monitor's logical
//! rectangle is its desktop rectangle over its own scale.
//!
//! - **X11, Windows**: the monitor's desktop rectangle in physical pixels
//!   (RandR's CRTC, `rcMonitor`), divided by its scale. On a desktop whose
//!   monitors have different scales, neighbours' logical rectangles can
//!   overlap or leave a gap; that is the space a logical window position is
//!   read in, monitor by monitor.
//! - **macOS**: points (`CGDisplayBounds`), the unit AppKit positions windows
//!   in; the scale is the backing scale (`2.0` on a Retina display).
//! - **Wayland**: the compositor's logical layout (`xdg_output`'s logical
//!   position and size). Outputs in it need not be contiguous: under KWin,
//!   giving one output scale 1.5 shrank its logical size and left its
//!   neighbour where it was, with a gap between them. So read each output's
//!   own position rather than assume where it is from the others. The scale is the
//!   output's mode over its logical size, to the nearest 1/120 (the unit of the
//!   fractional-scale protocol), so `1.25` and `1.5` come out as they are set.
//!   A layer-shell window's position ([`WindowProps::output`]) is relative to
//!   its output's top-left.
//!
//! # Where the list comes from
//!
//! The desktop shell lists the outputs when its event loop starts (before
//! the window is created, so the first render sees them), and again at every
//! change it hears of. `output_tracking` says which:
//!
//! - **Wayland, X11**: `OutputTracking::Live`. Each `wl_output` advertised,
//!   withdrawn or changed (`wl_output.done`); each RandR screen change and
//!   each `Xft.dpi` change (X11 has one scale for all its monitors).
//! - **Windows, macOS**: `OutputTracking::Snapshot`. Listed at start-up;
//!   changes are not followed yet (winit reports none there; issue #2414).
//! - Anywhere no desktop event loop runs (before `App::run`, a native embed
//!   host, the web, Android): `OutputTracking::NotListed`, and the list is
//!   empty.
//!
//! The getters are for the UI thread (they read signals, which belong to the
//! thread): read on another thread they answer that thread's empty list and
//! `NotListed`, and say so once per thread in a `tracing` warning.
//!
//! [`Memo`]: rinch_core::Memo
//! [`Effect`]: rinch_core::Effect
//! [`WindowProps::x`]: rinch_core::element::WindowProps::x
//! [`WindowProps::output`]: rinch_core::element::WindowProps::output
//! [`current_window_position`]: crate::windows::current_window_position

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

pub use rinch_core::element::OutputId;
use rinch_core::{Memo, Signal};

/// An output (monitor) connected to the desktop. See the [module
/// docs](self) for the units.
///
/// An app's own tests build outputs with [`OutputId::from_raw`] for the id,
/// to drive a component that takes an output list:
///
/// ```
/// use rinch::outputs::{Output, OutputChange, OutputId, output_changes};
/// let output = |id, name: Option<&str>, scale| Output {
///     id: OutputId::from_raw(id),
///     name: name.map(str::to_owned),
///     position: (0.0, 0.0),
///     size: (1920.0, 1080.0),
///     scale,
/// };
/// // Two unnamed outputs; the first is rescaled, the second unplugged.
/// let before = [output(1, None, 1.0), output(2, None, 1.0)];
/// let after = [output(1, None, 2.0)];
/// assert_eq!(
///     output_changes(&before, &after),
///     vec![
///         OutputChange::Removed(before[1].clone()),
///         OutputChange::Changed { before: before[0].clone(), after: after[0].clone() },
///     ]
/// );
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct Output {
    /// Its identity while it is connected: every output has one, named or
    /// not, and no two connected outputs share one ([`OutputId`]). The key
    /// for a window per output, and, through
    /// [`LayerSurface::output_id`], how a layer surface goes on an output
    /// that has no [`name`](Self::name). It means nothing across runs; the
    /// name is what to remember between sessions.
    ///
    /// [`LayerSurface::output_id`]: rinch_core::element::LayerSurface::output_id
    pub id: OutputId,
    /// The platform's name for it: the connector on Wayland and X11 (`DP-1`,
    /// `eDP-1`, `HDMI-A-1`), the device on Windows (`\\.\DISPLAY1`),
    /// `Monitor #<model number>` on macOS (not unique for two of one model).
    /// Exactly the string [`WindowProps::monitor`] and, on Wayland,
    /// [`WindowProps::output`] and `set_current_window_output` accept, so it
    /// is how an app puts a window on this output. `None` where the platform
    /// names none (a Wayland compositor with `wl_output` older than version 4):
    /// key by [`id`](Self::id), which every output has, not by the name.
    ///
    /// [`WindowProps::monitor`]: rinch_core::element::WindowProps::monitor
    /// [`WindowProps::output`]: rinch_core::element::WindowProps::output
    pub name: Option<String>,
    /// Top-left on the desktop, logical pixels.
    pub position: (f64, f64),
    /// Width and height, logical pixels (a rotated output's are rotated).
    pub size: (f64, f64),
    /// Physical pixels per logical pixel on this output: `1.0`, `2.0`, or a
    /// fractional scale such as `1.5`.
    pub scale: f64,
}

/// Whether [`outputs`] follows the outputs' changes here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum OutputTracking {
    /// Nothing lists outputs here: no desktop event loop has started on this
    /// thread (before `App::run`, a native embed host, the web, Android).
    /// [`outputs`] is empty.
    NotListed,
    /// Listed when the event loop started; later changes are not followed
    /// (Windows and macOS: winit reports no monitor change there, issue
    /// #2414). The list stays as it was at start-up.
    Snapshot,
    /// Every change is published as it happens (Wayland, X11).
    Live,
}

/// One difference between two output lists ([`output_changes`]).
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum OutputChange {
    /// An output in the new list only: connected (or enabled).
    Added(Output),
    /// An output in the old list only: disconnected (or disabled).
    Removed(Output),
    /// The same output in both, with another position, size or scale.
    Changed {
        /// As it was.
        before: Output,
        /// As it is now.
        after: Output,
    },
}

/// The connected outputs, in the platform's order. Reactive: a reader re-runs
/// when the list changes (see the [module docs](self)). Empty until the
/// desktop shell lists them.
pub fn outputs() -> Vec<Output> {
    signals().list.get()
}

/// The [ids](Output::id) of the connected outputs, in the platform's order.
/// Reactive, and **equal while the same outputs are connected**: an output
/// moved, resized or rescaled leaves it as it was, and wakes no reader of it
/// (it is a memo over the list), so a reader runs again only when an output
/// comes or goes or the order changes.
///
/// It is what a keyed `for` of one window per output iterates (#2705). A `for`
/// renders a row again when its item changes, so a row whose item is the
/// whole [`Output`] closes its window and opens a new one at every move or
/// rescale; a row whose item is the id keeps its window until the output goes.
/// Read the rest of the output inside the row, reactively, with [`output`]:
///
/// ```ignore
/// for id in output_ids() {
///     Window {
///         key: id,
///         wayland_layer: Some(LayerSurface { output_id: Some(id), ..Default::default() }),
///         // `None` for one run when the output goes, before the row does.
///         div { {move || output(id).map(|o| format!("scale {}", o.scale)).unwrap_or_default()} }
///     }
/// }
/// ```
pub fn output_ids() -> Vec<OutputId> {
    signals().ids.get()
}

/// The connected output whose [id](Output::id) is `id`, as it is now, or
/// `None` once it is gone. Reactive, and only to this output: a reader runs
/// again when its record changes (moved, resized, rescaled, renamed), when it
/// appears and when it goes, and not when another output changes or comes
/// (#2837; a memo per id over the list). With [`output_ids`], how a window
/// per output follows its output's position, size and scale without being
/// made again.
///
/// **Never unwrap it in a row of `for id in output_ids()`.** When the output
/// is unplugged, the row's readers of `output(id)` run once more, with `None`,
/// before the `for` removes the row: both wake on the same change, and the
/// row's effects run first. Show nothing then, or keep the last value:
///
/// ```ignore
/// #[component]
/// fn PanelBar(output_id: OutputId) -> NodeHandle {
///     rsx! {
///         div {
///             {move || match output(output_id) {
///                 Some(o) => format!("{} x {} at scale {}", o.size.0, o.size.1, o.scale),
///                 // The output is gone; the row goes in the same turn.
///                 None => String::new(),
///             }}
///         }
///     }
/// }
/// ```
pub fn output(id: OutputId) -> Option<Output> {
    by_id(id).get()
}

thread_local! {
    /// One memo per id [`output`] was asked for, made on first use and kept
    /// for the thread's life: a reader holds the memo it read, so one made
    /// again would never wake it. A memo nobody reads is only marked stale
    /// at a change (push-dirty, pull-value), so an id that went costs next
    /// to nothing.
    static BY_ID: RefCell<HashMap<OutputId, Memo<Option<Output>>>> = RefCell::default();
}

/// The memo of the output whose id is `id` ([`output`]): equal while that
/// output's record is, so a change to another output wakes no reader of it.
fn by_id(id: OutputId) -> Memo<Option<Output>> {
    if let Some(m) = BY_ID.with(|m| m.borrow().get(&id).copied()) {
        return m;
    }
    let list = signals().list;
    let m = rinch_core::unowned(|| {
        Memo::new(move || list.with(|l| l.iter().find(|o| o.id == id).cloned()))
    });
    BY_ID.with(|c| c.borrow_mut().insert(id, m));
    m
}

/// Whether [`outputs`] follows changes on this platform. Reactive: it turns
/// from [`OutputTracking::NotListed`] to what the platform does when the
/// event loop starts.
pub fn output_tracking() -> OutputTracking {
    signals().tracking.get()
}

/// What changed from `before` to `after`: first each output removed (in
/// `before`'s order), then each one added or changed (in `after`'s order).
/// Equal lists give none.
///
/// Outputs are the same output when they have the same [`id`](Output::id)
/// (#2658) and their names do not disagree: equal, or either unnamed. An
/// id is the platform's number for the output, and on X11 it is a RandR CRTC
/// from a fixed pool, which a dock or a display-profile change can hand to
/// another monitor in one RandR event; an id kept under another name is then
/// another output (`eDP-1` removed, `DP-1` added), not `eDP-1` changed into
/// `DP-1`.
pub fn output_changes(before: &[Output], after: &[Output]) -> Vec<OutputChange> {
    // For each output of `after`, the index of its partner in `before`.
    let mut taken = vec![false; before.len()];
    let partners: Vec<Option<usize>> = after
        .iter()
        .map(|now| {
            let found = (0..before.len()).find(|&i| !taken[i] && same_output(&before[i], now));
            if let Some(i) = found {
                taken[i] = true;
            }
            found
        })
        .collect();
    let mut changes: Vec<OutputChange> = before
        .iter()
        .zip(&taken)
        .filter(|(_, taken)| !**taken)
        .map(|(o, _)| OutputChange::Removed(o.clone()))
        .collect();
    for (now, partner) in after.iter().zip(partners) {
        match partner {
            None => changes.push(OutputChange::Added(now.clone())),
            Some(i) if before[i] != *now => changes.push(OutputChange::Changed {
                before: before[i].clone(),
                after: now.clone(),
            }),
            Some(_) => {}
        }
    }
    changes
}

/// Whether `a` and `b` are one output ([`output_changes`]): the same id, and
/// names that do not disagree.
fn same_output(a: &Output, b: &Output) -> bool {
    a.id == b.id
        && match (&a.name, &b.name) {
            (Some(x), Some(y)) => x == y,
            _ => true,
        }
}

#[derive(Clone, Copy)]
struct OutputSignals {
    list: Signal<Vec<Output>>,
    /// The list's ids: a memo, so a move or rescale wakes no reader of them.
    ids: rinch_core::Memo<Vec<OutputId>>,
    tracking: Signal<OutputTracking>,
}

thread_local! {
    static SIGNALS: Cell<Option<OutputSignals>> = const { Cell::new(None) };
}

/// The thread's output signals, made on first use. They belong to no scope
/// (`unowned`): they live as long as the thread, whichever component first
/// asked.
fn signals() -> OutputSignals {
    if let Some(s) = SIGNALS.with(Cell::get) {
        return s;
    }
    if !rinch_core::is_main_thread() {
        tracing::warn!(
            "rinch::outputs was read off the UI thread: the output list belongs to the UI \
             thread, so this thread sees an empty one"
        );
    }
    let s = rinch_core::unowned(|| {
        let list = Signal::new(Vec::<Output>::new());
        OutputSignals {
            list,
            ids: rinch_core::Memo::new(move || list.with(|l| l.iter().map(|o| o.id).collect())),
            tracking: Signal::new(OutputTracking::NotListed),
        }
    });
    SIGNALS.with(|c| c.set(Some(s)));
    s
}

/// Publish the outputs the shell read, and whether it follows them, as one
/// batch: a reader of both runs once. Equal values wake nothing.
pub(crate) fn publish(list: Vec<Output>, tracking: OutputTracking) {
    let s = signals();
    rinch_core::batch(|| {
        s.list.set_if_changed(list);
        s.tracking.set_if_changed(tracking);
    });
}

/// Forget what was published on this thread: an empty list and
/// [`OutputTracking::NotListed`], as before anything was, in one batch. For
/// `rinch::testing` when the last `TestApp` on the thread goes (#2836), so
/// the next one starts with no outputs; the shell, one event loop per thread
/// for the thread's life, never does this. Called with no reader left to
/// run: the going app's documents are disposed first, and no other app lives
/// on the thread. Nothing when no output signal was ever made here.
#[cfg(all(feature = "testing", feature = "windowing"))]
pub(crate) fn unpublish() {
    let Some(s) = SIGNALS.try_with(Cell::get).ok().flatten() else {
        return;
    };
    rinch_core::batch(|| {
        s.list.set_if_changed(Vec::new());
        s.tracking.set_if_changed(OutputTracking::NotListed);
    });
}

#[cfg(test)]
mod tests;
