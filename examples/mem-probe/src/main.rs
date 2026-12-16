//! Measures rinch's memory while it draws (the memory investigation of
//! 2026-12-02, `docs/internals/memory.md`).
//!
//! The probe opens one window on a scene, waits for it to settle, then takes
//! the scene's steps (scroll a screen, switch a section, resize) one every
//! `--period` ms. Before each step it prints a JSON line with the memory the
//! step before left: the live heap and its high-water mark during the step
//! (a counting allocator around glibc's), what glibc holds (`mallinfo2`),
//! and RSS with its own high-water mark (`/proc/self/status`). The last line
//! says how much RSS `malloc_trim` gave back: memory glibc kept, free.
//!
//! ```text
//! scripts/isolated-session.sh --kwin --width 3840 --height 2160 -- \
//!     target/release/mem-probe --scene text
//! RINCH_RENDERER=software target/release/mem-probe --scene text
//! ```
//!
//! `--nodes ROWS` measures memory per DOM node instead, headless: it builds
//! a list document of `ROWS` rows and prints one JSON line (`nodes.rs`).
//!
//! `--high-water ROWS` measures what a document keeps of nodes it freed,
//! headless (`high_water.rs`, issue #3231).
//!
//! `--overflow none|auto|hidden|clip [--rows N] [--transform CSS]` measures
//! what making a window-sized grid an overflow container costs the heap,
//! headless (`overflow.rs`, issues #3660 and #3737).
//!
//! `--text-residency text|markup|zoo [--scrolls N]` measures the shaped
//! text a document holds, by why it is unseen, headless (`residency.rs`).
//!
//! `--theme-sheets small|zoo --install whole|on-demand` measures the heap a
//! theme's stylesheets take, installed whole or as elements use them,
//! headless (`theme_sheets.rs`, issue #3315).
//!
//! `--scene monitor` is a system monitor's window, sampled at fixed points
//! of its scene with VRAM, GTT, wgpu's allocations, resident memory by
//! mapping and glibc's arenas (`monitor.rs`, `monitor_probe.rs`); it steps
//! once a second, `--period 20` fills its history in seconds.
//!
//! With `--features dhat-heap` the heap is dhat's, which also writes
//! `dhat-heap.json`: every allocation site with its bytes at the heap's peak
//! and at the end (`examples/mem-probe/dhat-top.py` lists them).
//!
//! Linux only (`mallinfo2`, `/proc/self`, `clear_refs`); elsewhere it builds
//! and says so.

#[cfg(all(target_os = "linux", not(feature = "dhat-heap")))]
mod alloc;
#[cfg(target_os = "linux")]
mod gpu_mem;
#[cfg(target_os = "linux")]
mod heap;
#[cfg(target_os = "linux")]
mod high_water;
#[cfg(target_os = "linux")]
mod maps;
#[cfg(target_os = "linux")]
mod monitor;
#[cfg(target_os = "linux")]
mod monitor_probe;
#[cfg(target_os = "linux")]
mod nodes;
#[cfg(target_os = "linux")]
mod overflow;
#[cfg(target_os = "linux")]
mod probe;
#[cfg(target_os = "linux")]
mod residency;
#[cfg(target_os = "linux")]
mod sample;
#[cfg(target_os = "linux")]
mod scenes;
#[cfg(target_os = "linux")]
mod theme_sheets;

#[cfg(target_os = "linux")]
fn main() {
    probe::main();
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("mem-probe reads glibc's and Linux's own counters: it runs on Linux only");
    std::process::exit(2);
}
