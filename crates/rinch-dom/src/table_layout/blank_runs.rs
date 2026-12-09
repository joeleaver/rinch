//! The white space between a table's rows and cells, which generates no box.

use crate::RinchDocument;
use crate::computed_style::values::DisplayValue;
use crate::computed_style::values::TablePart;
use crate::node::{OverrideSource, RawNodeId};

impl RinchDocument {
    /// Drop the tables that died or stopped being tables, and hide the blank
    /// runs between the rows and cells of the rest ([`Self::hide_blank_runs`]),
    /// before the root compute.
    pub(crate) fn tidy_tables(&mut self) {
        if self.tree.blocks.tables.is_empty() {
            return;
        }
        let nodes = &self.tree.nodes;
        self.tree.blocks.tables.retain(|&id| {
            nodes
                .get_live(id)
                .is_some_and(|n| n.computed_style.table_part == TablePart::Table)
        });
        for i in 0..self.tree.blocks.tables.len() {
            let id = self.tree.blocks.tables[i];
            self.hide_blank_runs(id);
        }
    }

    /// The white space between a table's rows and cells generates no box
    /// (css-tables-3 §3.9). The IFC pass mints an anonymous block box around
    /// it, as around any run in a grid, which would be a stray grid item.
    /// Undo [`Self::hide_blank_runs`] for a block that stops standing for a
    /// table: its text runs are anonymous blocks again, shown whatever they
    /// hold (one blank then is no longer blank).
    pub(super) fn show_blank_runs(&mut self, table: RawNodeId) {
        let boxes: Vec<RawNodeId> = self.tree.nodes[table].run_boxes.clone();
        for b in boxes {
            let Some(t) = self.tree.taffy.taffy_of_node(b) else {
                continue;
            };
            if let Ok(old) = self.tree.taffy.style(t).cloned()
                && old.display == taffy::Display::None
            {
                let mut st = old;
                st.display = taffy::Display::Block;
                let _ = self
                    .tree
                    .taffy
                    .override_style(t, OverrideSource::Display, st);
                self.tree.invalidation.layout_dirty = true;
            }
        }
    }

    fn hide_blank_runs(&mut self, table: RawNodeId) {
        let mut parts = vec![table];
        let mut boxes = Vec::new();
        while let Some(p) = parts.pop() {
            let n = &self.tree.nodes[p];
            boxes.extend(n.run_boxes.iter().copied());
            parts.extend(n.children.iter().copied().filter(|&c| {
                let cs = &self.tree.nodes[c].computed_style;
                cs.table_part.is_row_like()
                    || (cs.display == DisplayValue::Contents && cs.table_part == TablePart::None)
            }));
        }
        for b in boxes {
            let Some(n) = self.tree.nodes.get_live(b) else {
                continue;
            };
            let blank = n.run_members.iter().all(|&m| {
                let m = &self.tree.nodes[m];
                m.text_content()
                    .is_some_and(|t| t.chars().all(char::is_whitespace))
            });
            if let (true, Some(t)) = (blank, self.tree.taffy.taffy_of_node(n.id))
                && let Ok(old) = self.tree.taffy.style(t).cloned()
                && old.display != taffy::Display::None
            {
                let mut st = old;
                st.display = taffy::Display::None;
                let _ = self
                    .tree
                    .taffy
                    .override_style(t, OverrideSource::Display, st);
            }
        }
    }
}
