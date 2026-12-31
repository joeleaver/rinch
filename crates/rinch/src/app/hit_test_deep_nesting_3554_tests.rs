//! A deep tree is hit-tested on a 2 MiB stack (#3554).
//!
//! The hit test recurses once per level of the tree, as layout and paint do
//! (#3177): [`hit_test_node`] enters each child through a call to itself, from
//! a stacking root's sequence or from a plain box's children. So the stack a
//! probe needs is the tree's depth times the bytes each level holds while the
//! levels below it are probed. The measurements are in
//! `docs/internals/paint-and-damage.md` ("Stack depth of layout, paint and hit testing").
//!
//! Each test builds a chain of [`DEPTH`] boxes of one kind with a line of text
//! at the bottom, and hit-tests the text, then runs the scrollbar search over
//! it, on a thread of [`STACK`] bytes. An overflow aborts the whole test
//! program (a guard-page fault, not a panic), which is a failure CI reports.
//! Layout and paint fit 256 levels of every kind in a debug build's 2 MiB
//! stack (`rinch-dom`'s `deep_nesting_stack_3177_tests`); the hit test has to
//! as well, or a deep tree that renders cannot be clicked.

#[cfg(doc)]
use super::walk::hit_test_node;
use super::{find_scrollbar_hit, hit_test, surface_map};
use rinch_core::dom::{DomContent, DomTree, NodeId};
use rinch_dom::RinchDocument;

/// Levels of nesting.
const DEPTH: usize = 256;
/// The thread's stack: Rust's default for a spawned thread.
const STACK: usize = 2 << 20;

/// `depth` nested boxes styled `style` under the body, with a line of text in
/// the innermost, laid out: `(doc, innermost, text)`.
///
/// `phased`: the chain hangs from a box pulled up over its earlier sibling by
/// a negative margin, so the body's in-flow run is painted in Appendix E
/// phases (#2276) and the walk goes down the chain's blocks as members of
/// that run (`PhasedRun::member`), not through `hit_test_node`.
fn nested(style: &str, depth: usize, phased: bool) -> (RinchDocument, NodeId, NodeId) {
    let mut doc = RinchDocument::new();
    let mut at = doc.body();
    if phased {
        let earlier = doc.create_element("div");
        doc.set_attribute(earlier, "style", "height: 10px");
        doc.append_child(at, earlier);
        let over = doc.create_element("div");
        doc.set_attribute(over, "style", "margin-top: -5px");
        doc.append_child(at, over);
        at = over;
    }
    for _ in 0..depth {
        let d = doc.create_element("div");
        doc.set_attribute(d, "style", style);
        doc.append_child(at, d);
        at = d;
    }
    let text = doc.create_text("deep");
    doc.append_child(at, text);
    doc.resolve_layout(400.0, 300.0);
    (doc, at, text)
}

/// What a probe over the text at the bottom of a chain answers.
#[derive(Clone, Copy)]
enum Answer {
    /// The innermost box, the IFC root of its text.
    Innermost,
    /// The text itself: a flex container's text is an anonymous flex item.
    Text,
    /// The body: a chain with no boxes holds nothing to hit.
    Body,
}

/// A point inside the innermost box's border box, near its top left corner:
/// over the text at the bottom of the chain. That is the sum of its ancestors'
/// `layout.x`/`layout.y`: some chains have transformed or inline boxes, but
/// what those move the text by is too little to take the point off it.
fn over_innermost(doc: &RinchDocument, innermost: NodeId) -> (f32, f32) {
    let (mut x, mut y) = (0.0, 0.0);
    let mut cur = Some(innermost.0);
    while let Some(node) = cur.and_then(|id| doc.tree.get(id)) {
        x += node.layout.x;
        y += node.layout.y;
        cur = node.parent;
    }
    (x + 2.0, y + 2.0)
}

/// Builds [`DEPTH`] nested boxes styled `style` and, on a [`STACK`]-byte
/// thread, checks that a probe over the text at the bottom gets `answer`, and
/// that the scrollbar search over it finds no bar.
fn hit_test_nested(style: &'static str, phased: bool, answer: Answer) {
    std::thread::Builder::new()
        .stack_size(STACK)
        .spawn(move || {
            let (doc, innermost, text) = nested(style, DEPTH, phased);
            assert_eq!(
                rinch_dom::paint::run_paints_in_phases(
                    &doc.tree,
                    doc.tree.get(doc.tree.body_id).expect("the body")
                ),
                phased,
                "positive control: the body's run is painted in phases exactly where asked"
            );
            let (x, y) = match answer {
                Answer::Body => (2.0, 2.0),
                Answer::Innermost | Answer::Text => over_innermost(&doc, innermost),
            };
            let expected = match answer {
                Answer::Innermost => innermost.0,
                Answer::Text => text.0,
                Answer::Body => doc.tree.body_id,
            };
            assert_eq!(
                hit_test(&doc.tree, x, y),
                Some(expected),
                "the probe at ({x}, {y}) over the bottom of {style:?} reached it"
            );
            assert!(
                find_scrollbar_hit(&doc.tree, x, y).is_none(),
                "no bar is under ({x}, {y}) in {style:?}"
            );
            // The raw input map walks the same tree forwards, a level at a time.
            surface_map(&doc.tree, &[]);
        })
        .expect("spawn")
        .join()
        .expect("hit-tested");
}

