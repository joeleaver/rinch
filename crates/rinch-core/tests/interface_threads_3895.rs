//! #3895: several interface threads in one process, each with its own queue,
//! timers and wakes, one of them the main one.
//!
//! A program of its own: which thread is the main one, and the cross-thread
//! dispatcher, are the process's. The tests take turns for the same reason.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{JoinHandle, ThreadId};
use std::time::Duration;

use rinch_core::{
    HostThread, Memo, Signal, add_host_waker, claim_main_thread, dispatch_main_callback,
    drain_main_callbacks, is_main_thread, main_callbacks_pending, mark_host_thread,
    register_main_thread, run_on_main_thread, set_cross_thread_dispatcher, set_timeout,
};

static TURN: Mutex<()> = Mutex::new(());
static DISPATCHED: AtomicUsize = AtomicUsize::new(0);

/// Take this test's turn, with the desktop shell's shape of dispatcher.
fn turn() -> MutexGuard<'static, ()> {
    let guard = TURN.lock().unwrap_or_else(|e| e.into_inner());
    set_cross_thread_dispatcher(|f| {
        DISPATCHED.fetch_add(1, Ordering::SeqCst);
        rinch_core::queue_main_callback(f);
    });
    DISPATCHED.store(0, Ordering::SeqCst);
    guard
}

/// Long enough that only a hang reaches it.
const HANG: Duration = Duration::from_secs(30);

type Job = Box<dyn FnOnce() + Send>;

/// An interface thread that runs what the test hands it, one job at a time.
struct Host {
    jobs: Option<Sender<Job>>,
    thread: Option<JoinHandle<()>>,
}

impl Host {
    fn start(become_host: fn()) -> Self {
        let (jobs, rx) = mpsc::channel::<Job>();
        let thread = std::thread::spawn(move || {
            become_host();
            while let Ok(job) = rx.recv() {
                job();
            }
        });
        let host = Self {
            jobs: Some(jobs),
            thread: Some(thread),
        };
        host.run(|| ());
        host
    }

    /// Start `f` there, and answer where its result will come.
    fn begin<R: Send + 'static>(&self, f: impl FnOnce() -> R + Send + 'static) -> Receiver<R> {
        let (tx, rx) = mpsc::channel();
        self.jobs
            .as_ref()
            .unwrap()
            .send(Box::new(move || {
                let _ = tx.send(f());
            }))
            .unwrap();
        rx
    }

    fn run<R: Send + 'static>(&self, f: impl FnOnce() -> R + Send + 'static) -> R {
        self.begin(f).recv_timeout(HANG).unwrap()
    }

    fn id(&self) -> ThreadId {
        self.thread.as_ref().unwrap().thread().id()
    }

    /// End the thread, its thread-locals dropped.
    fn end(mut self) {
        self.finish();
    }

    fn finish(&mut self) {
        self.jobs = None;
        if let Some(thread) = self.thread.take() {
            thread.join().unwrap();
        }
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        self.finish();
    }
}

fn worker<R: Send + 'static>(f: impl FnOnce() -> R + Send + 'static) -> R {
    std::thread::spawn(f).join().unwrap()
}

/// Drain, sleeping between drains until woken, until `done`.
fn drain_until(woken: &Receiver<()>, mut done: impl FnMut() -> bool) {
    loop {
        drain_main_callbacks();
        if done() {
            return;
        }
        woken.recv_timeout(HANG).expect("woken for the next one");
    }
}

/// Make this thread one that wakes on `woken`.
fn waking() -> (rinch_core::HostWaker, Receiver<()>) {
    let (wake, woken) = mpsc::channel();
    (
        add_host_waker(move || {
            let _ = wake.send(());
        }),
        woken,
    )
}

