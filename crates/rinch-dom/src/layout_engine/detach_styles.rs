//! Resetting a subtree's style state when it leaves the document, so that its
//! re-insertion is a first style.

use crate::RinchDocument;
use crate::node::RawNodeId;

impl RinchDocument {
    /// A subtree that has just left the document has **no before-change
    /// style** (issue #699).
    ///
    /// `has_been_styled` is the one thing a transition waits for: the cascade
    /// starts one only when the node it is restyling has been styled before
    /// (`apply_stylo_styles_to_taffy`). A node styled while it was *connected*,
    /// then detached, keeps that flag and keeps the `computed_style` it had in
    /// the document — so if an ancestor's class changes while it is out, its
    /// re-insertion resolves to a different value, the cascade reads old ≠ new
    /// on an already-styled node, and the box animates in from a style the user
    /// never saw. A browser does not: a removed element is not rendered, it has
    /// no before-change style, and re-insertion is a first style.
    ///
    /// #696 gave a node whose *first* resolution happened detached the same
    /// property, by never styling it at all. This is the other half — a node
    /// whose first life was connected — and it has to be answered where the
    /// node leaves, because nothing at the re-insertion can tell a returning
    /// subtree from one that never left.
    ///
    /// Three things are reset and a fourth deliberately is not. The three are
    /// exactly what `NodeTree::remove_subtree` drops when it *frees* a
    /// subtree, minus the freeing — which is the point: a detached node is not
    /// a dead one, and rinch has to keep it readable.
    ///
    /// - **`has_been_styled`**, for the whole removed subtree. Not just its
    ///   root: a descendant carries its own flag and its own `transition`
    ///   declaration, and resolution reaches it by its own recursion.
    /// - **Any running `ActiveTransition`**, for the same nodes. Without this
    ///   the fix would not hold: `tick_transitions` walks
    ///   `tree.animations.active_transitions`, not the document, so a transition left
    ///   behind by a detach keeps writing interpolated values into
    ///   `computed_style` — and would go on doing so after the re-insertion,
    ///   reinstating the very animation the flag reset removes. Cancelling on
    ///   removal is also what CSS asks for, and it stops a detached node that is
    ///   never re-inserted from marking the tree layout-dirty for 150ms.
    /// - **Any running animation**, for the same nodes. Not needed by #699's
    ///   own symptom — an animation writes `computed_style` without consulting
    ///   `has_been_styled` either way — but a `@keyframes` animation has no
    ///   150ms bound to self-limit against, and the desktop shell decides
    ///   whether to keep asking for frames from
    ///   whether `tree.animations.active_animations` holds a running (not paused, #763)
    ///   animation (`rinch/src/app/about_to_wait.rs`).
    ///   A removed `Loader` kept a desktop app rendering forever, and on **every
    ///   removal route that leaves the subtree alive** this is now what stops
    ///   it. Not every route: `set_inner_html` stops it by destruction (below),
    ///   and a blanket restyle clears every entry
    ///   (`recompute_all_styles_full`) whether the node is in the document or
    ///   not, so a theme change happens to stop a removed `Loader` with this
    ///   helper uninvolved.
    ///   It used not to be that either: `NodeHandle::clear_animations` stamped
    ///   an inline `animation: none` over a subtree on its way out at **five
    ///   call sites** — `show_dom`, `match_dom`, two of `for_each_dom_typed`'s
    ///   three remove sites, and the component re-render effect — which both
    ///   stopped the frames and permanently disarmed the subtree, at all five
    ///   (#704). That method is gone; every reactive removal reaches this
    ///   helper instead.
    ///   `a_detached_animation_stops_asking_for_frames` is the pin.
    /// - **`computed_style` is left exactly as it was**, and so is
    ///   `text_layout`. Clearing either would be wrong twice over. #696 pinned
    ///   a detached node as still readable —
    ///   `detached_style_roots_tests::a_detached_node_is_still_readable` asserts
    ///   `dom_tree(root_id: <detached id>)` reports the style the node last had
    ///   *in* the document — and `a_detached_subtree_keeps_its_text_layout`
    ///   pins the glyphs. They are also what the re-insertion's own staleness
    ///   gates compare against: `same_text_layout_inputs` and
    ///   `same_measured_text_inputs` read the old `computed_style` to decide
    ///   whether to re-shape (#654, #661, #678), and against a cleared one they
    ///   would answer "stale" for every re-inserted node forever. The flag is
    ///   what the transition reads; the value is what everything else reads.
    ///   Only the flag has to go.
    ///
    /// # Where this is called from
    ///
    /// **Five places in `dom_impl/` (`tree.rs`, `content.rs`) write `parent = None`.**
    /// Four of them call this; the fifth does not need to. That count is the
    /// claim to check against `grep -n '\.parent = None'` if this file ever
    /// grows a sixth — an unhooked one is silent, which is how the fourth row
    /// below was missed on the first pass.
    ///
    /// | route | who reaches it |
    /// |---|---|
    /// | `remove_node` | every reactive removal — `show_dom`, `match_dom`, `for_each_dom_typed`'s `Remove`, its re-render swap and `reclaim_displaced`, `virtual_list`, the component re-render effect, the editor's `ViewDesc` diff. They reach it by **two** verbs since #719: `NodeHandle::remove` where the same subtree may be shown again (`show_dom`, `match_dom`) and `NodeHandle::discard` where it may not (all the rest). On this backend `discard_node` **is** `remove_node` — the trait default — so both land here; only `rinch-web` tells them apart, by pruning its node maps on the second |
    /// | `remove_child` | `NodeHandle::remove_child` |
    /// | `replace_node` | the displaced `old` subtree |
    /// | `set_text_content` | `NodeHandle::set_text` and a batched `DomUpdate::SetText` (`UpdateBatch::apply`), **when the target is an element with children** — it orphans every one of them. Reactive text in `rsx!` targets a text node and takes the other branch, so this is app code writing over an element's children |
    ///
    /// The fifth is `set_inner_html`, and it is safe by **destruction** rather
    /// than by reset: it calls `NodeTree::remove_subtree`, which frees the slab
    /// entries and drops `active_transitions` and `active_animations` with them.
    /// Nothing survives to carry a stale flag, and the handle is retired.
    ///
    /// **A reparenting `append_child` / `insert_before` / `insert_child` is
    /// deliberately not on that list.** Those three are the *move* routes — a
    /// keyed `for` reorder is `insert_after`, which is one of them — and a move
    /// must not reset anything: the node is back in the document before the
    /// call returns, so it never stopped being rendered, and a row that was
    /// mid-transition when the list reordered goes on transitioning.
    /// `a_reparenting_move_does_not_restart_a_running_transition` and
    /// `a_keyed_for_reorder_does_not_restart_a_running_transition` are the
    /// pins, and they are exactly the two fixtures that kill the mutant which
    /// adds the reset there.
    ///
    /// The one shape that *does* leave the document under a move — a **mounted**
    /// node moved into a **detached** parent — is not this helper's business
    /// either, and has its own: [`Self::detach_subtree_styles_if_moved_out`]
    /// (#702). It is not a `parent = None` detach, but it is disconnected,
    /// which #696 established is the question that matters.
    pub(crate) fn detach_subtree_styles(&mut self, node_id: RawNodeId) {
        // Iterative, like `clear_ifc_root_recursive` — a deep subtree must not
        // overflow the stack on its way out of the document.
        let mut stack = vec![node_id];
        while let Some(id) = stack.pop() {
            let Some(node) = self.tree.nodes.get_live_mut(id) else {
                continue;
            };
            node.has_been_styled = false;
            stack.extend(node.children.iter().copied());
            self.mid_frame.forget(id);
            self.tree.animations.active_transitions.remove(&id);
            self.tree.animations.active_animations.remove(&id);
            // Guarded: `remove` hashes the key even on an empty map, and this
            // walk visits every node of a hidden branch (#783's Perf report).
            if !self.tree.animations.finished_animations.is_empty() {
                self.tree.animations.finished_animations.remove(&id);
            }
        }
    }

