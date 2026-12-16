//! Restyle invalidation: which elements a DOM change can restyle.
//!
//! An attribute, class, id or interaction-state change used to re-cascade the
//! changed element's **whole subtree**, whether or not any selector could see
//! the change, and never its **siblings** — so `.a + .b`, `.a ~ .b` and the
//! structural pseudo-classes (`:nth-child`, `:first-child`, `:last-child`,
//! `:only-child`, `:empty`) went stale on every class toggle, insertion and
//! removal. This module answers the question the way a browser does:
//!
//! - **Attribute and state changes go through Stylo's own invalidator.** Before
//!   a change lands, [`RinchDocument::note_attribute_change`] /
//!   [`RinchDocument::note_state_change`] take a snapshot of the element's
//!   attributes and state (a `ServoElementSnapshot`, once per element per
//!   frame). At the next `resolve_styles`, [`RinchDocument::process_snapshots`]
//!   runs `ElementData::invalidate_style_if_needed` for each snapshotted
//!   element against the whole snapshot map: Stylo looks the changed classes,
//!   id, attribute names and state bits up in the stylesheets' invalidation
//!   maps, and for every dependency whose selector matched before and does not
//!   now (or the reverse) marks exactly the affected element — self,
//!   descendants or later siblings — with a restyle hint. `resolve_styles`
//!   then follows the hints (and the dirty-descendant bits Stylo sets on the
//!   path to them) instead of re-cascading subtrees.
//! - **Child-list changes use the selector flags matching leaves on the
//!   parent** ([`RinchDocument::note_child_list_changed`]). Matching now runs
//!   with `NeedsSelectorFlags::Yes`, so a parent learns that some child was
//!   matched against `:nth-child`/`:nth-last-child` (`HAS_SLOW_SELECTOR*`), a
//!   sibling combinator (`HAS_SLOW_SELECTOR_LATER_SIBLINGS`), `:first-child` /
//!   `:last-child` / `:only-child` (`HAS_EDGE_CHILD_SELECTOR`), or that it was
//!   matched against `:empty` itself (`HAS_EMPTY_SELECTOR`). An insertion or
//!   removal then restyles what those flags say can change — Gecko's
//!   `RestyleForInsertOrChange` / `RestyleForRemove`.
//!
//! Things Stylo's maps cannot know about, and so are forced here:
//!
//! - `:disabled` / `:enabled` and `:link` / `:any-link` are answered from the
//!   `disabled` and `href` attributes (and `disabled` from a `<fieldset>`
//!   ancestor), not from element state: those attributes restyle the element,
//!   its subtree and its later siblings. `:checked` *is* element state
//!   (`stylo_impl::element_state`), so Stylo handles it precisely.
//! - An inline `style` attribute restyles its element.
//! - `rows` on a `<textarea>` feeds its intrinsic height; `start` on an
//!   `<ol>` and `value` on an `<li>` feed the list markers; any attribute on
//!   an element with generated content can feed `content: attr(…)`.
//!
//! The forced attribute restyles live in `attribute_invalidation.rs`, the
//! child-list half in `child_list_invalidation.rs`; this file holds the
//! snapshots, the invalidator run and the marking primitives.
//!
//! Two selector forms need the host's half of Gecko's invalidation, run from
//! [`RinchDocument::process_snapshots`] too: Stylo files a selector inside
//! `:nth-child(… of S)` against the changed element alone, so the siblings
//! whose index it moves are restyled by `nth_of_invalidation.rs`; and the
//! anchors of a `:has()` above or before the change by
//! `relative_invalidation.rs`, which also hooks the child-list changes
//! (#3551).

