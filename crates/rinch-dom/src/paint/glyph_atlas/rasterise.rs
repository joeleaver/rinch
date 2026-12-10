use super::super::text_rasterization::{LcdFilter, SubpixelOrder};
use super::colour_bitmap::color_bitmap_glyph;
#[cfg(doc)]
use super::{GlyphAtlas, Looked};
use super::{GlyphMask, LcdMode, MaskKind, RunSpec, SUBPIXEL_BUCKETS, outline_bytes};

/// A run's kept outlines, and the byte counts they are charged to.
pub(super) struct Kept<'a> {
    pub(super) outlines: &'a mut rustc_hash::FxHashMap<u16, Option<swash::scale::outline::Outline>>,
    pub(super) bytes: &'a mut usize,
    pub(super) total: &'a mut usize,
}

impl Kept<'_> {
    /// The hinted outline of `id`, scaled once per run and kept.
    fn outline(
        &mut self,
        scaler: &mut swash::scale::Scaler<'_>,
        id: u16,
    ) -> Option<&swash::scale::outline::Outline> {
        match self.outlines.entry(id) {
            std::collections::hash_map::Entry::Occupied(o) => o.into_mut(),
            std::collections::hash_map::Entry::Vacant(v) => {
                let o = scaler.scale_outline(id);
                let n = outline_bytes(&o);
                *self.bytes += n;
                *self.total += n;
                v.insert(o)
            }
        }
        .as_ref()
    }
}

/// Rasterise `id` at sub-pixel `bucket`: a COLR glyph or bitmap strike as
/// colour, else the outline as coverage (subpixel coverage for an LCD run,
/// [`lcd_mask`]). The order is swash's own, as the software painter has
/// always asked (#804); COLR (v0 and v1) is skrifa's paint graph (#3151,
/// [`super::super::colr`]), not emboldened, on an LCD run as on a grey one.
///
/// `crate::ink` (#3148) rasterises through this too, by [`GlyphAtlas::lookup`].
pub(super) fn rasterise(
    scaler: &mut swash::scale::Scaler<'_>,
    bitmap_scale: &mut swash::scale::ScaleContext,
    kept: Option<&mut Kept<'_>>,
    font: swash::FontRef<'_>,
    spec: &RunSpec<'_>,
    id: u32,
    bucket: u8,
) -> Raster {
    use swash::scale::{Render, Source};
    // swash's embolden (FreeType's `FT_Outline_EmboldenXY` without its
    // halving) moves each point out by the amount and then by the amount
    // again up and right: a glyph grows by twice it at the right and the top,
    // and none at the left and the bottom (measured on a stem,
    // `faux_bold_2296_tests`). The [`embolden_offset`] moves it back by the
    // amount, which centres it as Vello's `font_embolden` (`expand_path`)
    // and Chrome's faux bold are. The sub-pixel bucket is the offset's x.
    //
    // A faux bold (#2296) is the same expansion, added to the stem darkening;
    // a faux italic shears the emboldened outline about the glyph's origin.
    let em = spec.embolden + spec.synthetic_bold;
    let skew = skew_transform(spec.skew);
    let x = bucket as f32 / SUBPIXEL_BUCKETS as f32;
    if scaler.has_color_outlines()
        && let Some(r) = colr_glyph(spec, id, x)
    {
        return r;
    }
    if let Some(mode) = spec.lcd {
        return rasterise_lcd(scaler, bitmap_scale, kept, font, spec, id, x, mode);
    }
    // A face with no colour glyphs, the common case: the hinted outline is
    // kept per glyph, and each bucket only rasterises it. The same steps as
    // swash's `Render` for `Source::Outline` (embolden, then a bottom-left
    // origin mask at the offset), so the pixels are its pixels.
    if let Some(kept) = kept
        && !scaler.has_color_bitmaps()
        && !scaler.has_color_outlines()
    {
        let Some(outline) = kept.outline(scaler, id as u16) else {
            return Raster::Failed;
        };
        let synthesised;
        let outline = if em > 0.0 || skew.is_some() {
            let mut o = outline.clone();
            if em > 0.0 {
                o.embolden(em, em);
            }
            if let Some(t) = &skew {
                o.transform(t);
            }
            synthesised = o;
            &synthesised
        } else {
            outline
        };
        let offset = if em > 0.0 {
            embolden_offset(x, em, spec.skew)
        } else {
            swash::zeno::Vector::new(x, 0.0)
        };
        // `render_into` with `inspect`, as `Render` calls it: zeno's `render()`
        // leaves the bottom-left origin out of the placement it returns.
        let mut data = Vec::new();
        let placement = swash::zeno::Mask::new(outline.path())
            .format(swash::zeno::Format::Alpha)
            .origin(swash::zeno::Origin::BottomLeft)
            .offset(offset)
            .render_offset(offset)
            .inspect(|fmt, w, h| data.resize(fmt.buffer_size(w, h), 0))
            .render_into(&mut data[..], None);
        if placement.width == 0 || placement.height == 0 {
            return Raster::Empty;
        }
        return Raster::Mask(GlyphMask {
            left: placement.left,
            top: placement.top,
            width: placement.width,
            height: placement.height,
            kind: MaskKind::Coverage,
            data,
            gpu: None,
        });
    }
    if scaler.has_color_bitmaps()
        && let Some(g) = color_bitmap_glyph(bitmap_scale, font, spec.size, id as u16)
    {
        return Raster::Mask(g);
    }
    let mut r = Render::new(&[Source::Outline]);
    r.transform(skew);
    if em > 0.0 {
        r.embolden(em).offset(embolden_offset(x, em, spec.skew));
    } else {
        r.offset(swash::zeno::Vector::new(x, 0.0));
    }
    Raster::from(r.render(scaler, id as u16))
}

