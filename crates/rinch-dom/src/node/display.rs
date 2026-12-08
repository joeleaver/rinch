//! A node's display classification: [`DisplayMode`], the inline-flow role it
//! plays in an inline formatting context ([`InlineFlowRole`]), and the tags
//! that are atomic inline boxes or have a default display of their own.

/// How a box participates in the formatting context around it — a
/// **coarsening** of `display`, not a copy of it.
///
/// [`crate::computed_style::ComputedStyle::display`] is the authority on the
/// declared value; this enum answers the two questions the layout passes
/// actually ask (`is_inline_level`, `is_block_container`), and it answers them
/// for several `DisplayValue`s at once. `none`, `contents` and block-level
/// `grid` all arrive here as [`DisplayMode::Block`], so a site that needs to
/// tell those apart reads `computed_style.display` instead — `ifc/` has
/// several such guards for `Contents`, spelled that way for exactly this
/// reason.
///
/// **Every variant is distinguished only where a layout pass branches on it.**
/// Adding one is therefore a change to the three predicates below and nothing
/// else — none of the `matches!`/`==` sites in the crate is exhaustive, so the
/// compiler will not find them for you; they all read a predicate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DisplayMode {
    /// Block-level element (div, p, etc.) — default for elements. Also where
    /// block-level `display: grid`, `contents` and `none` land (see the type's
    /// doc). `inline-grid` does **not** land here — it is
    /// [`DisplayMode::InlineGrid`] (#607).
    #[default]
    Block,
    /// Block-level flex container (`display: flex`).
    Flex,
    /// Inline element (span, em, strong, etc.) — participates in IFC.
    Inline,
    /// Inline-block element — inline-level, with a block container inside.
    InlineBlock,
    /// `display: inline-flex` — inline-level, with a flex container inside
    /// (#595).
    ///
    /// Told apart from [`DisplayMode::Flex`] because the *outside* differs:
    /// an `inline-flex` box joins the line around it instead of ending it, and
    /// shrink-wraps rather than filling its container. Told apart from
    /// [`DisplayMode::InlineBlock`] by exactly **one** predicate below —
    /// [`Self::is_block_container`], which admits `inline-block` and not this,
    /// because an `inline-block`'s inside is a block container and an
    /// `inline-flex`'s is a flex container (#592). That was no predicate at all
    /// until #592: the two used to answer everything here identically and their
    /// insides were distinguished only by `DisplayValue::to_taffy`, which is
    /// what builds the Taffy style. Kept distinct also so `display_mode` does not report
    /// `InlineBlock` for a box whose `display` is `inline-flex` (it is dumped
    /// to the MCP **`get_node`** tool — `testing::get_node_detail` is the one
    /// place `display_mode` is serialized; `dom_tree` goes through
    /// `serialize_tree_full` and carries `computed_styles` only), and so a
    /// future consumer that does care has something to read.
    InlineFlex,
    /// `display: inline-grid` — inline-level, with a grid container inside
    /// (#607).
    ///
    /// The third atomic inline, and it reached this enum later than the other
    /// two for a reason worth keeping: the value used to be folded into
    /// [`crate::computed_style::values::DisplayValue::Grid`] by
    /// `display_from_stylo`, so there was nothing left for
    /// `style_resolution` to classify — `inline-grid` and `grid` arrived here
    /// as the same `Block`, and a separate `DisplayMode` variant could not be
    /// reached at all until `DisplayValue` grew an `InlineGrid` of its own.
    ///
    /// Answers every predicate below exactly as [`DisplayMode::InlineFlex`]
    /// and [`DisplayMode::InlineBlock`] do; the *inside* that tells the three
    /// apart comes from `DisplayValue::to_taffy`. Kept distinct for the same
    /// reason `InlineFlex` is: `display_mode` is dumped verbatim to the MCP
    /// **`get_node`** tool (`testing::get_node_detail`), so folding it into
    /// another variant would make that surface report a `display` the node does
    /// not have.
    InlineGrid,
}

impl DisplayMode {
    /// Whether a box in this mode is **inline-level** — content an inline
    /// formatting context lays out, rather than a box its container's block
    /// formatting context does.
    ///
    /// The one authority for that question. [`Node::is_inline`](super::Node::is_inline) answers it for
    /// a node (adding the text/comment cases), and `apply_to_taffy` compares it
    /// across a restyle to decide whether the IFC pass has to run again — a
    /// crossing the Taffy style cannot be asked about, because
    /// [`crate::computed_style::values::DisplayValue::to_taffy`] is not
    /// injective: `inline`, `block` and — since #592 — `inline-block` all map
    /// to `taffy::Display::Block`, `flex`, `inline-flex` and `contents` all map
    /// to `taffy::Display::Flex` (#597), and `grid` and `inline-grid` both map
    /// to `taffy::Display::Grid` (#607) — each pair differing only in its
    /// *outside*, which is the half this enum carries and the Taffy style does
    /// not.
    ///
    /// **This predicate is no longer what the `ifc_dirty` trigger asks**, and
    /// #592 is why: `inline ↔ inline-block` is inline-level on both sides *and*
    /// equal on every Taffy field, so neither test could see it. That trigger
    /// compares the whole `DisplayMode` now.
    pub fn is_inline_level(self) -> bool {
        matches!(self, DisplayMode::Inline) || self.is_atomic_inline()
    }

