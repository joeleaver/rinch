//! The `monitor` scene's driver: it samples at fixed points of the scene,
//! never at wall-clock times, so a run in fast mode (`--period 20`) and one
//! at the app's own pace (one step a second) measure the same scene.
//!
//! - A `series` line every [`SERIES_EVERY`] steps: the usual sample plus
//!   VRAM and GTT (DRM fdinfo), wgpu's allocator totals and its allocations
//!   by label (Vello's buffers among them, so their sizes over time show
//!   what fills up).
//! - A `detail` line at the four points the study compares: `start` (the
//!   window settled, the history empty), `filled` (the history just full),
//!   `end` (it has scrolled twice its length) and `trimmed` (after
//!   `malloc_trim`): resident memory by mapping (`maps.rs`), glibc's arenas
//!   (`malloc_info`), every DRM client and every wgpu allocation label.
//!
//! At a step with both, the `series` line and the `detail` line share one
//! sample. The first sample's `hwm_kb` is the process's own high-water mark
//! since it started; each later one covers the steps since the sample before
//! it ([`SERIES_EVERY`] of them), and `trimmed`'s covers the trim.

use crate::gpu_mem::{self, AllocSummary};
use crate::maps;
use crate::monitor::{HISTORY, STEPS};
use crate::sample::Sample;
use rinch::prelude::*;
use std::cell::Cell;

/// Steps between two `series` lines.
pub const SERIES_EVERY: usize = 15;
/// Wall time the window gets to settle before the first sample: the GPU
/// renderer's start, the first layout and frames.
const SETTLE_MS: u32 = 3000;

pub fn drive(renderer: String, period: u32) {
    let settle = (SETTLE_MS / period.max(1)).max(8) as usize;
    let tick = Cell::new(0usize);
    let _ = set_interval(period, move || {
        let t = tick.get();
        tick.set(t + 1);
        if t < settle {
            return;
        }
        // Step `i` has been taken `i` times: the sample before step `i` is
        // the scene after `i` points.
        let i = t - settle;
        let series = i.is_multiple_of(SERIES_EVERY) || i == STEPS;
        let point = match i {
            0 => Some("start"),
            HISTORY => Some("filled"),
            STEPS => Some("end"),
            _ => None,
        };
        if series || point.is_some() {
            if let Some(point) = point {
                mark(point);
            }
            // One sample for both lines, taken before either resets the
            // peaks: a detail sampled after its series line's reset had a
            // high-water mark of no time at all.
            let s = Sample::now();
            if series {
                line(&renderer, i, &s);
            }
            if let Some(point) = point {
                detail(&renderer, point, i, &s);
            }
            Sample::reset_peaks();
        }
        if i < STEPS {
            crate::scenes::step(crate::scenes::Scene::Monitor, i);
            return;
        }
        let trimmed = crate::sample::trim();
        println!(
            "{{\"scene\":\"monitor\",\"renderer\":\"{renderer}\",\"step\":\"trim\",\"rss_freed_by_trim_kb\":{trimmed}}}"
        );
        mark("trimmed");
        detail(&renderer, "trimmed", i, &Sample::now());
        crate::heap::finish();
        rinch::exit();
    });
}

/// A `series` line: the scene after `points` points, sampled in `s`.
fn line(renderer: &str, points: usize, s: &Sample) {
    let drm = gpu_mem::drm_clients();
    let alloc = gpu_mem::alloc_summary();
    println!(
        "{{\"scene\":\"monitor\",\"renderer\":\"{renderer}\",\"step\":\"series\",\"points\":{points},{},\
         \"vram_kb\":{},\"gtt_kb\":{},{},\"labels\":{}}}",
        s.json(),
        gpu_mem::drm_sum_json(&drm, "drm-memory-vram"),
        gpu_mem::drm_sum_json(&drm, "drm-memory-gtt"),
        alloc.as_ref().map_or_else(
            || "\"wgpu_allocated_kb\":null".into(),
            AllocSummary::totals_json
        ),
        alloc
            .as_ref()
            .map_or_else(|| "[]".into(), AllocSummary::labels_json),
    );
}

/// A `detail` line at one of the study's fixed points, sampled in `s`.
fn detail(renderer: &str, point: &str, points: usize, s: &Sample) {
    let maps = maps::breakdown();
    let arenas = maps::malloc_arenas();
    let drm = gpu_mem::drm_clients();
    let alloc = gpu_mem::alloc_summary();
    println!(
        "{{\"scene\":\"monitor\",\"renderer\":\"{renderer}\",\"step\":\"detail\",\"point\":\"{point}\",\
         \"points\":{points},{},\"maps\":{},\"malloc\":{},\"drm\":{},{},\"labels\":{}}}",
        s.json(),
        maps.json(16),
        maps::arenas_json(&arenas),
        gpu_mem::drm_json(&drm),
        alloc.as_ref().map_or_else(
            || "\"wgpu_allocated_kb\":null".into(),
            AllocSummary::totals_json
        ),
        alloc
            .as_ref()
            .map_or_else(|| "[]".into(), AllocSummary::labels_json),
    );
}

/// Marks `point` in `bo_trace`'s log (`BO_TRACE`, `bo-trace/`), so its
/// report can say which buffer objects were live there.
fn mark(point: &str) {
    use std::io::Write as _;
    let Some(path) = std::env::var_os("BO_TRACE") else {
        return;
    };
    if let Ok(mut f) = std::fs::OpenOptions::new().append(true).open(path) {
        let _ = writeln!(f, "# mark {point}");
    }
}
