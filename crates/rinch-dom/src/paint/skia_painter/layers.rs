//! Layers: the saved clip/layer state, the layer pixmap pool, opening and
//! compositing a layer, and lifting clips over a layer (#549).

use peniko::kurbo::Affine;

use tiny_skia::{Pixmap, PixmapPaint, Transform};

use crate::paint::painter::{BlendMode, PaintShape};

use super::TinySkiaPainter;
use super::clip::ClipMask;
use super::device_rect::{DeviceRect, Touched};
use super::stats::POOL_MAX;

/// Saved state for clip/layer operations.
pub(super) enum LayerState {
    /// A push that changed nothing, so its pop restores nothing.
    ///
    /// The stack has to stay balanced whatever a push decided to do, so a
    /// fast path that skips its work still pushes — and this is the only
    /// spelling of "skipped" that is true. `Clip { previous_mask: None }` is
    /// *not* a way to say it: that is the claim that nothing was clipping,
    /// and popping it installs that claim over whatever really was. See
    /// [`TinySkiaPainter::push_layer`](TinySkiaPainter::push_layer_impl)'s near-opaque branch (#560) and the
    /// rule stated in [`TinySkiaPainter::push_clip`](TinySkiaPainter::push_clip_impl).
    Noop,
    /// A clip [`TinySkiaPainter::push_clip`](TinySkiaPainter::push_clip_impl) skipped (#907) directly over the
    /// damage clip: it changed no mask byte, but it is a clip, so the damage
    /// mask stops being `damage_only` until the pop gives that back (#1007).
    DamageShadowed,
    /// A clip layer — just a saved mask to restore on pop.
    Clip { previous_mask: Option<ClipMask> },
    /// An opacity/blend layer — content drawn to a temporary pixmap.
    ///
    /// The clip mask in force at the push is left in place for the layer's
    /// content (balanced pushes and pops inside the layer restore it before
    /// the matching pop), so nothing about it is saved here.
    Opacity {
        parent_pixmap: Pixmap,
        /// The parent's written-area bookkeeping, restored on pop.
        parent_touched: Option<Touched>,
        opacity: f32,
        /// How the layer is composited back: source-over, or `Plus` for a
        /// [`BlendMode::Plus`] layer (a blurred `text-shadow`'s kernel taps,
        /// #980). `Saturation` is composited source-over, as it always was.
        blend: tiny_skia::BlendMode,
    },
}

/// One open [`Painter::lift_clips`](crate::paint::painter::Painter::lift_clips) (#549): what to put back when it ends.
///
/// The clip mask in force while it is open is the one in force below the
/// lowest clip it lifted, which that clip's own [`LayerState::Clip`] owns (as
/// the mask to restore when it is popped). It is moved out of there into
/// `clip_mask` for the length of the lift, and moved back at the end, so
/// nothing is copied, filled or pooled; the layers above it, opacity groups
/// included, stay open and are drawn into as before.
pub(super) struct LiftedMask {
    /// The mask in force when the lift began (the lifted clips' own).
    pub(super) saved: Option<ClipMask>,
    /// The `layer_stack` index of the lowest lifted clip whose mask was moved,
    /// or `None` when no clip among the lifted layers changed the mask (each
    /// was skipped, #907) and the mask in force stayed where it was.
    pub(super) slot: Option<usize>,
    /// The lift set `damage_only` on the mask it draws with: a skipped clip
    /// over the damage clip (`LayerState::DamageShadowed`) was among the
    /// lifted layers, so below them the damage clip is alone (#1007).
    pub(super) shadow_lifted: bool,
}

impl TinySkiaPainter {
    /// A transparent surface-sized pixmap for a layer: from the pool when one
    /// is there.
    pub(super) fn acquire_layer(&mut self) -> Pixmap {
        self.layer_use.acquired(1);
        if !self.reference_mode
            && let Some(p) = self.layer_pool.pop()
        {
            return p;
        }
        self.stats.surface_allocs += 1;
        Pixmap::new(self.pixmap.width(), self.pixmap.height())
            .expect("failed to create layer pixmap")
    }

