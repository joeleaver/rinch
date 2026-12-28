//! Read-only text selection for `user-select: text` content.
//!
//! - **Which text is selectable.** `user-select` does not inherit, but its
//!   initial `auto` takes its parent's value (CSS UI 4 §6.1), so an IFC root
//!   is selectable when its nearest ancestor-or-self whose value is not
//!   `auto` says `text`, `all` or `contain`. With none at all it is not:
//!   rinch's default, for an app's own controls. Worked out where it is
//!   asked ([`RinchApp::find_selectable_ifc`], [`selectable_roots`]), not
//!   stored, so a container's `user-select` changing needs no restyle below it.
//! - **Roots.** A selection's ends and parts are in *roots*: IFC roots, and
//!   the text leaves of flex and grid containers (an anonymous item's text,
//!   laid out on its own in no IFC root, #1692), whose text is
//!   [`root_text`]'s.
//! - **One selection, many paragraphs.** A press starts it in one IFC root (the
//!   anchor) and a drag moves its focus into whatever selectable root is under
//!   the pointer. Every selectable root between the two in document order is
//!   part of it ([`TextSelection::runs`]): the first from its offset to its
//!   end, the last from its start to its offset, the ones between whole. Each
//!   carries its own part as the `data-text-sel*` attributes paint reads,
//!   less what a selection leaves out (`text_selection_text::kept_ranges`),
//!   and a move writes only the roots whose part changed.
//! - **Copy** gives what Chrome's `getSelection().toString()` gives
//!   (`text_selection_copy`).
//! - **Gestures**: double and triple click, Shift+click, Select All, a
//!   `user-select: all` element taken whole, and a link in selectable text
//!   followed on release (a drag across it selects it).

use std::collections::HashMap;

use super::text_selection_roots::{
    leaf_at, root_len, root_text, root_text_leaf, selectable_roots, selection_host,
};
use super::text_selection_text::kept_ranges;
use super::text_selection_units::{AFTER_INLINE, all_extent, paragraph_unit, word_unit};
use super::*;
use rinch_dom::computed_style::UserSelectValue;

impl RinchApp {
    /// The IFC root (a block with an inline layout) or text leaf at or above
    /// `hit_id` whose resolved `user-select` makes it selectable (see the
    /// module docs). A root that is not selectable gives way to one further
    /// up.
    pub(super) fn find_selectable_ifc(tree: &rinch_dom::NodeTree, hit_id: u64) -> Option<u64> {
        let mut candidate: Option<u64> = None;
        let mut check = Some(hit_id);
        while let Some(nid) = check {
            let node = tree.get(nid)?;
            if candidate.is_none() && (node.text_layout.is_some() || root_text_leaf(tree, nid)) {
                candidate = Some(nid);
            }
            if let Some(c) = candidate
                && node.computed_style.user_select != UserSelectValue::Auto
            {
                if node.computed_style.user_select.is_selectable() {
                    return Some(c);
                }
                candidate = None;
            }
            check = node.parent;
        }
        None
    }

    /// [`Self::find_selectable_ifc`] for a hit at the window point `(x, y)`:
    /// over a flex or grid container that holds text of its own, from its
    /// text leaf there ([`leaf_at`]).
    pub(super) fn selectable_at(
        tree: &rinch_dom::NodeTree,
        hit_id: u64,
        x: f32,
        y: f32,
    ) -> Option<u64> {
        Self::find_selectable_ifc(tree, leaf_at(tree, hit_id, x, y).unwrap_or(hit_id))
    }

    /// Which side of the in-flow atomic inlines standing at `offset` in
    /// `root` the window point `(x, y)` is on: after one when it is past the
    /// box's middle toward its after edge (`inline_box_caret`: the right
    /// edge left to right, the left on a right-to-left line, #2259). Never
    /// after a float (it is on no line).
    pub(super) fn side_at(
        tree: &rinch_dom::NodeTree,
        root: u64,
        x: f32,
        y: f32,
        offset: usize,
    ) -> EndSide {
        rinch_dom::text_residency::ensure_shaped(tree, root);
        let Some(layout) = tree.get(root).and_then(|n| n.text_layout.as_ref()) else {
            return EndSide::default();
        };
        let (rel_x, _) = Self::layout_point(tree, root, x, y);
        let after_inline =
            layout
                .atomic_inlines()
                .filter(|&(_, at)| at == offset)
                .any(|(id, _)| {
                    let edge = |after| {
                        rinch_dom::text_query::inline_box_caret(&layout.layout, id, after)
                            .map(|c| c.0)
                    };
                    edge(false)
                        .zip(edge(true))
                        .is_some_and(|(b, a)| (rel_x - (a + b) / 2.0) * (a - b) >= 0.0)
                });
        EndSide {
            after_inline,
            takes_floats: false,
        }
    }

