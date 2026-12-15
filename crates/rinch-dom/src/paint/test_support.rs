//! Helpers the paint module's tests share.

use crate::RinchDocument;
use rinch_core::dom::{DomContent, DomTree};

pub(super) fn child_of(
    doc: &mut RinchDocument,
    parent: rinch_core::dom::NodeId,
    style: &str,
) -> u64 {
    let el = doc.create_element("div");
    doc.set_attribute(el, "style", style);
    doc.append_child(parent, el);
    el.0
}

/// The plain parent-chain sum: layout offsets minus ancestor scroll, with
/// no transform and no IFC content-box offset. This is what every walk in
/// the codebase used to do, and it is the box the painted-box assertions
/// must *not* return.
pub(super) fn untransformed_origin(
    doc: &RinchDocument,
    node_id: crate::node::RawNodeId,
) -> (f32, f32) {
    let (mut x, mut y) = (0.0_f32, 0.0_f32);
    let mut cur = Some(node_id);
    while let Some(id) = cur {
        let Some(n) = doc.tree.get(id) else { break };
        x += n.layout.x;
        y += n.layout.y;
        if let Some(p) = n.parent.and_then(|pid| doc.tree.get_live(pid)) {
            x -= p.scroll_offset.0 as f32;
            y -= p.scroll_offset.1 as f32;
        }
        cur = n.parent;
    }
    (x, y)
}
