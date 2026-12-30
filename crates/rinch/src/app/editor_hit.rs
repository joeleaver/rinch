//! Resolving a window point inside the rich-text editor: the container,
//! textblock and byte under it, the caret's point, and node views.

use super::*;

impl RinchApp {
    /// Resolve a window/logical point inside whatever editor it lands on — the
    /// container, the textblock, the flat IFC byte offset and, when the point is
    /// on an inline box (an image), that box and which half of it (#1104): the
    /// shared primitive for click, drag-select and vertical movement. Snaps to
    /// the nearest block when the point misses every textblock (see
    /// [`Self::editor_point_address_in`]).
    pub(crate) fn editor_point(&self, x: f32, y: f32) -> Option<EditorPoint> {
        self.editor_point_address_in(x, y, true)
    }

    /// The shared resolver. When `allow_nearest` is false it requires the point to
    /// land directly on (or inside) a textblock; when true it falls back to the
    /// geometrically nearest block in the editor (snap-to-line).
    pub(super) fn editor_point_address_in(
        &self,
        x: f32,
        y: f32,
        allow_nearest: bool,
    ) -> Option<EditorPoint> {
        let doc = self.doc.clone()?;
        let d = doc.borrow();
        let hit = self.shared_hit(&d, x, y)?;
        // Walk up for the nearest editor textblock (including empty ones, which
        // have no Parley layout) and the `data-pm-editor` container.
        let mut textblock = None;
        let mut container = None;
        let mut cur = Some(hit);
        while let Some(id) = cur {
            let node = d.tree.get(id)?;
            if textblock.is_none() && Self::is_editor_textblock(&d.tree, id) {
                textblock = Some(id);
            }
            if node.attributes().get("data-pm-editor") == Some("true") {
                container = Some(id);
                break;
            }
            cur = node.parent;
        }
        let cont = container?;
        // The point missed every textblock — a click on padding, a vertical gap, or
        // the whitespace beside a short line (e.g. right of a narrow list item).
        // Snap to the nearest block when allowed.
        let tb = match textblock {
            Some(tb) => tb,
            None if allow_nearest => Self::nearest_textblock_in(&d.tree, cont, x, y)?,
            None => return None,
        };
        Self::point_in_textblock(&d, cont, tb, x, y)
    }

    /// Resolve window point `(x, y)` in `container`'s editor by geometry
    /// alone — the textblock whose painted band holds `y`, else the nearest
    /// ([`Self::nearest_textblock_in`]), with no hit test — so a point that
    /// is laid out but not on screen (scrolled past the window's edge, or
    /// under a box that covers it) still resolves. A point below (above) the
    /// editor resolves on its last (first) line.
    pub(super) fn editor_point_by_geometry(
        &self,
        container: u64,
        x: f32,
        y: f32,
    ) -> Option<EditorPoint> {
        let doc = self.doc.clone()?;
        let d = doc.borrow();
        let tb = Self::nearest_textblock_in(&d.tree, container, x, y)?;
        Self::point_in_textblock(&d, container, tb, x, y)
    }

    /// Window point `(x, y)` resolved inside textblock `tb` of editor `cont`.
    pub(super) fn point_in_textblock(
        d: &RinchDocument,
        cont: u64,
        tb: u64,
        x: f32,
        y: f32,
    ) -> Option<EditorPoint> {
        rinch_dom::text_residency::ensure_shaped(&d.tree, tb);
        let node = d.tree.get(tb)?;
        // An empty textblock has no inline content and so no Parley layout — the
        // only cursor position in it is offset 0.
        let point = |byte, inline_box| EditorPoint {
            container: cont,
            textblock: tb,
            byte,
            inline_box,
        };
        let Some(layout) = node.text_layout.as_ref() else {
            return Some(point(0, None));
        };
        // The click, mapped into the textblock's own space: Parley's layout is
        // in that space, so a transformed editor still resolves to the
        // character under the pointer (#203).
        let (local_x, local_y) = pointer_in_node(&d.tree, tb, x, y);
        let pad_l = node.computed_style.padding_left.to_px();
        let pad_t = node.computed_style.padding_top.to_px();
        let rel_x = local_x - pad_l + node.scroll_offset.0 as f32;
        let rel_y = local_y - pad_t + node.scroll_offset.1 as f32;
        // Never inside a grapheme cluster (#1684): Parley gives a caret stop
        // to every character of a glyph that draws several (an emoji ZWJ
        // sequence, a flag, `❤️`).
        // At the text drawn under the point, and the box drawn there (#2404).
        let ifc_byte = rinch_dom::text_query::grapheme_offset_in_inline(layout, rel_x, rel_y);
        // Parley steps over an inline box to the byte after it, which is the
        // byte of both of the box's sides: name the box and the half instead.
        let inline_box =
            rinch_dom::text_query::inline_box_in_inline(layout, rel_x, rel_y, |id| d.tree.get(id));
        Some(point(ifc_byte, inline_box))
    }

