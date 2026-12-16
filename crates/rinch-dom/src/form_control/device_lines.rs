//! Where paint puts a text control's lines off device scale 1 (#3789,
//! #3800).
//!
//! Paint shapes a control's text at the device scale, for its glyphs, but
//! every other reader of the field's geometry (the caret rect, the press
//! map, the IME area, the scroll) reads the text shaped at 1x. parley
//! quantizes a layout's line metrics in its own units, so the two do not
//! agree: the device-scale layout rounds its lines at the device scale, and
//! a `line-height` that is a fraction of a device px (or a `normal` line,
//! whose rounded metrics are not the 1x ones scaled) drifts line by line.
//!
//! Chrome 159 lays a control's text out in CSS px and scales it: each
//! line's baseline is its 1x baseline (a whole CSS px) times the scale,
//! put on a device row half up. Measured through Playwright with
//! `deviceScaleFactor`, a `<textarea>` of 15px Inter, `padding: 0; border:
//! 0`, the last ink row (exclusive) of an `E` on each line below the
//! field's top:
//!
//! | `line-height` | 1x | 1.5 | 2 |
//! |---|---|---|---|
//! | `22.5px` | 16 39 61 84 106 | 24 59 92 126 159 | 32 78 122 168 212 |
//! | `normal` (19) | 15 34 53 72 91 | 23 51 80 108 137 | 30 68 106 144 182 |
//!
//! The device-scale layout put them on 25 59 93 126 160 and 22 49 76 103
//! 130 at 1.5. So paint draws each device-scale line with its baseline on
//! the 1x line's, scaled ([`DeviceLines`]): the glyphs are shaped at the
//! device size, as before, and only their lines move. The 1x lines are kept
//! on the node ([`field_lines`], `FormCaches::field_lines`) under the same
//! hash `displayed_metrics` keys its 1x shape by, which records them when it
//! shapes, so a repaint off scale 1 (a caret blink on a HiDPI display)
//! shapes the text once, at the device scale (#3801).

use std::rc::Rc;

use super::*;

/// A control's text as shaped at 1x ([`field_text_layout`] at scale 1):
/// its height and, per line, the byte it starts at, its baseline and its
/// box, in CSS px from the layout's top.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct FieldLines {
    /// The layout's height ([`parley::layout::Layout::height`]).
    pub(crate) height: f32,
    /// `(first byte, baseline, line top, line bottom)` per line.
    pub(crate) lines: Vec<(usize, f32, f32, f32)>,
}

impl FieldLines {
    /// The lines of `layout`, a 1x [`field_text_layout`].
    pub(crate) fn of(layout: &parley::layout::Layout<peniko::Brush>) -> Self {
        Self {
            height: layout.height(),
            lines: layout
                .lines()
                .map(|line| {
                    let m = line.metrics();
                    (
                        line.text_range().start,
                        m.baseline,
                        m.block_min_coord,
                        m.block_max_coord,
                    )
                })
                .collect(),
        }
    }

    /// The 1x line the byte `start` is on: the last one starting at or
    /// before it.
    fn line_of(&self, start: usize) -> Option<&(usize, f32, f32, f32)> {
        let i = self.lines.partition_point(|l| l.0 <= start);
        self.lines.get(i.checked_sub(1)?)
    }
}

/// The hash of everything a control's `text` is shaped from at 1x: the
/// text, the wrap width, the font generation and every style input of the
/// builder. `displayed_metrics` keys its kept layout by it and
/// [`field_lines`] the lines.
pub(crate) fn field_text_key(node: &Node, text: &str, tree: &NodeTree) -> u64 {
    use std::hash::{Hash, Hasher};
    let style = &node.computed_style;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    tree.font_generation.hash(&mut h);
    text.hash(&mut h);
    wrap_width(node, 1.0).map(f32::to_bits).hash(&mut h);
    // Everything `field_text_layout` reads (#320), and what places its line
    // (#2939).
    style.hash_text_layout_inputs(&mut h);
    (field_base_direction(node) as u8).hash(&mut h);
    (style.text_align as u8).hash(&mut h);
    // Whether the line is held at `normal` (#3779) turns on the type too.
    node.attributes().get("type").hash(&mut h);
    text_column(node).1.to_bits().hash(&mut h);
    h.finish()
}

