//! The device the document is styled for: the viewport, the device pixel
//! ratio, and the fonts its text resolves to. A change to any of them
//! restyles what reads it.

use servo_arc::Arc as ServoArc;
use style::properties::ComputedValues;

use crate::RinchDocument;
use crate::node::RawNodeId;
use crate::node::{DirtyFlags, NodeKind};

impl RinchDocument {
    /// Set viewport dimensions for resolving vh/vw CSS units.
    /// This also updates the Stylo Device so that vh/vw units resolve correctly.
    pub fn set_viewport(&mut self, width: f32, height: f32) {
        self.set_stylist_viewport(width, height);
    }

    /// Set viewport dimensions for the Stylo Device.
    /// Call this when the window is resized to update media queries and viewport units.
    ///
    /// Marks every stylesheet origin dirty, so the next flush rebuilds the
    /// cascade data whatever changed; it does **not** invalidate any element.
    /// `resolve_layout`'s own viewport handling goes through
    /// `Self::restyle_for_viewport_change` instead, which asks Stylo what the
    /// new size actually changes.
    pub fn set_stylist_viewport(&mut self, width: f32, height: f32) {
        use style::stylesheets::Origin;

        self.install_device(width, height);

        // Mark all stylesheet origins as dirty to force style recomputation with new viewport
        self.stylist
            .force_stylesheet_origins_dirty(Origin::UserAgent.into());
        self.stylist
            .force_stylesheet_origins_dirty(Origin::Author.into());
    }

    /// Replace the Stylo `Device` with one for a `width` x `height` viewport,
    /// and answer the stylesheet origins whose **media-query results** differ
    /// under it (`Stylist::set_device`, which asks
    /// `media_features_change_changed_style`).
    ///
    /// Everything else the Device carries is rebuilt from `device_params`, so
    /// a resize cannot silently reset the root font-size (#279) or the device
    /// pixel ratio (#211) back to their defaults.
    ///
    /// Before the old Device goes, whether it resolved a viewport unit is
    /// folded into `viewport_units_used`: Stylo's own flag lives on the Device
    /// and starts `false` on every new one, while a style computed under an
    /// older Device can still be cached and still hold a `vw` resolved against
    /// it.
    fn install_device(&mut self, width: f32, height: f32) -> style::stylesheets::OriginSet {
        use style::shared_lock::StylesheetGuards;

        self.viewport_units_used |= self.stylist.device().used_viewport_size();
        self.root_line_height_used |= self.stylist.device().used_root_line_height();
        // The shared styles (`cascade_sharing`) stay: of what a new Device
        // changes, a viewport unit marks the style that read it, and such a
        // style is never shared; a flipped media query, a new device pixel
        // ratio or root font size each make a full restyle, which clears
        // them (`NodeTree::note_full_restyle`).
        self.tree.viewport = crate::layout::Viewport { width, height };
        let device = crate::dom_impl::build_device(width, height, &self.device_params);
        // The new Device's default font, before `set_device` evaluates the
        // media queries against it.
        self.resolve_media_font_of(&device);
        let guard = self.tree.guard.read();
        let guards = StylesheetGuards::same(&guard);
        self.stylist.set_device(device, &guards)
    }

