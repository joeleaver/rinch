//! Shared harness for rinch-rtc's native integration tests.
//!
//! - A stand-in for the rinch runtime, as in rinch-ws's tests: a registered
//!   main thread, and a dispatcher that parks main-thread work in a global
//!   queue for the test thread to pump. The registration, the dispatcher and
//!   the queue are process-wide, while each peer's callbacks live on the
//!   thread that made it: a test pumping beside another would run (and so
//!   lose) the other's events. So a test takes its turn: [`init`] returns a [`MainThread`] the test holds for its
//!   whole body, makes the test thread a host of its own
//!   ([`rinch_core::claim_main_thread`]), and puts back what an earlier test
//!   may have changed about new peers (the `testing` overrides).
//! - [`LitePeer`] (in `lite.rs`, shared with `examples/lite_echo.rs`): the
//!   interop target, shaped like Playweft's hosted game server.
//!
//! The programs of their own (`tests/*.rs`) include this file by `#[path]`.
#![allow(dead_code)]

use std::future::Future;
use std::pin::pin;
use std::sync::{Mutex, MutexGuard, Once, PoisonError};
use std::task::{Context, Poll, Waker};
use std::thread;
use std::time::{Duration, Instant};

use rinch_core::{HostThread, claim_main_thread, set_cross_thread_dispatcher};

pub type MainJob = Box<dyn FnOnce() + Send>;

static PUMP: Mutex<Vec<MainJob>> = Mutex::new(Vec::new());

fn dispatcher(f: MainJob) {
    PUMP.lock().unwrap().push(f);
}

/// A test's turn at the main-thread queue (see the module docs).
#[must_use = "hold it for the whole test: every test pumps the same queue"]
pub struct MainThread {
    _turn: MutexGuard<'static, ()>,
}

/// Make this thread the main thread, with an empty queue, peers bound to
/// loopback and no test hook left on, for as long as the returned turn is
/// held.
pub fn init() -> MainThread {
    static TURN: Mutex<()> = Mutex::new(());
    static SETUP: Once = Once::new();
    // A test that failed still hands the turn on.
    let turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    SETUP.call_once(|| {
        set_cross_thread_dispatcher(dispatcher);
    });
    claim_main_thread();
    reset_hooks();
    rinch_rtc::testing::set_bind_addrs(&["127.0.0.1:0"]);
    // Whatever an earlier test left queued is for peers that are gone: drop
    // it unrun, outside the lock (a drop may dispatch).
    let stale: Vec<MainJob> = PUMP.lock().unwrap().drain(..).collect();
    drop(stale);
    MainThread { _turn: turn }
}

/// Turn off every `testing` hook a test may have left on (one that failed
/// before switching its own off, say), so each test starts from the
/// defaults it had as a program of its own.
fn reset_hooks() {
    rinch_rtc::testing::clear_overrides();
    #[cfg(feature = "media")]
    {
        use rinch_rtc::testing;
        testing::prefer_h264(false);
        testing::h264_only(false);
        testing::drop_incoming_video(false);
        testing::drop_incoming_audio_every(0);
        testing::fail_video_codecs(testing::CodecFailure::None);
        testing::reset_devices();
    }
}

/// How many closures wait for the main thread.
pub fn main_queue_len() -> usize {
    PUMP.lock().unwrap().len()
}

/// Run what waits for this thread: the main thread's queue, or, on another
/// interface thread (`mark_host_thread`), its own.
pub fn drain_pump() {
    if !HostThread::current().is_main() {
        return rinch_core::drain_main_callbacks();
    }
    loop {
        let jobs: Vec<_> = PUMP.lock().unwrap().drain(..).collect();
        if jobs.is_empty() {
            return;
        }
        for job in jobs {
            job();
        }
    }
}

/// Pump until `cond` holds; false on timeout.
pub fn pump_until(mut cond: impl FnMut() -> bool, timeout: Duration) -> bool {
    let start = Instant::now();
    loop {
        drain_pump();
        if cond() {
            return true;
        }
        if start.elapsed() > timeout {
            return false;
        }
        thread::sleep(Duration::from_millis(2));
    }
}

/// Pump while polling `fut` on this (main) thread until it resolves.
pub fn drive<T>(fut: impl Future<Output = T>, timeout: Duration) -> T {
    let mut fut = pin!(fut);
    let mut cx = Context::from_waker(Waker::noop());
    let start = Instant::now();
    loop {
        drain_pump();
        if let Poll::Ready(v) = fut.as_mut().poll(&mut cx) {
            return v;
        }
        assert!(
            start.elapsed() < timeout,
            "future did not resolve in {timeout:?}"
        );
        thread::sleep(Duration::from_millis(2));
    }
}

pub const T: Duration = Duration::from_secs(15);

mod lite;
#[cfg(feature = "media")]
pub mod media;
#[allow(unused_imports)]
pub use lite::{LitePeer, LiteStats};
