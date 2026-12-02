//! The [`ColorPainter`] that draws a COLR glyph's paint graph into a
//! tiny-skia pixmap (#3151): layers are pixmaps, clips are masks.

use skrifa::GlyphId;
use skrifa::color::{Brush, ColorPainter, CompositeMode, Transform as ColrTransform};
use skrifa::raw::types::BoundingBox;
use tiny_skia::{
    BlendMode, Color, FillRule, Mask, Paint, Pixmap, PixmapPaint, Rect, Shader, Transform,
};

use super::Outlines;
use super::shade::{ColorLine, Geometry, Premul};

/// Draws a paint graph into a `width` x `height` pixmap. The transform stack
/// starts at the one from font units to the pixmap's pixels.
pub(super) struct RasterPainter<'a> {
    outlines: &'a Outlines<'a>,
    palette: &'a [skrifa::color::Color],
    /// The text colour, opaque (the text colour's alpha is the blit's, for
    /// the whole glyph, as for every colour glyph this painter draws).
    foreground: [u8; 3],
    transforms: Vec<Transform>,
    /// The intersection of the clips pushed so far, innermost last. Empty:
    /// nothing clips.
    clips: Vec<Mask>,
    /// The base pixmap first, then each pushed layer with the mode it is
    /// merged down with.
    layers: Vec<(Pixmap, CompositeMode)>,
    /// A gradient's shaded pixels, before they are drawn through the clip.
    scratch: Option<Pixmap>,
    width: u32,
    height: u32,
}

impl<'a> RasterPainter<'a> {
    /// `None` when the pixmap cannot be made (a zero size).
    pub(super) fn new(
        outlines: &'a Outlines<'a>,
        palette: &'a [skrifa::color::Color],
        foreground: [u8; 3],
        transform: Transform,
        width: u32,
        height: u32,
    ) -> Option<Self> {
        Some(Self {
            outlines,
            palette,
            foreground,
            transforms: vec![transform],
            clips: Vec::new(),
            layers: vec![(Pixmap::new(width, height)?, CompositeMode::SrcOver)],
            scratch: None,
            width,
            height,
        })
    }

    /// The drawn pixmap. Layers a malformed graph left open (a cycle skrifa
    /// stopped mid-way) are merged down first.
    pub(super) fn finish(mut self) -> Pixmap {
        while self.layers.len() > 1 {
            self.pop_layer();
        }
        self.layers.pop().map(|(p, _)| p).expect("the base layer")
    }

    fn transform(&self) -> Transform {
        *self.transforms.last().unwrap_or(&Transform::identity())
    }

    /// Clip to `path` (font units, under the current transform), inside the
    /// clip already in force.
    fn push_clip_path(&mut self, path: Option<tiny_skia::Path>) {
        let Some(mut mask) = Mask::new(self.width, self.height) else {
            return;
        };
        // A path the transform collapses (a zero scale) clips everything out.
        if let Some(path) = path.and_then(|p| p.transform(self.transform())) {
            match self.clips.last() {
                Some(parent) => {
                    mask = parent.clone();
                    mask.intersect_path(&path, FillRule::Winding, true, Transform::identity());
                }
                None => mask.fill_path(&path, FillRule::Winding, true, Transform::identity()),
            }
        }
        self.clips.push(mask);
    }

    /// A palette colour (or the foreground, for 0xFFFF) at `alpha`,
    /// premultiplied.
    fn colour(&self, palette_index: u16, alpha: f32) -> Premul {
        let alpha = alpha.clamp(0.0, 1.0);
        // An index past the palette takes the foreground, as Vello does.
        let [r, g, b, a] = match self.palette.get(palette_index as usize) {
            Some(c) if palette_index != FOREGROUND => [c.red, c.green, c.blue, c.alpha],
            _ => [
                self.foreground[0],
                self.foreground[1],
                self.foreground[2],
                255,
            ],
        };
        let a = a as f32 / 255.0 * alpha;
        [
            r as f32 / 255.0 * a,
            g as f32 / 255.0 * a,
            b as f32 / 255.0 * a,
            a,
        ]
    }

