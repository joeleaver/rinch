//! Building an IFC root's inline layout (`build_inline_layout`).

use super::*;

impl RinchDocument {
    /// Build a Parley inline layout for an IFC root node.
    ///
    /// Walks the IFC root's children, collecting text nodes and inline elements
    /// into a single Parley TreeBuilder layout. Returns the InlineLayout.
    /// Returns the built layout and the number of per-span `font-family`
    /// resolutions `inline_style_props` actually performed (review of #1326);
    /// see the doc on [`Counter::InlineFontFamilyResolves`](crate::perf::Counter::InlineFontFamilyResolves).
    ///
    /// `align_width` is the width a paragraph none of whose text may wrap is
    /// aligned in ([`AlignWidth`]) — from the root's content width, for the paint layout — or
    /// `None` for a measure, which reads no line's position (#1237; see
    /// [`break_lines_hanging_spaces`]).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn build_inline_layout(
        nodes: &crate::node_slab::NodeSlab,
        root_id: RawNodeId,
        max_width: Option<f32>,
        align_width: Option<AlignWidth>,
        scale: f32,
        font_cx: &mut parley::FontContext,
        layout_cx: &mut parley::LayoutContext<Brush>,
        atomic: Option<&AtomicContributions<'_>>,
        floats: Option<&FloatBands>,
        mut placer: Option<&mut (dyn PlaceFloats + '_)>,
    ) -> (InlineLayout, u64) {
        // Get root style properties from typed ComputedStyle
        let root_computed = &nodes[root_id].computed_style;
        let root_font_size = root_computed.font_size * scale;
        let root_color = root_text_color(root_computed);

        let font_family = crate::fonts::parley_font_family(font_cx, &root_computed.font_family);

        let mut root_text_style = parley::style::TextStyle {
            font_size: root_font_size,
            brush: Brush::Solid(root_color),
            font_family,
            ..Default::default()
        };

        // Apply font-weight from computed style
        root_text_style.font_weight = parley::style::FontWeight::new(root_computed.font_weight);

        // Apply font-style from computed style
        root_text_style.font_style = root_computed.font_style.to_parley();

        // Apply line-height from computed style
        if let Some(lh) = root_computed.line_height.to_parley() {
            root_text_style.line_height = lh;
        }

        // Apply text-decoration from computed style. A **wavy** underline is not a
        // Parley style — it becomes a decoration span painted as a zigzag, pushed
        // over the whole flat text once the walk below knows how long that is — so
        // the straight line is suppressed here, exactly as `inline_style_props`
        // does for an inline element.
        root_text_style.has_underline = root_computed.text_decoration.underline
            && !root_computed.text_decoration.is_wavy_underline();
        root_text_style.has_strikethrough = root_computed.text_decoration.strikethrough;
        // `text-decoration-color`. Left unset for `currentcolor`, whose meaning is
        // exactly Parley's own fallback to the text brush.
        if let Some(c) = root_computed.text_decoration.color {
            root_text_style.underline_brush = Some(Brush::Solid(c));
            root_text_style.strikethrough_brush = Some(Brush::Solid(c));
        }

        // Apply text-underline-offset from computed style.
        //
        // **Negated, and that is the whole of the conversion.** The field holds
        // CSS pixels with CSS's sign — positive is *away from* the text, i.e.
        // below the baseline for horizontal text — while parley's
        // `underline_offset` is measured **up** from the baseline, which is how
        // `paint/text/draw.rs` draws it (`gy - offset`). Both spellings replace the
        // font's own metric rather than adding to it, so nothing per-font is
        // needed here and the two agree up to this sign. See
        // [`crate::computed_style::ComputedStyle::text_underline_offset`].
        //
        // Always `None` today — no CSS reaches the field (#580) — so this line
        // and its sign exist only because
        // `crates/rinch-dom/tests/it/text_and_fonts/underline_offset_tests.rs` sets the field
        // directly. Without those fixtures both are equivalent mutants.
        if let Some(css_offset) = root_computed.text_underline_offset {
            root_text_style.underline_offset = Some(-css_offset);
        }

        // Apply overflow-wrap from computed style
        root_text_style.overflow_wrap = root_computed.overflow_wrap.to_parley();
        // `word-break` and `line-break` (#2388): the root's, and each span's
        // below ([`Self::inline_style_props`]).
        root_text_style.word_break = root_computed.word_break.to_parley();
        root_text_style.line_break = root_computed.line_break.to_parley();
        // `hyphens` (#2621): the root's, and each span's below.
        root_text_style.hyphens = hyphens_to_parley(root_computed.hyphens_none);

        // Apply letter-/word-spacing from computed style (#698).
        //
        // **In CSS pixels, not scaled here.** `LayoutContext::tree_builder`
        // resolves the root `TextStyle` through `resolve_entire_style_set`,
        // which multiplies `letter_spacing` and `word_spacing` by the `scale`
        // it was handed — so pre-scaling them the way `root_font_size` above is
        // pre-scaled would apply the factor twice. Every caller of this function
        // passes `scale == 1.0` (layout happens in logical pixels; paint
        // re-applies the DPI factor), so the two spellings agree today and only
        // this one keeps agreeing if that ever changes.
        //
        // Both are pushed unconditionally rather than behind a `!= 0.0` test:
        // the default is exactly parley's own default, so a zero costs nothing,
        // and a conditional here would have to be mirrored in
        // `inline_style_props` to let a span reset an inherited spacing back to
        // zero.
        root_text_style.letter_spacing = root_computed.letter_spacing;
        root_text_style.word_spacing = root_computed.word_spacing;
        // OpenType features and variations (#3305), the optical sizing
        // (#3380) and the width (#3687); each span pushes its own in `inline_style_props`.
        root_text_style.font_features = root_computed.font_settings.parley_features();
        root_text_style.font_variations = root_computed.font_settings.parley_variations();
        root_text_style.font_optical_sizing = root_computed.font_settings.optical_sizing();
        // `font-width` (#3687), which the face is matched on.
        root_text_style.font_width = root_computed.font_settings.width();
        // `font-size-adjust` (#3700): the size each font is shaped at.
        root_text_style.font_size_adjust = root_computed.font_settings.size_adjust();

        // The root's own `nowrap`/`pre` forbids a soft wrap in its own text,
        // while a descendant that allows wrapping still wraps (#1212). Parley
        // takes a break opportunity's wrap mode from the cluster *before* it.
        // That agrees with Chrome 153 at `pre` root text followed by a
        // `normal` span (no break at the seam) and between two `normal` spans
        // (a break, though their common ancestor is the root), and differs
        // after a `normal` span followed by the root's preserved spaces,
        // where Chrome breaks before the spaces and rinch does not.
        root_text_style.text_wrap_mode = Self::text_wrap_mode(root_computed);
        root_text_style.white_space_collapse = white_space_hanging(root_computed.white_space);

        // Apply white-space mode from computed style.
        // Contenteditable elements always use Preserve (pre-wrap) to prevent
        // Parley from collapsing trailing whitespace, which would cause cursor
        // position mismatches (the DOM text has the space but the layout doesn't).
        let is_contenteditable = {
            let mut nid = Some(root_id);
            let mut found = false;
            while let Some(id) = nid {
                if nodes[id].attributes().contains_key("contenteditable") {
                    found = true;
                    break;
                }
                nid = nodes[id].parent;
            }
            found
        };
        let mut child_positions = Vec::new();
        let mut text_ranges = Vec::new();
        let mut background_spans = Vec::new();
        let mut decoration_spans = Vec::new();
        let mut vertical_align_spans = Vec::new();
        let mut relative_spans = Vec::new();
        let mut flat_pos = 0usize;

        // Walk children into an `IfcText`, which collapses white space across
        // the whole IFC (#1180), each text node by its own element's
        // `white-space` (#1192), then replay it into the Parley tree.
        //
        // `font_family_resolves` counts `inline_style_props`'s actual
        // `parley_font_family` calls (review of #1326's perf finding) — this
        // function has no `&PerfCounters` of its own (only the node slab), so
        // the three callers bump `Counter::InlineFontFamilyResolves` by the
        // second element of the returned tuple.
        let font_family_resolves = std::cell::Cell::new(0u64);
        let mut ifc_text = IfcText::new(is_contenteditable);
        let (base_direction, root_override) = block_bidi(nodes, root_id);
        if let Some((before, _)) = root_override {
            flat_pos += ifc_text.push_bidi_control(before, false);
        }
        Self::walk_inline_children(
            nodes,
            root_id,
            &mut ifc_text,
            &mut child_positions,
            &mut text_ranges,
            &mut background_spans,
            &mut decoration_spans,
            &mut vertical_align_spans,
            &mut relative_spans,
            &mut flat_pos,
            scale,
            font_cx,
            &font_family_resolves,
            atomic,
        );
        if let Some((_, after)) = root_override {
            ifc_text.push_bidi_control(after, true);
        }
        // An emoji-presentation cluster is shaped with the root's stack, its
        // generics replaced by their primary face (#1204), whatever family an
        // enclosing inline element pushed for its own text (#677): emoji
        // handling is root-wide, not per-span, so one emoji family serves the
        // whole IFC even though a `<code>` or `<kbd>` span now shapes its own
        // ordinary glyphs in its own family. Asked only when some text could
        // hold one, after the walk and before the builder borrows the font
        // context.
        let emoji_family = if ifc_text.may_hold_emoji() {
            crate::fonts::parley_emoji_font_family(font_cx, &root_computed.font_family)
        } else {
            None
        };
        ifc_text.finish();
        let bidi_control_ranges = ifc_text.control_ranges();
        // Every offset the walk recorded counted a held space `finish` has
        // since removed; take them all to the final text.
        for r in &mut text_ranges {
            r.flat_start = ifc_text.remap(r.flat_start);
            r.flat_end = ifc_text.remap(r.flat_end);
        }
        for b in &mut background_spans {
            b.start = ifc_text.remap(b.start);
            b.end = ifc_text.remap(b.end);
        }
        for d in &mut decoration_spans {
            d.start = ifc_text.remap(d.start);
            d.end = ifc_text.remap(d.end);
        }
        for v in &mut vertical_align_spans {
            v.start = ifc_text.remap(v.start);
            v.end = ifc_text.remap(v.end);
        }
        for r in &mut relative_spans {
            r.start = ifc_text.remap(r.start);
            r.end = ifc_text.remap(r.end);
        }
        let flat_len = ifc_text.final_len();
        let mut out_of_flow = ifc_text.out_of_flow_marks();
        let space_breaks = ifc_text.breaks_before_spaces();

        // The IFC root's own wavy underline covers everything the walk produced.
        // (An inline element's covers its own range and is pushed by the walk.)
        if root_computed.text_decoration.is_wavy_underline() && flat_len > 0 {
            decoration_spans.push(crate::node::InlineDecorationSpan {
                owner: root_id,
                start: 0,
                end: flat_len,
                color: wavy_underline_color(root_computed),
            });
        }

        // A paragraph none of whose text may wrap is broken unconstrained:
        // only forced breaks end its lines. One that holds wrapping text — a
        // wrapping root, or a `normal`/`pre-wrap`/`pre-line` element inside a
        // `nowrap`/`pre` root (#1212) — is broken at the available width, and
        // the per-cluster `TextWrapMode` keeps the rest of it on its lines.
        let boxes: Vec<RawNodeId> = ifc_text.atomic_box_ids().collect();
        // A space with an opportunity before it (#2238) wraps too, though
        // all the text may not: `aa<span nowrap>hello</span><span
        // normal></span> ccc` breaks before ` ccc` in Chrome. So does a
        // `<wbr>`, whatever the `white-space` (#2261).
        let effective_max_width = if !space_breaks.is_empty()
            || ifc_text.has_wbr()
            || Self::wraps_anywhere(nodes, root_id, &text_ranges, &boxes)
        {
            max_width
        } else {
            None
        };
        // Only preserved spaces can hang past a soft wrap or end a line as
        // content; collapsible ones are single, and gone at a forced break.
        let preserves_spaces = ifc_text.preserved();
        // The text of `pre` elements, whose preserved spaces must not hang
        // (`LineUnit::unhung`; next to wrapping spaces, see `pre_seam`),
        // and of `break-spaces` ones, whose spaces never hang (#1043).
        let mut unhung = UnhungSpaces::default();
        if preserves_spaces {
            use crate::computed_style::WhiteSpaceValue;
            for r in text_ranges
                .iter()
                .filter(|r| !r.is_br && r.flat_end > r.flat_start)
            {
                let white_space = nodes
                    .get(r.node_id)
                    .and_then(|t| t.parent)
                    .and_then(|el| nodes.get(el))
                    .map(|el| el.computed_style.white_space);
                match white_space {
                    Some(WhiteSpaceValue::Pre) => unhung.pre.push(r.flat_start..r.flat_end),
                    Some(WhiteSpaceValue::BreakSpaces) => {
                        unhung.breaking.push(r.flat_start..r.flat_end)
                    }
                    _ => {}
                }
            }
        }
        // #1238: a paragraph broken at a width that holds atomic inlines and
        // some element that does not wrap is broken where CSS breaks next to
        // its boxes ([`WrapSeams`]), not where parley does. #1243: so is one
        // that holds a `pre` element's spaces (a wrapping paragraph does
        // then): parley takes no break between a wrapping run of spaces and
        // a `pre` one, and hangs a `pre` space that overflows, breaking the
        // `pre` run.
        // Whether it does is known once parley has broken it
        // ([`pre_seams_needed`]); its ranges are filled now.
        let pre_candidate =
            effective_max_width.is_some() && Self::any_pre_space(nodes, &text_ranges, &unhung.pre);
        unhung.pre_candidate = pre_candidate;
        let needs_seams = effective_max_width.is_some()
            && !boxes.is_empty()
            && Self::any_nowrap_element(nodes, root_id, &text_ranges, &boxes);
        unhung.box_seams = needs_seams;
        // #2390: where text that does not wrap ends right before wrapping
        // text, the characters there decide, once the text is known.
        let text_seam_candidates = if effective_max_width.is_some() {
            Self::nowrap_text_seams(nodes, root_id, &text_ranges)
        } else {
            Vec::new()
        };
        if pre_candidate {
            unhung.collapsed = Self::collapsed_after_close(nodes, root_id, &text_ranges);
            use crate::computed_style::WhiteSpaceValue;
            for r in text_ranges
                .iter()
                .filter(|r| !r.is_br && r.flat_end > r.flat_start)
            {
                let collapses = nodes
                    .get(r.node_id)
                    .and_then(|t| t.parent)
                    .and_then(|el| nodes.get(el))
                    .is_some_and(|el| {
                        matches!(
                            el.computed_style.white_space,
                            WhiteSpaceValue::Normal
                                | WhiteSpaceValue::NoWrap
                                | WhiteSpaceValue::PreLine
                        )
                    });
                if collapses {
                    unhung.collapsible.push(r.flat_start..r.flat_end);
                }
            }
        }
        // #1426: where an edge box's false break opportunities are undone,
        // text that may not wrap offers no opportunity either; the same where
        // a box's are (#1238).
        if ifc_text.has_edge_boxes()
            || needs_seams
            || pre_candidate
            || !text_seam_candidates.is_empty()
        {
            for r in text_ranges
                .iter()
                .filter(|r| !r.is_br && r.flat_end > r.flat_start)
            {
                let wraps = nodes
                    .get(r.node_id)
                    .and_then(|t| t.parent)
                    .and_then(|el| nodes.get(el))
                    .is_none_or(|el| {
                        Self::text_wrap_mode(&el.computed_style)
                            == parley::style::TextWrapMode::Wrap
                    });
                if !wraps {
                    unhung.nowrap.push(r.flat_start..r.flat_end);
                }
            }
            // A collapsible space with an opportunity before it is handed to
            // parley as wrapping (`IfcText::replay`): it wraps here too.
            for &(byte, collapsible) in &space_breaks {
                if collapsible {
                    remove_byte(&mut unhung.nowrap, byte);
                }
            }
        }
        unhung.trailing_edges = ifc_text.trailing_edges();
        unhung.space_breaks = space_breaks.iter().map(|&(byte, _)| byte).collect();
        // Build and break; with preserved tabs, again until each tab ends at
        // its stop (#1122): a tab's width depends on where its line puts it.
        let tabs = ifc_text.tab_offsets();
        let tab_sizes = ifc_text.tab_sizes();
        let mut tab_spacing = vec![0.0f32; tabs.len()];
        let stops = (!tabs.is_empty()).then(|| {
            TabStops::of_block(
                font_cx,
                layout_cx,
                &root_text_style,
                root_computed.letter_spacing,
                root_computed.word_spacing,
                scale,
            )
        });
        let alignment = root_computed.text_align.to_parley();
        // A line aligned away from the left edge is aligned within the
        // content width even when nothing wraps (#1237): parley aligns an
        // unconstrained paragraph within its own widest line, which puts
        // every line at the left. In a right-to-left block that is every
        // alignment: a short `left`/`end` line still lands at the left, and
        // a line wider than the box is start-aligned whatever its alignment
        // (CSS Text 3 §7.1), so it overflows to the left (Chrome 157; an rtl
        // scroll container scrolls to it, #2546). It overflowed to the
        // right, past the inline start, before.
        // Under `unicode-bidi: plaintext` each paragraph has its own
        // direction (#2940), so a right-to-left one in a `ltr` block is
        // aligned away from the left too.
        let ltr = css_direction_is_ltr(nodes, root_id);
        let aligned_away = !ltr
            || base_direction == parley::BaseDirection::Auto
            || matches!(
                alignment,
                parley::layout::Alignment::Right
                    | parley::layout::Alignment::Center
                    | parley::layout::Alignment::End
            );
        let (indent, indent_options) =
            text_indent_of(nodes, root_id, max_width, align_width, atomic);
        let mut hang = HangStats::default();
        let mut float_drop: f32;
        let mut fit: Option<(f32, f32)>;
        let mut builds = 0u32;
        // The controls rinch wrote for `unicode-bidi` (#2588). parley reopens
        // those still open at a forced break after it, as Blink reopens an
        // element's bidi context, where controls typed in the text end there
        // (UAX #9 X8, #2962).
        let reopened_controls: Vec<std::ops::Range<usize>> = bidi_control_ranges
            .iter()
            .map(|&(start, end, _)| start..end)
            .collect();
        let inline_edges = ifc_text.inline_edges();
        let (text_layout, text_content) = loop {
            let mut builder = layout_cx.tree_builder(font_cx, scale, true, &root_text_style);
            builder.set_line_break_override(Some(CHROME_LINE_BREAKS));
            builder.set_reopened_bidi_controls(&reopened_controls);
            builder.set_inline_edges(&inline_edges);
            // A block's paragraph runs in the block's `direction` whatever
            // its text (parley 0.12 takes a base direction): an rtl one's
            // trailing spaces are at its visual left, inside the box (Chrome
            // 155, review of #1669), and a `ltr` one that starts with Hebrew
            // is still left to right (#2594). `unicode-bidi: plaintext` alone
            // takes it from the first strong character ([`block_bidi`]).
            builder.set_base_direction(base_direction);
            ifc_text.replay(&mut builder, emoji_family.as_ref(), &tab_spacing);
            let (mut text_layout, text_content) = builder.build();
            if indent != 0.0 {
                text_layout.set_text_indent(indent, indent_options);
            }
            builds += 1;
            if builds == 1 && !text_seam_candidates.is_empty() {
                let breaks = TextBreaks::new(&text_content);
                unhung.text_seams = text_seam_candidates.iter().any(|&byte| {
                    !matches!(
                        text_content[..byte].chars().next_back(),
                        None | Some(' ' | '\t')
                    ) && breaks.at(byte)
                });
            }
            if (needs_seams || pre_candidate || unhung.text_seams) && unhung.seams.is_none() {
                unhung.seams = Some(WrapSeams::of(nodes, root_id, &text_ranges, &text_layout));
            }
            let broken = break_lines_hanging_spaces(
                &mut text_layout,
                &text_content,
                effective_max_width,
                preserves_spaces,
                &unhung,
                align_width.filter(|_| aligned_away),
                floats,
                placer.as_deref_mut(),
            );
            hang.add(broken.hang);
            float_drop = broken.float_drop;
            fit = broken.fit;
            let Some(stops) = &stops else {
                break (text_layout, text_content);
            };
            let deltas = stops.deltas(&text_layout, &tabs, &tab_sizes);
            if deltas.iter().all(|d| d.abs() < TAB_STOP_TOLERANCE) || builds >= MAX_TAB_BUILDS {
                break (text_layout, text_content);
            }
            for (spacing, d) in tab_spacing.iter_mut().zip(&deltas) {
                *spacing += d / scale;
            }
            hang.tab_rebuilds += 1;
        };
        let mut text_layout = text_layout;
        let edges_hang_width = Self::edges_hang_width(
            &text_layout,
            &text_content,
            effective_max_width,
            preserves_spaces,
            &unhung,
        );

        // Apply text-align from computed style
        text_layout.align(alignment, parley::layout::AlignmentOptions::default());
        resolve_out_of_flow_marks(&text_layout, &text_content, scale, &mut out_of_flow);

        let max_width = max_width.unwrap_or(f32::INFINITY);
        let width_keep = align_width.and_then(|a| {
            WidthKeep::of(
                &text_layout,
                &text_content,
                KeepInputs {
                    wraps: effective_max_width.is_some(),
                    aligned_away,
                    preserves_spaces,
                    break_spaces: &unhung.breaking,
                    excluded: floats.is_some_and(|f| !f.is_empty())
                        || placer.is_some()
                        || root_computed.text_indent.has_percentage(),
                    max_width,
                    align_width: a.width,
                    // A tab stop's spacing is found by building again from
                    // the lines (#3249), and a justified line is stretched
                    // to the width.
                    fit: fit.filter(|_| {
                        stops.is_none() && alignment != parley::layout::Alignment::Justify
                    }),
                },
            )
        });
        let align_width = align_width.map_or(f32::INFINITY, |a| a.width);
        let glyph_overflow = InlineLayout::glyph_overflow_of(&text_layout, max_width, align_width);
        let lines_x_reach = InlineLayout::lines_x_reach_of(&text_layout);
        let image_boxes = child_positions
            .iter()
            .map(|&(id, _)| id)
            .filter(|&id| nodes[id].tag() == Some("img"))
            .collect();
        (
            InlineLayout {
                layout: text_layout.into(),
                text_content,
                child_positions,
                text_ranges,
                root_color,
                background_spans,
                decoration_spans,
                vertical_align_spans,
                relative_spans,
                relative_spans_resting: Vec::new(),
                max_width,
                align_width,
                preserves_spaces,
                break_spaces: unhung.breaking,
                edges_hang_width,
                hang,
                span_fragments: Default::default(),
                out_of_flow,
                ellipsis: None,
                float_drop,
                line_clamp: root_computed
                    .line_clamp
                    .map(|n| n as usize)
                    .or(nodes[root_id].rare_layout().clamp_lines.map(|(n, _)| n)),
                clamp_continues: nodes[root_id]
                    .rare_layout()
                    .clamp_lines
                    .is_some_and(|(_, more)| more),
                float_bands: floats.filter(|f| !f.is_empty()).cloned(),
                glyph_overflow,
                width_keep,
                lines_x_reach,
                image_boxes,
                image_rows: Default::default(),
                bidi_control_ranges,
            },
            font_family_resolves.get(),
        )
    }
}
