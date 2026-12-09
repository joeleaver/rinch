//! Painting a layer as one repeating pattern (#1753): what the pattern
//! samples, a url tile's texels or a rasterised tile.

use super::*;

/// The largest tile, in device pixels, the pattern path rasterises. A larger
/// one (a 2000px image tiled at its natural size on a 3x display) is drawn
/// tile by tile instead: there are few of them.
#[cfg(feature = "software-renderer")]
pub(super) const MAX_PATTERN_TILE_PX: f64 = 4.0 * 1024.0 * 1024.0;

/// Paint the layer as one repeating pattern (steps 2 of the module doc):
/// the shape-space area the pattern was filled over (the box, or the strip
/// an axis that does not repeat clips it to, #2769). `None` when it declined
/// — a tile too large to rasterise, or a gradient in a build without the
/// software painter — and nothing was drawn.
#[allow(clippy::too_many_arguments)]
pub(super) fn fill_as_pattern(
    painter: &mut dyn Painter,
    tree: &NodeTree,
    image: &BackgroundValue,
    scale: f64,
    fill: Fill,
    transform: Affine,
    layer: &LayerGeometry,
    rect: Rect,
    shape: &PaintShape,
    snap: DeviceSnap,
    sampling: ImageSampling,
) -> Option<Rect> {
    let m = transform.as_coeffs();
    let (tw, th) = layer.size;
    // The device size of one tile.
    let dw = tw * m[0].hypot(m[1]);
    let dh = th * m[2].hypot(m[3]);
    if !(dw > 0.0 && dh > 0.0) {
        return None;
    }
    // An axis that does not repeat gets one clamped texel on each side of
    // the tile (#1753): the pattern wraps, so without it the bilinear sample
    // at the strip's edge would blend the tile's far edge in, where Chrome
    // clamps to the image.
    let pad = (!layer.repeats_x, !layer.repeats_y);
    // Tile (0, 0) at the positioned tile's origin, its pixels scaled to the
    // tile's shape-space size. The origin keeps its fraction on an axis that
    // repeats (#1151): the pattern has no tile edges to seam, and bilinear
    // sampling blends the edge pixel as Chrome does. On an axis that does not
    // repeat it is rounded to a device pixel, as Chrome rounds it.
    let origin = (
        snap.x_unless(layer.origin.0, layer.repeats_x),
        snap.y_unless(layer.origin.1, layer.repeats_y),
    );
    // A tile of whole device pixels whose grid is the device's: every device
    // pixel samples the image at one of the tile's own `dw x dh` points, so
    // the pattern repeats a raster of them exactly and is filled from it
    // nearest (#2528 review: sampling the image bilinearly at every pixel of
    // the fill cost 5x on a HiDPI software window).
    let whole = |v: f64| (v - v.round()).abs() < 1e-6;
    let on_grid = whole(dw) && whole(dh) && snap.on_grid(origin.0, origin.1);
    let source = pattern_source(
        tree,
        image,
        scale,
        (tw, th),
        (dw, dh),
        sampling,
        pad,
        on_grid,
    )?;
    // The tile's own texels, without the clamped border.
    let (px, py) = (u32::from(pad.0), u32::from(pad.1));
    let (w, h) = (source.width - 2 * px, source.height - 2 * py);
    let exact = (dw - w as f64).abs() < 1e-6 && (dh - h as f64).abs() < 1e-6;
    let tile = RepeatTile {
        pixels: &source.pixels,
        width: source.width,
        height: source.height,
        transform: Affine::translate(origin)
            * Affine::scale_non_uniform(tw / w as f64, th / h as f64)
            * Affine::translate((-f64::from(px), -f64::from(py))),
        // `image-rendering: pixelated`/`crisp-edges` (#2098) samples
        // nearest wherever the tile lands, as Chrome does.
        smooth: !(exact && snap.on_grid(origin.0, origin.1)) && sampling == ImageSampling::Auto,
        premultiplied: source.premultiplied,
    };
    // An axis that does not repeat: the pattern is clipped to the strip
    // the one tile occupies on it.
    let strip = if layer.repeats_x && layer.repeats_y {
        None
    } else {
        let (x0, x1) = if layer.repeats_x {
            (rect.x0, rect.x1)
        } else {
            (origin.0, snap.x(layer.origin.0 + tw))
        };
        let (y0, y1) = if layer.repeats_y {
            (rect.y0, rect.y1)
        } else {
            (origin.1, snap.y(layer.origin.1 + th))
        };
        Some(Rect::new(x0, y0, x1, y1))
    };
    if let Some(strip) = strip {
        painter.push_clip(Fill::NonZero, transform, &PaintShape::Rect(strip));
    }
    painter.fill_repeating(fill, transform, &tile, shape);
    if strip.is_some() {
        painter.pop_layer();
    }
    Some(strip.map_or(rect, |s| s.intersect(rect)))
}