    /// The window point `(x, y)` in IFC root `ifc_node_id`'s lines' own space.
    fn layout_point(tree: &rinch_dom::NodeTree, ifc_node_id: u64, x: f32, y: f32) -> (f32, f32) {
        let Some(node) = tree.get(ifc_node_id) else {
            return (x, y);
        };
        // The point in the IFC root's own space — where Parley laid the text
        // out — rather than a window point minus a transform-blind
        // parent-chain sum (#203).
        let (local_x, local_y) = pointer_in_node(tree, ifc_node_id, x, y);
        let padding_left = node.computed_style.padding_left.to_px();
        let padding_top = node.computed_style.padding_top.to_px();
        let border_left = node.computed_style.border_left_width.to_px();
        let border_top = node.computed_style.border_top_width.to_px();
        (
            local_x - padding_left - border_left + node.scroll_offset.0 as f32,
            local_y - padding_top - border_top + node.scroll_offset.1 as f32,
        )
    }

    /// Compute a byte offset into an IFC layout from a click position.
    pub(super) fn compute_ifc_offset_from_click(
        tree: &rinch_dom::NodeTree,
        ifc_node_id: u64,
        click_x: f32,
        click_y: f32,
    ) -> usize {
        rinch_dom::text_residency::ensure_shaped(tree, ifc_node_id);
        let Some(node) = tree.get(ifc_node_id) else {
            return 0;
        };
        let Some(ref inline_layout) = node.text_layout else {
            // A text leaf: its layout is at its box's origin.
            let (Some(layout), Some(text)) = (
                node.cached_text_parley.as_deref(),
                root_text(tree, ifc_node_id),
            ) else {
                return 0;
            };
            let (lx, ly) = pointer_in_node(tree, ifc_node_id, click_x, click_y);
            return rinch_dom::text_query::grapheme_offset_from_position(layout, &text, lx, ly);
        };
        let (rel_x, rel_y) = Self::layout_point(tree, ifc_node_id, click_x, click_y);
        // Never inside a grapheme cluster (#1684).
        // At the text drawn under the point (#2404).
        rinch_dom::text_query::grapheme_offset_in_inline(inline_layout, rel_x, rel_y)
    }

    /// Write `node`'s highlight (`RinchDocument::set_read_only_selection`).
    fn write_selection_part(d: &mut RinchDocument, node: u64, ranges: &[(usize, usize)]) {
        d.set_read_only_selection(node, ranges);
    }

    /// Paint the current selection: each root it covers carries the ranges
    /// of its part a selection keeps ([`kept_ranges`]). Only the roots whose
    /// ranges changed are written, and a root it no longer covers loses its
    /// highlight.
    pub(super) fn paint_text_selection(&mut self) {
        let (Some(doc), Some(sel)) = (&self.doc, &mut self.text_selection) else {
            return;
        };
        let mut d = doc.borrow_mut();
        let runs = sel.runs(&d.tree);
        let now: Vec<(u64, Vec<(usize, usize)>)> = runs
            .iter()
            .map(|&(node, start, end)| (node, kept_ranges(&d.tree, node, start, end)))
            .collect();
        let before: HashMap<u64, &Vec<(usize, usize)>> =
            sel.painted.iter().map(|(n, r)| (*n, r)).collect();
        let kept: std::collections::HashSet<u64> = now.iter().map(|(n, _)| *n).collect();
        for (old, _) in &sel.painted {
            if !kept.contains(old) {
                Self::write_selection_part(&mut d, *old, &[]);
            }
        }
        for (node, ranges) in &now {
            if before.get(node).is_none_or(|old| *old != ranges) {
                Self::write_selection_part(&mut d, *node, ranges);
            }
        }
        sel.painted = now;
        sel.painted_generation = d.tree.hit_cache.generation();
        self.scene_dirty = true;
    }

    /// After a layout: a selection whose text changed under it is painted
    /// again (its parts clamped to the text there is now).
    pub(super) fn refresh_text_selection(&mut self) {
        let stale = match (&self.doc, &self.text_selection) {
            (Some(doc), Some(sel)) => {
                sel.painted_generation != doc.borrow().tree.hit_cache.generation()
            }
            _ => false,
        };
        if stale {
            self.paint_text_selection();
        }
    }

