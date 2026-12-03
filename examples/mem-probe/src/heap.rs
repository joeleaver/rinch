//! The heap counter: the counting allocator, or dhat's with `dhat-heap`.

#[cfg(not(feature = "dhat-heap"))]
mod imp {
    use crate::alloc;

    #[global_allocator]
    static GLOBAL: alloc::Counting = alloc::Counting;

    pub fn start() {}
    pub fn finish() {}
    pub fn live_and_peak() -> (usize, usize) {
        (alloc::live(), alloc::peak())
    }
    pub fn reset_peak() {
        alloc::reset_peak();
    }
}

#[cfg(feature = "dhat-heap")]
mod imp {
    use std::sync::Mutex;

    #[global_allocator]
    static GLOBAL: dhat::Alloc = dhat::Alloc;

    static PROFILER: Mutex<Option<dhat::Profiler>> = Mutex::new(None);

    pub fn start() {
        *PROFILER.lock().unwrap() = Some(dhat::Profiler::new_heap());
    }
    /// Writes dhat-heap.json.
    pub fn finish() {
        PROFILER.lock().unwrap().take();
    }
    pub fn live_and_peak() -> (usize, usize) {
        let s = dhat::HeapStats::get();
        (s.curr_bytes, s.max_bytes)
    }
    /// dhat's peak is the run's; it has no reset.
    pub fn reset_peak() {}
}

pub use imp::*;
