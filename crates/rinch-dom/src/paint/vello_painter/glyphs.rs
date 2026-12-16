//! Glyph runs: the atlas path (#2286) and the outline encoder.

#[cfg(feature = "glyph-atlas")]
use peniko::ImageData;
use peniko::kurbo::Affine;
#[cfg(feature = "glyph-atlas")]
use peniko::kurbo::Rect;
use peniko::{Brush, Fill, FontData};
use vello::Scene;

#[cfg(feature = "glyph-atlas")]
use super::{GlyphScratch, MaskDraw, VelloPainter};
use crate::paint::painter::{GlyphSynthesis, PaintGlyph};

#[cfg(feature = "glyph-atlas")]
impl VelloPainter {
    /// Draw a glyph run from the atlas (#2286): each glyph the mask for its
    /// device size and sub-pixel bucket, an image at a whole device pixel
    /// painted in the brush colour through the fork's tinted alpha mask. A
    /// colour glyph in the run is drawn as Vello draws it (outlines, COLR,
    /// bitmap). `false`: the atlas does not draw this run at all (see
    /// [`crate::paint::glyph_atlas`]), and the caller draws outlines.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_atlas_glyphs(
        &mut self,
        font: &FontData,
        font_size: f32,
        transform: Affine,
        synthesis: GlyphSynthesis,
        brush: &Brush,
        hint: bool,
        normalized_coords: &[i16],
        glyphs: &[PaintGlyph],
    ) -> bool {
        use crate::paint::glyph_atlas::{
            ATLAS_MAX_FONT_PX, Looked, MaskKind, RunSpec, atlas_scale, place,
        };
        let Brush::Solid(tint) = brush else {
            return false;
        };
        // A faux italic draws as outlines, Vello's glyph transform; a faux
        // bold is rasterised emboldened (#2296).
        if synthesis.skew != 0.0 {
            return false;
        }
        let Some(scale) = atlas_scale(transform) else {
            return false;
        };
        let size = (font_size as f64 * scale) as f32;
        if !(size > 0.0 && size <= ATLAS_MAX_FONT_PX) {
            return false;
        }
        // The thread's policy (#2286 stage 1), as `encode_glyphs` reads it:
        // the app's escape hatch, hinting, and light text's stem darkening in
        // device pixels, which is the mask's own scale here.
        let policy = crate::paint::text_rasterization::thread_policy();
        if policy.gpu_glyph_outlines {
            return false;
        }
        let spec = RunSpec {
            font,
            size,
            hint: hint && policy.hint(),
            embolden: policy.run_darkening_px(brush, font_size, transform),
            // The mask is rasterised at the device size, so the faux bold
            // takes the device amount too.
            synthetic_bold: (synthesis.embolden as f64 * scale) as f32,
            skew: 0.0,
            coords: normalized_coords,
            // Subpixel masks where the policy asks for them and the painter
            // can draw them here (#2286 stage 3); the fork composites them
            // per channel only over an opaque pixel, and grey elsewhere.
            lcd: if self.subpixel_text_allowed() {
                policy.lcd_mode()
            } else {
                None
            },
            // Only a COLR glyph reads it, and those are Vello's to draw.
            foreground: {
                let c = tint.to_rgba8();
                [c.r, c.g, c.b]
            },
        };
        // A colour face is Vello's to draw (COLR, bitmaps): not rasterised
        // here just to be thrown away. A run whose size is animating draws
        // as outlines until it settles.
        if self.atlas.borrow_mut().face_has_color(font) || self.churn.animating(&spec) {
            return false;
        }
        let mut scratch = std::mem::take(&mut self.glyph_scratch);
        scratch.keys.clear();
        scratch.places.clear();
        scratch.draws.clear();
        scratch.outlines.clear();
        for g in glyphs {
            let p = transform * peniko::kurbo::Point::new(g.x as f64, g.y as f64);
            let pl = place(p.x, p.y);
            scratch.keys.push((g.id, pl.bucket));
            scratch.places.push(pl);
        }
        let tint = *tint;
        let routing = self.routing;
        {
            let GlyphScratch {
                keys,
                places,
                draws,
                outlines,
            } = &mut scratch;
            let scene = &mut self.scene;
            let read = self.atlas.borrow_mut().lookup(
                &spec,
                keys,
                true,
                &mut self.glyph_stats.atlas,
                |i, looked| match looked {
                    Looked::Mask(m)
                        if matches!(m.kind, MaskKind::Coverage | MaskKind::Subpixel) =>
                    {
                        if let Some(image) = m.gpu_image() {
                            let (x, y) =
                                ((places[i].x + m.left) as f64, (places[i].y - m.top) as f64);
                            let lcd = m.kind == MaskKind::Subpixel;
                            if routing {
                                // Routed below, once the run's bounds are known.
                                draws.push(MaskDraw {
                                    image: image.clone(),
                                    x,
                                    y,
                                    lcd,
                                });
                            } else {
                                // The common frame: straight into the scene, the
                                // image borrowed (the encoding takes its own
                                // reference for the resolve).
                                encode_mask(scene, image, tint, x, y, lcd);
                            }
                        }
                    }
                    // A colour mask (a face without COLR/CBDT/sbix tables that
                    // still gave one) or a glyph swash could not render.
                    Looked::Mask(_) | Looked::Failed => outlines.push(glyphs[i]),
                    Looked::Empty => {}
                },
            );
            if !read {
                // swash cannot read the font. Vello's outlines, as before
                // the atlas, if skrifa (Vello's reader) can: its `draw_glyphs`
                // panics on a font it cannot read, so not otherwise.
                self.glyph_scratch = scratch;
                let data: &[u8] = font.data.as_ref();
                return skrifa::FontRef::from_index(data, font.index).is_err();
            }
        }
        self.glyph_stats.outline_fallbacks += scratch.outlines.len() as u64;
        let encode = |scene: &mut Scene| {
            for d in &scratch.draws {
                encode_mask(scene, &d.image, tint, d.x, d.y, d.lcd);
            }
            if !scratch.outlines.is_empty() {
                encode_glyphs(
                    scene,
                    font,
                    font_size,
                    transform,
                    synthesis,
                    brush,
                    hint,
                    normalized_coords,
                    &scratch.outlines,
                );
            }
        };
        if routing {
            let bounds = || {
                let mut r: Option<Rect> = None;
                for d in &scratch.draws {
                    let b = Rect::new(
                        d.x,
                        d.y,
                        d.x + d.image.width as f64,
                        d.y + d.image.height as f64,
                    );
                    r = Some(r.map_or(b, |r| r.union(b)));
                }
                if !scratch.outlines.is_empty() {
                    let em = 2.0 * font_size as f64;
                    for g in &scratch.outlines {
                        let o = transform.transform_rect_bbox(
                            Rect::new(g.x as f64, g.y as f64, g.x as f64, g.y as f64)
                                .inflate(em, em),
                        );
                        r = Some(r.map_or(o, |r| r.union(o)));
                    }
                }
                r
            };
            self.draw_routed(&bounds, &encode);
        } else {
            encode(&mut self.scene);
        }
        self.glyph_scratch = scratch;
        true
    }
}