#[test]
fn a_workers_closure_goes_to_the_main_thread_only() {
    let _turn = turn();
    let main = Host::start(register_main_thread);
    let other = Host::start(register_main_thread);
    let (ran, ran_on) = mpsc::channel();
    worker(move || run_on_main_thread(move || ran.send(std::thread::current().id()).unwrap()));
    assert!(!other.run(main_callbacks_pending), "not the other's");
    other.run(drain_main_callbacks);
    assert!(ran_on.try_recv().is_err(), "the other thread ran it");
    main.run(drain_main_callbacks);
    assert_eq!(ran_on.try_recv(), Ok(main.id()));
}

#[test]
fn run_on_main_thread_runs_inline_on_every_interface_thread() {
    let _turn = turn();
    let main = Host::start(register_main_thread);
    let other = Host::start(register_main_thread);
    for host in [&main, &other] {
        let ran_on = host.run(|| {
            let (ran, ran_on) = mpsc::channel();
            run_on_main_thread(move || ran.send(std::thread::current().id()).unwrap());
            ran_on.try_recv()
        });
        assert_eq!(ran_on, Ok(host.id()));
    }
}

/// Timers, signals and wakes of two threads at once, and neither waits for the
/// other: each in turn is held while the other runs.
#[test]
fn a_held_interface_thread_delays_no_other() {
    let _turn = turn();
    let hosts = [
        Host::start(register_main_thread),
        Host::start(register_main_thread),
    ];
    for (held, free) in [(0, 1), (1, 0)] {
        let (release, released) = mpsc::channel::<()>();
        // Armed on the held thread first, so it is due first too.
        let held_done = hosts[held].begin(move || {
            let (_waker, woken) = waking();
            let fired = Signal::new(false);
            set_timeout(0, move || fired.set(true));
            released.recv().unwrap();
            drain_until(&woken, || fired.get());
            std::thread::current().id()
        });
        let ticks = hosts[free].run(|| {
            let (_waker, woken) = waking();
            let (ticks, sent) = (Signal::new(0), Signal::new(0));
            fn tick(ticks: Signal<i32>) {
                ticks.update(|n| *n += 1);
                if ticks.get() < 3 {
                    set_timeout(1, move || tick(ticks));
                }
            }
            set_timeout(0, move || tick(ticks));
            std::thread::spawn(move || sent.send(7));
            drain_until(&woken, || ticks.get() == 3 && sent.get() == 7);
            ticks.get()
        });
        assert_eq!(ticks, 3);
        assert!(held_done.try_recv().is_err(), "held all the while");
        release.send(()).unwrap();
        assert_eq!(held_done.recv_timeout(HANG), Ok(hosts[held].id()));
    }
}

/// The dispatcher wakes the main thread's event loop: what is for another
/// interface thread leaves it alone, and calls that thread's waker.
#[test]
fn only_what_is_for_the_main_thread_goes_through_the_dispatcher() {
    let _turn = turn();
    let main = Host::start(register_main_thread);
    let other = Host::start(register_main_thread);
    let (home, theirs) = other.run(|| (HostThread::current(), Signal::new(0)));
    let mains = main.run(|| Signal::new(0));
    worker(move || {
        home.run(|| {});
        theirs.send(1);
    });
    other.run(|| dispatch_main_callback(Box::new(|| {})));
    assert_eq!(DISPATCHED.load(Ordering::SeqCst), 0);
    worker(move || mains.send(1));
    other.run(move || mains.send(2));
    assert_eq!(DISPATCHED.load(Ordering::SeqCst), 2);
    other.run(drain_main_callbacks);
    main.run(drain_main_callbacks);
    assert_eq!(other.run(move || theirs.get()), 1);
    assert_eq!(main.run(move || mains.get()), 2);
}

