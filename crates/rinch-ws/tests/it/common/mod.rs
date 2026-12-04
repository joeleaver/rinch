//! Shared harness for the native integration tests.
//!
//! Outside a running rinch app there is no cross-thread dispatcher, so these tests
//! stand one up: a main thread is registered and a dispatcher parks main-thread
//! work in a global queue, which the test thread pumps — the role the winit event
//! loop plays in the real app.
//!
//! The registration, the dispatcher and the queue are process-wide, and the
//! worker queues each event for no thread in particular, while a connection's
//! callbacks live in the table of the thread that made it: a test pumping beside
//! another could run the other's events, which then find no callback. So a test
//! that pumps takes its turn: [`init`] returns a [`MainThread`] the test holds
//! for its whole body, and makes the test thread a host of its own
//! ([`rinch_core::mark_host_thread`]), the main thread it was when each test
//! file was a program of its own. A test whose connections deliver nothing it
//! waits for (the drop tests) needs only [`setup`].
#![allow(dead_code)]

use std::net::TcpListener;
use std::sync::{Mutex, MutexGuard, Once, OnceLock, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use rinch_core::{mark_host_thread, register_main_thread, set_cross_thread_dispatcher};
use tungstenite::Message;

pub type MainJob = Box<dyn FnOnce() + Send>;

/// Queue of closures dispatched to the "main" (test) thread by the rinch runtime
/// stand-in. Drained by [`drain_pump`].
pub static PUMP: OnceLock<Mutex<Vec<MainJob>>> = OnceLock::new();

/// The cross-thread dispatcher installed into rinch-core: park work for the main
/// thread. Must be a plain `fn` (no captures), hence the global queue.
pub fn dispatcher(f: MainJob) {
    PUMP.get()
        .expect("pump initialized")
        .lock()
        .unwrap()
        .push(f);
}

/// Install the runtime stand-in, once per process: the queue, a registered main
/// thread (so the worker's `run_on_main_thread` dispatches its events rather
/// than running them on the worker) and the queueing dispatcher.
pub fn setup() {
    static SETUP: Once = Once::new();
    SETUP.call_once(|| {
        PUMP.set(Mutex::new(Vec::new())).ok();
        register_main_thread();
        set_cross_thread_dispatcher(dispatcher);
    });
}

/// A test's turn at the main-thread queue (see the module docs).
#[must_use = "hold it for the whole test: every test pumps the same queue"]
pub struct MainThread {
    _turn: MutexGuard<'static, ()>,
}

/// Make this test thread the main thread, with an empty queue, for as long as
/// the returned turn is held.
pub fn init() -> MainThread {
    static TURN: Mutex<()> = Mutex::new(());
    // A test that failed still hands the turn on.
    let turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    setup();
    mark_host_thread();
    // What an earlier test's connections queued after it ended is for handles
    // that are gone: drop it unrun, as a program of its own started with
    // nothing queued. Dropped outside the queue's lock: a capture's drop may
    // dispatch.
    let stale: Vec<MainJob> = PUMP.get().unwrap().lock().unwrap().drain(..).collect();
    drop(stale);
    MainThread { _turn: turn }
}

pub fn drain_pump() {
    let jobs: Vec<_> = PUMP
        .get()
        .expect("pump initialized")
        .lock()
        .unwrap()
        .drain(..)
        .collect();
    for job in jobs {
        job();
    }
}

/// Pump the main-thread queue until `cond` holds or `timeout` elapses.
pub fn pump_until(mut cond: impl FnMut() -> bool, timeout: Duration) -> bool {
    let start = Instant::now();
    loop {
        drain_pump();
        if cond() {
            return true;
        }
        if start.elapsed() >= timeout {
            drain_pump();
            return cond();
        }
        thread::sleep(Duration::from_millis(5));
    }
}

/// Spawn a WebSocket echo server on an ephemeral port; returns its `ws://` URL.
pub fn spawn_echo_server() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let addr = listener.local_addr().expect("local_addr");
    thread::spawn(move || {
        let Ok((stream, _)) = listener.accept() else {
            return;
        };
        let mut ws = match tungstenite::accept(stream) {
            Ok(ws) => ws,
            Err(_) => return,
        };
        loop {
            match ws.read() {
                Ok(Message::Text(t)) => {
                    if ws.send(Message::Text(t)).is_err() {
                        break;
                    }
                }
                Ok(Message::Binary(b)) => {
                    if ws.send(Message::Binary(b)).is_err() {
                        break;
                    }
                }
                Ok(Message::Close(_)) => {
                    let _ = ws.close(None);
                    break;
                }
                Ok(_) => {}
                Err(_) => break,
            }
        }
    });
    format!("ws://{addr}/")
}
