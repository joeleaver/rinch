//! Clip masks: [`ClipMask`], the pool of surface-sized masks, the damage
//! clip and [`Painter::push_clip`].

use peniko::Fill;
use peniko::kurbo::Affine;

use tiny_skia::{Mask, Transform};

use crate::paint::painter::{PaintShape, Painter};

use super::TinySkiaPainter;
use super::convert::{affine_to_transform, shape_to_path, to_fill_rule};
#[cfg(debug_assertions)]
use super::device_rect::debug_assert_full;
use super::device_rect::{DEVICE_PAD, DeviceRect, device_rect_within, full_coverage_rect};
use super::layers::LayerState;
use super::stats::POOL_MAX;

/// A clip mask plus the part of it that can be non-zero.
///
/// tiny-skia takes a mask only at the size of the pixmap it masks, so a mask
/// is always surface-sized; what `bounds` buys is that nothing ever *touches*
/// more of it than the clip covers. Creating one costs nothing (it comes
/// zeroed out of the pool), filling it costs its path, intersecting it with
/// its parent costs its bounds, and returning it to the pool costs zeroing its
/// bounds again. Before, every one of those was a whole-surface pass — the
/// allocation's zeroing included — per clip push (card K24, #F3 of the paint
/// audit).
pub(super) struct ClipMask {
    pub(super) mask: Mask,
    /// Outside this rect every byte of `mask` is zero.
    pub(super) bounds: DeviceRect,
    /// Inside this rect every byte of `mask` is 255 — a conservative
    /// under-estimate, `EMPTY` whenever unknown (#907). A clip whose own
    /// non-zero area lies inside it needs no intersection: `m * 255` rounds
    /// back to `m`.
    pub(super) full: DeviceRect,
    /// This mask is a partial repaint's damage clip and nothing else: no clip
    /// is open above it, not even one [`TinySkiaPainter::push_clip`] skipped
    /// (#1007). Only [`TinySkiaPainter::push_damage_clip`] sets it; see
    /// [`TinySkiaPainter::draw_is_masked`] for what it buys.
    pub(super) damage_only: bool,
}

impl TinySkiaPainter {
    /// An all-zero surface-sized mask: from the pool when one is there.
    pub(super) fn acquire_mask(&mut self) -> Mask {
        self.mask_use.acquired();
        if !self.reference_mode
            && let Some(m) = self.mask_pool.pop()
        {
            return m;
        }
        self.stats.surface_allocs += 1;
        Mask::new(self.pixmap.width(), self.pixmap.height()).expect("failed to create clip mask")
    }

    /// Hand a mask back: zero what it may hold, then pool it.
    pub(super) fn release_mask(&mut self, mut m: ClipMask) {
        self.mask_use.released();
        if self.reference_mode
            || self.mask_pool.len() >= POOL_MAX
            || m.mask.width() != self.pixmap.width()
            || m.mask.height() != self.pixmap.height()
        {
            return;
        }
        let b = m.bounds;
        if !b.is_empty() {
            let stride = m.mask.width() as usize;
            let data = m.mask.data_mut();
            for y in b.y0 as usize..b.y1 as usize {
                data[y * stride + b.x0 as usize..y * stride + b.x1 as usize].fill(0);
            }
        }
        self.mask_pool.push(m.mask);
    }