    /// Move the focus of the selection being dragged to the window point
    /// `(x, y)`: into the selectable root under it, or, over anything else,
    /// the selectable root nearest it in the whole document
    /// ([`RootsCache::nearest`](super::text_selection_text::RootsCache::nearest)),
    /// as a browser does. A `user-select: all` element it reaches is taken
    /// whole.
    pub(super) fn extend_text_selection_to(&mut self, x: f32, y: f32) {
        let Some(doc) = self.doc.clone() else {
            return;
        };
        {
            let d = doc.borrow();
            let hit = self
                .shared_hit(&d, x, y)
                .and_then(|hit| Self::selectable_at(&d.tree, hit, x, y));
            let Some(sel) = &mut self.text_selection else {
                return;
            };
            let node = hit
                .or_else(|| sel.cache(&d.tree).nearest(x, y))
                .unwrap_or(sel.focus_node);
            let mut offset = Self::compute_ifc_offset_from_click(&d.tree, node, x, y);
            let mut side = Self::side_at(&d.tree, node, x, y, offset);
            // Below a root's box is its end, above it its start.
            if hit.is_none() {
                let (_, top, _, height) = super::hit_testing::painted_element_box(&d.tree, node);
                if y >= top + height {
                    offset = root_len(&d.tree, node);
                    side = AFTER_INLINE;
                } else if y < top {
                    offset = 0;
                    side = EndSide::default();
                }
            }
            let mut node = node;
            if let Some((start, end)) = all_extent(&d.tree, node, x, y) {
                ((node, offset), side) = if sel.before_anchor(&d.tree, node, offset) {
                    (start, EndSide::default())
                } else {
                    (end, AFTER_INLINE)
                };
            }
            sel.focus_side = side;
            sel.focus_node = node;
            sel.focus_offset = offset;
            sel.goal_x = None;
        }
        self.paint_text_selection();
    }

    /// Start a selection at `offset` in `root` for a press `click_count`
    /// times over at `press` (the word around it on a double click, its
    /// paragraph on a triple, a `user-select: all` element whole), or, with
    /// Shift held and a selection in place, move that selection's focus
    /// there: by the word or paragraph a double or triple click selected,
    /// from that unit's far end (Chrome 158, #2256).
    pub(super) fn start_text_selection(
        &mut self,
        root: u64,
        offset: usize,
        click_count: u8,
        shift: bool,
        press: (f32, f32),
    ) {
        if shift && let Some(sel) = &mut self.text_selection {
            sel.press = press;
            sel.goal_x = None;
            sel.dragged = true;
            if let Some(doc) = &self.doc {
                let d = doc.borrow();
                if let Some(unit) = sel.unit {
                    let (start, end) = if unit.paragraph {
                        let host = selection_host(&d.tree, root);
                        paragraph_unit(&d.tree, sel.cache(&d.tree), root, offset, host)
                    } else {
                        word_unit(&d.tree, root, offset)
                    };
                    let back = super::text_selection_order::before(
                        &d.tree,
                        (root, offset),
                        (unit.start.0, unit.start.1),
                    );
                    let (anchor, focus) = if back {
                        (unit.end, start)
                    } else {
                        (unit.start, end)
                    };
                    (sel.ifc_node_id, sel.anchor_offset, sel.anchor_side) = anchor;
                    (sel.focus_node, sel.focus_offset, sel.focus_side) = focus;
                } else {
                    sel.focus_node = root;
                    sel.focus_offset = offset;
                    sel.focus_side = Self::side_at(&d.tree, root, press.0, press.1, offset);
                }
            } else {
                sel.focus_node = root;
                sel.focus_offset = offset;
            }
        } else {
            self.clear_text_selection();
            let mut sel = TextSelection::at(root, offset);
            sel.press = press;
            if let Some(doc) = &self.doc {
                let d = doc.borrow();
                sel.anchor_side = Self::side_at(&d.tree, root, press.0, press.1, offset);
                sel.focus_side = sel.anchor_side;
                if let Some(((a, ao), (f, fo))) = all_extent(&d.tree, root, press.0, press.1) {
                    (sel.ifc_node_id, sel.anchor_offset) = (a, ao);
                    (sel.focus_node, sel.focus_offset) = (f, fo);
                    (sel.anchor_side, sel.focus_side) = (EndSide::default(), AFTER_INLINE);
                } else if click_count >= 2 {
                    let paragraph = click_count > 2;
                    let (start, end) = if paragraph {
                        let host = selection_host(&d.tree, root);
                        paragraph_unit(&d.tree, sel.cache(&d.tree), root, offset, host)
                    } else {
                        word_unit(&d.tree, root, offset)
                    };
                    (sel.ifc_node_id, sel.anchor_offset, sel.anchor_side) = start;
                    (sel.focus_node, sel.focus_offset, sel.focus_side) = end;
                    sel.unit = Some(SelectionUnit {
                        paragraph,
                        start,
                        end,
                    });
                }
            }
            self.text_selection = Some(sel);
        }
        self.text_selecting = true;
        self.paint_text_selection();
    }

