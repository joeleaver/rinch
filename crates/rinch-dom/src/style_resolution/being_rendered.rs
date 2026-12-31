//! Whether an element is **being rendered** (css-transitions-1 §3,
//! css-animations-1 §3), and the transitions and animations a subtree
//! cancels or restarts when it stops or starts being rendered.

use crate::RinchDocument;
use crate::node::NodeTree;
use crate::node::RawNodeId;

impl RinchDocument {
    /// Whether a transition may be **started** on `node_id` by this cascade.
    ///
    /// css-transitions-1 §3 defines a before-change style only for an element
    /// that is *being rendered*, so an element that is not being rendered has
    /// none and no transition starts for it — and its before-change style, were
    /// one needed, would be its after-change style. A `display: none` element is
    /// not being rendered, and neither is anything inside one (issue #703).
    ///
    /// Four things are asked, and each answers a case the others do not:
    ///
    /// - `old_display` — the node's own display **before** this cascade. This is
    ///   the one that says "it was hidden, and is being shown now": a single
    ///   class write can un-hide a box and retarget it at once, and at that
    ///   cascade the new display already reads `block`.
    /// - `new_display` — its display **after**. An element that is about to stop
    ///   being rendered starts nothing either; the cancel in the caller then
    ///   takes away whatever was already running.
    /// - every ancestor's current `display`, because `display` does not inherit:
    ///   a box under a hidden wrapper computes `display: block` and its own
    ///   style says nothing about whether it is rendered. rinch caches no
    ///   rendered bit — `read_layout_results` learns this by recursion, in
    ///   `zero_subtree_layout` — so the chain is walked.
    /// - `was_hidden`, the nodes this cascade has already found hidden. The
    ///   cascade pushes parents before children, so an ancestor restyled on this
    ///   same pass is carrying its *new* display by the time a descendant is
    ///   reached; without this list an ancestor shown and a descendant
    ///   retargeted by one class write would look rendered-all-along.
    ///
    /// # Cost
    ///
    /// O(depth), and only at the one site where the answer can change an
    /// outcome: after `diff_animatable` has found an animatable difference on a
    /// node that declares a `transition`. A node with neither never walks.
    ///
    /// `was_hidden` is a linear `Vec::contains` per ancestor step, so the pass
    /// as a whole is O(transitioning dirty nodes x depth x hidden dirty nodes).
    /// That product is the one shape worth naming, since "almost always none"
    /// says nothing about what happens when it is not: measured at **depth 50
    /// with 2000 hidden nodes restyled in the same pass** — 54,027,000
    /// comparisons over 27,000 ancestor steps — 6.560ms against 6.549ms with the
    /// walk stubbed out, i.e. still inside the noise. A `HashSet` would trade
    /// that for an allocation on every cascade that hides anything, which is the
    /// common case; the `Vec` is the right shape until a profile says otherwise.
    ///
    /// Two notes for anyone re-measuring. The hidden nodes must come **first in
    /// document order**, or DFS leaves `was_hidden` empty while the visible
    /// boxes are processed and the scan is never exercised at all — the numbers
    /// then look flat for the wrong reason. And the comparison has to be against
    /// the walk *stubbed*, not against `main`: deleting the gate changes which
    /// transitions start, which changes the work downstream of it.
    ///
    /// The numbers above were taken before the walk had a second caller. It is
    /// [`Self::ancestors_are_rendered`] now, shared with
    /// [`Self::animation_is_rendered`] (#747), which has its own site and its
    /// own guard — a node that declares no `animation` and has none running
    /// never walks either — so this function's own cost is unchanged; what the
    /// *pass* costs is the sum of two independently guarded sets of nodes.
    pub(super) fn is_rendered_for_transition(
        tree: &NodeTree,
        node_id: RawNodeId,
        old_display: crate::computed_style::DisplayValue,
        new_display: crate::computed_style::DisplayValue,
        was_hidden: &[RawNodeId],
    ) -> bool {
        use crate::computed_style::DisplayValue;
        if matches!(old_display, DisplayValue::None) || matches!(new_display, DisplayValue::None) {
            return false;
        }
        Self::ancestors_are_rendered(tree, node_id, was_hidden)
    }

