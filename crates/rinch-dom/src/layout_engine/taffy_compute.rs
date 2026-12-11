//! The root Taffy compute: its measure closures (text leaves, IFC roots,
//! replaced elements, form controls) and the text layouts they build.

use std::collections::HashMap;

use peniko::Brush;

use crate::RinchDocument;
use crate::node::NodeContext;
use crate::node::RawNodeId;

impl RinchDocument {
    /// Run the root Taffy compute with the Parley measure function.
    ///
    /// Returns the text layouts built during measurement, keyed by
    /// `(node_id, wrap_width_bits)`, so paint can reuse the exact layouts that
    /// measurement produced. Safe to call more than once per frame — see the
    /// percentage inline-block second pass in `resolve_layout`.
    pub(crate) fn run_taffy_compute(
        &mut self,
        root_taffy: taffy::NodeId,
        available_space: taffy::Size<taffy::AvailableSpace>,
    ) -> HashMap<(RawNodeId, u32), parley::layout::Layout<Brush>> {
        self.run_taffy(TaffyJob::Compute(root_taffy, available_space))
    }

    /// Measure each of `leaves` again, with the measure function of the root
    /// compute, under every input its log holds (#3313), and push the ones
    /// whose answer changed, or that cannot be checked, onto `changed`, with
    /// the answers the check took.
    /// Returns the text layouts the measures built, as a compute does.
    pub(crate) fn run_taffy_check(
        &mut self,
        leaves: &[taffy::NodeId],
        changed: &mut Vec<(taffy::NodeId, crate::layout_engine::text_cutoff::Answers)>,
    ) -> MeasuredTextLayouts {
        self.run_taffy(TaffyJob::Check(leaves, changed))
    }