use rinch_core::dom::NodeId;
use selectors::matching::MatchingContext;
use selectors::matching::SelectorCaches;
use style::attr::{AttrIdentifier, AttrValue};
use style::context::{
    RegisteredSpeculativePainter, RegisteredSpeculativePainters, SharedStyleContext,
    StyleSystemOptions,
};
use style::dom::TElement;
use style::invalidation::element::invalidation_map::Dependency;
use style::invalidation::element::invalidator::{
    DescendantInvalidationLists, InvalidationProcessor, InvalidationVector, SiblingTraversalMap,
    TreeStyleInvalidator,
};
use style::invalidation::element::restyle_hints::RestyleHint;
use style::invalidation::element::state_and_attributes::StateAndAttrInvalidationProcessor;
use style::selector_parser::ServoElementSnapshot;
use style::shared_lock::StylesheetGuards;
use style::traversal_flags::TraversalFlags;
use style::values::GenericAtomIdent;
use style::{Atom, LocalName, Namespace};

use crate::RinchDocument;
use crate::node::DirtyFlags;
use crate::node::RawNodeId;
use crate::stylo_impl::RinchNode;

/// Stylo's attribute-and-state invalidation processor, but walking into the
/// descendants of a `display: none` element as well.
///
/// Stylo skips them (`state_and_attributes::should_process_descendants`)
/// because in a browser an element under `display: none` has no style until
/// it is shown, and showing it styles it from scratch. rinch styles every
/// element, hidden or not — a hidden subtree keeps its computed styles, which
/// is what lets a change made while hidden land outright (#703) — so a
/// subtree the invalidator declined to enter would keep a style its selectors
/// no longer give it, and show it when the ancestor is shown again.
struct EveryDescendant<'a, 'b: 'a, E: TElement + 'b> {
    inner: StateAndAttrInvalidationProcessor<'a, 'b, E>,
    root: E,
}

impl<'a, 'b: 'a, E: TElement + 'b> InvalidationProcessor<'a, 'a, E> for EveryDescendant<'a, 'b, E> {
    fn invalidates_on_pseudo_element(&self) -> bool {
        self.inner.invalidates_on_pseudo_element()
    }

    fn light_tree_only(&self) -> bool {
        self.inner.light_tree_only()
    }

    fn check_outer_dependency(
        &mut self,
        dependency: &Dependency,
        element: E,
        scope: Option<selectors::OpaqueElement>,
    ) -> bool {
        self.inner
            .check_outer_dependency(dependency, element, scope)
    }

    fn matching_context(&mut self) -> &mut MatchingContext<'a, E::Impl> {
        self.inner.matching_context()
    }

    fn sibling_traversal_map(&self) -> &SiblingTraversalMap<E> {
        self.inner.sibling_traversal_map()
    }

    fn collect_invalidations(
        &mut self,
        element: E,
        self_invalidations: &mut InvalidationVector<'a>,
        descendant_invalidations: &mut DescendantInvalidationLists<'a>,
        sibling_invalidations: &mut InvalidationVector<'a>,
    ) -> bool {
        self.inner.collect_invalidations(
            element,
            self_invalidations,
            descendant_invalidations,
            sibling_invalidations,
        )
    }

    fn should_process_descendants(&mut self, element: E) -> bool {
        if element == self.root {
            // Its data is borrowed by `inner`; at worst this re-examines a
            // subtree already marked for a full restyle.
            return true;
        }
        element
            .borrow_data()
            .is_some_and(|d| !d.hint.contains(RestyleHint::RESTYLE_DESCENDANTS))
    }

    fn recursion_limit_exceeded(&mut self, element: E) {
        self.inner.recursion_limit_exceeded(element)
    }

    fn invalidated_self(&mut self, element: E) {
        self.inner.invalidated_self(element)
    }

    fn invalidated_sibling(&mut self, sibling: E, of: E) {
        self.inner.invalidated_sibling(sibling, of)
    }

    fn invalidated_descendants(&mut self, element: E, child: E) {
        self.inner.invalidated_descendants(element, child)
    }
}

/// No paint worklets in rinch.
struct NoPainters;