    /// Whether every ancestor of `node_id` is being rendered — the walk half of
    /// [`Self::is_rendered_for_transition`], shared with the animation gate.
    ///
    /// `display` does not inherit, so this cannot be read off one field: a box
    /// under a hidden wrapper computes `display: block` and says nothing about
    /// it. The chain is read from `computed_style`, which for an ancestor
    /// already restyled on this pass holds its **new** display (the cascade
    /// pushes parents before children).
    ///
    /// `was_hidden` names the nodes this cascade found hidden **before** the
    /// change, and it is what makes the two callers different questions rather
    /// than one. A transition asks "was this being rendered *before* the
    /// change", so an ancestor un-hidden on this same pass must still count as
    /// hidden — pass the list. An animation asks "is this being rendered
    /// *now*", which the ancestors' post-cascade `display` answers on its own —
    /// pass `&[]`, or an ancestor that has just been shown would refuse the
    /// animation it is meant to be restarting.
    pub(crate) fn ancestors_are_rendered(
        tree: &NodeTree,
        node_id: RawNodeId,
        was_hidden: &[RawNodeId],
    ) -> bool {
        use crate::computed_style::DisplayValue;
        let mut current = tree.nodes.get(node_id).and_then(|n| n.parent);
        while let Some(id) = current {
            let Some(node) = tree.nodes.get_live(id) else {
                break;
            };
            if matches!(node.computed_style.display, DisplayValue::None) || was_hidden.contains(&id)
            {
                return false;
            }
            current = node.parent;
        }
        true
    }

    /// Whether `node_id` may run a `@keyframes` animation after this cascade.
    ///
    /// css-animations-1 §3: "the element is not being rendered" means no
    /// animation effect — the animation does not merely stop being *visible*,
    /// it stops existing, and showing the element again starts a new one from
    /// the beginning. That is `display: none` on the element itself or on any
    /// ancestor; `visibility: hidden` is **not** it (such a box is generated,
    /// laid out and rendered, merely invisible), and neither is a box scrolled
    /// or clipped out of view.
    ///
    /// The question is asked of the state **after** the cascade — "is it
    /// rendered now" — which is why there is no `old_display` parameter and no
    /// `was_hidden` list. That is the whole difference from
    /// [`Self::is_rendered_for_transition`], whose §3 clause is about the
    /// before-change style and therefore about the state *before*.
    pub(super) fn animation_is_rendered(
        tree: &NodeTree,
        node_id: RawNodeId,
        new_display: crate::computed_style::DisplayValue,
    ) -> bool {
        if matches!(new_display, crate::computed_style::DisplayValue::None) {
            return false;
        }
        Self::ancestors_are_rendered(tree, node_id, &[])
    }

    /// Cancel every transition running on `node_id` or anything below it.
    ///
    /// Iterative, like [`RinchDocument::detach_subtree_styles`] — a deep subtree
    /// must not overflow the stack. Unlike that helper this clears **only**
    /// `active_transitions`: `has_been_styled` is left alone because
    /// [`Self::is_rendered_for_transition`] is what refuses a hidden node's
    /// transitions, and `active_animations` belongs to
    /// [`Self::cancel_animations_in_subtree`], because the two are dropped
    /// under different conditions — a transition is cancelled *and never restarted*,
    /// an animation is cancelled and started afresh when the element is
    /// rendered again.
    ///
    /// A descendant's own cascade need not run, neither now nor when the
    /// subtree is shown, and its `ComputedStyle` has the last sample in it.
    /// So each one cancelled, here and in the animations' twin, is cascaded
    /// again this frame (`Animations::animated_recascade`), which leaves the
    /// value its rules give (#3984). Until then a box hidden half way through
    /// a transition was shown again half way, for good, and a keyframe stop
    /// left to the element started from the sample.
    pub(super) fn cancel_transitions_in_subtree(&mut self, node_id: RawNodeId) {
        let mut stack = vec![node_id];
        while let Some(id) = stack.pop() {
            let animations = &mut self.tree.animations;
            if animations.active_transitions.remove(&id).is_some() {
                animations.animated_recascade.push(id);
            }
            if let Some(node) = self.tree.nodes.get(id) {
                stack.extend(node.children.iter().copied());
            }
        }
    }

