//! Per-frame performance counters.
//!
//! Every [`NodeTree`](crate::NodeTree) carries a [`PerfCounters`] in its
//! `perf` field: a fixed array of plain `u64` counters, one per [`Counter`],
//! bumped by the style, layout, text, paint and hit-testing code as it runs.
//! They are always compiled in — an increment is a load and a store into a
//! `Cell` the tree already owns, with no allocation and no branch on a flag —
//! so a performance fix can be proven with a deterministic before/after
//! number instead of a timing that moves with the host's load.
//!
//! The counters are split into a **current frame** and two accumulators.
//! Whoever owns the frame loop — the desktop shell after each present, the
//! embed context after each `update`, a test whenever it likes — calls
//! [`PerfCounters::end_frame`], which folds the current frame into the
//! running total, keeps it as the last completed frame and starts a new one.
//! A document driven by nothing (a bare `RinchDocument` in a unit test) never
//! ends a frame, so [`PerfCounters::frame`] then simply accumulates
//! everything since the last [`PerfCounters::reset`].
//!
//! The `Time*Ns` counters are wall-clock nanoseconds summed over the frame.
//! They are measured with one `Instant::now()` pair per *phase call* — each
//! `resolve_styles`, `apply_stylo_styles_to_taffy`, `resolve_layout`, paint
//! and present — and never per node. A phase can run several times a frame
//! (every DOM insertion calls the two style phases synchronously), so that is
//! a handful of clock reads per insertion, not one per frame. They are the only
//! counters whose values are not deterministic.
//!
//! `RINCH_PERF` (any value) prints one summary line per ended frame to
//! stderr: the phase times and every non-zero counter. The variable is read
//! once per process ([`perf_env_enabled`]).
//!
//! Guide: `docs/src/guide/performance.md`.

use std::cell::Cell;
use std::fmt;
use std::sync::OnceLock;

mod counters;

pub use counters::Counter;

/// Why a frame was repainted in full. Stored by the shell when it throws its
/// previous frame away, and turned into the matching `repaint_full_*`
/// [`Counter`] when the frame is painted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FullRepaintReason {
    FirstFrame,
    Resize,
    Unattributed,
    RegionTooLarge,
    Restyle,
    Theme,
    Invalidated,
    Gpu,
}

impl FullRepaintReason {
    /// The `repaint_full_*` counter for this reason.
    pub const fn counter(self) -> Counter {
        match self {
            Self::FirstFrame => Counter::RepaintFullFirstFrame,
            Self::Resize => Counter::RepaintFullResize,
            Self::Unattributed => Counter::RepaintFullUnattributed,
            Self::RegionTooLarge => Counter::RepaintFullRegionTooLarge,
            Self::Restyle => Counter::RepaintFullRestyle,
            Self::Theme => Counter::RepaintFullTheme,
            Self::Invalidated => Counter::RepaintFullInvalidated,
            Self::Gpu => Counter::RepaintFullGpu,
        }
    }
}

/// Why the whole document was restyled; see the `full_restyle_*` counters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FullRestyleReason {
    Viewport,
    Theme,
    Stylesheet,
    Dpr,
    RootFontSize,
    RootLineHeight,
    MediaFonts,
}

impl FullRestyleReason {
    /// The `full_restyle_*` counter for this reason.
    pub const fn counter(self) -> Counter {
        match self {
            Self::Viewport => Counter::FullRestyleViewport,
            Self::Theme => Counter::FullRestyleTheme,
            Self::Stylesheet => Counter::FullRestyleStylesheet,
            Self::Dpr => Counter::FullRestyleDpr,
            Self::RootFontSize => Counter::FullRestyleRootFontSize,
            Self::RootLineHeight => Counter::FullRestyleRootLineHeight,
            Self::MediaFonts => Counter::FullRestyleMediaFonts,
        }
    }
}

/// A snapshot of every [`Counter`]: one frame's worth, or a running total.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct FrameStats {
    values: [u64; Counter::COUNT],
}

impl Default for FrameStats {
    fn default() -> Self {
        Self {
            values: [0; Counter::COUNT],
        }
    }
}

impl FrameStats {
    /// The value of one counter.
    #[inline]
    pub fn get(&self, counter: Counter) -> u64 {
        self.values[counter as usize]
    }

