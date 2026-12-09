//! An image loader whose loads answer only when the test releases them.
//!
//! A loader that sleeps and then answers races the document: on a busy host
//! the answer can land before the first `resolve_layout` drains it, and the
//! test's "still loading" check then sees the loaded (or failed) box instead
//! (#2743, #3229). A gated load cannot answer before [`GatedLoader::release`],
//! so the order of events is the test's, not the clock's.

use rinch_core::image::{ImageLoadResult, ImageLoader};
use std::sync::{Arc, Condvar, Mutex};

/// The answer a released load gives for its source.
type Answer = Box<dyn Fn(&str) -> ImageLoadResult + Send + Sync>;

/// A loader whose loads block, on the loader's thread, until released.
///
/// Each [`release`](Self::release) lets one waiting (or future) load answer
/// with what `answer` gives for its source.
pub struct GatedLoader {
    permits: Mutex<usize>,
    released: Condvar,
    answer: Answer,
}

impl GatedLoader {
    /// A gated loader whose loads answer with `answer(src)`.
    pub fn new(answer: impl Fn(&str) -> ImageLoadResult + Send + Sync + 'static) -> Arc<Self> {
        Arc::new(Self {
            permits: Mutex::new(0),
            released: Condvar::new(),
            answer: Box::new(answer),
        })
    }

    /// A gated loader whose loads fail.
    pub fn failing() -> Arc<Self> {
        Self::new(|src| ImageLoadResult::Failed(format!("{src}: no")))
    }

    /// Let one waiting (or future) load answer.
    pub fn release(&self) {
        *self.permits.lock().unwrap() += 1;
        self.released.notify_all();
    }
}

impl ImageLoader for GatedLoader {
    fn load(&self, src: &str) -> ImageLoadResult {
        let mut permits = self
            .released
            .wait_while(self.permits.lock().unwrap(), |n| *n == 0)
            .unwrap();
        *permits -= 1;
        drop(permits);
        (self.answer)(src)
    }
}
