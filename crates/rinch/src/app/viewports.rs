//! `data-viewport` nodes: their rects and clips, and the frames, holes and
//! surface ids each paint is handed (#349, #1387).

use super::*;

/// Viewport rectangle as (x, y, width, height) in logical pixels.
pub type ViewportRect = (f32, f32, f32, f32);

/// Which `data-viewport` nodes the last paint was handed a frame for, and
/// which of them it let punch a hole (issue #349); and which
/// `data-render-surface` ids it was handed a frame for (#1387).
///
/// These are inputs to paint that no DOM write carries: a surface that
/// unregisters, or delivers its first frame, changes what its node draws
/// while the node itself is untouched. So the shell hands every paint's sets
/// to [`RinchApp::install_viewport_frames`] /
/// [`RinchApp::install_viewport_holes`] /
/// [`RinchApp::note_render_surface_ids`], which compare them with these and
/// mark the nodes that differ paint-dirty.
#[cfg(feature = "windowing")]
#[derive(Default)]
pub(crate) struct ViewportPaintInputs {
    /// Names with a frame painted inline (software only; the GPU compositor
    /// draws its layers outside the scene), each with the surface whose frame
    /// it was (`ViewportFrames::sources`; `None` for a frame handed over with
    /// no source). The id is part of the input (#1388): with two surfaces
    /// registered under one name, the one on screen can go and leave the
    /// other's frame in the name's slot, a change no name set shows. The id,
    /// not the pixel buffer: a second owner of the buffer's `Arc` would make
    /// `SurfaceWriter::submit_frame` allocate a new one every frame.
    pub(super) frames: std::collections::HashMap<String, Option<usize>>,
    /// The `RenderSurface` ids with a frame painted inline (#1387).
    pub(super) surfaces: std::collections::HashSet<usize>,
    /// `rinch_dom::paint::set_active_viewports`' argument: the names that
    /// punch, or `None` for "every viewport punches" — which is also what a
    /// paint nobody installed anything for uses, hence the default.
    pub(super) holes: Option<std::collections::HashSet<String>>,
}

impl RinchApp {
    // ── Embed API helpers ─────────────────────────────────────────────
    // `has_focused_input` / `has_focused_contenteditable` now live in `focus.rs`
    // (repointed at `FocusTarget`, design A9/A10).

    /// Query the computed layout rect of a `GameViewport` component by name.
    ///
    /// Walks the DOM tree looking for a node with attribute
    /// `data-viewport={name}` and returns its absolute layout rect in logical
    /// pixels.  Returns `None` if no matching viewport is found.
    pub fn viewport_rect(&self, name: &str) -> Option<ViewportRect> {
        self.viewport_rect_with_radius(name).map(|(r, _)| r)
    }

