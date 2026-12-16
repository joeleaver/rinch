//! Decoding an SVG file into a [`VectorImage`]: its natural size, the usvg
//! tree, and the tally of what drawing it costs.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use resvg::usvg;

use super::bytes::{guarded, prescan};
use super::cache::USVG_PARSES;
use super::{
    FilterWork, MAX_DEPTH, MAX_ENTITY_EXPANSION, MAX_NODES, NaturalSize, VectorImage,
    gradient_factor,
};

/// A length on the root `<svg>` as Chrome 156 reads it for an image's
/// natural size: an absolute length in CSS pixels (`em` against the default
/// 16px font), a negative one 0; a percentage, `ex` or anything unparsable
/// is no natural size.
fn natural_length(value: Option<&str>) -> Option<f32> {
    use svgtypes::LengthUnit as U;
    let l: svgtypes::Length = value?.trim().parse().ok()?;
    let px = match l.unit {
        U::None | U::Px => l.number,
        U::In => l.number * 96.0,
        U::Cm => l.number * 96.0 / 2.54,
        U::Mm => l.number * 96.0 / 25.4,
        U::Pt => l.number * 96.0 / 72.0,
        U::Pc => l.number * 16.0,
        U::Em => l.number * 16.0,
        U::Ex | U::Percent => return None,
    } as f32;
    px.is_finite().then_some(px.max(0.0))
}

/// Parse an SVG file. Fails on bytes that are not UTF-8 or not a well-formed
/// SVG document, whose size cannot be resolved, or that pass a limit of the
/// module doc ([`prescan`], `svg_sanitize`); and if usvg panics.
pub fn decode_svg(bytes: &[u8]) -> Result<VectorImage, String> {
    guarded("SVG parsing", || decode_svg_unguarded(bytes))
}

fn decode_svg_unguarded(bytes: &[u8]) -> Result<VectorImage, String> {
    let text = std::str::from_utf8(bytes).map_err(|e| format!("SVG is not UTF-8: {e}"))?;
    prescan(bytes)?;
    let doc = usvg::roxmltree::Document::parse_with_options(
        text,
        usvg::roxmltree::ParsingOptions {
            allow_dtd: true,
            ..Default::default()
        },
    )
    .map_err(|e| format!("Failed to parse SVG: {e}"))?;
    let root = doc.root_element();
    if root.tag_name().name() != "svg" {
        return Err("Failed to parse SVG: the root element is not <svg>".into());
    }
    // What roxmltree actually expanded: the text and attribute values it
    // holds, which entities can only have grown, bounded by the file plus
    // the entity allowance (a check of the prescan by roxmltree's own
    // reading of the DTD).
    let held: usize = doc
        .descendants()
        .map(|n| {
            if n.is_text() {
                n.text().map_or(0, str::len)
            } else {
                n.attributes().map(|a| a.value().len()).sum::<usize>()
            }
        })
        .sum();
    if held > bytes.len() + MAX_ENTITY_EXPANSION {
        return Err(format!(
            "SVG refused: its entities expand past {MAX_ENTITY_EXPANSION} bytes"
        ));
    }
    let view_box = root
        .attribute("viewBox")
        .and_then(|v| v.parse::<svgtypes::ViewBox>().ok())
        .filter(|vb| vb.w > 0.0 && vb.h > 0.0 && (vb.w / vb.h).is_finite())
        .map(|vb| {
            let aspect = root
                .attribute("preserveAspectRatio")
                .and_then(|a| a.parse().ok())
                .unwrap_or_default();
            (vb, aspect)
        });
    let width = natural_length(root.attribute("width"));
    let height = natural_length(root.attribute("height"));
    // Both attributes' ratio first, the viewBox's after, as for an `<svg>`
    // element (`replaced::svg_context`).
    let ratio = match (width, height) {
        (Some(w), Some(h)) if w > 0.0 && h > 0.0 => Some(w / h),
        _ => view_box.map(|(vb, _)| (vb.w / vb.h) as f32),
    };
    // What usvg reads: not the file, but the document rebuilt from it within
    // the profile (`svg_sanitize`), so the checks and usvg read one document.
    let sanitized = crate::svg_sanitize::sanitize(&doc)?;
    drop(doc);
    let text = sanitized.as_str();

    let options = usvg::Options {
        resources_dir: None,
        // The viewport of a file with neither a size nor a viewBox: CSS's
        // default object size, which Chrome draws it at.
        default_size: usvg::Size::from_wh(300.0, 150.0).expect("a valid size"),
        // Nothing outside the file is read: an `<image>` draws nothing.
        image_href_resolver: usvg::ImageHrefResolver {
            resolve_data: Box::new(|_, _, _| None),
            resolve_string: Box::new(|_, _| None),
        },
        ..usvg::Options::default()
    };
    USVG_PARSES.with(|n| n.set(n.get() + 1));
    let tree =
        usvg::Tree::from_str(text, &options).map_err(|e| format!("Failed to parse SVG: {e}"))?;
    // What usvg built, measured: its element count (it expands a marker per
    // vertex, which the estimate above only approximates) and the area its
    // fills and layers cover.
    let size = tree.size();
    let canvas = (f64::from(size.width()), f64::from(size.height()));
    let mut tally = Tally {
        nodes: 0,
        area: 0.0,
        canvas,
        dashes: 0.0,
        filters: Vec::new(),
        max_layer: 0.0,
        max_tile: 0.0,
    };
    tally.group(tree.root(), 0)?;
    Ok(VectorImage {
        tree,
        view_box,
        natural: NaturalSize {
            width,
            height,
            ratio,
        },
        work_per_pixel: tally.area / (canvas.0 * canvas.1),
        elements: tally.nodes,
        dashes: tally.dashes,
        canvas,
        filters: tally.filters,
        max_layer: tally.max_layer,
        max_tile: tally.max_tile,
        id: {
            static NEXT: AtomicU64 = AtomicU64::new(1);
            NEXT.fetch_add(1, Ordering::Relaxed)
        },
        made: AtomicU64::new(0),
        warned: AtomicBool::new(false),
        broken: AtomicBool::new(false),
    })
}

