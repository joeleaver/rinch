//! A text field's laid-out text as paint draws it, and the geometry read off
//! it: the byte offset under a click, the caret rect at an offset and the glyph
//! box at one.

use super::*;

impl RinchApp {
    /// Compute text hit info for click-to-position in rich text editors.
    pub(super) fn compute_text_hit_info(
        tree: &rinch_dom::NodeTree,
        hit_id: u64,
        click_x: f32,
        click_y: f32,
    ) -> events::TextHitInfo {
        let mut block_index = 0usize;
        let mut block_node_id = None;
        let mut current = Some(hit_id);

        while let Some(node_id) = current {
            if let Some(node) = tree.get(node_id) {
                if let Some(idx_str) = node.attributes().get("data-block-index")
                    && let Ok(idx) = idx_str.parse::<usize>()
                {
                    block_index = idx;
                    block_node_id = Some(node_id);
                    break;
                }
                current = node.parent;
            } else {
                break;
            }
        }

        let Some(block_id) = block_node_id else {
            return events::TextHitInfo::default();
        };

        let Some(block_node) = tree.get(block_id) else {
            return events::TextHitInfo::default();
        };

        // The click in the block's own space — Parley's layout lives there, so a
        // transformed block still resolves to the character under the pointer
        // (#203). The parent-chain sum this replaces composed no transform and
        // made no `position: fixed` exception.
        let (local_x, local_y) = pointer_in_node(tree, block_id, click_x, click_y);
        let rel_x = local_x.max(0.0);
        let rel_y = local_y.max(0.0);

        rinch_dom::text_residency::ensure_shaped(tree, block_id);
        let byte_offset = if let Some(ref layout) = block_node.text_layout {
            // A caret never stands inside a grapheme cluster (#1684).
            // At the text drawn under the point (#2404).
            rinch_dom::text_query::grapheme_offset_in_inline(layout, rel_x, rel_y)
        } else if let Some(ref layout) = block_node.cached_text_parley {
            byte_offset_from_position(layout, rel_x, rel_y)
        } else {
            let mut offset = 0usize;
            for &child_id in &block_node.children {
                if let Some(child) = tree.nodes.get(child_id)
                    && let Some(ref layout) = child.cached_text_parley
                {
                    offset = byte_offset_from_position(layout, rel_x, rel_y);
                    break;
                }
            }
            offset
        };

        events::TextHitInfo {
            block_index,
            byte_offset,
            inline_root_node_id: block_id,
            valid: true,
        }
    }

    /// Compute the byte offset for a click position within a text input node.
    ///
    /// Rebuilds the Parley layout `paint_input_value` drew the field's text with
    /// — same font stack, same font context, same wrap width — and asks it which
    /// character the click landed on. The two layouts have to agree glyph for
    /// glyph, and so do the coordinate spaces: the click arrives in layout
    /// pixels, and the box's painted origin is where paint and hit testing say
    /// it is, IFC content-box offset included.
    pub(super) fn compute_input_cursor_from_click(
        tree: &rinch_dom::NodeTree,
        font_cx: &mut parley::FontContext,
        layout_cx: &mut parley::LayoutContext<peniko::Brush>,
        node_id: u64,
        click_x: f32,
        click_y: f32,
    ) -> usize {
        let Some(it) = Self::input_text_layout(tree, font_cx, layout_cx, node_id) else {
            return 0;
        };

        // The click in the field's own space, relative to its border-box origin
        // — the same descent paint makes, so the IFC content-box offset a field
        // a text flow positions needs is already inside it. A `<textarea>`
        // between two blocks is one: the anonymous block box the IFC wraps it in
        // clones the *containing block's* computed style (`ifc/anon_box_create.rs`), padding
        // included, and paint reads that padding when it hands
        // `paint_inline_layout` a content-box origin.
        let (box_x, box_y) = pointer_in_node(tree, node_id, click_x, click_y);

        // Into the layout's own space: the text origin paint draws at, the
        // field's scroll in it (#1721, #827), so the press lands on the
        // character painted under it.
        let local_x = (box_x - it.origin_x).max(0.0);
        let adjusted_y = (box_y - it.origin_y).max(0.0);

        // A caret never stands inside a grapheme cluster (#1684); a password
        // field's layout is over bullets, one per char, so it has none.
        let byte_offset = if it.is_password {
            byte_offset_from_position(&it.layout, local_x, adjusted_y)
        } else {
            rinch_dom::text_query::grapheme_offset_from_position(
                &it.layout, &it.value, local_x, adjusted_y,
            )
        };

        // For password fields, map display byte offset back to real value byte offset
        if it.is_password {
            let char_index = byte_offset / PASSWORD_BULLET.len();
            it.value
                .char_indices()
                .nth(char_index)
                .map(|(i, _)| i)
                .unwrap_or(it.value.len())
        } else {
            byte_offset
        }
    }