    /// Like `viewport_rect`, but also returns the effective border-radius
    /// from the nearest ancestor with overflow clipping + border-radius.
    /// Returns `(rect, [tl, tr, br, bl])` where radii are in logical pixels.
    pub fn viewport_rect_with_radius(&self, name: &str) -> Option<(ViewportRect, [f32; 4])> {
        let doc = self.doc.as_ref()?;
        let d = doc.borrow();
        for (node_id, node) in &d.tree.nodes {
            if node.attributes().get("data-viewport") == Some(name) {
                // Compute absolute position by walking up the parent chain.
                // Also detect orphaned subtrees: if the walk reaches a node with
                // parent=None that isn't the root, this node was removed from the
                // live tree (its ancestor was removed via remove_node).
                // The rect the hole is *punched* at, which is the rect paint
                // cuts out of the clipping ancestors — the game renders into
                // it, so a transformed or `position: fixed` viewport must not
                // report an untransformed layout box (#203). The chain walk
                // below still runs, for the orphan check and the clip radii.
                let (abs_x, abs_y, _, _) = painted_element_box(&d.tree, node_id);
                let mut clip_radii = [0.0_f32; 4];
                let mut connected = false;
                let mut current = Some(node_id);
                while let Some(id) = current {
                    if let Some(n) = d.tree.get(id) {
                        // Check for overflow clipping ancestor with border-radius.
                        // `clips_overflow` is the shared predicate (#324) — this
                        // site used to read `overflow_y` alone, so a hole under
                        // an `overflow-x: clip` ancestor came back square.
                        //
                        // The radii are the **padding**-box ones (#536):
                        // `padding_box_radii` is the same per-corner reduction
                        // `clip_shape` applies for paint, at scale 1.0 since
                        // this walk works in logical px throughout. With no
                        // border this is identical to the plain `resolve()` of
                        // the computed `border-radius` it replaces.
                        //
                        // Both axes, not `clips_overflow()`'s OR (#535): a clip
                        // open on one axis is an infinite strip with no actual
                        // box corner inside it, so `clip_shape` itself hands
                        // back square (all-zero) radii unless both axes clip —
                        // this walk has to agree, or a hole under an
                        // `overflow-x: clip; overflow-y: visible` ancestor
                        // would come back rounded where paint draws it square.
                        let (n_clips_x, n_clips_y) = n.clip_axes();
                        //
                        // The compositor's corner mask is circular, so an
                        // elliptical corner (#977) is handed over as its
                        // smaller radius — a hole that stays inside the shape
                        // paint draws. Exact for circular corners.
                        if clip_radii == [0.0; 4] && n_clips_x && n_clips_y {
                            let r = rinch_dom::paint::padding_box_radii(n, 1.0).circular_within();
                            if r.top_left > 0.0
                                || r.top_right > 0.0
                                || r.bottom_right > 0.0
                                || r.bottom_left > 0.0
                            {
                                clip_radii = [
                                    r.top_left as f32,
                                    r.top_right as f32,
                                    r.bottom_right as f32,
                                    r.bottom_left as f32,
                                ];
                            }
                        }

                        if n.parent.is_none() {
                            // Only connected if this is the actual document root
                            connected = id == d.tree.root_id;
                        }
                        current = n.parent;
                    } else {
                        break;
                    }
                }
                if !connected {
                    continue; // orphaned subtree — skip
                }
                return Some((
                    (abs_x, abs_y, node.layout.width, node.layout.height),
                    clip_radii,
                ));
            }
        }
        None
    }

    /// Whether the viewport named `name` says it is ready to show its content
    /// (`rinch_dom::paint::viewport_ready`, issue #348): the first connected
    /// `data-viewport` node of that name carries no `data-viewport-ready`, or
    /// carries `"true"`. A name no connected node carries answers `true`:
    /// there is no node to say otherwise, and nothing to draw at either.
    pub fn viewport_ready(&self, name: &str) -> bool {
        let Some(doc) = self.doc.as_ref() else {
            return true;
        };
        let d = doc.borrow();
        let tree = &d.tree;
        tree.nodes
            .iter()
            .find(|(node_id, node)| {
                node.attributes().get("data-viewport") == Some(name) && {
                    let mut id = *node_id;
                    while let Some(parent) = tree.get(id).and_then(|n| n.parent) {
                        id = parent;
                    }
                    id == tree.root_id
                }
            })
            .is_none_or(|(_, node)| rinch_dom::paint::viewport_ready(node))
    }

    /// Hand this paint the frames the software backend draws **inline** at
    /// their `data-viewport` nodes — video (#358) and `GameViewport` (#361) —
    /// and name their damage. Call [`Self::clear_viewport_frames`] after
    /// [`Self::build_pixels`].
    ///
    /// The damage is the viewport nodes that delivered a **new** frame
    /// ([`Self::request_repaint`] plus [`Self::mark_viewport_nodes_paint_dirty`])
    /// and the ones that entered or left the frame map or the hole set since
    /// the last paint (`note_viewport_paint_inputs`, #349) — not a full
    /// repaint: a frame painted in paint order is repainted with
    /// whatever sits over it, so a HUD above a game needs no special case to
    /// stay drawn. A viewport in both sets as before, with no new frame, is
    /// not damaged — a hover elsewhere over a paused game does not repaint the
    /// game — but its frame is still installed, so a region that crosses it
    /// for some other reason redraws what was there.
    ///
    /// Installs the hole set too, and always — even an empty one — because
    /// `None` means "every viewport punches", which is the GPU compositor's
    /// rule and not this backend's (#186).
    #[cfg(feature = "windowing")]
    pub fn install_viewport_frames(&mut self, frames: crate::render_surface::ViewportFrames) {
        let crate::render_surface::ViewportFrames {
            frames,
            holes,
            fresh,
            sources,
            ..
        } = frames;
        self.note_viewport_paint_inputs(&frames, &sources, Some(&holes));
        rinch_dom::paint::set_active_viewports(Some(holes));
        if frames.is_empty() {
            return;
        }
        self.mark_fresh_viewports(&fresh);
        rinch_dom::paint::set_viewport_pixels(Some(frames));
    }

