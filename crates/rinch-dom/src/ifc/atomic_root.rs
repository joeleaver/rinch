//! Computing an atomic inline root's layout (`compute_atomic_inline_root`).

use super::*;

impl RinchDocument {
    /// One compute of a detached atomic-inline root, with the Parley measure
    /// function these roots need (#120, #592).
    ///
    /// Split out of [`Self::measure_inline_blocks`] only so that function can run
    /// it more than once for the same node — see its doc for why a single pass
    /// cannot answer both "how wide is this box" and "lay its interior out at
    /// that width".
    pub(super) fn compute_atomic_inline_root(
        tree: &mut crate::node::NodeTree,
        font_cx: &mut parley::FontContext,
        layout_cx: &mut parley::LayoutContext<Brush>,
        taffy_id: taffy::NodeId,
        avail: taffy::Size<taffy::AvailableSpace>,
    ) {
        // Split-borrow so the closure captures only `tree.nodes`, leaving
        // `tree.nodes.get_mut` free after the call returns.
        let nodes = &tree.nodes;
        let perf = &tree.perf;
        let (min_content, resolved_at, percent_resolved_at, min_requests) = (
            &tree.atomic.atomic_min_content,
            &tree.atomic.keyword_inline_cb_width,
            &tree.atomic.percent_inline_cb_width,
            &tree.atomic.atomic_min_requests,
        );
        // The layouts this compute's text leaves are measured with, kept for
        // paint (#904) — see `AtomicInlineCaches::atomic_leaf_layouts`.
        let mut leaf_layouts: HashMap<(RawNodeId, u32), parley::layout::Layout<Brush>> =
            HashMap::new();
        // Each IFC root's and text leaf's line baselines, by the content
        // width it was measured at (#663): `AtomicInlineCaches::atomic_line_baselines`.
        let mut baselines: Vec<(RawNodeId, crate::node::LineBaselines)> = Vec::new();
        // The bands the box's own IFC roots were laid out beside, as the
        // root compute keeps them (`BlockStructure::ifc_float_bands`): `None` for a
        // root laid out with none.
        let mut float_bands: HashMap<RawNodeId, Option<crate::float_wrap::FloatBands>> =
            HashMap::new();
        perf.bump(crate::perf::Counter::InlineBlockComputes);
        let _ = tree.taffy.compute_layout_with_block_measure(
            taffy_id,
            avail,
            |inputs, measured_id, context, style, block_ctx| {
                // As the root compute does (`run_taffy_compute`): the room
                // the floats leave the lines, and the floats the paragraph
                // places itself.
                let block_ctx =
                    block_ctx.filter(|_| matches!(context, Some(NodeContext::InlineRoot(_))));
                // Asked only its width beside its own floats (#2326), as in
                // the root compute.
                let (block_ctx, intrinsic) = match block_ctx {
                    Some(ctx) if ctx.is_intrinsic() => (None, Some(&*ctx)),
                    other => (other, None),
                };
                let leaf_box = block_ctx
                    .as_ref()
                    .and_then(|_| crate::float_wrap::LeafBox::of(&inputs, style));
                let floats = block_ctx
                    .as_deref()
                    .map(|ctx| crate::float_wrap::FloatBands::of_leaf(ctx, &inputs, style))
                    .filter(|bands| !bands.is_empty());
                let places_floats = block_ctx
                    .as_deref()
                    .is_some_and(|ctx| !ctx.pending_floats().is_empty());
                // Taffy 0.14's measure returns a `LayoutOutput`; the leaf
                // algorithm (box-sizing, min/max clamps) is what Taffy 0.12's
                // `TaffyView` ran around the size this body returns, with the
                // same `0.0` calc resolver. The first line's baseline goes to
                // Taffy too (#1013): an `inline-flex` / `inline-grid` with
                // `align-items: baseline` aligns its own items by it.
                // Whether its containing block's height is definite, as this
                // final layout takes it (#2427).
                crate::ifc::note_containing_block_height(nodes, measured_id, context, &inputs);
                let mut first_baseline: Option<f32> = None;
                // A compressible replaced box asked an intrinsic size, as in
                // the root compute (`replaced::min_content_style`, #2424).
                // The box whose lines a measure breaks has no width yet: it is
                // being sized to fit them (`AtomicContributions::fits_compressible`).
                let sizing_to_fit = crate::replaced::sizing_to_fit(&inputs, style);
                let compressed = match context {
                    Some(NodeContext::Replaced(_) | NodeContext::Image(_)) => {
                        crate::replaced::min_content_style(&inputs, style)
                    }
                    _ => None,
                };
                let style = compressed.as_ref().unwrap_or(style);
                let out = taffy::compute_leaf_layout(
                    inputs,
                    style,
                    |_, _| 0.0,
                    |known_dims, avail_space| {
                        let max_width = match avail_space.width {
                            taffy::AvailableSpace::Definite(w) => Some(w),
                            taffy::AvailableSpace::MaxContent => None,
                            taffy::AvailableSpace::MinContent => Some(0.0),
                        };
                        match context {
                            Some(NodeContext::InlineRoot(root_id)) => {
                                let root_id = *root_id;
                                if let Some(est_h) = nodes[root_id].estimated_height {
                                    return taffy::Size {
                                        width: known_dims.width.unwrap_or(0.0),
                                        height: known_dims.height.unwrap_or(est_h),
                                    };
                                }
                                perf.bump(crate::perf::Counter::ShapeAtomicInline);
                                let mut placer = block_ctx
                                    .zip(leaf_box)
                                    .filter(|_| places_floats)
                                    .map(|(ctx, leaf)| crate::float_wrap::BlockFloats {
                                        ctx,
                                        nodes,
                                        leaf,
                                    });
                                let atomic = AtomicContributions {
                                    wrap_width: max_width,
                                    min_content,
                                    resolved_at,
                                    percent_resolved_at,
                                    requests: min_requests,
                                    fits_compressible: sizing_to_fit,
                                    percent_cyclic: sizing_to_fit,
                                    known_width: known_dims.width,
                                    fitted: std::cell::Cell::new(false),
                                };
                                let (inline_layout, font_family_resolves) =
                                    Self::build_inline_layout(
                                        nodes,
                                        root_id,
                                        max_width,
                                        None,
                                        1.0,
                                        font_cx,
                                        layout_cx,
                                        Some(&atomic),
                                        floats.as_ref(),
                                        placer.as_mut().map(|p| p as &mut dyn PlaceFloats),
                                    );
                                if inputs.run_mode == taffy::RunMode::PerformLayout {
                                    let last = match &placer {
                                        Some(p) => Some(p.leaf.bands(p.ctx)),
                                        None => floats.clone(),
                                    }
                                    .filter(|bands| !bands.is_empty());
                                    float_bands.insert(root_id, last);
                                }
                                perf.add(
                                    crate::perf::Counter::InlineFontFamilyResolves,
                                    font_family_resolves,
                                );
                                inline_layout.hang.record(perf);
                                first_baseline = first_line_baseline(&inline_layout.layout);
                                if let Some(ctx) = intrinsic {
                                    // As the root compute: at a definite room
                                    // the floats go on the max-content lines,
                                    // then the room clamps.
                                    let measured = inline_layout.measured_width();
                                    let width = match max_width {
                                        Some(room) => {
                                            let atomic = AtomicContributions {
                                                wrap_width: None,
                                                min_content,
                                                resolved_at,
                                                percent_resolved_at,
                                                requests: min_requests,
                                                fits_compressible: false,
                                                percent_cyclic: false,
                                                known_width: None,
                                                fitted: std::cell::Cell::new(false),
                                            };
                                            let (max, resolves) = Self::build_inline_layout(
                                                nodes,
                                                root_id,
                                                None,
                                                None,
                                                1.0,
                                                font_cx,
                                                layout_cx,
                                                Some(&atomic),
                                                None,
                                                None,
                                            );
                                            perf.add(
                                                crate::perf::Counter::InlineFontFamilyResolves,
                                                resolves,
                                            );
                                            crate::float_wrap::intrinsic_width_beside_floats(
                                                ctx,
                                                nodes,
                                                &max.layout,
                                                max.measured_width(),
                                                Some((room, measured)),
                                            )
                                        }
                                        None => crate::float_wrap::intrinsic_width_beside_floats(
                                            ctx,
                                            nodes,
                                            &inline_layout.layout,
                                            measured,
                                            None,
                                        ),
                                    };
                                    return taffy::Size {
                                        width: known_dims.width.unwrap_or(width),
                                        height: known_dims
                                            .height
                                            .unwrap_or(inline_layout.content_height()),
                                    };
                                }
                                // Fit-content at a definite room, as the
                                // root compute answers (#2330).
                                let width = known_dims.width.unwrap_or(
                                    if floats.is_some() || places_floats {
                                        inline_layout.measured_width()
                                    } else {
                                        inline_layout.fit_content_width()
                                    },
                                );
                                // A percentage `text-indent` counted 0 in
                                // the width (#2628): the lines are those of
                                // that width, with it resolved against it.
                                let at_width = (sizing_to_fit
                                    && floats.is_none()
                                    && !places_floats
                                    && nodes[root_id].computed_style.text_indent.has_percentage())
                                .then(|| {
                                    let atomic = AtomicContributions {
                                        wrap_width: Some(width),
                                        fits_compressible: false,
                                        percent_cyclic: false,
                                        known_width: Some(width),
                                        fitted: std::cell::Cell::new(false),
                                        ..atomic
                                    };
                                    let (lines, resolves) = Self::build_inline_layout(
                                        nodes,
                                        root_id,
                                        Some(width),
                                        None,
                                        1.0,
                                        font_cx,
                                        layout_cx,
                                        Some(&atomic),
                                        None,
                                        None,
                                    );
                                    perf.add(
                                        crate::perf::Counter::InlineFontFamilyResolves,
                                        resolves,
                                    );
                                    lines
                                });
                                let lines = at_width.as_ref().unwrap_or(&inline_layout);
                                if at_width.is_some() {
                                    first_baseline = first_line_baseline(&lines.layout);
                                }
                                let height = known_dims.height.unwrap_or(lines.content_height());
                                baselines.push((
                                    root_id,
                                    (
                                        width,
                                        height,
                                        first_baseline,
                                        last_line_baseline(&lines.layout),
                                    ),
                                ));
                                taffy::Size { width, height }
                            }
                            Some(NodeContext::Text(text_id)) => {
                                let Some(text) = crate::node::TextMeasure::of(nodes, *text_id)
                                else {
                                    return taffy::Size::ZERO;
                                };
                                if text.content.is_empty() {
                                    return taffy::Size::ZERO;
                                }
                                perf.bump(crate::perf::Counter::ShapeAtomicInline);
                                // If no_wrap is set (white-space: nowrap), don't constrain width
                                let wrap_width = if text.no_wrap {
                                    None
                                } else {
                                    known_dims.width.or(max_width)
                                };
                                let leaf = shape_text_leaf(
                                    font_cx,
                                    layout_cx,
                                    &text,
                                    wrap_width,
                                    known_dims.width.unwrap_or(0.0),
                                );
                                leaf.hang.record(perf);
                                first_baseline = leaf.first_baseline();
                                let last = if leaf.blank {
                                    None
                                } else {
                                    last_line_baseline(&leaf.layout)
                                };
                                let layout = leaf.layout;
                                let size = taffy::Size {
                                    width: known_dims.width.unwrap_or(leaf.width),
                                    height: known_dims.height.unwrap_or(leaf.height),
                                };
                                baselines.push((
                                    text.node_id,
                                    (size.width, size.height, first_baseline, last),
                                ));
                                // Keyed exactly as the root compute keys its own text
                                // leaves, so `copy_cached_text_layouts` picks between
                                // them by the same rule.
                                let wrap_bits = wrap_width.map(|w| w.to_bits()).unwrap_or(u32::MAX);
                                leaf_layouts.insert((text.node_id, wrap_bits), layout);
                                size
                            }
                            Some(NodeContext::Image(image)) => crate::replaced::measure_image(
                                image.natural,
                                image.aspect,
                                image.alt.as_ref(),
                                known_dims,
                                style,
                                inputs.parent_size,
                                inputs.sizing_mode == taffy::SizingMode::InherentSize,
                                inputs.available_space,
                            ),
                            Some(NodeContext::FormControl(m)) => crate::form_control::measure(
                                m.content_width,
                                m.content_height,
                                known_dims,
                            ),
                            Some(NodeContext::Replaced(m)) => crate::replaced::contribution(
                                crate::replaced::measure(
                                    (m.width, m.height),
                                    m.aspect.used_ratio(m.ratio),
                                    known_dims,
                                    style,
                                    inputs.parent_size,
                                    inputs.sizing_mode == taffy::SizingMode::InherentSize,
                                ),
                                style,
                                known_dims,
                                inputs.available_space,
                                inputs.parent_size,
                                inputs.sizing_mode == taffy::SizingMode::InherentSize,
                            ),
                            _ => taffy::Size::ZERO,
                        }
                    },
                );
                with_first_baseline(out, &inputs, style, first_baseline)
            },
            |leaf, context| crate::float_wrap::is_measure_leaf(nodes, leaf, context),
        );
        tree.atomic.atomic_leaf_layouts.extend(leaf_layouts);
        for (id, record) in baselines {
            let (width, height, ..) = record;
            let entry = tree.atomic.atomic_line_baselines.entry(id).or_default();
            // Measured from content it no longer has: set aside, once, for
            // this compute's records (`NodeTree::forget_line_baselines`).
            if !tree.atomic.line_baselines_superseded.is_empty()
                && tree.atomic.line_baselines_superseded.remove(&id)
            {
                tree.atomic
                    .stale_line_baselines
                    .insert(id, std::mem::take(entry));
            }
            entry.retain(|e| (e.0 - width).abs() > 0.01 || (e.1 - height).abs() > 0.01);
            if entry.len() >= 8 {
                entry.remove(0);
            }
            entry.push(record);
        }
        for (root, bands) in float_bands {
            match bands {
                Some(bands) => {
                    tree.blocks.ifc_float_bands.insert(root, bands);
                }
                None => {
                    tree.blocks.ifc_float_bands.remove(&root);
                }
            }
        }
    }
}