    /// The caret rect for byte `offset` of a field's value, in window px
    /// `(x, y, 1, line height)` — the inverse of
    /// [`Self::compute_input_cursor_from_click`], over the same layout, so a
    /// caret placed by a press and the rect reported for it agree glyph for
    /// glyph. `None` for an empty field (nothing to lay out) or a missing node.
    /// (A downstream caret: the tests' question. The runtime asks
    /// [`Self::input_caret_rect_with_affinity`] with the caret's own, #941.)
    #[cfg(test)]
    pub(super) fn input_caret_rect_for_offset(
        tree: &rinch_dom::NodeTree,
        font_cx: &mut parley::FontContext,
        layout_cx: &mut parley::LayoutContext<peniko::Brush>,
        node_id: u64,
        offset: usize,
    ) -> Option<(f32, f32, f32, f32)> {
        Self::input_caret_rect_with_affinity(
            tree,
            font_cx,
            layout_cx,
            node_id,
            offset,
            rinch_core::dom::CaretAffinity::Downstream,
        )
    }

    /// `Self::input_caret_rect_for_offset` for a caret with `affinity`: an
    /// upstream caret at a soft wrap is the end of the upper line, as paint
    /// draws it (#941).
    pub(super) fn input_caret_rect_with_affinity(
        tree: &rinch_dom::NodeTree,
        font_cx: &mut parley::FontContext,
        layout_cx: &mut parley::LayoutContext<peniko::Brush>,
        node_id: u64,
        offset: usize,
        affinity: rinch_core::dom::CaretAffinity,
    ) -> Option<(f32, f32, f32, f32)> {
        let it = Self::input_text_layout(tree, font_cx, layout_cx, node_id)?;
        // A password field is laid out as bullets: the value's byte offset
        // becomes a character count, then a bullet-text byte offset.
        let display_offset = if it.is_password {
            let clamped = offset.min(it.value.len());
            it.value[..clamped].chars().count() * PASSWORD_BULLET.len()
        } else {
            offset.min(it.value.len())
        };
        // Topped at the glyphs, as paint's caret is (#320).
        let node = tree.get(node_id)?;
        let (lx, ly) = rinch_dom::form_control::field_caret_position(
            node,
            &it.layout,
            1.0,
            display_offset,
            affinity,
        );
        // The line box's height, from the same cursor geometry.
        let geometry = parley::layout::Cursor::from_byte_index(
            &it.layout,
            display_offset,
            match affinity {
                rinch_core::dom::CaretAffinity::Downstream => parley::layout::Affinity::Downstream,
                rinch_core::dom::CaretAffinity::Upstream => parley::layout::Affinity::Upstream,
            },
        )
        .geometry(&it.layout, 0.0);
        let line_h = (geometry.y1 - geometry.y0).max(1.0) as f32;
        // Into the border box (the text origin, scroll included), then
        // forward through the composed transform to the painted box (#203).
        let bx = (it.origin_x + lx) as f64;
        let by = (it.origin_y + ly) as f64;
        let (ax, ay) = rinch_dom::paint::point_from_painted_box(tree, node_id, 1.0, bx, by);
        let (_, ay2) =
            rinch_dom::paint::point_from_painted_box(tree, node_id, 1.0, bx, by + line_h as f64);
        Some((ax as f32, ay as f32, 1.0, (ay2 - ay).abs() as f32))
    }

