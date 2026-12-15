//! The first half of a node's Taffy sync: its cascaded style, adjusted as CSS
//! adjusts it after the cascade, and what its style was before.

use crate::RinchDocument;
use crate::computed_style::ComputedStyle;
use crate::node::DisplayMode;
use crate::node::RawNodeId;

use style::properties::ComputedValues;

use super::{CascadeInputs, PriorStyle};

impl RinchDocument {
    /// Read what `node_id`'s cascade gave it from Stylo. `None` for a node
    /// with nothing more to sync: the root and `<html>` (whose style is
    /// stored here, [`Self::store_root_element_style`]), a non-element, an
    /// element that never takes part in layout, or one with no Taffy node or
    /// no Stylo style yet.
    #[inline(always)] // One call site: see the `taffy_sync` module doc.
    pub(super) fn cascade_inputs(&mut self, node_id: RawNodeId) -> Option<CascadeInputs> {
        // The root and `<html>` have Taffy styles set by hand
        // (`fixed_root_taffy_style`), so nothing below applies to them. But
        // `<html>`'s `computed_style` is its style like any element's (#3190).
        if node_id == self.tree.root_id {
            return None;
        }
        if node_id == self.tree.html_id {
            self.store_root_element_style();
            return None;
        }

        let node = self.tree.nodes.get(node_id)?;

        if !node.is_element() {
            return None;
        }

        // Skip elements that should never participate in layout — but
        // record that they are not rendered. The UA sheet says so
        // (`display: none`), and this skip used to leave their
        // `computed_style` at the default (`Flex`), so everything reading
        // it treated a `<style>` as a rendered box: the IFC pass laid out
        // its CSS text as an inline run (whose layout then flipped between
        // the IFC's write and Taffy's zero on every structural pass, pushing
        // it paint-dirty), and the paint-damage fallback climbed from it to
        // the page root (#886 review, P3).
        if node.tag().is_some_and(crate::node::is_never_rendered_tag) {
            let taffy_id = self.tree.taffy.taffy_of_node(node.id);
            if node.computed_style.display != crate::computed_style::DisplayValue::None {
                self.tree.nodes[node_id].computed_style.make_mut().display =
                    crate::computed_style::DisplayValue::None;
                if let Some(t) = taffy_id
                    && let Ok(old) = self.tree.taffy.style(t)
                    && *old != crate::node::hidden_taffy_style()
                {
                    let _ = self
                        .tree
                        .taffy
                        .set_base_style(t, crate::node::hidden_taffy_style());
                    self.tree.invalidation.layout_dirty = true;
                }
            }
            return None;
        }

        // Get Taffy node ID
        let taffy_id = self.tree.taffy.taffy_of_node(node.id)?;

        // Get computed values from Stylo
        let stylo_data = node.stylo_element_data.borrow();
        let primary = stylo_data
            .as_ref()
            .and_then(|d| d.styles.get_primary())?
            .clone();
        drop(stylo_data);
        // A node cascaded with its `color` / `font-size` samples (#777,
        // #787): everything below reads its rules-only style, which is the
        // cascaded value a transition diffs against and an animation's
        // implicit stop takes; the animated one is what it is assigned
        // (`animated_style`).
        let (computed_values, animated_values) = match &node.base_style {
            Some(base) => (base.clone(), Some(primary)),
            None => (primary, None),
        };

        Some(CascadeInputs {
            taffy_id,
            computed_values,
            animated_values,
        })
    }