/// The pixels of one pattern tile and their grid size, a clamped border
/// included.
pub(super) struct PatternSource {
    pixels: Blob<u8>,
    width: u32,
    height: u32,
    premultiplied: bool,
}

/// RGBA8 `pixels` (`w` x `h`) with one texel added on each side of every
/// axis `pad` names, a copy of the edge texel beside it (#1753): the clamp
/// an axis that does not repeat samples with, inside a pattern that wraps.
pub(super) fn pad_edges(pixels: &[u8], w: u32, h: u32, pad: (bool, bool)) -> Vec<u8> {
    let (px, py) = (u32::from(pad.0), u32::from(pad.1));
    let (pw, ph) = (w + 2 * px, h + 2 * py);
    let mut out = Vec::with_capacity(pw as usize * ph as usize * 4);
    for y in 0..ph {
        let sy = y.saturating_sub(py).min(h - 1) as usize;
        let row = &pixels[sy * w as usize * 4..(sy + 1) * w as usize * 4];
        if px == 1 {
            out.extend_from_slice(&row[..4]);
        }
        out.extend_from_slice(row);
        if px == 1 {
            out.extend_from_slice(&row[row.len() - 4..]);
        }
    }
    out
}

/// What a raster `url()` tile's pattern samples (#1753): the image itself,
/// or, drawn below half its size, its mipmap level (#2456, #2534,
/// [`crate::image_minify`]), so the pattern takes one bilinear sample of it
/// per device pixel, as Chrome does. `(dw, dh)` is the tile's device size.
/// `None` for a vector image, which is rasterised at the tile's size, and
/// for an empty one.
pub(super) fn image_tile_texels<'t>(
    tree: &'t NodeTree,
    image: &BackgroundValue,
    (dw, dh): (f64, f64),
    sampling: ImageSampling,
) -> Option<ImageTexels<'t>> {
    let BackgroundValue::Image { url } = image else {
        return None;
    };
    let decoded = tree.image_cache.get(url)?;
    if decoded.vector().is_some() || decoded.width == 0 || decoded.height == 0 {
        return None;
    }
    let to_device = Affine::scale_non_uniform(
        dw / f64::from(decoded.width),
        dh / f64::from(decoded.height),
    );
    // The size the tile draws the file at, which the cache keeps the
    // picture at (#3234).
    let (fw, fh) = decoded.file_size();
    tree.image_cache.note_draw(
        url,
        decoded,
        Affine::scale_non_uniform(dw / f64::from(fw), dh / f64::from(fh)),
        sampling,
    );
    let small = match sampling {
        ImageSampling::Auto => crate::image_minify::minified(decoded, to_device),
        _ => None,
    };
    Some(ImageTexels { decoded, small })
}

/// [`image_tile_texels`]' answer: the decoded image and, when minified, the
/// copy drawn in its place.
pub(super) struct ImageTexels<'a> {
    decoded: &'a crate::image_cache::DecodedImage,
    small: Option<std::sync::Arc<crate::image_cache::DecodedImage>>,
}

impl ImageTexels<'_> {
    fn image(&self) -> &crate::image_cache::DecodedImage {
        self.small.as_deref().unwrap_or(self.decoded)
    }
}