    /// Every counter with its value, in declaration order.
    pub fn iter(&self) -> impl Iterator<Item = (Counter, u64)> + '_ {
        Counter::ALL.iter().map(|&c| (c, self.get(c)))
    }

    /// True when every counter is zero.
    pub fn is_empty(&self) -> bool {
        self.values.iter().all(|&v| v == 0)
    }

    /// Add `other` into `self`, counter by counter.
    pub fn accumulate(&mut self, other: &FrameStats) {
        for (a, b) in self.values.iter_mut().zip(other.values.iter()) {
            *a = a.wrapping_add(*b);
        }
    }

    /// `self - earlier`, counter by counter (saturating), for a delta
    /// between two snapshots of the same accumulator.
    pub fn since(&self, earlier: &FrameStats) -> FrameStats {
        let mut out = FrameStats::default();
        for (i, v) in out.values.iter_mut().enumerate() {
            *v = self.values[i].saturating_sub(earlier.values[i]);
        }
        out
    }

    /// Every counter as a JSON object keyed by [`Counter::name`].
    pub fn to_json(&self) -> serde_json::Value {
        let map: serde_json::Map<String, serde_json::Value> = self
            .iter()
            .map(|(c, v)| (c.name().to_string(), serde_json::Value::from(v)))
            .collect();
        serde_json::Value::Object(map)
    }

    /// One line: the phase times in milliseconds, then every non-zero
    /// counter. What `RINCH_PERF` prints per frame.
    pub fn summary_line(&self) -> String {
        use std::fmt::Write;
        let ms = |c: Counter| self.get(c) as f64 / 1e6;
        let mut s = format!(
            "style {:.2}ms layout {:.2}ms paint {:.2}ms present {:.2}ms |",
            ms(Counter::TimeStyleNs),
            ms(Counter::TimeLayoutNs),
            ms(Counter::TimePaintNs),
            ms(Counter::TimePresentNs),
        );
        for (c, v) in self.iter() {
            let headline = matches!(
                c,
                Counter::TimeStyleNs
                    | Counter::TimeLayoutNs
                    | Counter::TimePaintNs
                    | Counter::TimePresentNs
            );
            if v == 0 || headline {
                continue;
            }
            if c.name().starts_with("time_") {
                let _ = write!(s, " {}={:.2}ms", c.name(), v as f64 / 1e6);
            } else {
                let _ = write!(s, " {}={}", c.name(), v);
            }
        }
        s
    }
}

impl fmt::Debug for FrameStats {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut m = f.debug_map();
        for (c, v) in self.iter() {
            if v != 0 {
                m.entry(&c.name(), &v);
            }
        }
        m.finish()
    }
}

/// The counters a [`NodeTree`](crate::NodeTree) carries. See the
/// [module docs](self).
///
/// The current frame lives in `Cell`s so the read-only paths (paint and hit
/// testing take `&NodeTree`) can count too.
pub struct PerfCounters {
    current: [Cell<u64>; Counter::COUNT],
    last_frame: FrameStats,
    total: FrameStats,
    frames: u64,
    prepared: u64,
    /// Which window's document this is, in its `RINCH_PERF` lines (#2657):
    /// `None` for the app's main window, whose lines keep the bare
    /// `[PERF] frame N:` form; `window 3` for another, `[PERF] window 3 frame
    /// N:`.
    label: Option<String>,
}

impl Default for PerfCounters {
    fn default() -> Self {
        Self {
            current: std::array::from_fn(|_| Cell::new(0)),
            last_frame: FrameStats::default(),
            total: FrameStats::default(),
            frames: 0,
            prepared: 0,
            label: None,
        }
    }
}

impl fmt::Debug for PerfCounters {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PerfCounters")
            .field("frame", &self.frame())
            .field("frames", &self.frames)
            .finish_non_exhaustive()
    }
}

impl PerfCounters {
    /// Add one to `counter` in the current frame.
    #[inline]
    pub fn bump(&self, counter: Counter) {
        self.add(counter, 1);
    }

    /// Add `n` to `counter` in the current frame.
    #[inline]
    pub fn add(&self, counter: Counter, n: u64) {
        let cell = &self.current[counter as usize];
        cell.set(cell.get().wrapping_add(n));
    }