    /// Store `<html>`'s style in its `computed_style`, as every other
    /// element's is assigned when it is synced (and shared as theirs are,
    /// `assign_shared_style`): Stylo's computed values for it, converted,
    /// with the adjustments that read its own declarations (`-webkit-box`
    /// and the rest, [`Self::apply_own_declarations`]; the root has no
    /// parent element, so the passes that inherit a value a `var()` left
    /// invalid have nothing to give it). Called on each sync of a restyled
    /// `<html>`, which the pass reaches before its children: they inherit
    /// from what is stored here. Its layout and paint still ignore it: its
    /// Taffy style is set by hand, and paint draws nothing of its own box.
    ///
    /// It used to be left at `ComputedStyle::default()` (#3190). That is not
    /// `<html>`'s style: its `text-indent` is `Zero` where Stylo's initial `0`
    /// converts to `Length(0.0)`, its `display` is `Flex`, and it ignores
    /// every declaration on `html`. Copied into `<body>` by the #2870 pass,
    /// the `Zero` reached every element, and each restyle that crossed the
    /// process-wide gate opening read it as a changed text input and
    /// re-shaped every text node (#3187). Its readers each read Stylo's
    /// values again instead (the root font size, `scroll-behavior`).
    ///
    /// `<html>` never transitions or animates: both start in the sync steps
    /// that `cascade_inputs` returns before for it. So the style stored is
    /// the one the cascade gave it; a rules-only base, should it have one,
    /// is preferred as [`Self::cascade_inputs`] prefers it.
    fn store_root_element_style(&mut self) {
        let html_id = self.tree.html_id;
        let Some(html) = self.tree.nodes.get(html_id) else {
            return;
        };
        let computed_values = match &html.base_style {
            Some(base) => base.clone(),
            None => {
                let data = html.stylo_element_data.borrow();
                let Some(primary) = data.as_ref().and_then(|d| d.styles.get_primary()) else {
                    return;
                };
                primary.clone()
            }
        };
        let mut style = ComputedStyle::from_stylo(&computed_values);
        self.apply_own_declarations(html_id, &computed_values, &mut style);
        self.assign_shared_style(html_id, style);
    }

    /// Make the adjustments CSS makes after the cascade to `new_style`,
    /// `node_id`'s style converted from `computed_values`. Returns whether the
    /// node was a containing block for absolute descendants before.
    #[inline(always)] // One call site: see the `taffy_sync` module doc.
    pub(super) fn adjust_cascaded_style(
        &mut self,
        node_id: RawNodeId,
        computed_values: &ComputedValues,
        new_style: &mut ComputedStyle,
    ) -> bool {
        self.apply_own_declarations(node_id, computed_values, new_style);
        // A clamp whose lines are in its block children is resolved after
        // the lines are built (`resolve_block_line_clamps`).
        if new_style.line_clamp.is_some() && !self.tree.blocks.line_clamp_roots.contains(&node_id) {
            self.tree.blocks.line_clamp_roots.push(node_id);
        }
        let node = &self.tree.nodes[node_id];

        // Whether it was a containing block for absolute descendants,
        // asked before the filter bit below changes: a filter makes one
        // (#2719), and the answer reads that bit.
        let was_abs_containing_block = node.establishes_abs_containing_block();
        // #542 (perf review): cache the filter check here, once per
        // cascade of this node, rather than let
        // `Node::creates_stacking_context` recompute it on every
        // hit-test/paint walk. Nothing below here ever assigns a filter
        // (`filter` is not transition-animatable — it has no
        // `TransitionProperty` variant — so the transition-overwrite loop
        // further down never touches it either), so `new_style`'s filter
        // fields are already final.
        node.filter_creates_stacking_context
            .set(new_style.has_filter());

        // The HTML presentational defaults — `font-weight: bolder` on
        // `<b>`/`<strong>`, `font-style: italic` on `<em>`/`<i>`, the
        // `text-decoration-line` on `<u>`/`<ins>`/`<s>`/`<strike>`/`<del>`,
        // and rinch's `user-select: text` on the code-ish elements (#2231)
        // — are UA *rules* in `load_ua_stylesheet` and must stay there.
        // They used to be patched onto `new_style` here, and a post-cascade
        // patch gets two things wrong (issue #616). It cannot tell "the
        // author declared nothing" from "the author declared the initial
        // value", so `font-weight: normal` on a `<b>` lost to the patch and
        // computed 700 while `300` and `bold` worked (and a style sheet's
        // `user-select: none` on a `<code>` lost the same way). And it
        // cannot inherit, because inheritance happens inside the cascade —
        // so a descendant block of that `<b>` read the cascaded 400 while
        // the `<b>` itself read the patched 700, one cause presenting as
        // two consumers disagreeing.

        // A `<textarea>` is a scroll container whatever the author says:
        // Chrome 153 computes `overflow: visible` on one as `auto` (and
        // `overflow-x: visible; overflow-y: hidden` as `auto hidden`),
        // which no UA *rule* can say — `!important` would also override
        // the author's `hidden`, and Chrome keeps that (issue #1194). So
        // the adjustment is made after the cascade, as Chrome makes it.
        // It is what gives a raw textarea a flex item's zero automatic
        // minimum size: in a 100px row it shrinks to 100px.
        let is_textarea = node.tag() == Some("textarea");
        if is_textarea {
            textarea_overflow(new_style);
            // Its line bounds bound its box too, not only its content (#3264).
            crate::form_control::apply_line_bounds(node, new_style);
        }

        // A closed `<select>` shows one option's label, so browsers size it to
        // fit the *widest* option — the width stays stable when the selection
        // changes. Its `<option>` children are `display:none` and give it no
        // content, so its size comes from its labels. Chrome 153's rule,
        // measured (see `select::SELECT_ARROW_BOX`):
        //
        //   content width  = ceil(widest label) + 4 + 16
        //   content height = one line + 2
        //
        // That is the select's **content size**, answered by its Taffy
        // measure (`NodeContext::FormControl`, written by
        // `form_control::sync_form_control_measure` from the width cached
        // here), so the author's `width`, `min-*` and `max-*` apply to it as
        // to any box's (#1129: it used to be written over `min-width`, which
        // beat an author `max-width` and dropped a percentage `min-width`).
        // The label is shaped by the builder paint draws it with
        // (`select_label_layout`), and the width is cached on the node
        // against its labels and font, so a restyle that moves neither
        // re-shapes nothing. Shaped whatever the `width`: even under a `px`
        // width a flex item's automatic minimum size asks the measure for
        // its content size, and a width cached before the `px` was set would
        // answer stale (review of #1739). The line is the select's
        // `line-height`, which the UA sheet forces to `normal`.
        if node.tag() == Some("select") {
            let model = crate::select::resolve_select_model(&self.tree, node_id);
            let labels: Vec<&str> = model.options.iter().map(|o| o.label.as_str()).collect();
            let (key, widest) = crate::select::widest_select_label(
                &mut self.font_cx,
                &mut self.layout_cx,
                new_style,
                &labels,
                node.form_caches().and_then(|c| c.select_label_width.get()),
                &self.tree.perf,
            );
            node.form_caches_or_init()
                .select_label_width
                .set(Some((key, widest)));
        }

        // A cell in an inline is the anonymous inline-table CSS wraps it
        // in (CSS 2.1 §17.2.1).
        crate::table_layout::wrap_cell_in_inline_table(&self.tree, node_id, new_style);

        was_abs_containing_block
    }

