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
//! With `--features dhat-heap` the heap is dhat's, which also writes
//! `dhat-heap.json`: every allocation site with its bytes at the heap's peak
//! and at the end (`scripts/dhat-top.py` lists them).

#[cfg(not(feature = "dhat-heap"))]
mod alloc;
mod heap;
mod sample;
mod scenes;

use rinch::prelude::*;
use sample::Sample;
use scenes::Scene;
use std::cell::Cell;

/// Frames before the first sample: the first layout, image decodes, fonts.
const SETTLE_TICKS: usize = 8;

fn main() {
    heap::start();
    let mut scene = Scene::Text;
    let mut period = 250u32;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let value = args
            .next()
            .unwrap_or_else(|| usage(&format!("{arg} needs a value")));
        match arg.as_str() {
            "--scene" => {
                scene = Scene::named(&value).unwrap_or_else(|| usage(&format!("no scene {value}")))
            }
            "--period" => period = value.parse().unwrap_or_else(|_| usage("--period takes ms")),
            other => usage(&format!("unknown argument {other}")),
        }
    }
    let renderer = std::env::var("RINCH_RENDERER").unwrap_or_else(|_| "default".into());
    let theme = ThemeProviderProps {
        primary_color: Some("blue".into()),
        ..Default::default()
    };
    if scene == Scene::Zoo {
        rinch::setup_theme_css(&theme);
    }
    let app = App::new(move |scope| {
        let root = scenes::build(scene, scope);
        drive(scene, renderer.clone(), period);
        root
    })
    .title("mem-probe")
    .size(1280, 800);
    let app = if scene == Scene::Zoo {
        app.theme(theme)
    } else {
        app
    };
    app.run();
}

/// Ticks every `period` ms: settles, then samples and steps.
fn drive(scene: Scene, renderer: String, period: u32) {
    let tick = Cell::new(0usize);
    let print = move |step: &str, s: &Sample| {
        println!(
            "{{\"scene\":\"{}\",\"renderer\":\"{renderer}\",\"step\":\"{step}\",{}}}",
            scene.name(),
            s.json()
        );
    };
    // The interval runs until the probe exits.
    let _ = set_interval(period, move || {
        let t = tick.get();
        tick.set(t + 1);
        if t < SETTLE_TICKS {
            return;
        }
        let i = t - SETTLE_TICKS;
        let sample = Sample::now();
        Sample::reset_peaks();
        if i == 0 {
            print("settled", &sample);
        } else {
            print(&format!("{}", i - 1), &sample);
        }
        if i < scene.steps() {
            scenes::step(scene, i);
        } else {
            let trimmed = sample::trim();
            println!(
                "{{\"scene\":\"{}\",\"step\":\"trim\",\"rss_freed_by_trim_kb\":{trimmed},{}}}",
                scene.name(),
                Sample::now().json()
            );
            heap::finish();
            rinch::exit();
        }
    });
}

fn usage(msg: &str) -> ! {
    eprintln!("mem-probe: {msg}");
    eprintln!(
        "usage: mem-probe [--scene text|images|editor|zoo|resize|gallery|notes] [--period MS]"
    );
    std::process::exit(2);
}
