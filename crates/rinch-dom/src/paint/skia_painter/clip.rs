//! Clip masks: [`ClipMask`], the damage clip and [`Painter::push_clip`]. The
//! masks themselves come from `mask_pool`.

use peniko::Fill;
use peniko::kurbo::Affine;

use tiny_skia::{Mask, Transform};

use crate::paint::painter::{PaintShape, Painter};

use super::TinySkiaPainter;
use super::convert::{affine_to_transform, shape_to_path, to_fill_rule};
#[cfg(debug_assertions)]
use super::device_rect::debug_assert_full;
use super::device_rect::{DEVICE_PAD, DeviceRect, device_rect_within, full_coverage_rect};
use super::exact_rect::whole_pixel_rect;
use super::layers::LayerState;
use super::mask_view::{MaskView, mask_rect};

/// A clip mask plus the part of it that can be non-zero.
///
/// The mask covers only the device rect where it can be non-zero — the
/// clip's own device bounds within the enclosing mask's `bounds`, so under a
/// damage clip at most the damage rect — and sits at that rect's origin
/// (#3314; tiny-skia's fork reads coverage `0` outside a mask's rect, and
/// draws through it exactly as through the surface-sized mask holding the
/// same coverage). Creating, filling and intersecting one costs its own area,
/// in memory and in work. Before #3314 every mask was surface-sized, and
/// before card K24 (#F3 of the paint audit) every one of those steps was a
/// whole-surface pass per clip push. Reference mode still makes every mask
/// surface-sized at the origin: it is the oracle.
pub(super) struct ClipMask {
    pub(super) mask: Mask,
    /// Outside this rect every byte of `mask` is zero. It lies inside the
    /// mask's own rect (`mask_rect`), except when `EMPTY`.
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
            // by construction, so it settles both halves at once. A mask
            // cannot be empty: outside reference mode this is a 1x1 one
            // (coverage `0` everywhere else).
            let mask = self.acquire_mask(DeviceRect::EMPTY);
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

        // A whole-pixel rect clip needs no bytes (#3660): its coverage is
        // 255 on its rect and 0 outside, and so is its product with an
        // enclosing clip that is 255 wherever the two overlap. A full mask
        // holds exactly that without a byte: no buffer, nothing filled or
        // multiplied, nothing pooled. A scroll container's clip at scale 1 is
        // this, and so is a one-rect damage clip; before, each was a buffer
        // of its area (a page-sized scroller, a window's worth of 255s) for
        // as long as it was open. Whatever shape traced the rect counts, and
        // so does a turn by a right angle or a flip (#3737).
        let exact = (!self.reference_mode)
            .then(|| whole_pixel_rect(&path, ts, w, h))
            .flatten();
        if let Some(exact) = exact {
            // The enclosing mask is 0 outside its bounds, so the product is
            // at most the rect's part inside them; where that part lies in
            // the enclosing mask's fully covered rect (all of a full mask's
            // bounds), the product is 255 on it (#3737: before, the whole
            // rect had to lie there). Otherwise the enclosing mask's partial
            // bytes reach into the rect, and the product is bytes.
            let within = match &previous_mask {
                None => Some(exact),
                Some(prev) => {
                    let cut = exact.intersect(prev.bounds);
                    device_rect_within(cut, prev.full).then_some(cut)
                }
            };
            if let Some(rect) = within {
                #[cfg(debug_assertions)]
                {
                    super::exact_rect::debug_assert_exact(&path, fill_rule, ts, exact, w, h);
                    if let Some(prev) = previous_mask.as_ref().filter(|p| !p.mask.is_full()) {
                        debug_assert_full(&prev.mask, rect, "a full clip's enclosing mask");
                    }
                }
                let (mask, bounds) = if rect.is_empty() {
                    // The enclosing full clip lets nothing of it through.
                    (self.acquire_mask(DeviceRect::EMPTY), DeviceRect::EMPTY)
                } else {
                    (self.full_mask(rect), rect)
                };
                self.clip_mask = Some(ClipMask {
                    mask,
                    bounds,
                    full: bounds,
                    damage_only: false,
                });
                self.layer_stack.push(LayerState::Clip { previous_mask });
                return;
            }
        }

