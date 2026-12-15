//! What kind of box a [`Node`] is: element, text, comment or generated box,
//! its tag, and how it takes part in inline flow and the box tree.

use super::{DisplayMode, GeneratedBox, InlineFlowRole, Node, NodeKind, RawNodeId};

impl Node {
    /// Whether this is a generated `::before` / `::after` box, as opposed to
    /// a list marker (also a pseudo-element node). Such a box is kept across
    /// a cascade of its originator while its pseudo still generates (#1023).
    ///
    /// This reads a flag set when the box is minted
    /// ([`Node::generated`](super::Node)), not the box's cached
    /// pseudo style: a full restyle (theme, colour scheme, device pixel
    /// ratio, a media flip, a stylesheet) and a subtree invalidation drop
    /// every node's cached style, and a box recognised by its style was
    /// then taken for a list marker, freed and minted again — a new node,
    /// its animation restarted, its transition lost (#3433). The cleared
    /// style is refilled by the originator's cascade, which those same
    /// passes always run.
    pub fn is_generated_box(&self) -> bool {
        self.is_pseudo_element && self.generated != GeneratedBox::None
    }

    /// Whether this is a generated `::after` box — its element's **last**
    /// child box (see [`GeneratedBox::After`]).
    pub(crate) fn is_generated_after(&self) -> bool {
        self.is_pseudo_element && self.generated == GeneratedBox::After
    }

    /// Whether this is an element node.
    pub fn is_element(&self) -> bool {
        matches!(self.kind, NodeKind::Element(_))
    }

    /// Whether this is a text node.
    pub fn is_text(&self) -> bool {
        matches!(self.kind, NodeKind::Text(_))
    }

    /// Get the tag name if this is an element.
    pub fn tag(&self) -> Option<&str> {
        match &self.kind {
            NodeKind::Element(el) => Some(&el.tag),
            _ => None,
        }
    }

    /// Get the text content if this is a text node.
    pub fn text_content(&self) -> Option<&str> {
        match &self.kind {
            NodeKind::Text(t) => Some(&t.content),
            _ => None,
        }
    }

    /// Whether this node participates in inline flow (text, inline elements).
    pub fn is_inline(&self) -> bool {
        match &self.kind {
            NodeKind::Text(_) => true,
            NodeKind::Comment(_) => true, // comments are invisible but inline
            NodeKind::Element(_) => self.display_mode.is_inline_level(),
            _ => false,
        }
    }

    /// The children an inline formatting context should walk for this node.
    ///
    /// [`Self::children`] for every ordinary node, and [`Self::run_members`]
    /// for an anonymous block box — which has no `children`, because it is not
    /// in the element tree (#566).
    ///
    /// **Every IFC site asks this, and there are four**: root discovery in
    /// `build_ifc_layouts` and in `setup_inline_formatting_contexts`, the
    /// marking pass, and the inline walk. They must agree about which nodes an
    /// IFC owns — that is [`Self::inline_flow_role`]'s contract (#366), and it
    /// now includes *where the list comes from*. Three of the four answering
    /// this from `children` and one from `run_members` is the same shape of
    /// defect as #518 and #476: one question, several sites, different answers.
    pub fn ifc_children(&self) -> &[RawNodeId] {
        if self.is_anonymous_block_box {
            &self.run_members
        } else {
            &self.children
        }
    }

    /// Whether this node is a comment node.
    pub fn is_comment(&self) -> bool {
        matches!(&self.kind, NodeKind::Comment(_))
    }