/// One wake for any number of closures between two drains, and never none.
#[test]
fn a_waker_is_called_once_between_two_drains() {
    let _turn = turn();
    let host = Host::start(register_main_thread);
    let wakes = Arc::new(AtomicUsize::new(0));
    let w = wakes.clone();
    let home = host.run(move || {
        std::mem::forget(add_host_waker(move || {
            w.fetch_add(1, Ordering::SeqCst);
        }));
        HostThread::current()
    });
    let count = || wakes.load(Ordering::SeqCst);
    assert_eq!(count(), 0, "nothing was queued");
    home.run(|| {});
    home.run(|| {});
    assert_eq!(count(), 1, "the second is folded into the first");
    // Queued while the drain runs: the drain does not run it, so it wakes.
    home.run(move || home.run(|| {}));
    host.run(drain_main_callbacks);
    assert_eq!(count(), 2, "woken for what the drain left");
    assert!(host.run(main_callbacks_pending));
    host.run(drain_main_callbacks);
    home.run(|| {});
    assert_eq!(count(), 3);
    // Woken, a host may look, find nothing for it and sleep without draining.
    host.run(drain_main_callbacks);
    host.run(|| {
        std::thread::spawn({
            let home = HostThread::current();
            move || home.call_wakers()
        })
        .join()
        .unwrap()
    });
    assert_eq!(count(), 4);
    assert!(!host.run(main_callbacks_pending));
    home.run(|| {});
    assert_eq!(count(), 5, "looking armed it again");
}

/// What names no thread and is told to all waits for the main thread to come,
/// told from an interface thread that is not it.
#[test]
fn a_change_told_to_all_reaches_the_main_thread_to_come() {
    let _turn = turn();
    static RAN: AtomicUsize = AtomicUsize::new(0);
    let ran = || RAN.load(Ordering::SeqCst);
    let teller = Host::start(mark_host_thread);
    teller.run(|| {
        HostThread::run_on_all(|| {
            RAN.fetch_add(1, Ordering::SeqCst);
        })
    });
    let main = Host::start(register_main_thread);
    main.run(drain_main_callbacks);
    assert_eq!(ran(), 1, "the main thread heard");
    teller.run(drain_main_callbacks);
    assert_eq!(ran(), 2, "and the teller, once");
    teller.run(|| {
        HostThread::run_on_others(|| {
            RAN.fetch_add(10, Ordering::SeqCst);
        })
    });
    teller.run(drain_main_callbacks);
    assert_eq!(ran(), 2, "not the one that tells");
    main.run(drain_main_callbacks);
    assert_eq!(ran(), 12);
}

#[test]
fn a_waker_added_late_hears_of_what_is_queued_and_a_dropped_one_nothing() {
    let _turn = turn();
    let host = Host::start(register_main_thread);
    let home = host.run(HostThread::current);
    home.run(|| {});
    assert!(host.run(|| waking().1.try_recv().is_ok()), "called at once");
    host.run(drain_main_callbacks);
    let (woken, kept) = host.run(|| {
        let (dropped, woken) = waking();
        let (kept, kept_woken) = waking();
        std::mem::forget(kept);
        drop(dropped);
        (woken, kept_woken)
    });
    home.run(|| {});
    assert!(woken.try_recv().is_err(), "its guard was dropped");
    assert!(kept.try_recv().is_ok(), "the other one stays");
}

/// Queued closures go with their thread, unrun; a timer it had armed and a
/// closure sent later find it gone; nothing waits, and the others go on.
#[test]
fn an_ended_thread_takes_its_closures_and_timers_with_it() {
    let _turn = turn();
    let main = Host::start(register_main_thread);
    let other = Host::start(register_main_thread);
    let (ran, any_ran) = mpsc::channel::<&str>();
    let (home, theirs) = other.run(|| (HostThread::current(), Signal::new(0)));
    let (queued, timer, late) = (ran.clone(), ran.clone(), ran);
    home.run(move || queued.send("queued").unwrap());
    other.run(move || {
        set_timeout(0, move || timer.send("timer").unwrap());
    });
    assert!(home.is_live());
    other.end();
    assert!(!home.is_live());
    worker(move || {
        home.run(move || late.send("late").unwrap());
        theirs.send(1);
    });
    main.run(|| {
        let (_waker, woken) = waking();
        let fired = Signal::new(false);
        // Due after the ended thread's, on the one timer thread.
        set_timeout(1, move || fired.set(true));
        drain_until(&woken, || fired.get());
    });
    assert_eq!(
        any_ran.recv_timeout(HANG),
        Err(mpsc::RecvTimeoutError::Disconnected),
        "every closure was dropped, none was run"
    );
}