        // Where the new mask can be non-zero: the path's device-space bounds.
        //
        // `fill_path` writes only inside the path, and outside its bounds the
        // product with the parent is zero whatever the parent holds.
        // Multiplying those bytes, or even holding them, is work whose answer
        // is already known. Running the loop over the whole mask regardless
        // is what made a clip cost the surface rather than the box: at
        // 1080×2460 that is 2.66 million multiply-and-divides per nested
        // clip, and the library screen pushes seventeen clips a frame — every
        // `overflow: hidden` box, every scroller, every rounded thumbnail — for
        // about 35ms of a 90ms frame on the moto g stylus 5G. See card K24.
        //
        // The bounds are padded because `fill_path` is called with
        // anti-aliasing on and its coverage can spill into the pixel outside
        // the geometric edge.
        //
        // If the bounds cannot be mapped into device space the whole surface
        // is used. Narrowing on a guess would be the one way to get this
        // wrong: the mask is allocated over these bounds, and coverage outside
        // it reads `0`, so a narrow guess would cut the clip short.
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
        // The converse of the skip above (#907): everywhere this fill can be
        // non-zero the enclosing mask is 255, so the product is the fill
        // itself and the multiply is skipped. A damage rect around a whole
        // scroller is this shape.
        let inside_prev_full = previous_mask
            .as_ref()
            .is_some_and(|prev| !prev.full.is_empty() && device_rect_within(path_rect, prev.full));
        // The mask's own rect (#3314): the path's bounds, within the
        // enclosing mask's bounds when there is one to intersect with — where
        // the parent is zero, so is the product. Under a damage clip, at most
        // the damage rect. In reference mode `acquire_mask` ignores it and
        // hands back the surface.
        let mask_at = match &previous_mask {
            Some(prev) if !inside_prev_full => path_rect.intersect(prev.bounds),
            _ => path_rect,
        };
        if mask_at.is_empty() && !self.reference_mode {
            // Nothing of the path lies where the enclosing clip lets anything
            // through (or the path misses the surface): the intersection is
            // the strictest clip, as in the degenerate branch above.
            let mask = self.acquire_mask(DeviceRect::EMPTY);
            self.clip_mask = Some(ClipMask {
                mask,
                bounds: DeviceRect::EMPTY,
                full: DeviceRect::EMPTY,
                damage_only: false,
            });
            self.layer_stack.push(LayerState::Clip { previous_mask });
            return;
        }
        let mut mask = self.acquire_mask(mask_at);
        mask.fill_path(&path, fill_rule, true, ts);
        let mask_area = mask_rect(&mask).area();

        let mut new_bounds = mask_at;
        let mut new_full = own_full;
        // The fill's share: the mask's own area (#3314; see `ClipMaskPx`).
        let mut worked = mask_area;
        if inside_prev_full {
            #[cfg(debug_assertions)]
            if let Some(prev) = &previous_mask {
                debug_assert_full(
                    &prev.mask,
                    path_rect,
                    "a skipped intersection's enclosing mask",
                );
            }
            // `own_full` lies inside `path_rect`, so inside `prev.full`:
            // it needs no narrowing.
        } else if let Some(prev) = previous_mask.as_ref().filter(|prev| {
            !self.reference_mode && !prev.full.is_empty() && device_rect_within(mask_at, prev.full)
        }) {
            // The mask lies where the enclosing mask is 255, though the path's
            // bounds do not: an enclosing full mask (#3660), whose bounds are
            // its fully covered rect, cuts the path to it. The product is the
            // fill; 255 only where both are. Never in reference mode, whose
            // mask is the surface whatever `mask_at` says.
            #[cfg(debug_assertions)]
            debug_assert_full(
                &prev.mask,
                mask_at,
                "a skipped intersection's enclosing mask",
            );
            new_full = new_full.intersect(prev.full);
        } else if let Some(ref prev) = previous_mask {
            // Every byte of the mask, each in its own coordinates: the
            // mask's rect lies inside the parent's bounds, so inside the
            // parent's own rect (in reference mode both are the surface, the
            // whole-surface walk the painter made before card K24).
            let r = mask_rect(&mask);
            let parent = MaskView::new(&prev.mask);
            let stride = (r.x1 - r.x0) as usize;
            let mask_data = mask.data_mut();
            for (y, m) in (r.y0..r.y1).zip(mask_data.chunks_exact_mut(stride)) {
                match parent.row_slice(y, r.x0, r.x1) {
                    Some(p) => {
                        for (m, p) in m.iter_mut().zip(p) {
                            *m = ((*m as u16 * *p as u16 + 127) / 255) as u8;
                        }
                    }
                    None => {
                        for (m, p) in m.iter_mut().zip(parent.row(y, r.x0, r.x1)) {
                            *m = ((*m as u16 * p as u16 + 127) / 255) as u8;
                        }
                    }
                }
            }
            worked += mask_area;
            // Outside the parent's bounds the parent is zero, so the product
            // is (`mask_at` already says so outside reference mode).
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
