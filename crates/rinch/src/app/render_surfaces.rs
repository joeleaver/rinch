//! `RenderSurface` nodes: marking them for repaint and reporting their
//! layout rects to the surfaces.

use super::*;

/// Whether `node_id` hangs from the document's root.
pub(super) fn connected(tree: &rinch_dom::node::NodeTree, node_id: u64) -> bool {
    let mut current = Some(node_id);
    while let Some(id) = current {
        if id == tree.root_id {
            return true;
        }
        current = tree.nodes.get(id).and_then(|n| n.parent);
    }
    false
}

impl RinchApp {
    /// The damage of `fresh` surfaces (those that drew a new GPU frame since
    /// the last paint): every one the window does **not** composite split
    /// (`split`, #1865) is marked paint-dirty and a repaint requested; a split
    /// one is composited from the kept slices with no repaint. `stale` (split
    /// surfaces whose texture changed size under their slice) are damage
    /// whatever they drew, so the frame splits them again.
    pub fn mark_fresh_surfaces(&mut self, fresh: &[usize], split: &[usize], stale: &[usize]) {
        let mut damaged: Vec<usize> = fresh
            .iter()
            .copied()
            .filter(|id| !split.contains(id))
            .collect();
        for id in stale {
            if !damaged.contains(id) {
                damaged.push(*id);
            }
        }
        if !damaged.is_empty() {
            self.request_repaint();
            self.mark_surface_nodes_paint_dirty(&damaged);
        }
    }

    /// The `RenderSurface` half of the same problem, by `data-render-surface`
    /// id.
    ///
    /// An inline `RenderSurface` is subject to the dirty-region cache for
    /// exactly the reason an inline video is, and `build_pixels` never covered
    /// it: the block that asked `is_surface_dirty_by_id` ran *after* the frame
    /// collectors had already cleared `needs_redraw`, so it marked nothing.
    /// Surfaces only kept moving because nothing else marked anything either
    /// and `compute_dirty_region` fell back to a full repaint — the moment any
    /// other node dirties a small region (a blinking caret, a ticking clock)
    /// the surface's subtree is pruned and its last frame freezes on screen.
    /// Marking at collect time, before the flags are cleared, is what fixes it.
    pub fn mark_surface_nodes_paint_dirty(&mut self, ids: &[usize]) {
        if ids.is_empty() {
            return;
        }
        self.mark_attribute_nodes_paint_dirty("data-render-surface", |value| {
            value.parse::<usize>().is_ok_and(|id| ids.contains(&id))
        });
    }

    /// Mark every **connected** node whose `attr` value satisfies `matches`.
    ///
    /// The connectivity walk is the same one `viewport_rect_with_radius` does
    /// and for the same reason: a removed subtree can outlive its removal in
    /// the node arena, and an orphan's summed layout offsets describe a rect
    /// that is nowhere in particular. Marking one dirty would union that
    /// phantom rect into every frame's dirty region — cheap to avoid, and
    /// impossible to reason about once it happens.
    pub(super) fn mark_attribute_nodes_paint_dirty(
        &mut self,
        attr: &str,
        matches: impl Fn(&str) -> bool,
    ) {
        self.mark_attribute_nodes_paint_dirty_where(attr, |value, _| matches(value));
    }

    /// [`Self::mark_attribute_nodes_paint_dirty`] with the node itself in the
    /// predicate. Returns whether it marked any.
    pub(super) fn mark_attribute_nodes_paint_dirty_where(
        &mut self,
        attr: &str,
        matches: impl Fn(&str, &rinch_dom::Node) -> bool,
    ) -> bool {
        let Some(doc) = self.doc.as_ref() else {
            return false;
        };
        let mut d = doc.borrow_mut();
        let dirty: Vec<_> = {
            let tree = &d.tree;
            let root = tree.root_id;
            tree.nodes
                .iter()
                .filter_map(|(node_id, node)| {
                    if !matches(node.attributes().get(attr)?, node) {
                        return None;
                    }
                    let mut connected = false;
                    let mut current = Some(node_id);
                    while let Some(id) = current {
                        let n = tree.get(id)?;
                        if n.parent.is_none() {
                            connected = id == root;
                            break;
                        }
                        current = n.parent;
                    }
                    connected.then_some(node_id)
                })
                .collect()
        };
        let marked = !dirty.is_empty();
        d.tree.damage.paint_dirty_nodes.extend(dirty);
        marked
    }

