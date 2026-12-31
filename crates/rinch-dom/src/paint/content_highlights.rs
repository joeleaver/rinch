//! The highlights of an IFC's text, the read-only selection and the boxes
//! held for its root (#2666), each piece under the text it highlights
//! (#3982).
//!
//! The root draws them between its backgrounds and its text. An inline
//! element drawn under the root's lines, in the negative layer of their
//! stacking context, has its text painted by then: it draws the part over its
//! own bytes itself, under its text, and the root leaves that part out. An
//! inline element drawn over the root's lines, in an entry of its own (#2819),
//! draws the highlights again over its background, which covers them.

use super::*;

/// IFC root `root`'s highlights, in the space its content is painted in:
/// `(x, y)` is the content origin its lines are drawn at, in device px.
pub(super) struct ContentHighlights<'a> {
    pub(super) tree: &'a NodeTree,
    pub(super) root: &'a Node,
    pub(super) visible: bool,
    pub(super) scale: f64,
    pub(super) x: f64,
    pub(super) y: f64,
    pub(super) transform: Affine,
}

/// The bytes whose highlights one paint draws: `window` (all of them for
/// `None`) without `less`.
struct Part {
    window: Option<(usize, usize)>,
    less: Vec<(usize, usize)>,
}

impl Part {
    /// What of byte range `a..b` is in this part.
    fn of(&self, (a, b): (usize, usize)) -> Vec<(usize, usize)> {
        let (s, e) = self.window.unwrap_or((a, b));
        let mut rest = vec![(a.max(s), b.min(e))];
        for &(s, e) in &self.less {
            rest = rest
                .into_iter()
                .flat_map(|(a, b)| [(a, b.min(s)), (a.max(e), b)])
                .collect();
        }
        rest.retain(|(a, b)| a < b);
        rest
    }
}

