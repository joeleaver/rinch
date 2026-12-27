use super::tag_pool::TagPool;
use super::*;
use crate::reactive::Signal;

/// #2778: a thread tag given back is taken again with the generation
/// counter where its last thread left it, so a handle to the ended
/// thread's signal never names the new thread's signal in the same slot;
/// past the last tag, threads go untagged.
#[test]
fn a_reused_thread_tag_continues_its_generation_counter() {
    let pool = TagPool::new();
    assert_eq!(pool.claim(), (1, 1));
    assert_eq!(pool.claim(), (2, 1));
    pool.release(1, 40);
    pool.release(0, 99); // untagged: nothing to give back
    // A tag just given back is the last to be taken again.
    for tag in 3..=MAX_THREAD_TAG {
        assert_eq!(pool.claim(), (tag, 1));
    }
    assert_eq!(pool.claim(), (1, 40), "tag 1 again, counting on from 40");
    assert_eq!(pool.claim(), (0, 1), "no tag left");
    pool.release(7, 5);
    assert_eq!(pool.claim(), (7, 5), "one was given back");
}

/// Threads that claim at once each get a tag of their own (#3895).
#[test]
fn threads_claiming_at_once_get_different_tags() {
    let pool = TagPool::new();
    let start = std::sync::Barrier::new(8);
    let mut tags: Vec<u32> = std::thread::scope(|s| {
        let threads: Vec<_> = (0..8)
            .map(|_| {
                s.spawn(|| {
                    start.wait();
                    (0..30).map(|_| pool.claim().0).collect::<Vec<_>>()
                })
            })
            .collect();
        threads
            .into_iter()
            .flat_map(|t| t.join().unwrap())
            .collect()
    });
    assert!(!tags.contains(&0), "there were enough for all");
    tags.sort_unstable();
    tags.dedup();
    assert_eq!(tags.len(), 240, "no tag was given out twice");
}

/// #2778: a signal's id names the thread whose store holds it, and a
/// store finds nothing for another thread's id in the same slot.
#[test]
fn a_signals_id_names_its_thread() {
    let here = Signal::new(5u8);
    let tag = current_thread_tag();
    assert_ne!(tag, 0, "this thread took a tag at its first signal");
    assert_eq!(signal_owner(here.identity().0), tag);
    let (id, generation) = here.identity();
    let there = std::thread::spawn(move || {
        let s = Signal::new(0u8);
        let alias = SIGNAL_STORE.with(|store| store.borrow().get_inner(id, generation));
        (
            signal_owner(s.identity().0),
            current_thread_tag(),
            alias.is_none(),
        )
    })
    .join()
    .unwrap();
    assert_eq!(there.0, there.1);
    assert_ne!(there.1, tag, "two live threads never share a tag");
    assert!(there.2, "another thread's id names no signal here");
}
