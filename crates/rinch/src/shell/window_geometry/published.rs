//! The geometry the shell publishes for each window, for an app to read
//! from any thread.

#[cfg(not(test))]
use std::sync::Mutex;

use super::WindowReading;

/// The main window's geometry as an app reads it: logical pixels.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct PublishedGeometry {
    /// Outer position; `None` on Wayland.
    pub position: Option<(f64, f64)>,
    /// Inner size.
    pub size: Option<(f64, f64)>,
    /// Whether the window is maximized.
    pub maximized: bool,
    /// The position and size it had when it was last neither maximized nor
    /// minimized: what an un-maximize returns to.
    pub normal_position: Option<(f64, f64)>,
    pub normal_size: Option<(f64, f64)>,
    /// The name of the monitor `position` is read in the scale of (the one
    /// the window is on), and the one `normal_position` was; `None` with no
    /// position or no name.
    pub monitor: Option<String>,
    pub normal_monitor: Option<String>,
}

/// Which window a published fact is of (#2416): `None` the main window,
/// `Some(doc)` another window of the runtime, by its document's key (the
/// DevTools window).
pub(crate) type WindowOf = Option<u64>;

/// Each window's published geometry, as `PUBLISHED` keeps it.
type Published = Vec<(WindowOf, PublishedGeometry)>;

/// The last geometry the shell saw for each window, kept while it is hidden.
/// A window has none until it first exists. Process-wide: the getters are
/// callable from any thread.
#[cfg(not(test))]
static PUBLISHED: Mutex<Published> = Mutex::new(Vec::new());

