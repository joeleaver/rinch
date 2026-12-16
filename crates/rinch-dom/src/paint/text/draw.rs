//! [`draw_text`]: a layout's glyphs and straight decorations, and the glyph runs
//! it fills and strokes.

use peniko::kurbo::{Affine, Rect, Stroke};
use peniko::{Brush, Fill};

use super::cull::{TEXT_LINES_CULLED, farthest_relative_move, line_ink_reaches};
use super::live_colours::{LiveColours, Recolour, per_glyph};
use super::mask::TextMask;
use super::paint_text::PaintText;
use super::passes::{TextPass, decoration_rows};
use crate::computed_style::TextPaintValue;
use crate::paint::painter::{GlyphSynthesis, PaintGlyph, Painter};

/// Draw `layout`'s glyphs and its straight decorations (underline,
/// line-through) through `transform`, which already carries the text's
/// origin. `glyph_brush` overrides the layout's brush for the glyphs and
/// `decoration_brush` for the decorations; `None` keeps each one's own.
/// `valign` is [`render_text`](super::paint_text::render_text)'s.
///
/// [`render_text`](super::paint_text::render_text) and every `text-shadow` pass
/// draw through this one function, so a shadow is the main pass's glyphs
/// **and** decorations (#981), segment for segment — a hidden stretch that
/// draws no underline casts no underline shadow either (#829), and a shifted
/// stretch casts its shadow at the shifted position.
///
/// `live` recolours the text whose element no longer computes the colour it
/// was shaped in (#679), where `glyph_brush` does not override every glyph
/// anyway. A glyph run is then drawn as one stretch per colour: text that
/// differs only in a colour written since the build shares a run.
#[allow(clippy::too_many_arguments)]
pub(in crate::paint) fn draw_text(
    painter: &mut dyn Painter,
    text: &PaintText<'_>,
    transform: Affine,
    scale: f64,
    mask: Option<&TextMask>,
    glyph_brush: Option<&Brush>,
    decoration_brush: Option<&Brush>,
    valign: Option<&crate::node::InlineLayout>,
    live: Option<&LiveColours>,
    pass: TextPass,
) {
    let sf = scale as f32;
    let live = live.filter(|_| glyph_brush.is_none());
    // What a line's ink must reach to be drawn (#2314), and how far a
    // relative inline element can move a glyph off its line.
    let cull = crate::paint::text_line_cull_rect();
    let moved_by = valign.map_or((0.0, 0.0), |v| farthest_relative_move(&v.relative_spans));
    // A `-webkit-text-stroke` reaches past the outlines too (#2719): a
    // shadow pass draws none.
    let moved_by = match text.effects.as_ref().filter(|_| pass != TextPass::Shadow) {
        Some(e) => {
            let reach = e.stroke_reach();
            (moved_by.0 + reach, moved_by.1 + reach)
        }
        None => moved_by,
    };
    // The stretch buffers below, lent by the thread's pools for this text
    // and given back after it (#3316): a buffer per run was an allocation
    // per run per paint.
    let mut segments = super::reuse::take(&super::reuse::STRETCH_SEGMENTS);
    let mut glyphs = super::reuse::take(&super::reuse::STRETCH_GLYPHS);
    text.for_each_line(mask, |line| {
        // A line moved off the layout's place for it (#3800): its glyphs,
        // decorations and cull all move with it.
        let dy = text.line_dy(line.index);
        let transform = if dy == 0.0 {
            transform
        } else {
            transform * Affine::translate((0.0, dy * scale))
        };
        if let Some(cull) = cull
            && !line_ink_reaches(line, transform, sf, moved_by, cull)
        {
            TEXT_LINES_CULLED.with(|c| c.set(c.get() + 1));
            return;
        }
        // Nothing moves a relative inline element in the overwhelming
        // majority of documents: no lookup then. A `vertical-align` is
        // parley's, in the glyph runs' baselines (#1357).
        let valign = valign.filter(|v| !v.relative_spans.is_empty());
        let weight_off = text.weight_synthesis_off.as_ref();
        // A shadow is cast by the fill alone, in the shadow's colour, as
        // Chrome casts it (#2719): no stroke, whatever the fill's alpha.
        let effects = text.effects.as_ref().filter(|_| pass != TextPass::Shadow);
        let bytes = (mask.is_some()
            || valign.is_some()
            || live.is_some()
            || weight_off.is_some()
            || effects.is_some())
        .then(|| line.glyph_bytes());
        for (glyph_run, run_glyphs, range) in line.glyph_runs_at() {
            let bytes = bytes.map_or(&[][..], |b| &b[range]);
            let recolours = live.and_then(|l| per_glyph(bytes, |b| l.at(b), Recolour::KEEP));
            // A relative inline element's offset (#1425, #2346), glyph by
            // glyph: offsets compose, and a span's boundary need not split a
            // glyph run, so a change of offset starts a new stretch below.
            let moves = valign
                .filter(|v| !v.relative_spans.is_empty())
                .and_then(|v| per_glyph(bytes, |b| v.relative_offset_at(b), (0.0, 0.0)));
            let flags = mask.and_then(|m| per_glyph(bytes, |b| m.hidden_at(b), false));
            // Each glyph's fill and outline (#2719): `None` where the whole
            // run is plain.
            let paints = effects.and_then(|e| per_glyph(bytes, |b| e.at(b), 0));
            // A glyph run past an ellipsis cut has no glyphs collected.
            if run_glyphs.is_empty() || flags.as_ref().is_some_and(|f| f.iter().all(|&h| h)) {
                continue;
            }
            let mut gx = glyph_run.offset() * sf;
            let gy = glyph_run.baseline() * sf;
            let run = glyph_run.run();
            let font = run.font();
            let font_size = run.font_size() * sf;
            // Faux bold and italic for a weight or style the family has no
            // face for (#2296): Chrome's emboldening, and Parley's skew.
            // Chrome folds the device scale factor into the font size before
            // Skia's interpolation (16px at 2x is a 32px stroke), so the
            // amount is taken at `font_size`, the run's size in the painter's
            // units; a CSS transform is not folded in and scales the stroke
            // with the text, through the painters.
            let synth = run.synthesis();
            // `font-synthesis-weight: none` (#2296), glyph by glyph: `None`
            // where the whole run is as Parley shaped it.
            let unbolds = weight_off
                .filter(|_| synth.embolden())
                .and_then(|w| per_glyph(bytes, |b| w.off_at(b), false));
            let synthesis = GlyphSynthesis {
                embolden: if synth.embolden() {
                    crate::paint::text_rasterization::synthetic_bold_px(font_size)
                } else {
                    0.0
                },
                skew: synth.skew().map_or(0.0, |angle| angle.to_radians().tan()),
            };
            let style = glyph_run.style();
            let brush = glyph_brush.unwrap_or(&style.brush);
            let run_metrics = run.font_metrics();
            // Underline, then line-through: `(offset, size, brush)` each.
            let decorations = [
                style.underline.as_ref().map(|d| {
                    (
                        d.offset.unwrap_or(run_metrics.underline_offset),
                        d.size.unwrap_or(run_metrics.underline_size),
                        &d.brush,
                    )
                }),
                style.strikethrough.as_ref().map(|d| {
                    (
                        d.offset.unwrap_or(run_metrics.strikethrough_offset),
                        d.size.unwrap_or(run_metrics.strikethrough_size),
                        &d.brush,
                    )
                }),
            ];
            // Draw one stretch of the run: its glyphs, then its share of the
            // decorations. `recolour` is the stretch's; a decoration takes
            // the new colour only where its own was the text's (the
            // underline, then the line-through). `(mx, my)` is the stretch's
            // relative offset, which its glyphs already carry and its
            // decorations take here.
            let mut draw =
                |glyphs: &[PaintGlyph],
                 segments: &[(f32, f32)],
                 (recolour, mark, (mx, my)): (Recolour, u16, (f32, f32))| {
                    let (unbold, paint) = (mark & 1 != 0, mark >> 1);
                    let recoloured = recolour.color.map(Brush::Solid);
                    let synthesis = if unbold {
                        GlyphSynthesis {
                            embolden: 0.0,
                            ..synthesis
                        }
                    } else {
                        synthesis
                    };
                    let coords: &[i16] = bytemuck::cast_slice(run.normalized_coords());
                    let fill_brush = recoloured.as_ref().unwrap_or(brush);
                    let style = effects
                        .map(|e| e.styles[paint as usize])
                        .filter(|p| !p.is_plain());
                    // The strokes drawn under the shadows, and nothing else.
                    if pass == TextPass::StrokesUnder {
                        if let Some(p) = style.filter(|p| p.stroke_first) {
                            draw_painted_glyphs(
                                painter,
                                PaintedRun {
                                    font,
                                    font_size,
                                    transform,
                                    synthesis,
                                    coords,
                                    glyphs,
                                    scale: sf,
                                },
                                &p,
                                Pass::Main(fill_brush),
                                Parts::STROKE,
                            );
                        }
                        return;
                    }
                    match style {
                        None => painter.draw_glyphs(
                            font, font_size, transform, synthesis, fill_brush, true, coords, glyphs,
                        ),
                        Some(p) => draw_painted_glyphs(
                            painter,
                            PaintedRun {
                                font,
                                font_size,
                                transform,
                                synthesis,
                                coords,
                                glyphs,
                                scale: sf,
                            },
                            &p,
                            // A clip mask draws the whole stroked glyph in
                            // its own colour.
                            if pass == TextPass::Mask {
                                Pass::Silhouette(fill_brush)
                            } else {
                                Pass::Main(fill_brush)
                            },
                            Parts {
                                fill: true,
                                // Drawn under the shadows already.
                                stroke: !(pass == TextPass::OverStrokes && p.stroke_first),
                            },
                        ),
                    }
                    let follows = [recolour.underline, recolour.strikethrough];
                    for ((offset, size, own_brush), follows) in decorations
                        .iter()
                        .zip(follows)
                        .filter_map(|(d, f)| d.map(|d| (d, f)))
                    {
                        let dec_brush = decoration_brush.unwrap_or(match &recoloured {
                            Some(now) if follows => now,
                            _ => own_brush,
                        });
                        let (top, bottom) = decoration_rows(
                            (gy + my * sf - offset * sf) as f64,
                            (size * sf) as f64,
                            transform,
                        );
                        for &(x0, x1) in segments {
                            let (x0, x1) = ((x0 + mx * sf) as f64, (x1 + mx * sf) as f64);
                            let rect = Rect::new(x0, top, x1, bottom);
                            painter.fill(Fill::NonZero, transform, dec_brush, &rect.into());
                        }
                    }
                };

            // The x extents of the shown stretches of this run, for the
            // decorations: the whole run when nothing in it is hidden.
            segments.clear();
            glyphs.clear();
            // Each glyph's `font-synthesis-weight: none` (bit 0) and its
            // fill and outline style (the bits above), merged so that a run
            // with neither, the common case, looks nothing up per glyph.
            let marks: Option<Vec<u16>> = match (&unbolds, &paints) {
                (None, None) => None,
                (u, p) => Some(
                    (0..run_glyphs.len())
                        .map(|i| {
                            u16::from(u.as_ref().is_some_and(|u| u[i]))
                                | (p.as_ref().map_or(0, |p| p[i]) << 1)
                        })
                        .collect(),
                ),
            };
            let mut stretch = (Recolour::KEEP, 0u16, (0.0, 0.0));
            for (i, glyph) in run_glyphs.iter().enumerate() {
                let start_x = gx;
                let moved = moves.as_ref().map_or((0.0, 0.0), |m| m[i]);
                let px = gx + glyph.x * sf + moved.0 * sf;
                let py = gy + glyph.y * sf + moved.1 * sf;
                gx += glyph.advance * sf;
                if flags
                    .as_ref()
                    .is_some_and(|f| f.get(i).copied().unwrap_or(true))
                {
                    continue;
                }
                let here = (
                    recolours.as_ref().map_or(Recolour::KEEP, |r| r[i]),
                    marks.as_ref().map_or(0, |m| m[i]),
                    moved,
                );
                if here != stretch {
                    if !glyphs.is_empty() {
                        draw(&glyphs, &segments, stretch);
                        glyphs.clear();
                        segments.clear();
                    }
                    stretch = here;
                }
                match segments.last_mut() {
                    Some(seg) if seg.1 == start_x => seg.1 = gx,
                    _ => segments.push((start_x, gx)),
                }
                glyphs.push(PaintGlyph {
                    id: glyph.id,
                    x: px,
                    y: py,
                });
            }
            draw(&glyphs, &segments, stretch);
        }
    });
    super::reuse::give(&super::reuse::STRETCH_SEGMENTS, segments);
    super::reuse::give(&super::reuse::STRETCH_GLYPHS, glyphs);
}

