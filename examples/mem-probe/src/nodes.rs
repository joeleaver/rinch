//! `--nodes ROWS`: memory per DOM node, headless (no window, no renderer).
//!
//! Builds one document the way `rsx!` does (create, set attributes, append),
//! of `ROWS` list rows shaped like an app's list or tree: each row is
//! `li > div > span(text) + svg(path) + input`, with classes, inline styles,
//! a per-row `data-rid` and a Tabler-style icon whose attributes (and path
//! data) repeat on every row. Then it resolves styles and layout once and
//! prints one JSON line:
//!
//! - `size_of_node`: `size_of::<rinch_dom::Node>()`, what every node, text
//!   nodes included, holds inline in the node slab;
//! - `nodes`: the document's nodes (elements, text, the document's own);
//! - `built_bytes_per_node`: the heap the rows took when built, before any
//!   style or layout, per node: the slab, children lists, attributes;
//! - `laid_out_bytes_per_node`: the same after the first style and layout
//!   (adds Stylo's data, Taffy's nodes, shaped text).
//!
//! Both are the counting allocator's live bytes, the document's before the
//! rows were added subtracted, so they are deterministic for one build.

use crate::heap;
use rinch_core::dom::{DomContent, DomTree};
use rinch_dom::RinchDocument;

/// A Tabler icon's path data (`list-check`): the same string on every row.
const ICON_PATH: &str = "M3.5 5.5l1.5 1.5l2.5 -2.5M3.5 11.5l1.5 1.5l2.5 -2.5M3.5 17.5l1.5 1.5l2.5 -2.5M11 6l9 0M11 12l9 0M11 18l9 0";

/// The icon's own attributes, as `rinch-tabler-icons` writes them.
const ICON_ATTRS: [(&str, &str); 9] = [
    ("xmlns", "http://www.w3.org/2000/svg"),
    ("width", "16"),
    ("height", "16"),
    ("viewBox", "0 0 24 24"),
    ("fill", "none"),
    ("stroke", "currentColor"),
    ("stroke-width", "2"),
    ("stroke-linecap", "round"),
    ("stroke-linejoin", "round"),
];

pub fn run(rows: usize) {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let list = doc.create_element("ul");
    doc.set_attribute(list, "class", "tree");
    doc.append_child(body, list);
    doc.resolve_layout(1280.0, 800.0);
    let nodes_before = doc.tree.nodes.len();
    let (before, _) = heap::live_and_peak();

    build_rows(&mut doc, list, rows);
    let nodes = doc.tree.nodes.len() - nodes_before;
    let (built, _) = heap::live_and_peak();
    doc.resolve_layout(1280.0, 800.0);
    let (laid_out, _) = heap::live_and_peak();
    // The layout tree's box count, the whole tree's (`nodes` counts only the rows):
    // a box per element, minus inline content an
    // inline formatting context measures as one leaf, plus the leaves and
    // anonymous boxes it adds (`docs/design/taffy-own-storage.md`).
    let layout_boxes = doc.tree.taffy.box_count();
    let per = |bytes: usize| bytes.saturating_sub(before) as f64 / nodes as f64;
    println!(
        "{{\"probe\":\"nodes\",\"rows\":{rows},\"size_of_node\":{},\"nodes\":{nodes},\"layout_boxes\":{layout_boxes},\
         \"built_bytes_per_node\":{:.0},\"laid_out_bytes_per_node\":{:.0}}}",
        std::mem::size_of::<rinch_dom::Node>(),
        per(built),
        per(laid_out),
    );
    drop(doc);
}

/// Append `rows` list rows to `list` (the module doc's shape; nine nodes a
/// row). `--high-water` builds the same rows.
pub fn build_rows(doc: &mut RinchDocument, list: rinch_core::dom::NodeId, rows: usize) {
    for i in 0..rows {
        let el = |doc: &mut RinchDocument, tag: &str, attrs: &[(&str, &str)]| {
            let n = doc.create_element(tag);
            for (k, v) in attrs {
                doc.set_attribute(n, k, v);
            }
            n
        };
        let rid = i.to_string();
        let pad = format!("padding-left: {}px", 8 + (i % 6) * 16);
        let li = el(
            doc,
            "li",
            &[("class", "tree-row"), ("style", &pad), ("data-rid", &rid)],
        );
        let row = el(
            doc,
            "div",
            &[
                ("class", "tree-row-inner rinch-group"),
                ("style", "display: flex; align-items: center; gap: 4px"),
            ],
        );
        let label = el(doc, "span", &[("class", "tree-label")]);
        let text = doc.create_text(&format!("Row {i}"));
        doc.append_child(label, text);
        let mut svg_attrs = ICON_ATTRS.to_vec();
        svg_attrs.push(("class", "tabler-icon tabler-icon-list-check"));
        let svg = el(doc, "svg", &svg_attrs);
        let path = el(doc, "path", &[("d", ICON_PATH)]);
        doc.append_child(svg, path);
        let input = el(
            doc,
            "input",
            &[("type", "checkbox"), ("class", "tree-check")],
        );
        doc.append_child(row, label);
        doc.append_child(row, svg);
        doc.append_child(row, input);
        doc.append_child(li, row);
        doc.append_child(list, li);
    }
}
