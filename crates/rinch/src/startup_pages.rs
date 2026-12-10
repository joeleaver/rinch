//! Handing back the pages only starting up touched (#3295).
//!
//! An app's start runs code it never runs again: the dynamic linker's
//! relocations, the Vulkan loader probing every driver, the GPU driver's
//! and LLVM's initializers, font discovery, the first layout. Each page of
//! code or read-only data it touched stays mapped into the process, and
//! counts in its resident set, until the kernel needs the memory and
//! reclaims it, which on a machine with memory to spare is never. The
//! `monitor` scene measured 137 MB resident at start on the GPU renderer
//! (49 MB on the software one), of which 111 MB were such file pages:
//! `libLLVM` 47 MB, `libvulkan_radeon` 12 MB, the app's own binary 17–28 MB.
//!
//! Once the app has started, [`release_startup_pages`] drops the process's
//! mappings of those pages with `madvise(MADV_DONTNEED)`, segment by
//! segment, in every loaded object's never-written segments: its code and
//! read-only data. The pages stay in the page cache, so the code the app
//! still runs maps them again at its next use, at the cost of a minor fault
//! (no read from disk), and the rest stay unmapped. Measured on the
//! `monitor` scene (`docs/internals/memory-gpu.md`), start / after 300
//! steps: GPU 137 → 46 MB / 144 → 63 MB; software 49 → 24 MB / 58 → 42 MB.
//!
//! What it does not do: free memory. The pages are the page cache's, as
//! they were; the kernel reclaims unmapped cache first, and without
//! scanning the process, which is what makes the resident set smaller in
//! fact and not only in the count. It never advises a page the process has
//! written: a segment the object may write (its data, its relocated
//! `RELRO`) is not advised, and neither is any mapping of a read-only
//! segment that holds a private copy of a page, resident or swapped out
//! (text relocations, a debugger's breakpoint, an `mprotect`ed patch), as
//! `/proc/self/smaps` shows it when the release runs. Under a tracer, or
//! without `/proc`, nothing is advised at all. A page written after that
//! read (a debugger attaching in the same few milliseconds) is not seen;
//! an app that patches its own code at run time turns the release off.
//! Every object is held open (`dlopen(RTLD_NOLOAD)`) before smaps is read
//! and until its segments are advised, and checked to be still loaded at
//! the address listed (`dlinfo(RTLD_DI_LINKMAP)`), so another thread's
//! `dlclose`, or a library unloaded and loaded again elsewhere, cannot leave
//! the advice on addresses something else now uses.
//!
//! When: once per process, [`DELAY_MS`] after the first presented frame, and
//! after the font warm-up (#2552) if it is still running then. An app turns
//! it off with [`App::release_startup_pages`](crate::App::release_startup_pages)
//! or `RINCH_RELEASE_STARTUP_PAGES=0`, and can call [`release_startup_pages`]
//! itself, for instance after its own lazy start-up work.

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

/// How long after the first presented frame the pages are released: the
/// first frames' own work (a second layout, the font warm-up, the first
/// effects) done.
pub const DELAY_MS: u32 = 2000;
/// How often to wait again for a font warm-up still running, at most.
const WARMUP_WAITS: u8 = 10;

/// 0 not chosen, 1 on, 2 off.
static CHOICE: AtomicU8 = AtomicU8::new(0);
static SCHEDULED: AtomicBool = AtomicBool::new(false);

/// What [`release_startup_pages`] did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReleasedPages {
    /// Bytes of address space advised: every never-written segment, mapped
    /// or not.
    pub advised: usize,
    /// File-backed resident memory before and after (`RssFile`), in bytes;
    /// `0` where the platform does not say.
    pub file_resident_before: usize,
    pub file_resident_after: usize,
}

/// The app's choice (`App::run`). `RINCH_RELEASE_STARTUP_PAGES` overrides it.
pub(crate) fn app_started(enabled: bool) {
    CHOICE.store(if enabled { 1 } else { 2 }, Ordering::Relaxed);
}

