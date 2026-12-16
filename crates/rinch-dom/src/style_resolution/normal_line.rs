//! Reading each element's primary font for `line-height: normal` (#3731).
//!
//! [`ComputedStyle::normal_line`] is filled where a cascaded style is
//! converted, from the element's first available font
//! ([`crate::font_metrics::FontMetricsCache::normal_line`], the line `lh`
//! reads), and refreshed in place when a font registered later changes
//! which face that is ([`RinchDocument::refresh_normal_lines`]).

use style::properties::ComputedValues;

use crate::RinchDocument;
use crate::computed_style::{ComputedStyle, NormalLine};
use crate::node::RawNodeId;

impl RinchDocument {
    /// The primary font's [`NormalLine`] for `values` at `font_size` px.
    /// A font the document has not resolved yet is resolved now, so the
    /// answer is `None` only for a stack with no face at all (`normal`
    /// is then `1.2em`).
    fn normal_line_of(&mut self, values: &ComputedValues, font_size: f32) -> Option<NormalLine> {
        let font = values.get_font();
        let dpr = self.device_params.device_pixel_ratio;
        let cache = &self.device_params.font_metrics;
        match cache.normal_line(font, font_size, dpr) {
            Some(line) => Some(line),
            None if cache.resolve_pending(&mut self.font_cx) => {
                cache.normal_line(font, font_size, dpr)
            }
            None => None,
        }
    }

    /// Fill `style.normal_line` from `values`, the Stylo style it was
    /// converted from.
    pub(crate) fn resolve_normal_line(
        &mut self,
        values: &ComputedValues,
        style: &mut ComputedStyle,
    ) {
        style.normal_line = self.normal_line_of(values, style.font_size);
    }

    /// Read every styled element's normal line again after fonts were
    /// registered (`note_fonts_registered`): its `font-family` resolves to
    /// the same string, so nothing restyles it, but its first available
    /// font may now be another face (a box whose style is a copy of an
    /// element's takes that element's). Only the field moves; the text,
    /// markers and atomic inlines it sizes are laid out again by the rest
    /// of `note_fonts_registered`. Nodes sharing one style allocation keep
    /// sharing one: equal styles have equal fonts, so one new style serves
    /// them all. `true` when a line moved.
    pub(crate) fn refresh_normal_lines(&mut self) -> bool {
        use crate::computed_style::SharedComputedStyle;
        use std::collections::HashMap;
        let styled: Vec<(RawNodeId, servo_arc::Arc<ComputedValues>)> = self
            .tree
            .nodes
            .iter()
            .filter_map(|(id, n)| {
                let data = n.stylo_element_data.borrow();
                let primary = data.as_ref()?.styles.get_primary()?.clone();
                Some((id, primary))
            })
            .collect();
        // Old allocation's address → (the old style, kept alive so the
        // address is not reused while the map holds it; its replacement).
        let mut replaced: HashMap<usize, (SharedComputedStyle, Option<SharedComputedStyle>)> =
            HashMap::new();
        let mut moved = false;
        for (id, values) in styled {
            let old = self.tree.nodes[id].computed_style.clone();
            let addr = SharedComputedStyle::addr(&old);
            let new = match replaced.get(&addr) {
                Some((_, new)) => new.clone(),
                None => {
                    let line = self.normal_line_of(&values, old.font_size);
                    let new = (old.normal_line != line).then(|| {
                        let mut style = (*old).clone();
                        style.normal_line = line;
                        SharedComputedStyle::new(style)
                    });
                    replaced.insert(addr, (old, new.clone()));
                    new
                }
            };
            if let Some(new) = new {
                self.tree.nodes[id].computed_style = new;
                self.tree.push_dirty(id);
                moved = true;
            }
        }
        // The boxes whose style is a copy of an element's, not cascaded: an
        // anonymous block box (its container's) and an outside list marker
        // (its item's). Their font is that element's, so is their line.
        let copied: Vec<RawNodeId> = self
            .tree
            .nodes
            .iter()
            .filter(|(_, n)| {
                (n.is_anonymous_block_box || n.outside_marker.is_some())
                    && n.stylo_element_data.borrow().is_none()
            })
            .map(|(id, _)| id)
            .collect();
        // The boxes of one container share one style: keep sharing it.
        let mut copies: HashMap<usize, (SharedComputedStyle, SharedComputedStyle)> = HashMap::new();
        for id in copied {
            let Some(line) = self.copied_normal_line(id) else {
                continue;
            };
            let old = self.tree.nodes[id].computed_style.clone();
            if old.normal_line == line {
                continue;
            }
            let addr = SharedComputedStyle::addr(&old);
            let new = match copies.get(&addr) {
                Some((_, new)) if new.normal_line == line => new.clone(),
                _ => {
                    let mut style = (*old).clone();
                    style.normal_line = line;
                    let new = SharedComputedStyle::new(style);
                    copies.insert(addr, (old, new.clone()));
                    new
                }
            };
            self.tree.nodes[id].computed_style = new;
            self.tree.push_dirty(id);
            moved = true;
        }
        moved
    }

    /// The normal line of the element `id`'s copied style came from: its
    /// nearest ancestor that was cascaded. `None` when it has none.
    fn copied_normal_line(&self, id: RawNodeId) -> Option<Option<NormalLine>> {
        let mut cur = self.tree.nodes.get(id)?.parent;
        while let Some(up) = cur {
            let node = self.tree.nodes.get(up)?;
            if node.stylo_element_data.borrow().is_some() {
                return Some(node.computed_style.normal_line);
            }
            cur = node.parent;
        }
        None
    }
}