    /// The GPU window's half of [`Self::install_viewport_frames`] (#1768): the
    /// frames of the viewports painted **inline** in the scene (video, whose
    /// frames are CPU pixels), and the set of viewports that punch a hole for
    /// a compositor layer (`GameViewport`; `None` is "every viewport punches").
    /// Call [`Self::clear_viewport_frames`] after [`Self::build_scene`].
    #[cfg(feature = "windowing")]
    pub fn install_gpu_viewport_frames(
        &mut self,
        frames: crate::render_surface::ViewportFrames,
        holes: Option<std::collections::HashSet<String>>,
    ) {
        let crate::render_surface::ViewportFrames {
            frames,
            fresh,
            sources,
            ..
        } = frames;
        self.note_viewport_paint_inputs(&frames, &sources, holes.as_ref());
        rinch_dom::paint::set_active_viewports(holes);
        self.mark_fresh_viewports(&fresh);
        if !frames.is_empty() {
            rinch_dom::paint::set_viewport_pixels(Some(frames));
        }
    }

    /// Hand this paint the set of viewports that punch a hole — the GPU
    /// compositor's half of [`Self::install_viewport_frames`], whose frames are
    /// layers under the scene rather than part of it. `None` is "every viewport
    /// punches". Call `rinch_dom::paint::set_active_viewports(None)` after
    /// [`Self::build_scene`].
    ///
    /// A set that differs from the last paint's damages the viewports it
    /// differs in (issue #349): `build_scene` hands back the cached scene
    /// unless something asked for a repaint, and that scene has last paint's
    /// holes cut into it.
    #[cfg(feature = "windowing")]
    pub fn install_viewport_holes(&mut self, holes: Option<std::collections::HashSet<String>>) {
        self.note_viewport_paint_inputs::<()>(
            &Default::default(),
            &Default::default(),
            holes.as_ref(),
        );
        rinch_dom::paint::set_active_viewports(holes);
    }

    /// The damage of the viewports in `fresh`, those that delivered a new
    /// frame since the last paint: each connected node of those names that
    /// is **ready** (`rinch_dom::paint::viewport_ready`) is marked paint-dirty,
    /// and a repaint requested if any was. A node that says it is not ready
    /// shows its own placeholder, not the frame (#348), so a new frame changes
    /// nothing it draws and is no damage (#1400); the write that makes it
    /// ready again names its box, and paint then draws the newest frame.
    #[cfg(feature = "windowing")]
    pub(super) fn mark_fresh_viewports(&mut self, fresh: &std::collections::HashSet<String>) {
        if fresh.is_empty() {
            return;
        }
        let marked = self.mark_attribute_nodes_paint_dirty_where("data-viewport", |name, node| {
            fresh.contains(name) && rinch_dom::paint::viewport_ready(node)
        });
        if marked {
            self.request_repaint();
        }
    }

    /// Compare the `RenderSurface` ids this paint hands over a frame for (the
    /// keys of `collect_surface_pixels_by_id`'s map, and on the GPU window
    /// the surfaces drawn from their texture too) with the last paint's, and
    /// mark every `data-render-surface` node whose id joined or left
    /// paint-dirty (#1387). An id that leaves (its surface unregistered, or its
    /// buffer emptied, while the node stays mounted) changed what the node
    /// draws, and no DOM write or new frame says so. An unchanged set marks
    /// nothing.
    #[cfg(feature = "windowing")]
    pub(crate) fn note_render_surface_ids(&mut self, ids: std::collections::HashSet<usize>) {
        if ids == self.viewport_inputs.surfaces {
            return;
        }
        let changed: Vec<usize> = ids
            .symmetric_difference(&self.viewport_inputs.surfaces)
            .copied()
            .collect();
        self.mark_surface_nodes_paint_dirty(&changed);
        self.request_repaint();
        self.viewport_inputs.surfaces = ids;
    }