    /// Whether a click at logical `(x, y)` landed in a **task item's checkbox
    /// gutter** — the strip left of the item's content where the `::before` checkbox
    /// renders. A task item is the only block with an interactive marker (bullets and
    /// numbers are inert), so this gates the checkbox-toggle click path.
    pub(super) fn editor_task_checkbox_at(&self, x: f32, y: f32) -> bool {
        let Some(doc) = self.doc.clone() else {
            return false;
        };
        let d = doc.borrow();
        let Some(hit) = self.shared_hit(&d, x, y) else {
            return false;
        };
        // Walk up to the nearest task_item element (stopping at the editor container).
        let mut task_item = None;
        let mut cur = Some(hit);
        while let Some(id) = cur {
            let Some(node) = d.tree.get(id) else {
                return false;
            };
            if task_item.is_none() && node.attributes().get("data-pm-type") == Some("task_item") {
                task_item = Some(id);
            }
            if node.attributes().get("data-pm-editor") == Some("true") {
                break;
            }
            cur = node.parent;
        }
        let Some(item) = task_item else {
            return false;
        };
        // The item's first block child is its content (e.g. the paragraph); the
        // checkbox gutter is everything LEFT of that child's content box. A click there
        // toggles the box; a click on/after the text is a normal caret placement.
        let Some(item_node) = d.tree.get(item) else {
            return false;
        };
        let content = item_node.children.iter().copied().find(|&c| {
            d.tree
                .get(c)
                .is_some_and(|n| n.attributes().contains_key("data-pm-type"))
        });
        let Some(content) = content else {
            return false;
        };
        let (local_x, _) = pointer_in_node(&d.tree, content, x, y);
        let pad_l = d
            .tree
            .get(content)
            .map(|n| n.computed_style.padding_left.to_px())
            .unwrap_or(0.0);
        local_x < pad_l
    }

    /// Whether `id` is an editor textblock element — one that holds inline content
    /// (a `<p>`/`<h*>`/`<pre>`), as opposed to a block container (list / list item /
    /// blockquote / the editor root, which carry schema-node element children) or a
    /// void leaf (image / hr / hard break). Recognizes **empty** textblocks too,
    /// which have no Parley `text_layout`, by structure rather than layout.
    pub(super) fn is_editor_textblock(tree: &rinch_dom::NodeTree, id: u64) -> bool {
        let Some(node) = tree.get(id) else {
            return false;
        };
        let Some(pm_type) = node.attributes().get("data-pm-type") else {
            return false; // text node or mark wrapper (`data-pm-mark`)
        };
        // The editor root and void leaves are never text-cursor targets.
        if matches!(pm_type, "doc" | "image" | "horizontal_rule" | "hard_break") {
            return false;
        }
        // Containers hold schema-node element children; a textblock's children are
        // inline (text / mark wrappers / inline leaves) or it is empty. An inline
        // leaf carries `data-pm-type` too (`<br data-pm-type="hard_break">`), and
        // must not make its paragraph read as a container (#1099).
        !node.children.iter().any(|&c| {
            tree.get(c).is_some_and(|n| {
                n.attributes()
                    .get("data-pm-type")
                    .is_some_and(|t| !matches!(t, "hard_break" | "image"))
            })
        })
    }

    /// The editor textblock inside `container` geometrically nearest to window
    /// point `(x, y)`. Distance prioritizes vertical proximity — the line/block
    /// whose vertical band contains `y` wins — then horizontal, so a click in the
    /// whitespace beside a line resolves to that line's textblock rather than an
    /// unrelated one above/below. Considers empty textblocks (no `text_layout`) too.
    pub(super) fn nearest_textblock_in(
        tree: &rinch_dom::NodeTree,
        container: u64,
        x: f32,
        y: f32,
    ) -> Option<u64> {
        let mut best: Option<(u64, f32)> = None;
        let mut stack = vec![container];
        while let Some(id) = stack.pop() {
            let Some(node) = tree.get(id) else { continue };
            if Self::is_editor_textblock(tree, id) {
                // Distances against the box on screen, since `x`/`y` are window
                // coordinates (#203).
                let (ax, ay, w, h) = painted_element_box(tree, id);
                let dy = (ay - y).max(0.0).max(y - (ay + h));
                let dx = (ax - x).max(0.0).max(x - (ax + w));
                // Vertical distance dominates so same-line beats nearer-but-other-line.
                let dist = dy * 1.0e4 + dx;
                if best.is_none_or(|(_, bd)| dist < bd) {
                    best = Some((id, dist));
                }
            }
            stack.extend(node.children.iter().copied());
        }
        best.map(|(id, _)| id)
    }