fn enabled() -> bool {
    resolve(
        std::env::var("RINCH_RELEASE_STARTUP_PAGES").ok().as_deref(),
        CHOICE.load(Ordering::Relaxed) != 2,
    )
}

/// The environment's value (`0`/`false`/`off` or `1`/`true`/`on`) over the
/// app's choice; anything else is logged and ignored.
fn resolve(env: Option<&str>, app: bool) -> bool {
    match env.map(str::trim) {
        None | Some("") => app,
        Some("0" | "false" | "off") => false,
        Some("1" | "true" | "on") => true,
        Some(other) => {
            tracing::warn!("RINCH_RELEASE_STARTUP_PAGES={other:?} is not 0 or 1: ignored");
            app
        }
    }
}

/// A window presented a frame: the first time, arm the release.
pub(crate) fn window_presented() {
    if !enabled() || SCHEDULED.swap(true, Ordering::Relaxed) {
        return;
    }
    arm(DELAY_MS, WARMUP_WAITS);
}

fn arm(delay_ms: u32, waits: u8) {
    // Not owned by the render that may be running: it must fire whatever
    // is unmounted meanwhile.
    rinch_core::reactive::unowned(|| {
        let _ = rinch_core::timer::set_timeout(delay_ms, move || fire(waits));
    });
}

fn fire(waits: u8) {
    if crate::font_warmup::running() && waits > 0 {
        arm(DELAY_MS / 4, waits - 1);
        return;
    }
    let started = std::time::Instant::now();
    let released = release_startup_pages();
    let line = format!(
        "startup pages: {:.1} MB of file pages resident before, {:.1} MB after ({:.1} MB advised, {:.1} ms)",
        released.file_resident_before as f64 / 1048576.0,
        released.file_resident_after as f64 / 1048576.0,
        released.advised as f64 / 1048576.0,
        started.elapsed().as_secs_f64() * 1000.0,
    );
    if rinch_dom::perf::perf_env_enabled() {
        eprintln!("[PERF] {line}");
    }
    tracing::debug!("rinch: {line}");
}

/// Drop this process's mappings of every loaded object's never-written
/// pages (its code and read-only data): see the module docs. Safe to call
/// at any time and from any thread; a page the process uses again is mapped
/// again from the page cache on its next use. Linux with glibc only;
/// elsewhere it does nothing.
pub fn release_startup_pages() -> ReleasedPages {
    imp::release()
}

/// `segments` less every range in `written`, each piece shrunk to whole
/// pages: what may be advised. Both lists hold `[start, end)` byte ranges.
#[cfg(any(all(target_os = "linux", target_env = "gnu"), test))]
fn releasable(
    segments: &[(usize, usize)],
    written: &[(usize, usize)],
    page: usize,
) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    for &(start, end) in segments {
        let mut pieces = vec![(start, end)];
        for &(ws, we) in written {
            pieces = pieces
                .into_iter()
                .flat_map(|(s, e)| {
                    if we <= s || e <= ws {
                        vec![(s, e)]
                    } else {
                        [(s, ws), (we, e)]
                            .into_iter()
                            .filter(|(a, b)| a < b)
                            .collect()
                    }
                })
                .collect();
        }
        for (s, e) in pieces {
            let s = s.div_ceil(page) * page;
            let e = e / page * page;
            if s < e {
                out.push((s, e));
            }
        }
    }
    out
}

// glibc only: `dlinfo(RTLD_DI_LINKMAP)` checks a held object's address.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
#[path = "startup_pages/linux.rs"]
mod imp;

#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
mod imp {
    pub(super) fn release() -> super::ReleasedPages {
        super::ReleasedPages::default()
    }
}

#[cfg(test)]
#[path = "startup_pages/tests.rs"]
mod tests;
