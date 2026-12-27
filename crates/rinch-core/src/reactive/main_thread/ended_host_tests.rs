//! No closure for a host that has ended is ever run (#3394, #3421): one routed
//! while its host was live and queued after it ended is refused, and a drain
//! drops one that slipped in as the tag changed hands.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc;

use super::*;

/// Counts its drops.
struct Dropped(Arc<AtomicUsize>);

impl Drop for Dropped {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

/// A `Signal::send` racing its host's end (#3421): `route_write` picked the
/// host's tag while the host was live, and the push comes after `end_host`
/// took the host's entries. The push is refused and the closure dropped
/// unrun; queued, it would wait, holding what it captured, for a later
/// thread to take the tag, and run there.
///
/// The push is made while the ended host's thread is between `end_host` and
/// giving its tag back to the pool: the host's own queued entry, dropped by
/// `end_host` on that thread, hands the host's tag to a worker and waits for
/// it to send. No other thread can hold the tag then, so what the push meets
/// is the ended host and nothing else.
#[test]
fn a_write_routed_to_a_host_before_it_ended_and_queued_after_is_refused() {
    let (to_worker, tag_rx) = mpsc::channel::<u32>();
    let (sent_tx, sent_rx) = mpsc::channel::<()>();
    let (ran, dropped) = (
        Arc::new(AtomicBool::new(false)),
        Arc::new(AtomicUsize::new(0)),
    );
    let (r, d) = (ran.clone(), dropped.clone());
    let worker = std::thread::spawn(move || {
        let tag = tag_rx.recv().unwrap();
        let still_host = is_host_tag(tag);
        let guard = Dropped(d.clone());
        // The route `send` picked while the host was live: `Queue { owner }`.
        dispatch_main_callback_for(
            tag,
            Box::new(move || {
                let _guard = guard;
                r.store(true, Ordering::SeqCst);
            }),
        );
        let dropped_at_once = d.load(Ordering::SeqCst);
        sent_tx.send(()).unwrap();
        (tag, still_host, dropped_at_once)
    });

    /// Run as the host's queued entry is dropped by `end_host`.
    struct Interleave(Option<(mpsc::Sender<u32>, mpsc::Receiver<()>, u32)>);
    impl Drop for Interleave {
        fn drop(&mut self) {
            if let Some((to_worker, sent, tag)) = self.0.take() {
                // No unwrap: a panic in a thread-local destructor aborts the
                // whole test binary; a worker that died fails its `join`.
                if to_worker.send(tag).is_ok() {
                    let _ = sent.recv();
                }
            }
        }
    }
    std::thread::spawn(move || {
        crate::mark_host_thread();
        let tag = current_thread_tag();
        assert_ne!(tag, 0, "a host thread has a tag");
        let interleave = Interleave(Some((to_worker, sent_rx, tag)));
        queue_main_callback(Box::new(move || drop(interleave)));
    })
    .join()
    .unwrap();

    let (tag, still_host, dropped_at_once) = worker.join().unwrap();
    assert_ne!(tag, 0);
    assert!(!still_host, "the push came after the host ended");
    assert_eq!(dropped_at_once, 1, "refused: dropped at once, not queued");
    assert!(!ran.load(Ordering::SeqCst), "never run");
}

/// A closure for an ended host that reached the inbox after a later thread
/// took the tag (#3421): the push had checked the host while it was live. The
/// drain drops it unrun. It is pushed by hand, past the check, the way that
/// race leaves it.
#[test]
fn a_drain_drops_an_entry_for_an_earlier_host_on_its_tag() {
    let (ran, dropped) = (
        Arc::new(AtomicBool::new(false)),
        Arc::new(AtomicUsize::new(0)),
    );
    let (r, d) = (ran.clone(), dropped.clone());
    std::thread::spawn(move || {
        crate::mark_host_thread();
        let (tag, serial) = (current_thread_tag(), current_host_serial());
        assert!(tag != 0 && serial != 0, "a host has a tag and a serial");
        let guard = Dropped(d.clone());
        // Another host's serial: serials count up from 1, never this far.
        const EARLIER: u64 = u64::MAX;
        let entry = inbox::Entry::new(
            EARLIER,
            crate::context::CallbackFrame::current(),
            Box::new(move || {
                let _guard = guard;
                r.store(true, Ordering::SeqCst);
            }),
        );
        inbox::open(tag, EARLIER);
        assert!(inbox::push(tag, entry).is_ok());
        inbox::set_serial_for_test(tag, serial);
        drain_main_callbacks();
        assert_eq!(d.load(Ordering::SeqCst), 1, "dropped by the drain");
    })
    .join()
    .unwrap();
    assert!(!ran.load(Ordering::SeqCst), "the stale entry was not run");
    assert_eq!(dropped.load(Ordering::SeqCst), 1);
}