/// The usvg tree's element count and the area (in its own units, clipped to
/// its canvas) of every path and every isolated layer resvg paints, clip,
/// mask and pattern contents included as often as they are used.
struct Tally {
    nodes: u64,
    area: f64,
    canvas: (f64, f64),
    dashes: f64,
    filters: Vec<FilterWork>,
    max_layer: f64,
    max_tile: f64,
}

/// What each primitive the profile allows costs per pixel of its region, in
/// the work budget's unit (about 2 ns; measured with `filter_cost_probe`,
/// release, 400x400): a box blur (any deviation of 2 or more) 40, an IIR
/// blur (both deviations under 2) 180, a drop shadow 60 (200 over an IIR
/// blur), the rest 20 (colour matrix, offset, flood, composite, blend and
/// merge measured at 8 to 11).
fn filter_cost(kind: &usvg::filter::Kind) -> f64 {
    use usvg::filter::Kind as K;
    let small = |x: f32, y: f32| x < 2.0 && y < 2.0;
    match kind {
        K::GaussianBlur(b) => {
            if small(b.std_dev_x().get(), b.std_dev_y().get()) {
                180.0
            } else {
                40.0
            }
        }
        K::DropShadow(d) => {
            if small(d.std_dev_x().get(), d.std_dev_y().get()) {
                200.0
            } else {
                60.0
            }
        }
        _ => 20.0,
    }
}

impl Tally {
    /// The area of `r` clamped to resvg's largest filter region (the
    /// canvas, and twice it beyond each edge).
    fn clamped_area(&self, r: usvg::Rect) -> f64 {
        let (w, h) = self.canvas;
        let x = (f64::from(r.right()).min(3.0 * w) - f64::from(r.left()).max(-2.0 * w)).max(0.0);
        let y = (f64::from(r.bottom()).min(3.0 * h) - f64::from(r.top()).max(-2.0 * h)).max(0.0);
        x * y
    }

