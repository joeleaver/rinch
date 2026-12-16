//! Performance regression scenarios at the shell: idle, keyed `for`, scrolling,
//! dragging, theme and scale changes, and one scenario per full-repaint reason.
//!
//! Each drives a real `RinchApp` on the software painter the way the desktop
//! runtime does (`perf_expect`: `AboutToWait`, then the paint the loop asked
//! for) and asserts the **whole** frame — every non-timing counter exact,
//! anything unlisted `0` (#877's contract). A scenario that does unexpected
//! work is pinned as it is and says so in its doc: the pin is a finding, not an
//! endorsement, and the fix that removes the work updates the number.
//!
//! Each scenario also carries a **positive control**: the counter that proves
//! it did the thing it names (a repaint for a repaint, a moved row for a move).
//! Without one, an idle scenario that accidentally painted nothing because it
//! never mounted would pass as a perfect idle.
//!
//! The editor's scenarios are in `perf_regression_editor_tests.rs`; the
//! document-level ones are `crates/rinch-dom/tests/it/perf_regression_scenarios.rs`.
//! A failure prints the frame it saw, ready to paste; `PERF_BASELINE_PRINT=1`
//! prints every frame:
//!
//! ```text
//! PERF_BASELINE_PRINT=1 cargo test -p rinch --lib perf_regression -- --nocapture --test-threads=1
//! ```
//!
//! No number here moves with the host's font set, and that takes two things.
//! Line boxes are declared (`line-height`, fixed heights), which pins the
//! vertical axis. Every app is built with `perf_expect::new_app`, whose
//! `sans-serif` is the bundled Inter, and every run of text is set in
//! `sans-serif`, which pins the horizontal one. A declared line box alone does
//! **not** make a width, a caret step or a repainted area font-independent:
//! the editor's ArrowRight repainted 608 px on one host and 640 on CI before
//! the font was bundled.
//!
//! The scenarios are grouped by what they exercise:
//!
//! - `helpers` — the row page, input helpers, the idle turn count, a wheel notch
//! - `color_scheme` — a change of the colour scheme under a following theme
//! - `idle` — an idle app, a focused input, a paused animation, idle viewports
//! - `loaders_and_drawers` — a running `Loader`, a closed `Drawer` full of content
//! - `keyed_for` — a keyed `for` of 200 rows
//! - `scroll` — wheel and line scrolling, rows in a scrolled scroller
//! - `pointer` — drag moves, a relayout under a still pointer, a shadowed card
//! - `popovers` — a press with only closed popovers mounted (#3663)
//! - `repaint` — every full-repaint reason, theme and scale, a partial relayout
//! - `restyle` — late class rules and swapped HTML views
//! - `stacking_contexts` — paint-order changes and identity transforms
//! - `wakes` — a wake whose work changed nothing

mod color_scheme;
mod helpers;
mod idle;
mod keyed_for;
mod loaders_and_drawers;
mod pointer;
mod popovers;
mod repaint;
mod restyle;
mod scroll;
mod stacking_contexts;
mod wakes;
