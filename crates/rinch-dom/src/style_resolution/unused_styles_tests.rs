//! A chart whose paths' `d` changes every frame keeps only a budget's worth
//! of the blocks it replaced (#3343).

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