    /// Select all the read-only text the current selection is in: every
    /// selectable root under the element that makes it selectable. `false`
    /// when there is no selection to go by.
    pub(super) fn select_all_text(&mut self) -> bool {
        let Some(anchor) = self.text_selection.as_ref().map(|s| s.ifc_node_id) else {
            return false;
        };
        let Some(doc) = &self.doc else {
            return false;
        };
        let ends = {
            let d = doc.borrow();
            let host = selection_host(&d.tree, anchor);
            let roots = selectable_roots(&d.tree, host);
            let len = |id: u64| root_len(&d.tree, id);
            roots.first().zip(roots.last()).map(|(&first, &last)| {
                // The last root may be an inline-block inside the last
                // paragraph: the selection ends at the paragraph's end.
                let last = super::text_selection_order::outermost_root(&d.tree, last, host);
                (first, last, len(last))
            })
        };
        let Some((first, last, end)) = ends else {
            return false;
        };
        if let Some(sel) = &mut self.text_selection {
            sel.ifc_node_id = first;
            sel.anchor_offset = 0;
            sel.focus_node = last;
            sel.focus_offset = end;
            sel.dragged = true;
            // A Shift+click after it extends by characters again (Chrome 158).
            sel.unit = None;
            sel.goal_x = None;
            // Its ends are outside the paragraphs: every box is in.
            sel.anchor_side = EndSide {
                after_inline: false,
                takes_floats: true,
            };
            sel.focus_side = EndSide {
                after_inline: true,
                takes_floats: true,
            };
        }
        self.paint_text_selection();
        true
    }

    /// The release of the press that started a selection: a link click held
    /// for it ([`HeldLinkClick`]) runs now, if nothing was selected.
    pub(super) fn release_held_link_click(&mut self) {
        let Some(held) = self.held_link_click.take() else {
            return;
        };
        if self.text_selection.as_ref().is_some_and(|s| !s.is_empty()) {
            return;
        }
        // The press's own test, asked again: the handler is still the one
        // the press claimed, and no control the press started on or inside
        // (or the handler's node) has been disabled since, say by a
        // field's commit or a timer between the press and the release
        // (#3873). A press on a disabled control dispatches nothing, and
        // a click held for its release must not either.
        let live = self.doc.as_ref().is_some_and(|doc| {
            let d = doc.borrow();
            d.tree
                .get(held.node_id)
                .and_then(|n| n.attributes().get("data-rid"))
                .and_then(|s| s.parse::<usize>().ok())
                .is_some_and(|h| {
                    h == held.handler_id && events::has_click_handler(events::EventHandlerId(h))
                })
                && !rinch_dom::click_is_blocked(&d.tree, held.start)
                && !rinch_dom::click_is_blocked(&d.tree, held.node_id)
        });
        if live {
            self.dispatch_rid_click(
                held.node_id,
                held.handler_id,
                held.text_hit,
                held.at,
                MouseButton::Left,
                held.viewport,
                held.link,
            );
        }
    }

    /// Clear the current text selection state and DOM attributes.
    pub(super) fn clear_text_selection(&mut self) {
        if let Some(sel) = self.text_selection.take() {
            if let Some(doc) = &self.doc {
                let mut d = doc.borrow_mut();
                let painted = sel.painted.iter().map(|(n, _)| *n);
                for node in painted.chain([sel.ifc_node_id]) {
                    Self::write_selection_part(&mut d, node, &[]);
                }
            }
            self.scene_dirty = true;
        }
        self.text_selecting = false;
    }

    /// The selected text, as Chrome's `getSelection().toString()` has it
    /// (`text_selection_copy`).
    pub(super) fn text_selection_text(&mut self) -> Option<String> {
        let doc = self.doc.clone()?;
        let sel = self.text_selection.as_mut().filter(|s| !s.is_empty())?;
        let d = doc.borrow();
        let out = super::text_selection_copy::copy_text(
            &d.tree,
            (sel.ifc_node_id, sel.anchor_offset),
            (sel.focus_node, sel.focus_offset),
            sel.anchor_side,
            sel.focus_side,
        );
        (!out.is_empty()).then_some(out)
    }

    /// Copy the currently selected text to the clipboard.
    pub(super) fn copy_text_selection(&mut self) {
        let Some(selected) = self.text_selection_text() else {
            return;
        };
        #[cfg(feature = "clipboard")]
        {
            let _ = crate::clipboard::copy_text(&selected);
        }
        #[cfg(not(feature = "clipboard"))]
        let _ = selected;
    }
}
