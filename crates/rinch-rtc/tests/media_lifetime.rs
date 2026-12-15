//! **A program of its own**: it installs a counting `#[global_allocator]`,
//! which would be the allocator of every test in a shared program, and it
//! reads the process's threads and malloc heap, which other tests' calls
//! would move. (It re-runs itself as a child to measure.)
//!
//! 30 calls, each closed mid-call with tracks, views and callbacks dropped
//! (#1947's review, adopted). Each must leave no thread behind, and memory
//! must stay bounded.
//!
//! **Memory.** #1947's review measured about 1 MB of RSS growth a call
//! (0.33 MB for a data-only call). It was this test's own capture of the
//! mixed audio: `testing::capture_audio_output` keeps every sample, 384 kB
//! per second of call (massif over 24 data-only calls put 83% of the heap
//! there). With the capture cleared after each call, RSS over 60 calls is
//! flat with `MALLOC_ARENA_MAX=1` (31.2 MB after 10 calls and after 60)
//! and levels off at about 62 MB with glibc's default arenas (one per
//! thread, up to 8 per core, keeping freed memory). The test runs itself as
//! a child with `MALLOC_ARENA_MAX=1`.
//!
//! RSS still moved in allocator steps, over 3 MB in one ten-call window
//! with no leak (#2009). So the test measures the heap in use instead,
//! twice: what Rust code holds (a counting `#[global_allocator]`) and what
//! glibc's malloc has handed out (`mallinfo2`, which also sees the C
//! codecs' memory). Neither counts memory kept after a free, and both are
//! read after the call's threads have exited.
#![cfg(all(not(target_arch = "wasm32"), feature = "media"))]

#[path = "it/common/mod.rs"]
mod common;

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use common::media::{Pair, moving_box, tone};
use common::{drain_pump, init, pump_until};
use rinch_rtc::media::{AudioSourceOptions, LocalTrack, MediaKind, VideoSourceOptions};

const CHILD: &str = "RINCH_RTC_LIFETIME_CHILD";

/// The kernel's count of this process's threads (`Threads:` in
/// `/proc/self/status`). Unlike a listing of `/proc/self/task`, it is one
/// number the kernel keeps, so it cannot skip a thread.
fn thread_count() -> Option<usize> {
    std::fs::read_to_string("/proc/self/status")
        .ok()?
        .lines()
        .find_map(|l| l.strip_prefix("Threads:"))?
        .trim()
        .parse()
        .ok()
}

/// Each thread's `/proc/self/task/<tid>` and name, as one listing reads them.
fn list_tasks() -> Vec<(std::path::PathBuf, String)> {
    std::fs::read_dir("/proc/self/task")
        .map(|d| {
            d.flatten()
                .filter_map(|e| {
                    let comm = std::fs::read_to_string(e.path().join("comm")).ok()?;
                    Some((e.path(), comm.trim().to_string()))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// A listing the thread count agrees with, read again until it does.
///
/// **One read of `/proc/self/task` can leave out a thread that is alive
/// (#3582).** The kernel walks the thread list from a position; when the
/// thread it stands on exits mid-read, it resumes by position, and a live
/// thread after the one that left can be passed over.
/// Measured on Linux 7.0: 9 of 1,046,123 listings, taken while other
/// threads exited, missed one of 60 threads that stayed alive throughout.
/// The wait after each call below lists threads every 2 ms while a call's
/// threads exit, so it once read "no rinch-rtc thread" with a pump still
/// there: the wait ended, and the next listing named `rinch-rtc-enc-5`
/// (call 22 on CI, 31 s into a run whose calls take 1.4 s each: no 10 s
/// wait happened). A listing whose length is the count read before and
/// after it missed nothing: no thread came or went, and none was skipped.
/// (One thread starting as another exits mid-read would keep the count and
/// could hide a skip; nothing starts a thread while the test waits for a
/// call's threads to exit.)
fn agreed<T>(mut count: impl FnMut() -> Option<usize>, mut list: impl FnMut() -> Vec<T>) -> Vec<T> {
    const TRIES: usize = 1000;
    for _ in 0..TRIES {
        let before = count();
        let got = list();
        if before.is_some() && before == count() && before == Some(got.len()) {
            return got;
        }
    }
    panic!("no listing of /proc/self/task agreed with the thread count in {TRIES} tries");
}

fn tasks() -> Vec<(std::path::PathBuf, String)> {
    agreed(thread_count, list_tasks)
}

fn threads() -> Vec<String> {
    let mut names: Vec<String> = tasks().into_iter().map(|(_, name)| name).collect();
    names.sort();
    names
}

/// For the log only: RSS moves in allocator steps (#2009).
fn rss_kb() -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|l| l.starts_with("VmRSS"))
                .and_then(|l| l.split_whitespace().nth(1))
                .and_then(|v| v.parse().ok())
        })
        .unwrap_or(0)
}

/// The bytes Rust code holds right now: every allocation through the
/// global allocator, less every deallocation.
static LIVE: AtomicUsize = AtomicUsize::new(0);

struct Counting;

// SAFETY: forwards every call to `System` unchanged; only counts.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let p = unsafe { System.alloc(layout) };
        if !p.is_null() {
            LIVE.fetch_add(layout.size(), Ordering::Relaxed);
        }
        p
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let p = unsafe { System.alloc_zeroed(layout) };
        if !p.is_null() {
            LIVE.fetch_add(layout.size(), Ordering::Relaxed);
        }
        p
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) };
        LIVE.fetch_sub(layout.size(), Ordering::Relaxed);
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let p = unsafe { System.realloc(ptr, layout, new_size) };
        if !p.is_null() {
            LIVE.fetch_add(new_size, Ordering::Relaxed);
            LIVE.fetch_sub(layout.size(), Ordering::Relaxed);
        }
        p
    }
}