    /// The area of `r` clipped to the canvas.
    fn clipped(&self, r: usvg::Rect) -> f64 {
        let w = (f64::from(r.right()).min(self.canvas.0) - f64::from(r.left()).max(0.0)).max(0.0);
        let h = (f64::from(r.bottom()).min(self.canvas.1) - f64::from(r.top()).max(0.0)).max(0.0);
        w * h
    }

    fn rect(&mut self, r: usvg::Rect) {
        self.area += self.clipped(r);
    }

    /// A gradient paint's cost beyond a solid one's, per pixel.
    fn gradient_extra(paint: &usvg::Paint) -> f64 {
        match paint {
            usvg::Paint::LinearGradient(g) => gradient_factor(false, g.stops().len()) - 1.0,
            usvg::Paint::RadialGradient(g) => gradient_factor(true, g.stops().len()) - 1.0,
            _ => 0.0,
        }
    }

    fn node(&mut self, node: &usvg::Node, depth: usize) -> Result<(), String> {
        self.nodes += 1;
        if self.nodes > MAX_NODES {
            return Err(format!(
                "SVG refused: usvg built more than {MAX_NODES} elements"
            ));
        }
        if depth > 2 * MAX_DEPTH {
            return Err(format!(
                "SVG refused: nested more than {MAX_DEPTH} deep once its references are expanded"
            ));
        }
        let mut result = Ok(());
        node.subroots(|g| {
            if result.is_ok() {
                result = self.group(g, depth + 1);
            }
        });
        result?;
        match node {
            usvg::Node::Group(g) => {
                if g.should_isolate() {
                    let layer = g.abs_layer_bounding_box().to_rect();
                    self.rect(layer);
                    let area = self.clamped_area(layer);
                    self.max_layer = self.max_layer.max(area);
                    for filter in g.filters() {
                        for primitive in filter.primitives() {
                            let kind = primitive.kind();
                            if let usvg::filter::Kind::Image(image) = kind {
                                self.group(image.root(), depth + 1)?;
                            }
                            self.filters.push(FilterWork {
                                area,
                                per_pixel: filter_cost(kind),
                            });
                        }
                    }
                }
                self.group(g, depth + 1)
            }
            usvg::Node::Path(p) => {
                self.rect(p.abs_stroke_bounding_box());
                // A gradient costs more per pixel than a solid colour, and
                // more the more stops it has (review of #2125, round 5).
                if let Some(f) = p.fill() {
                    self.area +=
                        self.clipped(p.abs_bounding_box()) * Self::gradient_extra(f.paint());
                }
                if let Some(s) = p.stroke() {
                    self.area +=
                        self.clipped(p.abs_stroke_bounding_box()) * Self::gradient_extra(s.paint());
                }
                // A pattern's tile is rendered once at its own device size.
                let paints = [p.fill().map(|f| f.paint()), p.stroke().map(|s| s.paint())];
                for paint in paints.into_iter().flatten() {
                    if let usvg::Paint::Pattern(pattern) = paint {
                        let t = p.abs_transform().pre_concat(pattern.transform());
                        let det = f64::from((t.sx * t.sy - t.kx * t.ky).abs());
                        let r = pattern.rect();
                        let tile = f64::from(r.width()) * f64::from(r.height()) * det;
                        self.max_tile = self.max_tile.max(tile);
                    }
                }
                if let Some(dashes) = p.stroke().and_then(|s| s.dasharray()) {
                    let period: f64 = dashes.iter().map(|d| f64::from(*d)).sum();
                    let points = p.data().points();
                    let length: f64 = points
                        .windows(2)
                        .map(|w| f64::from((w[1].x - w[0].x).hypot(w[1].y - w[0].y)))
                        .sum();
                    if period > 0.0 {
                        self.dashes += (length / period * dashes.len() as f64).min(1_000_000.0);
                    }
                }
                Ok(())
            }
            usvg::Node::Image(i) => {
                self.rect(i.abs_bounding_box());
                Ok(())
            }
            usvg::Node::Text(_) => Ok(()),
        }
    }

    fn group(&mut self, g: &usvg::Group, depth: usize) -> Result<(), String> {
        for child in g.children() {
            self.node(child, depth)?;
        }
        Ok(())
    }
}
