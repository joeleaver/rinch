//! Tasks and timers in a `rinch::worker` handler on the desktop (issue #3908).
//! Runs as `worker_1772.rs` does, on the program's one UI thread.

use std::cell::{Cell, RefCell};
use std::future::Future;
use std::pin::pin;
use std::rc::Rc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::task::{Context, Waker};
use std::thread::ThreadId;
use std::time::{Duration, Instant};

use crate::ui_thread::on_ui_thread;
use rinch::worker::{Replies, Worker, WorkerEvent};
use rinch_core::reactive::drain_main_callbacks;
use rinch_core::{
    clear_interval, run_on_main_thread, set_interval, set_timeout, sleep, spawn_local,
};

const LIMIT: Duration = Duration::from_secs(10);

/// Start `handler`, send it `messages`, and drain this thread's queue until
/// `done` holds of the events that came.
fn events_until(
    handler: fn(String, &Replies<String>),
    messages: &[&str],
    done: impl Fn(&[WorkerEvent<String>]) -> bool,
) -> (Worker<String, String>, Vec<WorkerEvent<String>>) {
    let worker = Worker::spawn(handler);
    let got: Rc<RefCell<Vec<WorkerEvent<String>>>> = Rc::default();
    let g = got.clone();
    worker.on_event(move |e| g.borrow_mut().push(e));
    for m in messages {
        worker.send((*m).into());
    }
    let start = Instant::now();
    while !done(&got.borrow()) {
        assert!(start.elapsed() < LIMIT, "timed out with {:?}", got.borrow());
        drain_main_callbacks();
        std::thread::sleep(Duration::from_millis(1));
    }
    let events = got.borrow().clone();
    (worker, events)
}

fn msg(s: &str) -> WorkerEvent<String> {
    WorkerEvent::Message(s.into())
}

/// A woken task runs before the next message; `sleep` and an interval then wake
/// the worker with no message to do it.
#[test]
fn a_handlers_tasks_and_timers_run_in_a_web_workers_order() {
    fn handler(text: String, replies: &Replies<String>) {
        let r = replies.clone();
        if text == "first" {
            spawn_local(async move { r.send("task".into()) });
            return replies.send(text);
        }
        replies.send(text);
        spawn_local(async move {
            sleep(Duration::from_millis(5)).await;
            r.send("slept".into());
            let (left, tick) = (Cell::new(2), Rc::new(Cell::new(None)));
            let t = tick.clone();
            tick.set(Some(set_interval(1, move || {
                r.send("tick".into());
                left.set(left.get() - 1);
                if left.get() == 0 {
                    clear_interval(t.get().unwrap());
                    let r = r.clone();
                    set_timeout(5, move || r.send("end".into()));
                }
            })));
        });
    }
    on_ui_thread(|| {
        let (_worker, got) = events_until(handler, &["first", "second"], |e| {
            e.last() == Some(&msg("end"))
        });
        let want = ["first", "task", "second", "slept", "tick", "tick", "end"];
        assert_eq!(got, want.map(msg));
    });
}

/// `run_on_main_thread` in a handler, a task and a timer runs on the interface
/// thread that made the worker: the main one, and one beside it.
#[test]
fn run_on_main_thread_goes_to_the_thread_that_made_the_worker() {
    fn handler(_: String, replies: &Replies<String>) {
        fn say(replies: &Replies<String>, tx: &Sender<ThreadId>) {
            let (r, tx) = (replies.clone(), tx.clone());
            run_on_main_thread(move || tx.send(std::thread::current().id()).unwrap());
            // Queued behind it, for the same thread.
            r.send("ran".into());
        }
        let tx = ANSWERS.lock().unwrap().clone().unwrap();
        say(replies, &tx);
        let (r, t) = (replies.clone(), tx.clone());
        spawn_local(async move { say(&r, &t) });
        let r = replies.clone();
        set_timeout(1, move || say(&r, &tx));
    }
    static ANSWERS: Mutex<Option<Sender<ThreadId>>> = Mutex::new(None);

    fn check() {
        let (tx, rx) = channel();
        *ANSWERS.lock().unwrap() = Some(tx);
        let (_worker, _) = events_until(handler, &["go"], |e| e.len() == 3);
        let ran_on: Vec<ThreadId> = rx.try_iter().collect();
        assert_eq!(ran_on, [std::thread::current().id(); 3]);
    }
    on_ui_thread(|| {
        check();
        // The UI thread, the main one, drains nothing meanwhile.
        std::thread::spawn(|| {
            rinch_core::mark_host_thread();
            check();
        })
        .join()
        .unwrap();
    });
}

