//! AccessKit ids for DOM nodes and for the editors' nodes (design 2.1, 5).
//!
//! One id space: the document node is [`ROOT`], any other DOM node `raw + 1`
//! (a raw id carries its slot's generation, so a reused slot is a new id), and
//! an editor's node `EDITOR_SPACE | editor << 40 | run << 39 | position`,
//! where `editor` is the number the window's tree gave that editor. A raw DOM
//! id is under 2^53, so it never reaches bit 63.

use accesskit::NodeId;
use rinch_dom::node::RawNodeId;

/// The window's root: the document node.
pub const ROOT: NodeId = NodeId(0);

/// Bit 63 marks an editor's node.
const EDITOR_SPACE: u64 = 1 << 63;
/// Where the editor's number starts.
const EDITOR_SHIFT: u32 = 40;
/// The most editors one tree numbers (23 bits).
pub(crate) const EDITOR_MAX: u32 = (1 << 23) - 1;
/// Bit 39 marks one of the editor's text runs.
const RUN_BIT: u64 = 1 << 39;
/// The widest local position the field holds (39 bits).
const POSITION_MAX: u64 = RUN_BIT - 1;
/// `rinch_editor_core::a11y`'s own marker for a text run's local id.
const LOCAL_RUN_BIT: u64 = 1 << 62;

/// The AccessKit id of DOM node `raw` in a document whose root is `root`.
pub(crate) fn dom_id(raw: RawNodeId, root: RawNodeId) -> NodeId {
    if raw == root { ROOT } else { NodeId(raw + 1) }
}

/// The DOM node an AccessKit id names, if it names one (not an editor's
/// node). Whether the tree emitted it is [`A11yTree::dom_target`]'s question.
///
/// [`A11yTree::dom_target`]: crate::A11yTree::dom_target
pub fn dom_node(id: NodeId, root: RawNodeId) -> Option<RawNodeId> {
    if id == ROOT {
        Some(root)
    } else if id.0 & EDITOR_SPACE != 0 {
        None
    } else {
        Some(id.0 - 1)
    }
}

/// An editor's local id other than its root's (as `rinch_editor_core::a11y`
/// numbers them) in the window's space, for the editor numbered `editor`.
/// `None` when the position is past its field.
pub(crate) fn editor_id(editor: u32, local: NodeId) -> Option<NodeId> {
    let (run, position) = if local.0 & LOCAL_RUN_BIT != 0 {
        (RUN_BIT, local.0 & !LOCAL_RUN_BIT)
    } else {
        (0, local.0)
    };
    if editor > EDITOR_MAX || position > POSITION_MAX {
        return None;
    }
    Some(NodeId(
        EDITOR_SPACE | (editor as u64) << EDITOR_SHIFT | run | position,
    ))
}

/// The editor number and local id an editor-space id names: the inverse of
/// [`editor_id`].
pub(crate) fn decode_editor_id(id: NodeId) -> Option<(u32, NodeId)> {
    if id.0 & EDITOR_SPACE == 0 {
        return None;
    }
    let editor = ((id.0 & !EDITOR_SPACE) >> EDITOR_SHIFT) as u32;
    let position = id.0 & POSITION_MAX;
    let local = if id.0 & RUN_BIT != 0 {
        LOCAL_RUN_BIT | position
    } else {
        position
    };
    Some((editor, NodeId(local)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editor_ids_round_trip_and_never_meet_a_dom_id() {
        for local in [1, 7, 1 << 20, LOCAL_RUN_BIT | 1, LOCAL_RUN_BIT | 9000] {
            for editor in [0, 1, EDITOR_MAX] {
                let id = editor_id(editor, NodeId(local)).unwrap();
                assert_eq!(decode_editor_id(id), Some((editor, NodeId(local))));
                assert_eq!(dom_node(id, 0), None);
            }
        }
        // The largest DOM id (a 21-bit generation over a 32-bit slot).
        let raw = ((1u64 << 21) - 1) << 32 | u32::MAX as u64;
        assert_eq!(decode_editor_id(dom_id(raw, 0)), None);
        assert_eq!(dom_node(dom_id(raw, 0), 0), Some(raw));
    }

    #[test]
    fn an_id_past_its_field_is_refused() {
        assert_eq!(editor_id(EDITOR_MAX + 1, NodeId(1)), None);
        assert_eq!(editor_id(1, NodeId(POSITION_MAX + 1)), None);
    }
}
