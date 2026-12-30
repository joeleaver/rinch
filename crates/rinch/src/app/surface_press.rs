//! A press on a render surface: finding the surface under a point, its local
//! coordinates, and the press itself, which the surface takes along with the
//! pointer capture and the keyboard focus.

use super::*;

impl RinchApp {
    /// Phase 0 of [`RinchApp::handle_click`]: a press on a render surface goes
    /// to the surface, which takes the pointer (if `delivers`) and the
    /// keyboard (if `focuses`). `true` when the press was the surface's; a
    /// press elsewhere that `focuses` drops a surface's keyboard focus, and
    /// answers `false`.
    pub(super) fn press_render_surface(
        &mut self,
        doc: &Rc<RefCell<RinchDocument>>,
        x: f32,
        y: f32,
        button: MouseButton,
        (delivers, focuses): (bool, bool),
    ) -> bool {
        let surface_hit = {
            let d = doc.borrow();
            if let Some(hit_id) = self.shared_hit(&d, x, y) {
                Self::find_render_surface_at_full(&d.tree, hit_id, x, y)
            } else {
                None
            }
        };

        if let Some((surface_id, surface_node, local_x, local_y)) = surface_hit {
            // Dispatch the press to the surface (every click, regardless of
            // whether focus changes), and give it the pointer until the
            // release: its moves and its release go to this surface
            // wherever they happen (`SurfaceEvent`'s capture note).
            // A press of another button while this pointer already holds
            // a surface is a chord: the first press keeps its capture
            // until its own button comes up (#1087), and this one waits for
            // its release beside it. An earlier press of the same button has
            // ended by now (`end_repeated_surface_press`, the heal).
            let pointer = crate::render_surface::current_pointer(true);
            if delivers {
                let press = super::SurfaceCapture {
                    pointer: pointer.id,
                    device: pointer,
                    button,
                    surface: surface_id,
                    node: surface_node,
                    at: (x, y),
                };
                if self
                    .surface_captures
                    .iter()
                    .any(|c| c.pointer == pointer.id)
                {
                    self.surface_chords.push(press);
                } else {
                    self.surface_captures.push(press);
                }
                crate::render_surface::dispatch_surface_pointer(
                    surface_id,
                    crate::render_surface::PointerPhase::Down(
                        crate::render_surface::SurfaceMouseButton::from_platform(button),
                    ),
                    local_x,
                    local_y,
                    pointer,
                );
            }

            // Take keyboard focus through the arbiter: it tears down whatever
            // was focused before (input / CE / editor / a prior surface), then
            // we register this surface. `set_focused_surface` dispatches
            // `FocusGained` (and `FocusLost` to any prior surface) — surfaces
            // are routed by `FocusTarget::Surface` now, not the old keyboard
            // interceptor hijack.
            if focuses && self.set_focus_target(FocusTarget::Surface(surface_id)) {
                crate::render_surface::set_focused_surface(Some(surface_id));
            }

            return true;
        }

        // Clicking outside any surface drops surface focus (the arbiter's
        // teardown dispatches FocusLost). Other targets are taken below.
        if focuses && matches!(self.focus_target, FocusTarget::Surface(_)) {
            self.set_focus_target(FocusTarget::None);
        }
        false
    }

    /// Walk up from `hit_id` looking for a `data-render-surface` attribute.
    ///
    /// Returns `(surface_id, local_x, local_y)` where local coords are
    /// relative to the surface element's top-left corner.
    pub(crate) fn find_render_surface_at(
        tree: &rinch_dom::NodeTree,
        hit_id: u64,
        screen_x: f32,
        screen_y: f32,
    ) -> Option<(usize, f32, f32)> {
        Self::find_render_surface_at_full(tree, hit_id, screen_x, screen_y)
            .map(|(sid, _nid, lx, ly)| (sid, lx, ly))
    }

    /// Like `find_render_surface_at` but also returns the surface's DOM node ID.
    pub(crate) fn find_render_surface_at_full(
        tree: &rinch_dom::NodeTree,
        hit_id: u64,
        screen_x: f32,
        screen_y: f32,
    ) -> Option<(usize, u64, f32, f32)> {
        let mut current = Some(hit_id);
        while let Some(nid) = current {
            if let Some(node) = tree.get(nid) {
                if let Some(id_str) = node.attributes().get("data-render-surface") {
                    if let Ok(surface_id) = id_str.parse::<usize>() {
                        let (local_x, local_y) =
                            Self::surface_local_coords(tree, nid, screen_x, screen_y);
                        return Some((surface_id, nid, local_x, local_y));
                    }
                }
                current = node.parent;
            } else {
                break;
            }
        }
        None
    }

    /// Compute screen-to-local coordinates for a surface DOM node.
    ///
    /// The surface's own space, not the painted box's origin subtracted: the
    /// app renders into a buffer sized from the surface's layout box, so a
    /// pointer inside a `transform: scale()` container has to come back divided
    /// rather than merely shifted (#203).
    pub(crate) fn surface_local_coords(
        tree: &rinch_dom::NodeTree,
        surface_dom_node: u64,
        screen_x: f32,
        screen_y: f32,
    ) -> (f32, f32) {
        if tree.get(surface_dom_node).is_none() {
            return (screen_x, screen_y);
        }
        pointer_in_node(tree, surface_dom_node, screen_x, screen_y)
    }
}