#[global_allocator]
static COUNTING: Counting = Counting;

/// The malloc heap in use, C code's included (the codecs': openh264, opus,
/// libvpx), which `LIVE` cannot see. glibc's own count of allocated chunks,
/// not RSS: memory the allocator keeps after a free is not in it.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn malloc_in_use() -> usize {
    // SAFETY: no arguments; reads glibc's counters.
    let m = unsafe { libc::mallinfo2() };
    m.uordblks + m.hblkhd
}

#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
fn malloc_in_use() -> usize {
    0
}

fn named(prefix: &str) -> Vec<String> {
    threads()
        .into_iter()
        .filter(|t| t.starts_with(prefix))
        .collect()
}

fn rtc_threads() -> Vec<String> {
    named("rinch-rtc-")
}

/// What each thread named `prefix…` is doing, from the kernel's side: its
/// state, the system call it is in and where in the kernel it waits. A
/// failure names this, not only the thread (#3582).
fn thread_states(prefix: &str) -> Vec<String> {
    let read = |p: std::path::PathBuf| std::fs::read_to_string(p).unwrap_or_default();
    tasks()
        .into_iter()
        .filter(|(_, name)| name.starts_with(prefix))
        .map(|(path, name)| {
            // `stat`'s third field, after the parenthesised name.
            let stat = read(path.join("stat"));
            let state = stat
                .rsplit_once(')')
                .and_then(|(_, rest)| rest.split_whitespace().next())
                .unwrap_or("?")
                .to_string();
            let syscall = read(path.join("syscall"));
            // x86_64's numbers; elsewhere the number alone.
            let n = syscall.split_whitespace().next().unwrap_or("?");
            let call = match if cfg!(target_arch = "x86_64") { n } else { "" } {
                "202" => "futex (a lock, condvar or park)".to_string(),
                "230" => "clock_nanosleep (a sleep)".to_string(),
                "35" => "nanosleep (a sleep)".to_string(),
                "7" | "271" => "poll".to_string(),
                "232" | "281" => "epoll_wait".to_string(),
                _ if n == "running" => "none (running)".to_string(),
                _ => format!("syscall {n}"),
            };
            let wchan = read(path.join("wchan"));
            let tid = path.file_name().unwrap_or_default().to_string_lossy();
            format!(
                "{name} (tid {tid}): state {state}, in {call}, kernel wait {}",
                if wchan.is_empty() || wchan == "0" {
                    "-"
                } else {
                    &wchan
                }
            )
        })
        .collect()
}

/// A listing that left out a live thread is read again, and so is one
/// taken while a thread came or went (#3582). A single read, as `threads`
/// once was, returns the first listing here: two threads of three.
#[test]
fn a_listing_that_misses_a_thread_is_read_again() {
    use std::cell::Cell;
    // A thread skipped: the count says 3, the first listing has 2.
    let reads = Cell::new(0);
    let got = agreed(
        || Some(3),
        || {
            reads.set(reads.get() + 1);
            if reads.get() == 1 {
                vec!["a", "c"]
            } else {
                vec!["a", "b", "c"]
            }
        },
    );
    assert_eq!((got, reads.get()), (vec!["a", "b", "c"], 2));
    // A thread exited during the listing: the counts before and after
    // differ, so even a listing of the right length is read again.
    let counts = Cell::new(0);
    let got = agreed(
        || {
            counts.set(counts.get() + 1);
            Some(if counts.get() == 1 { 3 } else { 2 })
        },
        || vec!["a", "b"],
    );
    assert_eq!((got, counts.get()), (vec!["a", "b"], 4));
}