    /// Hand this software paint the `RenderSurface` frames it draws inline,
    /// by `data-render-surface` id (`collect_surface_pixels_by_id`), and name
    /// their damage: every surface in the map (marked here, at collect time:
    /// the collector has just cleared `needs_redraw`), and every id that
    /// joined or left the map since the last paint
    /// (`Self::note_render_surface_ids`, #1387). Undo with
    /// `rinch_dom::paint::set_surface_pixels(None)` after the paint.
    #[cfg(feature = "windowing")]
    pub fn install_surface_pixels(
        &mut self,
        pixels: std::collections::HashMap<usize, rinch_dom::paint::SurfacePixelData>,
    ) {
        self.note_render_surface_ids(pixels.keys().copied().collect());
        if pixels.is_empty() {
            return;
        }
        self.request_repaint();
        let ids: Vec<usize> = pixels.keys().copied().collect();
        self.mark_surface_nodes_paint_dirty(&ids);
        rinch_dom::paint::set_surface_pixels(Some(pixels));
    }

    /// Compare the viewport inputs this paint is about to use with the last
    /// paint's, and mark every viewport node whose inputs differ paint-dirty
    /// (issue #349).
    ///
    /// A viewport that gained or lost its frame, or started or stopped
    /// punching, draws something else although no DOM write and no new frame
    /// says so: a surface that unregisters while its node stays in the
    /// document is the plain case. What is marked is those nodes, so the
    /// frame stays a partial one, and the damage is each node's painted box,
    /// clipped as any node's is. That covers the frame and the hole alike:
    /// since #1866 the hole is the node clearing its own box when paint
    /// reaches it, through its clip chain and transform, so it lies inside
    /// that box (it used to be cut out of ancestor backgrounds at the
    /// untransformed rect, outside the damage, #1386).
    ///
    /// A change between `None` and a set marks every viewport node, whether or
    /// not its own hole changed. An unchanged set (every ordinary frame)
    /// allocates and marks nothing.
    #[cfg(feature = "windowing")]
    pub(super) fn note_viewport_paint_inputs<V>(
        &mut self,
        frames: &std::collections::HashMap<String, V>,
        sources: &std::collections::HashMap<String, usize>,
        holes: Option<&std::collections::HashSet<String>>,
    ) {
        let prev = &self.viewport_inputs;
        let same_frames = frames.len() == prev.frames.len()
            && frames
                .keys()
                .all(|n| prev.frames.get(n) == Some(&sources.get(n).copied()));
        if same_frames && prev.holes.as_ref() == holes {
            return;
        }

        let mut prev = std::mem::take(&mut self.viewport_inputs);
        let now_frames: std::collections::HashMap<String, Option<usize>> = frames
            .keys()
            .map(|n| (n.clone(), sources.get(n).copied()))
            .collect();
        // `None` is every viewport, so a change to or from it can move any.
        let every = prev.holes.is_some() != holes.is_some();
        // A name that joined, left, or now shows another surface's frame.
        let mut changed: Vec<&str> = now_frames
            .iter()
            .filter(|(n, id)| prev.frames.get(*n) != Some(id))
            .map(|(n, _)| n.as_str())
            .chain(
                prev.frames
                    .keys()
                    .filter(|n| !now_frames.contains_key(*n))
                    .map(String::as_str),
            )
            .collect();
        if let (Some(before), Some(now)) = (&prev.holes, holes) {
            changed.extend(now.symmetric_difference(before).map(String::as_str));
        }
        if every {
            self.mark_attribute_nodes_paint_dirty("data-viewport", |_| true);
        } else {
            self.mark_attribute_nodes_paint_dirty("data-viewport", |v| changed.contains(&v));
        }
        self.request_repaint();
        self.viewport_inputs = ViewportPaintInputs {
            frames: now_frames,
            holes: holes.cloned(),
            surfaces: std::mem::take(&mut prev.surfaces),
        };
    }

    /// Undo [`Self::install_viewport_frames`] once the frame is painted.
    #[cfg(feature = "windowing")]
    pub fn clear_viewport_frames() {
        rinch_dom::paint::set_active_viewports(None);
        rinch_dom::paint::set_viewport_pixels(None);
    }

    /// Mark every `data-viewport` node whose name is in `names` paint-dirty.
    ///
    /// The software backend paints video and `GameViewport` frames **inline**
    /// now (issues #358, #361), which puts them under the dirty-region cache — and a node that is not in
    /// `paint_dirty_nodes` is skipped when a region is in force. A video would
    /// therefore freeze on screen the moment any *other* node dirtied a small
    /// region, and one always does: the video controls' own timestamp ticks
    /// once a second, dirtying a text run outside the video's box.
    ///
    /// The marking has to happen at *collect* time, in the shell, not inside
    /// `build_pixels`: the frame collectors clear `needs_redraw` on their way
    /// past, so by the time `build_pixels` runs there is nothing left to ask.
    /// See [`Self::mark_surface_nodes_paint_dirty`], the `RenderSurface` half
    /// of the same job.
    pub fn mark_viewport_nodes_paint_dirty(&mut self, names: &[&str]) {
        if names.is_empty() {
            return;
        }
        self.mark_attribute_nodes_paint_dirty("data-viewport", |value| names.contains(&value));
    }

