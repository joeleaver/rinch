//! Deciding what a desktop GPU frame paints (#1718): unchanged, in full, or
//! only the damaged rects, with render surfaces split into their own layers
//! where they can be (#1865).

use super::overlay_frame::{px_rect, tile_rect, whole_tiles};
use super::*;

/// `r` without `k` (both `(x, y, width, height)` in device pixels): up to four
/// rects, the bands above and below `k`, and its left and right within them.
#[cfg(gpu_frames)]
pub(super) fn subtract_px(
    r: (u32, u32, u32, u32),
    k: (u32, u32, u32, u32),
) -> Vec<(u32, u32, u32, u32)> {
    let (rx1, ry1) = (r.0 + r.2, r.1 + r.3);
    let (kx1, ky1) = (k.0 + k.2, k.1 + k.3);
    if k.0 >= rx1 || kx1 <= r.0 || k.1 >= ry1 || ky1 <= r.1 {
        return vec![r];
    }
    let mut out = Vec::new();
    if k.1 > r.1 {
        out.push((r.0, r.1, r.2, k.1 - r.1));
    }
    if ky1 < ry1 {
        out.push((r.0, ky1, r.2, ry1 - ky1));
    }
    let (my0, my1) = (r.1.max(k.1), ry1.min(ky1));
    if k.0 > r.0 {
        out.push((r.0, my0, k.0 - r.0, my1 - my0));
    }
    if kx1 < rx1 {
        out.push((kx1, my0, rx1 - kx1, my1 - my0));
    }
    out
}

