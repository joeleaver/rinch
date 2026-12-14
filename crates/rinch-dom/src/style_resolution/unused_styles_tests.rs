//! A chart whose paths' `d` changes every frame keeps only a budget's worth
//! of the blocks it replaced (#3343), a budget that follows the caches a
//! release scans (#3351).

use rinch_core::dom::{DomContent, DomTree, NodeId};

use crate::RinchDocument;
use crate::node::DeclarationBlocks;

const CHARTS: usize = 12;
const PATHS_PER_CHART: usize = 3;
const POINTS: usize = 300;

/// A polyline of [`POINTS`] points, different for every `frame` (the `x`
/// fractions, below 100 frames) and `path` (the `y`s, below 97 paths).
fn path_data(frame: usize, path: usize) -> String {
    let mut d = String::from("M0 50");
    for i in 1..POINTS {
        let y = (i * 7 + path * 31) % 97;
        d.push_str(&format!(" L{i}.{frame:02} {y}"));
    }
    d
}

/// Three author rules every path matches. Stylo puts author rules after
/// presentational hints in a rule path, so each path's hint node has three
/// levels of rule nodes beneath it, which a GC frees one level at a time (a
/// node freed by its child's drop joins the next free list).
const AUTHOR_CSS: &str = "svg path { stroke-linecap: round } path { stroke-linejoin: round } .line { stroke-width: 2px }";

/// [`CHARTS`] `<svg>`s of [`PATHS_PER_CHART`] `<path>`s each, with
/// [`AUTHOR_CSS`].
fn charts() -> (RinchDocument, Vec<NodeId>) {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let style_el = doc.create_element("style");
    let sheet = doc.create_text(AUTHOR_CSS);
    doc.append_child(style_el, sheet);
    doc.append_child(body, style_el);
    let mut paths = Vec::new();
    for _ in 0..CHARTS {
        let svg = doc.create_element("svg");
        doc.set_attribute(svg, "viewBox", "0 0 300 100");
        doc.set_attribute(svg, "style", "width: 300px; height: 100px");
        doc.append_child(body, svg);
        for _ in 0..PATHS_PER_CHART {
            let path = doc.create_element("path");
            doc.set_attribute(path, "fill", "none");
            doc.set_attribute(path, "stroke", "green");
            doc.set_attribute(path, "class", "line");
            doc.append_child(svg, path);
            paths.push(path);
        }
    }
    (doc, paths)
}

/// Every frame writes a new `d` on every path, as a chart sampling a moving
/// series does. Each is a new presentational-hint block, so the frame makes
/// one rule node and one cascade-sharing entry per path. The blocks the map
/// holds are the live ones and at most a release budget's worth of replaced
/// ones: the replaced blocks, the rule nodes that named them and the styles
/// cached for those rule nodes are let go together. Counted, they were not:
/// the map held 256 to 512 blocks of path text, pinned by up to 300 dead rule
/// nodes and the cascade-sharing cache's styles, 11 MiB of parsed path data
/// in rinchmon's window.
#[test]
fn replaced_path_data_is_let_go_within_the_budget() {
    let (mut doc, paths) = charts();
    let mut live = 0;
    let mut most = 0;
    for frame in 0..60 {
        live = 0;
        for (i, &path) in paths.iter().enumerate() {
            let d = path_data(frame, i);
            live += d.len();
            doc.set_attribute(path, "d", &d);
        }
        doc.resolve_layout(800.0, 1400.0);
        most = most.max(doc.tree.declaration_blocks.text_bytes());
    }
    // A hint block's text is its `d` serialized as `d: path("…");`.
    let hint_overhead = paths.len() * 64;
    let bound = live + hint_overhead + DeclarationBlocks::RELEASE_BUDGET;
    assert!(
        most <= bound,
        "the hint blocks held {most} bytes of text at most, over the {live} \
         live and the {} budget",
        DeclarationBlocks::RELEASE_BUDGET
    );
    // The paths still draw their last `d`.
    let last = &doc.tree.nodes[paths[0].0].computed_style;
    let outline = last.svg_geometry.as_ref().and_then(|g| g.d.as_ref());
    assert_eq!(
        outline.map(|d| d.outline().elements().len()),
        Some(POINTS),
        "the first path's computed `d` is its last one's {POINTS} commands"
    );
}