    fn run_taffy(&mut self, job: TaffyJob<'_>) -> MeasuredTextLayouts {
        use crate::perf::Counter;
        if matches!(job, TaffyJob::Compute(..)) {
            self.tree.taffy_computes += 1;
            self.tree.perf.bump(Counter::TaffyRootComputes);
        }
        // The measure closure borrows `self.tree.nodes` while the compute
        // borrows `self.tree.taffy` mutably, so it counts into locals that are
        // folded into `self.tree.perf` after the compute.
        let measure_calls = std::cell::Cell::new(0u64);
        let shape_ifc = std::cell::Cell::new(0u64);
        let rebreaks = std::cell::Cell::new(0u64);
        let hang = std::cell::Cell::new(crate::ifc::HangStats::default());
        let shape_text = std::cell::Cell::new(0u64);
        let cache_hits = std::cell::Cell::new(0u64);
        let font_family_resolves = std::cell::Cell::new(0u64);
        let font_cx = &mut self.font_cx;
        let layout_cx = &mut self.layout_cx;
        let nodes = &self.tree.nodes;
        let measure_perf = &self.tree.perf;
        let (min_content, resolved_at, percent_resolved_at, min_requests) = (
            &self.tree.atomic.atomic_min_content,
            &self.tree.atomic.keyword_inline_cb_width,
            &self.tree.atomic.percent_inline_cb_width,
            &self.tree.atomic.atomic_min_requests,
        );
        // A root in `dirty_ifc_text_roots` must not be answered from a size
        // measured before it went dirty. That used to be spelled as a bypass —
        // every measure of a dirty root shaped, however many times Taffy asked
        // it the same width in one compute (four shapes for one edited row
        // where one would do). Dropping the dirty roots' old sizes here says
        // the same thing and lets this compute reuse what it shapes itself.
        // (Most routes into the set already dropped them; the virtualized
        // editor's materialisation is one that does not.)
        // A root a text write's check measured this resolve (#3313) holds the
        // new text's sizes only, and keeps them.
        let fresh = std::mem::take(&mut self.tree.ifc.measured_since_write);
        for root in &self.tree.ifc.dirty_ifc_text_roots {
            if fresh.contains(root) {
                continue;
            }
            if let Some(entry) = self.tree.ifc.ifc_measure_cache.get_mut(root) {
                entry.sizes.clear();
            }
        }

        // Cache for text layouts built during measurement.
        // Key: (node_id, wrap_width as bits) - wrap width is part of key since layout depends on it
        // Value: Parley layout
        use std::cell::RefCell;
        let text_layout_cache: RefCell<HashMap<(RawNodeId, u32), parley::layout::Layout<Brush>>> =
            RefCell::new(HashMap::new());
        // Persistent IFC measure cache — survives across frames.
        // Only invalidated when an IFC root's text content changes.
        let ifc_measure_cache = RefCell::new(std::mem::take(&mut self.tree.ifc.ifc_measure_cache));
        // The bands each IFC root was finally laid out beside, for the paint
        // layout; a root laid out with no float beside it drops its entry.
        let ifc_float_bands = RefCell::new(std::mem::take(&mut self.tree.blocks.ifc_float_bands));

        let t = web_time::Instant::now();
        let measure = measure_fn(|inputs, measured_id, context, style, block_ctx| {
            // The block context of an IFC root's leaf: the room its
            // floats leave the lines, read before the leaf algorithm
            // takes `inputs`, and the floats left for the paragraph
            // to place as its lines reach them (`float_wrap`).
            let block_ctx =
                block_ctx.filter(|_| matches!(context, Some(NodeContext::InlineRoot(_))));
            // Asked only its width beside its own floats (#2326): its lines
            // are broken with no float placed, and the floats added to the
            // lines they stand in after.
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
            // same `0.0` calc resolver. The body also says where its
            // first line's baseline is, from the content-box top, and
            // `with_first_baseline` hands it to Taffy (#1013).
            // Whether its containing block's height is definite, as this
            // final layout takes it (#2427).
            crate::ifc::note_containing_block_height(nodes, measured_id, context, &inputs);
            let mut first_baseline: Option<f32> = None;
            // Offered a room, not given a width (#2425): no width known to
            // the caller and none of the box's own, so its width is its
            // content's, clamped by nothing of its own. (In a layout run the
            // leaf algorithm hands the measure no known width, the width it
            // is laid out at being its available width.)
            let sized_by_content = inputs.known_dimensions.width.is_none() && {
                use taffy::CoreStyle;
                style.size().width.is_auto()
                    && style.min_size().width.is_auto()
                    && style.max_size().width.is_auto()
            };
            // A compressible replaced box asked its min-content width is
            // computed with its percentages resolved against zero, a length
            // `width` included (`replaced::min_content_style`).
            // The box whose lines a measure breaks has no width yet: it is
            // being sized to fit them (`AtomicContributions::fits_compressible`).
            let sizing_to_fit = crate::replaced::sizing_to_fit(&inputs, style);
            // A percentage of the box's width counts 0 in a measure sizing it
            // (`AtomicContributions::percent_cyclic`).
            let percent_cyclic = sizing_to_fit;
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
                    measure_calls.set(measure_calls.get() + 1);
                    let max_width = match avail_space.width {
                        taffy::AvailableSpace::Definite(w) => Some(w),
                        taffy::AvailableSpace::MaxContent => None,
                        taffy::AvailableSpace::MinContent => Some(0.0),
                    };

                    match context {
                        Some(NodeContext::Text(text_id)) => {
                            // The text and its parent's style, read off the
                            // DOM (`TextMeasure::of`).
                            let Some(text) = crate::node::TextMeasure::of(nodes, *text_id) else {
                                return taffy::Size::ZERO;
                            };
                            if text.content.is_empty() {
                                return taffy::Size {
                                    width: 0.0,
                                    height: 0.0,
                                };
                            }

                            // Skip Parley measurement for text in collapsed blocks
                            if nodes[text.node_id].estimated_height.is_some()
                                || nodes[text.node_id]
                                    .parent
                                    .is_some_and(|p| nodes[p].estimated_height.is_some())
                            {
                                return taffy::Size::ZERO;
                            }

                            shape_text.set(shape_text.get() + 1);
                            // If no_wrap is set (white-space: nowrap), don't constrain width
                            let wrap_width = if text.no_wrap {
                                None
                            } else {
                                known_dims.width.or(max_width)
                            };
                            let leaf = crate::ifc::shape_text_leaf(
                                font_cx,
                                layout_cx,
                                &text,
                                wrap_width,
                                known_dims.width.unwrap_or(0.0),
                            );
                            let mut h = hang.get();
                            h.add(leaf.hang);
                            hang.set(h);

                            // Cache the layout for use during paint
                            // Use wrap_width bits as part of the key since layout depends on it
                            let wrap_bits = wrap_width.map(|w| w.to_bits()).unwrap_or(u32::MAX);
                            first_baseline = leaf.first_baseline();
                            text_layout_cache
                                .borrow_mut()
                                .insert((text.node_id, wrap_bits), leaf.layout);

                            taffy::Size {
                                width: known_dims.width.unwrap_or(leaf.width),
                                height: known_dims.height.unwrap_or(leaf.height),
                            }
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
                        Some(NodeContext::InlineRoot(root_id)) => {
                            let root_id = *root_id;

                            // Collapsed block (virtualized) — return estimated size
                            // without doing any Parley work.
                            //
                            // This early return only runs at all because the
                            // node is a Taffy leaf — Taffy never consults a
                            // measure function on a node with children (the
                            // IFC leaf invariant, #466; see
                            // `NodeContext::InlineRoot`). A non-leaf
                            // virtualized root would silently get 0 from the
                            // block algorithm instead of its estimate.
                            if let Some(est_h) = nodes[root_id].estimated_height {
                                return taffy::Size {
                                    width: known_dims.width.unwrap_or(0.0),
                                    height: known_dims.height.unwrap_or(est_h),
                                };
                            }

                            // Use wrap_width bits as cache key
                            let wrap_bits = max_width.map(|w| w.to_bits()).unwrap_or(u32::MAX);
                            // The sign bit: no wrap width has it set.
                            let fitted_bits = wrap_bits ^ 0x8000_0000;

                            let beside_floats =
                                floats.is_some() || places_floats || intrinsic.is_some();
                            // Laid out with no float beside it, the root's paint
                            // layout has the whole width again: its old bands go
                            // before the cache below can answer (the bands of a
                            // root beside floats are recorded after its build).
                            // (Most documents have no floats: an empty map is
                            // not hashed into.)
                            if inputs.run_mode == taffy::RunMode::PerformLayout && !beside_floats {
                                let mut bands = ifc_float_bands.borrow_mut();
                                if !bands.is_empty() {
                                    bands.remove(&root_id);
                                }
                            }

                            // Check persistent IFC measure cache — skip expensive
                            // Parley rebuild if this root's text hasn't changed.
                            // Its sizes are of lines with the whole width: a root
                            // beside a float, or placing its own, is broken afresh,
                            // and not kept.
                            if !beside_floats {
                                // A measure that lined a compressible picture
                                // up at its shrink-to-fit size is kept apart
                                // (`AtomicContributions::fitted`), and only a
                                // measure sizing its box to fit reads it.
                                // A percentage `text-indent` counts 0 in a
                                // measure sizing its box, and is of the room
                                // in one that is not (#2628): neither reads
                                // the other's lines.
                                let pct_indent =
                                    nodes[root_id].computed_style.text_indent.has_percentage();
                                let cached =
                                    ifc_measure_cache.borrow().get(&root_id).and_then(|e| {
                                        if pct_indent {
                                            e.get(if percent_cyclic {
                                                fitted_bits
                                            } else {
                                                wrap_bits
                                            })
                                        } else {
                                            sizing_to_fit
                                                .then(|| e.get(fitted_bits))
                                                .flatten()
                                                .or_else(|| e.get(wrap_bits))
                                        }
                                    });
                                // A box sized by its content wider than
                                // the room has the lines of its own width
                                // (#2425, below), kept beside the room's in
                                // the entry once a measure has broken them.
                                let answer = cached.and_then(|m| {
                                    let own = (sized_by_content
                                        && max_width.is_some_and(|room| m.width > room))
                                        || (pct_indent && percent_cyclic);
                                    match (own, m.at_width) {
                                        (false, _) => Some((m.width, m.height, m.first_baseline)),
                                        (true, Some((h, b))) => Some((m.width, h, b)),
                                        (true, None) => None,
                                    }
                                });
                                if let Some((width, height, baseline)) = answer {
                                    cache_hits.set(cache_hits.get() + 1);
                                    first_baseline = baseline;
                                    return taffy::Size {
                                        width: known_dims.width.unwrap_or(width),
                                        height: known_dims.height.unwrap_or(height),
                                    };
                                }
                            }

                            // Full Parley rebuild (text changed or cache miss)
                            shape_ifc.set(shape_ifc.get() + 1);
                            let atomic = crate::ifc::AtomicContributions {
                                wrap_width: max_width,
                                min_content,
                                resolved_at,
                                percent_resolved_at,
                                requests: min_requests,
                                fits_compressible: sizing_to_fit,
                                percent_cyclic,
                                known_width: known_dims.width,
                                fitted: std::cell::Cell::new(false),
                            };
                            let mut placer = block_ctx
                                .zip(leaf_box)
                                .filter(|_| places_floats)
                                .map(|(ctx, leaf)| crate::float_wrap::BlockFloats { ctx, leaf });
                            let (inline_layout, resolved) = Self::build_inline_layout(
                                nodes,
                                root_id,
                                max_width,
                                None,
                                1.0,
                                font_cx,
                                layout_cx,
                                Some(&atomic),
                                floats.as_ref(),
                                placer
                                    .as_mut()
                                    .map(|p| p as &mut dyn crate::ifc::PlaceFloats),
                            );
                            font_family_resolves.set(font_family_resolves.get() + resolved);
                            // The room the lines were finally broken beside, the
                            // paragraph's own floats included, for the paint layout.
                            if inputs.run_mode == taffy::RunMode::PerformLayout {
                                let last = match &placer {
                                    Some(p) => Some(p.leaf.bands(p.ctx)),
                                    None => floats.clone(),
                                }
                                .filter(|bands| !bands.is_empty());
                                let mut bands = ifc_float_bands.borrow_mut();
                                match last {
                                    Some(last) => {
                                        bands.insert(root_id, last);
                                    }
                                    None if !bands.is_empty() => {
                                        bands.remove(&root_id);
                                    }
                                    None => {}
                                }
                            }
                            let mut h = hang.get();
                            h.add(inline_layout.hang);
                            hang.set(h);
                            // Asked at a definite room with no width known,
                            // the box is sized fit-content (#2330): a float,
                            // an absolutely positioned box, a flex or grid item
                            // aligned to its start. Beside floats the lines
                            // wrap for the floats too, so the widest line is
                            // kept there.
                            let mut w = if beside_floats {
                                inline_layout.measured_width()
                            } else {
                                inline_layout.fit_content_width()
                            };
                            if let Some(ctx) = intrinsic {
                                // Asked at a definite room, the max-content
                                // lines are broken again: the floats are added
                                // to unbroken lines, then the room clamps.
                                let max = max_width.map(|room| {
                                    let atomic = crate::ifc::AtomicContributions {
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
                                    let (max, resolved) = Self::build_inline_layout(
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
                                    font_family_resolves.set(font_family_resolves.get() + resolved);
                                    (max, room)
                                });
                                w = match &max {
                                    Some((max, room)) => {
                                        crate::float_wrap::intrinsic_width_beside_floats(
                                            ctx,
                                            &max.layout,
                                            max.measured_width(),
                                            Some((*room, w)),
                                        )
                                    }
                                    None => crate::float_wrap::intrinsic_width_beside_floats(
                                        ctx,
                                        &inline_layout.layout,
                                        w,
                                        None,
                                    ),
                                };
                            }
                            // With less room than its min-content width, a
                            // box sized fit-content takes that width (#2425):
                            // the widest piece that cannot break, wider than
                            // the room. Its lines are those of that width, not
                            // the room's — Taffy lays a float or an absolutely
                            // positioned box out at the size this returns, so
                            // a height of lines broken at the room (`a-5`
                            // split at a 0 room, one line at its 28.52) was
                            // a box taller than the lines it painted. Chrome
                            // 156: `x -5 (-5) a-5` in a float in a `width: 0`
                            // block is 28.52 x 80 (four lines), not 100.
                            let wider = sized_by_content
                                && !beside_floats
                                && intrinsic.is_none()
                                && max_width.is_some_and(|room| w > room);
                            // Lines the room did not soft-wrap, with no
                            // atomic inline in them, are already those lines
                            // (#2540): a one-line label in a flex row is not
                            // broken twice on every change of its text.
                            let held =
                                wider && crate::ifc::lines_hold_when_wider(&inline_layout.layout);
                            // A percentage `text-indent` counted 0 in the
                            // width (#2628); the box's lines are broken at
                            // that width with it resolved against it
                            // (Chrome 157: a `13%` float holding `alpha beta`
                            // is 79.03 wide and two lines tall).
                            let pct_rebreak = percent_cyclic
                                && !beside_floats
                                && intrinsic.is_none()
                                && nodes[root_id].computed_style.text_indent.has_percentage();
                            let rebroken = ((wider && !held) || pct_rebreak).then(|| {
                                rebreaks.set(rebreaks.get() + 1);
                                // Laid out at a known width, no picture in
                                // it is fitted (#2445).
                                let atomic = crate::ifc::AtomicContributions {
                                    wrap_width: Some(w),
                                    min_content,
                                    resolved_at,
                                    percent_resolved_at,
                                    requests: min_requests,
                                    fits_compressible: false,
                                    percent_cyclic: false,
                                    known_width: Some(w),
                                    fitted: std::cell::Cell::new(false),
                                };
                                let (at_width, resolved) = Self::build_inline_layout(
                                    nodes,
                                    root_id,
                                    Some(w),
                                    None,
                                    1.0,
                                    font_cx,
                                    layout_cx,
                                    Some(&atomic),
                                    None,
                                    None,
                                );
                                font_family_resolves.set(font_family_resolves.get() + resolved);
                                at_width
                            });
                            let room_height = inline_layout.content_height();
                            let room_baseline = inline_layout.layout.first_baseline();
                            let at_width = rebroken
                                .as_ref()
                                .map(|lines| {
                                    (
                                        lines.content_height(),
                                        crate::ifc::first_line_baseline(&lines.layout),
                                    )
                                })
                                .or(held.then_some((room_height, room_baseline)));
                            let (h, baseline) = at_width.unwrap_or((room_height, room_baseline));
                            first_baseline = baseline;

                            if beside_floats {
                                return taffy::Size {
                                    width: known_dims.width.unwrap_or(w),
                                    height: known_dims.height.unwrap_or(h),
                                };
                            }

                            // Store in persistent cache: the room's lines,
                            // and those of its own width when they were
                            // broken (by this measure or an earlier one).
                            // A fitted measure's entry is kept apart (#2445)
                            // and carries them too: they are the lines the
                            // box is laid out with once its width is known,
                            // where no picture is fitted.
                            let key = if atomic.fitted.get() {
                                fitted_bits
                            } else {
                                wrap_bits
                            };
                            let mut cache = ifc_measure_cache.borrow_mut();
                            let entry = cache.entry(root_id).or_default();
                            let at_width = at_width.or_else(|| {
                                entry
                                    .get(key)
                                    .filter(|m| m.width == w)
                                    .and_then(|m| m.at_width)
                            });
                            entry.insert(
                                key,
                                crate::node::IfcMeasure {
                                    width: w,
                                    height: room_height,
                                    first_baseline: room_baseline,
                                    at_width,
                                },
                            );

                            // Measure callback for IFC root
                            taffy::Size {
                                width: known_dims.width.unwrap_or(w),
                                height: known_dims.height.unwrap_or(h),
                            }
                        }
                        Some(NodeContext::FormControl(m)) => crate::form_control::measure(
                            m,
                            known_dims,
                            avail_space,
                            nodes,
                            font_cx,
                            layout_cx,
                            measure_perf,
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
            crate::ifc::with_first_baseline(out, &inputs, style, first_baseline)
        });
        // A measure leaf (an IFC root's, beside its out-of-flow
        // children) places the floats before it: they are the floats
        // in its root's content, placed at their lines (`float_wrap`).
        let places_floats = |leaf: taffy::NodeId, context: Option<&NodeContext>| {
            crate::float_wrap::is_measure_leaf(leaf, context)
        };
        match job {
            TaffyJob::Compute(root_taffy, available_space) => {
                self.tree.taffy.log_next_compute();
                self.tree
                    .taffy
                    .compute_layout_with_block_measure(
                        root_taffy,
                        available_space,
                        measure,
                        places_floats,
                    )
                    .unwrap();
            }
            TaffyJob::Check(leaves, changed) => {
                let mut measure = measure;
                for &leaf in leaves {
                    if let Some(answers) = crate::layout_engine::text_cutoff::changed_answers(
                        &self.tree.taffy,
                        leaf,
                        &mut measure,
                    ) {
                        changed.push((leaf, answers));
                    }
                }
            }
        }

        // Restore the persistent IFC measure cache (dirty_ifc_text_roots cleared after build_ifc)
        self.tree.ifc.ifc_measure_cache = ifc_measure_cache.into_inner();
        self.tree.blocks.ifc_float_bands = ifc_float_bands.into_inner();

        let perf = &self.tree.perf;
        perf.add(Counter::TaffyMeasureCalls, measure_calls.get());
        perf.add(Counter::ShapeMeasureIfc, shape_ifc.get());
        perf.add(Counter::IfcRebreakAtWidth, rebreaks.get());
        hang.get().record(perf);
        perf.add(Counter::ShapeMeasureText, shape_text.get());
        perf.add(Counter::IfcMeasureCacheHits, cache_hits.get());
        perf.add(
            Counter::InlineFontFamilyResolves,
            font_family_resolves.get(),
        );
        perf.add_elapsed(Counter::TimeTaffyComputeNs, t);

        text_layout_cache.into_inner()
    }
}

/// What [`RinchDocument::run_taffy`] runs its measure function for.
enum TaffyJob<'a> {
    /// The root compute, from this box at this available space.
    Compute(taffy::NodeId, taffy::Size<taffy::AvailableSpace>),
    /// A text write's check (#3313): these leaves, and where to push the
    /// ones that changed.
    Check(
        &'a [taffy::NodeId],
        &'a mut Vec<(taffy::NodeId, crate::layout_engine::text_cutoff::Answers)>,
    ),
}

/// The text layouts a compute's measures built, by node and wrap width.
pub(crate) type MeasuredTextLayouts = HashMap<(RawNodeId, u32), parley::layout::Layout<Brush>>;

/// Pins a measure closure to the signature Taffy's compute takes, so it can
/// be built as a `let` (the higher-ranked lifetimes are not inferred for a
/// closure bound to one).
fn measure_fn<F>(f: F) -> F
where
    F: FnMut(
        taffy::LayoutInput,
        taffy::NodeId,
        Option<&NodeContext>,
        &taffy::Style,
        Option<&mut taffy::BlockContext<'_>>,
    ) -> taffy::LayoutOutput,
{
    f
}
