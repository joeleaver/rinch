//! The DevTools inspect overlay: the highlight drawn over the hovered node.

use super::*;

impl RinchApp {
    /// The framebuffer rect `paint_inspect_overlay` touches for `highlight`
    /// (logical x, y, w, h), in device pixels and clamped to the `w` x `h`
    /// surface: the box grown by its 1px stroke plus a pixel of anti-aliasing.
    /// `None` when that lands entirely off the surface.
    #[cfg(software_shell)]
    pub(super) fn inspect_overlay_rect(
        scale: f64,
        highlight: (f32, f32, f32, f32),
        w: u32,
        h: u32,
    ) -> Option<peniko::kurbo::Rect> {
        let (x, y, hw, hh) = highlight;
        let reach = scale.ceil() + 1.0;
        let r = peniko::kurbo::Rect::new(
            x as f64 * scale - reach,
            y as f64 * scale - reach,
            (x + hw) as f64 * scale + reach,
            (y + hh) as f64 * scale + reach,
        )
        .intersect(peniko::kurbo::Rect::new(0.0, 0.0, w as f64, h as f64));
        (r.width() > 0.0 && r.height() > 0.0).then_some(r)
    }

    /// Paint a semi-transparent inspect highlight overlay on the given painter.
    pub(super) fn paint_inspect_overlay(
        painter: &mut dyn Painter,
        scale: f64,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
    ) {
        use peniko::color::AlphaColor;
        use peniko::kurbo::{Affine, Rect, Stroke};
        use rinch_dom::paint::painter::PaintShape;

        let s = scale;
        let rect = Rect::new(
            (x as f64) * s,
            (y as f64) * s,
            ((x + w) as f64) * s,
            ((y + h) as f64) * s,
        );
        let shape = PaintShape::Rect(rect);

        // Semi-transparent blue fill
        let fill_color = AlphaColor::new([66.0 / 255.0, 133.0 / 255.0, 244.0 / 255.0, 0.3]);
        painter.fill_color(peniko::Fill::NonZero, Affine::IDENTITY, fill_color, &shape);

        // 1px blue border
        let border_color = AlphaColor::new([66.0 / 255.0, 133.0 / 255.0, 244.0 / 255.0, 0.8]);
        let stroke = Stroke::new(1.0 * s);
        painter.stroke_color(&stroke, Affine::IDENTITY, border_color, &shape);
    }
}