    /// The box of the glyph cluster at byte `offset` of a field's value, in
    /// window px `(x, y, width, height)`, over the layout it is painted and
    /// hit-tested with ([`Self::input_text_layout`]: its text column, a
    /// single-line field's scroll and centring, bullets for a password field)
    /// and carried through the painted box's transform (the bounding box of its
    /// four corners, [`rinch_dom::paint::rect_from_painted_box`]) like
    /// [`Self::input_caret_rect_with_affinity`]. `None` for an empty field, a
    /// missing node or an offset past the value.
    #[cfg(feature = "debug")]
    pub(super) fn input_glyph_rect(
        tree: &rinch_dom::NodeTree,
        font_cx: &mut parley::FontContext,
        layout_cx: &mut parley::LayoutContext<peniko::Brush>,
        node_id: u64,
        offset: usize,
    ) -> Option<(f32, f32, f32, f32)> {
        let it = Self::input_text_layout(tree, font_cx, layout_cx, node_id)?;
        // An offset inside a char is the char boundary before it, as
        // `painted_caret_rect` takes it (slicing there panics, review of
        // PR #1745).
        let mut offset = offset.min(it.value.len());
        while !it.value.is_char_boundary(offset) {
            offset -= 1;
        }
        let display_offset = if it.is_password {
            it.value[..offset].chars().count() * PASSWORD_BULLET.len()
        } else {
            offset
        };
        let g = rinch_dom::text_query::glyph_bounds_for_offset_layout(&it.layout, display_offset)?;
        // Topped where the caret is, over the glyphs (#320): the line box
        // above a field's glyphs holds its half-leading.
        let node = tree.get(node_id)?;
        let (_, top) = rinch_dom::form_control::field_caret_position(
            node,
            &it.layout,
            1.0,
            display_offset,
            rinch_core::dom::CaretAffinity::Downstream,
        );
        let bx = (it.origin_x + g.x) as f64;
        let by = (it.origin_y + top) as f64;
        let (x, y, w, h) = rinch_dom::paint::rect_from_painted_box(
            tree,
            node_id,
            1.0,
            (bx, by, g.width as f64, g.height as f64),
        );
        Some((x as f32, y as f32, w as f32, h as f32))
    }

    /// The Parley layout `paint_input_value` draws a field's text with, rebuilt
    /// with the app's own contexts — one builder, shared by the click→offset
    /// map and the offset→caret map so the two agree. `None` for a missing
    /// node or an empty value.
    pub(super) fn input_text_layout(
        tree: &rinch_dom::NodeTree,
        font_cx: &mut parley::FontContext,
        layout_cx: &mut parley::LayoutContext<peniko::Brush>,
        node_id: u64,
    ) -> Option<InputTextLayout> {
        let node = tree.get(node_id)?;

        let value =
            rinch_dom::form_control::control_value(&tree.nodes, node_id).unwrap_or_default();
        let value = value.as_ref();
        if value.is_empty() {
            return None;
        }

        // Password masking: the layout is built over bullet text
        let is_password = node.attributes().get("type") == Some("password");
        let password_display;
        let display_text = if is_password {
            let total_chars = value.chars().count();
            password_display = PASSWORD_BULLET.repeat(total_chars);
            password_display.as_str()
        } else {
            value
        };

        // The builder paint draws with (`field_text_layout`, #827). Both
        // contexts are the app's own, never fresh ones: a
        // `FontContext::new()` here would re-scan the system on every click and
        // would not have the app's own registered typefaces in it at all, so it
        // would measure the text against a face the painter never used — and a
        // `LayoutContext::new()` would throw away its shaping caches once per
        // click for no gain.
        let layout = rinch_dom::form_control::field_text_layout(
            node,
            display_text,
            1.0,
            None,
            font_cx,
            layout_cx,
        );
        let scroll = rinch_dom::form_control::field_scroll(tree, font_cx, layout_cx, node_id);
        let (origin_x, origin_y) =
            rinch_dom::form_control::field_text_origin(node, &layout, 1.0, scroll);

        Some(InputTextLayout {
            layout,
            value: value.to_string(),
            is_password,
            origin_x,
            origin_y,
        })
    }
}

/// The glyph a `password` field is laid out with, one per character.
const PASSWORD_BULLET: &str = "\u{2022}";

/// A field's text as Parley laid it out for paint, plus where that text sits
/// in the field's border box. See [`RinchApp::input_text_layout`].
pub(super) struct InputTextLayout {
    pub layout: parley::layout::Layout<peniko::Brush>,
    /// The field's real value (a password field's layout is over bullets).
    pub value: String,
    pub is_password: bool,
    /// Where the layout's origin sits in the field's border box, logical px
    /// (`rinch_dom::form_control::field_text_origin`): the text column, a
    /// single-line input's centring, and the field's scroll — horizontal for
    /// an `<input>` (#1721), vertical for a `<textarea>` (#827) — all in it.
    pub origin_x: f32,
    pub origin_y: f32,
}
