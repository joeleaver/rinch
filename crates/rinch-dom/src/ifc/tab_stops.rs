//! Tab stops: the tolerance, the build limit and `TabStops`.

use super::*;

/// How close a tab's end has to be to its stop to count as there.
pub(super) const TAB_STOP_TOLERANCE: f32 = 0.01;

/// The most builds [`RinchDocument::build_inline_layout`] makes of a
/// paragraph to put its tabs at their stops. A tab's width moves what follows
/// it on its line, and on a wrapping line can move the line break, which
/// moves the tabs after it; a line of tabs that does not wrap is settled by
/// the second build. Each build settles one more moved soft wrap, so a long
/// soft-wrapped `pre-wrap` paragraph can stop here with some tabs off their
/// stops, 3.8–5px from Chrome's, from about its fifth line on: it keeps the
/// last build (Refs #1593).
pub(super) const MAX_TAB_BUILDS: u32 = 4;

/// The tab stops of one block container (css-text-3 §4.2), and how far each
/// preserved tab of a laid-out paragraph is from ending at its stop.
///
/// Measured in Chrome 155 (`tests/it/line_breaking/tab_stop_1122_tests.rs`): a tab's stops
/// are its own text's `tab-size` apart (#1584) — a number counts spaces of
/// the **block's** own font, its `letter-spacing` and `word-spacing`
/// included, not the font or spacing of the element the tab is in; a length
/// is the interval as it is — from the line's start edge, the tab's start
/// measured in logical order before `text-align` moves the line; the tab's
/// end is the first stop strictly past its start, or the one after it when
/// that is less than half a space (the block font's own, unspaced) away.
pub(crate) struct TabStops {
    /// The advance of a space of the block, spacing included, in layout px.
    space: f32,
    /// CSS px to layout px.
    scale: f32,
    min_width: f32,
}

impl TabStops {
    /// The stops of a block of `style` (its `letter_spacing` and
    /// `word_spacing` in CSS px; `style` resolves them at `scale`).
    pub(crate) fn of_block(
        font_cx: &mut parley::FontContext,
        layout_cx: &mut parley::LayoutContext<Brush>,
        style: &parley::style::TextStyle<'_, '_, Brush>,
        letter_spacing: f32,
        word_spacing: f32,
        scale: f32,
    ) -> Self {
        let mut builder = layout_cx.tree_builder(font_cx, scale, true, style);
        // parley 0.12 made `white-space-collapse` a style (`TextStyle::white_space_collapse`),
        // `Preserve` by default and set by nothing in rinch: the builder collapses nothing.
        builder.push_text(" ");
        let (mut layout, _) = builder.build();
        layout.break_all_lines(None);
        let space: f32 = layout
            .lines()
            .flat_map(|line| line.runs().collect::<Vec<_>>())
            .flat_map(|run| run.clusters().map(|c| c.advance()).collect::<Vec<_>>())
            .sum();
        Self {
            space,
            scale,
            min_width: ((space - (letter_spacing + word_spacing) * scale) / 2.0).max(0.0),
        }
    }

    /// The distance between the stops of a tab of `tab_size`, in layout px.
    fn interval(&self, tab_size: crate::computed_style::TabSizeValue) -> f32 {
        use crate::computed_style::TabSizeValue;
        match tab_size {
            TabSizeValue::Spaces(n) => n * self.space,
            TabSizeValue::Length(px) => px * self.scale,
        }
    }

    /// How wide a tab of `tab_size` starting `x` from its line's start edge
    /// is.
    pub(crate) fn width_at(&self, x: f32, tab_size: crate::computed_style::TabSizeValue) -> f32 {
        let interval = self.interval(tab_size);
        if !interval.is_finite() || interval <= 0.0 {
            return 0.0;
        }
        let mut w = interval - x.rem_euclid(interval);
        if w < self.min_width {
            w += interval;
        }
        w
    }

    /// For each tab of `layout` (`tabs`: their flat offsets, ascending;
    /// `sizes`: each one's `tab-size`), how much wider it must be to end at
    /// its stop. A tab's start counts the widths the tabs before it on its
    /// line are to take.
    pub(crate) fn deltas(
        &self,
        layout: &parley::Layout<Brush>,
        tabs: &[usize],
        sizes: &[crate::computed_style::TabSizeValue],
    ) -> Vec<f32> {
        use parley::PositionedLayoutItem;
        let mut deltas = vec![0.0f32; tabs.len()];
        /// (byte, 0 = inline box / 1 = cluster, order), advance, tab index.
        type Unit = ((usize, u8, usize), f32, Option<usize>);
        let mut units: Vec<Unit> = Vec::new();
        for line in layout.lines() {
            units.clear();
            for run in line.runs() {
                for c in run.clusters() {
                    let start = c.text_range().start;
                    let n = units.len();
                    units.push(((start, 1, n), c.advance(), tabs.binary_search(&start).ok()));
                }
            }
            for item in line.items() {
                if let PositionedLayoutItem::InlineBox(b) = item {
                    let Some(ib) = layout.inline_boxes().find(|ib| ib.id == b.id) else {
                        continue;
                    };
                    let advance = if matches!(ib.kind, parley::InlineBoxKind::InFlow) {
                        ib.width
                    } else {
                        0.0
                    };
                    let n = units.len();
                    units.push(((ib.index, 0, n), advance, None));
                }
            }
            // A box at byte `i` comes before the text at `i`.
            units.sort_unstable_by_key(|u| u.0);
            let mut x = 0.0f32;
            for &(_, advance, tab) in &units {
                if let Some(t) = tab {
                    let delta =
                        self.width_at(x, sizes.get(t).copied().unwrap_or_default()) - advance;
                    deltas[t] = delta;
                    x += delta;
                }
                x += advance;
            }
        }
        deltas
    }
}