    /// The caret's `(x, y, height)` in window coordinates for a model `pos` — the
    /// forward geometry used to anchor vertical movement.
    pub(crate) fn editor_caret_point(
        &self,
        handle: &crate::editor::EditorHandle,
        pos: rinch_editor_core::Pos,
    ) -> Option<(f32, f32, f32)> {
        self.editor_caret_point_with(handle, pos, handle.caret_affinity_at(pos))
    }

    /// [`Self::editor_caret_point`] on `affinity`'s side of a soft wrap
    /// (#301). `editor_caret_point` itself draws `pos` the way the editor
    /// does: with the selection's caret-affinity hint at its head, downstream
    /// anywhere else.
    pub(crate) fn editor_caret_point_with(
        &self,
        handle: &crate::editor::EditorHandle,
        pos: rinch_editor_core::Pos,
        affinity: rinch_core::dom::CaretAffinity,
    ) -> Option<(f32, f32, f32)> {
        let (tb, flat) = handle.caret_address(pos)?;
        let doc = self.doc.clone()?;
        let d = doc.borrow();
        // Beside an image the flat byte names neither side; the image's box
        // does (#1104).
        if let Some((tb, leaf, after)) = handle.caret_inline_box(pos, affinity)
            && let Some(rect) = d.inline_box_caret_window_rect(tb, leaf, after)
        {
            return Some(rect);
        }
        // Text only: vertical motion falls back to the model on a blank line,
        // where `DomLayout::query_caret_rect` would answer the block's box.
        d.text_caret_window_rect_with_affinity(tb, flat, affinity)
    }

    /// Which side of a soft wrap a caret placed at `pos` by a hit at window
    /// `y` belongs to (#301), and its point on that side: `Upstream` when the
    /// upstream caret is nearer `y` than the downstream one — a hit past a
    /// wrapped line's end, which lands on the wrap point — else `Downstream`. Anywhere but a
    /// wrap point both sides are one caret, and the answer is `Downstream`.
    pub(crate) fn editor_hit_affinity(
        &self,
        handle: &crate::editor::EditorHandle,
        pos: rinch_editor_core::Pos,
        y: f32,
    ) -> (rinch_core::dom::CaretAffinity, Option<(f32, f32, f32)>) {
        use rinch_core::dom::CaretAffinity;
        // Nearness, not containment: a caret rect covers the glyphs, not the
        // line box, so a hit in the leading above or below them lies in neither.
        // Distance from `y` to the rect's vertical span, 0 inside it.
        let distance = |r: Option<(f32, f32, f32)>| {
            r.map_or(f32::INFINITY, |(_, ry, rh)| {
                (ry - y).max(y - (ry + rh)).max(0.0)
            })
        };
        let down = self.editor_caret_point_with(handle, pos, CaretAffinity::Downstream);
        if distance(down) > 0.0 {
            let up = self.editor_caret_point_with(handle, pos, CaretAffinity::Upstream);
            if distance(up) < distance(down) {
                return (CaretAffinity::Upstream, up);
            }
        }
        (CaretAffinity::Downstream, down)
    }

    /// The id of the `data-pm-editor` container under window/logical point
    /// `(x, y)`, if the click landed inside any editor — independent of whether it
    /// hit a textblock. Used so a click on the editor's padding / empty area still
    /// takes (or keeps) focus rather than blurring it.
    pub(crate) fn editor_container_at(&self, x: f32, y: f32) -> Option<u64> {
        let doc = self.doc.clone()?;
        let d = doc.borrow();
        let hit = self.shared_hit(&d, x, y)?;
        // A press inside a node view's component is the component's (#node-views).
        if Self::in_node_view(&d.tree, hit) {
            return None;
        }
        let mut cur = Some(hit);
        while let Some(id) = cur {
            let node = d.tree.get(id)?;
            if node.attributes().get("data-pm-editor") == Some("true") {
                return Some(id);
            }
            cur = node.parent;
        }
        None
    }