    /// Drop every animation running on `node_id` or anything below it, because
    /// the subtree has stopped being rendered (issue #747).
    ///
    /// The whole subtree, unconditionally: everything under a `display: none`
    /// box is not being rendered either, whatever its own `display` computes to.
    ///
    /// Dropping rather than parking is what the spec asks for — a hidden
    /// element has no animation effect at all, and is shown again with a *new*
    /// animation from t=0 — and it is also the only thing the desktop shell can
    /// see: `rinch/src/app/about_to_wait.rs` decides whether to schedule
    /// another frame from whether `tree.animations.active_animations` holds a running
    /// animation, so a running entry parked here would keep an app rendering
    /// at full rate with nothing on screen moving. [`Self::restart_animations_in_subtree`] is the other half.
    pub(super) fn cancel_animations_in_subtree(&mut self, node_id: RawNodeId) {
        let mut stack = vec![node_id];
        while let Some(id) = stack.pop() {
            let animations = &mut self.tree.animations;
            if animations.active_animations.remove(&id).is_some() {
                animations.animated_recascade.push(id);
            }
            if !animations.finished_animations.is_empty() {
                animations.finished_animations.remove(&id);
            }
            if let Some(node) = self.tree.nodes.get(id) {
                stack.extend(node.children.iter().copied());
            }
        }
    }

