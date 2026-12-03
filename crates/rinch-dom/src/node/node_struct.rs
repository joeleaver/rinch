//! [`Node`], one node of the DOM tree, with every field it carries.

use std::cell::Cell;
use std::collections::HashMap;
use std::sync::atomic::AtomicBool;

use atomic_refcell::AtomicRefCell;
use peniko::Brush;
use selectors::matching::ElementSelectorFlags;
use servo_arc::Arc as ServoArc;
use style::Atom;
use style::properties::PropertyDeclarationBlock;
use style::shared_lock::{Locked, SharedRwLock};

use crate::animation::types::AnimationSpec;
use crate::computed_style::SharedComputedStyle;
use crate::transition::TransitionSpec;

use super::{
    DirtyFlags, DisplayMode, InlineLayout, LayoutResult, NodeKind, PaintedState, RawNodeId,
    SpellingMarks, StyloData,
};

/// A text control's displayed text: `(caret x, caret y, full width, height,
/// line offset)` in logical px (#1721, #827) — the caret in the layout's own
/// x, and where the layout's x = 0 stands in the column before any scroll
/// (`form_control::field_line_offset`, #2939).
pub(crate) type InputLineMetrics = (f32, f32, f32, f32, f32);

/// A node in the DOM tree.
pub struct Node {
    /// This node's ID (its slab key).
    pub id: RawNodeId,
    /// What kind of node this is.
    pub kind: NodeKind,
    /// Parent node ID.
    pub parent: Option<RawNodeId>,
    /// Child node IDs in order.
    pub children: Vec<RawNodeId>,
    /// Attributes (name → value).
    ///
    /// Read freely. Two keys must go through the document API rather than this
    /// map: **`id`**, whose write must use [`Node::write_attribute`] /
    /// [`Node::erase_attribute`] so that [`Node::id_atom`] stays in step, and
    /// **`selected`**, whose write must use `RinchDocument::set_attribute` /
    /// `::remove_attribute` so that [`Node::selectedness`] does (#692) — a
    /// `selected` inserted here would leave the option's live selectedness
    /// untouched and the `<select>` would not see it. Other keys may be written
    /// directly and several sites under `crates/rinch/src/app/` do (`value`,
    /// `data-preedit`, the `data-text-sel*` trio, …); none of them writes
    /// either of those two.
    pub attributes: HashMap<String, String>,
    /// The `id` attribute, interned (#675).
    ///
    /// Stylo's `SelectorMap` files a rule whose rightmost compound carries an
    /// `#id` into the **id bucket only** — `Bucket::ID` writes `id_hash`,
    /// `Bucket::Universal` writes `other`, and `find_bucket` keeps exactly one.
    /// `get_all_matching_rules` then consults that bucket behind
    /// `if let Some(id) = rule_hash_target.id() { … }`, with no `else` and no
    /// fallback, so an element whose `TElement::id()` answers `None` is never
    /// offered a single id-keyed rule. `has_id` is the *predicate*, reached
    /// only after some bucket hands the rule over — so it was implemented
    /// correctly the whole time and never ran **for an id-bucketed rule**.
    ///
    /// An id on the *ancestor* side is a different rule and always worked:
    /// `#a > p` is bucketed by the rightmost compound, `p`, so it was offered
    /// to every `<p>` whatever `id()` answered, and `has_id` then ran on the
    /// parent and matched. That asymmetry is why the bug was hard to see, and
    /// `tests/it/style_and_selectors/id_selector_tests.rs` labels its `#a > p` assertion as the fixed
    /// point it is.
    ///
    /// `id()` returns a **reference**, so the atom has to be stored — this is
    /// the one attribute that cannot be interned per call the way
    /// `each_class` interns classes. Three consumers read it:
    /// `selector_map`'s bucket lookup, `bloom.rs`'s
    /// `each_relevant_element_hash`, and stylo's id-based invalidation.
    ///
    /// **Invariant:** `id_atom == attributes.get("id").map(Atom::from)`.
    /// [`Node::write_attribute`] and [`Node::erase_attribute`] are the only two
    /// places that write the `id` key, and they maintain it. That is a fact
    /// about today's call sites, not something the type system holds —
    /// `attributes` is `pub` — so [`Node::id_atom`] debug-asserts the invariant
    /// instead: a direct write of `id` fails loudly in every debug test rather
    /// than silently un-fixing #675. The assert is compiled out in release.
    pub(super) id_atom: Option<Atom>,
    /// Whether the node carries `data-text-sel="true"`, the read-only text
    /// selection the shell writes on an IFC root. Kept by
    /// [`Node::write_attribute`] / [`Node::erase_attribute`] like `id_atom`, so
    /// the paint and damage paths ask a `bool` per IFC root rather than hash an
    /// attribute name (review of #1706: the lookup cost a hover frame 3.6%).
    pub(super) text_sel: bool,
    /// The node whose content this positioned box highlights
    /// ([`rinch_core::dom::DomContent::set_highlight_owner`], #2666): paint
    /// draws it as part of that node's paint, over its backgrounds and under
    /// its text, rather than in its own place in the stacking order.
    pub(crate) highlight_owner: Option<RawNodeId>,
    /// The misspelled words a text control shows (#2862), written by the
    /// runtime's spellchecker through `RinchDocument::set_spelling_marks`.
    /// `None` for every node that has none, which is every node of an app
    /// whose fields were never checked.
    pub(crate) spelling: Option<Box<SpellingMarks>>,
    /// A `<textarea>`'s dirty value flag, for the one state the `value`
    /// attribute cannot carry: **dirty with no attribute**, which removing the
    /// attribute leaves (#1222). While the attribute is present its presence
    /// is the flag ([`crate::form_control::control_value`]); this records that
    /// it was removed, so the field shows `""` rather than falling back to its
    /// text children. rinch-web's removal writes `.value = ""`, which sets the
    /// browser's flag, and only a form reset clears that — which desktop does
    /// not model — so nothing clears this either.
    pub value_dirty: bool,
    /// An `<img>` alt placeholder too small for its box shows its alt text
    /// inline with its `width`/`height` dropped from its Taffy style (#2309,
    /// [`crate::img_placeholder::ignores_size`]): whether the style it was
    /// last given dropped them, so `sync_img_placeholder` knows when to
    /// rebuild it (a failure or a picture arriving changes it without a
    /// restyle).
    pub img_size_ignored: bool,
    /// A single-line `<input>`'s horizontal scroll, in logical px: how far its
    /// one unwrapped line of text is moved left so the caret stays in view
    /// (#1721). `NaN` until the field is focused (and again after it loses
    /// focus), which [`crate::form_control::input_scroll_x`] reads as "start
    /// from 0 and centre the caret if it is out of view", Chrome 155's focus
    /// reveal. Read and written only through that function, which every
    /// consumer of the field's text geometry asks.
    pub input_scroll_x: Cell<f32>,
    /// Dirty flags for incremental updates.
    pub dirty: DirtyFlags,
    /// Scroll offset (x, y), on the device pixel grid once
    /// [`NodeTree::mark_scrolled`](super::NodeTree::mark_scrolled) has seen it (#1543).
    pub scroll_offset: (f64, f64),
    /// The part of the last wheel scroll that fell below the device pixel
    /// grid (x, y), under one device pixel. The wheel adds it back before
    /// its next delta, so a run of sub-pixel deltas (a slow touchpad) still
    /// adds up rather than snapping back to where it started (#1543).
    pub scroll_remainder: (f64, f64),
    /// Taffy layout node ID.
    pub taffy_id: Option<taffy::NodeId>,
    /// Computed layout result.
    pub layout: LayoutResult,
    /// For an atomic inline with an entry in
    /// `AtomicInlineCaches::keyword_inline_cb_width` (or, for a box with a percentage
    /// inline size, in `AtomicInlineCaches::percent_inline_cb_width`, regress-017):
    /// the size it had before
    /// `resolve_percentage_inline_blocks` first resolved it against a
    /// containing block — measured as `auto`, under max-content space, which
    /// for an `auto`-width box is its **max-content contribution** (#1476).
    /// `layout` is the size it has now, which that pass may have capped; an
    /// inline formatting context asked how wide the box *could* be must line
    /// it up at this one, or a container sized from that answer stays as
    /// narrow as the cap made it. Not meaningful without the entry: the box
    /// then has its natural size.
    pub(crate) natural_inline_size: (f32, f32),
    /// The unrounded max-content width the last shrink-to-fit resolution of
    /// this atomic inline measured — current under the same condition as
    /// `natural_inline_size`, and what lets a still-resolved box be resolved
    /// against another width without measuring it again.
    pub(crate) natural_max_width: f32,
    /// An atomic inline's baseline, from its border-box top, as its detached
    /// compute last laid it out (`RinchDocument::measure_inline_blocks`):
    /// what it hands parley as its `InlineBox::baseline` (#663). `None` lines
    /// it up by its bottom edge — a replaced element, a box with no line in
    /// it or one whose `overflow` is not `visible` (CSS 2.1 §10.8.1).
    pub(crate) atomic_baseline: Option<f32>,
    /// Whether `atomic_baseline` has been computed: the box has been measured
    /// as an atomic inline at least once. A box that became one by a
    /// restyle around it (a flex item whose container became a block) has
    /// not, and is measured before the IFC that lines it up (#663).
    pub(crate) atomic_baseline_known: bool,
    /// The box this node was last **painted** in, for dirty-region
    /// computation: where its old pixels are, and so what a frame that moves it
    /// has to clear.
    ///
    /// Not "the previous layout pass's box". Layout never writes this field;
    /// it changes `layout` and pushes the node to `paint_dirty_nodes`, and
    /// [`NodeTree::consume_paint_dirty`](super::NodeTree::consume_paint_dirty) — run by the paint that consumes the
    /// region — brings it level with `layout`. So any number of layout passes
    /// between two paints is safe. It used to be overwritten by every pass,
    /// which lost the painted rect whenever a frame resolved twice (the
    /// editor's caret pass does, and so do two pointer moves between paints)
    /// and left the old caret, selection or dragged panel painted where it
    /// was — papered over with a full repaint per keystroke until the
    /// ownership moved here.
    ///
    /// Meaningful only while [`Self::painted`] is `Some`: a node that has not
    /// been painted since it was created or removed has no old pixels.
    pub prev_layout: LayoutResult,
    /// The rest of what this node was last painted *with*, beside
    /// `prev_layout`: its own ink reach and its own transform. `None` until a
    /// paint consumes the node, and again once a removal has recorded its old
    /// rect. Written only by [`NodeTree::consume_paint_dirty`](super::NodeTree::consume_paint_dirty).
    ///
    /// Everything here is **parent-relative**, like `prev_layout`, so the
    /// absolute rect a node was painted in is the sum of these up its box-tree
    /// chain (`paint::previous_painted_rect`) — exact whether it was the node
    /// or an ancestor that moved, and exact when its ink or transform changed
    /// in the same frame, because what is summed is what was painted rather
    /// than today's values moved back by a delta. Relative storage is also why
    /// only the nodes a paint consumes need updating: a node that was not
    /// paint-dirty was not moved, restyled or re-transformed, so what it was
    /// painted with is still what it has.
    pub painted: Option<PaintedState>,
    /// CSS display mode (parsed from style attribute).
    pub display_mode: DisplayMode,
    /// If this node is an inline child, which IFC root owns it.
    /// Derived cache — cleared on any structural mutation.
    pub ifc_root: Option<RawNodeId>,
    /// A past `mark_inline_descendants` pass removed this node's Taffy node
    /// from the list that should hold it — the **departure record** for the IFC
    /// detach (#597), and the exact counterpart of [`Self::contents_spliced`]
    /// for the `display: contents` splice (#520).
    ///
    /// The detach itself is correct: inline content is laid out by Parley and
    /// drawn by its IFC root, so it must not also be a Taffy child. What was
    /// missing is the other direction. Nothing put a box back when the reason
    /// for taking it out went away, so an element restyled from inline-level to
    /// block-level at runtime ended with no Taffy parent, its parent's child
    /// list empty, and whatever box it had while it was inline — laid out by
    /// nobody, and (its `ifc_root` having been cleared) drawn by nobody either.
    ///
    /// Read by `reattach_departed_ifc_children`, which rebuilds the departed
    /// node's effective Taffy parent's child list. Set only where a
    /// `remove_child` actually happened, so a node this pass never held is not
    /// claimed as departed.
    pub ifc_detached: bool,
    /// Cached Parley inline layout (only set on IFC root nodes).
    /// Derived cache — cleared on any mutation to inline children.
    pub text_layout: Option<Box<InlineLayout>>,
    /// Cached Parley layout for standalone text nodes (not part of IFC).
    /// Built after Taffy layout using the computed width.
    pub cached_text_parley: Option<Box<parley::layout::Layout<Brush>>>,
    /// Cached computed style string (merged class + inline styles).
    /// Populated during style recomputation; used by inline text layout.
    pub computed_style_str: String,
    /// Whether this node is currently under the cursor (for CSS :hover).
    pub is_hovered: bool,
    /// Whether this node is the focused node (for CSS :focus). Set on exactly
    /// one node — `update_focus` never propagates it to ancestors (unlike
    /// `update_active`).
    pub is_focused: bool,
    /// Whether focus arrived via the keyboard (for CSS :focus-visible).
    /// Only ever set on the focused node: Tab-driven focus sets it,
    /// pointer-driven focus clears it, and losing focus clears it.
    pub is_focus_visible: bool,
    /// Whether this node is currently being pressed (for CSS :active).
    pub is_active: bool,
    /// Whether this is an anonymous block box created by the layout engine.
    /// These wrap runs of inline children in mixed-content block containers
    /// (CSS "anonymous block boxes"). Transparent to editing operations.
    ///
    /// **Such a box is deliberately not in the DOM tree** (#566): its `parent`
    /// is `None`, no node's `children` holds it, and it reaches its run through
    /// [`Self::run_members`] instead. See that field.
    pub is_anonymous_block_box: bool,
    /// The inline run an anonymous block box stands for, in document order —
    /// empty on every other node (#566).
    ///
    /// An anonymous box is a **box-tree** construct (CSS 2.1 §9.2.1.1), and
    /// CSS inheritance and selector matching both operate on the **element**
    /// tree. Putting the box in `children` and reparenting its run into it —
    /// which is what this engine used to do — therefore made the box lie about
    /// the author's tree to everything that reads `parent` or `children`:
    /// `remove_child`'s `retain` became a no-op, `insert_before`'s `position()`
    /// failed and fell through to `push`, `next_sibling` answered with the box,
    /// `:nth-child` counted it, and a re-cascaded descendant inherited from it.
    ///
    /// So the run is recorded here rather than adopted. Members keep their real
    /// parent and their real slot; each one points back through
    /// [`Self::run_box`]. Everything that walks the *box* tree rather than the
    /// element tree — paint, hit testing, stacking, the Taffy child lists —
    /// goes through [`crate::RinchDocument::box_tree_children`], which is the
    /// one place those two trees are reconciled.
    pub run_members: Vec<RawNodeId>,
    /// The anonymous block boxes this node is the container of (#566).
    ///
    /// The **downward** half of a box's edge, and the reason invariant A in
    /// [`crate::RinchDocument::dom_tree_violations`] is total rather than
    /// exempted. A box has `parent = Some(container)` and is deliberately
    /// absent from `children`, which is exactly the state A forbids for an
    /// ordinary node — so without this list the box could only be *carved out*
    /// of the check that exists to catch its own historical defect class. With
    /// it, A says the same thing about every node in the slab:
    ///
    /// > `n.parent == Some(p)` ⟺ `n` appears in **exactly one** of
    /// > `p.children` or `p.run_boxes`.
    ///
    /// Boxes stay out of `children` because `children` is the **author's**
    /// tree — what `remove_child`, `insert_before`, `next_sibling` and every
    /// selector index read. A second list keeps the box-tree edge recorded
    /// without putting it anywhere those look.
    ///
    /// It also makes [`crate::RinchDocument::box_tree_children`]'s common case
    /// O(1) (`run_boxes.is_empty()`) rather than a per-child slab scan. That
    /// was the original motivation and it did **not** survive measurement — the
    /// scan it replaces is indistinguishable from this on a 2,000-child
    /// container with no run, in both the paint and layout paths. Treat the
    /// bound as structural insurance, not a speedup; the invariant is what
    /// earns the field.
    ///
    /// **This does not replace [`Self::run_box`]**, which answers a different
    /// question. This one is *membership* — has this container any runs at all.
    /// That one is *ordering* — which child the box stands at, so a run that is
    /// non-contiguous in `children` still emits its box exactly once.
    pub run_boxes: Vec<RawNodeId>,
    /// The anonymous block box whose run this node belongs to, if any (#566).
    ///
    /// The inverse of [`Self::run_members`], and the thing that lets
    /// [`crate::RinchDocument::box_tree_children`] answer without a search: a
    /// child carrying `Some(b)` is drawn by `b`'s inline formatting context, so
    /// the box tree shows `b` in its place.
    ///
    /// **Not `ifc_root`**, which looks like it would serve and does not:
    /// `setup_inline_formatting_contexts` resets every `ifc_root` to `None`
    /// *after* `create_anonymous_block_boxes` has run, so at the moment the
    /// Taffy child lists are rebuilt it still holds the previous pass's value.
    pub run_box: Option<RawNodeId>,
    /// Whether the boxes this node contributes to its parent's flow include an
    /// **in-flow block-level** one — recursing through the two kinds of node
    /// that contribute their children's boxes rather than one of their own
    /// (#513).
    ///
    /// Derived state, recomputed by
    /// `RinchDocument::recompute_contributes_in_flow_block` at the top of every
    /// structural pass, exactly as `ifc_root` is: over the whole slab on a
    /// whole-document pass (`ifc_dirty`), over the regions it sets up on a
    /// scoped one (`crate::ifc_scope`). Never invalidated per mutation site —
    /// creating or destroying an in-flow block-level box takes a structural
    /// change or a `display`/`position` change, and every one of those seeds a
    /// structural pass reaching the node's region.
    ///
    /// The rule, in one place:
    ///
    /// ```text
    /// contributes_in_flow_block(n) =
    ///     role(n) == InFlowBlock
    ///  || (role(n) == Contents             && any child contributes)
    ///  || (n is a `display: inline` element && any child contributes)
    /// ```
    ///
    /// where `role` is [`Self::inline_flow_role`]. The recursion **stops at an
    /// atomic inline** — an `inline-block`, `inline-flex` or `inline-grid` is
    /// a formatting context in its own right, so a block inside one is that
    /// box's business and not its parent's (#592) — and `OutOfFlow`, `NoBox`
    /// and `Comment` contribute nothing, which is the same three-way rule every
    /// other IFC decision consumes.
    ///
    /// # What it is for
    ///
    /// Two questions, one answer, and they were two recursive scans before:
    ///
    /// * [`Self::is_split_inline`] — whether a `display: inline` element is
    ///   **broken around** block-level content (CSS 2.1 §9.2.1.1), which is
    ///   #513's subject; and
    /// * whether a `display: contents` wrapper is *transparent* to the
    ///   surrounding inline formatting context, which `ifc.rs`'
    ///   `contents_is_inline_transparent` answers by a per-call subtree walk —
    ///   so a chain of nested wrappers is rescanned once per ancestor.
    ///
    /// The second is deliberately **not** switched over to this field yet. The
    /// two answers differ, measured rather than reasoned: this field recurses
    /// through a `display: inline` element and that scan does not, so a wrapper
    /// holding `<a>x<div/>y</a>` is opaque here and transparent there. Until
    /// the split lands, that difference is observable — see
    /// `split_inline_predicate_tests`.
    pub contributes_in_flow_block: bool,
    /// The block container whose **box-tree and Taffy child lists hold this
    /// out-of-flow box**, when that is not its DOM parent (#591).
    ///
    /// `Some(host)` exactly when this node is an out-of-flow box
    /// ([`InlineFlowRole::OutOfFlow`](super::InlineFlowRole::OutOfFlow)) and at least one non-atomic
    /// `display: inline` element stands between it and `host` — the nearest
    /// ancestor that is neither such an inline element nor a `display:
    /// contents` wrapper. Such an inline is detached into its IFC whole, so a
    /// box left in its Taffy child list is laid out by nobody; CSS 2.1 §9.4.2
    /// says the box does not split the inline either, so no anonymous box
    /// takes it. It is therefore made a **unit of the host** — `collect_run_units`
    /// emits it right after the inline element it sits in, `box_tree_children`
    /// of the inline omits it, and [`crate::RinchDocument::box_tree_parent`]
    /// answers the host — which is what gives it the host's Taffy list (its
    /// containing block in CSS, or the ICB through #204), the host's paint
    /// sequence, and the host's `layer_bounds`.
    ///
    /// Recomputed from scratch every `ifc_dirty` pass by
    /// `RinchDocument::recompute_contributes_in_flow_block`, which reports every
    /// box whose value changed; `RinchDocument::rehome_hoisted_out_of_flow` then
    /// rebuilds the Taffy lists of the old and new host — a span restyled to
    /// `inline-block` un-hoists its box, a span restyled back re-hoists it. An atomic inline (`inline-block`, `inline-flex`,
    /// `inline-grid`) resets the walk: a box inside one belongs to it, as the
    /// `DropdownMenu` root's panels do.
    pub hoisted_out_of_flow_to: Option<RawNodeId>,
    /// Whether a descendant reached through non-atomic inline elements and
    /// `display: contents` wrappers carries [`Self::hoisted_out_of_flow_to`]
    /// (#591). `true` on the host and on every transparent node between it and
    /// the box; `false` above the host. It is the O(1) gate that sends
    /// `box_tree_children` down its unit-collecting path for exactly the
    /// containers and inlines that need it, and nothing else.
    pub hosts_hoisted_out_of_flow: bool,
    /// Whether this box lies strictly between an absolute box and the
    /// containing block that box was placed against at the last layout — a
    /// non-parent ancestor or the initial containing block (#386) — so that
    /// its scroll offset is part of that box's position
    /// (`out_of_flow::place_absolute`). A scroll of a node without the flag
    /// re-places nothing. Set by the layout read-back; cleared by the next.
    pub(crate) on_abs_chain: bool,
    /// Whether this is a `position: fixed` box whose containing block is an
    /// ancestor — one with a `transform` or `contain: paint`/`layout`
    /// ([`Node::establishes_fixed_containing_block`]) — and not the viewport
    /// (#1372). Such a box is placed, clipped, scrolled, painted and hit as
    /// an absolute box resolved against that ancestor, so
    /// [`Node::box_position`] answers `absolute` for it. Kept by the cascade
    /// (`RinchDocument::sync_fixed_containment`): set when the box is styled,
    /// and for every fixed descendant of a box that starts or stops being
    /// such a containing block.
    pub(crate) fixed_contained: bool,
    /// Whether this node is in [`OutOfFlowState::ancestor_absolutes`](crate::OutOfFlowState::ancestor_absolutes): the set's
    /// membership test without the lookup, for the two places that ask it of
    /// every absolute box (a style site, the layout read-back).
    pub(crate) abs_ancestor_recorded: bool,
    /// Whether this node's Taffy style currently carries a size baked from a
    /// **non-parent ancestor's** padding box
    /// (`OutOfFlowKind::AncestorAbsolute`) — so that a box which stops
    /// resolving against an ancestor with no restyle of its own (a box
    /// between them became `display: contents`) can be put back. Only ever
    /// set on a node in [`OutOfFlowState::ancestor_absolutes`](crate::OutOfFlowState::ancestor_absolutes).
    pub(crate) abs_ancestor_baked: bool,
    /// Where this absolute box's **static position** lies on the inline
    /// axis of its containing block, as the last layout found it — start,
    /// centre or end, by how it is aligned (`out_of_flow::StaticAnchor`,
    /// `RinchDocument::resolve_static_shrink_to_fit`, #1404). An auto-width
    /// box with both inline insets `auto` is shrunk to fit in the room that
    /// leaves it, and every bake of its size reads it. `StaticAnchor::EDGE`
    /// (the block's start edge: the whole width) on every other box.
    pub(crate) abs_static_anchor: crate::out_of_flow::StaticAnchor,
    /// Whether this node is a CSS pseudo-element (::before or ::after).
    /// Pseudo-element nodes are synthetic children created during style resolution
    /// and are cleaned up before re-resolution to avoid duplicates.
    pub is_pseudo_element: bool,
    /// Whether this generated box is an `::after` — its element's **last**
    /// child box. Every other generated box (a `::before`, a list marker)
    /// is the first. The insertion verbs read it to keep a child they insert
    /// between the two (#1629, `RinchDocument::clamp_between_generated`).
    pub(crate) is_generated_after: bool,
    /// This node is the `outside` list marker `resolve_list_marker` generated
    /// for its parent `<li>` (#1356): a box out of flow that
    /// [`crate::list_marker`] places beside the item's first line box,
    /// hanging in the list's padding, as a browser places an outside
    /// `::marker`. `None` for every other node.
    pub(crate) outside_marker: Option<crate::list_marker::OutsideMarker>,
    /// The marker pass that last walked up through this node
    /// (`BlockStructure::marker_walk_stamp`).
    pub(crate) marker_walk: u64,
    /// Typed computed style derived from Stylo, the primary source for layout
    /// and paint. **Shared** with every node whose style is equal and copied
    /// on write ([`SharedComputedStyle`]): read it as a `ComputedStyle`
    /// (`node.computed_style.display`), change it in place through
    /// [`SharedComputedStyle::make_mut`], or assign a new one with
    /// `node.computed_style = style.into()`.
    pub computed_style: SharedComputedStyle,
    /// Parsed CSS transition specs for this node.
    pub transition_specs: Vec<TransitionSpec>,
    /// Parsed CSS animation specs for this node.
    pub animation_specs: Vec<AnimationSpec>,
    /// Whether this node has been styled at least once.
    /// Prevents transitions from firing on initial style application.
    pub has_been_styled: bool,
    /// First styled since the last layout: it has never been rendered, so it
    /// has no before-change style and a re-cascade in the same frame starts
    /// no transition (css-transitions-1 §3). An insertion cascades its new
    /// subtree on the spot and a later insertion in the same frame can move
    /// it (`li:nth-child(odd)` under two prepends); that second cascade is
    /// still its first rendered style. Cleared by `resolve_layout` after the
    /// frame's style pass, from `Invalidation::styled_unrendered`.
    pub styled_unrendered: bool,