/// Encode one atlas mask: its image, at the whole device pixel `(x, y)`,
/// painted in `tint` (the fork's tinted alpha mask), sampled nearest, so the
/// texels are copied as they are. A subpixel mask (`lcd`) is the fork's mask
/// mode 2, composited per channel over an opaque pixel (#2286 stage 3).
#[cfg(feature = "glyph-atlas")]
#[inline]
fn encode_mask(
    scene: &mut Scene,
    image: &ImageData,
    tint: peniko::Color,
    x: f64,
    y: f64,
    lcd: bool,
) {
    let brush = peniko::ImageBrushRef::from(image).with_quality(peniko::ImageQuality::Low);
    let at = Affine::translate((x, y));
    if lcd {
        scene.draw_image_lcd_mask(brush, tint, at);
    } else {
        scene.draw_image_mask(brush, tint, at);
    }
}

/// Encode one glyph run into `scene`, under this thread's text-rendering
/// policy (#2286): hinted only where the policy hints, and light text
/// thickened by its stem darkening through Vello's `font_embolden`
/// (`kurbo::expand_path` on each outline, cached per amount).
#[allow(clippy::too_many_arguments)]
#[inline(always)]
pub(super) fn encode_glyphs(
    scene: &mut Scene,
    font: &FontData,
    font_size: f32,
    transform: Affine,
    synthesis: GlyphSynthesis,
    brush: &Brush,
    hint: bool,
    normalized_coords: &[i16],
    glyphs: &[PaintGlyph],
) {
    let policy = crate::paint::text_rasterization::thread_policy();
    let hint = hint && policy.hint();
    // The darkening is in device pixels. Vello expands the outline in the
    // space it draws the glyph in: with hinting and a uniform-scale transform
    // it folds the scale into the font size and draws at device size
    // (`vello_encoding::resolve`, the `GlyphRun` patch, compares the f32
    // matrix this way), otherwise at `font_size`, scaled by `transform`
    // afterwards.
    //
    // A faux bold (#2296) is in the run's own units, so it is scaled up where
    // the scale is folded in, and adds to the darkening.
    let device = policy.run_darkening_px(brush, font_size, transform) as f64;
    let faux = synthesis.embolden as f64;
    let darkening = if device == 0.0 && faux == 0.0 {
        0.0
    } else {
        let [a, b, c, d, _, _] = transform.as_coeffs();
        let folds = hint && a as f32 == d as f32 && b as f32 == 0.0 && c as f32 == 0.0;
        let scale = crate::paint::text_rasterization::device_scale(transform);
        if folds || scale == 0.0 {
            device + faux * scale
        } else {
            device / scale + faux
        }
    };
    scene
        .draw_glyphs(font)
        .font_size(font_size)
        .transform(transform)
        .glyph_transform(synthesis.glyph_transform())
        .brush(brush)
        .hint(hint)
        .font_embolden(vello::FontEmbolden::new(peniko::kurbo::Diagonal2::new(
            darkening, darkening,
        )))
        .normalized_coords(normalized_coords)
        .draw(
            Fill::NonZero,
            glyphs.iter().map(|g| vello::Glyph {
                id: g.id,
                x: g.x,
                y: g.y,
            }),
        );
}
