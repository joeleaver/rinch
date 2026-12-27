//! A handler taken off while it runs, on another thread or from inside itself.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;

use super::*;

/// Counts its drops: one goes into each handler here.
struct Dropped(Arc<AtomicUsize>);

impl Drop for Dropped {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

fn slot_of(handler: impl FnMut(&RawInput) + Send + 'static) -> Arc<RawSlot> {
    Arc::new(RawSlot::new(
        1,
        RawInputOptions::default(),
        Box::new(handler),
    ))
}

#[test]
fn a_handler_that_is_not_running_is_dropped_by_who_takes_it_off() {
    let dropped = Arc::new(AtomicUsize::new(0));
    let mine = Dropped(dropped.clone());
    let slot = slot_of(move |_| {
        let _ = &mine;
        panic!("taken off");
    });
    let control = RawInputControl { slot: slot.clone() };
    std::thread::spawn(move || control.remove()).join().unwrap();
    assert_eq!(dropped.load(Ordering::SeqCst), 1);
    slot.deliver(&RawInput::Entered);
}

/// `remove` returns while the handler is held up inside a call, which goes on
/// with what it captured; the handler is dropped when it returns.
#[test]
fn a_running_handler_is_left_to_its_thread() {
    let dropped = Arc::new(AtomicUsize::new(0));
    let calls = Arc::new(AtomicUsize::new(0));
    let (inside, is_inside) = mpsc::channel();
    let (go, gone_on) = mpsc::channel::<()>();
    let (mine, count) = (Dropped(dropped.clone()), calls.clone());
    let slot = slot_of(move |_| {
        let _ = &mine;
        count.fetch_add(1, Ordering::SeqCst);
        inside.send(()).unwrap();
        gone_on.recv().unwrap();
    });
    let runs = slot.clone();
    let running = std::thread::spawn(move || {
        runs.deliver(&RawInput::Entered);
        runs.deliver(&RawInput::Left);
    });
    is_inside.recv().unwrap();
    RawInputControl { slot: slot.clone() }.remove();
    assert_eq!(dropped.load(Ordering::SeqCst), 0, "still in use");
    go.send(()).unwrap();
    running.join().unwrap();
    assert_eq!(dropped.load(Ordering::SeqCst), 1);
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

/// However the two meet, the handler is dropped once, by the time both are
/// done, and no call begins after that.
#[test]
fn a_removal_and_a_delivery_that_meet_drop_the_handler_once() {
    for _ in 0..2000 {
        let dropped = Arc::new(AtomicUsize::new(0));
        let (mine, seen) = (Dropped(dropped.clone()), dropped.clone());
        let slot = slot_of(move |_| {
            let _ = &mine;
            assert_eq!(seen.load(Ordering::SeqCst), 0);
        });
        let start = Arc::new(std::sync::Barrier::new(2));
        let (other, go) = (slot.clone(), start.clone());
        let delivering = std::thread::spawn(move || {
            go.wait();
            for _ in 0..8 {
                other.deliver(&RawInput::Entered);
            }
        });
        start.wait();
        slot.detach();
        delivering.join().unwrap();
        assert_eq!(dropped.load(Ordering::SeqCst), 1);
    }
}