/// Glyph `id` of `spec`'s face as a COLR colour glyph at sub-pixel `x`
/// ([`super::super::colr`]); `None` when it has no COLR record, or one
/// skrifa cannot paint (#3155), so its outline draws it.
///
/// A colour glyph past the COLR painter's limits (`Colr::OverLimit`: a
/// raster over its pixel cap, or a graph whose layers and clips pass its
/// byte budget) is [`Raster::Failed`], with no fallback to the base outline
/// (which is not the glyph's picture): the software painter draws nothing
/// for it, and [`Looked::Failed`] tells a reader of the atlas that this is
/// "could not rasterise", never "no ink" ([`Raster::Empty`]).
fn colr_glyph(spec: &RunSpec<'_>, id: u32, x: f32) -> Option<Raster> {
    use super::super::colr::{Colr, ColrSpec, rasterise};
    let colr = ColrSpec {
        size: spec.size,
        coords: spec.coords,
        skew: spec.skew,
        x,
        foreground: spec.foreground,
    };
    Some(
        match rasterise(spec.font.data.as_ref(), spec.font.index, id as u16, &colr) {
            Colr::NotColour => return None,
            Colr::Empty => Raster::Empty,
            Colr::OverLimit => Raster::Failed,
            Colr::Image(i) => Raster::Mask(GlyphMask {
                left: i.left,
                top: i.top,
                width: i.width,
                height: i.height,
                kind: MaskKind::Color {
                    premultiplied: true,
                },
                data: i.data,
                gpu: None,
            }),
        },
    )
}

/// The offset a mask emboldened by `em` (px per side) at sub-pixel `x` is
/// rendered at: swash's embolden grows a glyph up and to the right only (see
/// [`rasterise`]), so the glyph is moved back by `em` on each axis, as a
/// centred expansion would leave it. Under a faux-italic shear `skew` that
/// move is sheared too: `(-em, -em)` in the outline's y-up space is
/// `(-em * (1 + skew), -em)` after it. `em == 0` is `(x, 0)`.
fn embolden_offset(x: f32, em: f32, skew: f32) -> swash::zeno::Vector {
    swash::zeno::Vector::new(x - em * (1.0 + skew), -em)
}

/// The faux italic's shear as swash takes it: `x + skew * y` in the outline's
/// y-up space, which is Vello's `glyph_transform` of `Affine::skew(skew, 0)`.
fn skew_transform(skew: f32) -> Option<swash::zeno::Transform> {
    (skew != 0.0).then(|| swash::zeno::Transform::new(1.0, 0.0, skew, 1.0, 0.0, 0.0))
}