    /// Find all DOM nodes with `data-render-surface` and return their surface
    /// IDs and frame boxes: the painted box's top-left in logical window px,
    /// and the size a frame needs to fill its content box sharply — the
    /// content box (inside border and padding, where paint draws the frame)
    /// times the composed transform's scale along each axis (#1768). Not the
    /// painted bounding box: under `rotate(90deg)` that is the box turned on
    /// its side, and a frame of that shape drawn into the (untransformed) box
    /// was letterboxed. Under `scale(2)` both are twice the layout size.
    ///
    /// Independent of the surface registry — surfaces that are still in the
    /// DOM get layout updates even if the registry was temporarily cleared by
    /// a reactive scope rebuild.
    pub fn all_surface_layout_rects(&self) -> Vec<(usize, ViewportRect)> {
        let doc = match self.doc.as_ref() {
            Some(d) => d,
            None => return Vec::new(),
        };
        let d = doc.borrow();
        let mut results = Vec::new();
        for (node_id, node) in &d.tree.nodes {
            if node.parent.is_none() {
                continue;
            }
            if let Some(id_str) = node.attributes().get("data-render-surface") {
                // Only a surface in the document has a box: one inside a
                // detached subtree keeps a parent but is shown nowhere (#1768).
                if !connected(&d.tree, node_id) {
                    continue;
                }
                let surface_id: usize = match id_str.parse() {
                    Ok(id) => id,
                    Err(_) => continue,
                };
                // The painted box's origin (#203), and the layout size scaled
                // by the transform along each axis.
                let (abs_x, abs_y, _, _) = painted_element_box(&d.tree, node_id);
                let (_, _, t) = rinch_dom::paint::compute_absolute_position_and_transform(
                    &d.tree, node_id, 1.0,
                );
                let [a, b, c, dd, _, _] = t.as_coeffs();
                let (l, t, r, bottom) = rinch_dom::paint::content_box_insets(node);
                let (w, h) = (
                    (node.layout.width - l - r).max(0.0) * a.hypot(b) as f32,
                    (node.layout.height - t - bottom).max(0.0) * c.hypot(dd) as f32,
                );
                results.push((surface_id, (abs_x, abs_y, w, h)));
            }
        }
        results
    }

    /// Tell every `RenderSurface` in the document its painted box (top-left in
    /// logical px, size in physical px at `scale`), and returns their ids. What
    /// the desktop paints and an embedded context's scene run before the render
    /// callbacks (#1768).
    ///
    /// `forget_absent` also zeroes the size of every other registered inline
    /// surface, so its render callback is not run and a continuous one stops
    /// asking for frames while it is shown nowhere. Only for a host that runs
    /// every registered surface's callback (the desktop window): the registry
    /// is per thread, and an embedded context sharing the thread with another
    /// would zero that one's surfaces; it runs its own ids instead.
    pub fn update_render_surface_layouts(&mut self, scale: f32, forget_absent: bool) -> Vec<usize> {
        use crate::render_surface as rs;
        let mut ids = Vec::new();
        for (surface_id, rect) in self.all_surface_layout_rects() {
            rs::update_layout_rect_by_id(
                surface_id,
                rect.0,
                rect.1,
                (rect.2 * scale) as u32,
                (rect.3 * scale) as u32,
            );
            ids.push(surface_id);
        }
        #[cfg(any(feature = "windowing", feature = "embed"))]
        if forget_absent {
            let gone: Vec<usize> = self
                .laid_out_surfaces
                .iter()
                .copied()
                .filter(|id| !ids.contains(id))
                .collect();
            rs::forget_inline_surface_sizes(&gone);
        }
        #[cfg(not(any(feature = "windowing", feature = "embed")))]
        let _ = forget_absent;
        self.laid_out_surfaces.clone_from(&ids);
        ids
    }

    /// The surfaces this app's window shows, laid out for this paint (#2416):
    /// its `RenderSurface` components ([`Self::update_render_surface_layouts`],
    /// forgetting the size of one that left), and the named viewports (video,
    /// `GameViewport`) with a node in its document. What a desktop window's
    /// paint collects frames from and runs the render callbacks of; another
    /// window's are its own paint's.
    #[cfg(feature = "windowing")]
    pub(crate) fn window_surface_ids(&mut self, scale: f32) -> Vec<usize> {
        let mut ids = self.update_render_surface_layouts(scale, true);
        for (id, name) in crate::render_surface::viewport_surfaces() {
            if self.viewport_rect(&name).is_some() && !ids.contains(&id) {
                ids.push(id);
            }
        }
        ids
    }

    pub fn surface_layout_rect(&self, surface_id: usize) -> Option<ViewportRect> {
        let doc = self.doc.as_ref()?;
        let d = doc.borrow();
        let id_str = surface_id.to_string();
        for (node_id, node) in &d.tree.nodes {
            // Skip orphaned nodes
            if node.parent.is_none() {
                continue;
            }
            if node.attributes().get("data-render-surface") == Some(&id_str) {
                return Some(painted_element_box(&d.tree, node_id));
            }
        }
        None
    }
}
