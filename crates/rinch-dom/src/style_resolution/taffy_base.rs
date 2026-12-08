//! A box's **base** Taffy style, and the style the cascade composes from it.
//!
//! Since stage 2 of `docs/design/taffy-own-storage.md`, a box's stored Taffy
//! style is always its base with its overrides applied
//! (`node::layout_tree::overrides`). The base is a pure function of the node:
//! its computed style and the layout records it holds (a table part's place,
//! a collapsed block's estimated height, a list marker's floor), or, for a box
//! no cascaded element stands for, the constant its builder writes.
//! [`RinchDocument::base_taffy_style`] is the one place that says which, for
//! the cascade's writes (`write_taffy_style`, `rewrite_taffy_style`, both tick
//! re-syncs) and for the check that compares every stored style with it.

use crate::RinchDocument;
use crate::computed_style::PositionValue;
use crate::node::{NodeKind, OverrideSource, RawNodeId};

/// What the cascade writes for an element: its base, and the base with an
/// out-of-flow box sized from its containing block where that changed
/// anything.
pub(crate) struct ComposedTaffyStyle {
    /// The box's base style.
    pub(crate) base: taffy::Style,
    /// The base with the out-of-flow sizing applied, for a box whose
    /// `position` is `absolute` or `fixed`; `None` (the base is the style)
    /// for every other box, which is nearly all of them and pays no clone.
    pub(crate) baked: Option<taffy::Style>,
}

/// What [`RinchDocument::sync_composed_taffy_style`] did.
pub(crate) enum TaffyStyleSync {
    /// The stored style was already what the node composes to.
    Unchanged,
    /// The stored style changed; `structural` when its `display` or
    /// `position` did, which can change the IFC structure around it.
    Changed {
        /// Whether `display` or `position` changed.
        structural: bool,
    },
    /// The box had no style to compare with (Taffy refused to read one), and
    /// the composed style was written.
    Fresh,
}

impl ComposedTaffyStyle {
    /// The style to store.
    pub(crate) fn style(&self) -> &taffy::Style {
        self.baked.as_ref().unwrap_or(&self.base)
    }
}

impl RinchDocument {
    /// `node_id`'s base Taffy style (see the module docs). The node must
    /// have a box.
    pub(crate) fn base_taffy_style(&self, node_id: RawNodeId) -> taffy::Style {
        if node_id == self.tree.root_id || node_id == self.tree.html_id {
            return crate::node::fixed_root_taffy_style();
        }
        let node = &self.tree.nodes[node_id];
        if matches!(node.kind, NodeKind::Text(_)) {
            return crate::node::text_leaf_taffy_style();
        }
        if node.is_anonymous_block_box {
            let container = node
                .parent
                .expect("an anonymous block box keeps its container as its parent");
            return crate::node::anonymous_box_taffy_style(&self.tree, container);
        }
        if node.tag().is_some_and(crate::node::is_never_rendered_tag) {
            return crate::node::hidden_taffy_style();
        }
        if node.taffy_style_owned_by_contents_splice() {
            return crate::node::display_contents_taffy_style();
        }
        let mut style = self.cascaded_taffy_style(node_id);
        if let Some(height) = node.estimated_height {
            style.size.height = taffy::Dimension::length(height);
        }
        style
    }

    /// Element `node_id`'s computed style as Taffy's, with what `<body>`
    /// carries over it: the base before a collapsed block's estimated height.
    fn cascaded_taffy_style(&self, node_id: RawNodeId) -> taffy::Style {
        let mut style = self.taffy_style_from_computed(node_id);
        if node_id == self.tree.body_id {
            crate::node::body_taffy_overrides(&mut style);
        }
        style
    }