    /// A **move** that takes `child` out of the document is a detach too
    /// (issue #702).
    ///
    /// [`Self::detach_subtree_styles`]'s own doc says a move is not a detach,
    /// and that is true of every move whose destination is in the document —
    /// which, before this, was assumed to be all of them. It is not: a mounted
    /// node appended into a parent that is *not* connected to `tree.root_id`
    /// has left the document while keeping a parent, so it fails the
    /// `parent = None` test the four detach routes share. #696 established that
    /// **connectivity** is the question that matters, not the parent field: a
    /// node under a detached parent is not styled at all, so it keeps
    /// `has_been_styled` and the `computed_style` it had where it was mounted,
    /// and animates in from that style when its new parent is spliced in
    /// somewhere else.
    ///
    /// # The two guards, and which one is for cost
    ///
    /// Both callers' conditions are here rather than at the four call sites, so
    /// that the reasoning is in one place and the sites are one line.
    ///
    /// - **`old_parent != new_parent`** is a **cost** guard, not a correctness
    ///   one. A move within one container cannot change whether the child is
    ///   connected, because the child's reachability *is* its parent's and the
    ///   parent has not changed — so walking would give the same answer more
    ///   slowly. It matters because that move is the keyed `for` reorder, which
    ///   is the hottest shape this code has: a reorder pays one integer
    ///   comparison per row and never walks.
    /// - **`depth_if_connected(new_parent).is_none()`** is the correctness one,
    ///   and it is [`RinchDocument::depth_if_connected`] — the same walk #696
    ///   filters `style_roots` with, so the two cannot disagree about what
    ///   "connected" means.
    ///
    /// The callers supply a third guard by construction: they only reach this
    /// when the child **already had a parent**, since a node created moments ago
    /// cannot be a move.
    ///
    /// # What that does and does not make free
    ///
    /// A node appended **straight into its final parent** never reaches this at
    /// all. An `rsx!` **component site** does reach it, once per child, and this
    /// is the non-obvious part: `component_codegen` builds a site's children
    /// into a `<template>` scratch container attached to nothing (#719), and
    /// `Component::render` then adopts each one into the component's own root,
    /// which is *also* still detached at that moment. So the adoption is a move
    /// into a detached parent by this rule — it walks, and it takes the full
    /// [`Self::detach_subtree_styles`] subtree walk.
    ///
    /// Counted on 500 component sites carrying a 20-node subtree each: **500
    /// entries, 500 walks, 500 resets over 10,000 nodes**, against 0/0/0/0 for
    /// the same nodes appended straight into their final parent. The reset is
    /// semantically a no-op there — a node created moments ago is already
    /// unstyled with empty transition and animation maps — and the cost does not
    /// show: best of 40, release, three alternated rounds, the build *with* this
    /// helper was the faster of the two every time (1801–1825ms against
    /// 1809–1830ms), i.e. inside build-to-build noise. It is recorded because
    /// "building a tree pays nothing" would otherwise read as covering the
    /// framework's own render path, which it does not.
    ///
    /// # One behaviour change that follows, and is narrower than it looks
    ///
    /// A node that is mounted and **still connected** when it is moved into a
    /// detached parent, and adopted straight back out in the same pass, loses
    /// its running transitions and restarts its animations. A browser never
    /// observes that intermediate state, because its style recalc is batched to
    /// the end of the task; rinch's cascade is not, so the round trip is two
    /// events here and one there.
    ///
    /// The component **re-render** path does not reach it:
    /// `reactive_component_dom` removes the previous output *before* rendering
    /// fresh, so #699 has already reset that subtree by the time the new
    /// `<template>` sees it. What remains is handing a component a handle that
    /// is mounted **elsewhere and still connected** — the #719 shape,
    /// `Card { {captured.clone()} }` — at a render where the old subtree was not
    /// the doomed one.
    ///
    /// # Where this is called from
    ///
    /// **Four places in `dom_impl/tree.rs` write
    /// `nodes[..].parent = Some(..)` for a node that may already be mounted**,
    /// and all four call this: `append_child`, `insert_before`, `insert_child`,
    /// and `replace_node` for its incoming `new`. `grep -n '\.parent = Some('`
    /// is the check if a fifth ever appears; the other matches in that file and
    /// in `pseudo.rs`, `list_markers.rs` and `ifc/` are nodes created moments
    /// earlier, which cannot be moves. An unhooked route here is silent, which is how `replace_node`
    /// was nearly missed — its own comment asserted "`new` has not [left the
    /// document] — it was spliced in, which is a move, and a move resets
    /// nothing", true of every destination but a detached one.
    pub(crate) fn detach_subtree_styles_if_moved_out(
        &mut self,
        child: RawNodeId,
        old_parent: RawNodeId,
        new_parent: RawNodeId,
    ) {
        if old_parent != new_parent && self.depth_if_connected(new_parent).is_none() {
            self.detach_subtree_styles(child);
        }
    }