    /// Find the clip rect for a viewport by intersecting ALL overflow-clipping
    /// ancestors in the parent chain.
    ///
    /// Returns the absolute rect `(x, y, w, h)` that is the intersection of
    /// every ancestor with `overflow: hidden/scroll/auto/clip`. Returns `None`
    /// if there are no clipping ancestors.
    pub fn viewport_clip_rect(&self, name: &str) -> Option<ViewportRect> {
        // How far an ancestor's clip is extended past its own box on an axis
        // whose `overflow` computes to `visible` (#535) — same magnitude as
        // `rinch_dom::paint::clip::AXIS_UNBOUNDED`, which this cannot
        // reference directly (it is `pub(crate)` to `rinch-dom`).
        const VIEWPORT_CLIP_AXIS_UNBOUNDED: f32 = 1.0e7;
        let doc = self.doc.as_ref()?;
        let d = doc.borrow();
        for (_node_id, node) in &d.tree.nodes {
            // Skip orphaned nodes
            if node.parent.is_none() {
                continue;
            }
            if node.attributes().get("data-viewport") != Some(name) {
                continue;
            }

            // Helper: where a clipping ancestor is painted. Paint clips against
            // that box, so the intersection has to be taken there (#203).
            let abs_pos = |id: u64| -> (f32, f32) {
                let (x, y, _, _) = painted_element_box(&d.tree, id);
                (x, y)
            };

            // Walk ALL ancestors and intersect their clip rects
            let mut result: Option<(f32, f32, f32, f32)> = None; // x1, y1, x2, y2
            let mut current = node.parent;
            while let Some(id) = current {
                let Some(n) = d.tree.get(id) else { break };
                // The shared clip predicate (#324): this walk and the paint
                // bracket it is standing in for must agree about which
                // ancestors clip, or a viewport hole is cut to a rect the
                // painter never clipped to. And the shared shape (#536): the
                // bracket clips to the **padding** box, so this intersection
                // insets by the same `padding_box_insets` paint's `clip_shape`
                // does, or a hole under a bordered clipping ancestor would be
                // cut a border-width too large on each side.
                //
                // Per axis (#535), matching `clip_shape`: an ancestor clipping
                // on only one axis (`overflow-x: clip; overflow-y: visible`)
                // must not narrow the other — left unbounded by
                // `VIEWPORT_CLIP_AXIS_UNBOUNDED` rather than cut at its edge.
                let (clip_x, clip_y) = n.clip_axes();
                if clip_x || clip_y {
                    let (ax, ay) = abs_pos(id);
                    let (left, top, right, bottom) = rinch_dom::paint::padding_box_insets(n);
                    let (x1, x2) = if clip_x {
                        (ax + left, ax + n.layout.width - right)
                    } else {
                        (-VIEWPORT_CLIP_AXIS_UNBOUNDED, VIEWPORT_CLIP_AXIS_UNBOUNDED)
                    };
                    let (y1, y2) = if clip_y {
                        (ay + top, ay + n.layout.height - bottom)
                    } else {
                        (-VIEWPORT_CLIP_AXIS_UNBOUNDED, VIEWPORT_CLIP_AXIS_UNBOUNDED)
                    };
                    result = Some(match result {
                        None => (x1, y1, x2, y2),
                        Some((rx1, ry1, rx2, ry2)) => {
                            (rx1.max(x1), ry1.max(y1), rx2.min(x2), ry2.min(y2))
                        }
                    });
                }
                current = n.parent;
            }

            return result.map(|(x1, y1, x2, y2)| {
                let w = x2 - x1;
                let h = y2 - y1;
                if w > 0.0 && h > 0.0 {
                    (x1, y1, w, h)
                } else {
                    // Fully clipped — return zero-area rect
                    (0.0, 0.0, 0.0, 0.0)
                }
            });
        }
        None
    }
}
