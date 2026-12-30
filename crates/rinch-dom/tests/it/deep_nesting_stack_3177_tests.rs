//! A deep tree is laid out and painted on a 2 MiB stack (#3177).
//!
//! Layout and paint recurse once per level of the tree, so the stack a tree
//! needs is its depth times the bytes each level holds: Taffy's algorithm for
//! the box (`compute_flexbox_layout` → `compute_preliminary` →
//! `determine_flex_base_size` → the child, and block's and grid's
//! counterparts), rinch's glue (`LayoutView::compute_uncached`) and paint's
//! walk (`paint_children_with_stacking` → `paint_node` →
//! `paint_node_unmasked` → `paint_element`). In a debug build a level of
//! nested flex boxes held 13.1 KB in layout and 12.6 KB in paint, block 19.3
//! KB and grid 29.7 KB in layout, so 140 nested flex boxes overflowed a
//! spawned thread's default 2 MiB stack. Each of those functions now keeps
//! only what is live across the call into the level below; the measurements
//! are in `docs/internals/paint-and-damage.md` ("Stack depth of layout, paint and hit testing").
//!
//! Each test builds a chain of [`DEPTH`] boxes of one kind with a line of text
//! at the bottom, and lays it out and paints it on a thread of [`STACK`]
//! bytes. An overflow aborts the whole test program (a guard-page fault, not a
//! panic), which is a failure CI reports. Chrome's HTML parser stops nesting
//! at 512 levels; 256 is what fits a debug build's 2 MiB stack with margin
//! for every kind here, and a release build fits 512.

use peniko::Brush;
use rinch_core::dom::{DomContent, DomTree, NodeId};
use rinch_dom::RinchDocument;
use rinch_dom::paint::skia_painter::TinySkiaPainter;

/// Levels of nesting.
const DEPTH: usize = 256;
/// The thread's stack: Rust's default for a spawned thread.
const STACK: usize = 2 << 20;

/// Lays out and paints `DEPTH` nested boxes styled `style` on a `STACK`-byte
/// thread, and checks that the text at the bottom was laid out (its box got a
/// height, where `boxed`) and painted.
fn lay_out_and_paint_nested(style: &'static str, boxed: bool) {
    std::thread::Builder::new()
        .stack_size(STACK)
        .spawn(move || {
            let (mut doc, at) = nested(DEPTH, style);
            let innermost = doc.tree.get(at.0).expect("the innermost box");
            assert!(
                !boxed || innermost.layout.height > 0.0,
                "the text at the bottom of {style:?} was laid out: {:?}",
                innermost.layout
            );
            let mut painter = TinySkiaPainter::new(400, 300);
            // A fresh pixmap is transparent black: start from white, so only
            // the painted text makes a pixel that is not.
            painter.fill_white();
            let mut layout_cx = parley::LayoutContext::<Brush>::new();
            rinch_dom::paint::paint_document(
                &doc.tree,
                &mut painter,
                1.0,
                (400.0, 300.0),
                &mut doc.font_cx,
                &mut layout_cx,
            );
            assert!(
                painter
                    .pixels()
                    .chunks(4)
                    .any(|p| p[..3] != [255, 255, 255]),
                "the text at the bottom of {style:?} was painted"
            );
        })
        .expect("spawn")
        .join()
        .expect("laid out and painted");
}

#[test]
fn nested_flex_boxes_fit_a_2_mib_stack() {
    lay_out_and_paint_nested("display: flex", true);
}

#[test]
fn nested_blocks_fit_a_2_mib_stack() {
    lay_out_and_paint_nested("display: block", true);
}

#[test]
fn nested_grids_fit_a_2_mib_stack() {
    lay_out_and_paint_nested("display: grid", true);
}

/// Every level a stacking context: paint walks each one's sequence
/// (`paint_stacking_children` → `paint_sequence_entry`).
#[test]
fn nested_stacking_contexts_fit_a_2_mib_stack() {
    lay_out_and_paint_nested("position: relative; z-index: 0", true);
}

/// Every level clips its children, as a scroller or a card does. One pixel
/// of padding a level leaves the innermost box 400 - 256 = 144px for the text.
#[test]
fn nested_clipping_flex_boxes_fit_a_2_mib_stack() {
    lay_out_and_paint_nested("display: flex; overflow: hidden; padding-left: 1px", true);
}

/// Every level `display: contents`: no box of its own, so paint takes the
/// zero-area branch (`node_paint::degenerate`) on each level.
#[test]
fn nested_contents_boxes_fit_a_2_mib_stack() {
    lay_out_and_paint_nested("display: contents", false);
}