    // === Stylo CSS engine fields ===
    /// Stylo element data containing computed CSS values.
    /// This is the primary source of truth for CSS after Stylo migration.
    pub stylo_element_data: StyloData,
    /// Selector flags set during CSS matching.
    pub selector_flags: AtomicRefCell<ElementSelectorFlags>,
    /// Whether this node has a snapshot for animation/transition.
    pub has_snapshot: bool,
    /// Whether the snapshot has been handled.
    pub snapshot_handled: AtomicBool,
    /// Shared lock for Stylo (reference to document's lock).
    pub guard: SharedRwLock,
    /// Cached parsed inline style attribute (Stylo PropertyDeclarationBlock).
    /// Populated when style attribute is set, used by Stylo for cascade.
    pub style_attribute_cache: Option<ServoArc<Locked<PropertyDeclarationBlock>>>,
    /// The declarations this element's presentational attributes map to
    /// (#684): `width` / `height` on an `<img>`, `<video>` or `<iframe>`.
    /// Stylo cascades them below every author rule and above the UA sheet's
    /// normal rules
    /// (`synthesize_presentational_hints_for_legacy_attributes`). Rebuilt by
    /// `RinchDocument::sync_presentational_hints` on each write or removal of
    /// a mapped attribute; `None` when no attribute maps to anything.
    pub presentational_hints: Option<ServoArc<Locked<PropertyDeclarationBlock>>>,
    /// This element's style **without** its running `color` / `font-size`
    /// transitions and animations, when it has any (#777, #787); `None`
    /// otherwise.
    ///
    /// Such an element is cascaded twice: once as the rules alone give it
    /// (this), and once with the samples added at Stylo's animation and
    /// transition levels, which is the primary style — what its descendants
    /// inherit and its own `em` lengths resolve against. The cascade's
    /// transition diff, a keyframe's underlying value and the transition and
    /// animation specs are read from this one, so a sample is never mistaken
    /// for a change of the cascaded value. See
    /// `RinchDocument::animation_override`.
    pub base_style: Option<ServoArc<style::properties::ComputedValues>>,
    /// This cell's or caption's place in its table (`table_layout`).
    pub table_cell: Option<Box<crate::table_layout::TableCell>>,
    /// This table's columns and spacing (`table_layout`).
    pub table_box: Option<Box<crate::table_layout::TableBox>>,
    /// A cell standing in an anonymous inline-table's place
    /// (`ComputedStyle::anonymous_inline_table`): what its `vertical-align`
    /// moved, as [`crate::table_layout::TableCell`]'s `shift` and
    /// `kids_shift` say for a table's cell (#2514).
    pub anon_cell: Option<Box<crate::table_layout::CellShift>>,
    /// An `<option>`'s **live selectedness**, once something has set it (#692).
    ///
    /// HTML gives an `<option>` two states, and they come apart. The `selected`
    /// content attribute is the option's *default* selectedness
    /// (`defaultSelected`); its live selectedness is what the `<select>` reports,
    /// and the rule that moves it is "whenever an option's selectedness is set
    /// to true, every other option of its select is set to false". So the last
    /// option **set** is the selected one, which is not in general the last one
    /// carrying the attribute — measured in Chrome 150, writing `selected` on
    /// option 1 and then option 0 leaves *option 0* selected with both
    /// attributes present.
    ///
    /// `None` is the state of an element nothing has ever written `selected` to
    /// — every `<option>` that does not carry the attribute, and every element
    /// that is not one. It has **no producer in combination with a present
    /// `selected` attribute**: `RinchDocument::set_attribute` seeds this on the
    /// attribute's absent→present transition and is the only path that writes
    /// the `selected` key, `set_inner_html` included (it parses and then calls
    /// `set_attribute` / `append_child` per node, `style_resolution/mod.rs`'s
    /// `create_node_from_parsed`). So `collect_options` reads this alone and
    /// never falls back to the attribute — a direct write into
    /// [`Node::attributes`] would not be seen, which is why `selected` joins
    /// `id` in that field's "go through the document API" rule.
    ///
    /// `crate::select` owns every write; see `resolve_select_model`.
    pub selectedness: Option<bool>,
    /// Set during Stylo selector matching when a `:hover` pseudo-class is
    /// evaluated against this node. Nodes without this flag can skip style
    /// invalidation on hover changes because no CSS rule depends on their
    /// hover state. Cleared before each style re-resolution so stale flags
    /// don't persist after class changes.
    pub hover_sensitive: Cell<bool>,
    /// Set by Stylo when `:active` is evaluated during selector matching.
    pub active_sensitive: Cell<bool>,
    /// Set by Stylo when `:focus` is evaluated during selector matching.
    pub focus_sensitive: Cell<bool>,
    /// Whether this element's last cascade resolved a viewport unit (`vw`,
    /// `vh`, `vmin`, `vmax`, and their `s`/`l`/`d` variants) — in its own
    /// style or in one of its `::before` / `::after` styles. Read from Stylo's
    /// `ComputedValueFlags::USES_VIEWPORT_UNITS` at every cascade of the node.
    ///
    /// A viewport resize that flips no media query restyles exactly the
    /// elements carrying this flag (and what inherits from them), instead of
    /// the whole document. See `RinchDocument::restyle_for_viewport_change`.
    pub uses_viewport_units: Cell<bool>,
    /// Whether this element's **layout parent** (its DOM parent, or the
    /// nearest ancestor that is not `display: contents` when it is — #998)
    /// is a flex or grid container, by either outside (`flex`/`inline-flex`,
    /// `grid`/`inline-grid`).
    ///
    /// Set at every cascade of this node from `layout_parent_style` — the same
    /// style Stylo's adjuster blockifies against — so it stays in step with
    /// blockification for free: a container's `display` moving to or from
    /// flex/grid re-cascades its children (`child_cascade` follows an inherited
    /// *or* `display` change), and a `display: contents` wrapper's own move
    /// reaches its effective children the same way blockification does.
    ///
    /// The one thing [`Node::creates_stacking_context`] cannot answer from
    /// `self.computed_style` alone (#542): per css-flexbox-1 §5.4 and
    /// css-grid-1 §6, `z-index` applies to a flex or grid *item* as though it
    /// were positioned, even at `position: static`, and that needs this fact
    /// about the parent rather than anything the item's own cascade computes.
    pub is_flex_or_grid_item: Cell<bool>,
    /// Paint's in-flow extent of this box (`paint::phases`, #2276), relative
    /// to its border-box origin, stamped with the tree's `layout_epoch` it
    /// was measured in, plus one (`0`: never measured). On the node, so a
    /// look-up costs a compare, not a borrow (#2958's perf round).
    pub(crate) phase_extent: Cell<(u64, [f32; 4])>,
    /// Whether this box's in-flow run paints in Appendix E phases
    /// (`paint::phases::splits`): `(layout_epoch + 1) << 1 | answer`, `0`
    /// when never asked.
    pub(crate) phase_split: Cell<u64>,
    /// [`crate::computed_style::ComputedStyle::has_filter`], cached at the
    /// same cascade-time moment as [`Self::is_flex_or_grid_item`] (#542, perf
    /// review). `creates_stacking_context` and the containing-block
    /// predicates read this field instead of asking the style on every
    /// hit-test and paint walk; see [`Self::has_filter`].
    pub filter_creates_stacking_context: Cell<bool>,
    /// The last offscreen raster paint drew for this box's `filter` (#2719),
    /// kept with what it was drawn from: a later paint with the same key
    /// draws it as an image instead of painting and filtering again.
    /// Cleared when it may have gone stale (`paint::raster_cache`).
    pub(crate) raster_cache:
        std::cell::RefCell<Option<Box<crate::paint::raster_cache::RasterCache>>>,
    /// For an IFC root: whether its containing block's content height is
    /// **definite** — the root's own height, or its parent's for an
    /// anonymous block box — as Taffy took it at the root's last final
    /// layout (#2427): a percentage `top`/`bottom` of a relative inline
    /// element resolves against that height only then
    /// (`crate::ifc::leaf_height_is_definite`).
    pub containing_block_height_definite: Cell<bool>,
    /// Some descendant of this element needs its style recomputed — the path
    /// Stylo's invalidator marks from an invalidated element down to each
    /// descendant it invalidated (`TElement::set_dirty_descendants`), and the
    /// one `resolve_styles` follows. Cleared as the resolve walks it.
    pub style_dirty_descendants: Cell<bool>,
    /// This child, and every child after it in its parent's list, carries the
    /// subtree restyle a structural selector's sweep gives it
    /// (`RinchDocument::mark_children_from`), as of the sibling-mark epoch
    /// stored here (`node::sibling_mark_epoch`; `0` is never). A sweep stops
    /// at the first child stamped with the current epoch, so discarding or
    /// inserting rows one call at a time under `li:nth-child(odd)` marks each
    /// later sibling once per frame instead of once per call (#2627).
    pub later_siblings_marked: Cell<u64>,
    /// This element's style, or its `::before` / `::after` content, uses
    /// `attr()`: any attribute write restyles it, whether or not a generated
    /// box exists yet (`invalidation::note_attribute_change`). Cleared before
    /// each cascade of the element and set when that cascade, or a pseudo
    /// resolution after it, asks `TElement::get_attr` for an attribute.
    pub content_reads_attrs: Cell<bool>,
    /// The inline `style` block was replaced since this element last matched
    /// selectors, so its rule node holds the old one (#2571). Set by
    /// `RinchDocument::cache_inline_style`, cleared by a match. A write
    /// through `set_styles` that is not inset-only restyles the element
    /// anyway; the inset fast path does not, and a later recascade-only
    /// cascade (an inherited change above it) must match again rather than
    /// keep the rule node with the old insets.
    pub inline_style_unmatched: Cell<bool>,
    /// The document's style sheets stop at this node (#2357,
    /// `DomContent::isolate_styles`): its descendants answer `false` to
    /// Stylo's `TElement::matches_user_and_content_rules`, so they match
    /// only user-agent rules, presentational hints and their `style`
    /// attribute — Stylo's own gate for native anonymous content, the same
    /// one a shadow root's contents pass. Inheritance is untouched.
    pub style_isolated: bool,
    /// Whether an ancestor has [`Self::style_isolated`] set, as of this
    /// element's last style visit (`resolve_styles_recursive` sets it from
    /// the parent's, top-down, on every visit). `matches_user_and_content_rules` reads it, so the check is O(1)
    /// rather than a walk of the ancestors per cascade, per pseudo-element
    /// and per invalidation (review of #2366: +3.7% on 15 full restyles of
    /// 6,040 elements 40 deep).
    pub under_isolated: Cell<bool>,
    /// A form control's shaping caches ([`super::cold::FormCaches`]), allocated on
    /// its first write: empty, and one pointer wide, on every other node.
    pub(crate) form_caches: super::cold::FormCachesSlot,