    /// Hand a layer pixmap back: clear what was drawn into it, then pool it.
    pub(super) fn release_layer(&mut self, mut p: Pixmap, drawn: &Touched) {
        self.layer_use.released(1);
        if self.reference_mode
            || self.layer_pool.len() >= POOL_MAX
            || p.width() != self.pixmap.width()
            || p.height() != self.pixmap.height()
        {
            return;
        }
        let stride = p.width() as usize * 4;
        let data = p.data_mut();
        for drawn in drawn.rects() {
            for y in drawn.y0 as usize..drawn.y1 as usize {
                data[y * stride + drawn.x0 as usize * 4..y * stride + drawn.x1 as usize * 4]
                    .fill(0);
            }
        }
        self.layer_pool.push(p);
    }
}

/// tiny-skia's blend mode for a compositing-1 one (#2221). Its separable and
/// non-separable modes are Skia's, the formulas compositing-1 gives.
pub(super) fn skia_mix(mode: crate::paint::painter::MixMode) -> tiny_skia::BlendMode {
    use crate::paint::painter::MixMode as M;
    match mode {
        M::Multiply => tiny_skia::BlendMode::Multiply,
        M::Screen => tiny_skia::BlendMode::Screen,
        M::Overlay => tiny_skia::BlendMode::Overlay,
        M::Darken => tiny_skia::BlendMode::Darken,
        M::Lighten => tiny_skia::BlendMode::Lighten,
        M::ColorDodge => tiny_skia::BlendMode::ColorDodge,
        M::ColorBurn => tiny_skia::BlendMode::ColorBurn,
        M::HardLight => tiny_skia::BlendMode::HardLight,
        M::SoftLight => tiny_skia::BlendMode::SoftLight,
        M::Difference => tiny_skia::BlendMode::Difference,
        M::Exclusion => tiny_skia::BlendMode::Exclusion,
        M::Hue => tiny_skia::BlendMode::Hue,
        M::Saturation => tiny_skia::BlendMode::Saturation,
        M::Color => tiny_skia::BlendMode::Color,
        M::Luminosity => tiny_skia::BlendMode::Luminosity,
    }
}

impl TinySkiaPainter {
    /// Draw what follows into a fresh (or pooled, already transparent) layer
    /// until the matching pop composites it back at `opacity` with `blend`.
    /// The clip mask in force stays in force: the layer's content is clipped
    /// exactly as it would be drawn directly.
    pub(super) fn open_layer(&mut self, opacity: f32, blend: tiny_skia::BlendMode) {
        self.stats.layers += 1;
        let layer = self.acquire_layer();
        let parent_pixmap = std::mem::replace(&mut self.pixmap, layer);
        let parent_touched = self.touched.replace(Touched::EMPTY);

        self.layer_stack.push(LayerState::Opacity {
            parent_pixmap,
            parent_touched,
            opacity,
            blend,
        });
    }
}