impl RinchApp {
    /// The work of [`Self::build_gpu_frame`], the frame named, not borrowed,
    /// for a render target of `w` x `h` device pixels. The embed overlay's
    /// frames are decided here too (`overlay_frame.rs`).
    #[cfg(gpu_frames)]
    pub(super) fn gpu_frame_kind(
        &mut self,
        scale: f64,
        size: (u32, u32),
        (w, h): (u32, u32),
        target: Option<rinch_dom::perf::FullRepaintReason>,
    ) -> GpuFrameKind {
        use rinch_dom::perf::Counter;
        #[cfg(software_shell)]
        self.note_gpu_frame();
        if !self.scene_dirty && target.is_none() {
            self.perf_add(Counter::PaintCachedFrames, 1);
            return GpuFrameKind::Unchanged;
        }
        let overlay = self.split.overlay.on;
        let paint_start = Instant::now();
        // Attributed (S4) only while something is kept split: a change
        // inside a kept region painted after its surface re-renders the
        // region's above slices and not below there.
        let attribute = self.split.enabled && !self.split.kept.is_empty();
        // A cached scene the renderer no longer holds is painted again, in
        // full, but with nothing in the document changed there is no damage
        // to work out: its paint-dirty lists are empty.
        let FrameDamage {
            mut full,
            mut damage,
            ghost_now,
            inspect_now,
            tooltip_now,
            mut by_node,
        } = self.frame_damage(scale, w, h, target, true, attribute);
        if overlay {
            damage = whole_tiles(&damage, w, h);
            if damage.is_full() {
                full.get_or_insert(rinch_dom::perf::FullRepaintReason::RegionTooLarge);
            }
            for r in by_node.iter_mut().flatten().flat_map(|d| &mut d.rects) {
                *r = tile_rect(*r);
            }
        }
        // The lists are consumed: the software pixmap (should this window
        // present with it again) no longer has a region to catch up with.
        #[cfg(software_shell)]
        {
            self.has_previous_frame = false;
        }
        // A drag ghost reads its backdrop over every viewport a frame splits
        // (`Slicing::taint_all`), and a partial frame may split none.
        let taints =
            self.split.overlay.tainted || (ghost_now.is_some() && !self.split.kept.is_empty());
        if overlay && taints && full.is_none() && !damage.is_empty() {
            full = Some(rinch_dom::perf::FullRepaintReason::Invalidated);
        }

        // Split surfaces (#1865). A frame whose damage meets a kept surface's
        // region repaints all of the region: every node over it is painted
        // again, the surface split again, and its slices replaced whole. A
        // window that stops splitting repaints in full, its surfaces back in
        // the scene.
        let split_window = peniko::kurbo::Rect::new(0.0, 0.0, w as f64, h as f64);
        if !self.split.enabled && !self.split.kept.is_empty() && full.is_none() {
            full = Some(rinch_dom::perf::FullRepaintReason::Invalidated);
        }
        // The frame's own damage, before any region is added to it: what
        // tells a moved blocker from a change painted over it (#2511).
        let own_damage: Vec<peniko::kurbo::Rect> = damage.rects().to_vec();
        // Damage meeting a kept region has the region added, to a fixpoint:
        // a region added can merge the damage into a rect that meets another
        // (#1899 review, case 3).
        let mut split_hit: Vec<usize> = Vec::new();
        let meets = |d: &rinch_dom::paint::DamageRegion, r: &peniko::kurbo::Rect| {
            d.rects()
                .iter()
                .any(|d| d.x0 < r.x1 && r.x0 < d.x1 && d.y0 < r.y1 && r.y0 < d.y1)
        };
        // The damage's rects are disjoint: R is covered when what they hold
        // of it is all of it.
        let covers = |d: &rinch_dom::paint::DamageRegion, r: &peniko::kurbo::Rect| {
            split_seen::covers(d.rects(), r)
        };
        // A kept region is added whole when the damage meets it or the
        // surface element's ink (its shadow, border, padding): the frame
        // paints the surface there and splits it again, and a slice needs
        // all of R painted. Without the ink, damage on a shadow alone was
        // caught only after the paint, and the frame painted twice (#1899
        // review: a caret blinking in a surface's shadow, every blink).
        let grow =
            |damage: &mut rinch_dom::paint::DamageRegion,
             full: &mut Option<rinch_dom::perf::FullRepaintReason>,
             hit: &mut Vec<usize>,
             kept: &[(usize, peniko::kurbo::Rect)],
             ink: &std::collections::HashMap<usize, peniko::kurbo::Rect>| {
                // An overlay patches a kept slice instead.
                let mut changed = !overlay;
                while changed && full.is_none() {
                    changed = false;
                    for (id, r) in kept {
                        if !hit.contains(id)
                            && (meets(damage, r) || ink.get(id).is_some_and(|k| meets(damage, k)))
                        {
                            hit.push(*id);
                            changed = true;
                            if damage.add(*r) {
                                *full = Some(rinch_dom::perf::FullRepaintReason::RegionTooLarge);
                            }
                        }
                    }
                }
            };
        if self.split.enabled && full.is_none() && !damage.is_empty() {
            grow(
                &mut damage,
                &mut full,
                &mut split_hit,
                &self.split.kept,
                &self.split.ink,
            );
        }
        // S4: the changes meeting a kept region are placed in paint order
        // against its surface's split: paint reports when it starts each node
        // that paints one (`set_paint_order_watch`).
        let rect_meets = |a: &peniko::kurbo::Rect, b: &peniko::kurbo::Rect| {
            a.x0 < b.x1 && b.x0 < a.x1 && a.y0 < b.y1 && b.y0 < a.y1
        };
        let by_node = by_node.filter(|_| full.is_none() && (overlay || !split_hit.is_empty()));
        let watch: Vec<u64> = by_node
            .iter()
            .flatten()
            .filter(|d| {
                d.rects
                    .iter()
                    .any(|r| self.split.kept.iter().any(|(_, k)| rect_meets(r, k)))
            })
            .filter_map(|d| d.node)
            .collect();
        if !watch.is_empty()
            && let Some(doc) = &self.doc
        {
            rinch_dom::paint::set_paint_order_watch(&doc.borrow().tree, &watch, true);
        }
        // Opened only for a frame with a GPU frame to split: with none, the
        // painter keeps no mirror of the open clips at all.
        let slicing = (overlay
            || (self.split.enabled
                && self.split.suspended == 0
                && rinch_dom::paint::has_surface_gpu_images()))
        .then_some(split_window);
        self.split.suspended = self.split.suspended.saturating_sub(1);
        // The memory cap's refusals (D6) are retried when the cap grows, or
        // after a while. A resize that does not grow it keeps them (#1911
        // review: a resize storm otherwise painted every frame twice).
        self.split.capped_frames = self.split.capped_frames.saturating_sub(1);
        if crate::split_frame::cap_grew(self.split.capped_at, (w, h))
            || self.split.capped_frames == 0
        {
            self.split.capped.clear();
        }
        self.split.capped_at = (w, h);
        // The overlay has no game to draw in the scene instead: no cap.
        let cap = if overlay {
            u64::MAX
        } else {
            crate::split_frame::split_memory_cap((w, h))
        };
        // A surface this frame may split that it does not keep (splitting
        // back on, a suspension run out, its blocker repainted, a cap retry)
        // has its region added as a kept one's is, from where a sliced paint
        // last found it (#2511); a blocked one only when its blocker may have
        // moved (`SeenSurfaces::may_split`). Without it the slice came out short and the
        // frame was painted again with the region added: this paints that
        // once. After the kept regions' growth and the S4 watch, which are
        // what they were, so a frame paints what its second paint did.
        if !overlay && slicing.is_some() && full.is_none() && !damage.is_empty() {
            loop {
                let mut changed = false;
                let offered =
                    self.split
                        .seen
                        .may_split(&self.split.kept, &self.split.capped, &own_damage);
                for s in &offered {
                    if !split_hit.contains(&s.id)
                        && (meets(&damage, &s.region) || meets(&damage, &s.ink))
                    {
                        split_hit.push(s.id);
                        changed = true;
                        if damage.add(s.region) {
                            full = Some(rinch_dom::perf::FullRepaintReason::RegionTooLarge);
                        }
                    }
                }
                if !changed || full.is_some() {
                    break;
                }
                grow(
                    &mut damage,
                    &mut full,
                    &mut split_hit,
                    &self.split.kept,
                    &self.split.ink,
                );
            }
        }

        // A layered frame judges whole each reason it meets that keeps its
        // `GameViewport`s from being split (#3929).
        if self.split.base_probe
            && full.is_none()
            && !damage.is_empty()
            && self.split.base_reasons.grow(&mut damage)
        {
            full = Some(rinch_dom::perf::FullRepaintReason::RegionTooLarge);
        }

        let mut partial = full.is_none() && !damage.is_empty();
        // The kept regions below is not re-rendered over this frame (S4).
        let mut below_kept: Vec<(u32, u32, u32, u32)> = Vec::new();
        if full.is_some() || partial {
            self.split.overlay.tainted = false;
            let mut slices;
            loop {
                let rects = partial.then(|| damage.rects().to_vec());
                slices = loop {
                    let slices =
                        self.paint_frame_scene(scale, size, rects.as_deref(), ghost_now, slicing);
                    if slices.iter().any(|s| s.tainted) {
                        // Something over a surface reads its backdrop (D5a):
                        // this frame is painted again with every surface in
                        // the scene.
                        if overlay {
                            self.split.overlay.tainted = true;
                            full.get_or_insert(rinch_dom::perf::FullRepaintReason::Invalidated);
                            partial = false;
                            break self.paint_frame_scene(scale, size, None, ghost_now, None);
                        }
                        self.split.suspended = SPLIT_TAINT_FRAMES;
                        break self.paint_frame_scene(
                            scale,
                            size,
                            rects.as_deref(),
                            ghost_now,
                            None,
                        );
                    }
                    // The memory cap (D6): what stays split from earlier
                    // frames, then this frame's slices in paint order until
                    // one does not fit. It and the rest are painted again in
                    // the scene, and stay there until the cap is retried.
                    let new: Vec<_> = slices
                        .iter()
                        .map(crate::split_frame::SliceCost::of)
                        .collect();
                    let kept: Vec<_> = if full.is_some() {
                        Vec::new()
                    } else {
                        self.split
                            .costs
                            .iter()
                            .filter(|c| {
                                !split_hit.contains(&c.surface_id)
                                    && !new.iter().any(|n| n.surface_id == c.surface_id)
                            })
                            .copied()
                            .collect()
                    };
                    let over = crate::split_frame::over_cap(&kept, &new, cap);
                    if over.is_empty() {
                        break slices;
                    }
                    if over.iter().all(|id| self.split.capped.contains(id)) {
                        // The painter split what it was told to refuse: a
                        // painter bug. Every surface goes to the scene rather
                        // than paint forever, and splitting is suspended as
                        // for taint, so a broken painter does not pay a
                        // second paint every frame in silence.
                        debug_assert!(
                            false,
                            "the painter split a surface refused for the cap: {over:?}"
                        );
                        if !self.split.cap_guard_logged {
                            self.split.cap_guard_logged = true;
                            tracing::error!(
                                "rinch: the painter split render surfaces {over:?} refused for the \
                                 split memory cap; splitting suspended (#1865 D6)"
                            );
                        }
                        self.split.suspended = SPLIT_TAINT_FRAMES;
                        break self.paint_frame_scene(
                            scale,
                            size,
                            rects.as_deref(),
                            ghost_now,
                            None,
                        );
                    }
                    #[cfg(debug_assertions)]
                    for id in &over {
                        tracing::debug!(
                            "rinch: render surface {id} drawn in-scene: split memory cap \
                             ({cap} bytes, #1865 D6)"
                        );
                    }
                    if self.split.capped.is_empty() {
                        self.split.capped_frames = SPLIT_CAP_RETRY_FRAMES;
                    }
                    self.split.capped.extend(over);
                    #[cfg(test)]
                    {
                        self.split.cap_repaints += 1;
                    }
                };
                // A slice is whole only if the frame painted all of its region:
                // a partial frame culls what is over R outside its damage
                // (the surface itself is painted, and split, by its ink rect:
                // padding, border, shadow; #1899 review). A split whose R the
                // damage does not cover has its R added, and the frame is
                // painted again.
                if !partial {
                    break;
                }
                let short: Vec<(usize, peniko::kurbo::Rect)> = if overlay {
                    self.overlay_short_regions(&slices, &damage)
                } else {
                    slices
                        .iter()
                        .map(|s| (s.surface_id, split_seen::rect_of(s.region)))
                        .filter(|(_, r)| !r.is_zero_area() && !covers(&damage, r))
                        .collect()
                };
                if short.is_empty() {
                    break;
                }
                for (id, r) in &short {
                    if !split_hit.contains(id) {
                        split_hit.push(*id);
                    }
                    if damage.add(if overlay { tile_rect(*r) } else { *r }) {
                        full = Some(rinch_dom::perf::FullRepaintReason::RegionTooLarge);
                    }
                }
                grow(
                    &mut damage,
                    &mut full,
                    &mut split_hit,
                    &self.split.kept,
                    &self.split.ink,
                );
                partial = full.is_none();
            }
            if !watch.is_empty()
                && let Some(doc) = &self.doc
            {
                rinch_dom::paint::set_paint_order_watch(&doc.borrow().tree, &watch, false);
            }
            // S4: a kept surface split again at the same region, where every
            // change that meets the region was painted after its split, left
            // below unchanged there: it went to the region's above slices,
            // and below is cut out around the region. Below is not
            // re-rendered over it. A change placed by no node's paint (a
            // removed node, a moved or reordered subtree) is not after it.
            if partial && let Some(by_node) = &by_node {
                let starts = self.painter.node_starts();
                for (i, sl) in slices.iter().enumerate() {
                    let r = split_seen::rect_of(sl.region);
                    // A surface whose region moved was moved by its own node
                    // or an ancestor, painted before its split: that change
                    // is not above-only, so no check of the region is
                    // needed here (#1923 review: the check was unreachable).
                    let was_kept = if overlay {
                        self.split.kept.iter().any(|(id, _)| *id == sl.surface_id)
                    } else {
                        split_hit.contains(&sl.surface_id)
                    };
                    if !was_kept || r.is_zero_area() {
                        continue;
                    }
                    let above_only = by_node.iter().all(|d| {
                        !d.rects.iter().any(|q| rect_meets(q, &r))
                            || d.node
                                .and_then(|n| starts.get(&n))
                                .is_some_and(|&first| first > i)
                    });
                    if above_only {
                        below_kept.push(sl.region);
                    }
                }
            }
            if self.split.enabled || !self.split.kept.is_empty() {
                let all = full.is_some();
                let mut patch = Vec::new();
                if overlay {
                    (split_hit, patch) =
                        self.overlay_split_change(&slices, (!all).then_some(&damage));
                }
                let before: Vec<usize> = self.split.kept.iter().map(|(id, _)| *id).collect();
                if all {
                    self.split.kept.clear();
                    self.split.costs.clear();
                    self.split.ink.clear();
                } else {
                    self.split.kept.retain(|(id, _)| !split_hit.contains(id));
                    self.split
                        .costs
                        .retain(|c| !split_hit.contains(&c.surface_id));
                }
                for s in &slices {
                    self.split.ink.insert(s.surface_id, s.ink);
                    self.split.kept.retain(|(id, _)| *id != s.surface_id);
                    self.split.costs.retain(|c| c.surface_id != s.surface_id);
                    self.split.costs.push(crate::split_frame::SliceCost::of(s));
                    self.split
                        .kept
                        .push((s.surface_id, split_seen::rect_of(s.region)));
                }
                // A split surface gone frees memory: the refused are tried
                // again (D6). Not one the cap itself just sent to the scene,
                // which would retry, and refuse, on every frame.
                if before.iter().any(|id| {
                    !self.split.kept.iter().any(|(k, _)| k == id) && !self.split.capped.contains(id)
                }) {
                    self.split.capped.clear();
                }
                self.split.change = Some(crate::split_frame::SplitChange {
                    drop: split_hit,
                    all,
                    add: slices,
                    patch,
                    rects: if overlay && !all {
                        damage.rects().iter().map(|r| px_rect(*r, w, h)).collect()
                    } else {
                        Vec::new()
                    },
                });
            }
        }
        self.last_ghost_rect = ghost_now;
        self.last_inspect_rect = inspect_now;
        self.title_tooltip.last_rect = tooltip_now;

        if let Some(doc) = &self.doc {
            let d = doc.borrow();
            let perf = &d.tree.perf;
            let surface_px = w as u64 * h as u64;
            match full {
                Some(reason) => {
                    perf.bump(Counter::PaintFrames);
                    perf.add(Counter::SurfacePx, surface_px);
                    perf.full_repaint(reason);
                    perf.add(Counter::RepaintedPx, surface_px);
                }
                None if damage.is_empty() => perf.bump(Counter::RepaintNone),
                None => {
                    perf.bump(Counter::PaintFrames);
                    perf.add(Counter::SurfacePx, surface_px);
                    perf.bump(Counter::RepaintPartial);
                    perf.add(Counter::DamageRects, damage.rects().len() as u64);
                    perf.add(Counter::RepaintedPx, (damage.area() as u64).min(surface_px));
                }
            }
            // The last pass over the scene, the one that is rendered; none
            // when nothing was painted, and the painter still holds an old one.
            if full.is_some() || partial {
                perf.add(Counter::VelloClipTiles, self.painter.clip_tiles());
            }
            // What this frame's glyph draws did (#2286): the atlas's hits,
            // misses, uploads and evictions, and the outlines.
            self.painter.take_glyph_stats().add_to(perf);
            perf.add_elapsed(Counter::TimePaintNs, paint_start);
        }
        self.scene_dirty = false;
        self.scene_is_full = full.is_some();
        self.scene_sliced = overlay;

        if full.is_some() {
            return GpuFrameKind::Full;
        }
        if !partial {
            return GpuFrameKind::Unchanged;
        }
        if !below_kept.is_empty() {
            self.perf_add(Counter::SplitBelowKept, below_kept.len() as u64);
        }
        GpuFrameKind::partial(&damage, &below_kept, w, h)
    }
}