#[cfg(test)]
mod atomic_leaf_layout_tests {
    use crate::RinchDocument;
    use rinch_core::dom::{DomContent, DomTree};

    /// The keying rule of `AtomicInlineCaches::atomic_leaf_layouts` (#904): each layout
    /// the atomic compute's text measure builds is filed under the width it
    /// was wrapped at, as the root compute files its own. Nothing behavioural
    /// pins it — `copy_cached_text_layouts` falls back to the `u32::MAX` entry,
    /// and the last measure Taffy makes is usually the final one — so filing
    /// every layout under `u32::MAX` left every other fixture green (#904's
    /// review, M6). Here the final width is a min-content grid column, 45.3px
    /// and not a whole pixel, which the box's unrounded width must name.
    #[test]
    fn a_leaf_layout_is_filed_under_the_width_it_was_wrapped_at() {
        let mut doc = RinchDocument::new();
        doc.load_css(
            "body { font-family: sans-serif; font-size: 16px; line-height: 20px; }
             .c { display: inline-grid; grid-template-columns: min-content; }",
        );
        let body = doc.body();
        let c = doc.create_element("span");
        doc.set_attribute(c, "class", "c");
        let t = doc.create_text("a long chip label text that wraps");
        doc.append_child(c, t);
        doc.append_child(body, c);
        doc.resolve_layout(800.0, 600.0);
        doc.resolve_layout(800.0, 600.0);

        let leaf_taffy = doc.tree.nodes[t.0]
            .taffy_id
            .expect("the leaf has a Taffy node");
        let final_width = doc.tree.taffy.unrounded_layout(leaf_taffy).size.width;
        assert!(
            final_width.fract() != 0.0,
            "counter-oracle: the column is not a whole pixel ({final_width})"
        );

        // Measure the atomic inline again, and read what it filed before a
        // layout pass hands it on.
        let _ = doc.tree.taffy.mark_dirty(leaf_taffy);
        doc.compute_inline_block_layouts();
        let keys: Vec<u32> = doc
            .tree
            .atomic
            .atomic_leaf_layouts
            .keys()
            .filter(|(id, _)| *id == t.0)
            .map(|&(_, bits)| bits)
            .collect();
        assert!(
            keys.contains(&final_width.to_bits()),
            "a layout filed under the final width {final_width}; keys were {:?}",
            keys.iter().map(|&b| f32::from_bits(b)).collect::<Vec<_>>()
        );
        let n = doc.tree.nodes[t.0].layout.height;
        let cached = doc.tree.nodes[t.0].cached_text_parley.as_ref().unwrap();
        assert_eq!(
            cached.height(),
            n,
            "the painted layout is the one laid out for the box, not the unwrapped line"
        );
    }
}
