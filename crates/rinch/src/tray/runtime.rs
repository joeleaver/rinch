//! The tokio runtime the Linux trays' ksni services run on.

/// The worker threads of [`runtime`]. One is enough: a click that waits for
/// its token gives its worker's tasks to another thread first
/// ([`super::token`]).
const WORKERS: usize = 1;

/// The runtime every Linux tray's ksni service runs on, made on the first
/// build and kept for the life of the process (as ksni's own blocking
/// runtime was).
///
/// A multi-threaded one, for the activation token (#3115). A click on the
/// icon or on a menu item calls rinch's `Tray::activate` or the item's
/// closure, which are synchronous, on the runtime's worker; the desktop's
/// `ProvideXdgActivationToken` call may arrive just *after* the click (KDE
/// asks KWin for the token and sends the click without waiting). The click
/// waits for it up to ksni's grace period inside
/// `tokio::task::block_in_place`, which moves the worker's other tasks to a
/// new thread so the call that carries the token is read meanwhile. That
/// needs a multi-threaded runtime (it panics on a current-thread one, such as
/// the static runtime of ksni's blocking API, where the waiting click held
/// the only thread and ksni queued the token for the next click instead).
///
/// `Err` only when its threads cannot be started; a later call tries again.
pub(super) fn runtime() -> std::io::Result<&'static tokio::runtime::Runtime> {
    static RUNTIME: std::sync::OnceLock<tokio::runtime::Runtime> = std::sync::OnceLock::new();
    if let Some(runtime) = RUNTIME.get() {
        return Ok(runtime);
    }
    let built = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(WORKERS)
        .thread_name("rinch-tray-rt")
        .enable_all()
        .build()?;
    // Two first builds on two threads may race. The loser's runtime is let
    // go without waiting (a plain drop panics on a thread inside another
    // runtime, and the caller's may be).
    let mut built = Some(built);
    let runtime = RUNTIME.get_or_init(|| built.take().expect("taken once"));
    if let Some(loser) = built {
        loser.shutdown_background();
    }
    Ok(runtime)
}