    /// How this box participates in a parent's inline formatting context —
    /// THE shared classifier for every IFC decision (#366).
    ///
    /// Seven sites used to hand-roll this classification — `has_inline`,
    /// `has_block` and the run-grouping loop in `create_anonymous_block_boxes`,
    /// the decision loop in `setup_inline_formatting_contexts`,
    /// `scan_contents_children` (since folded into
    /// [`Self::contributes_in_flow_block`], #513), `collect_contents_out_of_flow`,
    /// `mark_inline_descendants` and `walk_inline_children` — and they were
    /// caught disagreeing twice in one review cycle (#466): once on
    /// display-vs-position precedence (a `debug_assert` panic on markup `main`
    /// rendered fine), once on continue-vs-break at a block-level child
    /// (#366 itself). They all consume this method now; any new IFC decision
    /// must too, not paraphrase it.
    ///
    /// The precedence is **display before position, always**:
    ///
    /// 1. A comment is a [`InlineFlowRole::Comment`] — it has no display and
    ///    no box, and [`Self::is_inline`] answers `true` for it, so it must
    ///    be told apart before the inline check.
    /// 2. `display: none` is a [`InlineFlowRole::NoBox`] — whatever
    ///    `position` says, since a boxless element has no box to take out of
    ///    flow.
    /// 3. `display: contents` is a [`InlineFlowRole::Contents`] — again
    ///    whatever `position` says: Stylo does not blockify
    ///    `display: contents` (`equivalent_block_display` maps
    ///    `DisplayOutside::None` to itself), so `position: absolute` on such
    ///    a wrapper leaves [`Self::is_out_of_flow`] answering `true` while
    ///    the element generates **no box** (browsers ignore `position` on
    ///    it). Classifying it out-of-flow instead rooted containers whose
    ///    flattened in-flow boxes stayed attached — the non-leaf carrier the
    ///    #466 validator exists to catch.
    /// 4. Inline-level content is [`InlineFlowRole::Inline`].
    /// 5. Only now do `position` and `float` speak: `absolute`/`fixed`, or a
    ///    float, is [`InlineFlowRole::OutOfFlow`].
    /// 6. Everything left is an in-flow block-level box,
    ///    [`InlineFlowRole::InFlowBlock`].
    ///
    /// A text node never goes through style resolution, so its
    /// `computed_style.display` keeps the default (`Flex`) and it falls
    /// through steps 2–3 to `Inline` — the same #342 hazard note as
    /// [`Self::is_out_of_flow`].
    pub fn inline_flow_role(&self) -> InlineFlowRole {
        use crate::computed_style::values::DisplayValue;
        if self.is_comment() {
            return InlineFlowRole::Comment;
        }
        match self.computed_style.display {
            DisplayValue::None => return InlineFlowRole::NoBox,
            DisplayValue::Contents => return InlineFlowRole::Contents,
            _ => {}
        }
        if self.is_inline() {
            return InlineFlowRole::Inline;
        }
        if self.is_out_of_flow() || self.computed_style.float.is_floated() {
            return InlineFlowRole::OutOfFlow;
        }
        InlineFlowRole::InFlowBlock
    }

    /// This node's parent in the **box tree**
    /// ([`RinchDocument::box_tree_parent`](crate::RinchDocument::box_tree_parent),
    /// which reads it from the slab), for a caller holding the node.
    pub fn box_tree_parent(&self) -> Option<RawNodeId> {
        // A hoisted out-of-flow box is held by its host's lists, not its DOM
        // parent's (#591): its `layout` is relative to the host, so every
        // coordinate sum steps there. `Node::hoisted_out_of_flow_to`.
        if let Some(host) = self.hoisted_out_of_flow_to() {
            return Some(host);
        }
        if let Some(b) = self.run_box {
            return Some(b);
        }
        // A box needs no arm of its own: it keeps a real `parent` edge to its
        // container (it is simply absent from that container's `children`), so
        // the ordinary answer is already right.
        self.parent
    }