/// What [`draw_painted_glyphs`] draws of a stretch.
#[derive(Clone, Copy)]
struct Parts {
    fill: bool,
    stroke: bool,
}

impl Parts {
    const STROKE: Self = Self {
        fill: false,
        stroke: true,
    };
}

/// One stretch of a glyph run as [`draw_painted_glyphs`] draws it.
struct PaintedRun<'r> {
    font: &'r peniko::FontData,
    font_size: f32,
    transform: Affine,
    synthesis: GlyphSynthesis,
    coords: &'r [i16],
    glyphs: &'r [PaintGlyph],
    /// Device px per CSS px: the stroke's width is in CSS px.
    scale: f32,
}

/// Which pass over the text [`draw_painted_glyphs`] draws.
#[derive(Clone, Copy)]
enum Pass<'b> {
    /// The text itself, its fill in this brush unless the style fills it
    /// with another colour.
    Main(&'b Brush),
    /// A `text-shadow` copy or a `background-clip: text` mask: the fill and
    /// the stroke, both in this brush, whatever the fill's own alpha.
    Silhouette(&'b Brush),
}

/// Draw a stretch of glyphs filled and outlined as `paint` says (#2719):
/// the fill (`-webkit-text-fill-color`, or the pass's brush), then the
/// stroke centred on the glyphs' outlines over it. A stroke `paint-order`
/// puts under the fill is drawn by its own pass before this one
/// ([`TextPass::StrokesUnder`], `parts` then leaving it out here), so that
/// the text's shadows fall between the two as Chrome draws them. A
/// transparent fill draws no glyphs in the main pass. The stroke is the outline path
/// ([`crate::paint::text_outline`]) stroked by the painter, mitred (Skia's default
/// limit, 4) with butt caps, as Skia strokes text.
fn draw_painted_glyphs(
    painter: &mut dyn Painter,
    run: PaintedRun<'_>,
    paint: &TextPaintValue,
    pass: Pass<'_>,
    parts: Parts,
) {
    let fill_brush;
    let (fill, stroke) = match pass {
        Pass::Main(brush) => {
            fill_brush = paint.fill.map(Brush::Solid);
            let fill = fill_brush.as_ref().unwrap_or(brush);
            let visible = match fill {
                Brush::Solid(c) => c.components[3] > 0.0,
                _ => true,
            };
            (
                visible.then_some(fill),
                paint
                    .strokes()
                    .then(|| paint.stroke_color.map(Brush::Solid))
                    .flatten(),
            )
        }
        Pass::Silhouette(brush) => (
            Some(brush),
            (paint.stroke_width > 0.0).then(|| brush.clone()),
        ),
    };
    let fill = fill.filter(|_| parts.fill);
    let stroke = stroke.filter(|_| parts.stroke);
    let draw_fill = |painter: &mut dyn Painter| {
        if let Some(fill) = fill {
            painter.draw_glyphs(
                run.font,
                run.font_size,
                run.transform,
                run.synthesis,
                fill,
                true,
                run.coords,
                run.glyphs,
            );
        }
    };
    let Some(stroke_brush) = stroke else {
        draw_fill(painter);
        return;
    };
    let mut path = peniko::kurbo::BezPath::new();
    crate::paint::text_outline::append_glyph_outlines(
        &mut path,
        run.font,
        run.font_size,
        run.coords,
        run.synthesis.skew,
        run.glyphs,
    );
    let stroke = Stroke::new((paint.stroke_width * run.scale) as f64)
        .with_join(peniko::kurbo::Join::Miter)
        .with_miter_limit(4.0)
        .with_caps(peniko::kurbo::Cap::Butt);
    draw_fill(painter);
    painter.stroke(
        &stroke,
        run.transform,
        &stroke_brush,
        &crate::paint::painter::PaintShape::from(path),
    );
}
