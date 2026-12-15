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
//! are in `docs/internals/paint-and-damage.md` ("Stack depth of layout and paint").
//!
//! Each test builds a chain of [`DEPTH`] boxes of one kind with a line of text
//! at the bottom, and lays it out and paints it on a thread of [`STACK`]
//! bytes. An overflow aborts the whole test program (a guard-page fault, not a
//! panic), which is a failure CI reports. Chrome's HTML parser stops nesting
//! at 512 levels; 256 is what fits a debug build's 2 MiB stack with margin
//! for every kind here, and a release build fits 512.

use peniko::Brush;
use rinch_core::dom::{DomContent, DomTree};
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
            let mut doc = RinchDocument::new();
            let mut at = doc.body();
            for _ in 0..DEPTH {
                let d = doc.create_element("div");
                doc.set_attribute(d, "style", style);
                doc.append_child(at, d);
                at = d;
            }
            let text = doc.create_text("deep");
            doc.append_child(at, text);
            doc.resolve_layout(400.0, 300.0);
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
