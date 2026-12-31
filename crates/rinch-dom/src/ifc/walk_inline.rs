//! Walking an IFC's inline children into an `IfcText` (`walk_inline_children`).

use super::*;

impl RinchDocument {
    /// Recursively walk inline children, pushing text and style spans into the TreeBuilder.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn walk_inline_children<'a>(
        nodes: &'a crate::node_slab::NodeSlab,
        parent_id: RawNodeId,
        builder: &mut IfcText<'a>,
        child_positions: &mut Vec<(RawNodeId, LayoutResult)>,
        text_ranges: &mut Vec<crate::node::IfcTextRange>,
        background_spans: &mut Vec<crate::node::InlineBackgroundSpan>,
        decoration_spans: &mut Vec<crate::node::InlineDecorationSpan>,
        vertical_align_spans: &mut Vec<crate::node::InlineVerticalAlignSpan>,
        relative_spans: &mut Vec<crate::node::InlineRelativeSpan>,
        flat_pos: &mut usize,
        scale: f32,
        font_cx: &mut parley::FontContext,
        font_family_resolves: &std::cell::Cell<u64>,
        atomic: Option<&AtomicContributions<'_>>,
    ) {
        // As in `mark_inline_descendants`: an anonymous box's content is its
        // recorded run, not its (empty) `children` (#566). The two must walk
        // exactly the same set — that is [`Node::inline_flow_role`]'s contract
        // (#366) and it now includes where the set comes from.
        // Borrowed, not copied: `nodes` lives for `'a` and the walk only reads
        // it (#3316: the copy was an allocation per inline box per shape).
        let children: &'a [RawNodeId] = nodes[parent_id].ifc_children();

        // **A split inline's own background has to be reached from its members**
        // (#513). The element is flattened out of the box tree, so the arm below
        // that records an inline box's background never runs for it — and before
        // this, `<a style="background: cyan">text<div/>tail</a>` painted no cyan at
        // all, where the unsplit twin paints it and the pre-split engine painted it
        // over `text`. Measured: 436px before the split landed, 0 after, 761 on the
        // twin. That is a regression this change would otherwise introduce, not a
        // gap it inherits, which is why it is fixed here rather than filed.
        //
        // One span per ancestor per **contiguous stretch** of the run that lies
        // inside it, rather than one per member: two text members inside the same
        // `<a>` are one fragment and must be one rectangle, or the padding at the
        // seam is drawn twice. `open` holds the ancestors whose stretch is still
        // running, outermost first, with the flat offset each began at.
        //
        // What this does **not** do is model fragment identity: there is no inline
        // box per fragment, only a background rectangle per stretch, so per-fragment
        // *borders* are still unimplemented. See `paint::drawn_by_its_ifc`.
        let container = nodes[parent_id].parent;
        let bridging = nodes[parent_id].is_anonymous_block_box;
        let mut open: Vec<(RawNodeId, usize)> = Vec::new();
        // An out-of-flow box that is a child of the container itself joins
        // no run (#406), so an anonymous box's member list does not hold it.
        // The ones standing inside this run are met here, each before the
        // member it precedes (`RareLayout::run_out_of_flow`, #632).
        let between: &[(usize, RawNodeId)] = if bridging {
            &nodes[parent_id].rare_layout().run_out_of_flow
        } else {
            &[]
        };

        for (member_index, &child_id) in children.iter().enumerate() {
            for &(_, id) in between.iter().filter(|(at, _)| *at == member_index) {
                builder.note_out_of_flow(id);
            }
            let child = match nodes.get_live(child_id) {
                Some(c) => c,
                None => continue,
            };

            // Diff this member's split-inline ancestor chain against the open
            // stretches: close the ones it has left (emitting their span), open
            // the ones it has entered. `flat_pos` is the seam in both directions.
            // The split inlines this member stands in move it by their
            // `vertical-align` (#1357). Their spans are not parley's parents
            // of the member's, so one span carries their shift.
            let mut split_shift = 0.0;
            if bridging {
                let chain = Self::split_inline_ancestors(nodes, child_id, container);
                if let Some(&inner) = chain.last() {
                    split_shift =
                        Self::composed_vertical_align_exact(|id| nodes.get_live(id), inner);
                }
                let keep = open
                    .iter()
                    .zip(chain.iter())
                    .take_while(|((open_id, _), chain_id)| open_id == *chain_id)
                    .count();
                for (owner_id, start) in open.drain(keep..).rev() {
                    if let Some(owner) = nodes.get(owner_id) {
                        Self::push_inline_spans(
                            nodes,
                            owner,
                            start,
                            *flat_pos,
                            false,
                            background_spans,
                            decoration_spans,
                            vertical_align_spans,
                            relative_spans,
                        );
                    }
                }
                for &owner_id in &chain[keep..] {
                    open.push((owner_id, *flat_pos));
                }
            }

            // The flow decision is [`Node::inline_flow_role`]'s — the same
            // classifier `mark_inline_descendants` consumes, which is what
            // keeps "mark exactly what this walk flows" a single rule (#366).
            // The first four arms are the dispatch *within* `Inline` (text,
            // `<br>`, inline element, atomic inline); the remaining arms map
            // one role each.
            let role = child.inline_flow_role();
            // **A member of an anonymous box did not inherit from that box.**
            // A run is grouped over the *flattened* child list (#568), so a
            // member can sit behind a `display: contents` wrapper that the run
            // took only part of — and a broken-up wrapper is never walked, so
            // the style its children inherited from it would simply be lost.
            // This is #574's rule ("a boxless element is still in the
            // inheritance chain") applied to the case where the wrapper does
            // not survive to push its own span.
            //
            // Text only, and that is not arbitrary: an element member pushes
            // its own span from its own computed style, which already carries
            // the inheritance. A text node has no arm that pushes one — it
            // takes whatever span encloses it — so it is the only member that
            // can lose it. Pushed only when it actually differs, for the same
            // reason #574 tests before pushing.
            //
            // The style comes from the member's **DOM parent**, not from the
            // text node itself: a text node renders with the style of the
            // element containing it, which is the wrapper here.
            let bridged_style = if nodes[parent_id].is_anonymous_block_box
                && matches!(child.kind, NodeKind::Text(_))
            {
                child
                    .parent
                    .filter(|&dom_parent| dom_parent != parent_id)
                    .and_then(|dom_parent| nodes.get_live(dom_parent))
                    .filter(|owner| {
                        !Self::same_inline_text_style(
                            &owner.computed_style,
                            &nodes[parent_id].computed_style,
                        )
                    })
                    .map(|owner| &owner.computed_style)
            } else {
                None
            };
            let split_span = split_shift != 0.0;
            if split_span {
                builder.push_span(vec![parley::style::StyleProperty::VerticalAlign(
                    parley::style::VerticalAlign::length(-split_shift),
                )]);
            }
            let bridged = bridged_style.is_some();
            if let Some(owner_style) = bridged_style {
                builder.push_span(Self::inline_style_props(
                    owner_style,
                    &nodes[parent_id].computed_style.font_family,
                    // A split inline's shift is the run's own span, below.
                    parley::style::VerticalAlign::BASELINE,
                    scale,
                    font_cx,
                    font_family_resolves,
                ));
            }
            match &child.kind {
                NodeKind::Text(text_data) => {
                    if !text_data.content.is_empty() && !is_blank_after_inline_cell(nodes, child_id)
                    {
                        let start = *flat_pos;
                        // Apply text-transform from parent's computed style
                        let parent_transform = &nodes[parent_id].computed_style.text_transform;
                        let raw: std::borrow::Cow<'a, str> =
                            match parent_transform.apply(&text_data.content) {
                                Some(transformed) => transformed.into(),
                                None => text_data.content.as_str().into(),
                            };
                        let dom_text_len = raw.len();
                        // Collapsed (#1180), or verbatim with a tab as a
                        // space widened to its stop (#1122), by the
                        // `white-space` of the element the text is in: its
                        // DOM parent, which inside an anonymous box is not
                        // `parent_id` (#1192).
                        let own = &child
                            .parent
                            .and_then(|dom_parent| nodes.get_live(dom_parent))
                            .unwrap_or(&nodes[parent_id])
                            .computed_style;
                        let mode = SpaceCollapse::of(own.white_space);
                        let own_wraps =
                            Self::text_wrap_mode(own) == parley::style::TextWrapMode::Wrap;
                        builder.set_wraps(own_wraps);
                        builder.set_tab_size(own.tab_size);
                        // Text that does not wrap, in a `display: contents`
                        // element whose nearest boxed ancestor wraps, takes
                        // the opportunity before its spaces away (Chrome 156,
                        // review of #2258: `aa<span contents nowrap><span
                        // normal>hello</span> ccc</span>` in a `normal` root
                        // does not break after `hello`).
                        if !own_wraps
                            && let Some(dom_parent) = child.parent.filter(|&p| {
                                nodes.get_live(p).is_some_and(|n| {
                                    n.computed_style.display
                                        == crate::computed_style::values::DisplayValue::Contents
                                })
                            })
                            && Self::text_wrap_mode(
                                &nodes[Self::box_ancestor(nodes, dom_parent)].computed_style,
                            ) == parley::style::TextWrapMode::Wrap
                        {
                            builder.nowrap_text_in_wrapping_box();
                        }
                        let (flat_len, offset_map) = builder.push_text_node(raw, mode);
                        *flat_pos += flat_len;
                        debug_assert_eq!(*flat_pos, builder.len());
                        text_ranges.push(crate::node::IfcTextRange {
                            flat_start: start,
                            flat_end: *flat_pos,
                            node_id: child_id,
                            node_offset: 0,
                            is_br: false,
                            dom_text_len,
                            offset_map,
                            color: text_color(nodes, child_id),
                            content_area: child
                                .parent
                                .and_then(|p| nodes.get(p))
                                .and_then(|p| p.computed_style.content_area_px()),
                        });
                        // Record position placeholder — actual position comes from layout
                        child_positions.push((child_id, LayoutResult::default()));
                    }
                }
                NodeKind::Element(_)
                    if role == InlineFlowRole::Inline
                        && child.display_mode == DisplayMode::Inline
                        && child.tag() == Some("br") =>
                {
                    // <br> elements insert a hard line break.
                    let start = *flat_pos;
                    builder.push_forced_break();
                    *flat_pos += 1;
                    text_ranges.push(crate::node::IfcTextRange {
                        flat_start: start,
                        flat_end: *flat_pos,
                        node_id: child_id,
                        node_offset: 0,
                        is_br: true,
                        dom_text_len: 1,
                        offset_map: Vec::new(),
                        color: peniko::Color::BLACK,
                        content_area: child.computed_style.content_area_px(),
                    });
                    child_positions.push((child_id, LayoutResult::default()));
                }
                NodeKind::Element(_)
                    if role == InlineFlowRole::Inline
                        && child.display_mode == DisplayMode::Inline =>
                {
                    // Push style span for inline element using typed ComputedStyle
                    let child_computed = &child.computed_style;

                    // Record background span start position
                    let bg_start = *flat_pos;
                    let has_bg = child_computed.background_color().is_some()
                        || has_inline_image(child_computed);
                    // #724: whether this element needs its own vertical-align
                    // span over the stretch it owns.
                    let has_valign = child_computed.vertical_align != VerticalAlignValue::Baseline;

                    let parent_font_size = child
                        .parent
                        .and_then(|p| nodes.get_live(p))
                        .map_or(child_computed.font_size, |p| p.computed_style.font_size);
                    builder.push_span(Self::inline_style_props(
                        child_computed,
                        &nodes[parent_id].computed_style.font_family,
                        Self::span_vertical_align(child_computed, parent_font_size),
                        scale,
                        font_cx,
                        font_family_resolves,
                    ));
                    // #2238: where a run of spaces that does not wrap may
                    // break before it, item by item ([`IfcText::last_wraps`]).
                    let wraps = |style: &crate::computed_style::ComputedStyle| {
                        Self::text_wrap_mode(style) == parley::style::TextWrapMode::Wrap
                    };
                    let wbr = child.tag() == Some("wbr");
                    if wbr {
                        builder.push_wbr(wraps(child_computed));
                        *flat_pos += WBR_TEXT.len();
                    } else {
                        builder.open_element(wraps(child_computed));
                    }
                    // #2588: its `unicode-bidi`'s controls, around its edges
                    // and content.
                    let bidi_controls = inline_bidi_controls(child);
                    if let Some((before, _)) = bidi_controls {
                        *flat_pos += builder.push_bidi_control(before, false);
                    }
                    child_positions.push((child_id, LayoutResult::default()));

                    // #1426: the room its inline-start margin, border and
                    // padding take before its content, and the end ones after
                    // it — as zero-height boxes, which hold no text.
                    // The direction is read only where there is one.
                    let (left, right) = inline_edge_widths(child_computed, true);
                    let has_edge = left.is_some() || right.is_some();
                    let ltr = !has_edge || element_is_ltr(child);
                    let (edge_start, edge_end) = if ltr { (left, right) } else { (right, left) };
                    // #3870: which of them stands left on a line, and
                    // around what.
                    let edges = has_edge.then(|| {
                        let mode = SpaceCollapse::of(child_computed.white_space);
                        builder.open_edges(ltr, mode == SpaceCollapse::Preserve)
                    });
                    if let Some(edge_start) = edge_start {
                        builder.note_edge(edges, false);
                        builder.push_edge_box(child_id, false, edge_start * scale);
                    }
                    let content_from = builder.op_count();

                    // Recurse into inline element's children
                    Self::walk_inline_children(
                        nodes,
                        child_id,
                        builder,
                        child_positions,
                        text_ranges,
                        background_spans,
                        decoration_spans,
                        vertical_align_spans,
                        relative_spans,
                        flat_pos,
                        scale,
                        font_cx,
                        font_family_resolves,
                        atomic,
                    );

                    if let Some(edge_end) = edge_end {
                        builder.note_edge(edges, true);
                        builder.push_edge_box(child_id, true, edge_end * scale);
                    }
                    if let Some(edges) = edges {
                        builder.close_edges(edges);
                    }
                    if let Some((_, after)) = bidi_controls {
                        *flat_pos += builder.push_bidi_control(after, true);
                    }
                    // #1463: its strut is on the line though it holds
                    // nothing (an edge box already holds it there) — unless
                    // it is its parent's strut again, which is on the line
                    // already, and empty `<b>`/`<a name>` in a paragraph's
                    // font are common. But inside an element with edges it has
                    // a place among them: `x<a>אבג<b></b></a>y` ends the `<a>`
                    // beside the `y` in Chrome 159 (#3983). The box does not
                    // cut shaping unless the element's `vertical-align` does
                    // (#2470).
                    if !wbr
                        && (builder.is_inside_edges()
                            || !Self::same_strut(
                                child_computed,
                                &nodes[Self::box_ancestor(nodes, parent_id)].computed_style,
                            ))
                    {
                        builder.push_empty_inline_box(
                            content_from,
                            child_computed.vertical_align != VerticalAlignValue::Baseline,
                        );
                    }
                    builder.pop_span();
                    // It closes into its nearest ancestor with a box: a
                    // `display: contents` parent has none, and its
                    // `white-space` is not the one in effect after the end
                    // (Chrome 156, review of #2258: `aa<span contents
                    // normal><span nowrap>hello</span></span> ccc` in a
                    // `nowrap` root does not break after `hello`, and
                    // `aa<span normal><span contents nowrap><span
                    // nowrap>hello</span></span></span> ccc` does).
                    let into = Self::box_ancestor(nodes, parent_id);
                    if !wbr {
                        builder.close_element(
                            wraps(child_computed),
                            wraps(&nodes[into].computed_style),
                        );
                    }

                    // Record background and/or vertical-align span if the
                    // inline element has one. Through the shared helper, so
                    // this and the split-inline bridge below cannot drift
                    // about padding, radius, or the vertical shift. An empty
                    // element with edge boxes still draws its background and
                    // border over them (#1426).
                    // So does one that holds an atomic inline and no text
                    // (#2597): its box is around the atomic inline.
                    let has_edges = edge_start.is_some()
                        || edge_end.is_some()
                        || (*flat_pos <= bg_start && builder.holds_inline_box_since(content_from));
                    // #1425/#2346: a relative element moves what it holds.
                    // #2869, #3956: one that is a layer has its range
                    // painted by its own entry.
                    if has_bg
                        || has_valign
                        || is_inline_layer(child_computed)
                        || has_inline_border(child_computed)
                    {
                        Self::push_inline_spans(
                            nodes,
                            child,
                            bg_start,
                            *flat_pos,
                            has_edges,
                            background_spans,
                            decoration_spans,
                            vertical_align_spans,
                            relative_spans,
                        );
                    }
                }
                NodeKind::Element(_) if role == InlineFlowRole::Inline => {
                    // An **atomic inline** — every remaining `Inline`-role
                    // element ([`DisplayMode::is_atomic_inline`]): measure via
                    // Taffy first, then embed as an InlineBox. Which formatting
                    // context its interior gets is `DisplayValue::to_taffy`'s
                    // business, not this arm's, so `inline-grid` needed nothing
                    // here (#607).
                    //
                    // The paint layout lines the box up at the size it has.
                    // A *measure* lines an `auto`-width one up at what it
                    // contributes to the width being asked about (#1476).
                    let (width, height) = match atomic {
                        Some(atomic) => atomic.size(child_id, child),
                        None => (child.layout.width, child.layout.height),
                    };
                    // Lined up by its margin box on the block axis
                    // ([`atomic_vertical_margins`]); `write_inline_positions`
                    // puts the border box back inside it.
                    let (margin_top, margin_bottom) =
                        atomic_vertical_margins(&child.computed_style);
                    // Its baseline (#663), as its compute last laid it out.
                    // Lined up at another height than that one (a measure's
                    // contribution), a last-line baseline keeps its distance
                    // from the bottom and a first-line one from the top.
                    let baseline = child.atomic_baseline.map(|b| {
                        let first = matches!(
                            child.computed_style.display,
                            crate::computed_style::DisplayValue::InlineFlex
                                | crate::computed_style::DisplayValue::InlineGrid
                        );
                        if first {
                            b
                        } else {
                            b + (height - child.layout.height)
                        }
                    });
                    // The `white-space` of the element the box is in (its
                    // own styles its contents); inside a `display: contents`
                    // element, that of its nearest boxed ancestor (Chrome
                    // 156, review of #2258).
                    let box_parent = child
                        .parent
                        .filter(|&dom_parent| nodes.get_live(dom_parent).is_some())
                        .map_or(parent_id, |dom_parent| {
                            Self::box_ancestor(nodes, dom_parent)
                        });
                    builder.set_wraps(
                        Self::text_wrap_mode(&nodes[box_parent].computed_style)
                            == parley::style::TextWrapMode::Wrap,
                    );
                    // A cell standing in an anonymous inline-table has the
                    // table's spacing beside it, before it when it opens the
                    // table, glued to it as an inline element's edges are
                    // (`table_layout::wrap_cell_in_inline_table`).
                    let spacing = child
                        .computed_style
                        .anonymous_inline_table
                        .map(|_| crate::table_layout::inline_table_spacing(&child.computed_style).0)
                        .filter(|&h| h != 0.0);
                    if let Some(h) = spacing
                        && !crate::table_layout::follows_inline_cell_in(nodes, child_id)
                    {
                        builder.push_edge_box(child_id, false, h * scale);
                    }
                    builder.push_inline_box(parley::InlineBox {
                        id: child_id,
                        index: 0, // will be set by builder
                        width: width * scale,
                        height: (height + margin_top + margin_bottom) * scale,
                        kind: parley::InlineBoxKind::InFlow,
                        baseline: baseline.map(|b| (b + margin_top) * scale),
                        vertical_align: atomic_vertical_align(&child.computed_style, scale),
                    });
                    if let Some(h) = spacing {
                        builder.push_edge_box(child_id, true, h * scale);
                    }
                    child_positions.push((child_id, LayoutResult::default()));
                    // #3956: its own offset moves it after its line is laid
                    // out, as a relative inline element's moves what it holds:
                    // recorded over the empty range where it stands.
                    if child.computed_style.position
                        == crate::computed_style::PositionValue::Relative
                    {
                        relative_spans.push(crate::node::InlineRelativeSpan {
                            owner: child_id,
                            start: *flat_pos,
                            end: *flat_pos,
                            dx: 0.0,
                            dy: 0.0,
                        });
                    }
                }
                NodeKind::Element(_)
                    if role == InlineFlowRole::Contents
                        && Self::contents_is_inline_transparent(nodes, child_id) =>
                {
                    // `display:contents` generates no box — it is transparent.
                    // Recurse without pushing a style span so its inline
                    // descendants flow into this IFC in document order (#61).
                    //
                    // A wrapper holding block-level content is *not* transparent
                    // to the IFC: it falls through to the `_` arm below and
                    // breaks the inline flow, exactly as the block it wraps
                    // would if it were a direct child.
                    // A boxless element is still in the inheritance chain, so
                    // its children owe it the same text style a `display:
                    // inline` box's children owe theirs (#574) — pushed only
                    // when it actually changes something, since the wrapper's
                    // values are its parent's unless it declared otherwise and
                    // rsx emits one of these for every `if`/`match`/`for`.
                    let styled = !Self::same_inline_text_style(
                        &child.computed_style,
                        &nodes[parent_id].computed_style,
                    );
                    if styled {
                        builder.push_span(Self::inline_style_props(
                            &child.computed_style,
                            &nodes[parent_id].computed_style.font_family,
                            // No box, so nothing to move.
                            parley::style::VerticalAlign::BASELINE,
                            scale,
                            font_cx,
                            font_family_resolves,
                        ));
                    }
                    Self::walk_inline_children(
                        nodes,
                        child_id,
                        builder,
                        child_positions,
                        text_ranges,
                        background_spans,
                        decoration_spans,
                        vertical_align_spans,
                        relative_spans,
                        flat_pos,
                        scale,
                        font_cx,
                        font_family_resolves,
                        atomic,
                    );
                    if styled {
                        builder.pop_span();
                    }
                }
                NodeKind::Element(_)
                    if matches!(role, InlineFlowRole::OutOfFlow | InlineFlowRole::NoBox) =>
                {
                    // An out-of-flow box does not break an inline formatting
                    // context (CSS 2.1 §9.4.2): its inline siblings carry on
                    // across it, on the same line. It is laid out by Taffy
                    // from its containing block, not by this IFC — walk past
                    // it (#406). Falling into the `break` arm below split
                    // `a<abs/>b` so that `b` never reached Parley at all:
                    // `mark_inline_descendants` had already detached and
                    // marked it, so it was neither laid out here nor by Taffy.
                    //
                    // A `display: none` child generates no box and is walked
                    // past the same way (#366). It used to fall into the
                    // `break` arm — while the marking pass detaches it and
                    // *continues* — so inline content after it was marked but
                    // never flowed: `<a>text<none/>tail</a>` silently dropped
                    // `tail`, the exact divergence class this classifier
                    // exists to kill.
                    //
                    // Classifying by role keeps this walk exactly aligned
                    // with `mark_inline_descendants`: an *opaque*
                    // `display: contents` wrapper that also declares
                    // `position: absolute` is boxless (Stylo does not
                    // blockify contents, so `is_out_of_flow()` answers true
                    // for it), its role is `Contents` — display before
                    // position — and it `break`s below, matching where the
                    // marking pass stops. Walking past it instead would flow
                    // text the mark left attached — a double draw.
                    //
                    // Its place in the content is remembered, though: that
                    // is its static position (#632).
                    if role == InlineFlowRole::OutOfFlow {
                        builder.note_out_of_flow(child_id);
                        // A float is placed where it stands, at the top of
                        // its line, when the line breaker reaches it.
                        if child.computed_style.float.is_floated() {
                            builder.push_float_box(child_id);
                        }
                    }
                }
                NodeKind::Comment(_) => {
                    // Skip comments in inline layout
                }
                _ => {
                    // **Reachable in a detached subtree, same route and same
                    // witnesses as `mark_inline_descendants`' `InFlowBlock` arm**
                    // (#615). Read the mechanism there; the two arms are one rule
                    // and must stay one rule, and the two fixtures named there
                    // assert both halves of it on one document — the mark leaves
                    // `tail` unmarked, and this walk leaves it out of the line.
                    //
                    // Note which mutant each half kills: making the *mark*
                    // `continue` stamps `ifc_root` on `tail`, and making *this*
                    // arm `continue` flows `tail` into the line ahead of the
                    // block. Neither is caught by the other's assertion, which is
                    // why both are asserted.
                    //
                    // Since #1069 the layout pass no longer shapes a detached
                    // root, so the marking arm is still reached by the layout
                    // pass and this one only through
                    // `RinchDocument::shape_ifc_root_for_tests`, which the
                    // witnesses call after checking the pass declined.
                    //
                    // An in-flow block-level child — or the opaque
                    // `display: contents` wrapper standing for one — breaks
                    // the inline flow: stop here, exactly where
                    // `mark_inline_descendants` stops marking (#366).
                    break;
                }
            }
            if bridged {
                builder.pop_span();
            }
            if split_span {
                builder.pop_span();
            }
        }

        // (Not reached when the walk stopped at a block above; a run holds
        // none.)
        let members = nodes[parent_id].ifc_children().len();
        for &(_, id) in between.iter().filter(|(at, _)| *at >= members) {
            builder.note_out_of_flow(id);
        }

        // Close whatever is still open at the end of the run.
        for (owner_id, start) in open.drain(..).rev() {
            if let Some(owner) = nodes.get(owner_id) {
                Self::push_inline_spans(
                    nodes,
                    owner,
                    start,
                    *flat_pos,
                    false,
                    background_spans,
                    decoration_spans,
                    vertical_align_spans,
                    relative_spans,
                );
            }
        }
    }
}