#[test]
fn thirty_calls_leave_nothing_behind() {
    if std::env::var(CHILD).is_err() {
        if !cfg!(target_os = "linux") {
            return; // /proc and glibc's arenas are Linux's
        }
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "thirty_calls_leave_nothing_behind",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .env("MALLOC_ARENA_MAX", "1")
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stderr).into_owned()
            + &String::from_utf8_lossy(&out.stdout);
        assert!(out.status.success(), "child failed:\n{text}");
        assert!(text.contains("1 passed"), "the child ran the test:\n{text}");
        return;
    }
    let _main = init();
    let mixed = rinch_rtc::testing::capture_audio_output();
    let (w, h) = (320u32, 240u32);
    // The heap (Rust's, and malloc's) after calls 10, 20 and 30.
    let mut heap: Vec<(usize, usize)> = Vec::new();
    let calls: usize = std::env::var("RINCH_RTC_LIFETIME_CALLS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(30);
    for call in 0..calls {
        let run = Arc::new(AtomicBool::new(true));
        let (video, vw) = LocalTrack::video_source(VideoSourceOptions {
            width: w,
            height: h,
            fps: 30,
        })
        .unwrap();
        moving_box(vw, w, h, 64, run.clone());
        let (audio, aw) = LocalTrack::audio_source(AudioSourceOptions::default()).unwrap();
        tone(aw, 48_000, run.clone());
        let (back, bw) = LocalTrack::video_source(VideoSourceOptions {
            width: w,
            height: h,
            fps: 30,
        })
        .unwrap();
        bw.push_rgba(&vec![128u8; (w * h * 4) as usize], w, h);
        let pair = Pair::new();
        pair.a.add_track(&video).unwrap();
        pair.a.add_track(&audio).unwrap();
        pair.b.add_track(&back).unwrap();
        pair.connect(2);
        let rv = pair
            .remotes
            .borrow()
            .iter()
            .find(|t| t.kind() == MediaKind::Video)
            .cloned()
            .unwrap();
        let n = Arc::new(AtomicUsize::new(0));
        let n2 = n.clone();
        let held = Arc::new(vec![1u8; 1 << 20]);
        rv.on_frame(move |_, _, _| {
            let _ = &held;
            n2.fetch_add(1, Ordering::Relaxed);
        });
        pair.until("frames", || n.load(Ordering::Relaxed) >= 5);
        #[allow(clippy::drop_non_drop)] // the handle going away is the point
        drop(rv);
        pair.a.close();
        pair.wait(100);
        pair.remotes.borrow_mut().clear();
        pair.b.close();
        drop((video, audio, back, pair));
        run.store(false, Ordering::Relaxed);
        // Every thread the call started exits, rinch-rtc's and the test's
        // own sources (which hold a frame while they run); under load that
        // can take well over the 300 ms this used to wait (#2009).
        let waited = std::time::Instant::now();
        let gone = pump_until(
            || rtc_threads().is_empty() && named("synth-").is_empty(),
            Duration::from_secs(10),
        );
        let left = rtc_threads();
        assert!(
            left.is_empty(),
            "call {call}: threads left {left:?} after {:?}{}\n{}",
            waited.elapsed(),
            if gone {
                " (the wait saw none)"
            } else {
                " (the wait timed out)"
            },
            thread_states("rinch-rtc-").join("\n"),
        );
        let sources = named("synth-");
        assert!(
            sources.is_empty(),
            "call {call}: sources left {sources:?} after {:?}",
            waited.elapsed()
        );
        assert!(gone, "call {call}: the wait timed out with nothing left");
        // What they posted to the main thread on the way out is still
        // queued: deliver it before the heap is counted.
        drain_pump();
        // The test's own capture of the mixed audio grows 384 kB a second
        // of call (48 kHz stereo f32): not the calls' memory.
        {
            let mut m = mixed.lock().unwrap();
            m.clear();
            m.shrink_to_fit();
        }
        let (live, malloc) = (LIVE.load(Ordering::Relaxed), malloc_in_use());
        eprintln!(
            "after {} calls: {live} B live, {malloc} B malloc, RSS {} kB",
            call + 1,
            rss_kb()
        );
        if call % 10 == 9 {
            heap.push((live, malloc));
        }
    }
    // A leak grows every ten calls. Both counts are exact (no allocator
    // step, no freed memory kept), so each ten-call growth is checked, not
    // the smaller of two. Measured on a loaded host (#2009 and its review):
    // Rust's heap grew 0 to 7.7 kB over ten calls, malloc's 6 to 52 kB
    // (its first window still settling, about twice its second). The
    // bounds are 8x and 5x those, so a leak of about 6.4 kB a call (Rust)
    // or 26 kB a call (malloc, the C codecs included) fails; a planted
    // 50 kB-a-call leak reads about 500 kB a window.
    const RUST_BOUND: i64 = 64 * 1024;
    const MALLOC_BOUND: i64 = 256 * 1024;
    if !cfg!(all(target_os = "linux", target_env = "gnu")) {
        eprintln!("malloc's heap is not counted on this target (glibc only)");
    }
    if let [a, b, c] = heap.as_slice() {
        for (name, bound, x, y, z) in [
            ("Rust's heap", RUST_BOUND, a.0, b.0, c.0),
            ("the malloc heap", MALLOC_BOUND, a.1, b.1, c.1),
        ] {
            let (g1, g2) = (y as i64 - x as i64, z as i64 - y as i64);
            assert!(
                g1 < bound && g2 < bound,
                "{name} grew {g1} B over calls 10-20 and {g2} B over calls 20-30 (bound {bound} B): a leak"
            );
        }
    }
}