/// Every level a real box collapsed to no height, its text overflowing it:
/// paint takes `node_paint::degenerate`'s zero-box branch on each level, the
/// deepest per-level paint path the probe below measures (#3554).
#[test]
fn nested_zero_height_boxes_fit_a_2_mib_stack() {
    lay_out_and_paint_nested("height: 0", false);
}

/// Every level outside the damage (#3554): paint skips each box's own drawing
/// and goes down to its children by another way than the drawing path
/// (`node_paint::skips_outside_dirty`), so that way's
/// frames are held once per level too.
#[test]
fn nested_blocks_outside_the_damage_fit_a_2_mib_stack() {
    std::thread::Builder::new()
        .stack_size(STACK)
        .spawn(|| {
            let (mut doc, _) = nested(DEPTH, "display: block");
            let mut painter = TinySkiaPainter::new(400, 300);
            painter.fill_white();
            doc.tree.perf.reset();
            paint_outside_damage(&mut doc, &mut painter);
            let visited = doc
                .tree
                .perf
                .end_frame()
                .get(rinch_dom::perf::Counter::PaintNodesVisited);
            // The cull answers for the top of the chain without visiting it:
            // asked of a node, it looks at up to 128 nodes below it
            // (`zero_box::PAINTS_NOTHING_BUDGET`), and past that lets paint
            // visit. So the walk visits the deepest 129 levels of 256.
            assert!(
                visited > 100,
                "positive control: the walk went down the chain ({visited} nodes visited)"
            );
            assert!(
                painter
                    .pixels()
                    .chunks(4)
                    .all(|p| p[..3] == [255, 255, 255]),
                "nothing outside the damage was drawn"
            );
        })
        .expect("spawn")
        .join()
        .expect("painted");
}

/// `depth` nested boxes styled `style` with a line of text at the bottom,
/// laid out: `(doc, innermost)`.
fn nested(depth: usize, style: &str) -> (RinchDocument, NodeId) {
    let mut doc = RinchDocument::new();
    let mut at = doc.body();
    for _ in 0..depth {
        let d = doc.create_element("div");
        doc.set_attribute(d, "style", style);
        doc.append_child(at, d);
        at = d;
    }
    let text = doc.create_text("deep");
    doc.append_child(at, text);
    doc.resolve_layout(400.0, 300.0);
    (doc, at)
}

/// Paints `doc` with only a strip at the bottom of the viewport damaged, below
/// the chain's one line: every box of the chain is outside the damage.
fn paint_outside_damage(doc: &mut RinchDocument, painter: &mut TinySkiaPainter) {
    let mut layout_cx = parley::LayoutContext::<Brush>::new();
    rinch_dom::paint::set_dirty_region(Some(peniko::kurbo::Rect::new(0.0, 250.0, 400.0, 300.0)));
    rinch_dom::paint::paint_document(
        &doc.tree,
        painter,
        1.0,
        (400.0, 300.0),
        &mut doc.font_cx,
        &mut layout_cx,
    );
    rinch_dom::paint::set_dirty_region(None);
}

