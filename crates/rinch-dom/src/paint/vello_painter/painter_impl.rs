//! The [`Painter`] implementation for [`VelloPainter`].

use peniko::kurbo::Affine;
use peniko::{Blob, Brush, Fill, FontData, ImageAlphaType, ImageData, ImageFormat};
use vello::Scene;

use super::dispatch::image_brush;
use super::{
    EVERYWHERE, OpenLayer, VelloPainter, clip_holds, encode_glyphs, fine, push_clip_into,
    push_layer_into, shape_bounds,
};
use crate::paint::frame_blob::frame_blob;
use crate::paint::painter::{
    BlendMode, GlyphSynthesis, PaintGlyph, PaintImage, PaintShape, Painter,
};
use crate::paint::slicing::Open;

impl Painter for VelloPainter {
    fn reset(&mut self) {
        self.scene.reset();
        self.open.clear();
        self.beneath.clear();
        self.layers_open = 0;
        self.tile_target = EVERYWHERE;
        self.clip_tiles = 0;
        self.slicing = None;
        self.coarse_curves = false;
        self.routing = false;
        self.refused.clear();
        self.reads_backdrop = false;
        #[cfg(feature = "glyph-atlas")]
        {
            self.glyph_stats.atlas.evictions += self
                .atlas
                .borrow_mut()
                .begin_painter_frame(self.atlas_painter);
            self.churn.begin_frame();
        }
    }

    fn fill(&mut self, fill: Fill, transform: Affine, brush: &Brush, shape: &PaintShape) {
        // A gradient is drawn with the shape's transform alone: the fork's
        // fine shader evaluates it at each pixel's centre, as CSS and
        // tiny-skia do (#3564, joeleaver/vello-fork#27). Vello's own looked
        // at the corner, and rinch moved the brush half a pixel up-left to
        // make up for it (`centre_sampling`, #1798), which the fork's fix
        // would now double.
        let coarse = self.coarse_curves;
        route!(
            self,
            || Some(shape_bounds(transform, shape)),
            |scene| dispatch_fill!(scene, fill, transform, brush, None, shape, coarse: coarse)
        );
    }

    fn set_coarse_curves(&mut self, coarse: bool) {
        self.coarse_curves = coarse;
    }

    fn stroke(
        &mut self,
        stroke: &peniko::kurbo::Stroke,
        transform: Affine,
        brush: &Brush,
        shape: &PaintShape,
    ) {
        route!(
            self,
            || {
                // The stroke's reach past its path (half the width, more at
                // a miter join or a square cap), under a bound on the
                // transform's largest stretch.
                let [a, b, c, d, _, _] = transform.as_coeffs();
                let grow = crate::paint::svg::stroke_outset(stroke)
                    * (a.abs() + b.abs() + c.abs() + d.abs())
                    + 1.0;
                Some(shape_bounds(transform, shape).inflate(grow, grow))
            },
            |scene| dispatch_stroke!(scene, stroke, transform, brush, shape)
        );
    }

    fn draw_glyphs(
        &mut self,
        font: &FontData,
        font_size: f32,
        transform: Affine,
        synthesis: GlyphSynthesis,
        brush: &Brush,
        hint: bool,
        normalized_coords: &[i16],
        glyphs: &[PaintGlyph],
    ) {
        // From the glyph-mask atlas wherever it can draw the run (#2286).
        #[cfg(feature = "glyph-atlas")]
        if self.atlas_enabled
            && self.draw_atlas_glyphs(
                font,
                font_size,
                transform,
                synthesis,
                brush,
                hint,
                normalized_coords,
                glyphs,
            )
        {
            return;
        }
        self.glyph_stats.outline_fallbacks += glyphs.len() as u64;
        // The hottest outline draw: with nothing split it is exactly the
        // encode, and the routed draw is a call out of line (#1899 review:
        // through `route!` the glyph path still cost 8.1k instructions a text
        // page).
        if self.routing {
            return self.draw_glyphs_routed(
                font,
                font_size,
                transform,
                synthesis,
                brush,
                hint,
                normalized_coords,
                glyphs,
            );
        }
        encode_glyphs(
            &mut self.scene,
            font,
            font_size,
            transform,
            synthesis,
            brush,
            hint,
            normalized_coords,
            glyphs,
        );
    }

