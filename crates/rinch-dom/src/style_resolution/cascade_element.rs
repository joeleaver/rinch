//! Cascading one element: matching its rules (or keeping the ones it
//! matched last time) and computing its Stylo style, with its animation
//! samples when it has some.

use selectors::Element as _;
use servo_arc::Arc as ServoArc;
use style::LocalName;
use style::computed_value_flags::ComputedValueFlags;
use style::context::CascadeInputs;
use style::properties::{AnimationDeclarations, ComputedValues, FirstLineReparenting};
use style::rule_cache::RuleCacheConditions;
use style::rule_tree::StrongRuleNode;
use style::shared_lock::StylesheetGuards;
use style::stylist::Stylist;

use super::animated_cascade::{BaseStyle, BeforeChange, CascadeSamples};
use super::cascade_sharing::{CascadeKey, shareable};

use crate::RinchDocument;
use crate::node::RawNodeId;
use crate::transition::{AnimatableValue, TransitionProperty};

impl RinchDocument {
    /// Cascade `node_id` against `parent_style` (and `layout_parent_style`,
    /// what Stylo's adjuster blockifies against), store the result as its
    /// primary style and queue it for the Taffy sync. `reuse` is the rule
    /// node and cascade-input flags of its last match when only an inherited
    /// value changed (see `resolve_styles_recursive`); `None` matches afresh.
    pub(super) fn cascade_element(
        &mut self,
        node_id: RawNodeId,
        reuse: Option<(StrongRuleNode, ComputedValueFlags)>,
        parent_style: &Option<ServoArc<ComputedValues>>,
        layout_parent_style: &Option<ServoArc<ComputedValues>>,
    ) -> ServoArc<ComputedValues> {
        use selectors::matching::{
            MatchingContext, MatchingForInvalidation, MatchingMode, NeedsSelectorFlags,
            SelectorCaches, VisitedHandlingMode,
        };
        use style::applicable_declarations::ApplicableDeclarationList;
        use style::stylist::RuleInclusion;

        use crate::stylo_impl::RinchNode;

        self.rebase_stops_for_cascade(node_id);

        // Create the RinchNode wrapper for Stylo
        let rinch_node = RinchNode::new(node_id, &self.tree);

        // Set up matching context
        let guard = self.tree.guard.read();
        let guards = StylesheetGuards::same(&guard);

        // The rule node: the one the last match built (`reuse`, above),
        // or a fresh match.
        let recascaded = reuse.is_some();
        let (rule_node, cascade_input_flags) = match reuse {
            Some(kept) => {
                self.tree
                    .perf
                    .bump(crate::perf::Counter::ElementsRecascaded);
                kept
            }
            None => {
                self.tree.perf.bump(crate::perf::Counter::ElementsCascaded);
                self.tree.nodes[node_id].inline_style_unmatched.set(false);
                let mut selector_caches = SelectorCaches::default();
                // The bloom filter holds this node's ancestors (the walk
                // pushes each element before descending into it), so a
                // descendant combinator whose ancestor compounds no
                // ancestor carries is rejected without walking the chain.
                // Selector flags are recorded: they are how an insertion
                // or removal knows which siblings a structural selector
                // ties to it (`child_list_invalidation.rs`).
                let mut matching_context = MatchingContext::new_for_visited(
                    MatchingMode::Normal,
                    Some(&*self.style_bloom),
                    &mut selector_caches,
                    VisitedHandlingMode::AllLinksUnvisited,
                    self.stylist.quirks_mode(),
                    NeedsSelectorFlags::Yes,
                    MatchingForInvalidation::No,
                );

                // Collect applicable declarations
                let mut applicable_declarations = ApplicableDeclarationList::new();

                // Get the style attribute (already parsed and cached)
                let style_attribute = rinch_node
                    .node()
                    .style_attribute_cache
                    .as_ref()
                    .map(|arc| arc.borrow_arc());

                self.stylist.push_applicable_declarations(
                    rinch_node,
                    None, // pseudo_element
                    style_attribute,
                    None,               // smil_override
                    Default::default(), // animation_declarations
                    RuleInclusion::All,
                    &mut applicable_declarations,
                    &mut matching_context,
                );

                // Build rule node from applicable declarations
                let rule_node = self
                    .stylist
                    .rule_tree()
                    .compute_rule_node(&mut applicable_declarations, &guards);
                (rule_node, matching_context.extra_data.cascade_input_flags)
            }
        };

        // Re-derived by this cascade and the pseudo passes below: each
        // `attr()` they substitute sets it (`TElement::get_attr`).
        self.tree.nodes[node_id].content_reads_attrs.set(false);

        // Cascade to compute final styles
        let parents = (parent_style.as_deref(), layout_parent_style.as_deref());

        // An element whose cascade inputs equal an earlier element's takes
        // that element's style, and the cascade is not run
        // (`cascade_sharing`). A list marker is a pseudo-element node and
        // stays out.
        let key = (!self.tree.nodes[node_id].is_pseudo_element).then(|| CascadeKey {
            rules: rule_node.clone(),
            parent: parent_style.clone(),
            layout_parent: layout_parent_style.clone(),
            flags: cascade_input_flags,
            tag: LocalName::from(self.tree.nodes[node_id].tag().unwrap_or_default()),
            is_root: rinch_node.is_root(),
        });
        let computed = match key.as_ref().and_then(|k| self.tree.cascade_sharing.get(k)) {
            Some(shared) => shared,
            None => {
                let computed = cascade_rules(
                    &self.stylist,
                    &self.device_params,
                    &mut self.font_cx,
                    rinch_node,
                    rule_node.clone(),
                    cascade_input_flags,
                    &guards,
                    parents,
                );
                if let Some(key) = key
                    && shareable(
                        &computed,
                        self.tree.nodes[node_id].content_reads_attrs.get(),
                    )
                {
                    self.tree
                        .cascade_sharing
                        .insert(key, computed.clone(), self.tree.nodes.len());
                }
                computed
            }
        };

        // A node running a `color` / `font-size` transition or animation
        // is cascaded once more, with its samples at Stylo's animation and
        // transition levels (#777, #787; `animated_cascade.rs`). That one
        // is its primary style — what its children inherit and its own
        // `em` lengths resolve against — and the rules-only style above is
        // kept beside it as `base_style`, for the transition diff and the
        // keyframes' underlying values. Two map lookups for every other
        // node, and nothing while no animation runs anywhere.
        let samples = if self.tree.animations.active_animations.is_empty()
            && self.tree.animations.active_transitions.is_empty()
        {
            None
        } else {
            let now = self.animation_now_ms();
            let s = self.cascade_samples(node_id, now);
            (!s.is_empty()).then_some((s, now))
        };
        let (computed, base_style) = match samples {
            None => (computed, None),
            Some((samples, sampled_at_ms)) => {
                let with_samples =
                    self.rules_with(&rule_node, &self.sample_blocks(&samples), &guards);
                let animated = cascade_rules(
                    &self.stylist,
                    &self.device_params,
                    &mut self.font_cx,
                    rinch_node,
                    with_samples,
                    cascade_input_flags,
                    &guards,
                    parents,
                );
                let base = BaseStyle {
                    style: computed,
                    samples,
                    sampled_at_ms,
                };
                (animated, Some(Box::new(base)))
            }
        };
        let cascaded_with_samples = base_style.is_some();
        let before = std::mem::replace(&mut self.tree.nodes[node_id].base_style, base_style);
        if cascaded_with_samples || before.is_some() {
            // The first cascade before a sync replaces the style that sync
            // compares against (#3919).
            self.tree
                .animations
                .before_change
                .entry(node_id)
                .or_insert_with(|| before.as_deref().map(BeforeChange::from));
        }
        if !self.tree.animations.before_change.is_empty() {
            // A match that found the rules there were changes nothing.
            let by_the_same_rules = recascaded || {
                let node = &self.tree.nodes[node_id];
                let data = node.stylo_element_data.borrow();
                let old = match &before {
                    Some(b) => Some(&b.style),
                    None => data.as_ref().and_then(|d| d.styles.get_primary()),
                };
                let new = node.base_style.as_ref().map_or(&computed, |b| &b.style);
                old.is_some_and(|old| old.rules == new.rules)
            };
            if by_the_same_rules {
                self.tree.animations.recascaded.insert(node_id);
            }
        }

        // Store the computed style in the node's ElementData
        {
            let mut data = self.tree.nodes[node_id].stylo_element_data.ensure();
            data.styles.primary = Some(computed.clone());
        }

        // Mark this node as needing Taffy sync (style was recomputed)
        self.tree.invalidation.style_dirty_nodes.push(node_id);

        computed.clone()
    }

