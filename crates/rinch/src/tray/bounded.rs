//! Work that must not hold its caller: run on a thread, waited for up to a bound (Linux).

use super::service::TrayService;

/// How long [`TrayIconBuilder::build`](super::TrayIconBuilder::build) waits on Linux for ksni to register the
/// item with the StatusNotifierWatcher before it gives up with
/// [`TrayError::CreateFailed`](super::TrayError::CreateFailed).
///
/// It covers the wait for another thread's build to finish spawning its tray
/// too: spawns go one at a time (#3586).
///
/// A healthy session registers in about 10 ms. Long enough for a watcher that
/// is merely slow (a desktop still starting up), short enough that one that
/// never answers costs the app's startup seconds rather than everything.
pub(super) const BUILD_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

/// Why [`run_bounded`] has no result.
#[derive(Debug)]
pub(super) enum BoundedError {
    /// The helper thread could not be started.
    Spawn(std::io::Error),
    /// The work panicked.
    Panicked,
    /// The work had not finished when the bound — the wait given, carried
    /// here — ran out. It goes on, detached, and hands its result to
    /// `on_late` when it does.
    TimedOut(std::time::Duration),
}
impl std::fmt::Display for BoundedError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BoundedError::Spawn(e) => write!(f, "failed to spawn tray thread: {e}"),
            BoundedError::Panicked => write!(f, "tray thread panicked"),
            BoundedError::TimedOut(wait) => write!(
                f,
                "the status notifier watcher did not answer within {:.1} s",
                wait.as_secs_f64()
            ),
        }
    }
}

/// Run `work` on a thread named `name` and wait up to `wait` for its result.
///
/// If the wait runs out, the thread is left to finish on its own and its
/// result goes to `on_late`, on that thread — never dropped unseen, whichever
/// side of the deadline it lands on: the caller and the thread settle it under
/// one lock, so a result is either returned here or handed to `on_late`,
/// exactly once.
pub(super) fn run_bounded<T: Send + 'static>(
    name: &str,
    wait: std::time::Duration,
    work: impl FnOnce() -> T + Send + 'static,
    on_late: impl FnOnce(T) + Send + 'static,
) -> Result<T, BoundedError> {
    use std::sync::{Arc, Condvar, Mutex};

    enum Slot<T> {
        Waiting,
        Done(std::thread::Result<T>),
        Abandoned,
    }

    let shared = Arc::new((Mutex::new(Slot::Waiting), Condvar::new()));
    let theirs = Arc::clone(&shared);
    std::thread::Builder::new()
        .name(name.into())
        .spawn(move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work));
            let (lock, cvar) = &*theirs;
            let mut slot = lock.lock().unwrap_or_else(|p| p.into_inner());
            if matches!(*slot, Slot::Abandoned) {
                drop(slot);
                if let Ok(value) = result {
                    on_late(value);
                }
            } else {
                *slot = Slot::Done(result);
                cvar.notify_all();
            }
        })
        .map_err(BoundedError::Spawn)?;

    let (lock, cvar) = &*shared;
    let deadline = std::time::Instant::now() + wait;
    let mut slot = lock.lock().unwrap_or_else(|p| p.into_inner());
    loop {
        if matches!(*slot, Slot::Done(_)) {
            let Slot::Done(result) = std::mem::replace(&mut *slot, Slot::Abandoned) else {
                unreachable!()
            };
            return result.map_err(|_| BoundedError::Panicked);
        }
        let now = std::time::Instant::now();
        if now >= deadline {
            *slot = Slot::Abandoned;
            return Err(BoundedError::TimedOut(wait));
        }
        slot = cvar
            .wait_timeout(slot, deadline - now)
            .unwrap_or_else(|p| p.into_inner())
            .0;
    }
}

/// Run a tray service's setup (`work`, ksni's `spawn`) on a thread of its own
/// and wait up to `wait` for it, as [`TrayIconBuilder::build`](super::TrayIconBuilder::build) does.
///
/// A setup that finishes after the wait gave up is shut down again at once:
/// the build has already failed and released the menu's callbacks, so the icon
/// it would put up could only show dead items (#1057). Each give-up leaves the
/// setup thread and its D-Bus connection waiting on the watcher until it
/// answers or goes away, which the setup cannot be told to stop doing.
pub(super) fn spawn_bounded<S, E>(
    wait: std::time::Duration,
    work: impl FnOnce() -> Result<S, E> + Send + 'static,
) -> Result<Result<S, E>, BoundedError>
where
    S: TrayService + Send + 'static,
    E: Send + 'static,
{
    run_bounded("rinch-tray", wait, work, |late| {
        if let Ok(service) = late {
            // On the setup thread, inside no runtime; its outcome is moot.
            let _ = service.shutdown();
        }
    })
}