    /// Whether this is an **atomic inline-level box** (css-display-3 §2.6): a
    /// box the surrounding IFC only *measures and places*, whose interior is an
    /// independent formatting context laid out and painted by Taffy.
    ///
    /// `inline-block`, `inline-flex` and `inline-grid`. The one authority for
    /// the question five passes ask of a node they found in an IFC — "is this a
    /// box I should measure standalone, keep the IFC's position for, and bridge
    /// from the root's content box?": `inline_block_measure_roots`,
    /// `resolve_percentage_inline_blocks`, `read_layout_results`,
    /// [`crate::paint::ifc_content_box_offset`] and `layer_bounds`' inline-box
    /// gate. They spelled it `== InlineBlock`, which is how `inline-flex`
    /// managed to be inline-level in one pass and not in the next.
    ///
    /// Adding `inline-grid` here (#607) is **half** of its flow fix — the half
    /// those five passes read. The other half is that `DisplayMode::InlineGrid`
    /// is not `Block`, so [`Self::is_block_container`] answers `false` and the
    /// anonymous-box generation — that predicate's only readers, all in
    /// `ifc/`; grep it — stops treating the box as a container. The two
    /// predicates are **independently** load-bearing: a mutant that admits
    /// `InlineGrid` into `is_block_container` while leaving this function alone
    /// still breaks
    /// `an_inline_grid_box_joins_the_line_exactly_as_an_inline_block_does`, so
    /// neither line can be described as the whole fix.
    ///
    /// **Not** the same question as [`Self::is_inline_level`]: a
    /// `display: inline` box is inline-level and *not* atomic — the IFC walks
    /// into it and lays its text out as part of the same line.
    ///
    /// **Nor the complement of [`Self::is_block_container`] any more** (#592).
    /// `inline-block` answers `true` to both: atomic on the outside, a block
    /// container on the inside. The two predicates ask about opposite halves of
    /// the box and the intersection is exactly that one variant, so a caller
    /// that means "block-level block container" has to say
    /// `is_block_container() && !is_atomic_inline()` rather than either alone.
    /// (The one-line floor for childless blocks was such a caller until #296
    /// removed it.)
    pub fn is_atomic_inline(self) -> bool {
        matches!(
            self,
            DisplayMode::InlineBlock | DisplayMode::InlineFlex | DisplayMode::InlineGrid
        )
    }

    /// Whether a box in this mode lays its children out as a **block
    /// container** — so it can establish an inline formatting context of its
    /// own and mint anonymous block boxes around runs of inline children.
    ///
    /// **The one predicate here that asks about the box's INSIDE**, where the
    /// rest of this enum answers about its outside. That is why
    /// [`DisplayMode::InlineBlock`] is in the set (#592) and
    /// [`DisplayMode::InlineFlex`] / [`DisplayMode::InlineGrid`] are not: all
    /// three are inline-level boxes, and only the first is a block container
    /// inside (css-display-3 §2.5). It used to be spelled as the complement of
    /// "inline-level or a flex container" at the IFC sites that ask it,
    /// which is how `inline-block` came to be excluded: an
    /// `inline-block` with mixed content laid its children out in a row and
    /// generated no anonymous boxes at all, and — because it was therefore
    /// never an IFC root — measured its own box with the *ancestor* IFC's text
    /// style (#625) and left its inner `display: inline` element unmarked
    /// (#630).
    ///
    /// **`is_block_container` and [`Self::is_atomic_inline`] are not
    /// complements.** They intersect at `inline-block`. A caller that means
    /// "block-level block container" must say
    /// `is_block_container() && !is_atomic_inline()`: the one-line floor for
    /// childless blocks (removed in #296) once asked the bare question and made
    /// every source-less `<img>` one line tall, `<img>` being an `inline-block`
    /// in the UA sheet.
    ///
    /// It answers from this enum alone, so it inherits the coarsening in the
    /// type's doc: block-level `display: grid` arrives as
    /// [`DisplayMode::Block`] and gets `true` here, which is wrong about grid
    /// and has been since before #595 (one doc comment in `layout_engine/taffy_children.rs`
    /// says so too — grep it for `display: grid` rather than trusting a line
    /// number, which is how this pointer went stale once already);
    /// `display: contents` and
    /// `display: none` get `true` too, and every caller guards those from
    /// `computed_style.display` separately. `inline-grid` is **not** among them
    /// since #607 — it is [`DisplayMode::InlineGrid`] and answers `false`.
    pub fn is_block_container(self) -> bool {
        matches!(self, DisplayMode::Block | DisplayMode::InlineBlock)
    }
}