    fn draw_image(&mut self, image: &PaintImage<'_>, transform: Affine) {
        // One blob per image, not per paint: Vello keys its atlas on the
        // blob's id (#1955). A decoded image keeps its blob; a live frame's
        // buffer maps to one blob while it lives; pixels made for this draw
        // alone get a blob of their own.
        let blob: Blob<u8> = match (image.decoded, image.frame) {
            (Some(decoded), _) => decoded.blob(),
            (None, Some(frame)) => frame_blob(frame),
            (None, None) => Blob::from(image.data.to_vec()),
        };
        let image_data = ImageData {
            data: blob,
            format: ImageFormat::Rgba8,
            alpha_type: ImageAlphaType::Alpha,
            width: image.width,
            height: image.height,
        };
        // `Scene::draw_image`. Vello samples an image at each pixel's centre
        // (since Vello 0.9), as CSS and tiny-skia do (#1027).
        let rect = peniko::kurbo::Rect::new(0.0, 0.0, image.width as f64, image.height as f64);
        let brush = image_brush(image_data, image.sampling);
        route!(
            self,
            || Some(transform.transform_rect_bbox(rect)),
            |scene| scene.fill(Fill::NonZero, transform, &brush, None, &rect)
        );
    }

    fn draw_raster(
        &mut self,
        image: &crate::paint::painter::RasterImage,
        x: i32,
        y: i32,
        opacity: f32,
    ) {
        let (width, height) = (image.width, image.height);
        if width == 0 || height == 0 || image.pixels.data().len() != (width * height * 4) as usize {
            return;
        }
        // The raster's own blob, shared: Vello keys its atlas on the blob's
        // id, so a raster kept and drawn again is not uploaded again
        // (#2719). Premultiplied, as the raster is; sampled nearest at a
        // whole-pixel translation, so each texel is one device pixel.
        let image_data = ImageData {
            data: image.pixels.clone(),
            format: ImageFormat::Rgba8,
            alpha_type: ImageAlphaType::AlphaPremultiplied,
            width,
            height,
        };
        let brush = peniko::ImageBrush::new(image_data)
            .with_quality(peniko::ImageQuality::Low)
            .multiply_alpha(opacity.clamp(0.0, 1.0));
        let rect = peniko::kurbo::Rect::new(0.0, 0.0, width as f64, height as f64);
        let transform = Affine::translate((x as f64, y as f64));
        route!(
            self,
            || Some(transform.transform_rect_bbox(rect)),
            |scene| scene.fill(Fill::NonZero, transform, &brush, None, &rect)
        );
    }

    fn draw_gpu_image(&mut self, image: &ImageData, transform: Affine) {
        // As `draw_image`, sampled at each pixel's centre (#1027). The pixels
        // come from the registered texture.
        let rect = peniko::kurbo::Rect::new(0.0, 0.0, image.width as f64, image.height as f64);
        let brush = peniko::ImageBrush::new(image.clone());
        route!(
            self,
            || Some(transform.transform_rect_bbox(rect)),
            |scene| scene.fill(Fill::NonZero, transform, &brush, None, &rect)
        );
    }

    fn fill_repeating(
        &mut self,
        fill: Fill,
        transform: Affine,
        tile: &crate::paint::painter::RepeatTile<'_>,
        shape: &PaintShape,
    ) {
        let image = ImageData {
            data: tile.pixels.clone(),
            format: ImageFormat::Rgba8,
            alpha_type: if tile.premultiplied {
                ImageAlphaType::AlphaPremultiplied
            } else {
                ImageAlphaType::Alpha
            },
            width: tile.width,
            height: tile.height,
        };
        // A tile at a fractional device position keeps it, sampled
        // bilinearly, as the software pattern does (#1151). The fork's Vello
        // applies `Extend::Repeat` to each bilinear tap (joeleaver/vello-fork,
        // #1661, #1755), so the pixel on a boundary between two tiles blends
        // their texels like every other edge; Vello's own clamped them to one
        // side, and a sub-pixel animation pulsed the stripes in width, which
        // is why this placed such a tile on whole device pixels before.
        let quality = if tile.smooth {
            peniko::ImageQuality::Medium
        } else {
            peniko::ImageQuality::Low
        };
        let brush: Brush = peniko::ImageBrush::new(image)
            .with_extend(peniko::Extend::Repeat)
            .with_quality(quality)
            .into();
        // Sampled at each pixel's centre by Vello itself (#1027, #1955).
        let brush_transform = Some(tile.transform);
        route!(
            self,
            || Some(shape_bounds(transform, shape)),
            |scene| dispatch_fill!(scene, fill, transform, &brush, brush_transform, shape)
        );
    }

