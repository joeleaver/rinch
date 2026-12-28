//! The gate's rules, on threads and no GPU, and that nothing in rinch
//! configures a surface or submits past [`super`].

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use super::gate::{CONFIGURE_WAIT, ENTER_WAIT, Gate};

/// Long enough for a thread that can go on to have done so.
const MOMENT: Duration = Duration::from_millis(60);

/// Run `f` on another thread; what it did is heard on the receiver.
fn on_thread<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> mpsc::Receiver<T> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let _ = tx.send(f());
    });
    rx
}

#[test]
fn guards_do_not_wait_for_each_other() {
    let gate = Arc::new(Gate::new());
    let _mine = gate.enter();
    let other = gate.clone();
    let took = on_thread(move || {
        let start = Instant::now();
        drop(other.enter());
        start.elapsed()
    });
    assert!(took.recv().unwrap() < ENTER_WAIT);
}

#[test]
fn a_configure_waits_for_a_guard_and_keeps_new_ones_out() {
    let gate = Arc::new(Gate::new());
    let held = gate.enter();
    let (configuring, release) = (Arc::new(AtomicBool::new(false)), mpsc::channel::<()>());
    let (g, c) = (gate.clone(), configuring.clone());
    let configured = on_thread(move || {
        let alone = g.configure();
        c.store(true, Ordering::SeqCst);
        release.1.recv().unwrap();
        c.store(false, Ordering::SeqCst);
        drop(alone);
    });
    thread::sleep(MOMENT);
    assert!(!configuring.load(Ordering::SeqCst), "a guard is held");
    drop(held);
    while !configuring.load(Ordering::SeqCst) {
        thread::yield_now();
    }
    let (g, c) = (gate.clone(), configuring.clone());
    let entered = on_thread(move || {
        let _hold = g.enter();
        !c.load(Ordering::SeqCst)
    });
    assert!(entered.recv_timeout(MOMENT).is_err(), "kept out meanwhile");
    release.0.send(()).unwrap();
    assert!(entered.recv().unwrap(), "let in once it was configured");
    configured.recv().unwrap();
}

/// A thread that takes guard after guard, never with a gap another thread
/// can count on, does not keep a configure out.
#[test]
fn a_waiting_configure_goes_before_new_guards() {
    let gate = Arc::new(Gate::new());
    let stop = Arc::new(AtomicBool::new(false));
    let overlapping: Vec<_> = (0..3)
        .map(|_| {
            let (gate, stop) = (gate.clone(), stop.clone());
            thread::spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    let _hold = gate.enter();
                    thread::sleep(Duration::from_millis(3));
                }
            })
        })
        .collect();
    thread::sleep(MOMENT);
    let start = Instant::now();
    drop(gate.configure());
    let took = start.elapsed();
    stop.store(true, Ordering::Relaxed);
    overlapping.into_iter().for_each(|t| t.join().unwrap());
    assert!(took < CONFIGURE_WAIT, "waited {took:?}");
}

/// A guard held across a call into rinch that configures, a guard inside a
/// guard while a configure waits, and one in a callback run by a configure.
#[test]
fn a_thread_never_waits_for_itself() {
    let gate = Arc::new(Gate::new());
    let start = Instant::now();
    let outer = gate.enter();
    {
        let _alone = gate.configure();
        let _in_a_callback = gate.enter();
        let _again = gate.configure();
    }
    assert!(start.elapsed() < CONFIGURE_WAIT);
    let g = gate.clone();
    let configured = on_thread(move || drop(g.configure()));
    thread::sleep(MOMENT);
    let start = Instant::now();
    drop(gate.enter());
    assert!(start.elapsed() < MOMENT, "a nested guard is not kept out");
    drop(outer);
    configured.recv().unwrap();
}

/// Two threads that each hold a guard and configure: the first does not wait
/// for the guard of the second, which waits here too, and the second goes
/// once the first has let go of its own. No limit ends a wait here, so that a
/// slow machine cannot pass for a wait: two that did wait for each other
/// would never be done. ([`every_wait_ends`] has the limit.)
#[test]
fn two_threads_configure_under_guards_one_after_the_other() {
    two_configure(true);
}

/// With no guard to keep the second out, the first's configuring does.
#[test]
fn two_threads_configure_without_guards_one_after_the_other() {
    two_configure(false);
}