/// A timer gets its turn while messages keep coming, and messages theirs while a
/// timer is always due.
#[test]
fn neither_messages_nor_timers_starve_the_other() {
    thread_local! {
        static ARMED: Cell<bool> = const { Cell::new(false) };
    }
    fn handler(text: String, replies: &Replies<String>) {
        if !ARMED.replace(true) {
            let r = replies.clone();
            // Longer than its period: another tick is due as each one ends.
            set_interval(1, move || {
                let start = Instant::now();
                while start.elapsed() < Duration::from_millis(2) {}
                r.send("tick".into());
            });
        }
        replies.send(text);
    }
    on_ui_thread(|| {
        let worker = Rc::new(Worker::<String, String>::spawn(handler));
        let (ticks, handled) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
        let (t, h, w) = (ticks.clone(), handled.clone(), Rc::downgrade(&worker));
        worker.on_event(move |event| {
            let of = if event == msg("tick") { &t } else { &h };
            of.set(of.get() + 1);
            // Another for each one handled: the queue never runs dry.
            if event == msg("message")
                && let Some(w) = w.upgrade()
            {
                w.send("message".into());
            }
        });
        for _ in 0..200 {
            worker.send("message".into());
        }
        let start = Instant::now();
        while ticks.get() < 5 || handled.get() < 1000 {
            assert!(
                start.elapsed() < LIMIT,
                "{} ticks, {} messages",
                ticks.get(),
                handled.get()
            );
            drain_main_callbacks();
        }
    });
}

static DROPS: Mutex<Option<Sender<Option<String>>>> = Mutex::new(None);
static FIRED: AtomicBool = AtomicBool::new(false);

/// Says on which thread it was dropped.
struct Guard(Sender<Option<String>>);
impl Drop for Guard {
    fn drop(&mut self) {
        // A drop may still use the worker's own tables.
        spawn_local(async { FIRED.store(true, Ordering::SeqCst) }).abort();
        let _ = self
            .0
            .send(std::thread::current().name().map(str::to_string));
    }
}

/// Leaves a timer, a sleeping task and one that never wakes behind; then panics
/// in a timer when told to.
fn leaves_work(text: String, replies: &Replies<String>) {
    let tx = DROPS.lock().unwrap().clone().unwrap();
    let hour = Duration::from_secs(3600);
    let guard = Guard(tx.clone());
    set_timeout(3_600_000, move || {
        let _guard = guard;
        FIRED.store(true, Ordering::SeqCst);
    });
    let guard = Guard(tx.clone());
    spawn_local(async move {
        let _guard = guard;
        sleep(hour).await;
        FIRED.store(true, Ordering::SeqCst);
    });
    let guard = Guard(tx);
    spawn_local(async move {
        let _guard = guard;
        std::future::pending::<()>().await;
    });
    if text == "panic" {
        set_timeout(1, || panic!("a timer gave up"));
    } else {
        replies.send("ready".into());
    }
}

/// Every guard was dropped on one worker's thread, and none of their work ran.
fn all_dropped(drops: &Receiver<Option<String>>) {
    let on: Vec<String> = (0..3)
        .map(|_| drops.recv_timeout(LIMIT).expect("dropped").unwrap())
        .collect();
    assert!(on[0].starts_with("rinch-worker-"), "{on:?}");
    assert!(on.iter().all(|name| *name == on[0]), "{on:?}");
    assert!(!FIRED.load(Ordering::SeqCst));
}

#[test]
fn ending_a_worker_drops_its_tasks_and_timers_on_its_thread() {
    on_ui_thread(|| {
        let (tx, drops) = channel();
        *DROPS.lock().unwrap() = Some(tx);

        let (worker, _) = events_until(leaves_work, &["go"], |e| !e.is_empty());
        worker.terminate();
        all_dropped(&drops);

        let (worker, _) = events_until(leaves_work, &["go"], |e| !e.is_empty());
        drop(worker);
        all_dropped(&drops);

        let (worker, got) = events_until(leaves_work, &["panic"], |e| !e.is_empty());
        assert!(
            matches!(&got[..], [WorkerEvent::Error(e)] if e.contains("timer panicked: a timer gave up")),
            "{got:?}"
        );
        assert!(worker.is_ended());
        all_dropped(&drops);
    });
}

/// What only an interface thread answers, or only a loop that is free to run,
/// says so rather than never answer.
#[test]
fn what_nothing_would_answer_in_a_handler_is_an_error() {
    fn handler(what: String, _: &Replies<String>) {
        if what == "sleep" {
            // As a `block_on` does.
            let mut cx = Context::from_waker(Waker::noop());
            let _ = pin!(sleep(Duration::ZERO)).poll(&mut cx);
        } else {
            rinch_core::park_main_callback::<()>(|()| {});
        }
    }
    on_ui_thread(|| {
        let mut cases = vec![("sleep", "spawn_local")];
        // A release build logs it: develop let such a worker run on.
        if cfg!(debug_assertions) {
            cases.push(("park", "never runs"));
        }
        for (what, says) in cases {
            let (_worker, got) = events_until(handler, &[what], |e| !e.is_empty());
            assert!(
                matches!(&got[..], [WorkerEvent::Error(e)] if e.contains(says)),
                "{got:?}"
            );
        }
    });
}