    /// The adjustments after the cascade that read `node_id`'s own
    /// declarations and its parent's style: `-webkit-box` (#1703),
    /// `field-sizing` (#3203), `transform-box` (#3308), the text values a
    /// `var()` left invalid (#2820, #2870) and SVG's paint properties.
    /// Both the cascaded style and the animated one (`animated_style`) take
    /// them: an animated style without them lost, say, `transform-box` for
    /// as long as a `font-size` transition ran (#3323 review).
    fn apply_own_declarations(
        &self,
        node_id: RawNodeId,
        computed_values: &ComputedValues,
        style: &mut ComputedStyle,
    ) {
        // The style each value below that inherits takes its parent's from:
        // the parent element's cascaded style. Only read when one of the
        // passes below runs.
        let field_sizing = crate::field_sizing::may_declare(computed_values);
        let transform_box = crate::transform_box::may_declare(computed_values);
        let parent = if crate::webkit_box::may_declare(computed_values)
            || field_sizing
            || transform_box
            || crate::webkit_box::text_paint_seen()
            || crate::webkit_box::var_rewrite_seen()
        {
            match self.tree.nodes[node_id].parent {
                // The document node above `<html>` is no element: the root
                // inherits nothing. `<html>`'s own style is stored like any
                // element's (`store_root_element_style`, #3190).
                Some(p) => self
                    .tree
                    .nodes
                    .get(p)
                    .filter(|p| p.is_element())
                    .map(|p| &*p.computed_style),
                None => None,
            }
        } else {
            None
        };
        // `display: -webkit-box`, `-webkit-box-orient` and
        // `-webkit-line-clamp`, from the element's own declarations
        // (#1703).
        if crate::webkit_box::may_declare(computed_values) {
            let guard = self.tree.guard.read();
            crate::webkit_box::apply(computed_values, &guard, parent, style);
        }

        // `field-sizing`, from the element's own declarations (#3203).
        if field_sizing {
            let guard = self.tree.guard.read();
            crate::field_sizing::apply(computed_values, &guard, parent, style);
        }

        // `transform-box`, from the element's own declarations (#3308).
        if transform_box {
            let guard = self.tree.guard.read();
            crate::transform_box::apply(computed_values, &guard, parent, style);
        }

        // A text-paint value a `var()` left invalid is the parent's
        // (#2820). Only a parent painting its text otherwise than
        // plainly can give it anything.
        if crate::webkit_box::text_paint_seen()
            && let Some(parent) = parent.filter(|p| !p.text_paint.is_plain())
        {
            let guard = self.tree.guard.read();
            style.inherit_invalid_text_paint(computed_values, &guard, parent);
        }

        // SVG's paint properties, on SVG elements (#3308).
        self.set_svg_style(node_id, computed_values, style);

        // `hyphens`, `word-break` and `text-indent` values a `var()` left
        // invalid are the parent's (#2870).
        if crate::webkit_box::var_rewrite_seen()
            && let Some(parent) = parent
        {
            let guard = self.tree.guard.read();
            style.inherit_invalid_text(computed_values, &guard, parent);
        }
    }

