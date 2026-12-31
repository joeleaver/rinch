//! The raw input map ([`SurfaceMap`]): the hit test's walk run forwards, each
//! box moved out to the window instead of the point moved in, as
//! `input_region` does it (#2741), but with the paint order kept, so the last
//! shape listed that holds a point is the node [`hit_test`](super::hit_test)
//! answers.
//!
//! Every step mirrors one of the walk's: [`Walk::visit`] is `enter` and
//! `own_hit`, [`Walk::sequence`] is `probe_sequence` and `entry_clip`,
//! [`Walk::flow`] is `probe_flow`, [`Walk::member`] is `PhasedRun::member`.
//! The scrollbars a press reaches before anything under them
//! ([`find_scrollbar_hit`](super::find_scrollbar_hit)) are shapes too, where
//! paint draws them. `surface_map_tests` compares the two point by point.
//!
//! One difference is kept: out of its block's box, a line counts whole, not
//! by the glyph, and an inline element's padding does not count (but over a
//! stacking root's negative entries both do as in the walk).
//!
//! Computed only while a surface with a raw handler is in the document, and
//! only when the hit cache's generation, the region generation or the set of
//! surfaces moved.

use std::collections::HashMap;

use peniko::kurbo::{Affine, Rect};
use rinch_dom::computed_style::{DisplayValue, PositionValue};
use rinch_dom::paint::scrollbar::ScrollbarAxis;
use rinch_dom::stacking::{DeferredBars, PaintEntry, PaintKind, PaintOrder};

use super::paint_order::{bars_paint_order, in_relative_split_inline};
use super::targets::{hides_own_hit, shows_below, takes_pointer};
use crate::raw_input::map::{Clip, Shape, SurfaceMap};

/// Where the walk is: a space, the body's own space (where a fixed box is
/// placed), and the clips in force.
#[derive(Clone, Copy)]
struct At {
    to_view: Affine,
    body_view: Affine,
    clip: Option<u32>,
}

/// The map of the surfaces `raw` (their ids) in `tree`.
pub(crate) fn surface_map(tree: &rinch_dom::NodeTree, raw: &[usize]) -> SurfaceMap {
    let mut walk = Walk {
        tree,
        raw,
        map: SurfaceMap::default(),
        clip_owners: Vec::new(),
        owners: HashMap::new(),
        deferred: Vec::new(),
    };
    walk.visit(
        tree.body_id,
        0.0,
        0.0,
        At {
            to_view: Affine::IDENTITY,
            body_view: Affine::IDENTITY,
            clip: None,
        },
    );
    walk.map.trim();
    walk.map
}

struct Walk<'a> {
    tree: &'a rinch_dom::NodeTree,
    raw: &'a [usize],
    map: SurfaceMap,
    /// The box each of the map's clips is for, while a fixed or absolute box
    /// can still escape it; `None` once none can.
    clip_owners: Vec<Option<u64>>,
    /// The raw surface each node is in, memoised.
    owners: HashMap<u64, Option<usize>>,
    /// The scrollers whose bars an open sequence draws itself.
    deferred: Vec<u64>,
}