    /// `rules` with the declarations of `samples` at Stylo's animation and
    /// transition levels.
    fn rules_with(
        &self,
        rules: &StrongRuleNode,
        samples: &AnimationDeclarations,
        guards: &StylesheetGuards<'_>,
    ) -> StrongRuleNode {
        use style::rule_tree::{CascadeLevel, CascadeOrigin};
        use style::stylesheets::layer_rule::LayerOrder;
        let mut rules = rules.clone();
        let mut important_rules_changed = false;
        for (origin, block) in [
            (CascadeOrigin::Transitions, &samples.transitions),
            (CascadeOrigin::Animations, &samples.animations),
        ] {
            if let Some(n) = self.stylist.rule_tree().update_rule_at_level(
                CascadeLevel::new(origin),
                LayerOrder::root(),
                block.as_ref().map(|b| b.borrow_arc()),
                &rules,
                guards,
                &mut important_rules_changed,
            ) {
                rules = n;
            }
        }
        rules
    }

    /// What `node_id`'s rules give it where each property of `values`, which
    /// it inherits, is that value and not what it inherits now: `em` lengths
    /// and `currentcolor` follow. Nothing is stored. `None` for a node that
    /// was never cascaded.
    pub(super) fn cascade_with_inherited(
        &mut self,
        node_id: RawNodeId,
        values: &[(TransitionProperty, AnimatableValue)],
    ) -> Option<ServoArc<ComputedValues>> {
        let (rules, flags) = {
            let node = &self.tree.nodes[node_id];
            let data = node.stylo_element_data.borrow();
            let style = match &node.base_style {
                Some(base) => &base.style,
                None => data.as_ref()?.styles.get_primary()?,
            };
            (style.rules.clone()?, style.flags.for_cascade_inputs())
        };
        let parent = self.find_parent_computed_style(node_id);
        let layout_parent = self.layout_parent_style(node_id, parent.as_ref());
        self.tree
            .perf
            .bump(crate::perf::Counter::ElementsRecascaded);
        let samples = CascadeSamples {
            transitions: values.to_vec(),
            ..Default::default()
        };
        let guard = self.tree.guard.read();
        let guards = StylesheetGuards::same(&guard);
        let with_samples = self.rules_with(&rules, &self.sample_blocks(&samples), &guards);
        Some(cascade_rules(
            &self.stylist,
            &self.device_params,
            &mut self.font_cx,
            crate::stylo_impl::RinchNode::new(node_id, &self.tree),
            with_samples,
            flags,
            &guards,
            (parent.as_deref(), layout_parent.as_deref()),
        ))
    }
}