    /// A clip that holds the whole region drawing is already confined to cuts
    /// nothing, and is not pushed (judged only while every open clip is an
    /// axis-aligned rect, so the region is exact). Vello allocates a clip's
    /// tiles over its whole bounds and blends every one of them twice, whatever
    /// it removes; a nested paint sequence re-opening a window-sized clip of an
    /// outer one (a pane inside panes inside a window, each its own stacking
    /// context) paid a window of tiles each time, cutting nothing. Its pop is
    /// matched, and pops nothing. On the split-layer path it is still handed to
    /// the split, which reasons over the whole chain, and only the window's
    /// scene skips it, so a frame opened for slicing that splits nothing
    /// encodes as an unsliced one does.
    fn push_clip(&mut self, fill: Fill, transform: Affine, shape: &PaintShape) {
        let (region, exact) = self.region();
        let elide = exact && clip_holds(transform, shape, region);
        if self.slicing.is_none() {
            if elide {
                self.open.push(OpenLayer {
                    pushed: false,
                    region,
                    layer: false,
                    exact,
                });
                return;
            }
            self.opened(transform, shape, false);
            self.keep_beneath(fill, transform, shape);
            return push_clip_into(&mut self.scene, fill, transform, shape);
        }
        if elide {
            self.open.push(OpenLayer {
                pushed: true,
                region,
                layer: false,
                exact,
            });
        } else {
            self.opened(transform, shape, false);
            self.keep_beneath(fill, transform, shape);
        }
        self.push_sliced(|| Open::Clip {
            fill,
            transform,
            shape: shape.clone(),
            below: !elide,
        });
    }

    fn push_layer(
        &mut self,
        blend: BlendMode,
        opacity: f32,
        transform: Affine,
        bounds: &PaintShape,
    ) {
        if matches!(blend, BlendMode::Saturation | BlendMode::Mix(_)) {
            self.reads_backdrop = true;
        }
        self.opened(transform, bounds, true);
        if self.slicing.is_none() {
            return push_layer_into(&mut self.scene, blend, opacity, transform, bounds);
        }
        self.push_sliced(|| Open::Layer {
            blend,
            opacity,
            transform,
            bounds: bounds.clone(),
        });
    }

    fn push_isolated_layer(&mut self, opacity: f32, transform: Affine, bounds: &PaintShape) {
        self.opened(transform, bounds, true);
        if self.slicing.is_none() {
            return push_layer_into(
                &mut self.scene,
                BlendMode::Normal,
                opacity,
                transform,
                bounds,
            );
        }
        self.push_sliced(|| Open::Isolated {
            opacity,
            transform,
            bounds: bounds.clone(),
        });
    }

    fn pop_layer(&mut self) {
        // An elided clip's pop pops nothing.
        let popped = self.open.pop();
        if let Some(o) = popped
            && o.layer
        {
            self.layers_open -= 1;
        }
        if !popped.is_none_or(|o| o.pushed) {
            return;
        }
        if self.slicing.is_none() {
            self.scene.pop_layer();
        } else {
            self.pop_sliced();
        }
        self.join_beneath();
    }

    /// Erased from what is beneath the open clips too: see the `erase` module.
    fn erase(&mut self, fill: Fill, transform: Affine, shape: &PaintShape) {
        self.erase_beneath(fill, transform, shape);
        // A split frame has no erase, so a probe does not judge one: it would
        // be over the surface it was made for.
        let probe = self.slicing.take_if(|s| s.probe);
        let routing = probe.is_some() && std::mem::replace(&mut self.routing, false);
        crate::paint::painter::erase_in_layer(self, fill, transform, shape);
        if probe.is_some() {
            self.slicing = probe;
            self.routing = routing;
        }
    }

    fn split_surface(
        &mut self,
        split: &crate::paint::painter::SurfaceSplit,
    ) -> crate::paint::painter::SplitVerdict {
        let verdict = match &mut self.slicing {
            Some(slicing) => slicing.split(&mut self.scene, split),
            None => crate::paint::painter::SplitVerdict::InScene(
                crate::paint::painter::Refusal::Unsupported,
            ),
        };
        let probe = self.slicing.as_ref().is_some_and(|s| s.probe);
        if let crate::paint::painter::SplitVerdict::InScene(why) = verdict {
            // A probe splits nothing, whatever it would have done.
            let why = if probe {
                crate::paint::painter::Refusal::Unsupported
            } else {
                why
            };
            self.refused.push(crate::paint::painter::RefusedSplit {
                surface_id: split.surface_id,
                ink: split.ink,
                why,
            });
        }
        self.routing |= matches!(
            verdict,
            crate::paint::painter::SplitVerdict::Split
                | crate::paint::painter::SplitVerdict::InScene(
                    crate::paint::painter::Refusal::Probed
                )
        );
        verdict
    }

    fn note_node_start(&mut self, node: crate::node::RawNodeId) {
        if let Some(slicing) = &mut self.slicing {
            // The first start is the earliest: the count only grows.
            let n = slicing.slices.len();
            slicing.starts.entry(node).or_insert(n);
        }
    }

    fn append(&mut self, other: &Self) {
        // Bounds unknown: routed as across every region. A scene that blends
        // with its backdrop taints every split surface (D5a).
        if other.reads_backdrop
            && let Some(slicing) = &mut self.slicing
        {
            slicing.taint_all();
        }
        self.clip_tiles = self.clip_tiles.saturating_add(other.clip_tiles);
        let scene = &other.scene;
        route!(self, || None, |s| s.append(scene, None));
    }
}