    /// Restyle for a viewport resize: only what the new size can change.
    ///
    /// A viewport size reaches a computed style through exactly two doors, and
    /// Stylo tracks both:
    ///
    /// - **A media query** (`@media (min-width: …)`, `orientation`,
    ///   `aspect-ratio`, …). `Stylist::set_device` compares every sheet's
    ///   media-query results under the new Device against the ones its cascade
    ///   data was built with. An origin whose results flipped is rebuilt and
    ///   the whole document restyled, as before — a rule appearing or
    ///   disappearing can reach any element.
    /// - **A viewport unit** (`vw`, `vh`, `vmin`, `vmax`, …). Stylo sets
    ///   `USES_VIEWPORT_UNITS` on a style that resolved one, which the cascade
    ///   copies onto [`Node::uses_viewport_units`](crate::node::Node). Those
    ///   elements are restyled, with their subtrees, since a `font-size: 2vw`
    ///   reaches every descendant through inheritance.
    ///
    /// Nothing else in a computed style depends on the viewport: a percentage
    /// is resolved by layout, not by the cascade, and so is a `position: fixed`
    /// box's viewport-sized containing block (`out_of_flow`). Layout is always
    /// re-run — the viewport is the root's available space.
    ///
    /// Before this, every resize (one per `Resized` event during a live window
    /// drag) rebuilt every origin's cascade data and re-cascaded every element.
    ///
    /// Container queries are not covered because rinch does not implement them
    /// (`query_container_size` answers nothing), so no style can depend on a
    /// container's size.
    pub(crate) fn restyle_for_viewport_change(&mut self, width: f32, height: f32) {
        let affected = self.install_device(width, height);
        if !affected.is_empty() {
            self.restyle_for_media_flip(affected, crate::perf::FullRestyleReason::Viewport);
        } else if self.viewport_units_used {
            let users: Vec<RawNodeId> = self
                .tree
                .nodes
                .iter()
                .filter(|(_, n)| n.uses_viewport_units.get())
                .map(|(id, _)| id)
                .collect();
            for id in users {
                self.tree
                    .perf
                    .bump(crate::perf::Counter::ViewportUnitRestyles);
                self.invalidate_subtree_styles(id);
            }
        }
        // A `position: fixed` box, and an `absolute` one whose containing block
        // is the initial one, has the viewport's size baked into its Taffy
        // style (`out_of_flow::apply_out_of_flow_size_overrides`), so its style
        // is re-synced — the cascade itself has nothing to redo for it.
        let out_of_flow: Vec<RawNodeId> = self
            .tree
            .nodes
            .iter()
            .filter(|(_, n)| {
                matches!(
                    n.computed_style.position,
                    crate::computed_style::PositionValue::Fixed
                        | crate::computed_style::PositionValue::Absolute
                )
            })
            .map(|(id, _)| id)
            .collect();
        if !out_of_flow.is_empty() {
            self.tree.invalidation.style_dirty_nodes.extend(out_of_flow);
            self.tree.invalidation.styles_dirty = true;
        }
        // The viewport IS the root's available space. A size change must
        // force a Taffy recompute even when no node's Taffy *style* changed
        // (e.g. an all-`auto`/fixed tree): otherwise auto-sized content stays
        // laid out at the previous viewport width. Without this, the early
        // `if !layout_dirty { return }` in `resolve_layout` strands the tree at
        // its old size — visible as prose that keeps a narrow first-layout
        // width (often min-content) after the window grows.
        self.tree.invalidation.layout_dirty = true;
    }

    /// Restyle the whole document for media queries whose answers flipped
    /// in the `affected` origins (`Stylist::media_features_change_changed_style`):
    /// a rule appearing or disappearing can reach any element.
    fn restyle_for_media_flip(
        &mut self,
        affected: style::stylesheets::OriginSet,
        reason: crate::perf::FullRestyleReason,
    ) {
        // A media flip can reorder the cascade layers with no sheet
        // change; this restyle covers the flip itself, and the next sheet
        // change compares against the order it left (review of #2699).
        self.refresh_author_layer_order();
        self.stylist.force_stylesheet_origins_dirty(affected);
        self.tree.note_full_restyle(reason);
        for (node_id, _) in self.tree.nodes.iter() {
            self.tree.nodes[node_id].stylo_element_data.clear();
        }
        self.tree.invalidation.style_roots.clear(); // Force full tree walk
        crate::node::invalidate_sibling_marks();
        self.tree.invalidation.full_style_walk = true;
        self.tree.invalidation.styles_dirty = true;
    }