/// Keep `layout`'s lines (a 1x [`field_text_layout`] of the text `key`
/// hashes) on `node` for [`field_lines`], unless they are kept already.
pub(crate) fn keep_field_lines(
    node: &Node,
    key: u64,
    layout: &parley::layout::Layout<peniko::Brush>,
) -> Rc<FieldLines> {
    let caches = node.form_caches_or_init();
    let mut kept = caches.field_lines.borrow_mut();
    match &*kept {
        Some((k, lines)) if *k == key => lines.clone(),
        _ => {
            let lines = Rc::new(FieldLines::of(layout));
            *kept = Some((key, lines.clone()));
            lines
        }
    }
}

/// `text`'s lines as a control at `node` shapes it at 1x: the kept ones
/// when nothing they are shaped from changed (`displayed_metrics` keeps
/// them for a focused field and a `<textarea>`, and paint at scale 1 for any
/// field), else shaped now, counted as
/// [`Counter::ShapePaint`](crate::perf::Counter::ShapePaint), and kept.
pub(crate) fn field_lines(
    node: &Node,
    text: &str,
    font_cx: &mut parley::FontContext,
    layout_cx: &mut parley::LayoutContext<peniko::Brush>,
    tree: &NodeTree,
) -> Rc<FieldLines> {
    let key = field_text_key(node, text, tree);
    if let Some(caches) = node.form_caches()
        && let Some((k, lines)) = &*caches.field_lines.borrow()
        && *k == key
    {
        return lines.clone();
    }
    tree.perf.bump(crate::perf::Counter::ShapePaint);
    let layout = field_text_layout(node, text, 1.0, None, font_cx, layout_cx);
    keep_field_lines(node, key, &layout)
}

/// Where paint draws a control's device-scale layout: the y of the 1x
/// layout's origin, scaled, and how far each device line moves from there so
/// that its baseline lands on its 1x line's, scaled (module docs). All in
/// device px, in `f64`: a baseline on a half device px is drawn on the row
/// below it (`glyph_atlas::place` rounds half up, as Chrome does), and the
/// `f32` arithmetic this replaced put 17 × 1.5 on 25.4999 (#3800).
#[derive(Debug, Clone, PartialEq)]
pub struct DeviceLines {
    /// The 1x layout's top, from the border box's top, in device px.
    pub origin_y: f64,
    /// Per device line, `(dy, top, bottom)`: how far it moves from where the
    /// device layout puts it, and its 1x line's box scaled, from
    /// [`Self::origin_y`].
    lines: Vec<(f64, f64, f64)>,
}

impl DeviceLines {
    /// The placement of `layout` (a [`field_text_layout`] of `node`'s text
    /// at `scale`) against `css`, the same text's lines at 1x, through the
    /// field's `scroll`.
    pub(crate) fn place(
        node: &Node,
        layout: &parley::layout::Layout<peniko::Brush>,
        css: &FieldLines,
        scale: f64,
        scroll: (f32, f32),
    ) -> Self {
        let origin_y = origin_at(node, 0.0, css.height, scroll).1 as f64 * scale;
        let lines = layout
            .lines()
            .map(|line| {
                let m = line.metrics();
                match css.line_of(line.text_range().start) {
                    Some(&(_, baseline, top, bottom)) => (
                        baseline as f64 * scale - m.baseline as f64,
                        top as f64 * scale,
                        bottom as f64 * scale,
                    ),
                    None => (0.0, m.block_min_coord as f64, m.block_max_coord as f64),
                }
            })
            .collect();
        Self { origin_y, lines }
    }

    /// Each device line's move, by line index, for the text painter.
    pub fn line_dys(&self) -> Vec<f64> {
        self.lines.iter().map(|l| l.0).collect()
    }

    /// How far device line `index` moves.
    pub fn dy(&self, index: usize) -> f64 {
        self.lines.get(index).map_or(0.0, |l| l.0)
    }

    /// Device line `index`'s box, `(top, bottom)` from [`Self::origin_y`]:
    /// its 1x line's, scaled, so neighbouring lines' boxes meet as at 1x.
    pub fn line_box(&self, index: usize) -> Option<(f64, f64)> {
        self.lines.get(index).map(|l| (l.1, l.2))
    }
}

/// The index of `layout`'s line whose box holds `y` (layout units), else the
/// nearest: the line a selection rect or a caret at `y` is on.
pub fn line_index_at(layout: &parley::layout::Layout<peniko::Brush>, y: f32) -> usize {
    let mut last = 0;
    for (i, line) in layout.lines().enumerate() {
        let m = line.metrics();
        if y < m.block_max_coord {
            return i;
        }
        last = i;
    }
    last
}
