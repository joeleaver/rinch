//! Shutting a running ksni service down, for a bounded time (Linux).

use super::item::RinchKsniTray;

/// The running Linux tray service, as [`TrayIcon`](super::TrayIcon) needs it: something to shut
/// down. A trait rather than the ksni handle itself only so the drop order can
/// be pinned without a D-Bus session.
pub(super) trait TrayService {
    /// Ask the service to stop, and wait up to [`SHUTDOWN_WAIT`] for it to
    /// close its D-Bus connection — the moment the StatusNotifierWatcher drops
    /// the item and the panel removes the icon.
    fn shutdown(&self) -> Shutdown;
}

/// What [`TrayService::shutdown`] saw.
pub(super) enum Shutdown {
    /// The connection closed within the bound: the icon is gone.
    Closed,
    /// It had not closed when the bound ran out. The receiver hears (or
    /// disconnects) once it has.
    Pending(std::sync::mpsc::Receiver<()>),
}

/// How long dropping a Linux tray waits for ksni to close its connection.
///
/// A healthy session answers in about 10 ms. The bound exists because ksni's
/// loop reads the shutdown request only between D-Bus calls, and a call to a
/// watcher that never replies has no timeout (zbus's default), so an unbounded
/// wait froze the dropping thread — the main thread, on quit or on a tray
/// rebuild — for good.
pub(super) const SHUTDOWN_WAIT: std::time::Duration = std::time::Duration::from_secs(1);
/// A running ksni service and the runtime it runs on ([`super::runtime`]).
#[derive(Clone)]
pub(super) struct KsniService {
    pub(super) handle: ksni::Handle<RinchKsniTray>,
    pub(super) runtime: &'static tokio::runtime::Runtime,
}

impl KsniService {
    /// Apply `f` to the tray and wait until the service has emitted its
    /// change signals. Blocks the calling thread, which must be inside no
    /// runtime: the update thread's.
    pub(super) fn update(&self, f: impl FnOnce(&mut RinchKsniTray)) {
        self.runtime.block_on(self.handle.update(f));
    }
}

impl TrayService for KsniService {
    fn shutdown(&self) -> Shutdown {
        // Sending the request never blocks. Waiting for it does: it is a
        // `block_on` on the tray's runtime, which panics when the calling
        // thread is already inside a tokio runtime — and an app may well have
        // entered one on its main thread. So the wait runs on a thread of its
        // own, which is inside no runtime whatever the caller is, and is left
        // detached if it outlasts the bound: it ends when ksni's loop does.
        let awaiter = self.handle.shutdown();
        let runtime = self.runtime;
        let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
        let spawned = std::thread::Builder::new()
            .name("rinch-tray-shutdown".into())
            .spawn(move || {
                runtime.block_on(awaiter);
                let _ = done_tx.send(());
            });
        if spawned.is_err() {
            // No helper, so nothing will ever report back. The request is sent;
            // do not hold the callbacks hostage to a report that cannot come.
            return Shutdown::Closed;
        }
        match done_rx.recv_timeout(SHUTDOWN_WAIT) {
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => Shutdown::Pending(done_rx),
            // Answered, or the helper ended without answering (it panicked):
            // either way nothing is left to wait for.
            _ => Shutdown::Closed,
        }
    }
}
thread_local! {
    /// Menu registrations of dropped trays whose service had not closed its
    /// connection within [`SHUTDOWN_WAIT`], with the channel that reports when
    /// it has. Thread-local because a `MenuRegistration` must be released on
    /// the thread that built it.
    pub(super) static PARKED: std::cell::RefCell<
        Vec<(std::sync::mpsc::Receiver<()>, Vec<crate::menu::MenuRegistration>)>,
    > = const { std::cell::RefCell::new(Vec::new()) };
}

/// Keep the callbacks of `registration` registered until `closed` reports (or
/// disconnects), instead of releasing them under an icon that may still be on
/// the panel. Released by the next [`release_closed_parked`] after that.
///
/// Keeping them is the choice between two bad outcomes of a hung watcher: kept,
/// an icon that might still be shown keeps working items, and the cost is the
/// entries' memory until the service finishes; released, it could show items
/// that silently do nothing — the #377 symptom this type exists to prevent.
/// During thread teardown the list is gone and the registration is simply
/// dropped, which then reclaims what it still can.
pub(super) fn park_until_closed(
    closed: std::sync::mpsc::Receiver<()>,
    registration: Vec<crate::menu::MenuRegistration>,
) {
    let mut entry = Some((closed, registration));
    let _ = PARKED.try_with(|parked| {
        if let Ok(mut parked) = parked.try_borrow_mut() {
            parked.push(entry.take().expect("taken once"));
        }
    });
    drop(entry);
}

/// Release every parked registration whose service has closed by now. Called
/// on each tray build and drop on the thread.
pub(super) fn release_closed_parked() {
    use std::sync::mpsc::TryRecvError;
    let done = PARKED
        .try_with(|parked| {
            let Ok(mut parked) = parked.try_borrow_mut() else {
                return Vec::new();
            };
            let (done, still): (Vec<_>, Vec<_>) = parked
                .drain(..)
                .partition(|(rx, _)| !matches!(rx.try_recv(), Err(TryRecvError::Empty)));
            *parked = still;
            done
        })
        .unwrap_or_default();
    // Released outside the borrow: a registration's drop drops user closures.
    drop(done);
}