    /// Resolve the face of the Device's default font, the one a media query's
    /// `em`, `ex`, `ch`, `cap`, `ic`, `lh` and `rlh` read (Stylo evaluates
    /// media queries against the initial style), before any media query is
    /// evaluated (#3710). A cascade that meets a font with no face yet records
    /// it and runs again once it is resolved (`crate::font_metrics`), but
    /// nothing re-evaluates a media query, so `lh` kept the `1.2em` fallback
    /// and `ex`/`ch` theirs. `true` when it was not resolved yet. The root
    /// uses the same font unless a sheet sets one, so this is usually the
    /// face `sync_root_line_height` resolves anyway.
    pub(crate) fn resolve_media_font(&mut self) -> bool {
        let font = self.stylist.device().default_computed_values().get_font();
        self.device_params
            .font_metrics
            .resolve_font(font, &mut self.font_cx)
    }

    /// [`Self::resolve_media_font`] for a Device not installed yet.
    fn resolve_media_font_of(&mut self, device: &style::device::Device) -> bool {
        let font = device.default_computed_values().get_font();
        self.device_params
            .font_metrics
            .resolve_font(font, &mut self.font_cx)
    }

    /// Fonts were registered: a stack's first available font may be another
    /// face now, so the `ex`/`ch`/`cap`/`ic` metrics measured so far are
    /// dropped (#2422, `crate::font_metrics`), and every element whose style
    /// Stylo flagged as resolved against font metrics — its own font's, or its
    /// parent's for a `font-size` in those units — is restyled with its
    /// subtree (which inherits a `font-size: 2ex` as pixels). A generated box
    /// is restyled through its element, whose pseudo pass cascades it. Nothing
    /// to do when no metrics were measured. The root's `normal` line height
    /// (`sync_root_line_height`) measures its font in nearly every document,
    /// so this scans the nodes' flags on most registrations; it restyles only
    /// the elements that read metrics, and the whole document only when an
    /// `rlh` read a root line height that the new fonts change.
    fn restyle_font_metric_users(&mut self) {
        use style::computed_value_flags::ComputedValueFlags as Flags;
        if !self.device_params.font_metrics.clear() {
            return;
        }
        let depends =
            Flags::DEPENDS_ON_SELF_FONT_METRICS | Flags::DEPENDS_ON_INHERITED_FONT_METRICS;
        let users: Vec<RawNodeId> = self
            .tree
            .nodes
            .iter()
            .filter(|(_, n)| {
                n.stylo_element_data.borrow().is_some_and(|data| {
                    data.styles
                        .get_primary()
                        .is_some_and(|style| style.flags.intersects(depends))
                })
            })
            .filter_map(|(id, n)| {
                if n.is_generated_box() {
                    n.parent
                } else {
                    Some(id)
                }
            })
            .collect();
        for id in users {
            self.invalidate_subtree_styles(id);
        }
        // A media query in font-relative units read the default font's face,
        // which may be another now (#3710): resolve it again and ask Stylo
        // whether any answer flipped.
        self.resolve_media_font();
        let affected = {
            use style::shared_lock::StylesheetGuards;
            let guard = self.tree.guard.read();
            let guards = StylesheetGuards::same(&guard);
            self.stylist
                .media_features_change_changed_style(&guards, self.stylist.device())
        };
        if !affected.is_empty() {
            self.restyle_for_media_flip(affected, crate::perf::FullRestyleReason::MediaFonts);
        }
        // The root's `normal` line height, which `rlh` reads (#3695), is the
        // root font's too, though the root's own style may not have read it.
        if let Some(root_style) = self.device_params.root_style.clone()
            && self.sync_root_line_height(&root_style)
            && self.root_line_height_used
        {
            self.tree
                .note_full_restyle(crate::perf::FullRestyleReason::RootLineHeight);
            self.invalidate_subtree_styles(self.tree.html_id);
        }
    }