/// [`rasterise`] for an LCD run: a colour glyph as on a grey run, else the
/// outline at three times the resolution across the subpixels (horizontally,
/// or vertically for a vertical panel), filtered and grouped into pixels by
/// [`lcd_mask`]. The outline is hinted at the real size and only then
/// stretched, as FreeType's LCD rendering does, and emboldened before the
/// stretch, so the stem darkening is the same device amount as on grey text.
#[allow(clippy::too_many_arguments)]
fn rasterise_lcd(
    scaler: &mut swash::scale::Scaler<'_>,
    bitmap_scale: &mut swash::scale::ScaleContext,
    kept: Option<&mut Kept<'_>>,
    font: swash::FontRef<'_>,
    spec: &RunSpec<'_>,
    id: u32,
    x: f32,
    mode: LcdMode,
) -> Raster {
    use swash::scale::{Render, Source};
    if scaler.has_color_bitmaps()
        && let Some(g) = color_bitmap_glyph(bitmap_scale, font, spec.size, id as u16)
    {
        return Raster::Mask(g);
    }
    let vertical = matches!(mode.order, SubpixelOrder::VRgb | SubpixelOrder::VBgr);
    let em = spec.embolden + spec.synthetic_bold;
    // The stretch across the subpixels, after any faux-italic shear (#2296):
    // `(x + skew * y)` then stretched.
    // The centring offset is [`embolden_offset`]'s, stretched with it.
    let k = spec.skew;
    let centre = embolden_offset(x, em, k);
    let (stretch, offset) = if vertical {
        (
            swash::zeno::Transform::new(1.0, 0.0, k, 3.0, 0.0, 0.0),
            swash::zeno::Vector::new(centre.x, 3.0 * centre.y),
        )
    } else {
        (
            swash::zeno::Transform::new(3.0, 0.0, 3.0 * k, 1.0, 0.0, 0.0),
            swash::zeno::Vector::new(3.0 * centre.x, centre.y),
        )
    };
    // A face with no colour glyphs: the kept hinted outline, emboldened and
    // stretched as `Render` would, so the same pixels.
    if let Some(kept) = kept
        && !scaler.has_color_bitmaps()
        && !scaler.has_color_outlines()
    {
        let Some(outline) = kept.outline(scaler, id as u16) else {
            return Raster::Failed;
        };
        let mut o = outline.clone();
        if em > 0.0 {
            o.embolden(em, em);
        }
        o.transform(&stretch);
        let mut data = Vec::new();
        let placement = swash::zeno::Mask::new(o.path())
            .format(swash::zeno::Format::Alpha)
            .origin(swash::zeno::Origin::BottomLeft)
            .offset(offset)
            .render_offset(offset)
            .inspect(|fmt, w, h| data.resize(fmt.buffer_size(w, h), 0))
            .render_into(&mut data[..], None);
        let mut image = swash::scale::image::Image::new();
        image.placement = placement;
        image.data = data;
        if image.placement.width == 0 || image.placement.height == 0 {
            return Raster::Empty;
        }
        return lcd_mask(&image, mode).map_or(Raster::Empty, Raster::Mask);
    }
    let mut r = Render::new(&[Source::Outline]);
    r.transform(Some(stretch)).offset(offset);
    if em > 0.0 {
        r.embolden(em);
    }
    match r.render(scaler, id as u16) {
        None => Raster::Failed,
        Some(image) => {
            if image.placement.width == 0 || image.placement.height == 0 {
                return Raster::Empty;
            }
            lcd_mask(&image, mode).map_or(Raster::Empty, Raster::Mask)
        }
    }
}

/// FreeType's five-tap LCD filters (`FT_LCD_FILTER_DEFAULT`, `_LIGHT`), in
/// 256ths: the weights of the subpixels two before to two after.
const LCD_FIR_DEFAULT: [u32; 5] = [0x08, 0x4D, 0x56, 0x4D, 0x08];
const LCD_FIR_LIGHT: [u32; 5] = [0x00, 0x55, 0x56, 0x55, 0x00];