fn two_configure(guarded: bool) {
    let gate = Arc::new(Gate::without_configure_limit());
    let at_it = Arc::new(AtomicUsize::new(0));
    let ready = Arc::new(std::sync::Barrier::new(2));
    let threads: Vec<_> = (0..2)
        .map(|_| {
            let (gate, at_it, ready) = (gate.clone(), at_it.clone(), ready.clone());
            on_thread(move || {
                let hold = guarded.then(|| gate.enter());
                // Both hold a guard, if they take one, before either configures.
                ready.wait();
                let alone = gate.configure();
                let others = at_it.fetch_add(1, Ordering::SeqCst);
                thread::sleep(Duration::from_millis(20));
                if guarded {
                    // It may submit under its guard still.
                    drop(alone);
                    thread::sleep(Duration::from_millis(20));
                    at_it.fetch_sub(1, Ordering::SeqCst);
                } else {
                    at_it.fetch_sub(1, Ordering::SeqCst);
                    drop(alone);
                }
                drop(hold);
                others
            })
        })
        .collect();
    for others in threads {
        let others = others
            .recv_timeout(Duration::from_secs(60))
            .expect("the first does not wait for the second's guard");
        assert_eq!(others, 0, "one at a time");
    }
}

/// A guard whose thread waits for the configuring one: both go on.
#[test]
fn every_wait_ends() {
    let gate = Arc::new(Gate::new());
    let stuck = gate.enter();
    let g = gate.clone();
    let took = on_thread(move || {
        let start = Instant::now();
        drop(g.configure());
        start.elapsed()
    });
    // As `run_on_main_thread` would, under the guard.
    let took = took
        .recv_timeout(CONFIGURE_WAIT * 8)
        .expect("configured in the end");
    assert!(took >= CONFIGURE_WAIT, "but waited for the guard: {took:?}");
    drop(stuck);

    let alone = gate.configure();
    let g = gate.clone();
    let entered = on_thread(move || drop(g.enter()));
    entered
        .recv_timeout(ENTER_WAIT * 4)
        .expect("a guard is given in the end");
    drop(alone);
}

/// A surface configured, or work submitted, anywhere else would not be under
/// the gate.
#[test]
fn everything_goes_through_the_gate() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    crate::device_life::sources(&src, &mut files);
    let (mut strays, mut configures, mut submits) = (Vec::new(), 0, 0);
    for file in files {
        // The software windows' surfaces are not wgpu's.
        let software = ["softbuffer_renderer.rs", "soft_surface.rs"];
        if file.ends_with("src/gpu_submit.rs") || software.iter().any(|f| file.ends_with(f)) {
            continue;
        }
        let text = std::fs::read_to_string(&file).unwrap();
        let code: String = text
            .lines()
            .filter(|l| !l.trim_start().starts_with("//"))
            .flat_map(str::split_whitespace)
            .collect();
        for call in [
            "surface.configure(",
            ".configure(&",
            "queue.submit(",
            "queue().submit(",
        ] {
            if code.contains(call) {
                strays.push(format!("{}: {call}", file.display()));
            }
        }
        configures += code.matches("gpu_submit::configure").count();
        submits += code.matches("gpu_submit::submit(").count();
    }
    assert!(strays.is_empty(), "past `gpu_submit`: {strays:#?}");
    assert!(configures >= 6, "the known configures: {configures}");
    assert!(submits >= 9, "the known submits: {submits}");
}

/// A watch sees the guards of other threads, held already or taken while it
/// lasts, and not its own thread's.
#[cfg(feature = "gpu-renderer")]
#[test]
fn a_watch_sees_only_other_threads() {
    static GATE: Gate = Gate::new();
    let watch = GATE.watch();
    drop(GATE.enter());
    assert!(!watch.saw_others());
    std::thread::spawn(|| drop(GATE.enter())).join().unwrap();
    assert!(watch.saw_others());
    drop(watch);
    let _mine = GATE.enter();
    let watch = GATE.watch();
    assert!(!watch.saw_others(), "a new watch");
    drop(watch);
    let watch = std::thread::spawn(|| GATE.watch().saw_others());
    assert!(watch.join().unwrap(), "held from before");
}