#[cfg(test)]
thread_local! {
    /// In the crate's unit tests the store is the test thread's own (#2767).
    /// Every runtime a test builds publishes its main window as `None`, and
    /// most such tests (a layer drag, a hide, a staged placement) take no
    /// [`published_test_guard`]: run in parallel, one test's read-modify-write
    /// of the main window's entry landed between another's publish and its
    /// read, which then saw a stale or missing geometry. libtest runs each
    /// test on a thread of its own, and no unit test reads the store from a
    /// thread it spawned. The integration tests (`tests/it/hide_show_geometry.rs`)
    /// build the crate without `cfg(test)`, so they use the process-wide store.
    static PUBLISHED: std::cell::RefCell<Published> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Run `f` on the published store.
#[cfg(not(test))]
fn with_published<R>(f: impl FnOnce(&mut Published) -> R) -> R {
    f(&mut PUBLISHED.lock().unwrap_or_else(|p| p.into_inner()))
}

#[cfg(test)]
fn with_published<R>(f: impl FnOnce(&mut Published) -> R) -> R {
    PUBLISHED.with(|p| f(&mut p.borrow_mut()))
}

/// Publish the geometry of the live window `of`, on the monitor named
/// `monitor` (winit's `current_monitor`, whose scale the window has).
pub(crate) fn publish_window(of: WindowOf, r: &WindowReading, monitor: Option<String>) {
    publish(
        of,
        read_on(published_of(of).unwrap_or_default(), r, monitor),
    );
}

/// [`read_into`], with the name of the monitor the window is on.
pub(super) fn read_on(
    g: PublishedGeometry,
    r: &WindowReading,
    monitor: Option<String>,
) -> PublishedGeometry {
    let mut g = read_into(g, r);
    if !r.minimized {
        g.monitor = monitor.filter(|_| g.position.is_some());
        if r.is_normal() {
            g.normal_monitor = g.monitor.clone();
        }
    }
    g
}

/// `g` after reading the live window.
pub(super) fn read_into(mut g: PublishedGeometry, r: &WindowReading) -> PublishedGeometry {
    // A minimized window keeps the position it had (Windows reports
    // (-32000, -32000) while minimized, which an app persisting it would
    // restore off screen); Wayland has none.
    if !r.minimized {
        g.position = r.position.map(|p| {
            let l = p.to_logical::<f64>(r.scale);
            (l.x, l.y)
        });
        if r.surface.width > 0 && r.surface.height > 0 {
            let s = r.surface.to_logical::<f64>(r.scale);
            g.size = Some((s.width, s.height));
        }
        g.maximized = r.maximized;
        if r.is_normal() {
            g.normal_position = g.position;
            g.normal_size = g.size;
        }
    }
    g
}

/// Publish the geometry a window is created with, before anything is read
/// off it: a window that first appears maximized has had no normal geometry
/// yet, and this is the one an un-maximize returns to.
/// `monitor` names the monitor the position was placed on.
pub(crate) fn publish_created(
    of: WindowOf,
    position: Option<(f64, f64)>,
    monitor: Option<String>,
    size: (f64, f64),
    maximized: bool,
) {
    publish(
        of,
        created_on(
            published_of(of).unwrap_or_default(),
            position,
            monitor,
            size,
            maximized,
        ),
    );
}

pub(super) fn created_on(
    mut g: PublishedGeometry,
    position: Option<(f64, f64)>,
    monitor: Option<String>,
    size: (f64, f64),
    maximized: bool,
) -> PublishedGeometry {
    if g.normal_size.is_none() {
        g.normal_position = position;
        g.normal_monitor = monitor.filter(|_| position.is_some());
        g.normal_size = Some(size);
    }
    g.maximized = maximized;
    g
}

#[cfg(test)]
pub(super) fn created_into(
    g: PublishedGeometry,
    position: Option<(f64, f64)>,
    size: (f64, f64),
    maximized: bool,
) -> PublishedGeometry {
    created_on(g, position, None, size, maximized)
}

/// Publish a position or size the app set while window `of` was hidden:
/// what it will come back with. Logical pixels.
pub(crate) fn publish_hidden(of: WindowOf, position: Option<(f64, f64)>, size: Option<(f64, f64)>) {
    let mut g = published_of(of).unwrap_or_default();
    if position.is_some() {
        // Set by the app (or a layer surface's margins): on no monitor
        // rinch can name.
        g.position = position;
        g.normal_position = position;
        g.monitor = None;
        g.normal_monitor = None;
    }
    if size.is_some() {
        g.size = size;
        g.normal_size = size;
    }
    publish(of, g);
}

fn publish(of: WindowOf, g: PublishedGeometry) {
    with_published(
        |published| match published.iter_mut().find(|(w, _)| *w == of) {
            Some((_, old)) => *old = g,
            None => published.push((of, g)),
        },
    );
}

/// Window `of`'s published geometry.
pub(crate) fn published_of(of: WindowOf) -> Option<PublishedGeometry> {
    with_published(|published| {
        published
            .iter()
            .find(|(w, _)| *w == of)
            .map(|(_, g)| g.clone())
    })
}

/// The window the code running now asks about: the window of the document
/// whose code it is ([`rinch_core::current_dispatching_doc`]), when that is
/// one of the windows `published` lists, and the main window otherwise —
/// outside any document, on another thread, or in the main window's
/// document.
pub(crate) fn current_window(published: impl Fn(WindowOf) -> bool) -> WindowOf {
    rinch_core::current_dispatching_doc().filter(|&doc| published(Some(doc)))
}

/// The current window's published geometry ([`current_window`]): what the
/// `current_window_*` getters answer.
pub(crate) fn published() -> Option<PublishedGeometry> {
    published_of(current_window(|of| published_of(of).is_some()))
}

/// Forget window `of`'s geometry: the window is gone.
pub(crate) fn forget(of: WindowOf) {
    with_published(|published| published.retain(|(w, _)| *w != of));
}

/// For a test that publishes: starts from nothing published on this thread.
/// The store is the test thread's own in unit tests (#2767), so no other test
/// reaches it; the guard also clears it when dropped, for a later test that
/// libtest runs on the same thread (`--test-threads=1`).
#[cfg(test)]
pub(crate) fn published_test_guard() -> PublishedTestGuard {
    with_published(Vec::clear);
    PublishedTestGuard
}

/// [`published_test_guard`]'s guard: clears the thread's store when dropped.
#[cfg(test)]
pub(crate) struct PublishedTestGuard;

#[cfg(test)]
impl Drop for PublishedTestGuard {
    fn drop(&mut self) {
        with_published(Vec::clear);
    }
}