impl RegisteredSpeculativePainters for NoPainters {
    fn get(&self, _name: &Atom) -> Option<&dyn RegisteredSpeculativePainter> {
        None
    }
}

fn local_name(name: &str) -> LocalName {
    GenericAtomIdent(web_atoms::LocalName::from(name))
}

fn no_namespace() -> Namespace {
    GenericAtomIdent(web_atoms::Namespace::from(""))
}

impl RinchDocument {
    /// The inset fast path's half of [`Self::note_attribute_change`]: when
    /// some rule names the `style` attribute (`[style*=…]`), snapshot it so
    /// Stylo's invalidator sees the write; otherwise do nothing at all, so a
    /// drag's per-frame `set_style` still costs no style resolve.
    pub(crate) fn note_inset_style_write(&mut self, node: RawNodeId) {
        self.snapshot_attribute_change(node, "style");
    }

    /// The snapshot half of [`Self::note_attribute_change`] alone: Stylo's
    /// invalidator learns that `name` changed, and nothing is forced.
    ///
    /// Nothing at all is done for a write no selector can see (#3527): an
    /// attribute other than `class` and `id` that no rule of the element's
    /// sheets names (`[aria-label]`, `:not([d])`, an `attr()` in a container
    /// query: every attribute a selector or condition reads is in the
    /// stylist's attribute dependencies), and that feeds no state bit
    /// ([`crate::stylo_impl::STATE_ATTRIBUTES`]), and is not `lang`: Stylo's
    /// invalidation map files `:lang()` under the `lang` attribute, but the
    /// stylist's attribute dependencies, which only attribute selectors
    /// feed, never name it. (`note_attribute_change` also restyles a `lang`
    /// write's subtree and later siblings by force; the snapshot keeps
    /// whatever else the invalidator would find.) Gecko asks the stylist the same question before
    /// it snapshots (`MightHaveAttributeDependency`).
    /// A sheet added since the stylist was last flushed is not in its
    /// dependencies yet, and needs none of this: flushing it restyles what
    /// its rules match against the element as it is then.
    ///
    /// The snapshot copies every attribute of the element, so a reactive
    /// `aria-label`, `points` or `d` used to cost five allocations or so per
    /// changed write on a styled element, for an invalidation run that
    /// could find nothing.
    pub(crate) fn snapshot_attribute_change(&mut self, node: RawNodeId, name: &str) {
        if !self.tree.nodes.get(node).is_some_and(|n| n.is_element()) {
            return;
        }
        let ln = local_name(name);
        let seen = matches!(name, "class" | "id" | "lang")
            || crate::stylo_impl::STATE_ATTRIBUTES.contains(&name)
            || self
                .stylist
                .any_applicable_rule_data(RinchNode::new(node, &self.tree), |data| {
                    data.might_have_attribute_dependency(&ln)
                });
        if !seen {
            return;
        }
        self.tree.invalidation.styles_dirty = true;
        if self.ensure_snapshot(node) {
            let snapshot = self
                .snapshots
                .get_mut(&style::dom::OpaqueNode(node as usize))
                .expect("ensure_snapshot made one");
            if snapshot.attrs.is_none() {
                snapshot.attrs = Some(snapshot_attrs(&self.tree.nodes[node]));
            }
            match name {
                "class" => snapshot.class_changed = true,
                "id" => snapshot.id_changed = true,
                _ => snapshot.other_attributes_changed = true,
            }
            if !snapshot.changed_attrs.contains(&ln) {
                snapshot.changed_attrs.push(ln);
            }
        }
        if name == "contenteditable" {
            self.snapshot_focused_descendant(node);
        }
    }