/// The role passes on when its thread ends, and a window takes it from a
/// context that started first, which keeps what is queued for it.
#[test]
fn the_main_role_passes_on_and_can_be_claimed() {
    let _turn = turn();
    let first = Host::start(register_main_thread);
    first.end();
    let (ran, ran_on) = mpsc::channel();
    let send = |ran: &Sender<ThreadId>| {
        let ran = ran.clone();
        worker(move || run_on_main_thread(move || ran.send(std::thread::current().id()).unwrap()));
    };
    // No main thread: it waits for the next.
    send(&ran);
    let context = Host::start(register_main_thread);
    context.run(drain_main_callbacks);
    assert_eq!(ran_on.try_recv(), Ok(context.id()));

    send(&ran);
    let window = Host::start(claim_main_thread);
    send(&ran);
    window.run(drain_main_callbacks);
    assert_eq!(ran_on.try_recv(), Ok(window.id()));
    assert!(
        ran_on.try_recv().is_err(),
        "the earlier one is the context's"
    );
    context.run(drain_main_callbacks);
    assert_eq!(ran_on.try_recv(), Ok(context.id()));
    assert!(context.run(is_main_thread), "still an interface thread");
}

fn panic_text(host: &Host, f: impl FnOnce() + Send + 'static) -> String {
    let panic = host
        .run(move || std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)))
        .expect_err("it panicked");
    panic
        .downcast_ref::<String>()
        .cloned()
        .unwrap_or_else(|| panic.downcast_ref::<&str>().unwrap().to_string())
}

#[test]
fn a_signal_used_directly_on_another_interface_thread_panics() {
    let _turn = turn();
    let owner = Host::start(register_main_thread);
    let other = Host::start(register_main_thread);
    let (signal, memo) = owner.run(|| (Signal::new(1), Memo::new(|| 2)));
    // The same slots, of the other thread's own.
    let (mine, my_memo) = other.run(|| (Signal::new(10), Memo::new(|| 20)));

    for (text, method, instead) in [
        (panic_text(&other, move || signal.set(5)), "set", "send"),
        (
            panic_text(&other, move || signal.update(|n| *n = 5)),
            "update",
            "update_send",
        ),
        (
            panic_text(&other, move || signal.set_if_changed(5)),
            "set_if_changed",
            "send",
        ),
    ] {
        assert!(
            text.contains(&format!("Signal::{method}() to a signal made on another"))
                && text.contains(&format!("signal.{instead}(...)")),
            "{text}"
        );
    }
    let read = panic_text(&other, move || _ = signal.get());
    assert!(read.contains("made on another thread"), "{read}");
    let read = panic_text(&other, move || _ = memo.get());
    assert!(read.contains("made on another thread"), "{read}");

    assert_eq!(owner.run(move || signal.get()), 1, "nothing was written");
    assert_eq!(other.run(move || (mine.get(), my_memo.get())), (10, 20));
}

/// An app with one interface thread: everything, whoever queues it, runs on it
/// in the order it was queued.
#[test]
fn one_interface_thread_runs_everything_in_order() {
    let _turn = turn();
    let main = Host::start(register_main_thread);
    let (log, home) = main.run(|| (Signal::new(Vec::new()), HostThread::current()));
    worker(move || log.update_send(|l| l.push(1)));
    main.run(move || dispatch_main_callback(Box::new(move || log.update(|l| l.push(2)))));
    worker(move || run_on_main_thread(move || log.update(|l| l.push(3))));
    worker(move || home.run(move || log.update(|l| l.push(4))));
    main.run(drain_main_callbacks);
    assert_eq!(main.run(move || log.get()), [1, 2, 3, 4]);
}