    /// Open a partial repaint's damage clip: [`Painter::push_clip`] of the
    /// region's rects, closed by [`Painter::pop_layer`] like any clip, and
    /// pushed with no clip already open (a damage clip pushed inside another
    /// clip is an ordinary clip).
    ///
    /// What it adds is that the frame it clips paints the same bytes as the
    /// full repaint of that frame (#1007). tiny-skia draws an opaque solid or
    /// gradient `SourceOver` fill through two different pipelines depending
    /// on whether a mask is passed: with none it reduces `SourceOver` to
    /// `Source` and lerps each anti-aliased edge pixel toward the colour,
    /// with one it scales the colour by the coverage and blends it over, and
    /// the two round differently — one LSB on about half of a rounded box's
    /// edge pixels over a non-transparent backdrop. A full repaint draws a
    /// box outside every clip unmasked, and the partial repaint used to draw
    /// it through the damage mask, so a rounded card inside the damage kept
    /// corners that no full repaint of the same scene would draw.
    ///
    /// So while the damage clip is the only clip open, a fill or stroke whose
    /// device bounds lie inside one damage rect — where the mask is 255 — is
    /// drawn with no mask (`Self::draw_is_masked`). Any clip pushed
    /// above it, including one [`Painter::push_clip`] skips as covering the
    /// damage (#907), ends that: the full repaint masks those draws by that
    /// clip, and a mask whose bytes are 255 goes through the masked pipeline
    /// either way. An opacity layer does not end it — the full repaint draws
    /// the layer's content unmasked too.
    ///
    /// Not covered: a draw that straddles a damage rect's edge still needs
    /// the mask, so an opaque anti-aliased edge of it inside the damage can
    /// still land one LSB away from the full repaint's.
    pub fn push_damage_clip(&mut self, damage: &crate::paint::DamageRegion) {
        let rects = damage.rects();
        let shape = match rects {
            [one] => PaintShape::Rect(*one),
            _ => PaintShape::BezPath(damage.clip_path()),
        };
        let fresh = self.clip_mask.is_none();
        Painter::push_clip(self, Fill::NonZero, Affine::IDENTITY, &shape);
        if !fresh {
            // Inside another clip this is an ordinary clip, and the rects the
            // open damage clip (if any) is tested against stay its own.
            return;
        }
        let (w, h) = (self.pixmap.width(), self.pixmap.height());
        self.damage_rects.clear();
        self.damage_rects.extend(rects.iter().filter_map(|r| {
            // The pixels a rect covers whole: its rects are whole-pixel, so
            // this is the rect itself, clamped to the surface.
            let c = |v: f64, limit: u32| v.clamp(0.0, limit as f64);
            let d = DeviceRect {
                x0: c(r.x0.ceil(), w) as u32,
                y0: c(r.y0.ceil(), h) as u32,
                x1: c(r.x1.floor(), w) as u32,
                y1: c(r.y1.floor(), h) as u32,
            };
            (!d.is_empty()).then_some(d)
        }));
        if let Some(m) = self.clip_mask.as_mut() {
            m.damage_only = true;
        }
    }

