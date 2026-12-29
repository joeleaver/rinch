//! Rebuilding a table: slotting its cells and writing their Taffy styles.

use super::MAX_COLSPAN;
use super::MAX_ROWSPAN;
use super::Row;
use super::TableBox;
use super::TableCell;
use super::Track;
use super::borders::sides_of;
use super::borders::write_sides;
use super::columns::cap_percent_tracks;
use super::columns::declared_track;
use super::columns::merge_track;
use super::structure::flat_children;
use super::structure::is_host;
use super::structure::qualifies_as_host;
use super::structure::span_attr;
use super::structure::structure_of;
use super::whole_device_spacing;
use crate::RinchDocument;
use crate::computed_style::values::DimensionValue;
use crate::computed_style::values::LengthPercentageValue;
use crate::computed_style::values::TablePart;
use crate::node::RawNodeId;

impl RinchDocument {
    /// Rebuild every table owed one. Run after the style sync and before
    /// every layout compute. A rebuild writes only the Taffy styles that
    /// moved, so a rebuild that changes nothing dirties nothing.
    pub(crate) fn resolve_tables(&mut self) {
        if self.tree.blocks.tables_owed.is_empty() {
            return;
        }
        let mut owed = std::mem::take(&mut self.tree.blocks.tables_owed);
        owed.sort_unstable();
        owed.dedup();
        for id in owed {
            if !self.tree.contains(id) {
                continue;
            }
            if is_host(&self.tree.nodes[id]) && !qualifies_as_host(&self.tree, id) {
                self.unhost(id);
                continue;
            }
            // A plain block owed a look (`note_table_children_changed`).
            if self.tree.nodes[id].computed_style.table_part == TablePart::None {
                if !qualifies_as_host(&self.tree, id) {
                    continue;
                }
                self.tree.nodes[id].computed_style.make_mut().table_part = TablePart::Table;
                if let Some(p) = self.tree.nodes[id].parent {
                    self.note_table_children_changed(p);
                }
            }
            if self.tree.nodes[id].computed_style.table_part == TablePart::Table {
                self.rebuild_table(id);
            }
        }
    }