    /// Whether `(x, y)` is in editor `container`, the components its node views
    /// draw included: a press on one of those that focuses nothing of its own
    /// leaves the keyboard with the editor, as Chrome's does in a
    /// `contenteditable="false"` island. An editor inside a view is another
    /// editor.
    #[cfg(feature = "windowing")]
    pub(super) fn point_is_in_editor(&self, x: f32, y: f32, container: u64) -> bool {
        let Some(doc) = &self.doc else {
            return false;
        };
        let d = doc.borrow();
        let mut cur = self.shared_hit(&d, x, y);
        while let Some(id) = cur {
            let Some(node) = d.tree.get(id) else {
                return false;
            };
            if node.attributes().get("data-pm-editor") == Some("true") {
                return id == container;
            }
            cur = node.parent;
        }
        false
    }

    /// The host id of the innermost editor node element (one carrying
    /// `data-pm-type`) under logical point `(x, y)`, if the press landed inside an
    /// editor container and not inside a node view's component. Whether it names a
    /// node a press **node-selects** is the schema's answer, not this walk's:
    /// [`EditorHandle::node_selection_at_host`](crate::editor::EditorHandle::node_selection_at_host)
    /// accepts a selectable leaf atom (an image, a horizontal rule, an `embed`, or
    /// an app schema's own) and nothing else, so a paragraph's host answers `None`
    /// and the press places a caret. The click→node-select path.
    pub(super) fn editor_leaf_at(&self, x: f32, y: f32) -> Option<u64> {
        let doc = self.doc.clone()?;
        let d = doc.borrow();
        let hit = self.shared_hit(&d, x, y)?;
        if Self::in_node_view(&d.tree, hit) {
            return None;
        }
        let mut leaf: Option<u64> = None;
        let mut cur = Some(hit);
        while let Some(id) = cur {
            let node = d.tree.get(id)?;
            if leaf.is_none() && node.attributes().contains_key("data-pm-type") {
                leaf = Some(id);
            }
            if node.attributes().get("data-pm-editor") == Some("true") {
                return leaf; // inside an editor — return the leaf if we passed one
            }
            cur = node.parent;
        }
        None
    }

    /// Whether `hit` is **inside** a node view's component: below (not on) an
    /// element carrying [`NODE_VIEW_ATTR`](crate::editor::NODE_VIEW_ATTR) that sits
    /// in an editor. A press or a key there is the component's; a press on the
    /// view's host itself (its frame) is the editor's, and node-selects it.
    pub(crate) fn in_node_view(tree: &rinch_dom::NodeTree, hit: u64) -> bool {
        Self::node_view_around(tree, hit).is_some()
    }

    /// `(editor container, view host)` when `node` is inside a node view's
    /// component (see [`Self::in_node_view`]).
    pub(crate) fn node_view_around(tree: &rinch_dom::NodeTree, node: u64) -> Option<(u64, u64)> {
        let mut host: Option<u64> = None;
        let mut cur = tree.get(node)?.parent;
        while let Some(id) = cur {
            let n = tree.get(id)?;
            if n.attributes().get("data-pm-editor") == Some("true") {
                return host.map(|h| (id, h));
            }
            if host.is_none() && n.attributes().contains_key(crate::editor::NODE_VIEW_ATTR) {
                host = Some(id);
            }
            cur = n.parent;
        }
        None
    }
}

/// A window point resolved inside an editor ([`RinchApp::editor_point`]): the
/// container, the textblock, the flat byte Parley's hit test answers, and —
/// when the point is on an inline box (an image) — that box's element id and
/// whether the point is on its right half.
#[cfg(feature = "windowing")]
pub(crate) struct EditorPoint {
    pub(crate) container: u64,
    pub(crate) textblock: u64,
    pub(crate) byte: usize,
    pub(crate) inline_box: Option<(u64, bool)>,
}

#[cfg(feature = "windowing")]
impl EditorPoint {
    /// The model position the point resolves to: the side of the inline box
    /// it is on, else the flat byte's position. The byte alone cannot name a
    /// side of an image, which occupies no bytes (#1104).
    pub(crate) fn pos(
        &self,
        handle: &crate::editor::EditorHandle,
    ) -> Option<rinch_editor_core::Pos> {
        self.inline_box
            .and_then(|(leaf, after)| handle.pos_beside_inline_leaf(leaf, after))
            .or_else(|| handle.pos_at(self.textblock, self.byte))
    }
}