    /// A `contenteditable` write on `node` can change whether the focused
    /// element inside it is editable, and so whether it matches
    /// `:focus-visible` (`node::rings_on_any_focus`, #3758), with none of
    /// that element's own attributes moving: snapshot its state as well.
    fn snapshot_focused_descendant(&mut self, node: RawNodeId) {
        let Some(focused) = self.tree.interaction.focused_node else {
            return;
        };
        let mut cur = self.tree.nodes.get(focused).and_then(|n| n.parent);
        while let Some(id) = cur {
            if id == node {
                self.note_state_change(focused);
                return;
            }
            cur = self.tree.nodes.get(id).and_then(|n| n.parent);
        }
    }

    /// Record that `node`'s interaction state (hover, focus, focus ring,
    /// active) is about to change. Call it **before** the change.
    pub(crate) fn note_state_change(&mut self, node: RawNodeId) {
        if !self.tree.nodes.get(node).is_some_and(|n| n.is_element()) {
            return;
        }
        self.tree.invalidation.styles_dirty = true;
        self.ensure_snapshot(node);
    }

    /// Make sure `node` has a snapshot holding its current state, and answer
    /// whether it has one. An element that has never been styled gets none —
    /// it will be matched from scratch anyway — but anything a change of it
    /// could reach among its later siblings is restyled instead, since no
    /// invalidation will run for it.
    fn ensure_snapshot(&mut self, node: RawNodeId) -> bool {
        let opaque = style::dom::OpaqueNode(node as usize);
        if self.snapshots.contains_key(&opaque) {
            if self.tree.nodes[node].has_snapshot {
                return true;
            }
            // An entry for a slab id since freed and handed to this node
            // (`set_inner_html`, `remove_subtree`): it describes the old node.
            self.snapshots.remove(&opaque);
        }
        let styled = self.tree.nodes[node]
            .stylo_element_data
            .borrow()
            .as_ref()
            .is_some_and(|d| d.styles.primary.is_some());
        if !styled {
            // Nothing to snapshot: the element is matched from scratch at the
            // next resolve anyway. Its later siblings need nothing either. An
            // unstyled element among styled siblings got there by an
            // insertion, which already marked every sibling a structural or
            // sibling selector can reach (`note_child_list_changed`, from the
            // flags those siblings' own matching left on the parent). One
            // whose style was dropped *after* its snapshot was taken is
            // handled in `process_snapshots`.
            return false;
        }
        let snapshot = ServoElementSnapshot {
            state: Some(crate::stylo_impl::element_state(&self.tree, node)),
            ..Default::default()
        };
        self.snapshots.insert(opaque, snapshot);
        self.tree.nodes[node].has_snapshot = true;
        self.snapshot_ids.push(node);
        true
    }

    /// Free `root` and its subtree ([`crate::node::NodeTree::remove_subtree`])
    /// along with what the document keeps under their ids outside the tree:
    /// the style snapshots (keyed by Stylo's `OpaqueNode`, the packed id) and
    /// `snapshot_ids` (#723). The caller has detached `root` and recorded its
    /// pixels. Every route that frees nodes goes through here.
    pub(crate) fn free_subtree(&mut self, root: RawNodeId) {
        self.forget_snapshots_in(root);
        self.tree.remove_subtree(root);
        self.style_sharing.note_nodes_freed(self.tree.nodes.len());
        self.tree
            .cascade_sharing
            .note_nodes_freed(self.tree.nodes.len());
    }