    /// The style `node_id` is assigned when it was cascaded with its samples
    /// (#777, #787): its animated `values`, converted and adjusted as
    /// [`RinchDocument::adjust_cascaded_style`] adjusts its cascaded ones.
    #[inline(always)] // One call site: see the `taffy_sync` module doc.
    pub(super) fn animated_style(
        &self,
        node_id: RawNodeId,
        values: &ComputedValues,
    ) -> ComputedStyle {
        let mut a = ComputedStyle::from_stylo(values);
        self.apply_own_declarations(node_id, values, &mut a);
        if self.tree.nodes[node_id].tag() == Some("textarea") {
            textarea_overflow(&mut a);
            crate::form_control::apply_line_bounds(&self.tree.nodes[node_id], &mut a);
        }
        crate::table_layout::wrap_cell_in_inline_table(&self.tree, node_id, &mut a);
        a
    }

    /// Fill `style.svg` from `values` when `node_id` is an SVG element
    /// (#3308), sharing its parent's when they are equal.
    fn set_svg_style(
        &self,
        node_id: RawNodeId,
        values: &ComputedValues,
        style: &mut ComputedStyle,
    ) {
        let node = &self.tree.nodes[node_id];
        if !node.tag().is_some_and(crate::svg_hints::is_svg_element) {
            return;
        }
        let parent = node
            .parent
            .and_then(|p| self.tree.nodes.get(p))
            .map(|p| &*p.computed_style);
        style.set_svg_from_stylo(values, parent);
    }