impl TinySkiaPainter {
    pub(super) fn push_layer_impl(
        &mut self,
        blend: BlendMode,
        opacity: f32,
        _transform: Affine,
        _bounds: &PaintShape,
    ) {
        self.layer_marks.push(self.layer_stack.len());
        // A `Plus` layer at opacity 1 still adds rather than covers, so it
        // never takes the fast path below.
        if !matches!(
            blend,
            BlendMode::Plus
                | BlendMode::DestinationIn
                | BlendMode::DestinationOut
                | BlendMode::Mix(_)
        ) && (opacity - 1.0).abs() < f32::EPSILON
        {
            // Near-opaque: compositing a layer back at this alpha changes no
            // pixel, so no layer is allocated. The push still has to happen —
            // `pop_layer` is called unconditionally by the caller — and what it
            // pushes has to say *truthfully* that nothing was changed.
            //
            // > **A fast path that skips clipping work must still preserve the
            // > clip it inherited.** Pushing `previous_mask: None` is a claim
            // > that nothing was clipping — not a way of saying "I did not need
            // > to change anything". The two are indistinguishable at the push
            // > and catastrophic at the pop.
            //
            // `Clip { previous_mask: None }` stood here and was the second
            // claim while meaning the first: this branch never `.take()`s the
            // mask, so the clip it inherited is still in force for everything
            // drawn inside the layer, and then `pop_layer` installs the `None`
            // over it. Everything painted after the pop, until something else
            // pushes or pops a clip, is unclipped — and in a partial repaint
            // that includes the dirty-region clip, which `RinchApp::build_pixels`
            // pushes around the whole of `paint_document`.
            //
            // Measured from CSS, not inferred: `opacity: 0.99999994` (the one
            // f32 below `1.0` inside `f32::EPSILON` of it) on the first of two
            // stacking-context children of a `50x50` `overflow: hidden` box lets
            // the *second* one paint at full size outside it, while `opacity: 1`
            // and `opacity: 0.5` both clip.
            //
            // **`opacity` is the exotic way in and not the one to fix this for.**
            // `paint_node`'s `filter: grayscale(...)` arm opens a
            // `BlendMode::Saturation` layer at the filter's own amount, so
            // `filter: grayscale(1)` arrives here at exactly `1.0`. That needs
            // no unusual float and no stacking context: two plain in-flow
            // siblings of one `overflow: hidden` box, the first greyed, and the
            // second painted a hundred pixels outside it. Both are in
            // `opacity_layer_clip_tests`.
            //
            // Saving nothing is both cheaper and the more honest statement —
            // see [`LayerState::Noop`].
            self.layer_stack.push(LayerState::Noop);
            return;
        }

        let blend = match blend {
            BlendMode::Plus => tiny_skia::BlendMode::Plus,
            BlendMode::DestinationIn => tiny_skia::BlendMode::DestinationIn,
            BlendMode::DestinationOut => tiny_skia::BlendMode::DestinationOut,
            BlendMode::Normal | BlendMode::Saturation => tiny_skia::BlendMode::SourceOver,
            BlendMode::Mix(mode) => skia_mix(mode),
        };
        self.open_layer(opacity, blend);
    }

    pub(super) fn push_isolated_layer_impl(
        &mut self,
        opacity: f32,
        _transform: Affine,
        _bounds: &PaintShape,
    ) {
        self.layer_marks.push(self.layer_stack.len());
        // No near-opaque fast path: what is drawn inside may add (`Plus`)
        // rather than cover, which only an empty layer of its own makes right.
        self.open_layer(opacity, tiny_skia::BlendMode::SourceOver);
    }

    pub(super) fn lift_clips_impl(&mut self, n: usize) -> bool {
        let len = self.layer_stack.len();
        let Some(start) = len.checked_sub(n) else {
            return false;
        };
        // The lowest lifted clip that holds the mask below it. Below that,
        // within the range, only skipped clips (which changed no byte) and
        // opacity layers (which change no mask) can sit.
        let slot = (start..len).find(|&i| matches!(self.layer_stack[i], LayerState::Clip { .. }));
        let shadow_below = (start..slot.unwrap_or(len))
            .any(|i| matches!(self.layer_stack[i], LayerState::DamageShadowed));
        let saved = match slot {
            Some(i) => {
                let LayerState::Clip { previous_mask } = &mut self.layer_stack[i] else {
                    unreachable!("`slot` names a clip");
                };
                let below = previous_mask.take();
                std::mem::replace(&mut self.clip_mask, below)
            }
            None => None,
        };
        // A skipped clip directly over the damage clip took `damage_only`
        // off it; with that clip lifted, the damage clip is alone again.
        let shadow_lifted = shadow_below
            && self
                .clip_mask
                .as_mut()
                .is_some_and(|m| !std::mem::replace(&mut m.damage_only, true));
        self.lifted.push(LiftedMask {
            saved,
            slot,
            shadow_lifted,
        });
        true
    }