    /// Drop the snapshot of every element in `root`'s subtree that has one:
    /// the subtree has just been cascaded from scratch, in its current state.
    ///
    /// A snapshot is the "before" of a frame's changes, taken once per element
    /// per frame. An element re-inserted mid-frame is cascaded on the spot
    /// ([`Self::resolve_inserted_subtree`]) with every change made so far, so
    /// its snapshot no longer describes the style it has. Kept, it made the
    /// next change compare against the state before the *first* one: a class
    /// added, the element moved, the class removed again read as no change at
    /// all, and the element kept the class's rules (#956). Without one, the
    /// next change takes a fresh snapshot of the state the cascade saw. What
    /// the earlier changes reached outside the subtree is the insertion's and
    /// the removal's to restyle (`note_child_list_changed`).
    pub(crate) fn forget_snapshots_in(&mut self, root: RawNodeId) {
        let mut stack = vec![root];
        let mut forgot = false;
        while let Some(id) = stack.pop() {
            let Some(node) = self.tree.nodes.get_mut(id) else {
                continue;
            };
            if node.has_snapshot {
                node.has_snapshot = false;
                self.snapshots.remove(&style::dom::OpaqueNode(id as usize));
                forgot = true;
            }
            stack.extend(self.tree.nodes[id].children.iter().copied());
        }
        if forgot {
            let tree = &self.tree;
            self.snapshot_ids
                .retain(|&id| tree.nodes.get(id).is_some_and(|n| n.has_snapshot));
        }
    }

    /// Run Stylo's invalidator for every element snapshotted since the last
    /// resolve, and turn its answers into style roots. Called at the top of
    /// `resolve_styles`, after the stylist is flushed (the invalidation maps
    /// must describe the current sheets).
    pub(crate) fn process_snapshots(&mut self) {
        if self.snapshot_ids.is_empty() {
            return;
        }
        let ids = std::mem::take(&mut self.snapshot_ids);
        // `:has()` anchors first: Stylo's invalidator below marks each
        // snapshot handled, after which the relative one could no longer
        // read it (`relative_invalidation.rs`).
        self.invalidate_relative_for_snapshots(&ids);
        // Siblings an `:nth-child(… of S)` counts the changed element among
        // (`nth_of_invalidation.rs`).
        let nth_of: Vec<(RawNodeId, usize)> = ids
            .iter()
            .filter_map(|&id| {
                if !self.tree.nodes.get(id)?.has_snapshot {
                    return None;
                }
                let snapshot = self.snapshots.get(&RinchNode::new(id, &self.tree))?;
                self.nth_of_siblings_to_restyle(id, snapshot)
            })
            .collect();
        let mut outcomes: Vec<(RawNodeId, bool, bool, bool)> = Vec::with_capacity(ids.len());
        // Snapshotted elements whose style was dropped before this resolve —
        // a resize restyling a viewport-unit user, a re-insertion. Stylo
        // cannot compare them; they re-cascade from scratch, and whatever a
        // sibling selector ties to them is restyled wholesale.
        let mut lost: Vec<RawNodeId> = Vec::new();
        {
            let guard = self.tree.guard.read();
            let guards = StylesheetGuards::same(&guard);
            let painters = NoPainters;
            let shared = SharedStyleContext {
                stylist: &self.stylist,
                visited_styles_enabled: false,
                options: StyleSystemOptions::default(),
                guards,
                current_time_for_animations: 0.0,
                traversal_flags: TraversalFlags::empty(),
                snapshot_map: &self.snapshots,
                animations: Default::default(),
                registered_speculative_painters: &painters,
            };
            let mut caches = SelectorCaches::default();
            for &id in &ids {
                let Some(node) = self.tree.nodes.get(id) else {
                    continue;
                };
                if !node.has_snapshot {
                    continue;
                }
                let element = RinchNode::new(id, &self.tree);
                let mut data = node.stylo_element_data.borrow_mut();
                let Some(data) = data.as_mut().filter(|d| d.styles.primary.is_some()) else {
                    lost.push(id);
                    continue;
                };
                // `ElementData::invalidate_style_if_needed`, with one change:
                // descendants of a `display: none` element are processed too
                // (`EveryDescendant`).
                let mut processor = EveryDescendant {
                    inner: StateAndAttrInvalidationProcessor::new(
                        &shared,
                        element,
                        data,
                        &mut caches,
                    ),
                    root: element,
                };
                let result = TreeStyleInvalidator::new(element, None, &mut processor).invalidate();
                // SAFETY: single-threaded; the flag is plain bookkeeping.
                unsafe { style::dom::TElement::set_handled_snapshot(&element) };
                outcomes.push((
                    id,
                    result.has_invalidated_self(),
                    result.has_invalidated_descendants(),
                    result.has_invalidated_siblings(),
                ));
            }
        }
        self.snapshots.clear();
        for &id in &ids {
            if let Some(node) = self.tree.nodes.get_mut(id) {
                node.has_snapshot = false;
                node.snapshot_handled
                    .store(false, std::sync::atomic::Ordering::SeqCst);
            }
        }
        // Its room kept for the next frame's snapshots (#3527), unless
        // something above snapshotted again.
        if self.snapshot_ids.is_empty() {
            let mut ids = ids;
            ids.clear();
            self.snapshot_ids = ids;
        }
        for id in lost {
            self.mark_later_siblings(id, true);
        }
        for (parent, from) in nth_of {
            self.mark_children_from(parent, from);
        }
        for (id, invalidated_self, descendants, siblings) in outcomes {
            self.tree
                .perf
                .bump(crate::perf::Counter::StyleInvalidations);
            if invalidated_self || descendants {
                self.tree.invalidation.style_roots.push(id);
            }
            let parent = self.tree.nodes[id].parent;
            if siblings && let Some(p) = parent {
                self.tree.nodes[p].style_dirty_descendants.set(true);
                self.tree.invalidation.style_roots.push(p);
            }
        }
    }