impl ContentHighlights<'_> {
    /// The highlights under the root's own text. Takes the held ones: they
    /// are painted now.
    pub(super) fn paint_under_root(
        &self,
        painter: &mut dyn Painter,
        font_cx: &mut parley::FontContext,
        layout_cx: &mut parley::LayoutContext<Brush>,
    ) {
        let held = take_held(self.root.id);
        let selected = self.selected();
        if !held.is_empty() || !selected.is_empty() {
            let part = self.part(self.layered().as_ref(), None);
            self.paint(&part, &selected, &held, painter, font_cx, layout_cx);
        }
    }

    /// The highlights under the text of `span`, an inline element that paints
    /// in its own entry.
    pub(super) fn paint_under_span(
        &self,
        span: RawNodeId,
        painter: &mut dyn Painter,
        font_cx: &mut parley::FontContext,
        layout_cx: &mut parley::LayoutContext<Brush>,
    ) {
        let selected = self.selected();
        let held = held_or_painted(self.root.id);
        if held.is_empty() && selected.is_empty() {
            return;
        }
        let Some((layered, inline)) = self.layered().zip(self.root.text_layout.as_ref()) else {
            return;
        };
        if layered.is_under_root_lines(self.tree, self.root.id, span) {
            let part = self.part(Some(&layered), Some(span));
            self.paint(&part, &selected, &held, painter, font_cx, layout_cx);
            return;
        }
        // Drawn already, under the lines this span is over: again over its
        // background, clipped to it, as Chrome draws a selection over a
        // relative span's background.
        let Some(path) = layered_background_path(self.tree, inline, self.scale, self.root.id, span)
        else {
            return;
        };
        let under = layered.nearest_under_root_lines(self.tree, self.root.id, span);
        let part = self.part(Some(&layered), under);
        let clip_transform = self.transform * Affine::translate((self.x, self.y));
        painter.push_clip(Fill::NonZero, clip_transform, &PaintShape::BezPath(path));
        self.paint(&part, &selected, &held, painter, font_cx, layout_cx);
        painter.pop_layer();
    }

    /// The root's read-only selection, which goes with its text (#829).
    fn selected(&self) -> Vec<(usize, usize)> {
        if self.visible {
            read_only_selection(self.root)
        } else {
            Vec::new()
        }
    }

    fn layered(&self) -> Option<LayeredSpans> {
        LayeredSpans::of(self.tree, self.root.text_layout.as_ref()?)
    }

    /// The part drawn with the lines of `of` (the root for `None`): its bytes
    /// without those of the spans under those lines.
    fn part(&self, layered: Option<&LayeredSpans>, of: Option<RawNodeId>) -> Part {
        let Some(layered) = layered else {
            return Part {
                window: None,
                less: Vec::new(),
            };
        };
        Part {
            window: of.and_then(|of| layered.range(of)),
            less: layered
                .under_lines_of(self.tree, self.root.id, of)
                .into_iter()
                .map(|(_, a, b)| (a, b))
                .collect(),
        }
    }

    fn paint(
        &self,
        part: &Part,
        selected: &[(usize, usize)],
        held: &[HeldHighlight],
        painter: &mut dyn Painter,
        font_cx: &mut parley::FontContext,
        layout_cx: &mut parley::LayoutContext<Brush>,
    ) {
        if let Some(inline) = self.root.text_layout.as_ref() {
            for (a, b) in selected.iter().flat_map(|&s| part.of(s)) {
                // Where the text is drawn: moved by a relative inline element
                // (#1425). Its `<img>`s tint themselves as they are drawn
                // ([`selected_image_tint`], #3853).
                paint_selection_rects(
                    painter,
                    self.transform,
                    crate::text_query::text_selection_rects_for_inline(inline, a, b),
                    self.x,
                    self.y,
                    self.scale,
                );
            }
        }
        if held.is_empty() {
            return;
        }
        let clips = self.push_part_clips(part, held, painter);
        for e in held {
            paint_node(
                self.tree,
                e.overlay,
                painter,
                e.scale,
                e.offset_x,
                e.offset_y,
                font_cx,
                layout_cx,
                e.transform,
            );
        }
        for _ in 0..clips {
            painter.pop_layer();
        }
    }

    /// Clip to where `part`'s text is drawn, for boxes that highlight more
    /// than it. How many clips were pushed.
    fn push_part_clips(
        &self,
        part: &Part,
        held: &[HeldHighlight],
        painter: &mut dyn Painter,
    ) -> usize {
        let Some(inline) = self.root.text_layout.as_ref() else {
            return 0;
        };
        let rects = |(a, b): (usize, usize)| {
            crate::text_query::covered_rects_for_inline(inline, a, b)
                .into_iter()
                .map(|(x, y, w, h)| {
                    Rect::new(
                        self.x + x as f64 * self.scale,
                        self.y + y as f64 * self.scale,
                        self.x + (x + w) as f64 * self.scale,
                        self.y + (y + h) as f64 * self.scale,
                    )
                })
        };
        if let Some(window) = part.window {
            let mut path = peniko::kurbo::BezPath::new();
            for r in part.of(window).into_iter().flat_map(rects) {
                path.extend(peniko::kurbo::Shape::path_elements(&r, 0.1));
            }
            painter.push_clip(Fill::NonZero, self.transform, &PaintShape::BezPath(path));
            return 1;
        }
        // One clip per rect, all the boxes with that rect cut out: two rects
        // that overlap would fill each other in one path.
        let mut clips = 0;
        let mut all: Option<Rect> = None;
        for r in part.less.iter().copied().flat_map(rects) {
            let all = *all.get_or_insert_with(|| self.reach_of(held));
            let mut path = peniko::kurbo::Shape::to_path(&all.union(r).inflate(1.0, 1.0), 0.1);
            path.extend(peniko::kurbo::Shape::path_elements(&r, 0.1));
            painter.push_clip(Fill::EvenOdd, self.transform, &PaintShape::BezPath(path));
            clips += 1;
        }
        clips
    }

    /// A rect round all that `held` draws, in this root's space.
    fn reach_of(&self, held: &[HeldHighlight]) -> Rect {
        let to_here = self.transform.inverse();
        held.iter()
            .filter_map(|e| {
                let node = self.tree.get(e.overlay)?;
                let x = e.offset_x + node.layout.x as f64 * e.scale;
                let y = e.offset_y + node.layout.y as f64 * e.scale;
                let r = layer_bounds::subtree_paints_within(self.tree, e.overlay, e.scale, x, y)?;
                Some((to_here * e.transform).transform_rect_bbox(r))
            })
            .reduce(|a, b| a.union(b))
            .unwrap_or(Rect::ZERO)
    }
}
