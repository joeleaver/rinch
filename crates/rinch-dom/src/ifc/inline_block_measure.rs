//! Measuring inline blocks and resolving a root's width keyword.

use super::*;

impl RinchDocument {
    /// Measure a set of detached atomic inlines (`inline-block`, `inline-flex`,
    /// `inline-grid`) as Taffy compute roots.
    ///
    /// `available_width` is the definite inner width of the box's containing
    /// block, where it is known. Taffy resolves a *root* node's percentage sizes
    /// against its available space — `compute_root_layout` turns `AvailableSpace`
    /// into the `parent_size` basis — so passing `Some(w)` is what lets a
    /// `width: 50%` inline-block resolve at all. `None` measures at max-content,
    /// which is right for auto and definite sizes but leaves a percentage with no
    /// basis, collapsing it to min-content (issue #120).
    ///
    /// # Why a block-mapped root needs more than one pass (#592)
    ///
    /// Since #592 an `inline-block` maps to `taffy::Display::Block`, and Taffy's
    /// root path treats a block root differently from a flex or grid one in two
    /// ways that both fight what an atomic inline is:
    ///
    /// - **A definite available space means "stretch".**
    ///   `compute_root_layout`'s block branch folds `available_space` into
    ///   `known_dimensions` (`available_space_based_size`), so `Definite(700)` —
    ///   which is only there to give percentages a basis — also makes an
    ///   auto-width box 700 wide. An atomic inline is shrink-to-fit
    ///   (CSS 2.1 §10.3.5). Measured: `min-width: 50%` of a 700px cell with the
    ///   text `"hi"` came out **700** where it must be 350.
    ///   The repair is to **pin** a width as `size.width` for the definite
    ///   pass, because `clamped_style_size` is `.or`'d ahead of
    ///   `available_space_based_size` while percentage `min-`/`max-width`
    ///   still resolve against the containing block. Since #658 that width is
    ///   the box's shrink-to-fit width, which
    ///   [`Self::resolve_root_width_keyword`] resolves for `auto` as for
    ///   `fit-content` (it used to be a separate "pass A" pinning the
    ///   max-content width, never capped); an `auto` box that fits is
    ///   measured under max-content space instead. Only for an auto-width
    ///   box: an explicit `width` is
    ///   already the answer that branch reaches for.
    /// - **A leaf's min/max clamp is applied *after* its measure ran.** So a
    ///   `max-width` that bites leaves the box narrow with an interior laid out
    ///   wide — measured: `max-width: 175px` over a sentence gave a 175px box
    ///   **one line tall**, the text unwrapped at its 400px max-content width.
    ///   The repair is a second compute pinned to the width the box actually
    ///   has. Flex and grid roots do not need it: their own algorithms
    ///   re-measure an item against the resolved container size, which is what
    ///   made this case work while `inline-block` mapped to `Display::Flex`.
    ///
    /// Both extra passes are **gated on the style that can trigger them**, so the
    /// overwhelmingly common atomic inline — a `<button>` with no `width` and no
    /// `max-width`, measured at max-content — still costs exactly one compute.
    /// The pin is written into the Taffy style and taken out again before this
    /// returns, so nothing outside this function ever sees it; the node's
    /// computed style, which is what the next pass re-derives from, is untouched.
    pub(super) fn measure_inline_blocks(&mut self, targets: &[(taffy::NodeId, Option<f32>)]) {
        self.measure_inline_blocks_with(targets, false);
    }