    /// Restyle `node` at the next resolve, and with `subtree` every element
    /// under it too. Keeps its current style as the "before" the cascade
    /// compares against to decide whether its children must follow.
    /// Tell the document that a text field's value changed by a write that
    /// went around `set_attribute` (the desktop shell writes a focused field's
    /// `value` itself as the user types). A field in the `dir=auto` state
    /// takes its direction from its value (#2272), so it is restyled. A
    /// `<textarea>` owes its scroll extent and, under `field-sizing:
    /// content`, its measure (#3203): it is queued for both, as
    /// `set_attribute`'s `push_dirty` queues it. Without that, typing into
    /// a content-sized textarea in a real window never grew it: the
    /// keystroke's write went around the queue, and a controlled field's
    /// `value_fn` echo wrote the same value, which is a no-op (#3256). Any
    /// other node costs nothing.
    pub fn note_field_value_changed(&mut self, node: RawNodeId) {
        self.tree.note_textarea_extent_dirty(node);
        if self.tree.nodes.get(node).is_some_and(|n| {
            matches!(n.tag(), Some("input" | "textarea")) && crate::legacy_hints::is_dir_auto(n)
        }) {
            self.mark_restyle(node, false);
        }
    }

    /// Restyle the `dir=auto` element whose direction can rest on the text
    /// at or under `from` (#2272), after that text, or a child list there,
    /// changed: the nearest ancestor-or-self in the auto state, unless an
    /// element on the way hides its text from it
    /// (`legacy_hints::hides_text_from_dir_auto`). Its cascade resolves the
    /// direction again (`legacy_hints::auto_direction`), and its descendants
    /// inherit the change. Nothing to do in a document whose cascade has met
    /// no `dir=auto` element.
    pub(crate) fn note_dir_auto_content(&mut self, from: RawNodeId) {
        if !self
            .tree
            .dir_auto_seen
            .load(std::sync::atomic::Ordering::Relaxed)
        {
            return;
        }
        let mut at = Some(from);
        while let Some(id) = at {
            let Some(n) = self.tree.nodes.get(id) else {
                return;
            };
            if n.is_element() {
                if crate::legacy_hints::is_dir_auto(n) {
                    self.mark_restyle(id, false);
                    return;
                }
                if crate::legacy_hints::hides_text_from_dir_auto(n) {
                    return;
                }
            }
            at = n.parent;
        }
    }