    /// Drop the cached style of `node_id` and of its whole subtree, and record
    /// `node_id` as a style root, so the next `resolve_styles` re-cascades all
    /// of it.
    pub(crate) fn invalidate_subtree_styles(&mut self, node_id: RawNodeId) {
        if !self.tree.contains(node_id) {
            return;
        }
        self.tree.nodes[node_id].stylo_element_data.clear();
        self.tree.invalidation.style_roots.push(node_id);
        self.tree.invalidation.styles_dirty = true;
        self.push_dirty_flags(node_id, DirtyFlags::STYLE | DirtyFlags::PAINT);
        self.invalidate_descendant_styles(node_id);
    }

    /// Set the device pixel ratio (DPI scale factor) for the Stylo Device
    /// (issue #211).
    ///
    /// This drives the `resolution` media features (`@media (min-resolution:
    /// 2dppx)`), `image-set()` candidate selection, and border-width
    /// device-pixel snapping. It does **not** change layout geometry — 1 CSS
    /// px remains 1 layout unit. The value survives viewport-driven `Device`
    /// rebuilds.
    ///
    /// Every cached style is invalidated, since any rule gated on a
    /// resolution media query may now match differently.
    pub fn set_device_pixel_ratio(&mut self, dpr: f32) {
        if !dpr.is_finite() || dpr <= 0.0 || dpr == self.device_params.device_pixel_ratio {
            return;
        }
        self.device_params.device_pixel_ratio = dpr;
        // Scroll offsets snap to this grid (#1543); one already written stays
        // where it is until the next scroll moves it.
        self.tree.device_scale = dpr as f64;

        // Rebuild the Device from the updated params (this also forces all
        // stylesheet origins dirty, which media-feature changes require).
        let viewport = self.tree.viewport;
        self.set_stylist_viewport(viewport.width, viewport.height);
        // A `resolution` media flip can reorder the cascade layers; the full
        // restyle below covers it, and the saved order follows (#2694).
        self.refresh_author_layer_order();

        // Invalidate all cached styles and force a full re-resolve +
        // relayout, mirroring resolve_layout's viewport-change branch.
        self.tree
            .note_full_restyle(crate::perf::FullRestyleReason::Dpr);
        for (node_id, _) in self.tree.nodes.iter() {
            self.tree.nodes[node_id].stylo_element_data.clear();
        }
        self.tree.invalidation.style_roots.clear();
        crate::node::invalidate_sibling_marks();
        self.tree.invalidation.full_style_walk = true;
        self.tree.invalidation.styles_dirty = true;
        self.tree.invalidation.layout_dirty = true;
    }

    /// Whether this document's preferred colour scheme is dark (#3277).
    pub fn prefers_dark_color_scheme(&self) -> bool {
        self.device_params.prefers_dark
    }

    /// Set the preferred colour scheme (`true` for dark) the Stylo Device
    /// answers with (#3277): `@media (prefers-color-scheme: …)`, and the arm of
    /// `light-dark()` and the palette of the system colours wherever an
    /// element's `color-scheme` allows both schemes (`crate::color_scheme`).
    ///
    /// A no-op when nothing changes. A change rebuilds the Device and restyles
    /// the whole document, as a device-pixel-ratio change does: a
    /// `light-dark()` or a system colour depends on the scheme without any
    /// media query to tell Stylo so. It counts as `full_restyle_theme`, a
    /// whole-document style input.
    pub fn set_prefers_dark_color_scheme(&mut self, dark: bool) {
        if dark == self.device_params.prefers_dark {
            return;
        }
        self.device_params.prefers_dark = dark;
        let viewport = self.tree.viewport;
        self.set_stylist_viewport(viewport.width, viewport.height);
        // A `prefers-color-scheme` media flip can reorder the cascade layers;
        // the full restyle below covers it (#2694).
        self.refresh_author_layer_order();
        self.tree
            .note_full_restyle(crate::perf::FullRestyleReason::Theme);
        for (node_id, _) in self.tree.nodes.iter() {
            self.tree.nodes[node_id].stylo_element_data.clear();
        }
        self.tree.invalidation.style_roots.clear();
        crate::node::invalidate_sibling_marks();
        self.tree.invalidation.full_style_walk = true;
        self.tree.invalidation.styles_dirty = true;
        self.tree.invalidation.layout_dirty = true;
    }