impl GpuFrameKind {
    /// The frame that renders `damage` of a `w` x `h` target, but not what
    /// `below_kept` holds of it (S4).
    pub(super) fn partial(
        damage: &rinch_dom::paint::DamageRegion,
        below_kept: &[(u32, u32, u32, u32)],
        w: u32,
        h: u32,
    ) -> Self {
        // Whole device pixels: the damage is (`compute_damage` rounds out),
        // but a rect is never trusted to be.
        let mut rects: Vec<_> = damage
            .rects()
            .iter()
            .map(|r| px_rect(*r, w, h))
            .filter(|r| r.2 > 0 && r.3 > 0)
            .collect();
        for k in below_kept {
            rects = rects.iter().flat_map(|r| subtract_px(*r, *k)).collect();
        }
        if rects.is_empty() {
            return Self::Unchanged;
        }
        // The target reaches from the surface's origin to the damage's far
        // corner, and the scene is rendered there untranslated: Vello's
        // output for a pixel depends on where the target puts it (a scene
        // translated by 31px drew a glyph edge 7 levels off), so a partial
        // frame drawn anywhere else would not be the full frame's pixels.
        let far = |edge: fn(&(u32, u32, u32, u32)) -> u32| rects.iter().map(edge).max();
        Self::Partial {
            size: (
                far(|r| r.0 + r.2).unwrap_or(0),
                far(|r| r.1 + r.3).unwrap_or(0),
            ),
            rects,
        }
    }

    /// The frame, with the scene the painter holds.
    pub(super) fn frame(self, scene: &Scene) -> GpuFrame<'_> {
        match self {
            Self::Unchanged => GpuFrame::Unchanged,
            Self::Full => GpuFrame::Full(scene),
            Self::Partial { size, rects } => GpuFrame::Partial { scene, size, rects },
        }
    }
}