#[test]
fn nested_blocks_hit_test_on_a_2_mib_stack() {
    hit_test_nested("display: block", false, Answer::Innermost);
}

#[test]
fn nested_flex_boxes_hit_test_on_a_2_mib_stack() {
    hit_test_nested("display: flex", false, Answer::Text);
}

/// Every level a stacking context: each one is a root whose sequence the walk
/// reads backwards (`cached_paint_order`).
#[test]
fn nested_stacking_contexts_hit_test_on_a_2_mib_stack() {
    hit_test_nested("position: relative; z-index: 0", false, Answer::Innermost);
}

/// Every level clips its children, as a scroller or a card does: the walk
/// measures each level's padding box. One pixel of padding a level leaves the
/// innermost box 400 - 256 = 144px for the text.
#[test]
fn nested_clipping_flex_boxes_hit_test_on_a_2_mib_stack() {
    hit_test_nested(
        "display: flex; overflow: hidden; padding-left: 1px",
        false,
        Answer::Text,
    );
}

/// Every level transformed, by too little to move the probe off the text.
const TRANSFORMED: &str = "transform: translate(0.001px, 0)";
/// Every level a scroll container whose content overflows nothing.
const SCROLLER: &str = "overflow: auto; padding-left: 1px";

/// Every level transformed: a stacking context whose inverse the walk takes
/// on the way in.
#[test]
fn nested_transforms_hit_test_on_a_2_mib_stack() {
    hit_test_nested(TRANSFORMED, false, Answer::Innermost);
}

#[test]
fn nested_scrollers_hit_test_on_a_2_mib_stack() {
    hit_test_nested(SCROLLER, false, Answer::Innermost);
}

/// Every level an atomic inline on its parent's one line.
#[test]
fn nested_inline_blocks_hit_test_on_a_2_mib_stack() {
    hit_test_nested("display: inline-block", false, Answer::Innermost);
}

/// Every level `display: contents`: no box of its own, so nothing in the chain
/// is hit and the probe falls through to the body.
#[test]
fn nested_contents_boxes_hit_test_on_a_2_mib_stack() {
    hit_test_nested("display: contents", false, Answer::Body);
}

/// Levels of the deep `display: contents` chain below.
const DEEP_CONTENTS: usize = 2_500;
/// The stack the deep chain's layout gets, far more than it needs.
const LAYOUT_STACK: usize = 64 << 20;

/// The cold hit test of a `display: contents` chain far deeper than
/// [`DEPTH`] (#3614), with a block at the bottom, in [`STACK`] bytes.
///
/// The box tree flattens the chain, so the block is laid out as the body's
/// child and the warm walk does not go down the chain; with no text there is
/// no inline formatting context to walk down it either. What does go down it
/// is the body's paint-order sequence, built on the first probe after a
/// layout by `rinch_dom::stacking`'s collector, which passes through every
/// level looking for boxes hoisted to the body. That walk held 1,296 bytes a
/// level in a debug build, 3.2 MB for this chain; the whole cold probe takes
/// 416 a level now, 1.0 MB.
///
/// Layout reads its results back down the element tree, about as deep a
/// recursion as the old collector's, so the chain is laid out on a
/// [`LAYOUT_STACK`] thread, and the hit test then runs with only [`STACK`]
/// bytes of it left ([`with_stack_left`]).
#[test]
fn a_deep_contents_chain_is_hit_tested_cold_in_2_mib_of_stack() {
    std::thread::Builder::new()
        .stack_size(LAYOUT_STACK)
        .spawn(|| {
            let marker = 0u8;
            let top = std::hint::black_box(&marker as *const u8 as usize);
            let mut doc = RinchDocument::new();
            let mut at = doc.body();
            for _ in 0..DEEP_CONTENTS {
                let d = doc.create_element("div");
                doc.set_attribute(d, "style", "display: contents");
                doc.append_child(at, d);
                at = d;
            }
            let block = doc.create_element("div");
            doc.set_attribute(block, "style", "height: 20px");
            doc.append_child(at, block);
            doc.resolve_layout(400.0, 300.0);
            with_stack_left(top, &mut || {
                assert_eq!(
                    hit_test(&doc.tree, 2.0, 2.0),
                    Some(block.0),
                    "the probe reaches the block at the bottom of the chain"
                );
            });
        })
        .expect("spawn")
        .join()
        .expect("hit-tested");
}

/// Runs `f` on this [`LAYOUT_STACK`]-byte thread once all but [`STACK`]
/// bytes of it are used, by recursing until they are. `top` is an address
/// near the top of the thread's stack, so a little less than [`STACK`] is
/// left: the frames above it count too. The stack grows down on every
/// platform rinch runs on.
#[inline(never)]
fn with_stack_left(top: usize, f: &mut dyn FnMut()) {
    let pad = [0u8; 4096];
    let here = std::hint::black_box(&pad) as *const [u8; 4096] as usize;
    if LAYOUT_STACK - (top - here) > STACK {
        with_stack_left(top, f);
    } else {
        f();
    }
    std::hint::black_box(&pad);
}