    /// Tell the document that faces were registered on its `font_cx` after it
    /// was laid out (#1177, widened by #1297). A text control is sized from
    /// its primary font's metrics, cached on the node against its font
    /// properties; this moves the document's font generation, which every
    /// cached entry is keyed on, and re-sizes every `<input>` / `<textarea>`
    /// now, so a control sized in a fallback face is sized in the new face at
    /// the next layout.
    ///
    /// **General text pays the same bill (#1297).** `App::fonts`/the `fonts`
    /// builder exist precisely so a bundled face is registered *before* the
    /// first layout (see CLAUDE.md "App-bundled fonts"); this is the late
    /// path, for a face that arrives afterwards — `RinchApp::register_font_data`
    /// (the wasm/embed front door) and any late `register_app_font` call. A
    /// font registration changes no *computed style* — `font-family` is the
    /// same string before and after, only what it resolves to changed — so
    /// the cascade's own staleness gate (`ComputedStyle::same_text_layout_inputs`,
    /// read by `apply_stylo_styles_to_taffy`) never fires for it, unlike a
    /// theme restyle, which gets there by re-cascading everything.
    ///
    /// Nothing about the tree's *structure* moved, so this does not ask for
    /// a whole-document structural pass (`request_full_ifc`) the way a theme
    /// restyle does — that would re-derive every root's display/position for
    /// no reason. It instead drops exactly what a font change can touch:
    /// every registered IFC root's `text_layout` and measure-cache entry
    /// (`invalidate_ifc_root`, regardless of whether its content signature
    /// moved — the signature doesn't encode typography), every registered
    /// atomic inline queued for the ordinary `remeasure_dirty_atomic_inlines`
    /// pass (`mark_atomic_inline_dirty`, which also clears a `fit-content`/
    /// `stretch` box's `keyword_inline_cb_width` entry as a side effect of
    /// the next re-measure having no containing-block width yet —
    /// #691/#1281's own "no longer stands" branch), and every flex/grid text
    /// leaf's Taffy node marked dirty directly, since nothing else
    /// invalidates `NodeContext::Text`'s cached size when only font
    /// *resolution* changed.
    pub fn note_fonts_registered(&mut self) {
        self.tree.font_generation += 1;
        // Lines evicted from now on are frozen with these fonts. Every IFC
        // root is invalidated below, which drops its lines resident or
        // evicted, so none shaped with the old fonts is frozen with the new
        // ones or restored with the old.
        self.tree.text_residency.note_fonts_changed();
        // Text kept in a filter's raster or a backdrop was shaped with the old
        // fonts (#2719): drop every kept raster.
        crate::paint::raster_cache::clear_all(&self.tree);
        self.restyle_font_metric_users();
        // Every element's `line-height: normal` is its first available
        // font's (#3731), which may now be another face.
        if self.refresh_normal_lines() {
            self.tree.invalidation.layout_dirty = true;
        }
        // An image's alt text placeholder is shaped once (#2309), keyed by the
        // font generation: shape it again with the new fonts.
        let images: Vec<RawNodeId> = self
            .tree
            .nodes
            .iter()
            .filter(|(_, n)| n.tag() == Some("img"))
            .map(|(id, _)| id)
            .collect();
        for node_id in images {
            self.sync_img_placeholder(node_id);
        }
        // A control's measure holds its width in characters and, at
        // `line-height: normal`, its primary font's line (#3720): a
        // `<select>` is one of those, though not a value control. A
        // `<textarea>`'s line bounds are its style's `min-height`/
        // `max-height`, written by the cascade in that line, so it is
        // restyled for them to be written again.
        let controls: Vec<RawNodeId> = self
            .tree
            .nodes
            .iter()
            .filter(|(_, n)| {
                crate::form_control::is_value_control(n)
                    || crate::form_control::is_line_sized_control(n)
            })
            .map(|(id, _)| id)
            .collect();
        let line_bounded: Vec<RawNodeId> = controls
            .iter()
            .copied()
            .filter(|&id| {
                let (min, max) = crate::form_control::line_bounds(&self.tree.nodes[id]);
                min.is_some() || max.is_some()
            })
            .collect();
        for node_id in line_bounded {
            self.invalidate_subtree_styles(node_id);
        }
        for node_id in controls {
            if crate::form_control::sync_form_control_measure(
                &mut self.tree,
                &mut self.font_cx,
                &mut self.layout_cx,
                node_id,
            ) {
                self.tree.invalidation.layout_dirty = true;
                self.mark_atomic_inline_dirty(node_id);
                // A host that resolves only when a node is dirty (the desktop
                // shell's short-circuit) must see this one.
                self.tree.push_dirty(node_id);
            }
        }

        // Every IFC root (a paragraph, a heading, a split span's run box, an
        // anonymous block box around text beside a block sibling) keeps its
        // `text_layout` and cached measure sizes until something drops them;
        // force that regardless of whether its content signature moved.
        let ifc_roots: Vec<RawNodeId> = self.tree.ifc.ifc_root_registry.iter().copied().collect();
        for root_id in ifc_roots {
            self.invalidate_ifc_root(root_id);
        }

        // Atomic inlines (`inline-block`/`-flex`/`-grid`) are detached from
        // their parent's Taffy child list, so the ordinary root compute
        // never reaches them (#661, #784). `mark_atomic_inline_dirty` queues
        // each into `dirty_atomic_inlines`, which whichever structural branch
        // the next layout takes (full, scoped, or neither) drains through
        // `remeasure_dirty_atomic_inlines` — the same path a `set_text_content`
        // or restyle already relies on.
        let atomic_inlines: Vec<RawNodeId> = self
            .tree
            .ifc
            .atomic_inline_registry
            .iter()
            .copied()
            .collect();
        for id in atomic_inlines {
            self.mark_atomic_inline_dirty(id);
        }

        // A text node measured directly through `NodeContext::Text` (a flex
        // or grid item, including the interior of an `inline-flex`/
        // `inline-grid`) has no `ifc_root` and so is missed by the loop
        // above. Its measure reads its parent's style when it runs
        // (`TextMeasure::of`; the font-family string did not move here), and
        // nothing else invalidates Taffy's cached size, so the leaf's own
        // Taffy node needs marking directly.
        let text_leaves: Vec<taffy::NodeId> = self
            .tree
            .nodes
            .iter()
            .filter_map(|(_, n)| match n.kind {
                NodeKind::Text(_) => self.tree.taffy.taffy_of_node(n.id),
                _ => None,
            })
            .collect();
        for taffy_id in text_leaves {
            let _ = self.tree.taffy.mark_dirty(taffy_id);
        }

        self.tree.invalidation.layout_dirty = true;

        // Everything above is owed to the *next* layout, but a font
        // registration pushes no node (#2749): a host that runs a frame only
        // when a node is dirty (the desktop shell's short-circuit and
        // `App::has_dirty_nodes`, both reading `dirty_nodes`) never ran that
        // layout, and text already on screen kept the old face until
        // something else repainted it. Naming the root dirty runs the frame;
        // the layout it runs re-shapes every IFC root and text leaf dropped
        // above, and those name their own damage.
        let root = self.tree.root_id;
        self.tree.invalidation.dirty_nodes.insert(root);
    }
}