/// The style `rules` give `node` below `parents`, its parent's style and its
/// layout parent's.
///
/// A cascade that resolved `ex`/`ch`/`cap`/`ic` against a font this document
/// had not measured yet got Stylo's fallbacks: measure it and cascade again,
/// which now hits (#2422, `crate::font_metrics`).
#[allow(clippy::too_many_arguments)] // Fields of a document borrowed apart.
fn cascade_rules(
    stylist: &Stylist,
    device_params: &crate::dom_impl::DeviceParams,
    font_cx: &mut parley::FontContext,
    node: crate::stylo_impl::RinchNode<'_>,
    rules: StrongRuleNode,
    flags: ComputedValueFlags,
    guards: &StylesheetGuards<'_>,
    (parent, layout_parent): (Option<&ComputedValues>, Option<&ComputedValues>),
) -> ServoArc<ComputedValues> {
    let inputs = CascadeInputs {
        rules: Some(rules),
        visited_rules: None,
        flags,
        // Not `STARTING_STYLE`: `@starting-style` rules stay out, as
        // `IncludeStartingStyle::No` kept them before.
        included_cascade_flags: style::rule_tree::RuleCascadeFlags::empty(),
    };
    loop {
        let mut rule_cache_conditions = RuleCacheConditions::default();
        let computed = stylist.cascade_style_and_visited(
            Some(node),
            None, // pseudo
            &inputs,
            guards,
            parent,
            layout_parent,
            FirstLineReparenting::No,
            &Default::default(), // try_tactic (PositionTryFallbacksTryTactic)
            None,                // rule_cache
            &mut rule_cache_conditions,
            &mut Default::default(), // tree_counting_caches
        );
        if !device_params.font_metrics.resolve_pending(font_cx) {
            return computed;
        }
    }
}