/// A chart in a document whose caches are small gets its replaced path data
/// let go at the end of the frame that replaced it, so the map holds the same
/// blocks every frame. A fixed 256 KiB budget let them build up for two
/// frames (126 kB, 252 kB, 377 kB of text, then back) here, and for three
/// samples in rinchmon's window, a saw-tooth of about 1.6 MB in its live heap
/// (#3351): the release now waits for 64 bytes of parsing per cached entry,
/// which this frame's 114 kB of `d` passes many times over.
#[test]
fn replaced_path_data_is_let_go_the_frame_it_is_replaced() {
    let (mut doc, paths) = charts();
    for frame in 0..12 {
        for (i, &path) in paths.iter().enumerate() {
            doc.set_attribute(path, "d", &path_data(frame, i));
        }
        doc.resolve_layout(800.0, 1400.0);
        // Each path holds its own `d` block and the `<svg>`s share one
        // `style` block: any more is a replaced block still kept.
        let blocks = doc.tree.declaration_blocks.len();
        assert_eq!(
            blocks,
            paths.len() + 1,
            "frame {frame}: the map holds {blocks} blocks, not the {} paths' \
             and the `<svg>`s' style",
            paths.len()
        );
    }
}

/// A chart cycling through two or three series finds every series' blocks
/// again once each has come back after a release, and parses nothing more:
/// parsing a text a release let go counts against the fixed 256 KiB budget,
/// not the scaled one. Counted against the scaled one, the series not drawn
/// was parsed again every frame, and that parsing paid for the next release,
/// which let another series go: a parse and a release every frame (#3351).
#[test]
fn recurring_path_data_is_parsed_again_once() {
    for series in [2, 3] {
        let (mut doc, paths) = charts();
        let mut before = 0;
        for frame in 0..20 {
            for (i, &path) in paths.iter().enumerate() {
                doc.set_attribute(path, "d", &path_data(frame % series, i));
            }
            doc.resolve_layout(800.0, 1400.0);
            let total = doc.tree.declaration_blocks.parsed_total();
            let parsed = total - std::mem::replace(&mut before, total);
            // Each series is parsed when first drawn and once more when it
            // comes back after the release that let it go.
            if frame >= 2 * series {
                assert_eq!(
                    parsed, 0,
                    "{series} series, frame {frame}: {parsed} bytes of path \
                     data parsed, though every series has come back before"
                );
            }
        }
    }
}

/// A chart replaying a recorded loop of eight frames brings back every text
/// a release let go from its second lap on. Those parses still pay for a
/// release against the fixed 256 KiB budget, so the map never holds much
/// more than that of text beyond the frame drawn. Not counted at all, no
/// release came after the first lap, and the whole loop's path data (about
/// 900 kB) stayed held, as #3343's counts-only bound let it.
#[test]
fn a_replayed_loop_of_path_data_is_still_released() {
    const LOOP: usize = 8;
    let (mut doc, paths) = charts();
    let mut frame_bytes = 0;
    for frame in 0..4 * LOOP {
        frame_bytes = 0;
        for (i, &path) in paths.iter().enumerate() {
            let d = path_data(frame % LOOP, i);
            frame_bytes += d.len();
            doc.set_attribute(path, "d", &d);
        }
        doc.resolve_layout(800.0, 1400.0);
        let held = doc.tree.declaration_blocks.text_bytes();
        let bound = DeclarationBlocks::RELEASE_BUDGET + 2 * frame_bytes;
        assert!(
            held <= bound,
            "frame {frame}: the map holds {held} bytes of text, more than \
             the 256 KiB budget and two frames' {frame_bytes} bytes"
        );
    }
    assert!(LOOP * frame_bytes > DeclarationBlocks::RELEASE_BUDGET + 2 * frame_bytes);
}

/// Half the paths replay a recorded loop and half draw new data, in a
/// document whose caches are large enough that the scaled budget is the
/// whole 256 KiB. New and reparsed text together count against the fixed
/// budget, so the map never holds much more than 256 KiB of text beyond the
/// frames drawn, as with either kind alone. Each against its own budget,
/// they built up to about twice that between releases (#3366).
#[test]
fn mixed_new_and_replayed_path_data_shares_one_budget() {
    const LOOP: usize = 4;
    let (mut doc, paths) = charts();
    // Inline styles that elements hold, each its own block, so the releases
    // keep them and set the scaled budget at its cap.
    let body = doc.body();
    let held_styles =
        DeclarationBlocks::RELEASE_BUDGET / DeclarationBlocks::RELEASE_BYTES_PER_ENTRY;
    for n in 0..held_styles {
        let div = doc.create_element("div");
        doc.set_attribute(div, "style", &format!("width: {n}px"));
        doc.append_child(body, div);
    }
    let held_text = |doc: &RinchDocument| doc.tree.declaration_blocks.text_bytes();
    let mut frame_bytes = 0;
    let mut most = 0;
    let mut base = 0;
    for frame in 0..8 * LOOP {
        frame_bytes = 0;
        for (i, &path) in paths.iter().enumerate() {
            // Even paths replay the loop; odd ones draw a frame never seen
            // (`path_data`'s fractions are distinct below 100 frames).
            let at = if i % 2 == 0 {
                frame % LOOP
            } else {
                LOOP + frame
            };
            let d = path_data(at, i);
            frame_bytes += d.len();
            doc.set_attribute(path, "d", &d);
        }
        doc.resolve_layout(800.0, 1400.0);
        if frame == 0 {
            // Frame 0 released, so the map holds the held styles and this
            // frame's paths: `base` is the held styles' text. The budget
            // that release set is the cap.
            let blocks = &doc.tree.declaration_blocks;
            assert_eq!(blocks.parsed_since_release(), 0, "frame 0 did not release");
            assert_eq!(
                blocks.release_after(),
                DeclarationBlocks::RELEASE_BUDGET,
                "the scaled budget is not at its cap"
            );
            base = held_text(&doc) - frame_bytes;
        }
        most = most.max(held_text(&doc) - base);
    }
    let hint_overhead = paths.len() * 64;
    let bound = DeclarationBlocks::RELEASE_BUDGET + 2 * frame_bytes + hint_overhead;
    assert!(
        most <= bound,
        "the path blocks held {most} bytes of text at most, more than the \
         256 KiB budget and two frames' {frame_bytes} bytes"
    );
}