    pub(crate) fn mark_restyle(&mut self, node: RawNodeId, subtree: bool) {
        let Some(n) = self.tree.nodes.get(node) else {
            return;
        };
        if !n.is_element() || n.is_pseudo_element {
            return;
        }
        let wanted = if subtree {
            RestyleHint::RESTYLE_SELF | RestyleHint::RESTYLE_DESCENDANTS
        } else {
            RestyleHint::RESTYLE_SELF
        };
        if let Some(data) = n.stylo_element_data.borrow_mut().as_mut() {
            // Already marked this frame: its root and dirty flags are in
            // place. Without this, N insertions into a list under a structural
            // selector pushed O(N²) roots before the frame's one resolve.
            if data.hint.contains(wanted) {
                return;
            }
            data.hint.insert(wanted);
        }
        self.tree.invalidation.style_roots.push(node);
        self.tree.invalidation.styles_dirty = true;
        self.push_dirty_flags(node, DirtyFlags::STYLE | DirtyFlags::PAINT);
    }

    /// Cascade `node` again at the next resolve **without matching**
    /// (`RECASCADE_SELF`, #2571): its rules are unchanged and only something
    /// the cascade reads besides them moved — a `color` / `font-size`
    /// animation sample (`Animations::animated_recascade`). Any other hint the
    /// node gets before the resolve (the invalidator's, `mark_restyle`'s)
    /// still makes it match.
    pub(crate) fn mark_recascade(&mut self, node: RawNodeId) {
        let Some(n) = self.tree.nodes.get(node) else {
            return;
        };
        if !n.is_element() || n.is_pseudo_element {
            return;
        }
        if let Some(data) = n.stylo_element_data.borrow_mut().as_mut() {
            if !data.hint.is_empty() {
                // Marked already, as much or more.
                return;
            }
            data.hint.insert(RestyleHint::RECASCADE_SELF);
        }
        self.tree.invalidation.style_roots.push(node);
        self.tree.invalidation.styles_dirty = true;
        self.push_dirty_flags(node, DirtyFlags::STYLE | DirtyFlags::PAINT);
    }

    /// [`Self::mark_restyle`] for every element sibling after `node`.
    pub(super) fn mark_later_siblings(&mut self, node: RawNodeId, subtree: bool) {
        let Some(parent) = self.tree.nodes.get(node).and_then(|n| n.parent) else {
            return;
        };
        let siblings: Vec<RawNodeId> = self.tree.nodes[parent]
            .children
            .iter()
            .copied()
            .skip_while(|&c| c != node)
            .skip(1)
            .collect();
        for s in siblings {
            self.mark_restyle(s, subtree);
        }
    }

    /// [`Self::mark_restyle`] for every element child of `parent`.
    pub(super) fn mark_element_children(&mut self, parent: RawNodeId, subtree: bool) {
        let children = self.tree.nodes[parent].children.clone();
        for c in children {
            self.mark_restyle(c, subtree);
        }
    }

    /// For tests and tools: whether `node` holds a pending invalidation
    /// snapshot.
    pub fn has_pending_style_snapshot(&self, node: NodeId) -> bool {
        self.tree.nodes.get(node.0).is_some_and(|n| n.has_snapshot)
    }
}

/// The element's attributes as a Stylo snapshot stores them: `class` as a
/// token list and `id` as an atom (what `ElementSnapshot::has_class` /
/// `id_attr` read), everything else as a string.
fn snapshot_attrs(node: &crate::node::Node) -> Vec<(AttrIdentifier, AttrValue)> {
    node.attributes()
        .iter()
        .map(|(name, value)| {
            let ln = local_name(name);
            let ident = AttrIdentifier {
                local_name: ln.clone(),
                name: ln,
                namespace: no_namespace(),
                prefix: None,
            };
            let v = match name {
                "class" => AttrValue::from_serialized_tokenlist(value.to_owned()),
                "id" => AttrValue::from_atomic(value.to_owned()),
                _ => AttrValue::String(value.to_owned()),
            };
            (ident, v)
        })
        .collect()
}