    fn rebuild_table(&mut self, table: RawNodeId) {
        if !self.tree.blocks.tables.contains(&table) {
            self.tree.blocks.tables.push(table);
        }
        let s = structure_of(&self.tree, table);
        let rows: Vec<&Row> = s.head.iter().chain(&s.body).chain(&s.foot).collect();
        let first_line = 1 + s.top_captions.len();

        // Where each row's group ends, for a `rowspan` that closes with it.
        let mut group_end = vec![rows.len(); rows.len()];
        let mut i = rows.len();
        while i > 0 {
            i -= 1;
            let same = i + 1 < rows.len() && rows[i].group == rows[i + 1].group;
            group_end[i] = if same { group_end[i + 1] } else { i + 1 };
        }

        // The slots: `open[x]` is how many more rows column x is taken for.
        let mut open: Vec<usize> = Vec::new();
        let mut placed: Vec<(RawNodeId, TableCell, usize)> = Vec::new();
        for (y, row) in rows.iter().enumerate() {
            let mut x = 0;
            for &cell in &row.cells {
                while open.get(x).is_some_and(|&n| n > 0) {
                    x += 1;
                }
                let left = group_end[y] - y;
                let cs = span_attr(&self.tree, cell, "colspan")
                    .unwrap_or(1)
                    .clamp(1, MAX_COLSPAN);
                let rs = match span_attr(&self.tree, cell, "rowspan") {
                    Some(0) => left,
                    Some(n) => n.min(MAX_ROWSPAN).min(left),
                    None => 1,
                };
                if open.len() < x + cs {
                    open.resize(x + cs, 0);
                }
                for o in &mut open[x..x + cs] {
                    *o = rs;
                }
                let bg = |id: Option<RawNodeId>| {
                    id.and_then(|i| self.tree.nodes[i].computed_style.background_color())
                };
                placed.push((
                    cell,
                    TableCell {
                        row: (y + first_line) as i16,
                        col: (x + 1) as i16,
                        rowspan: rs as u16,
                        colspan: cs as u16,
                        under: [bg(row.group), bg(row.id)],
                        ..Default::default()
                    },
                    y,
                ));
                x += cs;
            }
            for o in &mut open {
                *o = o.saturating_sub(1);
            }
        }
        let cols = open.len();
        // A row's `height` is the least its track is (*Row heights*). A
        // percentage sizes nothing. (A row of blocks is a row of anonymous
        // cells since #2288, so its height applies like any other row's.)
        let row_heights: Vec<Option<f32>> = rows
            .iter()
            .map(|r| match r.id {
                Some(id) => match self.tree.nodes[id].computed_style.height {
                    DimensionValue::Length(h) if h >= 0.0 => Some(h),
                    _ => None,
                },
                None => None,
            })
            .collect();

        // Sections: a new one at each change of row group, and between the
        // header, body and footer.
        let mut sections = Vec::with_capacity(rows.len());
        let mut section = 0u16;
        for (y, row) in rows.iter().enumerate() {
            let part = |y: usize| match y {
                y if y < s.head.len() => 0,
                y if y < s.head.len() + s.body.len() => 1,
                _ => 2,
            };
            if y > 0 && (row.group != rows[y - 1].group || part(y) != part(y - 1)) {
                section = section.saturating_add(1);
            }
            sections.push((section, part(y) == 1));
        }

        let cs = &self.tree.nodes[table].computed_style;
        // A host's own width is its block's: the anonymous table in it is
        // as wide as its content.
        let definite = !is_host(&self.tree.nodes[table])
            && !matches!(
                cs.width,
                DimensionValue::Auto | DimensionValue::Intrinsic(_)
            );
        let fixed = cs.table_layout_fixed && definite;
        let collapse = cs.border_collapse;
        let spacing = if collapse {
            (0.0, 0.0)
        } else {
            let scale = self.tree.device_scale;
            (
                whole_device_spacing(cs.border_spacing.0, scale),
                whole_device_spacing(cs.border_spacing.1, scale),
            )
        };

        // Declared widths. Columns first, then cells of span 1; a fixed table
        // reads no row past its first.
        let mut tracks = vec![Track::Auto; cols];
        let mut x = 0;
        for &c in &s.columns {
            let mut kids = Vec::new();
            flat_children(&self.tree, c, &mut kids);
            let elements: Vec<RawNodeId> = if kids.is_empty() { vec![c] } else { kids };
            for e in elements {
                let n = self.tree.nodes[e]
                    .attributes()
                    .get("span")
                    .and_then(|v| v.trim().parse().ok())
                    .unwrap_or(1usize)
                    .max(1);
                let t = declared_track(&self.tree, e);
                for slot in tracks.iter_mut().skip(x).take(n) {
                    *slot = merge_track(*slot, t);
                }
                x += n;
            }
        }
        // A block in a row (a `<td style="display: block">`, stacked or
        // beside real cells) stands in an anonymous cell, whose width is
        // auto: the block's `width` is its own, inside that cell, and does
        // not declare the column (#2288; Chrome gives a wide table's free
        // width to that auto column, not to the declared ones).
        for (cell, slot, y) in &placed {
            let real = self.tree.nodes[*cell].computed_style.table_part == TablePart::Cell;
            if slot.colspan == 1 && (!fixed || *y == 0) && real {
                let i = slot.col as usize - 1;
                tracks[i] = merge_track(tracks[i], declared_track(&self.tree, *cell));
            }
        }
        if !fixed {
            cap_percent_tracks(&mut tracks);
        }

        if collapse {
            self.collapse_borders(table, &s, &rows, &mut placed, cols, first_line);
        } else if let Some(base) = self.tree.nodes[table]
            .table_box
            .as_mut()
            .and_then(|b| b.base.take())
        {
            if sides_of(&self.tree.nodes[table].computed_style) != base {
                write_sides(self.tree.nodes[table].computed_style.make_mut(), &base);
            }
        }

        // Captions take the whole width, above or below every row.
        let last = first_line + rows.len();
        let captions = s
            .top_captions
            .iter()
            .enumerate()
            .map(|(i, &c)| (c, i + 1))
            .chain(
                s.bottom_captions
                    .iter()
                    .enumerate()
                    .map(|(i, &c)| (c, last + i)),
            )
            .collect::<Vec<_>>();
        // A caption is outside the table box (CSS 2.2 §17.4), and so outside
        // its border and the padding that carries the outer spacing: its
        // margins take those back, on its outer side and across, and give
        // them to its inner side, where they separate the caption from the
        // rows (the fork leaves the gutters beside a caption row empty). The
        // same padding as [`Self::apply_table_style`] writes, and the border
        // the table has (none when it collapses its borders onto its cells),
        // which paint leaves off the captions ([`caption_bands`], #2394). A
        // block standing for an anonymous table keeps its border round its
        // captions: the table is inside it.
        let pads = {
            let cs = &self.tree.nodes[table].computed_style;
            let host = is_host(&self.tree.nodes[table]);
            let pad = |p: LengthPercentageValue, b: LengthPercentageValue, spacing: f32| {
                if host {
                    p.to_px() + spacing
                } else if collapse {
                    b.to_px()
                } else {
                    p.to_px() + b.to_px() + spacing
                }
            };
            [
                pad(cs.padding_top, cs.border_top_width, spacing.1),
                pad(cs.padding_right, cs.border_right_width, spacing.0),
                pad(cs.padding_bottom, cs.border_bottom_width, spacing.1),
                pad(cs.padding_left, cs.border_left_width, spacing.0),
            ]
        };
        let top_count = s.top_captions.len();
        for (i, (c, y)) in captions.into_iter().enumerate() {
            let [top, right, bottom, left] = pads;
            let outside = if i < top_count {
                [-top, -right, top, -left]
            } else {
                [bottom, -right, -bottom, -left]
            };
            let t = TableCell {
                row: y as i16,
                col: 0,
                rowspan: 1,
                colspan: (cols.max(1) + 1) as u16,
                outside,
                ..Default::default()
            };
            self.place(c, t);
        }

        let ids: Vec<RawNodeId> = placed
            .iter()
            .map(|p| p.0)
            .chain(s.top_captions.iter().copied())
            .chain(s.bottom_captions.iter().copied())
            .collect();
        for (cell, slot, _) in placed {
            self.place(cell, slot);
        }

        let prev = self.tree.nodes[table].table_box.take();
        let (base, was) = prev.map(|p| (p.base, p.placed)).unwrap_or_default();
        // A box that stopped being a cell of this table gets its own style back.
        let kept: std::collections::HashSet<_> = ids.iter().copied().collect();
        for id in was {
            if !kept.contains(&id)
                && let Some(n) = self.tree.nodes.get_mut(id)
                && n.table_cell.take().is_some()
            {
                if let Some(t) = self.tree.taffy.taffy_of_node(id) {
                    let composed = self.compose_taffy_style(id);
                    self.store_composed_taffy_style(t, composed);
                    self.tree.invalidation.layout_dirty = true;
                }
            }
        }
        self.tree.nodes[table].table_box = Some(Box::new(TableBox {
            tracks,
            definite,
            fixed,
            spacing,
            collapse,
            first_row: first_line,
            row_heights,
            sections,
            bottom_captions: s.bottom_captions.len(),
            base,
            placed: ids,
        }));
        self.sync_table_style(table);
    }