/// The probe behind the bytes-per-level table in `docs/internals/paint-and-damage.md`
/// ("Stack depth of layout, paint and hit testing"): for each kind of box, the peak stack of laying out
/// and of painting [`PROBE_DEPTHS`]' two depths, and the difference over the levels between
/// them. Ignored, as it measures rather than checks; run it in both profiles:
///
/// ```text
/// cargo test -p rinch-dom --test it probe_stack_per_level -- --ignored --nocapture
/// cargo test -p rinch-dom --test it --release probe_stack_per_level -- --ignored --nocapture
/// ```
///
/// It fills the unused part of a large thread's stack with a byte pattern, runs the
/// operation, and finds the deepest byte the operation overwrote. That reads and writes the
/// thread's own stack mapping below the stack pointer, which is mapped but owned by no Rust
/// value: fine for a measurement on x86-64 Linux, and why this is a probe and not a test.
#[test]
#[ignore = "a measurement, not a check: prints bytes per level"]
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn probe_stack_per_level() {
    for (name, style) in [
        ("flex", "display: flex"),
        ("block", "display: block"),
        ("grid", "display: grid"),
        ("stacking contexts", "position: relative; z-index: 0"),
        // Shrink-to-fit boxes: each level's width comes from its content, so layout also
        // recurses through the intrinsic width (`determine_content_based_container_width`).
        ("floats", "float: left"),
        ("absolutely positioned", "position: absolute"),
        // No box at any level: paint goes down through `paint_degenerate_box` (#3554).
        ("contents", "display: contents"),
        ("zero height", "height: 0"),
    ] {
        let [(layout_lo, paint_lo), (layout_hi, paint_hi)] = PROBE_DEPTHS.map(|depth| {
            std::thread::Builder::new()
                .stack_size(PROBE_STACK)
                .spawn(move || probe_nested(style, depth))
                .expect("spawn")
                .join()
                .expect("probed")
        });
        let levels = PROBE_DEPTHS[1] - PROBE_DEPTHS[0];
        println!(
            "{name}: layout {} bytes/level (peak {layout_lo} at {}, {layout_hi} at {}), \
             paint {} bytes/level (peak {paint_lo}, {paint_hi})",
            (layout_hi - layout_lo) / levels,
            PROBE_DEPTHS[0],
            PROBE_DEPTHS[1],
            (paint_hi - paint_lo) / levels,
        );
    }
    // Both deeper than the 128 levels the cull answers for without a visit
    // (see `nested_blocks_outside_the_damage_fit_a_2_mib_stack`), so the
    // difference is 100 visited levels.
    let damage_depths = [200, 300];
    let [lo, hi] = damage_depths.map(|depth| {
        std::thread::Builder::new()
            .stack_size(PROBE_STACK)
            .spawn(move || {
                let (mut doc, _) = nested(depth, "display: block");
                let mut painter = TinySkiaPainter::new(400, 300);
                peak_stack(|| paint_outside_damage(&mut doc, &mut painter))
            })
            .expect("spawn")
            .join()
            .expect("probed")
    });
    println!(
        "block, outside the damage: paint {} bytes/level (peak {lo} at {}, {hi} at {})",
        (hi - lo) / (damage_depths[1] - damage_depths[0]),
        damage_depths[0],
        damage_depths[1],
    );
}

/// The two depths [`probe_stack_per_level`] measures.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
const PROBE_DEPTHS: [usize; 2] = [100, 300];
/// The probe thread's stack, far more than either depth needs in a debug build.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
const PROBE_STACK: usize = 64 << 20;
/// The part of that stack the probe fills: below the probe's own frame, and above the guard
/// page with room to spare.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
const PROBE_FILL: usize = 48 << 20;

/// Builds `depth` nested boxes styled `style`, and returns the peak stack (bytes below the
/// probe's frame) of laying them out and of painting them.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn probe_nested(style: &str, depth: usize) -> (usize, usize) {
    let mut doc = RinchDocument::new();
    let mut at = doc.body();
    for _ in 0..depth {
        let d = doc.create_element("div");
        doc.set_attribute(d, "style", style);
        doc.append_child(at, d);
        at = d;
    }
    let text = doc.create_text("deep");
    doc.append_child(at, text);
    let layout = peak_stack(|| doc.resolve_layout(400.0, 300.0));
    let mut painter = TinySkiaPainter::new(400, 300);
    let mut layout_cx = parley::LayoutContext::<Brush>::new();
    let paint = peak_stack(|| {
        rinch_dom::paint::paint_document(
            &doc.tree,
            &mut painter,
            1.0,
            (400.0, 300.0),
            &mut doc.font_cx,
            &mut layout_cx,
        )
    });
    (layout, paint)
}

/// The deepest stack `f` reaches, in bytes below this function's frame.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[inline(never)]
fn peak_stack(f: impl FnOnce()) -> usize {
    const PATTERN: u8 = 0xa5;
    let marker = 0u8;
    let top = std::hint::black_box(&marker as *const u8 as usize);
    // Leave this frame and the calls below it room before the filled part starts.
    let start = top - (16 << 10);
    let end = top - PROBE_FILL;
    // SAFETY: [end, start) lies inside this thread's PROBE_STACK-byte stack mapping, below
    // the stack pointer, where no live frame is. (A signal handled on this thread would
    // write there too; it can only make the reading larger.)
    unsafe {
        for a in end..start {
            std::ptr::write_volatile(a as *mut u8, PATTERN);
        }
    }
    f();
    // An operation that stayed within the unfilled 16 KiB reads as 0. A 0 at
    // the lower depth only makes the difference per level meaningless: read
    // the peaks too.
    // SAFETY: as above; the frames `f` pushed have returned.
    (end..start)
        .find(|&a| unsafe { std::ptr::read_volatile(a as *const u8) } != PATTERN)
        .map_or(0, |deepest| top - deepest)
}