/// A small inline style rewritten every frame (an animation driven through
/// `style:`) does not pay for a release every frame, and is still released:
/// its replaced blocks are kept until the budget the last release set, and
/// then let go. The budget is set from what that release kept, not from the
/// caches as they grow: each replaced block shorter than 64 bytes would raise
/// it by more than its own text, so it would never be reached.
#[test]
fn a_small_style_animation_releases_past_its_budget_not_every_frame() {
    let (mut doc, paths) = charts();
    // One frame of path data releases (it is far over the floor) and sets
    // the budget from the 70-odd entries the release keeps: more than
    // `RELEASE_FLOOR` / 64.
    for (i, &path) in paths.iter().enumerate() {
        doc.set_attribute(path, "d", &path_data(0, i));
    }
    let body = doc.body();
    let moving = doc.create_element("div");
    doc.append_child(body, moving);
    doc.resolve_layout(800.0, 1400.0);
    let blocks = &doc.tree.declaration_blocks;
    assert_eq!(blocks.parsed_since_release(), 0, "the path data released");
    let budget = DeclarationBlocks::release_budget(blocks.len() + doc.tree.cascade_sharing.len());
    assert!(
        budget > DeclarationBlocks::RELEASE_FLOOR,
        "{budget}: not over the floor"
    );
    let mut parsed = 0;
    for frame in 0..1000 {
        let css = format!("transform: translateX({frame}px)");
        parsed += css.len();
        doc.set_attribute(moving, "style", &css);
        doc.resolve_layout(800.0, 1400.0);
        let released = doc.tree.declaration_blocks.parsed_since_release() == 0;
        assert_eq!(
            released,
            parsed > budget,
            "frame {frame}: {parsed} bytes of `style` parsed against the {budget} \
             the path data's release set, and a release {}",
            if released { "came" } else { "did not" }
        );
        if released {
            return;
        }
    }
    panic!("1,000 frames of a replaced `style` were never released");
}

/// A release sets the next one's budget from the entries it kept, its own
/// and the cascade-sharing cache's: below it nothing is due, past it a
/// release is.
#[test]
fn a_release_sets_the_next_budget_from_both_caches() {
    let lock = style::shared_lock::SharedRwLock::new();
    let mut blocks = DeclarationBlocks::default();
    blocks.release(1000);
    let budget = DeclarationBlocks::release_budget(1000);
    assert_eq!(budget, 64_000);
    let mut parsed = 0;
    let mut n = 0;
    while parsed <= budget {
        assert!(
            !blocks.wants_release(),
            "a release was due after {parsed} bytes, under the {budget} the \
             1,000 kept styles set"
        );
        let css = format!("width: {n}px; height: {n}px; margin-left: {n}px");
        parsed += css.len();
        n += 1;
        let _held = blocks.get_or_parse(&css, &lock);
    }
    assert!(blocks.wants_release(), "{parsed} bytes and no release due");
}

/// The budget is 64 bytes of new text per entry a release scans, within the
/// floor and the cap.
#[test]
fn the_release_budget_scales_with_the_caches_within_its_bounds() {
    assert_eq!(
        DeclarationBlocks::release_budget(0),
        DeclarationBlocks::RELEASE_FLOOR
    );
    assert_eq!(DeclarationBlocks::release_budget(700), 700 * 64);
    assert_eq!(
        DeclarationBlocks::release_budget(usize::MAX),
        DeclarationBlocks::RELEASE_BUDGET
    );
}