    /// What `node_id`'s style was before this cascade assigns `new_style`,
    /// and what the change does to its shaped text. Read before the
    /// assignment, which destroys the evidence.
    #[inline(always)] // One call site: see the `taffy_sync` module doc.
    pub(super) fn prior_style(
        &mut self,
        node_id: RawNodeId,
        new_style: &ComputedStyle,
        animated_style: Option<&ComputedStyle>,
        was_abs_containing_block: bool,
        was_hidden: &mut Vec<RawNodeId>,
    ) -> PriorStyle {
        // Capture old display before transitions overwrite computed_style
        let old_display = self.tree.nodes[node_id].computed_style.display;
        let was_styled = self.tree.nodes[node_id].has_been_styled;
        let old_table_part = self.tree.nodes[node_id].computed_style.table_part;
        let old_height = self.tree.nodes[node_id].computed_style.height;
        let was_inline_level = self.tree.nodes[node_id]
            .computed_style
            .inline_level_before_blockify;
        let old_position = self.tree.nodes[node_id].computed_style.position;
        // …and for fixed ones (#1372). (Whether it was one for absolute
        // descendants was asked above, before the filter bit changed.)
        let was_fixed_containing_block =
            self.tree.nodes[node_id].establishes_fixed_containing_block();

        // A node whose display was `none` *before* this cascade is recorded
        // for the ancestor walk below (#703). The cascade pushes parents
        // before children, so by the time a descendant is reached an
        // ancestor restyled on this same pass already carries its **new**
        // display — and "was this element being rendered before the change"
        // is exactly the question §3 asks. Only hidden nodes go in, so this
        // stays empty (and unallocated) on every pass with nothing hidden.
        if matches!(old_display, crate::computed_style::DisplayValue::None) {
            was_hidden.push(node_id);
        }

        // …and whether the shaped text this node's style produced is still
        // the text this style would produce (issue #654). A `text_layout`
        // is derived from the typography below it, but `build_ifc_layouts`
        // re-serves one to any IFC root whose `max_width` is unchanged, so
        // a recascade that changes the font, size, colour or line height
        // and does not say so leaves the old glyphs on screen. Read here,
        // acted on below — the assignment in between is what destroys the
        // evidence. See `ComputedStyle::same_text_layout_inputs`.
        //
        // There is deliberately **no `!has_been_styled` special case**. A
        // node being styled for the first time compares against
        // `ComputedStyle::default()`, and if that somehow matched, skipping
        // would cost nothing: a node that has never been styled has no
        // `text_layout` to drop and a Taffy node that was created moments
        // ago and is already dirty. The one thing the invalidation would
        // still do for it is `invalidate_ifc_for_node`'s ancestor-walk
        // fallback, reaching up to whatever IFC root now contains it — and
        // the `append_child` that put it there has already invalidated that
        // root. An earlier revision carried the clause; it survived every
        // one of the 1014 rinch-dom tests, and it costs an O(depth) walk per
        // node on first build, so it is gone rather than pinned.
        // A node cascaded with its samples is compared as it will be
        // assigned: its base style differs from the frame it shows by the
        // sample, which is not a restyle of its text (#777).
        let assigned = animated_style.unwrap_or(new_style);
        let text_layout_stale = !self.tree.nodes[node_id]
            .computed_style
            .same_text_layout_inputs(assigned);

        // …and, narrower, whether the *measured size* that layout took from
        // it is still the size this style would measure (issue #678). The
        // two questions are different and the gap between them is the cheap
        // path: see `ComputedStyle::same_measured_text_inputs`.
        let measured_size_stale = !self.tree.nodes[node_id]
            .computed_style
            .same_measured_text_inputs(assigned);
        // A colour that moves only because a `color` sample is in the
        // cascade — this node's own, or one it inherits (#777) — re-shapes
        // nothing: paint recolours the text from the live style
        // (`paint::text::live_colours::LiveColours`, #679), as it does for a tick's own
        // colour. The frame that ends the run has no sample left in the
        // cascade, and re-shapes once, back onto the layout's brushes.
        let text_layout_stale = text_layout_stale
            && !(!measured_size_stale
                && self.tree.nodes[node_id].computed_style.color != assigned.color
                && self.colour_is_moving(node_id)
                && {
                    let mut probe = ComputedStyle::clone(&self.tree.nodes[node_id].computed_style);
                    probe.color = assigned.color;
                    probe.same_text_layout_inputs(assigned)
                });

        // …and whether only the insets of a relative `display: inline`
        // element moved (#2412): its lines stay, and the offsets are
        // resolved on them again (`refresh_relative_spans`), with no
        // reshape and no compute — its Taffy style carries no inset
        // (`taffy_style_from_computed`).
        let relative_insets_moved = {
            use crate::computed_style::{DisplayValue, PositionValue};
            let old = &self.tree.nodes[node_id].computed_style;
            self.tree.nodes[node_id].display_mode == DisplayMode::Inline
                && old.display == DisplayValue::Inline
                && new_style.display == DisplayValue::Inline
                && old.position == PositionValue::Relative
                && new_style.position == PositionValue::Relative
                && !old.same_relative_insets(new_style)
        };

        PriorStyle {
            old_display,
            was_styled,
            old_table_part,
            old_height,
            was_inline_level,
            old_position,
            was_abs_containing_block,
            was_fixed_containing_block,
            text_layout_stale,
            measured_size_stale,
            relative_insets_moved,
        }
    }
}

/// A `<textarea>` is a scroll container whatever the author says (#1194): a
/// `visible` overflow computes as `auto`. See the call in
/// `RinchDocument::adjust_cascaded_style`.
fn textarea_overflow(style: &mut ComputedStyle) {
    use crate::computed_style::OverflowValue;
    for axis in [&mut style.overflow_x, &mut style.overflow_y] {
        if *axis == OverflowValue::Visible {
            *axis = OverflowValue::Auto;
        }
    }
}