    /// Whether this is a `display: inline` element **broken around** in-flow
    /// block-level content — CSS 2.1 §9.2.1.1's block-in-inline, #513.
    ///
    /// A named predicate rather than a fourth inline `matches!` on
    /// [`DisplayMode`], per #595: no site that asks this enum a question is
    /// exhaustive, so a new variant gets no compiler help and a spelled-out
    /// test is how `inline-flex` managed to be inline-level in one pass and not
    /// in the next.
    ///
    /// Three conditions, and each excludes a case that looks like this one:
    ///
    /// * **an element** — a text node's `computed_style` never goes through
    ///   Stylo, so it keeps the default `display` (the #342 hazard noted on
    ///   [`Self::is_out_of_flow`]);
    /// * **`DisplayMode::Inline` exactly**, not [`DisplayMode::is_inline_level`]
    ///   — an atomic inline ([`DisplayMode::is_atomic_inline`]) establishes a
    ///   formatting context of its own, does any anonymous-box generation
    ///   *inside itself*, and is never split (#592 is that shape, and is a
    ///   different defect);
    /// * **[`Self::contributes_in_flow_block`]**, which is where the recursion
    ///   and the memoization live.
    pub fn is_split_inline(&self) -> bool {
        self.is_element()
            && self.display_mode == DisplayMode::Inline
            && self.contributes_in_flow_block
    }

    /// Whether this is a non-atomic `display: inline` element that an inline
    /// formatting context flows — the `<span>`, `<a>`, `<b>` whose `ifc_root`
    /// the marking pass set.
    ///
    /// Such an element **owns no box**. Parley lays out its *fragments* as part
    /// of the line, its background is a span over the flat text
    /// (`InlineBackgroundSpan`), and nothing ever writes its `layout`:
    /// `write_inline_positions` writes `InlineBox` items — atomic inlines — and
    /// the root's direct text children, and `read_layout_results` reads a Taffy
    /// node the marking pass detached. So the only values its `layout` can hold
    /// are `0x0`, or a **stale** box from a pass when it was block-level (a
    /// `<span style="display: block">` restyled to `inline` keeps its
    /// `400x20`, measured — Taffy serves a detached node the layout it last
    /// computed, #543's mechanism). `read_layout_results` zeroes it and
    /// `taffy_tree_violations` puts it in `E ghost box`'s boxless set, exactly
    /// as for a split inline and a `display: contents` wrapper, so that a
    /// coordinate sum stepping through it — `compute_absolute_position` reaches
    /// every descendant through `box_tree_parent`, which keeps the element in
    /// the chain — adds nothing (#591).
    ///
    /// Three conditions, each excluding a look-alike:
    ///
    /// * **an element** — a text node's `display_mode` is `Inline` too, and a
    ///   text node that is a direct child of its IFC root *does* carry a box
    ///   (`write_inline_positions` stretches it to the line block for
    ///   scroll-height);
    /// * **`DisplayMode::Inline` exactly** — an atomic inline (`inline-block`,
    ///   `inline-flex`) is measured by Taffy and positioned by the IFC and
    ///   carries a real box (`taffy_reachability_tests::inline_content_keeps_a_real_box_and_is_not_a_ghost`);
    /// * **`ifc_root` is set** — an **unmarked** `display: inline` element
    ///   carries a real box, which Taffy laid out and through which every
    ///   descendant's painted position is summed, so zeroing it would move that
    ///   whole subtree. Its one natural producer was the inner `<span>` of a
    ///   re-measured `inline-block` — never marked, `(13, 11, 50x50)` under
    ///   `padding: 11px 13px` — and **#592 removed it**: an `inline-block` is a
    ///   block container now, so that span is its IFC content
    ///   (`ifc_root == Some(the inline-block)`, box `0x0`). Four other routes
    ///   were tried and every one blockifies the element instead, so the
    ///   condition is pinned by a *constructed* state in
    ///   `taffy_reachability_tests::an_inline_inside_an_inline_block_is_ifc_content_and_an_unmarked_one_keeps_its_box`,
    ///   which is the only thing in `-p rinch-dom -p rinch` that kills the
    ///   mutant dropping it. A split inline is never marked either (#513) and
    ///   has its own zeroing branch. (A `display: inline` element blockified into a flex or grid
    ///   item, or by `position: absolute`, is excluded by the *second*
    ///   condition, not this one: Stylo's blockification reaches
    ///   `computed_style.display`, which `style_resolution` syncs into
    ///   `display_mode`, so it is `Block` there.)
    pub fn is_flowed_inline_element(&self) -> bool {
        self.is_element() && self.display_mode == DisplayMode::Inline && self.ifc_root.is_some()
    }
}