    /// Fill the clip with one colour.
    fn fill_solid(&mut self, colour: Premul) {
        let [r, g, b, a] = colour;
        if a <= 0.0 {
            return;
        }
        let mut paint = Paint {
            anti_alias: false,
            ..Paint::default()
        };
        // tiny-skia takes straight colour (clamped: `r / a` can round a hair
        // past 1, which `from_rgba` refuses).
        let straight = |c: f32| (c / a).min(1.0);
        paint.shader = Shader::SolidColor(
            Color::from_rgba(straight(r), straight(g), straight(b), a.min(1.0))
                .unwrap_or(Color::TRANSPARENT),
        );
        let full = Rect::from_xywh(0.0, 0.0, self.width as f32, self.height as f32);
        let Some(full) = full else { return };
        let mask = self.clips.last();
        let target = &mut self.layers.last_mut().expect("the base layer").0;
        target.fill_rect(full, &paint, Transform::identity(), mask);
    }

    /// Fill the clip with a gradient: each pixel centre mapped back into the
    /// gradient's space (the current transform), its colour taken from the
    /// colour line, then drawn through the clip.
    fn fill_gradient(&mut self, geometry: Geometry, line: ColorLine) {
        // A transform that collapses the plane (`PaintScale(0)`, a flattened
        // radial) leaves nothing to draw: the spec does not render a
        // gradient flattened to a line, and Skia draws nothing under a
        // non-invertible matrix.
        let Some(inv) = self.transform().invert() else {
            return;
        };
        let mut scratch = match self.scratch.take() {
            Some(s) => s,
            None => match Pixmap::new(self.width, self.height) {
                Some(s) => s,
                None => return,
            },
        };
        let w = self.width as usize;
        for (i, px) in scratch
            .data_mut()
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .enumerate()
        {
            let (x, y) = ((i % w) as f64 + 0.5, (i / w) as f64 + 0.5);
            let gx = inv.sx as f64 * x + inv.kx as f64 * y + inv.tx as f64;
            let gy = inv.ky as f64 * x + inv.sy as f64 * y + inv.ty as f64;
            *px = match geometry.t(gx, gy) {
                Some(t) => to_u8(line.at(t)),
                None => [0; 4],
            };
        }
        let mask = self.clips.last();
        let target = &mut self.layers.last_mut().expect("the base layer").0;
        target.draw_pixmap(
            0,
            0,
            scratch.as_ref(),
            &PixmapPaint::default(),
            Transform::identity(),
            mask,
        );
        self.scratch = Some(scratch);
    }
}

/// The palette index COLR uses for the text's foreground colour.
const FOREGROUND: u16 = 0xFFFF;

fn to_u8(c: Premul) -> [u8; 4] {
    // Channels never exceed alpha (each is a colour times it), and rounding
    // is monotonic, so the bytes are valid premultiplied colour.
    c.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)
}

fn to_transform(t: ColrTransform) -> Transform {
    Transform::from_row(t.xx, t.yx, t.xy, t.yy, t.dx, t.dy)
}

/// The tiny-skia blend mode of a COLR composite mode: the same Porter-Duff
/// operators and W3C blend modes (Compositing and Blending Level 1), one for
/// one. An unknown mode is source-over, as Vello reads it.
pub(super) fn blend_mode(mode: CompositeMode) -> BlendMode {
    match mode {
        CompositeMode::Clear => BlendMode::Clear,
        CompositeMode::Src => BlendMode::Source,
        CompositeMode::Dest => BlendMode::Destination,
        CompositeMode::SrcOver => BlendMode::SourceOver,
        CompositeMode::DestOver => BlendMode::DestinationOver,
        CompositeMode::SrcIn => BlendMode::SourceIn,
        CompositeMode::DestIn => BlendMode::DestinationIn,
        CompositeMode::SrcOut => BlendMode::SourceOut,
        CompositeMode::DestOut => BlendMode::DestinationOut,
        CompositeMode::SrcAtop => BlendMode::SourceAtop,
        CompositeMode::DestAtop => BlendMode::DestinationAtop,
        CompositeMode::Xor => BlendMode::Xor,
        CompositeMode::Plus => BlendMode::Plus,
        CompositeMode::Screen => BlendMode::Screen,
        CompositeMode::Overlay => BlendMode::Overlay,
        CompositeMode::Darken => BlendMode::Darken,
        CompositeMode::Lighten => BlendMode::Lighten,
        CompositeMode::ColorDodge => BlendMode::ColorDodge,
        CompositeMode::ColorBurn => BlendMode::ColorBurn,
        CompositeMode::HardLight => BlendMode::HardLight,
        CompositeMode::SoftLight => BlendMode::SoftLight,
        CompositeMode::Difference => BlendMode::Difference,
        CompositeMode::Exclusion => BlendMode::Exclusion,
        CompositeMode::Multiply => BlendMode::Multiply,
        CompositeMode::HslHue => BlendMode::Hue,
        CompositeMode::HslSaturation => BlendMode::Saturation,
        CompositeMode::HslColor => BlendMode::Color,
        CompositeMode::HslLuminosity => BlendMode::Luminosity,
        CompositeMode::Unknown => BlendMode::SourceOver,
    }
}