    /// Record a cell's place and write it to its Taffy style.
    fn place(&mut self, id: RawNodeId, mut slot: TableCell) {
        let node = &mut self.tree.nodes[id];
        if let Some(old) = &node.table_cell {
            slot.base = slot.base.or(old.base);
            slot.shift = old.shift;
            slot.kids_shift = old.kids_shift;
            slot.settled = old.settled;
            if old.under != slot.under {
                self.tree.damage.paint_dirty_nodes.push(id);
            }
        }
        self.tree.nodes[id].table_cell = Some(Box::new(slot));
        self.sync_table_style(id);
    }

    fn sync_table_style(&mut self, id: RawNodeId) {
        let Some(t) = self.tree.taffy.taffy_of_node(id) else {
            return;
        };
        let Ok(old) = self.tree.taffy.style(t).cloned() else {
            return;
        };
        let mut style = old.clone();
        self.apply_table_style(id, &mut style);
        if style != old {
            // What the table writes is base (`taffy_style_from_computed`
            // applies the same records); written over the stored style, as
            // it always was. A box with no overrides held its base, so what
            // the table wrote over it is its new base; one with overrides
            // has them re-recorded against the new base, which costs the
            // base's own build.
            if self.tree.taffy.style_overrides(t).is_none() {
                let _ = self.tree.taffy.set_base_style(t, style);
            } else {
                let base = self.base_taffy_style(id);
                let _ = self.tree.taffy.restyle_over_base(t, &base, style);
            }
            self.tree.invalidation.layout_dirty = true;
            self.mark_atomic_inline_dirty(id);
            self.tree.perf.bump(crate::perf::Counter::TaffyStyleChanges);
        }
    }
}
