//! The painter a filter or backdrop raster is drawn through: every draw
//! moved by a whole-pixel translation, so the raster's origin is its canvas's
//! top-left and not the device's.

use peniko::kurbo::Affine;

use crate::paint::painter::{Painter, RasterImage};

/// A painter that draws into `inner` moved by `shift` (a whole-pixel
/// translation): the raster's origin is the canvas's top-left, not the
/// device's.
pub(in crate::paint) struct Shifted<'a> {
    pub(in crate::paint) inner: &'a mut dyn Painter,
    pub(in crate::paint) shift: Affine,
}

impl Painter for Shifted<'_> {
    fn reset(&mut self) {
        self.inner.reset();
    }
    fn fill(
        &mut self,
        fill: peniko::Fill,
        transform: Affine,
        brush: &peniko::Brush,
        shape: &crate::paint::PaintShape,
    ) {
        self.inner.fill(fill, self.shift * transform, brush, shape);
    }
    fn set_coarse_curves(&mut self, coarse: bool) {
        self.inner.set_coarse_curves(coarse);
    }
    fn fill_color(
        &mut self,
        fill: peniko::Fill,
        transform: Affine,
        color: peniko::color::AlphaColor<peniko::color::Srgb>,
        shape: &crate::paint::PaintShape,
    ) {
        self.inner
            .fill_color(fill, self.shift * transform, color, shape);
    }
    fn stroke(
        &mut self,
        stroke: &peniko::kurbo::Stroke,
        transform: Affine,
        brush: &peniko::Brush,
        shape: &crate::paint::PaintShape,
    ) {
        self.inner
            .stroke(stroke, self.shift * transform, brush, shape);
    }
    fn stroke_color(
        &mut self,
        stroke: &peniko::kurbo::Stroke,
        transform: Affine,
        color: peniko::color::AlphaColor<peniko::color::Srgb>,
        shape: &crate::paint::PaintShape,
    ) {
        self.inner
            .stroke_color(stroke, self.shift * transform, color, shape);
    }
    fn draw_glyphs(
        &mut self,
        font: &peniko::FontData,
        font_size: f32,
        transform: Affine,
        synthesis: crate::paint::painter::GlyphSynthesis,
        brush: &peniko::Brush,
        hint: bool,
        normalized_coords: &[i16],
        glyphs: &[crate::paint::painter::PaintGlyph],
    ) {
        self.inner.draw_glyphs(
            font,
            font_size,
            self.shift * transform,
            synthesis,
            brush,
            hint,
            normalized_coords,
            glyphs,
        );
    }
    fn draw_image(&mut self, image: &crate::paint::painter::PaintImage<'_>, transform: Affine) {
        self.inner.draw_image(image, self.shift * transform);
    }
    fn draw_gpu_image(&mut self, image: &peniko::ImageData, transform: Affine) {
        self.inner.draw_gpu_image(image, self.shift * transform);
    }
    fn draw_raster(&mut self, image: &RasterImage, x: i32, y: i32, opacity: f32) {
        let t = self.shift.translation();
        self.inner
            .draw_raster(image, x + t.x as i32, y + t.y as i32, opacity);
    }
    fn draw_alpha_mask(
        &mut self,
        mask: &[u8],
        width: u32,
        height: u32,
        color: peniko::color::AlphaColor<peniko::color::Srgb>,
        transform: Affine,
    ) {
        self.inner
            .draw_alpha_mask(mask, width, height, color, self.shift * transform);
    }
    fn fill_repeating(
        &mut self,
        fill: peniko::Fill,
        transform: Affine,
        tile: &crate::paint::painter::RepeatTile<'_>,
        shape: &crate::paint::PaintShape,
    ) {
        self.inner
            .fill_repeating(fill, self.shift * transform, tile, shape);
    }
    fn erase(&mut self, fill: peniko::Fill, transform: Affine, shape: &crate::paint::PaintShape) {
        self.inner.erase(fill, self.shift * transform, shape);
    }
    fn push_clip(
        &mut self,
        fill: peniko::Fill,
        transform: Affine,
        shape: &crate::paint::PaintShape,
    ) {
        self.inner.push_clip(fill, self.shift * transform, shape);
    }
    fn push_layer(
        &mut self,
        blend: crate::paint::BlendMode,
        opacity: f32,
        transform: Affine,
        bounds: &crate::paint::PaintShape,
    ) {
        self.inner
            .push_layer(blend, opacity, self.shift * transform, bounds);
    }
    fn push_isolated_layer(
        &mut self,
        opacity: f32,
        transform: Affine,
        bounds: &crate::paint::PaintShape,
    ) {
        self.inner
            .push_isolated_layer(opacity, self.shift * transform, bounds);
    }
    fn pop_layer(&mut self) {
        self.inner.pop_layer();
    }
    fn lifts_clips(&self) -> bool {
        self.inner.lifts_clips()
    }
    fn lift_clips(&mut self, n: usize) -> bool {
        self.inner.lift_clips(n)
    }
    fn restore_lifted_clips(&mut self) {
        self.inner.restore_lifted_clips();
    }
}