    /// [`Self::measure_inline_blocks`], or, with `at_pinned_width`, the
    /// measure [`Self::relayout_atomic_inline_at_its_width`] runs: each box's
    /// `width` is pinned at the width it already has and `available_width`
    /// is that width, **not** its containing block's, so the box's own
    /// percentages are not resolved against it (see
    /// [`Self::own_percentage_widths`]).
    pub(super) fn measure_inline_blocks_with(
        &mut self,
        targets: &[(taffy::NodeId, Option<f32>)],
        at_pinned_width: bool,
    ) {
        for &(taffy_id, available_width) in targets {
            // Measured as `auto` (no containing-block width): a keyword box's
            // cached size no longer stands (#691).
            if available_width.is_none()
                && !(self.tree.atomic.keyword_inline_cb_width.is_empty()
                    && self.tree.atomic.percent_inline_cb_width.is_empty())
                && let Some(nid) = self.tree.dom_node_of(taffy_id)
            {
                self.tree.atomic.keyword_inline_cb_width.remove(&nid);
                // Nor a percentage box's (#2136).
                self.tree.atomic.percent_inline_cb_width.remove(&nid);
                if !self.tree.atomic.atomic_cb_height.is_empty() {
                    self.tree.atomic.atomic_cb_height.remove(&nid);
                }
            }
            let definite = |w: f32| taffy::Size {
                width: taffy::AvailableSpace::Definite(w),
                height: taffy::AvailableSpace::MaxContent,
            };
            let max_content = taffy::Size {
                width: taffy::AvailableSpace::MaxContent,
                height: taffy::AvailableSpace::MaxContent,
            };

            let Ok(mut original) = self.tree.taffy.style(taffy_id).cloned() else {
                continue;
            };
            if available_width.is_none()
                && let Some(nid) = self.tree.dom_node_of(taffy_id)
            {
                if original.size.width.is_auto() && self.subtree_uses_percentage(taffy_id) {
                    self.tree.atomic.auto_inline_percent_content.insert(nid);
                } else if !self.tree.atomic.auto_inline_percent_content.is_empty() {
                    self.tree.atomic.auto_inline_percent_content.remove(&nid);
                }
            }
            // `declared` is what goes back afterwards; `None` while nothing
            // is pinned, so a box with nothing to pin costs no clone.
            let mut declared: Option<taffy::Style> = None;
            // The sizes the box resolves against its containing block where
            // an in-flow child gets them from its parent (#1277, #1420,
            // #1480): first, so that the keyword measures below see them.
            // Measured with a basis (`available_width` is the containing
            // block's width, or in a pinned pass the box's own), the basis
            // is the containing block's, from the IFC the box is laid out in.
            if available_width.is_some()
                && let Some(nid) = self.tree.dom_node_of(taffy_id)
                && self.tree.contains(nid)
                && Self::pins_containing_block_sizes(&self.tree.nodes[nid].computed_style)
                && let Some(root_id) = self.tree.nodes[nid].ifc_root
                && let Some(cb_width) = self.containing_block_inner_width(root_id)
            {
                let cb_height = self.containing_block_inner_height(root_id);
                let before = original.clone();
                if self.pin_containing_block_sizes(nid, &mut original, cb_width, cb_height) {
                    declared = Some(before);
                    let _ = self.tree.taffy.set_pinned_style(taffy_id, original.clone());
                }
            }
            // A Taffy root ignores a sizing keyword on its own `size` (#691),
            // so a keyword width is resolved here and handed to the passes
            // below as the length (or `auto`) it means.
            let keyword_width =
                self.resolve_root_width_keyword(taffy_id, &original, available_width);
            if let Some(w) = keyword_width {
                declared.get_or_insert_with(|| original.clone());
                original.size.width = w;
                let _ = self.tree.taffy.set_pinned_style(taffy_id, original.clone());
            }
            // The box's own percentage `width`/`min-width`/`max-width`
            // resolve against its containing block's width, not against the
            // space the passes below hand Taffy, which can be wider (#2140)
            // — and a `calc()` one has no Taffy form at all (#2146).
            let basis = if at_pinned_width {
                OwnPercentageBasis::PinnedWidth
            } else {
                OwnPercentageBasis::ContainingBlock(available_width)
            };
            if let Some(own) = self.own_percentage_widths(taffy_id, basis) {
                declared.get_or_insert_with(|| original.clone());
                if let Some(w) = own.width {
                    original.size.width = w;
                }
                if let Some(w) = own.min {
                    original.min_size.width = w;
                }
                if let Some(w) = own.max {
                    original.max_size.width = w;
                }
                let _ = self.tree.taffy.set_pinned_style(taffy_id, original.clone());
            }
            let block_root = original.display == taffy::Display::Block;
            let clampable = !original.max_size.width.is_auto();
            let mut pinned = declared.is_some();

            // There used to be a pass A here (#592): an `auto` width given a
            // containing-block width was measured at max-content and that
            // width pinned, so the definite pass below had a basis for a
            // percentage without stretching the box. An `auto` width given a
            // containing-block width is now resolved to its shrink-to-fit
            // length above (#658), which is that pin capped at the containing
            // block — unrounded, for the reason that pass gave: a 580.37px
            // max-content line pinned at 580 re-broke into two lines.

            // Pass B — the measure the caller asked for. Never narrower than
            // a width resolved above: one allowed up to a pixel past its
            // containing block (see `resolve_root_width_keyword`) re-broke
            // its last word onto a second line under the narrower space.
            let resolved_width = keyword_width
                .filter(|w| w.tag() == taffy::CompactLength::LENGTH_TAG)
                .map(|w| w.value());
            let avail = match (available_width, resolved_width) {
                (Some(w), Some(r)) => definite(w.max(r)),
                // An `auto` box that fits (see `resolve_root_width_keyword`).
                (Some(_), None) if original.size.width.is_auto() => max_content,
                (Some(w), None) => definite(w),
                (None, _) => max_content,
            };
            Self::compute_atomic_inline_root(
                &mut self.tree,
                &mut self.font_cx,
                &mut self.layout_cx,
                taffy_id,
                avail,
            );

            // Pass C — lay the interior out at the width the box actually has.
            //
            // Only a `max-width` can leave the box narrower than the width its
            // interior was measured at, so that is the gate. Widening it to
            // `clampable || pinned` was tried and **dropped**: it was written
            // for a symptom the unrounded pin above turns out to be the real
            // cure for, and with that pin in place the wider gate is killed by
            // nothing across `-p rinch-dom -p rinch` — a whole extra compute per
            // percentage-sized atomic inline, buying nothing any test can see.
            if block_root && clampable {
                // Unrounded: a rounded-down width is one the content does
                // not fit in (a 580.37px line pinned at 580 re-broke).
                let used = self.tree.taffy.unrounded_layout(taffy_id).size.width;
                let mut style = original.clone();
                style.size.width = taffy::Dimension::length(self.sizing_box_width(
                    taffy_id,
                    &original,
                    used,
                    available_width,
                ));
                let _ = self.tree.taffy.set_pinned_style(taffy_id, style);
                pinned = true;
                Self::compute_atomic_inline_root(
                    &mut self.tree,
                    &mut self.font_cx,
                    &mut self.layout_cx,
                    taffy_id,
                    definite(used),
                );
            }

            // Read the computed layout back into the node, before the pin comes
            // out: `set_style` only invalidates Taffy's *cache*, but reading
            // first keeps the order obvious.
            if let Ok(taffy_layout) = self.tree.taffy.layout(taffy_id) {
                let layout_size = taffy_layout.size;
                let node_id = self.tree.dom_node_of(taffy_id);
                let baseline = node_id.and_then(|nid| atomic_inline_baseline(&self.tree, nid));
                if let Some(nid) = node_id
                    && let Some(node) = self.tree.nodes.get_mut(nid)
                {
                    node.layout.width = layout_size.width;
                    node.layout.height = layout_size.height;
                    node.atomic_baseline = baseline;
                    node.atomic_baseline_known = true;
                }
            }

            if pinned {
                let _ = self
                    .tree
                    .taffy
                    .restore_pinned_style(taffy_id, declared.unwrap_or(original));
            }
        }
    }