    /// When set, this block uses a fixed estimated height in Taffy instead of
    /// measuring via Parley. Used by contenteditable block virtualization to
    /// collapse off-screen blocks. IFC building and painting are skipped.
    pub estimated_height: Option<f32>,

    /// Layout state only out-of-flow boxes, anonymous block boxes,
    /// line-clamped boxes and empty `<li>`s hold ([`super::cold::RareLayout`]):
    /// `None` on every other node. Read through [`Node::rare_layout`],
    /// written through [`Node::set_rare_layout`].
    pub(super) rare_layout: Option<Box<super::cold::RareLayout>>,

    /// True while a `sync_display_contents` pass has this node's children
    /// spliced into an ancestor's Taffy child list (and the node's own Taffy
    /// node detached) because it computed `display: contents` — and no later
    /// pass has healed that state (#520).
    ///
    /// Set by `sync_display_contents` on every node it treats as contents;
    /// cleared by the same function when the node no longer computes
    /// `Contents` (after rebuilding the node's own Taffy child list and its
    /// flattening ancestor's). Between the toggle and that healing pass, the
    /// computed display says "box" while the Taffy tree still holds the
    /// splice — this flag is the only record of that, which is why
    /// `taffy_detach_contribution` consults it: computed display alone
    /// cannot distinguish a healed wrapper from a stale-spliced one.
    pub contents_spliced: bool,

    /// Paint tells the painter when it starts this node
    /// (`Painter::note_node_start`): the runtime places a change in paint
    /// order against a split surface (#1865 S4,
    /// `paint::set_paint_order_watch`). A flag on the node, so a paint with
    /// nothing watched pays one load per node it already holds.
    pub paint_watch: std::cell::Cell<bool>,
}

impl std::fmt::Debug for Node {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Node")
            .field("id", &self.id)
            .field("kind", &self.kind)
            .field("parent", &self.parent)
            .field("children", &self.children)
            .field("attributes", &self.attributes)
            .field("dirty", &self.dirty)
            .field("layout", &self.layout)
            .field("display_mode", &self.display_mode)
            .field("is_hovered", &self.is_hovered)
            .field("has_snapshot", &self.has_snapshot)
            // Skip non-Debug fields: stylo_element_data, selector_flags, snapshot_handled, guard
            .finish_non_exhaustive()
    }
}
