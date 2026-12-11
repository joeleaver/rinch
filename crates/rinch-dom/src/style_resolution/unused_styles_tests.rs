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
/// samples in rinchmon's window, a saw-tooth of about 1.8 MB in its live heap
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

/// A small inline style rewritten every frame (an animation driven through
/// `style:`) does not pay for a release every frame: its replaced blocks are
/// kept until at least `RELEASE_FLOOR` bytes of them have been parsed.
#[test]
fn a_small_style_animation_releases_only_past_the_floor() {
    let (mut doc, _) = charts();
    doc.resolve_layout(800.0, 1400.0);
    let body = doc.body();
    let moving = doc.create_element("div");
    doc.append_child(body, moving);
    doc.resolve_layout(800.0, 1400.0);
    let before = doc.tree.declaration_blocks.len();
    let mut parsed = 0;
    let mut most = 0;
    for frame in 0..200 {
        let css = format!("transform: translateX({frame}px)");
        parsed += css.len();
        doc.set_attribute(moving, "style", &css);
        doc.resolve_layout(800.0, 1400.0);
        most = most.max(doc.tree.declaration_blocks.len() - before);
        if parsed >= DeclarationBlocks::RELEASE_FLOOR {
            break;
        }
    }
    assert!(
        most > 10,
        "the replaced `style` blocks were let go every few frames (at most \
         {most} held): a release per frame for a few bytes of parsing"
    );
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
