//! The debug channel's text-geometry queries, `get_caret_position` and
//! `get_glyph_bounds`: the app's own painter-matched caret and glyph boxes,
//! in logical (CSS) px at every scale factor.

use super::*;

impl RinchApp {
    /// `get_caret_position`: the caret's top-left at a byte offset.
    pub(super) fn debug_caret_position(&self, node_id: u64, byte_offset: usize) -> DebugResult {
        let Some(doc) = &self.doc else {
            return DebugResult::Error {
                message: "No document".into(),
            };
        };
        // Logical (CSS) px at every scale factor, like `absolute` and
        // the input tools (#421). Both answers are the app's own
        // painter-matched geometry, never a copy of it (#1136): a
        // field's caret is where `paint_input_value` draws it (its
        // text column, a single-line field's scroll and centring,
        // password bullets, the placeholder rule; `painted_caret_rect`,
        // #1678, which `NodeHandle::caret_rect` asks too), and IFC
        // text's is the caret the editor overlays and `caret_rect`
        // draw, in the content box (`text_caret_window_rect`).
        let mut d = doc.borrow_mut();
        let d = &mut *d;
        let Some(node) = d.tree.get(node_id) else {
            return DebugResult::Error {
                message: format!("Node {} not found", node_id),
            };
        };
        let rect = if matches!(node.tag(), Some("input" | "textarea")) {
            rinch_dom::form_control::painted_caret_rect(
                &d.tree,
                &mut d.font_cx,
                &mut d.layout_cx,
                node_id,
                byte_offset,
                rinch_core::dom::CaretAffinity::Downstream,
            )
            .ok_or("Node has no caret")
        } else {
            d.text_caret_window_rect(node_id, byte_offset)
                .ok_or("Node does not have text layout")
        };
        match rect {
            Ok((x, y, _)) => DebugResult::Json {
                data: json!({ "x": x as f64, "y": y as f64 }),
            },
            Err(message) => DebugResult::Error {
                message: message.into(),
            },
        }
    }

    /// `get_glyph_bounds`: the box of the glyph at a byte offset.
    pub(super) fn debug_glyph_bounds(&mut self, node_id: u64, byte_offset: usize) -> DebugResult {
        let Some(doc) = &self.doc else {
            return DebugResult::Error {
                message: "No document".into(),
            };
        };
        // Logical px, the app's own geometry (#421, #1136): a field's
        // glyph over the layout it is painted and hit-tested with
        // (`input_glyph_rect`), IFC text's from the document's glyph
        // query, in the content box (`text_glyph_window_rect`).
        let d = doc.borrow();
        let Some(node) = d.tree.get(node_id) else {
            return DebugResult::Error {
                message: format!("Node {} not found", node_id),
            };
        };
        let rect = if matches!(node.tag(), Some("input" | "textarea")) {
            let empty = rinch_dom::form_control::control_value(&d.tree.nodes, node_id)
                .is_none_or(|v| v.is_empty());
            if empty {
                return DebugResult::Error {
                    message: "No text content".into(),
                };
            }
            Self::input_glyph_rect(
                &d.tree,
                &mut self.hit_test_font_cx,
                &mut self.hit_test_layout_cx,
                node_id,
                byte_offset,
            )
            .ok_or("Byte offset out of bounds")
        } else {
            d.text_glyph_window_rect(node_id, byte_offset)
                .ok_or("No glyph at this offset (no text layout, or past the text; for text in a block, query the block element)")
        };
        match rect {
            Ok((x, y, width, height)) => DebugResult::Json {
                data: json!({
                    "x": x as f64,
                    "y": y as f64,
                    "width": width,
                    "height": height,
                }),
            },
            Err(message) => DebugResult::Error {
                message: message.into(),
            },
        }
    }
}