    /// Add the `font-size-adjust` used sizes `layout_cx` searched for since
    /// it was last asked to the current frame (`Counter::SizeAdjustSearches`,
    /// #3781). Each layout context that can shape adjusted text reports
    /// through this when the work it was given ends, so a search is counted
    /// in the frame it happened in (#3835): `resolve_layout`, paint
    /// (`paint::paint_document`, `paint_subtree_at`), a restored text root
    /// (`text_residency`), and the app's frame end for the rest.
    pub fn count_size_adjust_searches<B: parley::Brush>(
        &self,
        layout_cx: &mut parley::LayoutContext<B>,
    ) {
        self.add(
            Counter::SizeAdjustSearches,
            layout_cx.take_size_adjust_searches(),
        );
    }

    /// Count one full-document restyle under `reason`.
    #[inline]
    pub fn full_restyle(&self, reason: FullRestyleReason) {
        self.bump(Counter::FullRestyles);
        self.bump(reason.counter());
    }

    /// Count one full repaint under `reason`.
    #[inline]
    pub fn full_repaint(&self, reason: FullRepaintReason) {
        self.bump(Counter::RepaintFull);
        self.bump(reason.counter());
    }

    /// Add the time elapsed since `start` to a `Time*Ns` counter.
    #[inline]
    pub fn add_elapsed(&self, counter: Counter, start: web_time::Instant) {
        self.add(counter, start.elapsed().as_nanos() as u64);
    }

    /// The current (not yet ended) frame's value of one counter.
    #[inline]
    pub fn get(&self, counter: Counter) -> u64 {
        self.current[counter as usize].get()
    }

    /// A snapshot of the current (not yet ended) frame.
    pub fn frame(&self) -> FrameStats {
        let mut out = FrameStats::default();
        for (v, c) in out.values.iter_mut().zip(self.current.iter()) {
            *v = c.get();
        }
        out
    }

    /// The last frame [`end_frame`](Self::end_frame) completed.
    pub fn last_frame(&self) -> FrameStats {
        self.last_frame
    }

    /// Every ended frame plus the current one, since the last
    /// [`reset`](Self::reset).
    pub fn total(&self) -> FrameStats {
        let mut t = self.total;
        t.accumulate(&self.frame());
        t
    }

    /// How many frames have ended since the last [`reset`](Self::reset),
    /// prepared frames ([`Counter::PreparedFrames`]) aside.
    pub fn frames(&self) -> u64 {
        self.frames
    }

    /// End the current frame: fold it into the total, keep it as
    /// [`last_frame`](Self::last_frame), zero the current frame, and return
    /// it. Prints [`FrameStats::summary_line`] to stderr when `RINCH_PERF`
    /// is set.
    pub fn end_frame(&mut self) -> FrameStats {
        let frame = self.frame();
        for c in &self.current {
            c.set(0);
        }
        self.total.accumulate(&frame);
        self.last_frame = frame;
        let counted = self.count_frame(&frame);
        // The line is built only to be printed: a frame with `RINCH_PERF`
        // unset formats nothing (#3316; it was a dozen allocations a frame).
        if perf_env_enabled() {
            eprintln!("{}", self.frame_line(&frame, counted));
        }
        frame
    }

    /// Count `frame` as a presented frame, or as a prepared one when it
    /// counts [`Counter::PreparedFrames`] (#2633), each numbered in its own
    /// sequence; returns which it was and its number, for
    /// [`frame_line`](Self::frame_line).
    fn count_frame(&mut self, frame: &FrameStats) -> (&'static str, u64) {
        if frame.get(Counter::PreparedFrames) > 0 {
            self.prepared += 1;
            ("prepared", self.prepared)
        } else {
            self.frames += 1;
            ("frame", self.frames)
        }
    }

