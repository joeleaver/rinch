//! The [`ColorPainter`] that draws a COLR glyph's paint graph into a
//! tiny-skia pixmap (#3151): layers are pixmaps, clips are masks.
//!
//! The font is untrusted. Every pixmap and mask this painter holds is
//! counted against a byte budget ([`super::MAX_LIVE_BYTES`]); one that would
//! pass it stops the painter, and [`RasterPainter::finish`] then has no
//! image to give (the glyph is `Colr::OverLimit`). Every transform is asked
//! through [`super::inverse`] before it maps a pixel or decides a clip.

use skrifa::GlyphId;
use skrifa::color::{Brush, ColorPainter, CompositeMode, Transform as ColrTransform};
use skrifa::raw::types::BoundingBox;
use tiny_skia::{
    BlendMode, Color, FillRule, Mask, Paint, Pixmap, PixmapPaint, Rect, Shader, Transform,
};

use super::shade::{ColorLine, Geometry, Premul};
use super::{Outlines, inverse};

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
    /// The base pixmap first, then each pushed layer.
    layers: Vec<Layer>,
    /// A gradient's shaded pixels, before they are drawn through the clip.
    scratch: Option<Pixmap>,
    width: u32,
    height: u32,
    /// The most bytes the pixmaps and masks above may hold at once.
    budget: u64,
    /// A pixmap or mask would have passed the budget: nothing more is drawn
    /// and there is no image.
    over_budget: bool,
}

/// A layer: its pixels, the mode it is merged down with, and how many clips
/// were in force when it was pushed (the clip it is merged through).
struct Layer {
    pixmap: Pixmap,
    mode: CompositeMode,
    clips: usize,
}

impl<'a> RasterPainter<'a> {
    /// `None` when the base pixmap cannot be made: a zero size, or one
    /// whose base pixmap alone passes `budget` bytes.
    pub(super) fn new(
        outlines: &'a Outlines<'a>,
        palette: &'a [skrifa::color::Color],
        foreground: [u8; 3],
        transform: Transform,
        width: u32,
        height: u32,
        budget: u64,
    ) -> Option<Self> {
        let mut painter = Self {
            outlines,
            palette,
            foreground,
            transforms: vec![transform],
            clips: Vec::new(),
            layers: Vec::new(),
            scratch: None,
            width,
            height,
            budget,
            over_budget: false,
        };
        let base = painter.new_pixmap()?;
        painter.layers.push(Layer {
            pixmap: base,
            mode: CompositeMode::SrcOver,
            clips: 0,
        });
        Some(painter)
    }

    /// The drawn pixmap, or `None` when the graph needed more memory than
    /// the budget allows. Layers a malformed graph left open (a cycle or a
    /// bad offset skrifa stopped at mid-way) are merged down first, each
    /// through the clip it was pushed under.
    pub(super) fn finish(mut self) -> Option<Pixmap> {
        if self.over_budget {
            return None;
        }
        while self.layers.len() > 1 {
            self.pop_layer();
        }
        self.layers.pop().map(|l| l.pixmap)
    }

    /// The bytes of one pixmap, and of one mask, this painter makes.
    fn sizes(&self) -> (u64, u64) {
        let area = self.width as u64 * self.height as u64;
        (area * 4, area)
    }

    /// The bytes held now: every layer and the scratch, and every mask.
    fn live_bytes(&self) -> u64 {
        let (pixmap, mask) = self.sizes();
        let pixmaps = self.layers.len() as u64 + u64::from(self.scratch.is_some());
        pixmaps * pixmap + self.clips.len() as u64 * mask
    }

    /// Whether `bytes` more fit the budget; if not, the painter stops.
    fn reserve(&mut self, bytes: u64) -> bool {
        if self.over_budget || self.live_bytes() + bytes > self.budget {
            self.over_budget = true;
            return false;
        }
        true
    }

    /// A new transparent pixmap the painter's size, within the budget.
    fn new_pixmap(&mut self) -> Option<Pixmap> {
        let (bytes, _) = self.sizes();
        if !self.reserve(bytes) {
            return None;
        }
        Pixmap::new(self.width, self.height)
    }

    fn transform(&self) -> Transform {
        *self.transforms.last().unwrap_or(&Transform::identity())
    }

    /// Clip to `path` (font units, under the current transform), inside the
    /// clip already in force.
    fn push_clip_path(&mut self, path: Option<tiny_skia::Path>) {
        let (_, bytes) = self.sizes();
        if !self.reserve(bytes) {
            return;
        }
        let Some(mut mask) = Mask::new(self.width, self.height) else {
            return;
        };
        // A transform that collapses the plane (a zero scale) clips
        // everything out.
        let transform = self.transform();
        let path = path
            .filter(|_| inverse(transform).is_some())
            .and_then(|p| p.transform(transform));
        if let Some(path) = path {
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
        if let Some(target) = self.layers.last_mut() {
            target
                .pixmap
                .fill_rect(full, &paint, Transform::identity(), mask);
        }
    }

    /// Fill the clip with a gradient: each pixel centre mapped back into the
    /// gradient's space (the current transform), its colour taken from the
    /// colour line, then drawn through the clip.
    fn fill_gradient(&mut self, geometry: Geometry, line: ColorLine) {
        // A transform that collapses the plane (`PaintScale(0)`, a flattened
        // radial) leaves nothing to draw: the spec does not render a
        // gradient flattened to a line, and Skia draws nothing under a
        // non-invertible matrix.
        let Some(inv) = inverse(self.transform()) else {
            return;
        };
        let mut scratch = match self.scratch.take() {
            Some(s) => s,
            None => match self.new_pixmap() {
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
        if let Some(target) = self.layers.last_mut() {
            target.pixmap.draw_pixmap(
                0,
                0,
                scratch.as_ref(),
                &PixmapPaint::default(),
                Transform::identity(),
                mask,
            );
        }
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
        if self.over_budget {
            return;
        }
        match brush {
            Brush::Solid {
                palette_index,
                alpha,
            } => {
                // An infinite solid plane under a transform that collapses
                // it draws nothing, as for a gradient (and as Skia does).
                if inverse(self.transform()).is_some() {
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
        // A layer past the budget stops the painter: there is no image, so
        // where its drawing would have gone does not matter.
        if let Some(pixmap) = self.new_pixmap() {
            let clips = self.clips.len();
            self.layers.push(Layer {
                pixmap,
                mode: composite_mode,
                clips,
            });
        }
    }

    /// Merge the layer down with its mode, through the clip it was pushed
    /// under, over the whole pixmap, so an unbounded mode (`clear`,
    /// `src_in`) reaches the backdrop's every pixel, as in Skia's
    /// `saveLayer`. Clips pushed inside the layer are popped by now in a
    /// whole graph; one skrifa stopped mid-way leaves them, and they are
    /// dropped here, so the layer is not merged through a clip of its own.
    fn pop_layer(&mut self) {
        if self.over_budget || self.layers.len() < 2 {
            return;
        }
        let Some(layer) = self.layers.pop() else {
            return;
        };
        self.clips.truncate(layer.clips);
        let paint = PixmapPaint {
            blend_mode: blend_mode(layer.mode),
            ..PixmapPaint::default()
        };
        let mask = self.clips.last();
        if let Some(target) = self.layers.last_mut() {
            target.pixmap.draw_pixmap(
                0,
                0,
                layer.pixmap.as_ref(),
                &paint,
                Transform::identity(),
                mask,
            );
        }
    }
}