impl Walk<'_> {
    fn visit(&mut self, node_id: u64, ox: f64, oy: f64, at: At) {
        let tree = self.tree;
        let Some(node) = tree.get_live(node_id) else {
            return;
        };
        let Some((nx, ny, at, below)) = self.open(node, node_id, ox, oy, at) else {
            return;
        };
        let (cx, cy) = (nx - node.scroll_offset.0, ny - node.scroll_offset.1);
        if node_id == tree.body_id || node.creates_stacking_context() {
            self.sequence(node, node_id, cx, cy, at, below);
        } else {
            self.flow(node, cx, cy, below);
        }
        if (node.scrolls_y() || node.scrolls_x())
            && !hides_own_hit(tree, node)
            && !self.deferred.contains(&node_id)
        {
            self.bars(node, nx, ny, at);
        }
    }

    /// Place a box, list it, and answer its origin, the space and clips it is
    /// in, and those of its content. `None`: nothing of it is anywhere.
    #[inline(never)]
    fn open(
        &mut self,
        node: &rinch_dom::Node,
        node_id: u64,
        ox: f64,
        oy: f64,
        at: At,
    ) -> Option<(f64, f64, At, At)> {
        let tree = self.tree;
        let cs = &node.computed_style;
        // `descend`, forwards.
        let (mut to_view, nx, ny) = if node.box_position() == PositionValue::Fixed {
            (at.body_view, node.layout.x as f64, node.layout.y as f64)
        } else {
            let (dx, dy) = rinch_dom::paint::ifc_content_box_offset(tree, node);
            (
                at.to_view,
                ox + (node.layout.x + dx) as f64,
                oy + (node.layout.y + dy) as f64,
            )
        };
        let (w, h) = (node.layout.width as f64, node.layout.height as f64);
        let boxless = cs.display == DisplayValue::Contents && (w == 0.0 || h == 0.0);
        if node.has_applied_transform() && !boxless {
            let t = rinch_dom::paint::compose_node_transform(node, nx, ny, 1.0, Affine::IDENTITY);
            let det = t.determinant();
            if !det.is_finite() || det.abs() < 1e-12 {
                return None;
            }
            to_view *= t;
        }
        let body_view = if node_id == tree.body_id {
            to_view
        } else {
            at.body_view
        };
        let hidden = hides_own_hit(tree, node);
        if hidden && !shows_below(tree, node_id) {
            return None;
        }

        let own = Rect::new(nx, ny, nx + w, ny + h);
        let mut clip = at.clip;
        // Its fixed descendants are placed in it, so they escape no clip
        // above it (#549).
        if rinch_dom::paint::contains_fixed_descendants(node) {
            clip = self.sealed(clip);
        }
        if !cs.mask_image.is_empty() && cs.display != DisplayValue::Contents {
            clip = Some(self.clip(clip, to_view, own, None));
        }
        let at = At {
            to_view,
            body_view,
            clip,
        };

        let surface = self.surface_of(node_id);
        if let Some(id) = surface
            && !self.map.surfaces.iter().any(|(s, _)| *s == id)
            && is_surface(node, id)
        {
            let to_local = Affine::translate((-nx, -ny)) * to_view.inverse();
            self.map.surfaces.push((id, to_local));
        }
        let takes = cs.pointer_events != rinch_dom::computed_style::PointerEventsValue::None;
        if takes && !hidden {
            self.shape(own, surface, at);
        }

        let (clip_x, clip_y) = node.clip_axes();
        let below = if clip_x || clip_y {
            let (l, t, r, b) = rinch_dom::paint::padding_box_insets(node);
            let rect = Rect::new(
                if clip_x { nx + l as f64 } else { f64::MIN },
                if clip_y { ny + t as f64 } else { f64::MIN },
                if clip_x { nx + w - r as f64 } else { f64::MAX },
                if clip_y { ny + h - b as f64 } else { f64::MAX },
            );
            At {
                clip: Some(self.clip(clip, to_view, rect, Some(node_id))),
                ..at
            }
        } else {
            at
        };
        if takes && node.text_layout.is_some() {
            self.lines(node, surface, nx, ny, below);
        }
        Some((nx, ny, at, below))
    }

    /// An IFC root's lines, which can reach out of its box (#2956), and which
    /// a hidden root shows where a visible inline draws them (#843).
    #[inline(never)]
    fn lines(&mut self, node: &rinch_dom::Node, surface: Option<usize>, nx: f64, ny: f64, at: At) {
        let Some(inline) = node.text_layout.as_ref() else {
            return;
        };
        if inline.text_content.trim().is_empty() {
            return;
        }
        let (cx, cy) = rinch_dom::paint::ifc_root_content_origin(node);
        let x = nx - node.scroll_offset.0 + cx as f64;
        let y = ny - node.scroll_offset.1 + cy as f64;
        let lines = inline.layout.lines_metrics();
        // `(x0, x1, y0, y1)` from the content origin.
        let layered = inline
            .text_ranges
            .iter()
            .filter_map(|r| self.tree.get(self.tree.get(r.node_id)?.parent?))
            .any(|el| super::targets::in_own_entry(self.tree, el, node.id));
        let rects: Vec<(f32, f32, f32, f32)> = if layered || hides_own_hit(self.tree, node) {
            // Only what a visible element in it draws, as tall as its line,
            // and what is drawn in an entry of its own is listed there.
            let shown = self.shown_text(node, inline).into_iter();
            shown
                .map(|(x0, y0, w, h)| {
                    let middle = y0 + h / 2.0;
                    let (top, bottom) = lines
                        .iter()
                        .map(|m| (m.block_min_coord, m.block_max_coord))
                        .find(|(top, bottom)| (*top..*bottom).contains(&middle))
                        .unwrap_or((y0, y0 + h));
                    (x0, x0 + w, top, bottom)
                })
                .collect()
        } else {
            let drawn = lines.iter().filter(|m| m.advance > 0.0);
            drawn
                .map(|m| {
                    // Beside a float the line starts where the float ends.
                    let start = m.inline_min_coord + m.offset;
                    (
                        start,
                        start + m.advance,
                        m.block_min_coord,
                        m.block_max_coord,
                    )
                })
                .collect()
        };
        for (x0, x1, y0, y1) in rects {
            let rect = Rect::new(x + x0 as f64, y + y0 as f64, x + x1 as f64, y + y1 as f64);
            self.shape(rect, surface, at);
        }
    }

    /// The rects of the text of IFC root `node` that is not hidden, less what is listed at its own entry.
    fn shown_text(
        &self,
        node: &rinch_dom::Node,
        inline: &rinch_dom::node::InlineLayout,
    ) -> Vec<(f32, f32, f32, f32)> {
        let tree = self.tree;
        rinch_dom::text_residency::ensure_shaped(tree, node.id);
        let shown = |id| {
            let parent = tree.get(id).and_then(|t| t.parent);
            parent.and_then(|p| tree.get(p)).is_some_and(|el| {
                !hides_own_hit(tree, el) && !super::targets::in_own_entry(tree, el, node.id)
            })
        };
        inline
            .text_ranges
            .iter()
            .filter(|r| !r.is_br && shown(r.node_id))
            .flat_map(|r| {
                rinch_dom::text_query::selection_rects_for_inline(inline, r.flat_start, r.flat_end)
            })
            .collect()
    }

    /// A stacking root's sequence, entered at its scrolled origin `(cx, cy)`.
    /// `at` is the root's own place, `below` its content's.
    fn sequence(
        &mut self,
        node: &rinch_dom::Node,
        node_id: u64,
        cx: f64,
        cy: f64,
        at: At,
        below: At,
    ) {
        let tree = self.tree;
        if rinch_dom::RinchDocument::box_tree_children(&tree.nodes, node.id).is_empty() {
            return;
        }
        // A transformed root clips its fixed descendants too (#549).
        let below = if rinch_dom::paint::clips_fixed_descendants(node) {
            At {
                clip: self.sealed(below.clip),
                ..below
            }
        } else {
            below
        };
        let order = bars_paint_order(tree, node_id, cx, cy);
        let depth = self.deferred.len();
        self.deferred.extend(order.bars.iter().map(|b| b.node_id));
        let phased = rinch_dom::paint::run_paints_in_phases(tree, node)
            .then(|| order.iter().rposition(|e| e.kind == PaintKind::InFlow))
            .flatten();
        let mut bars = order.bars.iter().peekable();
        let below_content = order.below_content();
        for lifted in [false, true] {
            for (index, entry) in order.iter().enumerate() {
                if index == below_content && index > 0 && !lifted {
                    self.own_lines(node, cx, cy, below);
                }
                if let Some(child) = tree.get_live(entry.node_id)
                    && (index >= below_content && in_relative_split_inline(tree, child)) == lifted
                {
                    self.entry(node_id, &order, entry, child, at, below);
                }
                if lifted {
                    continue;
                }
                if phased == Some(index) {
                    let run = order.iter().filter(|e| e.kind == PaintKind::InFlow);
                    let run: Vec<_> = run.map(|e| (e.node_id, e.offset_x, e.offset_y)).collect();
                    self.phased_run(&run, below);
                }
                while let Some(bar) = bars.next_if(|b| b.after <= index) {
                    self.deferred_bar(&order, bar, below);
                }
            }
            if below_content == order.len() && !lifted {
                self.own_lines(node, cx, cy, below);
            }
        }
        self.deferred.truncate(depth);
    }

    /// The lines stacking root `node` draws itself, listed again over its
    /// negative entries (#3982). `(cx, cy)` is its scrolled origin.
    #[inline(never)]
    fn own_lines(&mut self, node: &rinch_dom::Node, cx: f64, cy: f64, at: At) {
        if rinch_dom::paint::paints_in_own_entry(node)
            || (node.text_layout.is_some()
                && node.computed_style.pointer_events
                    != rinch_dom::computed_style::PointerEventsValue::None)
        {
            self.own_content(node, cx, cy, at);
        }
    }

    /// What `node` draws itself on its lines and takes pointer events with:
    /// `own_content_hit`'s answer, listed. `node` is an IFC root or an inline
    /// element that paints in its own entry, `(ox, oy)` the root's scrolled
    /// origin.
    fn own_content(&mut self, node: &rinch_dom::Node, ox: f64, oy: f64, at: At) {
        let root = if rinch_dom::paint::paints_in_own_entry(node) {
            node.ifc_root.and_then(|r| self.tree.get_live(r))
        } else {
            Some(node)
        };
        let Some(root) = root else { return };
        let surface = self.surface_of(node.id);
        rinch_dom::text_residency::ensure_shaped(self.tree, root.id);
        let (cx, cy) = rinch_dom::paint::ifc_root_content_origin(root);
        let to = peniko::kurbo::Vec2::new(ox + cx as f64, oy + cy as f64);
        for r in rinch_dom::text_query::own_content_rects(self.tree, root, node.id, takes_pointer) {
            self.shape(r + to, surface, at);
        }
    }

    /// One entry of a sequence, under the clips it is under.
    #[inline(never)]
    fn entry(
        &mut self,
        root: u64,
        order: &PaintOrder,
        entry: &PaintEntry,
        child: &rinch_dom::Node,
        at: At,
        below: At,
    ) {
        if child.is_text() && child.ifc_root.is_some() {
            return;
        }
        let tree = self.tree;
        let mut clip = below.clip;
        for c in order.clips_for(entry) {
            clip = Some(self.clip(clip, below.to_view, c.rect, Some(c.owner)));
        }
        match child.box_position() {
            PositionValue::Fixed => clip = self.without(clip, |_| true),
            PositionValue::Absolute => {
                clip = self.without(clip, |c| {
                    rinch_dom::paint::absolute_escapes_clip(tree, root, child, c)
                });
            }
            _ => {}
        }
        let place = At { clip, ..at };
        if rinch_dom::paint::paints_in_own_entry(child) {
            self.own_entry(entry, child, place);
        } else {
            self.visit(entry.node_id, entry.offset_x, entry.offset_y, place);
        }
    }

    /// The entry of an inline element that paints in its own (#2819): its
    /// text, and over it its atomic inlines, or the sequence of one that is a
    /// stacking context.
    #[inline(never)]
    fn own_entry(&mut self, entry: &PaintEntry, child: &rinch_dom::Node, at: At) {
        let tree = self.tree;
        self.own_content(child, entry.offset_x, entry.offset_y, at);
        if child.creates_stacking_context() {
            let at = if rinch_dom::paint::contains_fixed_descendants(child) {
                At {
                    clip: self.sealed(at.clip),
                    ..at
                }
            } else {
                at
            };
            self.sequence(child, child.id, entry.offset_x, entry.offset_y, at, at);
            return;
        }
        for id in rinch_dom::text_query::layered_span_boxes(tree, child) {
            self.visit(id, entry.offset_x, entry.offset_y, at);
        }
    }

    /// A plain box's children, at its scrolled origin.
    fn flow(&mut self, node: &rinch_dom::Node, cx: f64, cy: f64, at: At) {
        let tree = self.tree;
        let kids = rinch_dom::RinchDocument::box_tree_children(&tree.nodes, node.id);
        for lifted in [false, true] {
            for &id in kids.iter() {
                if tree.get_live(id).is_some_and(|c| {
                    !rinch_dom::stacking::paints_at_stacking_root(c)
                        && !(c.is_text() && c.ifc_root.is_some())
                        && in_relative_split_inline(tree, c) == lifted
                }) {
                    self.visit(id, cx, cy, at);
                }
            }
            if !lifted && rinch_dom::paint::run_paints_in_phases(tree, node) {
                let run: Vec<_> = kids.iter().map(|&id| (id, cx, cy)).collect();
                self.phased_run(&run, at);
            }
        }
    }

    /// A run painted in phases (#2276): over its backgrounds, listed already,
    /// its floats and then its lines.
    #[inline(never)]
    fn phased_run(&mut self, run: &[(u64, f64, f64)], at: At) {
        for floats in [true, false] {
            for &(id, ox, oy) in run {
                self.member(id, ox, oy, at, floats);
            }
        }
    }

    fn member(&mut self, id: u64, ox: f64, oy: f64, at: At, floats: bool) {
        let tree = self.tree;
        let Some(node) = tree.get_live(id) else {
            return;
        };
        if rinch_dom::stacking::paints_at_stacking_root(node)
            || (node.is_text() && node.ifc_root.is_some())
        {
            return;
        }
        let item = node.is_flex_or_grid_item.get();
        if item || rinch_dom::paint::is_float_box(node) {
            if item != floats {
                self.visit(id, ox, oy, at);
            }
            return;
        }
        let (dx, dy) = rinch_dom::paint::ifc_content_box_offset(tree, node);
        let nx = ox + (node.layout.x + dx) as f64;
        let ny = oy + (node.layout.y + dy) as f64;
        let (clip_x, clip_y) = node.clip_axes();
        let at = if clip_x || clip_y {
            let (l, t, r, b) = rinch_dom::paint::padding_box_insets(node);
            let (w, h) = (node.layout.width as f64, node.layout.height as f64);
            let rect = Rect::new(
                if clip_x { nx + l as f64 } else { f64::MIN },
                if clip_y { ny + t as f64 } else { f64::MIN },
                if clip_x { nx + w - r as f64 } else { f64::MAX },
                if clip_y { ny + h - b as f64 } else { f64::MAX },
            );
            At {
                clip: Some(self.clip(at.clip, at.to_view, rect, Some(id))),
                ..at
            }
        } else {
            at
        };
        if !floats && takes_pointer(node) {
            let surface = self.surface_of(id);
            self.lines(node, surface, nx, ny, at);
        }
        let (cx, cy) = (nx - node.scroll_offset.0, ny - node.scroll_offset.1);
        for &kid in rinch_dom::RinchDocument::box_tree_children(&tree.nodes, id).iter() {
            let Some(c) = tree.get_live(kid) else {
                continue;
            };
            if !rinch_dom::paint::drawn_by_its_ifc(tree, c) {
                self.member(kid, cx, cy, at, floats);
            } else if !floats
                && c.display_mode.is_atomic_inline()
                && !rinch_dom::stacking::paints_at_stacking_root(c)
            {
                self.visit(kid, cx, cy, at);
            }
        }
    }

    /// The bars a sequence draws after an entry (#1717).
    #[inline(never)]
    fn deferred_bar(&mut self, order: &PaintOrder, bar: &DeferredBars, at: At) {
        let Some(owner) = self.tree.get_live(bar.node_id) else {
            return;
        };
        if hides_own_hit(self.tree, owner) {
            return;
        }
        let mut clip = at.clip;
        for c in order.clips_for_span(bar.clips) {
            clip = Some(self.clip(clip, at.to_view, c.rect, Some(c.owner)));
        }
        self.bars(owner, bar.origin_x, bar.origin_y, At { clip, ..at });
    }

    /// The strips where a press takes hold of scroller `node`'s bars. They
    /// are the interface's, a surface's scroller or not.
    #[inline(never)]
    fn bars(&mut self, node: &rinch_dom::Node, nx: f64, ny: f64, at: At) {
        let tree = self.tree;
        if !takes_pointer(node) || tree.scroll_locked_out(node.id) {
            return;
        }
        let bars = rinch_dom::paint::scrollbar::scrollbars(tree, node.id, 1.0);
        for axis in [ScrollbarAxis::Vertical, ScrollbarAxis::Horizontal] {
            if bars.axis(axis).is_some()
                && let Some((x0, y0, x1, y1)) = bars.hit_strip(axis)
            {
                let rect = Rect::new(nx + x0, ny + y0, nx + x1, ny + y1);
                self.shape(rect, None, at);
            }
        }
    }

    fn shape(&mut self, rect: Rect, surface: Option<usize>, at: At) {
        self.map.shapes.push(Shape {
            to_local: at.to_view.inverse(),
            rect,
            clip: at.clip,
            surface,
        });
    }

    fn clip(
        &mut self,
        parent: Option<u32>,
        to_view: Affine,
        rect: Rect,
        owner: Option<u64>,
    ) -> u32 {
        self.map.clips.push(Clip {
            to_local: to_view.inverse(),
            rect,
            parent,
        });
        self.clip_owners.push(owner);
        (self.map.clips.len() - 1) as u32
    }

    /// The chain `clip` rebuilt with each link passed through `keep`, which
    /// answers the owner to give it, or `None` to drop it. The chain itself
    /// when nothing changes.
    fn rebuilt(
        &mut self,
        clip: Option<u32>,
        keep: impl Fn(Option<u64>) -> Option<Option<u64>>,
    ) -> Option<u32> {
        let mut chain = Vec::new();
        let mut next = clip;
        while let Some(i) = next {
            chain.push(i as usize);
            next = self.map.clips[i as usize].parent;
        }
        let same = |i: &usize| keep(self.clip_owners[*i]) == Some(self.clip_owners[*i]);
        if chain.iter().all(same) {
            return clip;
        }
        let mut parent = None;
        for i in chain.into_iter().rev() {
            if let Some(owner) = keep(self.clip_owners[i]) {
                let link = Clip {
                    parent,
                    ..self.map.clips[i].clone()
                };
                self.map.clips.push(link);
                self.clip_owners.push(owner);
                parent = Some((self.map.clips.len() - 1) as u32);
            }
        }
        parent
    }

    /// `clip` with every link one that nothing escapes.
    fn sealed(&mut self, clip: Option<u32>) -> Option<u32> {
        self.rebuilt(clip, |_| Some(None))
    }

    /// `clip` without the links `escapes` names, of those that can be.
    fn without(&mut self, clip: Option<u32>, escapes: impl Fn(u64) -> bool) -> Option<u32> {
        self.rebuilt(clip, |owner| match owner {
            Some(o) if escapes(o) => None,
            owner => Some(owner),
        })
    }

    /// The raw surface `node_id` is or is in: the nearest surface element at
    /// or above it in the document, if that one is raw
    /// (`find_render_surface_at`).
    fn surface_of(&mut self, node_id: u64) -> Option<usize> {
        if let Some(&known) = self.owners.get(&node_id) {
            return known;
        }
        let node = self.tree.get(node_id)?;
        let answer = match surface_id(node) {
            Some(id) => self.raw.contains(&id).then_some(id),
            None => node.parent.and_then(|p| self.surface_of(p)),
        };
        self.owners.insert(node_id, answer);
        answer
    }
}

fn surface_id(node: &rinch_dom::Node) -> Option<usize> {
    node.attributes().get("data-render-surface")?.parse().ok()
}

fn is_surface(node: &rinch_dom::Node, id: usize) -> bool {
    surface_id(node) == Some(id)
}