    /// Whether moving `child` to `new_parent` may keep the style it has, and
    /// skip the re-cascade an insertion gives a subtree (issue #914).
    ///
    /// Yes when the move stays **within one parent** and the child already
    /// carries a style. Its ancestor chain is then the one it was cascaded
    /// against, so every descendant, child and ancestor-attribute selector
    /// answers as before, and so does everything it inherits. What its
    /// position can change — `:nth-child`, `:first-/:last-child`, `+`, `~`,
    /// an `<ol>`'s numbering — is exactly what the selector flags on the
    /// parent say, and the verb's two `note_child_list_changed` calls (at the
    /// old index and the new) restyle the moved node itself whenever they do:
    /// `HAS_SLOW_SELECTOR*` and an `<ol>` mark every child from the insertion
    /// index on, which includes it, and `HAS_EDGE_CHILD_SELECTOR` marks the
    /// child at that index, which is it.
    ///
    /// This is **not** what a browser does for `insertBefore`: Chrome removes
    /// and re-inserts the node and discards its computed style. It is what
    /// `moveBefore()` does — a move that keeps the node's state — and rinch
    /// already treats a connected move that way on purpose (a move is not a
    /// detach: a running transition survives a keyed reorder).
    ///
    /// A move to **another** parent re-cascades, as an insertion always did:
    /// both the inherited values and the ancestor chain may differ, and
    /// comparing them to prove otherwise costs about what the cascade does.
    /// Neither the keyed `for` reorder nor the editor's view diff moves a node
    /// between parents.
    ///
    /// A child with no style yet — never styled, or its data dropped by an
    /// earlier insertion this frame — is cascaded as before.
    pub(crate) fn keeps_style_across_move(&self, child: RawNodeId, new_parent: RawNodeId) -> bool {
        let Some(node) = self.tree.nodes.get_live(child) else {
            return false;
        };
        node.parent == Some(new_parent)
            && node.is_element()
            && node
                .stylo_element_data
                .borrow()
                .as_ref()
                .is_some_and(|d| d.styles.primary.is_some())
    }
}