impl RinchDocument {
    /// Feed the root (`<html>`) element's computed font-size back to the
    /// Stylo `Device` as the `rem` basis, and its line height as the `rlh`
    /// one (`sync_root_line_height`, #3695), mirroring what stylo's own
    /// `finish_restyle` does for documents it traverses (issue #279).
    ///
    /// When the basis actually changes, every cached descendant style may
    /// hold a `rem` length resolved against the old value, so all descendant
    /// caches are cleared; the caller is mid-walk at the root, so this same
    /// walk recascades them. (Stylo gates the recascade on
    /// `Device::used_root_font_size()`; we skip that optimization because the
    /// flag resets to `false` with every Device rebuild — a missed recascade
    /// would leave stale `rem` layout, while a spurious one only costs time
    /// on an event as rare as a root font-size change.)
    pub(super) fn sync_root_font_size(&mut self, root_style: &ServoArc<ComputedValues>) {
        // A new root style is what `rex`/`rch`/`ric` resolve against, which
        // no flag on a style records: styles cascaded before it are not
        // handed out again (`cascade_sharing`).
        if self
            .device_params
            .root_style
            .as_ref()
            .is_none_or(|old| !ServoArc::ptr_eq(old, root_style))
        {
            self.tree.cascade_sharing.clear();
        }
        let device = self.stylist.device();
        // Keep the root style pointer fresh too — root font metrics
        // (rex/rch/ric) resolve through it.
        device.set_root_style(root_style);
        // …and remembered, so a Device rebuilt by a resize carries it too.
        self.device_params.root_style = Some(root_style.clone());

        let size = root_style
            .effective_zoom
            .unzoom(root_style.get_font().clone_font_size().computed_size().px());
        let line_height_changed = self.sync_root_line_height(root_style);
        if size != self.device_params.root_font_size {
            self.device_params.root_font_size = size;
            self.stylist.device().set_root_font_size(size);
            self.tree
                .note_full_restyle(crate::perf::FullRestyleReason::RootFontSize);
        } else if line_height_changed && self.root_line_height_used {
            self.tree
                .note_full_restyle(crate::perf::FullRestyleReason::RootLineHeight);
        } else {
            return;
        }

        // Descendants cached before this change resolved `rem` (or `rlh`)
        // against the old basis — clear them so the walk we're inside
        // recascades them.
        let html_id = self.tree.html_id;
        // A generated box's style goes too: its originator, cleared here,
        // refills it in place (`Node::is_generated_box`, #1023, #3433).
        for (node_id, _) in self.tree.nodes.iter() {
            if node_id == html_id {
                continue;
            }
            self.tree.nodes[node_id].stylo_element_data.clear();
        }
        // A recascaded `rem` length is a Taffy style change; make sure the
        // relayout isn't skipped when nothing else marked layout dirty.
        self.tree.invalidation.layout_dirty = true;
    }