    pub(super) fn restore_lifted_clips_impl(&mut self) {
        let Some(lift) = self.lifted.pop() else {
            return;
        };
        if lift.shadow_lifted
            && let Some(m) = self.clip_mask.as_mut()
        {
            m.damage_only = false;
        }
        if let Some(i) = lift.slot {
            let below = std::mem::replace(&mut self.clip_mask, lift.saved);
            match self.layer_stack.get_mut(i) {
                Some(LayerState::Clip { previous_mask }) => *previous_mask = below,
                _ => debug_assert!(false, "a lifted clip was popped while it was lifted"),
            }
        }
    }

    pub(super) fn pop_layer_impl(&mut self) {
        let Some(state) = self.layer_stack.pop() else {
            return;
        };
        if self.layer_marks.last() == Some(&self.layer_stack.len()) {
            self.layer_marks.pop();
        }

        match state {
            // Nothing was saved because nothing was changed (`push_layer`'s
            // near-opaque branch). Writing anything to `clip_mask` here — a
            // `None` above all — would be inventing state this push never took.
            LayerState::Noop => {}
            LayerState::DamageShadowed => {
                if let Some(m) = self.clip_mask.as_mut() {
                    m.damage_only = true;
                }
            }
            LayerState::Clip { previous_mask } => {
                if let Some(m) = std::mem::replace(&mut self.clip_mask, previous_mask) {
                    self.release_mask(m);
                }
            }
            LayerState::Opacity {
                mut parent_pixmap,
                parent_touched,
                opacity,
                blend,
            } => {
                // Composite the layer back onto the parent — only the parts
                // of it anything was drawn into ([`Touched`]). Everywhere else
                // the layer is transparent, and `SourceOver` of transparent is
                // the identity.
                let drawn = if self.reference_mode {
                    Touched::one(self.surface_rect())
                } else if blend == tiny_skia::BlendMode::DestinationIn {
                    // `destination-in` of a transparent pixel clears what is
                    // under it, so the layer acts wherever the parent holds
                    // anything, drawn into or not: a mask that draws nothing
                    // hides the content, as on Vello and in CSS (#1798).
                    let mine = self.touched.map_or(DeviceRect::EMPTY, |t| t.bounds());
                    Touched::one(match parent_touched {
                        Some(p) => mine.union(p.bounds()),
                        None => self.surface_rect(),
                    })
                } else {
                    self.touched.unwrap_or(Touched::EMPTY)
                };
                let paint = PixmapPaint {
                    opacity,
                    blend_mode: blend,
                    quality: tiny_skia::FilterQuality::Nearest,
                };
                if drawn.rects() == [self.surface_rect()] {
                    parent_pixmap.draw_pixmap(
                        0,
                        0,
                        self.pixmap.as_ref(),
                        &paint,
                        Transform::identity(),
                        None,
                    );
                } else {
                    for drawn in drawn.rects() {
                        if let Some(rect) = tiny_skia::IntRect::from_xywh(
                            drawn.x0 as i32,
                            drawn.y0 as i32,
                            drawn.x1 - drawn.x0,
                            drawn.y1 - drawn.y0,
                        ) && let Some(part) = self.pixmap.clone_rect(rect)
                        {
                            parent_pixmap.draw_pixmap(
                                drawn.x0 as i32,
                                drawn.y0 as i32,
                                part.as_ref(),
                                &paint,
                                Transform::identity(),
                                None,
                            );
                        }
                    }
                }
                self.stats.layer_px += drawn.area();

                let layer = std::mem::replace(&mut self.pixmap, parent_pixmap);
                self.release_layer(layer, &drawn);
                self.touched = parent_touched;
                // What the layer drew is now drawn into the parent.
                if let Some(t) = self.touched.as_mut() {
                    for r in drawn.rects() {
                        t.add(*r);
                    }
                }
            }
        }
    }
}