    /// Whether a fill or stroke whose local bounds are `x0..x1` x `y0..y1`
    /// under `ts`, padded by `pad` device pixels, is drawn through the clip in
    /// force. Not where that clip is the damage clip alone and the draw lies
    /// inside one of its rects: there it takes the full repaint's unmasked
    /// pipeline (#1007, see [`Self::push_damage_clip`]). `pad` has to cover
    /// every pixel the draw can write, since an unmasked draw is clipped by
    /// nothing but the surface.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_is_masked(
        &self,
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        ts: Transform,
        pad: f32,
    ) -> bool {
        let Some(m) = self.clip_mask.as_ref() else {
            return false;
        };
        if m.damage_only {
            let (w, h) = (self.pixmap.width(), self.pixmap.height());
            let r = DeviceRect::from_local(x0, y0, x1, y1, ts, pad, w, h);
            if !r.is_empty() && self.damage_rects.iter().any(|d| device_rect_within(r, *d)) {
                return false;
            }
        }
        true
    }

    /// A copy of `m`: its bounds copied into a pooled mask.
    pub(super) fn clone_mask(&mut self, m: &ClipMask) -> ClipMask {
        if self.reference_mode {
            self.stats.surface_allocs += 1;
            return ClipMask {
                mask: m.mask.clone(),
                bounds: m.bounds,
                full: m.full,
                damage_only: false,
            };
        }
        let mut mask = self.acquire_mask();
        let b = m.bounds;
        if !b.is_empty() {
            let stride = mask.width() as usize;
            let src = m.mask.data();
            let dst = mask.data_mut();
            for y in b.y0 as usize..b.y1 as usize {
                let row = y * stride;
                dst[row + b.x0 as usize..row + b.x1 as usize]
                    .copy_from_slice(&src[row + b.x0 as usize..row + b.x1 as usize]);
            }
        }
        ClipMask {
            mask,
            bounds: b,
            full: m.full,
            damage_only: false,
        }
    }

    pub(super) fn push_clip_impl(&mut self, fill: Fill, transform: Affine, shape: &PaintShape) {
        self.stats.clip_masks += 1;
        let previous_mask = self.clip_mask.take();

        // Both give-up branches below share one rule, and it is a rule about
        // this painter rather than about these two branches:
        //
        // > **A fast path that skips clipping work must still preserve the clip
        // > it inherited.**
        //
        // That is the painter-level cousin of #547's "giving up is not a licence
        // to narrow", and it is stated as the rule rather than as a count of
        // instances because the count kept being wrong. `.take()` above left
        // `self.clip_mask` at `None`, which is not "no new clip" but "no clip at
        // all", so a give-up did not merely fail to add a clip — it dropped the
        // *enclosing* one for the whole subtree, and content painted straight
        // through an ancestor's `overflow: hidden`. Measured, in review of #540,
        // and worth stating because it is strictly worse than the symptom the
        // bug was reported for: in a real software frame the outermost clip is
        // the dirty-region clip (`RinchApp::build_pixels`), so `previous_mask`
        // is `Some(..)` for every DOM clip in a partial repaint.
        //
        // [`Self::push_layer`]'s near-opaque fast path was the **third**
        // instance of the same rule broken the same way — `previous_mask: None`
        // pushed without taking the mask — and is fixed under #560. It is fixed
        // the other way round from these two, and the difference is worth
        // knowing before adding a fourth fast path: a give-up *here* has already
        // taken the mask, so the cheap repair is to put it back, while a
        // near-opaque layer never took it, so the cheap repair is to save
        // nothing at all ([`LayerState::Noop`]). Both satisfy the rule; only one
        // of them is free at each site.
        let Some(path) = shape_to_path(shape) else {
            // Hardening, not a fix for anything reachable — say so rather than
            // let it read as a closed defect. No `push_clip` call site in the
            // workspace can produce a shape `shape_to_path` refuses: every one
            // passes a `Rect` or a `RoundedRect` — except `build_pixels`' damage
            // clip, a `BezPath` of non-empty whole-pixel rects inside the
            // surface (`DamageRegion::clip_path`) — `clip_shape` builds its rect
            // from non-negative layout dimensions so it is never inverted, and
            // `select.rs` clamps its own with `.max(text_x)`. Reaching here needs
            // a geometrically inverted or non-finite rect. Degenerate rects,
            // zero-radius circles and single-segment paths all *build* fine and
            // land in the branch below instead — checked, not assumed.
            //
            // Keeping the enclosing mask is the answer that is right whatever
            // the unbuildable shape meant. Blanking would be a guess about a
            // shape we could not read, and this is the file where a guess about
            // an unmappable region is already called out as the one way to get
            // clipping wrong (see the intersect note below).
            self.clip_mask = previous_mask.as_ref().map(|m| self.clone_mask(m));
            self.layer_stack.push(LayerState::Clip { previous_mask });
            return;
        };

        let bounds = path.bounds();
        if bounds.width() < 0.001 || bounds.height() < 0.001 {
            // Card K51: a degenerate clip path is not the same thing as no clip
            // at all, and treating them alike is what let a `height: 0`
            // `overflow: hidden` box (card J1's collapsed group) go on painting
            // its rows at full size, in their old position, forever. A path
            // whose bounds round to nothing is the *strictest* clip there is,
            // not the absence of one: nothing behind it should show, and an
            // all-zero mask is exactly that.
            //
            // This is also the branch that used to leak the enclosing clip, per
            // the rule above; the all-zero mask is stricter than `previous_mask`
            // by construction, so it settles both halves at once.
            let mask = self.acquire_mask();
            self.clip_mask = Some(ClipMask {
                mask,
                bounds: DeviceRect::EMPTY,
                full: DeviceRect::EMPTY,
                damage_only: false,
            });
            self.layer_stack.push(LayerState::Clip { previous_mask });
            return;
        }

        let w = self.pixmap.width();
        let h = self.pixmap.height();
        let ts = affine_to_transform(transform);
        let fill_rule = to_fill_rule(fill);

        // Where this shape's own coverage is exactly 255 (#907); `EMPTY` in
        // reference mode, which therefore never takes either shortcut below.
        let own_full = if self.reference_mode {
            DeviceRect::EMPTY
        } else {
            full_coverage_rect(shape, ts, w, h)
        };

        // A clip that covers everything the enclosing clip lets through
        // changes nothing (#907). Where the enclosing mask can be non-zero
        // (`prev.bounds`), this shape's coverage is exactly 255, and
        // `(255 * p + 127) / 255 == p` for every byte `p`: the intersection
        // *is* the enclosing mask, byte for byte. So nothing is filled,
        // multiplied, copied or pooled, and the pop restores nothing —
        // [`LayerState::Noop`], with the inherited mask put back where
        // `.take()` found it (the rule at the top of this function).
        //
        // This is the partial repaint's common case: the damage clip that
        // `RinchApp::build_pixels` pushes first is a caret or a row, and every
        // scroller or `overflow: hidden` box it sits inside used to fill and
        // intersect its whole box to clip a region it contains — a 320 px
        // caret blink filled 607 320 mask pixels in an editor.
        if let Some(prev) = &previous_mask
            && !own_full.is_empty()
            && device_rect_within(prev.bounds, own_full)
        {
            #[cfg(debug_assertions)]
            {
                let mut scratch = Mask::new(w, h).expect("scratch mask");
                scratch.fill_path(&path, fill_rule, true, ts);
                debug_assert_full(&scratch, prev.bounds, "a skipped clip's own shape");
            }
            let mut prev = previous_mask;
            // A clip the full repaint opens here is a real mask there, so a
            // draw under it must stay masked here too (#1007).
            let shadowed = prev
                .as_mut()
                .is_some_and(|m| std::mem::replace(&mut m.damage_only, false));
            self.clip_mask = prev;
            self.layer_stack.push(if shadowed {
                LayerState::DamageShadowed
            } else {
                LayerState::Noop
            });
            return;
        }

        let mut mask = self.acquire_mask();
        mask.fill_path(&path, fill_rule, true, ts);

        // Where the new mask can be non-zero: the path's device-space bounds.
        //
        // `acquire_mask` hands back a mask of zeroes and `fill_path` writes only
        // inside the path, so every byte outside those bounds is still zero,
        // and zero times whatever the parent mask holds is zero. Multiplying
        // those bytes is arithmetic whose answer is already in the buffer.
        // Running the loop over the whole mask regardless is what made a clip
        // cost the surface rather than the box: at 1080×2460 that is 2.66
        // million multiply-and-divides per nested clip, and the library screen
        // pushes seventeen clips a frame — every `overflow: hidden` box, every
        // scroller, every rounded thumbnail — for about 35ms of a 90ms frame on
        // the moto g stylus 5G. See card K24.
        //
        // The bounds are padded because `fill_path` is called with
        // anti-aliasing on and its coverage can spill into the pixel outside
        // the geometric edge.
        //
        // If the bounds cannot be mapped into device space the whole surface
        // is used. Narrowing on a guess would be the one way to get this
        // wrong — outside the region it walks, the parent mask is never
        // applied, and content paints straight through the enclosing clip. The
        // same bounds decide what `release_mask` zeroes before pooling the
        // mask, so a narrow guess there would also leave coverage behind for
        // the next clip to inherit.
        let path_rect = if self.reference_mode {
            DeviceRect::full(w, h)
        } else {
            DeviceRect::from_local(
                bounds.left(),
                bounds.top(),
                bounds.right(),
                bounds.bottom(),
                ts,
                DEVICE_PAD,
                w,
                h,
            )
        };
        let mut new_bounds = path_rect;
        let mut new_full = own_full;
        let mut worked = path_rect.area();
        if let Some(ref prev) = previous_mask
            && !prev.full.is_empty()
            && device_rect_within(path_rect, prev.full)
        {
            // The converse of the skip above (#907): everywhere this fill can
            // be non-zero the enclosing mask is 255, so the product is the
            // fill itself and the multiply is skipped. A damage rect around a
            // whole scroller is this shape.
            #[cfg(debug_assertions)]
            debug_assert_full(
                &prev.mask,
                path_rect,
                "a skipped intersection's enclosing mask",
            );
            // `own_full` lies inside `path_rect`, so inside `prev.full`:
            // it needs no narrowing.
        } else if let Some(ref prev) = previous_mask {
            // In reference mode, the whole-surface walk the painter used to
            // make before card K24 narrowed it; otherwise the path's bounds.
            let walk = path_rect;
            let stride = w as usize;
            let mask_data = mask.data_mut();
            let prev_data = prev.mask.data();
            for y in walk.y0 as usize..walk.y1 as usize {
                let row = y * stride;
                let m = &mut mask_data[row + walk.x0 as usize..row + walk.x1 as usize];
                let p = &prev_data[row + walk.x0 as usize..row + walk.x1 as usize];
                for (m, p) in m.iter_mut().zip(p.iter()) {
                    *m = ((*m as u16 * *p as u16 + 127) / 255) as u8;
                }
            }
            worked += walk.area();
            // Outside the parent's bounds the parent is zero, so the product is.
            new_bounds = new_bounds.intersect(prev.bounds);
            // 255 only where both are.
            new_full = new_full.intersect(prev.full);
        }
        self.stats.clip_mask_px += worked;

        self.clip_mask = Some(ClipMask {
            mask,
            bounds: new_bounds,
            full: new_full,
            damage_only: false,
        });
        self.layer_stack.push(LayerState::Clip { previous_mask });
    }
}