    /// Hand the Device the root's line height, what a descendant's `rlh`
    /// reads (#3695); `true` when it changed. Stylo does this in its own
    /// traversal (`finish_restyle`), which rinch does not run, so `rlh` read
    /// Stylo's initial 19.2px (16px × 1.2) whatever the root's line height.
    ///
    /// `normal` is the root's first available font's normal line height
    /// (`Device::calc_line_height`, `crate::font_metrics`). Its face may not
    /// be resolved yet, since the root's own cascade may not have asked for
    /// it: it is resolved here, before any descendant reads the value.
    ///
    /// A change restyles every descendant only once some style has read the
    /// value (`root_line_height_used`, sticky across Devices as Stylo's
    /// `used_root_line_height` is not): the first cascade of a document sets
    /// it before any descendant is cascaded, and costs nothing.
    fn sync_root_line_height(&mut self, root_style: &ServoArc<ComputedValues>) -> bool {
        let line_height = |doc: &Self| {
            let lh = doc.stylist.device().calc_line_height(
                root_style.get_font(),
                root_style.writing_mode,
                None,
            );
            root_style.effective_zoom.unzoom(lh.px())
        };
        let mut lh = line_height(self);
        if self
            .device_params
            .font_metrics
            .resolve_pending(&mut self.font_cx)
        {
            lh = line_height(self);
        }
        self.root_line_height_used |= self.stylist.device().used_root_line_height();
        if lh == self.device_params.root_line_height {
            return false;
        }
        self.device_params.root_line_height = lh;
        self.stylist.device().set_root_line_height(lh);
        true
    }
}