/// How a box participates in its parent's inline formatting context.
///
/// Returned by [`Node::inline_flow_role`](super::Node::inline_flow_role), the one classifier every IFC
/// decision consumes (#366) — see its doc for the precedence contract.
///
/// Whether a [`InlineFlowRole::Contents`] wrapper is *transparent* to the
/// surrounding IFC is deliberately a separate, recursive question
/// (`contents_is_inline_transparent` in `ifc/inline_marking.rs`): answering it eagerly here
/// would scan the wrapper's subtree at every classification, and the
/// recursive consumers (the contents scan and collector) would re-scan every
/// level of a nested-wrapper chain once per ancestor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InlineFlowRole {
    /// A comment node: invisible and boxless. It flows *with* inline content
    /// — it must neither split a run nor break the inline walk — but it is
    /// not inline content itself: it renders nothing, has no Taffy node, and
    /// must not establish an IFC on its own (#490).
    Comment,
    /// `display: none` — no box at all. Neither inline content nor a block:
    /// it cannot force anonymous-box generation, split a run, or break the
    /// inline flow.
    NoBox,
    /// `display: contents` — no box of its own; its children flatten into
    /// the parent. Whether the wrapper is transparent to the surrounding IFC
    /// (wraps no in-flow block-level box) is the separate recursive question
    /// above.
    Contents,
    /// Inline-level content: a text node, or an element with display
    /// `inline` / `inline-block` / `inline-flex`.
    Inline,
    /// An out-of-flow box — `position: absolute`/`fixed`, or a float (CSS
    /// 2.1 §9.3). Not inline content, yet it neither forces anonymous boxes
    /// (§9.2.1.1) nor breaks an inline formatting context (§9.4.2): inline
    /// siblings carry on across it, on the same line. A float stays a Taffy
    /// child of its IFC root, before the root's measure leaf, which places it
    /// at the top of the line it stands in (`float_wrap`).
    OutOfFlow,
    /// An in-flow block-level box — the one thing that breaks the inline
    /// flow.
    InFlowBlock,
}

/// Whether an element with this tag is an **atomic** inline-level box even
/// when its computed `display` is `inline` (#1089).
///
/// A replaced element (`img`, `svg`, `video`, `canvas`, `iframe`) is atomic
/// whatever its `display` says — css-display-3 §2.6's `inline` produces an
/// atomic inline for a replaced element — and HTML's rendering rules make the
/// form controls (`input`, `button`, `select`, `textarea`, `meter`,
/// `progress`) behave as `inline-block` at `display: inline`. Measured in
/// Chrome 153, every one of these gives the **identical** box at `inline` and
/// at `inline-block` (`replaced_inline_tests`); `embed` and `object` without
/// content, and `audio`, are left out — the first two measure `0x0` there and
/// the third renders nothing without `controls`.
///
/// The UA sheet already gives `img`, `input`, `button`, `select`,
/// `textarea` and `svg` `inline-block`, so for those six this only decides
/// anything when author CSS writes `display: inline`. The UA sheet names none
/// of `video`, `canvas`, `iframe`, `meter` and `progress`, so they are
/// `display: inline` by **default** and this changes their default rendering:
/// an atomic box sized by author CSS, where they used to be flowed. Chrome's
/// intrinsic default sizes (300x150, 80x16, 160x16) are not modelled, and
/// fallback content inside them is still laid out, inside the box, where
/// Chrome renders none. Without this rule such an element was a *flowed*
/// inline element (IFC content with no box) and measured `0x0`.
///
/// Read in exactly one place, the `display_mode` sync in
/// `RinchDocument::apply_stylo_styles_to_taffy`, which maps `display: inline`
/// on one of these tags to [`DisplayMode::InlineBlock`]. Every layout, clip,
/// hit-test and paint question asks `display_mode`, so none of them has to
/// know about replaced elements. `ComputedStyle::display` keeps `inline`, as
/// `getComputedStyle` does for `img`/`svg` in Chrome.
pub fn is_atomic_at_display_inline(tag: &str) -> bool {
    matches!(
        tag,
        "img"
            | "svg"
            | "video"
            | "canvas"
            | "iframe"
            | "input"
            | "button"
            | "select"
            | "textarea"
            | "meter"
            | "progress"
    )
}

/// Default display mode based on HTML tag name.
pub(super) fn default_display_for_tag(tag: &str) -> DisplayMode {
    match tag {
        "span" | "a" | "em" | "strong" | "b" | "i" | "u" | "s" | "sub" | "sup" | "small"
        | "mark" | "abbr" | "cite" | "code" | "kbd" | "samp" | "var" | "q" | "dfn" | "time"
        | "label" | "br" | "wbr" => DisplayMode::Inline,
        "img" | "input" | "button" | "select" | "textarea" => DisplayMode::InlineBlock,
        _ => DisplayMode::Block,
    }
}