/// Every level a block in a run painted in phases: the walk goes down the
/// chain as members of the body's run, and enters the innermost box from its
/// line.
#[test]
fn nested_blocks_in_a_phased_run_hit_test_on_a_2_mib_stack() {
    hit_test_nested("display: block", true, Answer::Innermost);
}

/// The probe behind the hit-test rows of the bytes-per-level table in
/// `docs/internals/paint-and-damage.md` ("Stack depth of layout, paint and hit testing"):
/// for each kind of box, the peak stack of the plain hit test (the first after
/// a layout, and the next) and of the scrollbar search at [`PROBE_DEPTHS`]'
/// two depths, and the difference over the levels between them. Ignored, as it measures rather than checks; run
/// it in both profiles:
///
/// ```text
/// cargo test -p rinch --lib probe_hit_test_stack_per_level -- --ignored --nocapture
/// cargo test -p rinch --lib --release probe_hit_test_stack_per_level -- --ignored --nocapture
/// ```
///
/// It fills the unused part of a large thread's stack with a byte pattern,
/// runs the probe, and finds the deepest byte the probe overwrote, as
/// `rinch-dom`'s `probe_stack_per_level` does for layout and paint. That reads
/// and writes the thread's own stack mapping below the stack pointer, which is
/// mapped but owned by no Rust value: fine for a measurement on x86-64 Linux,
/// and why this is a probe and not a test.
#[test]
#[ignore = "a measurement, not a check: prints bytes per level"]
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn probe_hit_test_stack_per_level() {
    for (name, style, phased) in [
        ("block", "display: block", false),
        ("flex", "display: flex", false),
        ("stacking contexts", "position: relative; z-index: 0", false),
        (
            "clipping flex",
            "display: flex; overflow: hidden; padding-left: 1px",
            false,
        ),
        ("contents", "display: contents", false),
        ("block in a phased run", "display: block", true),
        ("transforms", TRANSFORMED, false),
        ("scrollers", SCROLLER, false),
        ("inline blocks", "display: inline-block", false),
        ("inline boxes", "display: inline", false),
    ] {
        let [lo, hi] = PROBE_DEPTHS.map(|depth| {
            std::thread::Builder::new()
                .stack_size(PROBE_STACK)
                .spawn(move || {
                    let (doc, innermost, _) = nested(style, depth, phased);
                    let (x, y) = over_innermost(&doc, innermost);
                    let probe = || {
                        peak_stack(|| {
                            std::hint::black_box(hit_test(&doc.tree, x, y));
                        })
                    };
                    // The first probe after a layout computes the subtree
                    // extents the walk prunes by (`flow_extent`, itself a
                    // recursion); the second finds them cached.
                    let cold = probe();
                    let warm = probe();
                    let bars = peak_stack(|| {
                        std::hint::black_box(find_scrollbar_hit(&doc.tree, x, y).is_some());
                    });
                    // The raw input map: the same walk run forwards.
                    let map = peak_stack(|| {
                        std::hint::black_box(surface_map(&doc.tree, &[]));
                    });
                    [cold, warm, bars, map]
                })
                .expect("spawn")
                .join()
                .expect("probed")
        });
        let levels = PROBE_DEPTHS[1] - PROBE_DEPTHS[0];
        let per_level = |i: usize| hi[i].saturating_sub(lo[i]) / levels;
        println!(
            "{name}: hit test {} bytes/level cold, {} warm; scrollbar search {}; surface map {} \
             (peaks at {}: {lo:?}, at {}: {hi:?})",
            per_level(0),
            per_level(1),
            per_level(2),
            per_level(3),
            PROBE_DEPTHS[0],
            PROBE_DEPTHS[1],
        );
    }
}

/// The two depths [`probe_hit_test_stack_per_level`] measures.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
const PROBE_DEPTHS: [usize; 2] = [100, 300];
/// The probe thread's stack, far more than either depth needs in a debug build.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
const PROBE_STACK: usize = 64 << 20;
/// The part of that stack the probe fills: below the probe's own frame, and
/// above the guard page with room to spare.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
const PROBE_FILL: usize = 48 << 20;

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
    // SAFETY: [end, start) lies inside this thread's PROBE_STACK-byte stack
    // mapping, below the stack pointer, where no live frame is. (A signal
    // handled on this thread would write there too; it can only make the
    // reading larger.)
    unsafe {
        for a in end..start {
            std::ptr::write_volatile(a as *mut u8, PATTERN);
        }
    }
    f();
    // A probe that stayed within the unfilled 16 KiB (a warm walk that does
    // not recurse, such as down a `display: contents` chain the box tree
    // flattens) reads as 0.
    // SAFETY: as above; the frames `f` pushed have returned.
    (end..start)
        .find(|&a| unsafe { std::ptr::read_volatile(a as *const u8) } != PATTERN)
        .map_or(0, |deepest| top - deepest)
}