/// One tile's pixels, cached by what determines them, with a clamped texel
/// on each side of the axes `pad` names. A raster `url()` image is its own
/// pixels ([`image_tile_texels`]), sampled bilinearly by the fill; but a tile
/// `on_grid` (whole device pixels, placed on the device grid) is the raster
/// of those samples at its device size, filled nearest: the same pixels, at
/// a nearest fill's cost. Anything else is rasterised at the device size
/// `(dw, dh)` it covers. `None` for a tile too large to rasterise.
#[cfg(feature = "software-renderer")]
#[allow(clippy::too_many_arguments)]
pub(super) fn pattern_source(
    tree: &NodeTree,
    image: &BackgroundValue,
    scale: f64,
    (tw, th): (f64, f64),
    (dw, dh): (f64, f64),
    sampling: ImageSampling,
    pad: (bool, bool),
    on_grid: bool,
) -> Option<PatternSource> {
    use crate::paint::skia_painter::TinySkiaPainter;
    let (px, py) = (u32::from(pad.0), u32::from(pad.1));
    // A drawn-from-the-full-image fallback because the frame's minify budget
    // was spent (#2456) is used this once, not kept: the repaint the budget
    // asks for makes it again, filtered.
    let refused = crate::image_minify::refusals();
    let texels = image_tile_texels(tree, image, (dw, dh), sampling);
    // A url tile on the device grid is rasterised at its device size from
    // the image's bilinear pattern (`on_grid`, see `fill_as_pattern`).
    let sampled = texels.as_ref().filter(|_| !on_grid);
    let (w, h) = match sampled {
        Some(t) => (t.image().width, t.image().height),
        None => {
            let w = (dw - 1e-6).ceil().max(1.0);
            let h = (dh - 1e-6).ceil().max(1.0);
            if w * h > MAX_PATTERN_TILE_PX {
                return None;
            }
            (w as u32, h as u32)
        }
    };
    if f64::from(w + 2 * px) * f64::from(h + 2 * py) > MAX_PATTERN_TILE_PX {
        return None;
    }
    let key = {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        match (&texels, sampled) {
            // The image (or its copy) decides the pixels, whatever size
            // the tile is drawn at.
            (_, Some(t)) => {
                4u8.hash(&mut hasher);
                t.image().id().hash(&mut hasher);
            }
            // Its raster at the device size `(w, h)` (in the key).
            (Some(t), None) => {
                6u8.hash(&mut hasher);
                t.image().id().hash(&mut hasher);
                (sampling == ImageSampling::Auto).hash(&mut hasher);
            }
            (None, None) => {
                image_key(tree, image).hash(&mut hasher);
                // The tile's own size is part of what decides its pixels: a
                // gradient's length stops are absolute in it, so a 40px tile
                // and a 20px one under `scale(2)` rasterise at one size and
                // differ (#1798 review).
                tw.to_bits().hash(&mut hasher);
                th.to_bits().hash(&mut hasher);
                // The raster is drawn with the layer's sampling (#2098).
                // tiny-skia draws an image nearest under either today, so
                // the pixels agree, but the key keeps them apart should
                // `Auto` ever filter; an `auto` layer's key is what it was
                // before.
                if sampling == ImageSampling::Nearest {
                    1u8.hash(&mut hasher);
                }
            }
        }
        if pad != (false, false) {
            (5u8, pad).hash(&mut hasher);
        }
        (hasher.finish(), w + 2 * px, h + 2 * py)
    };
    let cached = tree.damage.background_tiles.borrow_mut().get(&key);
    let pixels = match cached {
        Some(blob) => {
            tree.perf.bump(Counter::BackgroundTileCacheHits);
            blob
        }
        None => {
            tree.perf.bump(Counter::BackgroundTileRasters);
            let raster;
            let premultiplied: &[u8] = match (&texels, sampled) {
                (_, Some(t)) => t.image().premultiplied(),
                // One period of the image's repeating pattern, exactly what
                // the fill would sample at these device pixels. An axis that
                // does not repeat clamps inside the raster as in the fill.
                (Some(t), None) => {
                    let img = t.image();
                    let (ix, iy) = (u32::from(pad.0), u32::from(pad.1));
                    let texels = if pad == (false, false) {
                        img.premultiplied().to_vec()
                    } else {
                        pad_edges(img.premultiplied(), img.width, img.height, pad)
                    };
                    let texels = Blob::from(texels);
                    let mut painter = TinySkiaPainter::new(w, h);
                    painter.fill_repeating(
                        Fill::NonZero,
                        Affine::IDENTITY,
                        &RepeatTile {
                            pixels: &texels,
                            width: img.width + 2 * ix,
                            height: img.height + 2 * iy,
                            transform: Affine::scale_non_uniform(
                                f64::from(w) / f64::from(img.width),
                                f64::from(h) / f64::from(img.height),
                            ) * Affine::translate((-f64::from(ix), -f64::from(iy))),
                            smooth: sampling == ImageSampling::Auto,
                            premultiplied: true,
                        },
                        &PaintShape::Rect(Rect::new(0.0, 0.0, f64::from(w), f64::from(h))),
                    );
                    raster = painter;
                    raster.pixels()
                }
                (None, None) => {
                    let mut painter = TinySkiaPainter::new(w, h);
                    let unit = Rect::new(0.0, 0.0, tw, th);
                    draw_tile(
                        &mut painter,
                        tree,
                        image,
                        scale,
                        Fill::NonZero,
                        Affine::scale_non_uniform(f64::from(w) / tw, f64::from(h) / th),
                        unit,
                        &PaintShape::Rect(unit),
                        sampling,
                    );
                    raster = painter;
                    raster.pixels()
                }
            };
            let blob = Blob::from(if pad == (false, false) {
                premultiplied.to_vec()
            } else {
                pad_edges(premultiplied, w, h, pad)
            });
            if crate::image_minify::refusals() == refused {
                tree.damage
                    .background_tiles
                    .borrow_mut()
                    .insert(key, blob.clone());
            }
            blob
        }
    };
    Some(PatternSource {
        pixels,
        width: w + 2 * px,
        height: h + 2 * py,
        premultiplied: true,
    })
}

