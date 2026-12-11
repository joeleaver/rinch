//! The shell half of `rinch_dom::perf`: what a painted frame records.
//!
//! `crates/rinch-dom/tests/it/perf_counter_baselines/` pins the style, text and
//! layout counters on a bare document; these pin the counters only the
//! desktop shell can fill — full-repaint reasons, the repainted area, hit
//! testing, the reactive runtime — through a real `RinchApp` on the software
//! painter, driving frames the way `RinchRuntime::paint` does:
//! `resolve_and_repaint`, `build_pixels`, `end_perf_frame`.
//!
//! Like the rinch-dom file, the numbers are exact: a fix that makes a path
//! cheaper updates them (that is its proof), and a counter that stops
//! counting fails instead of reading as a saving.
//!
//! - `helpers` — the row-and-panel page and a painted frame
//! - `frames` — full-repaint reasons, repainted regions, effect runs, totals
//! - `pointer_moves` — hit testing and hover on pointer moves, warm caches

mod frames;
mod helpers;
mod pointer_moves;
