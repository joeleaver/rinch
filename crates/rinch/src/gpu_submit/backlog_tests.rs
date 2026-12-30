//! Configuring a surface while the GPU is far behind (#3901), against a model
//! of wgpu's queue. Lavapipe cannot be behind: with a submission pending, it
//! holds the next one's thread inside `vkQueueSubmit` until that is done.

use std::cell::{Cell, RefCell};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use super::configuring::{Backlog, configure_behind};

const NEVER: Duration = Duration::from_secs(3600);

const fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

/// A queue whose submissions are given and finished at set times, with what
/// wgpu 30's `Surface::configure` does on it (`wgpu-core/src/device/resource.rs`):
/// it waits for the last submission it finds, and when more came meanwhile it
/// fails, dropping the callbacks of the work that finished in its wait.
struct Model {
    start: Instant,
    /// When each submission is given and finished, from `start`.
    work: Vec<(Duration, Duration)>,
    /// Callbacks not called yet, and when their work is finished.
    callbacks: RefCell<Vec<Callback>>,
    /// The device is destroyed: it calls nothing back.
    gone: bool,
    /// How many times another thread takes the finished callbacks first,
    /// and what becomes of them.
    taken: Cell<usize>,
    then: Taken,
    held: RefCell<Vec<Callback>>,
    configures: Cell<usize>,
}

enum Taken {
    /// By a configure that fails.
    Dropped,
    /// By a poll that is still busy with an earlier callback.
    Held,
}

type Callback = (Duration, Box<dyn FnOnce() + Send>);

impl Model {
    fn new(work: &[(Duration, Duration)]) -> Self {
        Self {
            start: Instant::now(),
            work: work.to_vec(),
            callbacks: RefCell::default(),
            gone: false,
            taken: Cell::new(0),
            then: Taken::Dropped,
            held: RefCell::default(),
            configures: Cell::new(0),
        }
    }

    /// When all work given until now is finished.
    fn given_done(&self) -> Duration {
        let now = self.start.elapsed();
        let given = self.work.iter().filter(|(given, _)| *given <= now);
        given.map(|(_, done)| *done).max().unwrap_or_default()
    }

    fn take_finished(&self) -> Vec<Callback> {
        let now = self.start.elapsed();
        self.callbacks
            .borrow_mut()
            .extract_if(.., |(done, _)| *done <= now)
            .collect()
    }

    /// The read-back of the work given so far, as Vello's of its counters:
    /// whether it has been called.
    fn read_back(&self) -> Arc<AtomicBool> {
        let called = Arc::new(AtomicBool::new(false));
        let seen = called.clone();
        self.when_done(Box::new(move || seen.store(true, Ordering::SeqCst)));
        called
    }
}

impl Backlog for Model {
    fn when_done(&self, call: Box<dyn FnOnce() + Send>) {
        self.callbacks.borrow_mut().push((self.given_done(), call));
    }

    fn call_back(&self) {
        assert!(self.start.elapsed() < ms(5000), "the wait does not end");
        if self.gone {
            return;
        }
        let finished = self.take_finished();
        if !finished.is_empty() && self.taken.get() > 0 {
            self.taken.set(self.taken.get() - 1);
            match self.then {
                Taken::Dropped => drop(finished),
                Taken::Held => self.held.borrow_mut().extend(finished),
            }
            return;
        }
        for (_, call) in finished {
            call();
        }
    }

    fn is_lost(&self) -> bool {
        false
    }

    fn is_gone(&self) -> bool {
        self.gone
    }

    fn configured(&self) -> bool {
        self.configures.set(self.configures.get() + 1);
        if self.gone {
            return true; // Refused at once, and not for a busy queue.
        }
        let until = self.given_done();
        assert!(until < NEVER, "the configure waits for good");
        std::thread::sleep(until.saturating_sub(self.start.elapsed()));
        let finished = self.take_finished();
        if self.given_done() > self.start.elapsed() {
            return false; // `finished` is dropped, uncalled.
        }
        for (_, call) in finished {
            call();
        }
        true
    }
}

/// The GPU is 400 ms behind, and an unguarded thread submits more before
/// that is done: the read-back is called, and what came later, which here
/// never ends, is not waited for.
#[test]
fn a_long_backlog_loses_no_callback() {
    let gpu = Model::new(&[(ms(0), ms(400)), (ms(300), NEVER)]);
    let called = gpu.read_back();
    assert!(!configure_behind(&gpu), "the later work is in the way");
    assert!(called.load(Ordering::SeqCst), "the read-back was lost");
}

/// With nothing given meanwhile, a long backlog only takes its time.
#[test]
fn a_long_backlog_ends_in_a_configure() {
    let gpu = Model::new(&[(ms(0), ms(400))]);
    let called = gpu.read_back();
    assert!(configure_behind(&gpu));
    assert!(called.load(Ordering::SeqCst));
    assert_eq!(gpu.configures.get(), 1);
}

/// A destroyed device calls nothing back, whatever work it had: the wait
/// ends when it is asked, not when the work does.
#[test]
fn a_destroyed_device_ends_the_wait() {
    let mut gpu = Model::new(&[(ms(0), NEVER)]);
    gpu.gone = true;
    let called = gpu.read_back();
    assert!(configure_behind(&gpu), "goes on to report it");
    assert!(!called.load(Ordering::SeqCst));
    let took = gpu.start.elapsed();
    assert!(took < ms(200), "waited {took:?}");
}

/// Another thread takes the wait's own callback and never calls it: the wait
/// asks again and ends, also when that happens every time.
#[test]
fn a_callback_another_thread_takes_does_not_hold_the_wait() {
    for (then, taken, configures) in [
        (Taken::Dropped, 1, true),
        (Taken::Held, 1, true),
        (Taken::Dropped, usize::MAX, false),
    ] {
        let mut gpu = Model::new(&[(ms(0), ms(10))]);
        (gpu.then, gpu.taken) = (then, Cell::new(taken));
        assert_eq!(configure_behind(&gpu), configures);
        let took = gpu.start.elapsed();
        assert!(took < ms(1000), "waited {took:?}");
    }
}