impl ColorPainter for RasterPainter<'_> {
    fn push_transform(&mut self, transform: ColrTransform) {
        let t = self.transform().pre_concat(to_transform(transform));
        self.transforms.push(t);
    }

    fn pop_transform(&mut self) {
        // The first is the glyph's own; a malformed graph never pops it.
        if self.transforms.len() > 1 {
            self.transforms.pop();
        }
    }

    fn push_clip_glyph(&mut self, glyph_id: GlyphId) {
        let path = self.outlines.path(glyph_id);
        self.push_clip_path(path);
    }

    fn push_clip_box(&mut self, clip_box: BoundingBox<f32>) {
        let path = Rect::from_ltrb(
            clip_box.x_min,
            clip_box.y_min,
            clip_box.x_max,
            clip_box.y_max,
        )
        .map(tiny_skia::PathBuilder::from_rect);
        self.push_clip_path(path);
    }

    fn pop_clip(&mut self) {
        self.clips.pop();
    }

    fn fill(&mut self, brush: Brush<'_>) {
        match brush {
            Brush::Solid {
                palette_index,
                alpha,
            } => {
                // An infinite solid plane under a transform that collapses
                // it draws nothing, as for a gradient (and as Skia does).
                if self.transform().invert().is_some() {
                    self.fill_solid(self.colour(palette_index, alpha));
                }
            }
            Brush::LinearGradient {
                p0,
                p1,
                color_stops,
                extend,
            } => {
                if let (Some(g), Some(line)) = (
                    Geometry::linear(p0, p1),
                    ColorLine::new(color_stops, extend, |i, a| self.colour(i, a)),
                ) {
                    self.fill_gradient(g, line);
                }
            }
            Brush::RadialGradient {
                c0,
                r0,
                c1,
                r1,
                color_stops,
                extend,
            } => {
                if let (Some(g), Some(line)) = (
                    Geometry::radial(c0, r0, c1, r1),
                    ColorLine::new(color_stops, extend, |i, a| self.colour(i, a)),
                ) {
                    self.fill_gradient(g, line);
                }
            }
            Brush::SweepGradient {
                c0,
                start_angle,
                end_angle,
                color_stops,
                extend,
            } => {
                if let Some(line) = ColorLine::new(color_stops, extend, |i, a| self.colour(i, a)) {
                    self.fill_gradient(Geometry::sweep(c0, start_angle, end_angle), line);
                }
            }
        }
    }

    fn push_layer(&mut self, composite_mode: CompositeMode) {
        // A layer that cannot be made leaves its drawing in the one below:
        // only a zero size fails, and `new` has made one of this size.
        if let Some(p) = Pixmap::new(self.width, self.height) {
            self.layers.push((p, composite_mode));
        }
    }

    /// Merge the layer down with its mode, through the clip in force (the
    /// one it was pushed under: clips pushed inside it are popped by now),
    /// over the whole pixmap, so an unbounded mode (`clear`, `src_in`)
    /// reaches the backdrop's every pixel, as in Skia's `saveLayer`.
    fn pop_layer(&mut self) {
        if self.layers.len() < 2 {
            return;
        }
        let (layer, mode) = self.layers.pop().expect("checked");
        let paint = PixmapPaint {
            blend_mode: blend_mode(mode),
            ..PixmapPaint::default()
        };
        let mask = self.clips.last();
        let target = &mut self.layers.last_mut().expect("checked").0;
        target.draw_pixmap(0, 0, layer.as_ref(), &paint, Transform::identity(), mask);
    }
}