    /// The `RINCH_PERF` line of a frame [`count_frame`](Self::count_frame)
    /// counted: `[PERF] frame N: …` or `[PERF] prepared N: …`.
    fn frame_line(&self, frame: &FrameStats, (kind, n): (&'static str, u64)) -> String {
        match &self.label {
            Some(label) => format!("[PERF] {label} {kind} {n}: {}", frame.summary_line()),
            None => format!("[PERF] {kind} {n}: {}", frame.summary_line()),
        }
    }

    /// Name the window this document is in, for its `RINCH_PERF` lines
    /// (#2657): `Some("window 3")` makes them `[PERF] window 3 frame N:` and
    /// `[PERF] window 3 prepared N:`; `None` (the default, the main window's)
    /// keeps `[PERF] frame N:`. Kept across [`Self::reset`].
    pub fn set_label(&mut self, label: Option<String>) {
        self.label = label;
    }

    /// The label [`Self::set_label`] gave.
    pub fn label(&self) -> Option<&str> {
        self.label.as_deref()
    }

    /// How many prepared frames (painted for a hidden window, not presented,
    /// [`Counter::PreparedFrames`]) have ended since the last
    /// [`reset`](Self::reset).
    pub fn prepared(&self) -> u64 {
        self.prepared
    }

    /// Zero everything: the current frame, the last frame, the total and the
    /// frame count.
    pub fn reset(&mut self) {
        let label = self.label.take();
        *self = Self::default();
        self.label = label;
    }
}

/// Whether `RINCH_PERF` is set. Read once per process and cached.
pub fn perf_env_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os("RINCH_PERF").is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Count `frame` on `p` and give its line, as `end_frame` prints it.
    fn line(p: &mut PerfCounters, frame: &FrameStats) -> String {
        let counted = p.count_frame(frame);
        p.frame_line(frame, counted)
    }

    /// Another window's lines name it, and are numbered in its own sequence;
    /// the main window's keep the bare form (#2657).
    #[test]
    fn a_labelled_documents_lines_name_its_window() {
        let mut main = PerfCounters::default();
        let mut other = PerfCounters::default();
        other.set_label(Some("window 3".into()));
        assert!(line(&mut main, &FrameStats::default()).starts_with("[PERF] frame 1: "));
        assert!(line(&mut other, &FrameStats::default()).starts_with("[PERF] window 3 frame 1: "));
        assert!(line(&mut other, &FrameStats::default()).starts_with("[PERF] window 3 frame 2: "));
        other.bump(Counter::PreparedFrames);
        let prepared = other.frame();
        assert!(line(&mut other, &prepared).starts_with("[PERF] window 3 prepared 1: "));
        other.reset();
        assert_eq!(other.label(), Some("window 3"), "kept across a reset");
    }

    /// A prepared frame (#2633) has a line and a count of its own, and is
    /// not one of the presented `frames`.
    #[test]
    fn a_prepared_frame_is_counted_and_printed_apart() {
        let mut p = PerfCounters::default();
        p.bump(Counter::PaintFrames);
        p.bump(Counter::PreparedFrames);
        let frame = p.frame();
        assert!(line(&mut p, &frame).starts_with("[PERF] prepared 1: "));
        assert_eq!((p.frames(), p.prepared()), (0, 1));
        let presented = FrameStats::default();
        assert!(line(&mut p, &presented).starts_with("[PERF] frame 1: "));
        assert_eq!((p.frames(), p.prepared()), (1, 1));
        p.bump(Counter::PreparedFrames);
        p.end_frame();
        assert_eq!((p.frames(), p.prepared()), (1, 2));
    }

    #[test]
    fn names_are_unique_and_round_trip() {
        let mut seen = std::collections::HashSet::new();
        for &c in Counter::ALL {
            assert!(seen.insert(c.name()), "duplicate counter name {}", c.name());
            assert_eq!(Counter::from_name(c.name()), Some(c));
            assert_eq!(Counter::ALL[c as usize], c, "discriminant is the index");
        }
    }

    #[test]
    fn end_frame_moves_the_frame_into_last_and_total() {
        let mut p = PerfCounters::default();
        p.add(Counter::ElementsCascaded, 3);
        p.bump(Counter::HitTests);
        assert_eq!(p.frame().get(Counter::ElementsCascaded), 3);
        let f = p.end_frame();
        assert_eq!(f.get(Counter::ElementsCascaded), 3);
        assert_eq!(p.frame().get(Counter::ElementsCascaded), 0);
        assert_eq!(p.last_frame().get(Counter::HitTests), 1);
        p.add(Counter::ElementsCascaded, 2);
        assert_eq!(p.total().get(Counter::ElementsCascaded), 5);
        assert_eq!(p.frames(), 1);
        p.reset();
        assert!(p.total().is_empty());
        assert_eq!(p.frames(), 0);
    }

    #[test]
    fn json_has_every_counter() {
        let mut p = PerfCounters::default();
        p.bump(Counter::RepaintFullGpu);
        let j = p.end_frame().to_json();
        let obj = j.as_object().unwrap();
        assert_eq!(obj.len(), Counter::COUNT);
        assert_eq!(obj["repaint_full_gpu"], 1);
    }
}
