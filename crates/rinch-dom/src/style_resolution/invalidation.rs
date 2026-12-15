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
//! `:nth-child(… of S)` needs nothing extra: Stylo's invalidation maps record
//! the selectors inside `of S`, and a change in a child's membership reaches
//! the siblings whose index it moves (`nth_of_and_of_type` pins it).

use rinch_core::dom::NodeId;
use selectors::matching::MatchingContext;
use selectors::matching::{ElementSelectorFlags, SelectorCaches};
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

/// The parent flags [`RinchDocument::note_child_list_changed_with`] acts on.
/// A parent carrying none of them (and not an `<ol>`) is untouched by a
/// change to its child list, so the note returns before copying the list.
const CHILD_LIST_FLAGS: ElementSelectorFlags = ElementSelectorFlags::HAS_SLOW_SELECTOR
    .union(ElementSelectorFlags::HAS_SLOW_SELECTOR_LATER_SIBLINGS)
    .union(ElementSelectorFlags::HAS_EDGE_CHILD_SELECTOR)
    .union(ElementSelectorFlags::HAS_EMPTY_SELECTOR);

/// Attributes whose value rinch reads to answer a pseudo-class (or pseudo
/// state an ancestor passes down), and that Stylo's attribute maps therefore
/// cannot see a dependency on. Each restyles its element, the element's
/// subtree and its later siblings.
///
/// `lang` joins this list for `:lang()` (#681) rather than riding the
/// state-bit mechanism `:required`/`:read-only`/`:placeholder-shown` use
/// (`stylo_impl::element_state`): `:lang()` resolves through the nearest
/// ancestor that carries `lang` (`stylo_impl::resolve_lang`), so a write on
/// an ancestor changes a *descendant's* answer without the descendant's own
/// state moving — exactly the shape `disabled`/`href` are already here for.
const PSEUDO_CLASS_ATTRIBUTES: &[&str] = &["disabled", "href", "lang"];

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
    /// Record that `name` is about to change on `node`. Call it **before** the
    /// write: the snapshot holds the attributes as they were.
    pub(crate) fn note_attribute_change(&mut self, node: RawNodeId, name: &str) {
        if !self.tree.nodes.get(node).is_some_and(|n| n.is_element()) {
            return;
        }
        self.snapshot_attribute_change(node, name);

        // What Stylo's maps cannot know.
        let tag = self.tree.nodes[node].tag().map(str::to_owned);
        if PSEUDO_CLASS_ATTRIBUTES.contains(&name) {
            self.mark_restyle(node, true);
            self.mark_later_siblings(node, true);
        } else if name == "style" {
            self.mark_restyle(node, false);
        }
        // `dir` decides whether the element resolves a direction from its
        // text, and whether its text counts for an ancestor's; a text field's
        // `value` is the text its own `dir=auto` reads (#2272).
        if name == "dir" {
            self.mark_restyle(node, false);
            if let Some(parent) = self.tree.nodes[node].parent {
                self.note_dir_auto_content(parent);
            }
        } else if name == "value" {
            self.note_field_value_changed(node);
        }
        match (tag.as_deref(), name) {
            // A text control's measure reads `rows` and `cols` (a textarea) or
            // `type` and `size` (an input) — #297, #1177, `form_control.rs` —
            // and only a restyle re-reads it: no selector has to depend on
            // them for the write to matter.
            // A textarea's line bounds (#3264) feed its measure the same way.
            (Some("textarea"), "rows" | "cols") => self.mark_restyle(node, false),
            (Some("textarea"), n) if rinch_core::dom::line_bounds::is_line_bound_attr(n) => {
                self.mark_restyle(node, false)
            }
            (Some("input"), "type" | "size") => self.mark_restyle(node, false),
            // A `submit`/`reset`/`button` input's measure is its `value` —
            // its label text (#1195, `button_label_content_width`) — which,
            // like `rows`/`cols`/`size` above, matches no selector either
            // (#1306). Scoped to those three types so an ordinary text
            // field's `value`, rewritten on every keystroke, does not pay a
            // restyle it has no use for: `value` sizes nothing else.
            // A `submit`/`reset`/`button` input's measure is its `value` —
            // its label text (#1195, `button_label_content_width`) — which,
            // like `rows`/`cols`/`size` above, matches no selector either
            // (#1306). Scoped to those three types so an ordinary text
            // field's `value`, rewritten on every keystroke, does not pay a
            // restyle it has no use for: `value` sizes nothing else.
            (Some("input"), "value")
                if matches!(
                    self.tree.nodes[node]
                        .attributes()
                        .get("type")
                        .map(|t| t.trim().to_ascii_lowercase())
                        .as_deref(),
                    Some("submit" | "reset" | "button")
                ) =>
            {
                self.mark_restyle(node, false);
            }
            // A canvas's natural size is its `width` and `height` (#1173,
            // `replaced.rs`), re-read by the same restyle.
            (Some("canvas"), "width" | "height") => self.mark_restyle(node, false),
            // An `<svg>`'s natural ratio is its `viewBox`'s (#1797,
            // `replaced.rs`), re-read by the same restyle.
            (Some("svg"), "viewBox") => self.mark_restyle(node, false),
            // The two dimension attributes are presentational hints on these
            // (#684): declarations of the element's own cascade, and a ratio
            // its measure reads (`replaced.rs`).
            (Some(tag), "width" | "height") if crate::replaced::maps_dimension_attributes(tag) => {
                self.mark_restyle(node, false)
            }
            (Some(tag), name) if crate::legacy_hints::reaches_cells(tag, name) => {
                self.mark_restyle(node, true)
            }
            (Some(tag), name) if crate::legacy_hints::maps_attribute(tag, name) => {
                self.mark_restyle(node, false)
            }
            // SVG presentation attributes (#3308): hints, which inherit, so
            // the subtree is restyled through the cascade's own inheritance.
            (Some(tag), name) if crate::svg_hints::maps_attribute(tag, name) => {
                self.mark_restyle(node, false)
            }
            (Some("ol"), "start") => self.mark_element_children(node, false),
            (Some("li"), "value") => {
                self.mark_restyle(node, false);
                self.mark_later_siblings(node, false);
            }
            _ => {}
        }
        let has_generated = self.tree.nodes[node].content_reads_attrs.get()
            || self.tree.nodes[node]
                .children
                .iter()
                .any(|&c| self.tree.nodes[c].is_pseudo_element);
        if has_generated {
            self.mark_restyle(node, false);
        }
    }

    /// The inset fast path's half of [`Self::note_attribute_change`]: when
    /// some rule names the `style` attribute (`[style*=…]`), snapshot it so
    /// Stylo's invalidator sees the write; otherwise do nothing at all, so a
    /// drag's per-frame `set_style` still costs no style resolve.
    pub(crate) fn note_inset_style_write(&mut self, node: RawNodeId) {
        let ln = local_name("style");
        let selected = self.tree.nodes.get(node).is_some_and(|n| n.is_element())
            && self
                .stylist
                .any_applicable_rule_data(RinchNode::new(node, &self.tree), |data| {
                    data.might_have_attribute_dependency(&ln)
                });
        if selected {
            self.snapshot_attribute_change(node, "style");
        }
    }

    /// The snapshot half of [`Self::note_attribute_change`] alone: Stylo's
    /// invalidator learns that `name` changed, and nothing is forced.
    pub(crate) fn snapshot_attribute_change(&mut self, node: RawNodeId, name: &str) {
        if !self.tree.nodes.get(node).is_some_and(|n| n.is_element()) {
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
            let ln = local_name(name);
            if !snapshot.changed_attrs.contains(&ln) {
                snapshot.changed_attrs.push(ln);
            }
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
            state: Some(crate::stylo_impl::element_state(&self.tree.nodes[node])),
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
        for id in lost {
            self.mark_later_siblings(id, true);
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
    fn mark_later_siblings(&mut self, node: RawNodeId, subtree: bool) {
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
    fn mark_element_children(&mut self, parent: RawNodeId, subtree: bool) {
        let children = self.tree.nodes[parent].children.clone();
        for c in children {
            self.mark_restyle(c, subtree);
        }
    }

    /// `parent`'s child list changed around position `at`: `at` is the index
    /// the inserted node now occupies, or the index the removed one had.
    ///
    /// Restyles what the selector flags matching left on `parent` say an
    /// insertion or removal can change, CSS Selectors 4's structural
    /// pseudo-classes and sibling combinators:
    ///
    /// - `HAS_SLOW_SELECTOR` (`:nth-last-child`, `:nth-last-of-type`,
    ///   `:only-of-type`, `:last-of-type`): every child;
    /// - `HAS_SLOW_SELECTOR_LATER_SIBLINGS` (`:nth-child`, `:nth-of-type`,
    ///   `:first-of-type`, `+`, `~`): every child after `at`;
    /// - `HAS_EDGE_CHILD_SELECTOR` (`:first-child`, `:last-child`,
    ///   `:only-child`): the element siblings on either side of `at`, which is
    ///   where "first" and "last" can move;
    /// - `HAS_EMPTY_SELECTOR` on `parent` itself: `parent`, with its later
    ///   siblings (`:empty + p`) — only when its `:empty` can have flipped,
    ///   i.e. at most one child now keeps it non-empty. Marking it on every
    ///   insertion forced a full resolve of the list per row (an ancestor of
    ///   the new row carried a hint): 10400 cascades for 100 appends;
    /// - an `<ol>`: every `<li>` after `at`, whose marker number moved.
    ///
    /// Each restyled child takes its subtree along (`:nth-child(2) .x`). A
    /// `parent` never matched against anything — being built, or detached —
    /// carries no flags and costs nothing.
    pub(crate) fn note_child_list_changed(&mut self, parent: RawNodeId, at: usize) {
        self.note_child_list_changed_with(parent, at, true);
    }

    /// [`Self::note_child_list_changed`], told by a caller that knows it
    /// (`replace_node` swapping one non-empty child for another) that
    /// `parent`'s `:empty` cannot have flipped.
    pub(crate) fn note_child_list_changed_with(
        &mut self,
        parent: RawNodeId,
        at: usize,
        empty_may_flip: bool,
    ) {
        self.note_table_children_changed(parent);
        self.note_style_elements_moved(parent);
        self.note_dir_auto_content(parent);
        let Some(p) = self.tree.nodes.get_live(parent) else {
            return;
        };
        if !p.is_element() {
            return;
        }
        let flags = *p.selector_flags.borrow();
        let is_ol = p.tag() == Some("ol");
        if !is_ol && !flags.intersects(CHILD_LIST_FLAGS) {
            return;
        }
        // The child list is not cloned: that was a copy of every child per
        // call, quadratic over a long list changed one call at a time (#2627).
        if flags.contains(ElementSelectorFlags::HAS_SLOW_SELECTOR) {
            self.mark_children_from(parent, 0);
        } else if flags.contains(ElementSelectorFlags::HAS_SLOW_SELECTOR_LATER_SIBLINGS) {
            self.mark_children_from(parent, at);
        }
        if flags.contains(ElementSelectorFlags::HAS_EDGE_CHILD_SELECTOR) {
            let tree = &self.tree;
            let children = &tree.nodes[parent].children;
            let is_el =
                |c: RawNodeId| tree.nodes[c].is_element() && !tree.nodes[c].is_pseudo_element;
            let before = children[..at.min(children.len())]
                .iter()
                .rev()
                .copied()
                .find(|&c| is_el(c));
            let after = children.iter().skip(at).copied().find(|&c| is_el(c));
            // `after` may be the inserted node itself; its successor is the
            // one whose edge-ness can have moved. That mark on the inserted
            // node is load-bearing (#914): a node moved within its parent is
            // not re-cascaded by the move verb, so under a sheet with only
            // `:first-child` / `:last-child` this is its sole restyle.
            let after_next = children.iter().skip(at + 1).copied().find(|&c| is_el(c));
            for c in [before, after, after_next].into_iter().flatten() {
                self.mark_restyle(c, true);
            }
        }
        if flags.contains(ElementSelectorFlags::HAS_EMPTY_SELECTOR)
            && empty_may_flip
            && crate::stylo_impl::empty_can_have_flipped(&self.tree, parent)
        {
            self.note_empty_flipped(parent);
        }
        if is_ol {
            let mut i = at;
            while let Some(&c) = self.tree.nodes[parent].children.get(i) {
                if self.tree.nodes[c].tag() == Some("li") {
                    self.mark_restyle(c, false);
                }
                i += 1;
            }
        }
    }

    /// Restyle, with its subtree, every child of `parent` from index `from`
    /// on: what a structural selector needs after a child-list change
    /// (`note_child_list_changed`).
    ///
    /// **A sweep stops at the first child an earlier sweep stamped** in the
    /// current sibling-mark epoch (`Node::later_siblings_marked`, #2627). A
    /// stamp says that child and every child after it were marked by a sweep
    /// that ran to the end of the list or reached a stamped child; this
    /// sweep stamps what it marked, so that stays true. Every child-list
    /// change of a matched parent comes through `note_child_list_changed`,
    /// whose sweep marks and stamps the child at the change (the inserted one,
    /// or the one after the removed one) whatever its stamp says, so a child
    /// that joins the list after a stamp — or a stamped one moved within the
    /// list — is marked when it arrives; and an inserted child arrives
    /// unstamped (`note_child_inserted`), so a sweep from before it (from 0,
    /// for `:nth-last-child`) does not stop on a stamp it earned elsewhere. What can take the mark back off —
    /// a cascade, element data dropped or replaced, the resolve that takes the
    /// style roots, the shell taking the dirty nodes — moves the epoch on
    /// (`node::invalidate_sibling_marks`), and the next sweep runs in full.
    ///
    /// So the children after a change are marked once per frame, not once per
    /// change: discarding N of 2N rows one call at a time under
    /// `li:nth-child(odd)` visited about 3N²/2 children before, and visits
    /// about 3N now (`discard_churn_tests`). A skipped `mark_restyle` is one
    /// that would have done nothing: the child already carries the hint, or
    /// (no element data yet) is already queued as a style root.
    pub(crate) fn mark_children_from(&mut self, parent: RawNodeId, from: usize) {
        let epoch = crate::node::sibling_mark_epoch();
        let mut i = from;
        while let Some(&c) = self.tree.nodes[parent].children.get(i) {
            // The child at the change itself is always marked, stamp or not:
            // it may be a stamped child that just moved there within its
            // parent (#914 keeps its style, so nothing moved the epoch), and
            // its stamp speaks for the children after its *old* place.
            if i > from && self.tree.nodes[c].later_siblings_marked.get() == epoch {
                break;
            }
            self.tree.invalidation.sibling_mark_steps += 1;
            self.mark_restyle(c, true);
            i += 1;
        }
        debug_assert_eq!(
            epoch,
            crate::node::sibling_mark_epoch(),
            "mark_restyle must not move the sibling-mark epoch"
        );
        for j in from..i {
            let c = self.tree.nodes[parent].children[j];
            self.tree.nodes[c].later_siblings_marked.set(epoch);
        }
    }

    /// Text child `child` of `parent` is about to change between empty and
    /// non-empty (the caller checks that): only `:empty` can see it, and only
    /// if no other child already keeps `parent` non-empty. A text edit that
    /// keeps a node non-empty — every keystroke in an editor paragraph under
    /// `p:empty` — costs nothing.
    pub(crate) fn note_text_emptiness_changed(&mut self, parent: RawNodeId, child: RawNodeId) {
        let Some(p) = self.tree.nodes.get_live(parent) else {
            return;
        };
        if p.selector_flags
            .borrow()
            .contains(ElementSelectorFlags::HAS_EMPTY_SELECTOR)
            && !crate::stylo_impl::other_children_defeat_empty(&self.tree, parent, child)
        {
            self.note_empty_flipped(parent);
        }
    }

    /// `parent`'s `:empty` flipped: restyle it, and its later siblings only
    /// if a sibling combinator was ever matched among its siblings
    /// (`:empty + p` flags `parent`'s own parent). The editor's
    /// `p:empty { min-height: 1lh }` names no sibling, so emptying one
    /// paragraph restyles that paragraph, not every one after it.
    fn note_empty_flipped(&mut self, parent: RawNodeId) {
        self.mark_restyle(parent, true);
        let siblings_selected = self.tree.nodes[parent].parent.is_some_and(|g| {
            self.tree.nodes[g]
                .selector_flags
                .borrow()
                .contains(ElementSelectorFlags::HAS_SLOW_SELECTOR_LATER_SIBLINGS)
        });
        if siblings_selected {
            self.mark_later_siblings(parent, true);
        }
    }

    /// Where an insertion verb may put `child` in `parent`'s child list, given
    /// the index `pos` it asked for (counted after `child` has left the list):
    /// never before a generated box at the start (a `::before`, a list marker)
    /// and never after an `::after` at the end (#1629). CSS 2.1 §12.1 makes
    /// them the element's first and last child boxes whatever is inserted
    /// later, and inserting a child does not re-cascade its parent, so nothing
    /// else would put them back. Reads the first and last child only: O(1),
    /// and an element with no generated box answers `pos`. A generated box
    /// itself is placed by `resolve_pseudo_element`, never through this.
    pub(crate) fn clamp_between_generated(
        &self,
        parent: RawNodeId,
        child: RawNodeId,
        pos: usize,
    ) -> usize {
        if self.tree.nodes[child].is_pseudo_element {
            return pos;
        }
        let (lo, hi) = self.own_children_range(parent);
        pos.clamp(lo, hi)
    }

    /// The range of `parent`'s child list that holds its own (DOM) children:
    /// everything but a generated box at the start (a `::before`, a list
    /// marker) and an `::after` at the end. Reads the first and last child
    /// only (#1629, #1630).
    pub(crate) fn own_children_range(&self, parent: RawNodeId) -> (usize, usize) {
        let children = &self.tree.nodes[parent].children;
        let generated = |i: Option<&RawNodeId>, after: bool| {
            i.and_then(|&c| self.tree.nodes.get_live(c))
                .is_some_and(|n| n.is_pseudo_element && n.is_generated_after() == after)
        };
        let len = children.len();
        let lo = usize::from(generated(children.first(), false));
        // A lone `::before` is first, not last, so `hi >= lo` always.
        let hi = if generated(children.last(), true) {
            len - 1
        } else {
            len
        };
        (lo, hi)
    }

    /// Take `child` out of `parent`'s child list and answer the index it
    /// held (the list's length if it was not there), for
    /// [`Self::note_child_list_changed`]. One scan, where finding the index
    /// and then `retain`ing the rest was two.
    pub(crate) fn remove_from_children(&mut self, parent: RawNodeId, child: RawNodeId) -> usize {
        let children = &mut self.tree.nodes[parent].children;
        match children.iter().position(|&c| c == child) {
            Some(i) => {
                children.remove(i);
                i
            }
            None => children.len(),
        }
    }

    /// [`Self::note_child_list_changed_with`] for `child`, just inserted into
    /// `parent`, finding its index only if a selector can care: a parent no
    /// structural selector was ever matched under (and no `<ol>`) costs no
    /// scan of its children.
    pub(crate) fn note_child_inserted(
        &mut self,
        parent: RawNodeId,
        child: RawNodeId,
        empty_may_flip: bool,
    ) {
        // The child arrives with no sibling-mark stamp (#2627, review of
        // #2651). A stamp earned in another list (or at another place in
        // this one) vouches for the children that followed it there, and a
        // sweep from before it here — `:nth-last-child` sweeps from 0 — would
        // stop on it and skip the children after it. Every insertion verb
        // comes through here (`append_child`, `insert_before`, `insert_child`,
        // `replace_node`), and before the gate below, so the reset does not
        // depend on the new parent's flags.
        if let Some(c) = self.tree.nodes.get(child) {
            c.later_siblings_marked.set(0);
        }
        // Before the structural-selector gate: a row moved in keeps its
        // table part, so no cascade of its own tells the table (#1083).
        self.note_table_children_changed(parent);
        self.note_style_subtree_inserted(parent, child);
        self.note_dir_auto_content(parent);
        let Some(p) = self.tree.nodes.get_live(parent) else {
            return;
        };
        if !p.is_element()
            || (p.tag() != Some("ol") && !p.selector_flags.borrow().intersects(CHILD_LIST_FLAGS))
        {
            return;
        }
        let at = self.child_index(parent, child);
        self.note_child_list_changed_with(parent, at, empty_may_flip);
    }

    /// The index `child` occupies in its parent's child list, for
    /// [`Self::note_child_list_changed`].
    pub(crate) fn child_index(&self, parent: RawNodeId, child: RawNodeId) -> usize {
        self.tree.nodes[parent]
            .children
            .iter()
            .position(|&c| c == child)
            .unwrap_or(self.tree.nodes[parent].children.len())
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