    /// What the cascade writes for `node_id`: its base, and for an
    /// out-of-flow box whose containing block is not its layout parent the
    /// base sized from that block (`out_of_flow::bake_at_style_site`, which
    /// also records on the node and the tree what it baked against, so this
    /// takes `&mut self`).
    pub(crate) fn compose_taffy_style(&mut self, node_id: RawNodeId) -> ComposedTaffyStyle {
        let node = &self.tree.nodes[node_id];
        let cascaded = node_id != self.tree.root_id
            && node_id != self.tree.html_id
            && node.is_element()
            && !node.is_anonymous_block_box
            && !node.tag().is_some_and(crate::node::is_never_rendered_tag)
            && !node.taffy_style_owned_by_contents_splice();
        if !cascaded {
            return ComposedTaffyStyle {
                base: self.base_taffy_style(node_id),
                baked: None,
            };
        }
        let estimated = node.estimated_height;
        // Only an `absolute` or `fixed` box is ever sized by the bake; every
        // other box passes through it for its bookkeeping alone.
        let positioned = matches!(
            node.box_position(),
            PositionValue::Absolute | PositionValue::Fixed
        );
        let mut base = self.cascaded_taffy_style(node_id);
        let baked = if positioned {
            // The bake reads the style before the estimated height, as it
            // always has; the height is written over whatever it sized.
            let mut baked = base.clone();
            crate::out_of_flow::bake_at_style_site(&mut self.tree, node_id, &mut baked);
            if let Some(height) = estimated {
                baked.size.height = taffy::Dimension::length(height);
            }
            Some(baked)
        } else {
            crate::out_of_flow::bake_at_style_site(&mut self.tree, node_id, &mut base);
            None
        };
        if let Some(height) = estimated {
            base.size.height = taffy::Dimension::length(height);
        }
        ComposedTaffyStyle { base, baked }
    }

    /// Store what [`Self::compose_taffy_style`] gave: the base, or the baked
    /// style with the fields the bake changed recorded as out-of-flow
    /// overrides. Every override the box held before is dropped.
    pub(crate) fn store_composed_taffy_style(
        &mut self,
        taffy_id: taffy::NodeId,
        composed: ComposedTaffyStyle,
    ) {
        let _ = match composed.baked {
            None => self.tree.taffy.set_base_style(taffy_id, composed.base),
            Some(baked) => self.tree.taffy.set_style_over_base(
                taffy_id,
                &composed.base,
                baked,
                OverrideSource::OutOfFlow,
            ),
        };
    }

    /// Keep the stored style, which a comparison found already equal to
    /// what [`Self::compose_taffy_style`] gave (`calc()`s resolved), and
    /// record what it holds over the new base. A box with no overrides and
    /// nothing baked holds nothing over it, which is nearly every box.
    pub(crate) fn keep_stored_over_composed(
        &mut self,
        taffy_id: taffy::NodeId,
        composed: &ComposedTaffyStyle,
    ) {
        if composed.baked.is_none() && self.tree.taffy.style_overrides(taffy_id).is_none() {
            return;
        }
        let source = composed
            .baked
            .is_some()
            .then_some(OverrideSource::OutOfFlow);
        let _ = self
            .tree
            .taffy
            .rebase_overrides(taffy_id, &composed.base, source);
    }

    /// Bring `node_id`'s stored Taffy style up to what it composes to now
    /// ([`Self::compose_taffy_style`]): written only when it differs, since a
    /// write marks Taffy's caches dirty up the ancestor chain, and a
    /// paint-only change (a `:hover` colour, a transition frame of `opacity`)
    /// must not cost a compute. The one copy of this step, for the cascade
    /// (`write_taffy_style`) and both tick re-syncs.
    ///
    /// A `Calc` layout value is stored resolved (`resolve_layout_calcs`) but
    /// composed as its length part, so it is compared resolved the same way
    /// (#767; see `taffy_style_for_compare`). A spliced `display: contents`
    /// wrapper composes to `sync_display_contents`'s style, so it is compared
    /// like with like: `to_taffy_style` maps `contents` to `Display::Flex`,
    /// and comparing that with the stored `Display::None` made every restyle
    /// of every wrapper — `rsx!` emits one per reactive text and per
    /// if/for/match/component site — look like a display change and re-run
    /// the whole-document structural pass.
    pub(crate) fn sync_composed_taffy_style(
        &mut self,
        node_id: RawNodeId,
        taffy_id: taffy::NodeId,
    ) -> TaffyStyleSync {
        let composed = self.compose_taffy_style(node_id);
        let style = composed.style();
        let compared = self.taffy_style_for_compare(node_id, taffy_id, style);
        let Ok(stored) = self.tree.taffy.style(taffy_id) else {
            self.store_composed_taffy_style(taffy_id, composed);
            return TaffyStyleSync::Fresh;
        };
        if stored == compared.as_ref().unwrap_or(style) {
            // Nothing is written; but what the stored style holds over the
            // base is re-recorded against the new one.
            self.keep_stored_over_composed(taffy_id, &composed);
            return TaffyStyleSync::Unchanged;
        }
        let structural = stored.display != style.display || stored.position != style.position;
        self.store_composed_taffy_style(taffy_id, composed);
        TaffyStyleSync::Changed { structural }
    }
}
