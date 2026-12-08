//! The style check: every box's stored Taffy style is its base with its
//! overrides applied (`docs/design/taffy-own-storage.md` stage 2).
//!
//! Part of [`RinchDocument::tree_check_verdict`], so it runs after every
//! layout in every test under `RINCH_TREE_CHECK=1`. A violation names a write
//! that went around `LayoutTree`'s style API (a base field rewritten as if it
//! were an override, an override not recorded), an atomic inline's pin left in
//! place past its measure, or a stored style gone stale against the node it is
//! built from.

use crate::RinchDocument;
use crate::node::{LayoutBox, LayoutBoxKind, NodeKind};

/// The names of the fields where `a` and `b` differ.
///
/// Every field of `taffy::Style` is named here by hand: a field a Taffy bump
/// adds must be added too, or a difference in it is reported only as "a field
/// this list does not name".
fn differing_fields(a: &taffy::Style, b: &taffy::Style) -> Vec<&'static str> {
    let mut out = Vec::new();
    macro_rules! fields {
        ($($f:ident),* $(,)?) => {
            $(if a.$f != b.$f { out.push(stringify!($f)); })*
        };
    }
    fields!(
        display,
        item_is_table,
        item_is_replaced,
        box_sizing,
        direction,
        overflow,
        scrollbar_width,
        contain,
        float,
        clear,
        position,
        inset,
        size,
        min_size,
        max_size,
        aspect_ratio,
        margin,
        padding,
        border,
        align_items,
        align_self,
        justify_items,
        proportional_column_sizing,
        fill_max_content,
        table_rows,
        justify_self,
        stretch_past_max_width,
        normal_aligns_as_start,
        table_row_baseline,
        align_content,
        justify_content,
        gap,
        text_align,
        flex_direction,
        flex_wrap,
        flex_basis,
        flex_grow,
        flex_shrink,
        grid_template_rows,
        grid_template_columns,
        grid_auto_rows,
        grid_auto_columns,
        grid_auto_flow,
        grid_template_areas,
        grid_template_column_names,
        grid_template_row_names,
        grid_row,
        grid_column,
    );
    if out.is_empty() {
        out.push("a field this list does not name");
    }
    out
}

impl RinchDocument {
    /// Every box whose stored Taffy style is not its base with its overrides
    /// applied, one line each (`S style …`), naming the box, the fields that
    /// differ and the sources of its overrides.
    ///
    /// Only boxes of nodes in the document are checked (a measure leaf goes
    /// with its IFC root): a detached subtree is not laid out and was never
    /// cascaded, so its elements still hold the style they were made with.
    pub fn taffy_style_violations(&self) -> Vec<String> {
        let mut out = Vec::new();
        for b in self.tree.taffy.boxes() {
            let node = match b.id.kind() {
                LayoutBoxKind::Node(id) | LayoutBoxKind::MeasureLeaf(id) => id,
            };
            if self.is_in_document(node) {
                self.check_box_style(b, &mut out);
            }
        }
        out
    }

    fn check_box_style(&self, b: &LayoutBox, out: &mut Vec<String>) {
        let taffy = &self.tree.taffy;
        let Ok(stored) = taffy.style(b.id.view_node()) else {
            return;
        };
        let mut atomic = false;
        let (what, base) = match b.id.kind() {
            LayoutBoxKind::MeasureLeaf(root) => (
                format!("the measure leaf of {root:?}"),
                crate::node::measure_leaf_taffy_style(),
            ),
            LayoutBoxKind::Node(id) => {
                let node = &self.tree.nodes[id];
                atomic = node.display_mode.is_atomic_inline();
                let what = match &node.kind {
                    NodeKind::Text(_) => format!("text leaf {id:?}"),
                    _ if node.is_anonymous_block_box => format!("anonymous box {id:?}"),
                    _ => format!("<{}> {id:?}", node.tag().unwrap_or("?")),
                };
                (what, self.base_taffy_style(id))
            }
        };
        let overrides = taffy.style_overrides(b.id.view_node());
        let expected = match overrides {
            Some(o) => o.applied_to(&base),
            None => base,
        };
        if *stored == expected {
            return;
        }
        let sources = overrides.map_or_else(Vec::new, |o| o.source_names());
        out.push(format!(
            "S style {what}: its stored Taffy style is not its base with its overrides \
             (from {}): {} differ{}",
            if sources.is_empty() {
                "none".to_string()
            } else {
                sources.join(", ")
            },
            differing_fields(stored, &expected).join(", "),
            if atomic {
                " (an atomic inline: a pin left in place past its measure?)"
            } else {
                ""
            },
        ));
    }
}

#[cfg(test)]
#[path = "style_check_tests.rs"]
mod tests;