    /// Start the animations of every **descendant** of `node_id` that is being
    /// rendered again, from t=0 (issue #747).
    ///
    /// The mirror of [`Self::cancel_animations_in_subtree`], and it has to
    /// exist rather than being left to the ordinary cascade, because a node
    /// shown by an *ancestor* need not be re-cascaded at all: `set_style`'s
    /// `invalidate_inline_style` drops the cached Stylo data of the node it was
    /// written to and of nothing else, so a panel un-hidden with
    /// `set_style("display", "block")` re-cascades the panel alone. Without
    /// this the drop would be one-way — a `Loader` in a closed panel would stop
    /// spinning on the way in and never start again on the way out.
    ///
    /// `node_id` itself is deliberately **not** walked: it is being cascaded
    /// right now, and the animation block in `apply_stylo_styles_to_taffy` has
    /// already restarted it by the time this runs.
    ///
    /// Restart, not resume: `start_animations` finds no existing entry of that
    /// name (the hide dropped it) and mints one with `start_time_ms = now`,
    /// which is what a browser does. An animation that is somehow *still*
    /// running under here — a subtree hidden and shown within one cascade — is
    /// found by name and kept at its own start time rather than jerked back to
    /// zero.
    ///
    /// The walk stops at any box whose own `display` is `none`: that one is
    /// still not being rendered, and neither is anything under it. It does
    /// **descend** past the direct children, which needs saying because nothing
    /// forces it to — a version that did not passed the whole suite until
    /// `showing_a_panel_restarts_a_spinner_three_levels_down` was written for it,
    /// and every real overlay is several levels deep.
    ///
    /// # A staleness this inherits rather than introduces
    ///
    /// The walk runs on the **parent's** cascade, and the cascade pushes parents
    /// before children — so every descendant it visits is still carrying the
    /// `computed_style` it had *before* this pass. `start_animations` extracts
    /// keyframe stops from that, so an `em`, `rem` or `currentcolor` in a
    /// keyframe resolves against the stale basis. When the descendant's own
    /// cascade runs later on the same pass — a class write that un-hides its
    /// wrapper and also changes its font-size, or any full restyle — that
    /// cascade re-extracts the stops from its new style (`start_animations`
    /// refreshes a kept animation whenever its stops' inputs moved, #766), so
    /// the basis comes out right: `width: 1em` keyframes on a box whose
    /// `font-size` goes 10px → 40px give `40..400`. A descendant whose own
    /// cascade does not run keeps the basis the walk saw, which is its current
    /// style unless something else changed it in the same pass.
    ///
    /// # Cost
    ///
    /// O(subtree), on a cascade that has just changed a box from `none` to
    /// rendered — which forces a full layout and paint of that same subtree, so
    /// the walk is not the expensive half of what this change costs. There is
    /// deliberately no "does anything under here animate" guard, because there
    /// is no answer to that question cheaper than the walk itself.
    pub(super) fn restart_animations_in_subtree(
        &mut self,
        node_id: RawNodeId,
        current_time_ms: f64,
    ) {
        use crate::computed_style::DisplayValue;

        let mut stack: Vec<RawNodeId> = match self.tree.nodes.get(node_id) {
            Some(node) => node.children.to_vec(),
            None => return,
        };
        let mut active_animations = std::mem::take(&mut self.tree.animations.active_animations);
        let mut finished_animations = std::mem::take(&mut self.tree.animations.finished_animations);
        // Nodes whose restarted sample can change their text measure. The
        // cascade of a node shown by an ancestor need not run, so its own
        // `animated_text_measure` check does not either (#763).
        //
        // An earlier revision of this comment called the loop below
        // "redundant, measured", because deleting it failed no test. That was
        // true and the reason given for it was false: the structural pass a
        // `none` → rendered crossing runs does **not** re-measure everything,
        // because an atomic inline is measured out of Taffy's cache (#784). So
        // the rule it was said to rest on did not hold at all for text inside
        // an `inline-block`. With that hole closed in `ifc/`, deleting this
        // loop fails `a_paused_font_size_animation_in_a_panel_shown_inline_
        // resizes_its_inline_block` — measured, 318x80 against a 159x40
        // reference — and **only** that one: the class route re-cascades the
        // span itself and never needed this loop.
        let mut remeasure = Vec::new();
        let mut restarted = Vec::new();

        while let Some(id) = stack.pop() {
            let Some(node) = self.tree.nodes.get_live(id) else {
                continue;
            };
            if matches!(node.computed_style.display, DisplayValue::None) {
                continue;
            }
            stack.extend(node.children.iter().copied());
            if node.animation_specs().is_empty() {
                continue;
            }

            let specs = self.tree.nodes[id].animation_specs().to_vec();
            {
                // A second holder of the node's style, gone before the first
                // sample below writes it (so the write copies it only when
                // another node shares it).
                let base_style = self.tree.nodes[id].computed_style.clone();
                let guard = self.tree.guard.read();
                crate::animation::start_animations(
                    &mut active_animations,
                    &mut finished_animations,
                    id,
                    &specs,
                    &base_style,
                    &self.stylist,
                    &guard,
                    &self.tree,
                    current_time_ms,
                );
            }

            // The same "apply the first sample now" the per-node path does, so
            // the frame that shows the box shows it at the animation's t=0
            // rather than at its base style for one tick.
            if let Some(animations) = active_animations.get(&id) {
                restarted.push(id);
                if animations
                    .iter()
                    .any(|a| a.applies_any(|p| p.changes_text_measure()))
                {
                    remeasure.push(id);
                }
                for anim in animations {
                    if let crate::animation::AnimationResult::Values(values) =
                        anim.applied_values_at(current_time_ms)
                    {
                        for (prop, value) in &values {
                            crate::transition::apply_value_to_style(
                                self.tree.nodes[id].computed_style.make_mut(),
                                *prop,
                                value,
                            );
                        }
                    }
                }
            }
        }

        self.tree.animations.active_animations = active_animations;
        self.tree.animations.finished_animations = finished_animations;
        for id in restarted {
            self.tree.animations.note_visibility_animation(id);
            // Its descendants, `currentcolor`s and `em` lengths get the sample
            // through the cascade, which no tick asks for while it rests: a
            // paused one was lost to them once the hide had taken it out.
            if self.animated_cascade_stale(id, current_time_ms) {
                self.tree.animations.animated_recascade.push(id);
            }
        }
        for id in remeasure {
            self.invalidate_text_measure_for_node(id);
            self.tree.invalidation.layout_dirty = true;
        }
    }
}