/// The subpixel mask of a glyph rendered at three times the resolution
/// across the subpixels (`image`, swash coverage, its placement in subpixels
/// along that axis): FreeType's LCD filter for `mode.filter`, then each run
/// of three subpixels grouped into a pixel, in the panel's order. The
/// five-tap filters spread coverage two subpixels each way, so the mask is
/// up to a pixel wider on each side (taller, for a vertical panel) than the
/// grey one. `None` when nothing is inked.
///
/// The arithmetic is FreeType's (`ft_lcd_filter_fir`: weights summing to 256,
/// shifted down and clamped), so the masks match FreeType's
/// `FT_RENDER_MODE_LCD` output for the same coverage. `lcdlegacy` is
/// lcddefault, as in current FreeType, which has no legacy filter.
pub(super) fn lcd_mask(image: &swash::scale::image::Image, mode: LcdMode) -> Option<GlyphMask> {
    let vertical = matches!(mode.order, SubpixelOrder::VRgb | SubpixelOrder::VBgr);
    let flip = matches!(mode.order, SubpixelOrder::Bgr | SubpixelOrder::VBgr);
    let (w, h) = (image.placement.width as i32, image.placement.height as i32);
    let raw = &image.data;
    // Along the subpixel axis: the image's first subpixel and its length,
    // and the other axis's length. Vertically, the subpixel axis runs down
    // from the image's top, which is `top` subrows above the baseline.
    let (s0, n, across) = if vertical {
        (-image.placement.top, h, w)
    } else {
        (image.placement.left, w, h)
    };
    let pad = match mode.filter {
        LcdFilter::Default | LcdFilter::Light | LcdFilter::Legacy => 2,
        LcdFilter::None => 0,
    };
    let p0 = (s0 - pad).div_euclid(3);
    let p1 = (s0 + n + pad + 2).div_euclid(3);
    let len = (p1 - p0) as usize;
    let sample = |a: i32, s: i32| -> u32 {
        let j = s - s0;
        if j < 0 || j >= n {
            return 0;
        }
        let i = if vertical { j * w + a } else { a * w + j };
        raw[i as usize] as u32
    };
    let mut lines = vec![[0u8; 3]; len * across as usize];
    let mut any = false;
    for a in 0..across {
        for k in 0..len {
            let p = p0 + k as i32;
            let mut v = [0u32; 3];
            match mode.filter {
                // fontconfig's `lcdlegacy` is lcddefault, as in current
                // FreeType (2.14's `FT_Library_SetLcdFilter(LEGACY)` is
                // `Invalid_Argument`).
                LcdFilter::Default | LcdFilter::Light | LcdFilter::Legacy => {
                    let fir = if mode.filter == LcdFilter::Light {
                        &LCD_FIR_LIGHT
                    } else {
                        &LCD_FIR_DEFAULT
                    };
                    for (c, out) in v.iter_mut().enumerate() {
                        let s = 3 * p + c as i32;
                        let sum: u32 = (0..5).map(|t| fir[t] * sample(a, s + t as i32 - 2)).sum();
                        *out = (sum >> 8).min(255);
                    }
                }
                LcdFilter::None => {
                    for (c, out) in v.iter_mut().enumerate() {
                        *out = sample(a, 3 * p + c as i32);
                    }
                }
            }
            let mut rgb = [v[0] as u8, v[1] as u8, v[2] as u8];
            if flip {
                rgb.swap(0, 2);
            }
            any |= rgb != [0, 0, 0];
            lines[a as usize * len + k] = rgb;
        }
    }
    if !any {
        return None;
    }
    // Lay the lines out as rows of pixels.
    let (width, height, left, top) = if vertical {
        (w as u32, len as u32, image.placement.left, -p0)
    } else {
        (len as u32, h as u32, p0, image.placement.top)
    };
    let mut data = Vec::with_capacity(lines.len() * 3);
    for y in 0..height as usize {
        for x in 0..width as usize {
            let px = if vertical {
                lines[x * len + y]
            } else {
                lines[y * len + x]
            };
            data.extend_from_slice(&px);
        }
    }
    Some(GlyphMask {
        left,
        top,
        width,
        height,
        kind: MaskKind::Subpixel,
        data,
        gpu: None,
    })
}

/// What rasterising one glyph gave.
pub(super) enum Raster {
    Mask(GlyphMask),
    /// An image with no pixels: the glyph is empty (a space).
    Empty,
    /// No image at all: swash could not render the glyph, or a COLR glyph is
    /// past the COLR painter's limits ([`colr_glyph`]).
    Failed,
}

impl From<Option<swash::scale::image::Image>> for Raster {
    fn from(image: Option<swash::scale::image::Image>) -> Self {
        match image {
            None => Raster::Failed,
            Some(image) => to_mask(image).map_or(Raster::Empty, Raster::Mask),
        }
    }
}

fn to_mask(image: swash::scale::image::Image) -> Option<GlyphMask> {
    if image.placement.width == 0 || image.placement.height == 0 {
        return None;
    }
    let (kind, data) = match image.content {
        swash::scale::image::Content::Mask => (MaskKind::Coverage, image.data),
        swash::scale::image::Content::Color => (
            MaskKind::Color {
                premultiplied: false,
            },
            image.data,
        ),
        swash::scale::image::Content::SubpixelMask => (
            MaskKind::Coverage,
            image
                .data
                .chunks(4)
                .map(|px| px.get(3).copied().unwrap_or(0))
                .collect(),
        ),
    };
    Some(GlyphMask {
        left: image.placement.left,
        top: image.placement.top,
        width: image.placement.width,
        height: image.placement.height,
        kind,
        data,
        gpu: None,
    })
}