/// Without the software painter there is nothing to rasterise a gradient
/// tile with, so a gradient goes tile by tile; a `url()` image needs no
/// raster: its decoded pixels (or their minified copy) are the tile, scaled
/// to the tile's size by the pattern's transform and sampled by the painter
/// (#1158, #1753). Straight alpha, as `draw_image` hands Vello an image: the
/// image's own shared blob when nothing is padded, or a padded copy per
/// paint.
#[cfg(not(feature = "software-renderer"))]
#[allow(clippy::too_many_arguments)]
pub(super) fn pattern_source(
    tree: &NodeTree,
    image: &BackgroundValue,
    _scale: f64,
    _tile: (f64, f64),
    device: (f64, f64),
    sampling: ImageSampling,
    pad: (bool, bool),
    _on_grid: bool,
) -> Option<PatternSource> {
    let BackgroundValue::Image { url } = image else {
        return None;
    };
    let decoded = tree.image_cache.get(url)?;
    let (px, py) = (u32::from(pad.0), u32::from(pad.1));
    // An SVG file (#2111) is rasterised at the whole device pixels the tile
    // covers (the pattern's transform scales the raster to the tile), its
    // drawing stretched by under a pixel to fill them.
    if let Some(vector) = decoded.vector() {
        let raster = vector.raster(device.0.ceil(), device.1.ceil())?;
        let image = &raster.image;
        return Some(PatternSource {
            pixels: if pad == (false, false) {
                image.blob()
            } else {
                Blob::from(pad_edges(&image.data, image.width, image.height, pad))
            },
            width: image.width + 2 * px,
            height: image.height + 2 * py,
            premultiplied: false,
        });
    }
    let texels = image_tile_texels(tree, image, device, sampling)?;
    let image = texels.image();
    Some(PatternSource {
        pixels: if pad == (false, false) {
            image.blob()
        } else {
            Blob::from(pad_edges(&image.data, image.width, image.height, pad))
        },
        width: image.width + 2 * px,
        height: image.height + 2 * py,
        premultiplied: false,
    })
}