    /// The width a detached atomic-inline root takes for a **sizing keyword**
    /// on its own `width` (#691), as a length — or `auto` where the keyword
    /// needs a containing-block width this pass was not given. `None` when the
    /// width is not a keyword.
    ///
    /// Taffy lays the keywords out on a box it computes as a child, but a
    /// *root*'s own size keyword is resolved to nothing, so the root falls
    /// back to `auto` under whatever available space it is handed — and every
    /// atomic inline is a root here. So:
    ///
    /// - `max-content` and `min-content` are a compute of the box with an
    ///   `auto` width under `AvailableSpace::MaxContent` / `MinContent`. With no
    ///   containing-block width, `max-content` needs no compute at all: `auto`
    ///   under max-content space is exactly what pass B does with it.
    /// - `fit-content` is `min(max-content, max(min-content, stretch))` and
    ///   `stretch` is the containing block's inner width less the box's
    ///   margins, so both need `available_width`. Without one (the pass before
    ///   the root compute) they lay out as `auto`, and
    ///   [`Self::resolve_percentage_inline_blocks`] measures them again once
    ///   the containing block has a width.
    ///
    /// Widths are measured as unrounded border-box widths: a rounded-down
    /// width is one the content does not fit in (a 580.37px line pinned at 580
    /// re-broke). The length returned is for the box's own `box-sizing` box
    /// ([`Self::sizing_box_width`]): it goes into the box's `width`, which
    /// Taffy reads as a content width for a `content-box` box (#1278).
    fn resolve_root_width_keyword(
        &mut self,
        taffy_id: taffy::NodeId,
        declared: &taffy::Style,
        available_width: Option<f32>,
    ) -> Option<taffy::Dimension> {
        use taffy::CompactLength as C;
        use taffy::ResolveOrZero;
        let width = declared.size.width;
        // An `auto` width is shrink-to-fit on an atomic inline (CSS 2.1
        // §10.3.9), which is `fit-content` (css-sizing-3 §3.1) — but only
        // once there is a containing-block width to fit (#658). Without one
        // it is measured as Taffy measures `auto` under max-content space.
        let auto = width.is_auto();
        if auto && available_width.is_none() {
            return None;
        }
        // Not on a replaced element with a natural width: its `auto` width
        // is that one, clamped by its `min-width`/`max-width` (CSS 2.1
        // §10.3.2), which its measure computes with its percentages resolved
        // against the containing block. Its padding, border and margins go outside that
        // and may overflow the line, as in Chrome 157 (#2442): fitted to the
        // containing block less its margins, `<img style="max-width: 100%;
        // padding: 5%">` in 300px was 300 wide, the padding inside the 100%,
        // where Chrome gives 330.
        if auto && crate::replaced::has_natural_width(self.tree.taffy.get_node_context(taffy_id)) {
            return None;
        }
        if !auto && !width.is_sizing_keyword() {
            return None;
        }
        let measure = |this: &mut Self, space: taffy::AvailableSpace| -> f32 {
            let mut probe = declared.clone();
            probe.size.width = taffy::Dimension::auto();
            let _ = this.tree.taffy.set_pinned_style(taffy_id, probe);
            Self::compute_atomic_inline_root(
                &mut this.tree,
                &mut this.font_cx,
                &mut this.layout_cx,
                taffy_id,
                taffy::Size {
                    width: space,
                    height: taffy::AvailableSpace::MaxContent,
                },
            );
            this.tree.taffy.unrounded_layout(taffy_id).size.width
        };
        // `min(max-content, max(min-content, stretch))`. The max-content
        // width is measured first: when it fits, it is the answer and the
        // min-content compute is not needed.
        //
        // "Fits" and the result both allow one pixel: an IFC lines an atomic
        // inline up at its *rounded* `Node::layout` size, so a box whose
        // only content is another one has a min-content width (and so a
        // containing block) up to a pixel narrower than that box's unrounded
        // max-content width — capped there, the inner box wrapped its last
        // word onto a second line (an `inline-block` around an
        // `inline-block`, 544.0 against 544.3).
        //
        // The max-content answer is handed back a hundredth of a pixel
        // wider: laid out again at exactly its own max-content width, a
        // line can break (measured: `"x y z"` in a padded `inline-block`,
        // 32.64 wide, came out two lines tall), and a width that has room
        // for its content must not wrap it. It rounds to the same pixel.
        //
        // The min-content width of an `auto` box is kept
        // (`AtomicInlineCaches::atomic_min_content`, #1476): an inline formatting
        // context that lines the box up needs it too, and it stands until
        // something inside the box changes. Its own min-content compute can
        // meet a box inside it whose min-content size is not known yet; those
        // are measured and the compute run again.
        let this_max = std::cell::Cell::new(f32::INFINITY);
        // Checked (#723): `dom_node_of` answers only a live node whose own
        // Taffy node this is, never a freed slot's next occupant. The
        // indexing below relies on it.
        let node_id = self.tree.dom_node_of(taffy_id);
        let fit_content = |this: &mut Self, stretch: f32| -> f32 {
            // From before the max-content compute: a flex item inside the
            // box is asked for its min-content size by that compute too, and
            // Taffy keeps the answer — made with a stand-in — for the
            // min-content compute below, which then asks nothing.
            let mut asked = this.tree.atomic.atomic_min_requests.borrow().len();
            // A box still resolved (it has not been measured as `auto`
            // since, so nothing inside it changed) whose min-content width
            // is known needs neither probe: its max-content width is the
            // one the last resolution measured. This is a capped chip whose
            // container was resized — one compute a pixel, not two.
            let remembered = node_id.filter(|n| {
                auto && this.tree.atomic.keyword_inline_cb_width.contains_key(n)
                    && this.tree.atomic.atomic_min_content.contains_key(n)
            });
            let max = match remembered {
                Some(n) => this.tree.nodes[n].natural_max_width,
                None => {
                    let max = measure(this, taffy::AvailableSpace::MaxContent);
                    if auto && let Some(n) = node_id {
                        this.tree.nodes[n].natural_max_width = max;
                    }
                    max
                }
            };
            this_max.set(max + 0.01);
            if atomic_inline_fits(max, stretch) {
                return max + 0.01;
            }
            let known = node_id
                .filter(|_| auto)
                .and_then(|n| this.tree.atomic.atomic_min_content.get(&n))
                .copied();
            let min = known.unwrap_or_else(|| {
                let mut min = measure(this, taffy::AvailableSpace::MinContent);
                for _ in 0..8 {
                    let inner = this
                        .tree
                        .atomic
                        .atomic_min_requests
                        .borrow_mut()
                        .split_off(asked);
                    if !inner.iter().any(|&r| this.wants_min_content(r)) {
                        break;
                    }
                    this.measure_atomic_min_contents(inner, false);
                    asked = this.tree.atomic.atomic_min_requests.borrow().len();
                    min = measure(this, taffy::AvailableSpace::MinContent);
                }
                if auto && let Some(n) = node_id {
                    this.tree.atomic.atomic_min_content.insert(n, min);
                }
                min
            });
            atomic_inline_capped_width(min, max, stretch).unwrap_or(max + 0.01)
        };
        let stretch = available_width.map(|cb| {
            let margin = declared.margin.resolve_or_zero(Some(cb), |_, _| 0.0);
            (cb - margin.left - margin.right).max(0.0)
        });
        let resolved = match width.tag() {
            // An `auto` box that fits is measured as `auto`, under
            // max-content space — exactly what a measure with no
            // containing-block width does — rather than pinned at that
            // width: a pinned line can break where the unpinned one did not
            // (an inline formatting context holding an absolute box's
            // placeholder does, pre-existing), and then a box resolved here
            // and one a whole-document pass left alone came out at two
            // heights. Not when a percentage in it, or its own, needs that
            // width as its basis (#662): that box is pinned.
            _ if auto => stretch.and_then(|stretch| {
                let w = fit_content(self, stretch);
                let max = this_max.get();
                let percent_content = self
                    .tree
                    .dom_node_of(taffy_id)
                    .is_some_and(|n| self.tree.atomic.auto_inline_percent_content.contains(&n));
                // Its own percentage `min-`/`max-width` needs the basis too.
                let own_percent = [declared.min_size.width, declared.max_size.width]
                    .iter()
                    .any(|d| d.into_raw().tag() == C::PERCENT_TAG);
                (w < max || percent_content || own_percent).then_some(w)
            }),
            C::MAX_CONTENT_TAG if available_width.is_none() => None,
            C::MAX_CONTENT_TAG => Some(measure(self, taffy::AvailableSpace::MaxContent)),
            C::MIN_CONTENT_TAG => Some(measure(self, taffy::AvailableSpace::MinContent)),
            C::FIT_CONTENT_KEYWORD_TAG => stretch.map(|stretch| fit_content(self, stretch)),
            C::STRETCH_TAG => stretch,
            // `fit-content(<length-percentage>)` — rinch never produces one.
            _ => None,
        };
        Some(resolved.map_or(taffy::Dimension::auto(), |w| {
            taffy::Dimension::length(self.sizing_box_width(taffy_id, declared, w, available_width))
        }))
    }
}
