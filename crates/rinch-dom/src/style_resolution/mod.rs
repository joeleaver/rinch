//! Style resolution: Stylo CSS cascade, Taffy sync, hover, and theme operations.

mod animated_cascade;
mod invalidation;
mod pseudo;
mod resolve;
mod sheets;
mod state_tracking;
mod style_sharing;

pub(crate) use sheets::{LayerPath, StyleElementSheet};
pub use style_sharing::ComputedStyleSharing;
pub(crate) use style_sharing::StyleSharingCache;

use servo_arc::Arc as ServoArc;

use rinch_core::dom::NodeId;
use style::context::QuirksMode;

use crate::RinchDocument;
use crate::computed_style::ComputedStyle;
use crate::layout;
use crate::node::RawNodeId;
use crate::node::{DirtyFlags, DisplayMode, NodeKind, NodeTree};

impl RinchDocument {
    /// Load CSS into the document's stylesheet.
    ///
    /// Parses the CSS string and adds it after every sheet loaded before it.
    /// It may be called at any time: after the document has been styled, the
    /// next `resolve_styles` restyles the elements its rules can reach and no
    /// others (#884; see `style_resolution/sheets.rs`).
    pub fn load_css(&mut self, css: &str) {
        self.load_stylo_css(css);
    }

    /// Create a DOM node from a parsed HTML node (recursive).
    pub(crate) fn create_node_from_parsed(
        &mut self,
        parsed: &crate::html_parser::ParsedNode,
    ) -> NodeId {
        use crate::html_parser::ParsedNode;
        use rinch_core::dom::{DomContent, DomTree};

        match parsed {
            ParsedNode::Element {
                tag,
                attrs,
                children,
            } => {
                let node_id = self.create_element(tag);

                // Set attributes
                for (name, value) in attrs {
                    self.set_attribute(node_id, name, value);
                }
                // A parsed `value` is the default value, set with no value
                // setter: it leaves the caret at the start, as Chrome 155's
                // parser does (issue #1678; `set_attribute` puts it at the
                // end for a script's write).
                self.tree.interaction.text_selections.remove(&node_id.0);

                // Recursively create and append children
                for child in children {
                    let child_id = self.create_node_from_parsed(child);
                    self.append_child(node_id, child_id);
                }

                node_id
            }
            ParsedNode::Text(text) => self.create_text(text),
        }
    }

    /// If the given node is a `<style>` element, its text may have changed:
    /// its sheet is brought up to date at the next style resolve (#884,
    /// `sheets.rs`).
    pub(crate) fn maybe_load_style_css(&mut self, node_id: RawNodeId) {
        self.note_style_text_changed(node_id);
    }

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
        self.tree.viewport = crate::layout::Viewport { width, height };
        let device = crate::dom_impl::build_device(width, height, &self.device_params);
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
            // A media flip can reorder the cascade layers with no sheet
            // change; this restyle covers the flip itself, and the next sheet
            // change compares against the order it left (review of #2699).
            self.refresh_author_layer_order();
            self.stylist.force_stylesheet_origins_dirty(affected);
            self.tree
                .note_full_restyle(crate::perf::FullRestyleReason::Viewport);
            for (node_id, _) in self.tree.nodes.iter() {
                self.tree.nodes[node_id].stylo_element_data.clear();
            }
            self.tree.invalidation.style_roots.clear(); // Force full tree walk
            crate::node::invalidate_sibling_marks();
            self.tree.invalidation.full_style_walk = true;
            self.tree.invalidation.styles_dirty = true;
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

    /// Fonts were registered: a stack's first available font may be another
    /// face now, so the `ex`/`ch`/`cap`/`ic` metrics measured so far are
    /// dropped (#2422, `crate::font_metrics`), and every element whose style
    /// Stylo flagged as resolved against font metrics — its own font's, or its
    /// parent's for a `font-size` in those units — is restyled with its
    /// subtree (which inherits a `font-size: 2ex` as pixels). A generated box
    /// is restyled through its element, whose pseudo pass cascades it. Nothing
    /// to do when no metrics were measured, which is every document that uses
    /// none of these units.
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

    /// Parse a CSS string into an author-origin Stylo stylesheet.
    fn parse_author_stylesheet(&mut self, css: &str) -> style::stylesheets::DocumentStyleSheet {
        use style::media_queries::MediaList;
        use style::stylesheets::{AllowImportRules, DocumentStyleSheet, Origin, Stylesheet};

        let url_data = crate::layout::BLANK_URL_DATA.clone();

        let media = ServoArc::new(self.tree.guard.wrap(MediaList::empty()));
        let source = css;
        let css = self.author_sheet_text(source);
        let stylesheet = Stylesheet::from_str(
            &css,
            url_data,
            Origin::Author,
            media,
            self.tree.guard.clone(),
            None, // stylesheet_loader
            None, // error_reporter
            QuirksMode::NoQuirks,
            AllowImportRules::Yes,
        );

        let sheet = DocumentStyleSheet(ServoArc::new(stylesheet));
        self.note_sheet_layers(&sheet);
        if crate::reduced_motion::mentions(source) {
            self.motion_sheets.push((sheet.clone(), source.to_string()));
        }
        sheet
    }

    /// An author sheet's source as Stylo is handed it: `-webkit-box` and its
    /// properties ride the cascade as declarations Stylo keeps (#1703), and
    /// `prefers-reduced-motion` is answered for this document (#2209).
    fn author_sheet_text<'a>(&self, css: &'a str) -> std::borrow::Cow<'a, str> {
        use std::borrow::Cow;
        match crate::webkit_box::rewrite(css, false) {
            Cow::Borrowed(css) => crate::reduced_motion::rewrite(css, self.reduced_motion),
            Cow::Owned(css) => {
                Cow::Owned(crate::reduced_motion::rewrite(&css, self.reduced_motion).into_owned())
            }
        }
    }

    /// Drop the re-parse entries of sheets no longer in the document (#2209):
    /// a replaced theme sheet, a `<style>` whose text changed or that left.
    /// Each entry holds its sheet strongly, with its source, so without this
    /// every `set_theme_css` (whose default CSS names the feature) and every
    /// change of such a `<style>`'s text kept one more sheet alive.
    pub(crate) fn forget_dead_motion_sheets(&mut self) {
        if self.motion_sheets.is_empty() {
            return;
        }
        let theme = &self.theme_stylesheet;
        let author = &self.author_stylesheets;
        let elements = &self.style_element_sheets;
        self.motion_sheets.retain(|(sheet, _)| {
            let is = |l: &style::stylesheets::DocumentStyleSheet| ServoArc::ptr_eq(&l.0, &sheet.0);
            theme.iter().any(is)
                || author.iter().any(is)
                || elements.iter().filter_map(|e| e.sheet.as_ref()).any(is)
        });
    }

    /// The reduced-motion preference this document answers
    /// `@media (prefers-reduced-motion)` with (#2209).
    pub fn prefers_reduced_motion(&self) -> bool {
        self.reduced_motion
    }

    /// Answer `@media (prefers-reduced-motion)` with `reduce` from now on
    /// (#2209). Stylo's servo build has no such media feature, so the answer
    /// is written into each sheet that names it (`crate::reduced_motion`):
    /// a change re-parses those sheets and restyles the document, as a
    /// device-pixel-ratio change does. A no-op when nothing changes, and
    /// cheap when no sheet names the feature.
    pub fn set_prefers_reduced_motion(&mut self, reduce: bool) {
        use style::stylesheets::{AllowImportRules, Origin, StylesheetContents};
        if reduce == self.reduced_motion {
            return;
        }
        self.reduced_motion = reduce;

        self.forget_dead_motion_sheets();
        if self.motion_sheets.is_empty() {
            return;
        }

        let sheets = std::mem::take(&mut self.motion_sheets);
        for (sheet, source) in &sheets {
            let css = self.author_sheet_text(source);
            let contents = StylesheetContents::from_str(
                &css,
                crate::layout::BLANK_URL_DATA.clone(),
                Origin::Author,
                &self.tree.guard,
                None,
                None,
                QuirksMode::NoQuirks,
                AllowImportRules::Yes,
                None,
            );
            {
                let mut guard = self.tree.guard.write();
                *sheet.0.contents.write_with(&mut guard) = contents;
            }
            self.note_sheet_layers(sheet);
        }
        self.motion_sheets = sheets;

        // The rules changed under the Stylist: rebuild its author data and
        // restyle everything, as a media-feature change on the device does.
        self.stylist
            .force_stylesheet_origins_dirty(Origin::Author.into());
        self.sheet_invalidations_pending = true;
        self.refresh_author_layer_order();
        self.recompute_bare_focus_rules();
        self.tree
            .note_full_restyle(crate::perf::FullRestyleReason::Stylesheet);
        for (node_id, _) in self.tree.nodes.iter() {
            self.tree.nodes[node_id].stylo_element_data.clear();
        }
        self.tree.invalidation.style_roots.clear();
        crate::node::invalidate_sibling_marks();
        self.tree.invalidation.full_style_walk = true;
        self.tree.invalidation.styles_dirty = true;
        self.tree.invalidation.layout_dirty = true;
    }

    /// Load CSS into Stylo's stylesheet system.
    ///
    /// Parses the CSS string and adds it to the Stylist for CSS cascade. It
    /// cascades after everything loaded before it, matching document source
    /// order, and before every `<style>` element's sheet (those are body
    /// sheets; these are the web's `<head>` ones).
    ///
    /// The Stylist records which elements the new rules can reach; the next
    /// `resolve_styles` restyles those (#884). Forcing the origin dirty
    /// instead, as this used to, threw that set away and marked nothing.
    pub fn load_stylo_css(&mut self, css: &str) {
        let doc_stylesheet = self.parse_author_stylesheet(css);

        let before = self.first_style_element_sheet();
        let guard = self.tree.guard.read();
        match before {
            Some(before) => {
                self.stylist
                    .insert_stylesheet_before(doc_stylesheet.clone(), before, &guard);
            }
            None => self
                .stylist
                .append_stylesheet(doc_stylesheet.clone(), &guard),
        }
        drop(guard);

        // Track app author sheets in insertion order so the theme sheet can be
        // re-inserted ahead of them (see `set_theme_css`).
        self.author_stylesheets.push(doc_stylesheet);

        self.sheet_invalidations_pending = true;
        self.tree.invalidation.styles_dirty = true;

        self.recompute_bare_focus_rules();
    }

    /// Recompute [`Self::has_bare_focus_rules`] over the theme sheet and every
    /// app author sheet. See the field's doc for why bare (unanchored) focus
    /// selectors defeat the `focus_sensitive` invalidation scheme: stylo's
    /// `SelectorMap` puts them in a bucket that is only consulted while the
    /// element already has focus state, so matching never reaches them on an
    /// unfocused node. (The UA sheet is not scanned — it carries no focus
    /// rules.)
    fn recompute_bare_focus_rules(&mut self) {
        let sheets: Vec<style::stylesheets::DocumentStyleSheet> = self
            .theme_stylesheet
            .iter()
            .chain(self.author_stylesheets.iter())
            .chain(
                self.style_element_sheets
                    .iter()
                    .filter_map(|e| e.sheet.as_ref()),
            )
            .cloned()
            .collect();
        let guard = self.tree.guard.read();
        let found = sheets.iter().any(|sheet| {
            let contents = sheet.0.contents.read_with(&guard);
            Self::rules_have_bare_focus(contents.rules(&guard), &guard)
        });
        drop(guard);
        self.has_bare_focus_rules = found;
    }

    /// Whether any style rule in `rules` has a selector whose rightmost
    /// compound contains a focus pseudo-class and no tag/class/id/attribute
    /// anchor — the shape stylo buckets into the state-gated
    /// `rare_pseudo_classes` map. Recurses into every rule that holds rules
    /// (`@media`, `@supports`, `@layer` blocks, `@container`, nested style
    /// rules): a theme sheet in a cascade layer
    /// (`ComponentStyles::Layered`, #2208) holds its `:focus-visible` ring
    /// inside `@layer rinch-theme { … }`, which a scan of only `@media` and
    /// `@supports` missed, so the ring never painted on desktop.
    fn rules_have_bare_focus(
        rules: &[style::stylesheets::CssRule],
        guard: &style::shared_lock::SharedRwLockReadGuard,
    ) -> bool {
        use style::stylesheets::CssRule;
        rules.iter().any(|rule| {
            let own = match rule {
                CssRule::Style(locked) => locked
                    .read_with(guard)
                    .selectors
                    .slice()
                    .iter()
                    .any(Self::selector_is_bare_focus),
                _ => false,
            };
            own || Self::rules_have_bare_focus(rule.children(guard), guard)
        })
    }

    /// Whether a selector's rightmost compound contains a focus pseudo-class
    /// (`:focus`, `:focus-visible`, `:focus-within` — directly or inside
    /// `:not()`/`:is()`/`:where()`) without any tag/class/id/attribute/`:root`
    /// anchor. Over-matching here is safe (it only costs an extra invalidation
    /// on focus change); under-matching re-introduces the never-restyled ring.
    fn selector_is_bare_focus(
        selector: &selectors::parser::Selector<style::selector_parser::SelectorImpl>,
    ) -> bool {
        use selectors::parser::Component;
        use style::selector_parser::NonTSPseudoClass;

        fn component_has_focus(c: &Component<style::selector_parser::SelectorImpl>) -> bool {
            match c {
                Component::NonTSPseudoClass(pc) => matches!(
                    pc,
                    NonTSPseudoClass::Focus
                        | NonTSPseudoClass::FocusVisible
                        | NonTSPseudoClass::FocusWithin
                ),
                Component::Negation(list) | Component::Is(list) | Component::Where(list) => list
                    .slice()
                    .iter()
                    .any(|s| s.iter().any(component_has_focus)),
                _ => false,
            }
        }

        let mut anchored = false;
        let mut has_focus = false;
        // `iter()` walks the rightmost compound only (stops at the first
        // combinator), which is exactly the compound stylo buckets by.
        for component in selector.iter() {
            match component {
                Component::LocalName(_)
                | Component::ID(_)
                | Component::Class(_)
                | Component::AttributeInNoNamespaceExists { .. }
                | Component::AttributeInNoNamespace { .. }
                | Component::AttributeOther(_)
                | Component::Root => anchored = true,
                other => {
                    if component_has_focus(other) {
                        has_focus = true;
                    }
                }
            }
        }
        has_focus && !anchored
    }

    /// Install (or replace) the theme stylesheet.
    ///
    /// The theme sheet occupies a stable slot *before* every app stylesheet, so
    /// app CSS always cascades over it. This mirrors rinch-web, where the theme
    /// lives in a single `<style data-rinch-theme>` in `<head>` that is updated
    /// in place — its document position never changes.
    ///
    /// Appending a regenerated theme sheet instead would move it *after* the
    /// app's `<style>` rules, letting theme `:root` custom properties silently
    /// win over an app's `:root` overrides of the same variable.
    pub fn set_theme_css(&mut self, css: &str) {
        let new_sheet = self.parse_author_stylesheet(css);

        let guard = self.tree.guard.read();

        // Drop the previous theme sheet, if any.
        if let Some(old) = self.theme_stylesheet.take() {
            self.stylist.remove_stylesheet(old, &guard);
        }

        // Re-insert ahead of the first app sheet so app CSS keeps overriding the
        // theme. With no app sheets yet, appending puts it first anyway.
        let first_app = self
            .author_stylesheets
            .first()
            .cloned()
            .or_else(|| self.first_style_element_sheet());
        match first_app {
            Some(first_app) => {
                self.stylist
                    .insert_stylesheet_before(new_sheet.clone(), first_app, &guard);
            }
            None => {
                self.stylist.append_stylesheet(new_sheet.clone(), &guard);
            }
        }
        drop(guard);

        self.theme_stylesheet = Some(new_sheet);
        self.forget_dead_motion_sheets();

        // The old sheet's and the new sheet's rules are both invalidations
        // (#884): replacing the theme restyles what either can reach, with no
        // `recompute_all_styles_full` needed.
        self.sheet_invalidations_pending = true;
        self.tree.invalidation.styles_dirty = true;

        self.recompute_bare_focus_rules();
    }

    /// Get the default display type for a node based on its tag.
    pub(crate) fn default_display_for_node(&self, node_id: RawNodeId) -> layout::DefaultDisplay {
        if self.tree.nodes[node_id].display_mode.is_inline_level() {
            layout::DefaultDisplay::Inline
        } else {
            layout::DefaultDisplay::Block
        }
    }

    /// Update theme CSS variables without duplicating non-`:root` rules.
    ///
    /// The next `resolve_styles` applies the new sheet by itself (#884). The
    /// shell still follows it with `recompute_all_styles_full()`, which
    /// re-cascades with transitions off so a theme switch lands instantly.
    ///
    /// Replaces the theme sheet in its stable pre-app slot; see [`Self::set_theme_css`].
    pub fn update_theme_variables(&mut self, css: &str) {
        self.set_theme_css(css);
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
        let controls: Vec<RawNodeId> = self
            .tree
            .nodes
            .iter()
            .filter(|(_, n)| crate::form_control::is_value_control(n))
            .map(|(id, _)| id)
            .collect();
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
        // above. `sync_text_contexts`/`sync_dirty_text_contexts` only refresh
        // that context's *fields* (unchanged here — the font-family string
        // did not move); neither invalidates Taffy's cached size, so the
        // leaf's own Taffy node needs marking directly.
        let text_leaves: Vec<taffy::NodeId> = self
            .tree
            .nodes
            .iter()
            .filter_map(|(_, n)| match n.kind {
                NodeKind::Text(_) => n.taffy_id,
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

    /// Recompute taffy styles for all element nodes, clearing cached style props
    /// so that CSS variables are re-resolved. Use this after `update_theme_variables()`.
    pub fn recompute_all_styles_full(&mut self) {
        self.tree
            .note_full_restyle(crate::perf::FullRestyleReason::Theme);
        // Clear cached Stylo element data so styles are recomputed.
        //
        // The text layouts are **not** cleared here (issue #913). Every
        // element is re-cascaded below, and `apply_stylo_styles_to_taffy`
        // compares each one's old and new typography
        // (`ComputedStyle::same_text_layout_inputs`, colour included — it is
        // baked into the glyphs' brush) and drops the layout of the IFC it
        // feeds only when that moved: the #654 staleness gate, the same one a
        // targeted restyle relies on. The comparison reads
        // `Node::computed_style`, which this loop leaves alone, so it still
        // sees the style the old layout was built from. Clearing them all made
        // a dark-mode toggle that changes one variable no text reads re-shape
        // every paragraph in the window. Generated `::before`/`::after`
        // content that is minted or freed still invalidates its root
        // regardless, in the cascade; a box that still generates is kept.
        let node_ids: Vec<RawNodeId> = self.tree.nodes.iter().map(|(id, _)| id).collect();
        for &nid in &node_ids {
            // A generated box keeps its pseudo style: its originator's cascade
            // replaces it, and finds the box by it (#1023).
            if !self.tree.nodes[nid].is_generated_box() {
                self.tree.nodes[nid].stylo_element_data.clear();
            }
        }
        // Disable transitions during full restyle — theme changes should apply
        // instantly. Without this, elements with `transition: color` would start
        // animating from old values, baking stale colors into Parley text layouts.
        let transitions_were_enabled = self.tree.animations.transitions_enabled;
        self.tree.animations.transitions_enabled = false;
        self.tree.animations.active_transitions.clear();
        // `active_animations` is deliberately **not** cleared (issue #762).
        // Measured in Chrome 150.0.7871.100, replacing a `<style>` element's
        // text under a running `animation: … 10s linear infinite`: the
        // animation keeps running and `currentTime` does not move, so long as
        // its declaration still names a live `@keyframes` rule; it is cancelled
        // when the declaration or the rule goes away. The re-cascade below
        // reproduces all three — `animation::start_animations` matches an
        // existing animation by name and keeps its `start_time_ms`, drops one
        // whose declaration the new sheet no longer carries, and (through the
        // refresh described below) drops one whose rule it no longer carries.
        //
        // Clearing here was the second half of #762: with the animation block
        // gated on the flag this function had just forced off, nothing
        // re-registered them, so a single theme change stopped every `Loader`,
        // `Skeleton` and `Progress` stripe in the app permanently. Restarting
        // them instead of preserving them would be wrong in the smaller way —
        // every spinner in the window would jump back to 0° on a dark-mode
        // toggle.
        //
        // What the re-cascade keeps is the **clock**, and only the clock: as on
        // every cascade of an animated node (#766, #780, #781),
        // `start_animations` looks the rule up again (dropping the animation if
        // the new sheet no longer defines it — Chrome cancels it), re-extracts
        // the stops when the rule or their base-style inputs changed, and takes
        // the new `animation-duration` / `animation-delay`. Chrome 153,
        // measured under a seeked `currentTime`: a redefined `@keyframes` body
        // plays at once on the kept clock, a 10s → 20s duration keeps
        // `currentTime` and halves the progress, and an `em` stop follows the
        // new font-size.
        //
        // That also repairs what #747's restart walk does on this pass. The
        // walk runs on a shown panel's cascade, before its descendants', and
        // mints their entries from their pre-restyle `computed_style`; each
        // descendant's own cascade comes after it here — every node is
        // re-cascaded — and re-extracts the stops.
        // Clear roots to force full tree walk
        self.tree.invalidation.style_roots.clear();
        crate::node::invalidate_sibling_marks();
        self.tree.invalidation.full_style_walk = true;
        // Resolve styles using Stylo
        self.tree.invalidation.styles_dirty = true;
        self.resolve_styles();
        self.apply_stylo_styles_to_taffy();
        self.tree.animations.transitions_enabled = transitions_were_enabled;
        // Run the whole-document IFC setup pass: the new sheet can change any
        // element's `display` or `position`, which moves the formatting
        // structure. That pass re-shapes only the roots whose content
        // signature moved; a root whose typography moved was dropped by the
        // cascade above. Also set layout_dirty so resolve_layout doesn't
        // early-return before reaching the ifc_dirty branch.
        self.tree
            .request_full_ifc(crate::ifc_scope::IfcFullReason::Theme);
        self.tree.invalidation.layout_dirty = true;
    }

    /// Recompute styles recursively for a node and all its descendants.
    /// This is needed when a node is inserted into a new parent, as ancestor-based
    /// CSS selectors (like `.parent .child`) need to be re-evaluated with the new ancestor chain.
    /// Recompute Stylo styles for a node and all its descendants, then apply
    /// to Taffy. Called after bulk DOM operations to batch style resolution
    /// into a single pass.
    pub fn recompute_node_styles_recursive(&mut self, node_id: RawNodeId) {
        if !self.tree.nodes[node_id].is_element() {
            return;
        }

        // Invalidate cached Stylo data for this node and its descendants
        fn invalidate_recursive(tree: &mut NodeTree, node_id: RawNodeId) {
            tree.nodes[node_id].stylo_element_data.clear();
            let children = tree.nodes[node_id].children.clone();
            for &child_id in &children {
                invalidate_recursive(tree, child_id);
            }
        }
        invalidate_recursive(&mut self.tree, node_id);

        // Resolve styles using Stylo. Only the inserted subtree is cascaded on
        // the spot; whatever else is pending — above all the siblings an
        // insertion marks for a structural selector (`note_child_list_changed`)
        // — waits for the next `resolve_styles`, once per frame, as in a
        // browser. Resolving everything pending here made every insertion
        // re-cascade every marked sibling: building a 1000-row list under
        // `li:last-of-type` one row at a time was 36s instead of 57ms.
        self.tree.invalidation.styles_dirty = true;
        if !self.resolve_inserted_subtree(node_id) {
            self.tree.invalidation.style_roots.push(node_id);
            self.resolve_styles();
        }
        self.apply_stylo_styles_to_taffy();
        self.push_dirty_flags(
            node_id,
            DirtyFlags::STYLE | DirtyFlags::LAYOUT | DirtyFlags::PAINT,
        );
    }

    /// Where in `parent_id`'s **Taffy** child list a DOM child that now sits at
    /// DOM index `dom_index` belongs.
    ///
    /// This used to count preceding DOM siblings that merely *have* a
    /// `taffy_id`, which rests on a premise that is false three separate ways
    /// (#477): *a node's Taffy child list ≡ its DOM children that have a
    /// `taffy_id`, in DOM order*.
    ///
    /// 1. **The IFC detach.** `mark_inline_descendants` removes every inline
    ///    child of an IFC root from the root's Taffy list — and every
    ///    `display: none` child (#487) — but leaves their `taffy_id` set. An
    ///    all-inline container has DOM children with `taffy_id`s and an
    ///    **empty** Taffy list, so the old count overshot and Taffy refused the
    ///    insert outright.
    /// 2. **`display: contents` flattening.** `sync_display_contents` splices a
    ///    wrapper's grandchildren into the parent's list in the wrapper's own
    ///    place, so **one** DOM sibling contributes **zero or N** slots. The
    ///    old count was wrong in *both* directions here, and in the "N" one it
    ///    stayed in range — a silently misplaced box, not a refused insert, so
    ///    clamping alone would not have caught it.
    /// 3. **The #466 measure leaf.** A Taffy child of an IFC root with no DOM
    ///    identity at all, deliberately at index 0. Any DOM-derived count is
    ///    off by one against such a parent.
    ///
    /// So ask the truth instead. Walk the preceding DOM siblings backwards;
    /// the first one that has **anything attached** decides — the answer is one
    /// past the last slot that sibling occupies. A sibling's occupancy is its
    /// *contribution* ([`Self::collect_taffy_contribution`]), not its own id,
    /// because a spliced wrapper's slots are its descendants'. This is correct
    /// under all three gap sources without enumerating them: a detached sibling
    /// is simply absent from the list, a wrapper answers with its real ids, and
    /// the measure leaf — matching no DOM node's contribution — is skipped
    /// rather than miscounted.
    ///
    /// The result is **always in range**: it is either `0` or `pos + 1` for a
    /// `pos` that indexes the live list. Callers clamp anyway
    /// ([`RinchDocument::attach_taffy_child_at`]) so that the property is local
    /// rather than remote.
    ///
    /// One imprecision is deliberate, and it is about the measure leaf. When no
    /// preceding sibling is attached the answer is `0`, which puts the new box
    /// *ahead* of a leaf sitting in slot 0. The leaf stands in for inline
    /// content scattered through DOM order, so no single slot for it is right;
    /// the IFC canonicalization rebuilds the whole list leaf-first on the next
    /// `ifc_dirty` pass regardless (`ifc.rs`), and every mutation entry point
    /// sets that flag. Ordering against the leaf is therefore transient in a
    /// way that attachment is not.
    ///
    /// The **nearest** attached preceding sibling decides, not the furthest —
    /// i.e. this stops at the first hit rather than taking the maximum over
    /// every preceding sibling. The two agree whenever the Taffy list is in
    /// (flattened) DOM order, which every rebuild pass puts it in. They differ
    /// only on a list already out of order, where the maximum would land after
    /// *all* preceding siblings and this can land between two of them —
    /// neither is right, and the next rebuild overwrites both. Taking the
    /// maximum would cost a full scan of the preceding siblings on every
    /// insert, including the common append-to-a-long-list, so the cheap rule
    /// wins a choice between two guesses.
    pub(crate) fn compute_taffy_child_index(
        &self,
        parent_id: RawNodeId,
        dom_index: usize,
    ) -> usize {
        let Some(parent_taffy) = self.tree.nodes[parent_id].taffy_id else {
            return 0;
        };
        let Ok(attached) = self.tree.taffy.children(parent_taffy) else {
            return 0;
        };
        // An empty list has exactly one valid index, and this is the common
        // case — every all-inline IFC root is here after the detach pass.
        if attached.is_empty() {
            return 0;
        }
        let children = &self.tree.nodes[parent_id].children;
        let mut contribution: Vec<taffy::NodeId> = Vec::new();
        for i in (0..dom_index.min(children.len())).rev() {
            contribution.clear();
            Self::collect_taffy_contribution(&self.tree.nodes, children[i], &mut contribution);
            // The *last* slot this sibling occupies. `max` rather than "the
            // position of the last contributed id" is **defensive, not
            // demonstrated**: the contribution is collected in DOM pre-order,
            // so the two agree unless the parent's attached list is itself out
            // of contribution order, and every rebuild pass writes flattened
            // DOM order. Swapping this for `.last()` survives the suite. Kept
            // because it costs nothing and is right under a list this function
            // did not produce.
            let last = contribution
                .iter()
                .filter_map(|id| attached.iter().position(|a| a == id))
                .max();
            if let Some(pos) = last {
                return pos + 1;
            }
        }
        0
    }

    /// Apply Stylo computed styles to Taffy layout nodes.
    ///
    /// This reads from each element's `stylo_element_data` and sets the corresponding
    /// Taffy style. It also updates our `ComputedStyle` for paint operations.
    ///
    /// When transitions are enabled, property changes are intercepted and animated
    /// instead of applied immediately.
    ///
    /// PERFORMANCE: Only processes nodes in `style_dirty_nodes` (set by resolve_styles).
    pub fn apply_stylo_styles_to_taffy(&mut self) {
        use crate::transition::{
            AnimatableValue, TransitionProperty, TransitionSpec, apply_value_to_style,
            cancel_unmatched_transitions, diff_animatable, propagate_inherited_visibility,
            start_transitions,
        };

        // Take the dirty nodes list - only these need Taffy sync
        let dirty_node_ids = std::mem::take(&mut self.tree.invalidation.style_dirty_nodes);

        // If no dirty nodes, nothing to do
        if dirty_node_ids.is_empty() {
            return;
        }
        let t_style = web_time::Instant::now();
        let style_dirty_count = dirty_node_ids.len();
        let taffy_style_changed_count = std::cell::Cell::new(0u32);

        // Get current time for transition start timestamps
        let current_time_ms = self.animation_now_ms();

        // Nodes whose `display` was `none` when this cascade started. See the
        // push site below and [`Self::is_rendered_for_transition`] (#703).
        let mut was_hidden: Vec<RawNodeId> = Vec::new();
        // Absolute descendants of a node that stopped or started being their
        // containing block; re-synced after this pass.
        let mut resync_absolutes: Vec<RawNodeId> = Vec::new();
        // Cells of a node whose display crossed `inline`, which decides
        // whether each is an anonymous inline-table
        // (`table_layout::wrap_cell_in_inline_table`); cascaded again after
        // this pass.
        let mut resync_cells: Vec<RawNodeId> = Vec::new();
        // Nodes that ran, started or lost a `visibility` transition on this
        // pass: each hands its value down to the descendants that inherit it
        // once the loop is done (#759). Empty unless one is involved.
        let mut visibility_roots: Vec<RawNodeId> = Vec::new();

        for node_id in dirty_node_ids {
            // Skip root and html nodes - their Taffy styles are manually set
            if node_id == self.tree.root_id || node_id == self.tree.html_id {
                continue;
            }

            let node = match self.tree.nodes.get(node_id) {
                Some(n) => n,
                None => continue,
            };

            if !node.is_element() {
                continue;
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
            if matches!(
                node.tag(),
                Some("style" | "script" | "head" | "meta" | "link" | "title")
            ) {
                let taffy_id = node.taffy_id;
                if node.computed_style.display != crate::computed_style::DisplayValue::None {
                    self.tree.nodes[node_id].computed_style.make_mut().display =
                        crate::computed_style::DisplayValue::None;
                    if let Some(t) = taffy_id
                        && let Ok(old) = self.tree.taffy.style(t)
                        && old.display != taffy::Display::None
                    {
                        let mut st = old.clone();
                        st.display = taffy::Display::None;
                        let _ = self.tree.taffy.set_style(t, st);
                        self.tree.invalidation.layout_dirty = true;
                    }
                }
                continue;
            }

            // Get Taffy node ID
            let taffy_id = match node.taffy_id {
                Some(id) => id,
                None => continue,
            };

            // Get computed values from Stylo
            let stylo_data = node.stylo_element_data.borrow();
            let primary = match stylo_data.as_ref().and_then(|d| d.styles.get_primary()) {
                Some(cv) => cv.clone(),
                None => continue,
            };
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

            // Convert Stylo ComputedValues to our ComputedStyle
            let mut new_style = ComputedStyle::from_stylo(&computed_values);
            // `display: -webkit-box`, `-webkit-box-orient` and
            // `-webkit-line-clamp`, from the element's own declarations
            // (#1703).
            if crate::webkit_box::may_declare(&computed_values) {
                let guard = self.tree.guard.read();
                let parent = node
                    .parent
                    .and_then(|p| self.tree.nodes.get(p))
                    .map(|p| &*p.computed_style);
                crate::webkit_box::apply(&computed_values, &guard, parent, &mut new_style);
                // A clamp whose lines are in its block children is resolved
                // after the lines are built (`resolve_block_line_clamps`).
                if new_style.line_clamp.is_some()
                    && !self.tree.blocks.line_clamp_roots.contains(&node_id)
                {
                    self.tree.blocks.line_clamp_roots.push(node_id);
                }
            }

            // A text-paint value a `var()` left invalid is the parent's
            // (#2820). Only a parent painting its text otherwise than
            // plainly can give it anything.
            if crate::webkit_box::text_paint_seen()
                && let Some(parent) = node
                    .parent
                    .and_then(|p| self.tree.nodes.get(p))
                    .map(|p| &p.computed_style)
                    .filter(|p| !p.text_paint.is_plain())
            {
                let guard = self.tree.guard.read();
                new_style.inherit_invalid_text_paint(&computed_values, &guard, parent);
            }

            // `hyphens`, `word-break` and `text-indent` values a `var()` left
            // invalid are the parent's (#2870).
            if crate::webkit_box::var_rewrite_seen()
                && let Some(parent) = node
                    .parent
                    .and_then(|p| self.tree.nodes.get(p))
                    .map(|p| &p.computed_style)
            {
                let guard = self.tree.guard.read();
                new_style.inherit_invalid_text(&computed_values, &guard, parent);
            }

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
                textarea_overflow(&mut new_style);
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
                    &new_style,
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
            crate::table_layout::wrap_cell_in_inline_table(&self.tree, node_id, &mut new_style);

            // The style this node is assigned when it was cascaded with its
            // samples: the animated one, with the same adjustments.
            let mut animated_style = animated_values.map(|v| {
                let mut a = ComputedStyle::from_stylo(&v);
                if is_textarea {
                    textarea_overflow(&mut a);
                }
                crate::table_layout::wrap_cell_in_inline_table(&self.tree, node_id, &mut a);
                a
            });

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
            let assigned = animated_style.as_ref().unwrap_or(&new_style);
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
                        let mut probe =
                            ComputedStyle::clone(&self.tree.nodes[node_id].computed_style);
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
                    && !old.same_relative_insets(&new_style)
            };

            self.tree.note_background_image(&new_style);

            // Extract transition specs from Stylo
            let transition_specs = TransitionSpec::extract_from_stylo(&computed_values);
            self.tree.nodes[node_id].transition_specs = transition_specs;

            // An inheriting node that declares its own `visibility` transition
            // takes its parent's **animated** visibility as its after-change
            // value, not the one Stylo computed from the parent's after-change
            // style (#759; review of #991, F1). Without this, such a node
            // (`transition: all`, as `Checkbox` and `Radio` declare) diffed
            // Stylo's `hidden` against its `visible` on the very pass a drawer
            // started closing and began its own hide at t = 0 — vanishing
            // mid-slide while the drawer was still on screen.
            //
            // Only such a node: for every other inheriting node the value
            // before the transition logic matters to nothing, and the hand-down
            // after this loop overwrites it with the same answer. Reading every
            // descendant's rule chain here on a close pass cost `drawer_toggle`
            // +0.8% instructions for no effect (round-2 review of #991).
            // The value is read from the nearest ancestor that is not itself
            // inheriting it (`animated_inherited_visibility`), not from the
            // parent: a parent that declares no visibility transition has not
            // been handed the held value yet on this pass.
            if !self.tree.animations.active_transitions.is_empty()
                && crate::transition::find_matching_spec(
                    &self.tree.nodes[node_id].transition_specs,
                    TransitionProperty::Visibility,
                )
                .is_some()
                && crate::transition::visibility_is_inherited(&self.tree, node_id)
                && let Some(held) =
                    crate::transition::animated_inherited_visibility(&self.tree, node_id)
                && held != new_style.visibility
            {
                new_style.visibility = held;
            }
            if let Some(a) = animated_style.as_mut() {
                a.visibility = new_style.visibility;
            }

            // css-transitions-1 §3 item 3 (#693): a running transition whose
            // property the new specs no longer match is cancelled — before the
            // gate below, which a node that stopped declaring any `transition`
            // at all does not pass. A node touching a `visibility` transition
            // either way is recorded for the inheritance hand-down after the
            // loop (#759). Both skipped outright while nothing runs anywhere.
            if !self.tree.animations.active_transitions.is_empty() {
                let had_visibility = self
                    .tree
                    .animations
                    .active_transitions
                    .get(&node_id)
                    .is_some_and(|m| m.contains_key(&TransitionProperty::Visibility));
                cancel_unmatched_transitions(
                    &mut self.tree.animations.active_transitions,
                    node_id,
                    &self.tree.nodes[node_id].transition_specs,
                );
                if had_visibility {
                    visibility_roots.push(node_id);
                    // css-transitions-1 §3 item 4.1, for the one discrete
                    // property: a running `visibility` transition whose current
                    // value already equals the after-change value is cancelled
                    // when that value is not its end value. `diff_animatable`
                    // sees no change there — the node reads the animated
                    // `visible` and the reopened style says `visible` — so the
                    // transition logic below never reaches the retarget that
                    // would cancel it, and it ran on to `hidden` in a reopened
                    // overlay (round-2 review of #991, F2: a `Checkbox`
                    // reopened during its own hide; a two-way `transition:
                    // visibility` root reopened mid-close). A continuous
                    // property can meet the same condition only by landing on
                    // the exact value, which the retarget arm handles.
                    let current = self.tree.nodes[node_id].computed_style.visibility;
                    if let Some(map) = self.tree.animations.active_transitions.get_mut(&node_id)
                        && let Some(t) = map.get(&TransitionProperty::Visibility)
                        && current == new_style.visibility
                        && !t
                            .to
                            .same_computed_value(&AnimatableValue::Visibility(new_style.visibility))
                    {
                        map.remove(&TransitionProperty::Visibility);
                        if map.is_empty() {
                            self.tree.animations.active_transitions.remove(&node_id);
                        }
                    }
                }
            }

            // --- Transition logic ---
            let specs = &self.tree.nodes[node_id].transition_specs;
            let node_has_been_styled = self.tree.nodes[node_id].has_been_styled
                && !self.tree.nodes[node_id].styled_unrendered;
            // The style the node is assigned, shared with any node whose style
            // is equal once it is final (`style_sharing`).
            let assigned_style = if self.tree.animations.transitions_enabled
                && node_has_been_styled
                && !specs.is_empty()
            {
                let old_style = &self.tree.nodes[node_id].computed_style;
                let mut diffs = diff_animatable(old_style, &new_style);

                // The restyle a finished no-fill animation asked for (#783):
                // `old_style` still holds its last sample, but the
                // before-change style css-transitions-1 compares against is
                // updated to the current time, when the animation has no
                // effect. So the way back to the cascaded value is not a
                // change, and starts no transition.
                //
                // Known gap (review of #2000, F3): a *real* change of the same
                // property in the same frame as the end — a class moving
                // `width` 10px → 20px on the tick that finishes a `width`
                // animation — is dropped with it, so it starts no transition
                // and the box jumps to 20px. css-transitions-1 would start
                // 10px → 20px from the previous cascaded value, and that value
                // is not kept anywhere: `old_style` holds the last sample and
                // Stylo's previous style is already replaced.
                // `finished_animation_no_fill_783_tests::
                // an_end_and_a_real_change_in_one_frame_start_no_transition`
                // pins it.
                if self.tree.animations.ended_animations.contains(&node_id)
                    && let Some(anims) = self.tree.animations.finished_animations.get(&node_id)
                {
                    diffs.retain(|d| !anims.iter().any(|a| a.animates(d.property)));
                }

                // css-transitions-1 §3 computes the before- and after-change
                // styles with running animations applied, so a property a
                // CSS animation drives shows no change and starts no
                // transition (#2059). Chrome lists only the `CSSAnimation`.
                // "Drives" means has an effect now: running, paused or
                // filling. One still in its delay with no backwards fill has
                // none, and the transition starts (Chrome 157).
                if let Some(anims) = self.tree.animations.active_animations.get(&node_id) {
                    let driving: Vec<&crate::animation::ActiveAnimation> = anims
                        .iter()
                        .filter(|a| {
                            matches!(
                                a.values_at(current_time_ms),
                                crate::animation::AnimationResult::Values(_)
                            )
                        })
                        .collect();
                    diffs.retain(|d| !driving.iter().any(|a| a.animates(d.property)));
                }

                // css-transitions-1 §3 defines the before-change style only for
                // an element that is **being rendered**, so no transition
                // starts for one that is not — and a `display: none` element,
                // or any descendant of one, is not (issue #703). The answer is
                // not in this node's own `ComputedStyle`: `display` does not
                // inherit, so a box under a hidden wrapper computes
                // `display: block` and says nothing about it. Hence the walk,
                // placed **here** rather than beside `has_been_styled` above:
                // it is the last thing asked before a transition is started, so
                // a node that declares no `transition`, or whose cascade found
                // no animatable change, never pays for it.
                if !diffs.is_empty()
                    && Self::is_rendered_for_transition(
                        &self.tree,
                        node_id,
                        old_display,
                        new_style.display,
                        &was_hidden,
                    )
                {
                    // Clone specs for borrow-checker (specs borrows from tree.nodes)
                    let specs_clone: Vec<TransitionSpec> = specs.clone();

                    let transitions_map = self
                        .tree
                        .animations
                        .active_transitions
                        .entry(node_id)
                        .or_default();

                    let transitioning =
                        start_transitions(transitions_map, &specs_clone, &diffs, current_time_ms);
                    // A change that started nothing leaves no entry: an empty
                    // map would read as a running transition to the frame clock
                    // (`active_transitions.is_empty()`), and keep it turning.
                    if transitions_map.is_empty() {
                        self.tree.animations.active_transitions.remove(&node_id);
                    }
                    if transitioning.contains(&TransitionProperty::Visibility) {
                        visibility_roots.push(node_id);
                    }

                    // Apply new_style to computed_style, but for transitioning
                    // properties, keep the current interpolated value
                    let mut assigned = animated_style.take().unwrap_or_else(|| new_style.clone());

                    // Overwrite transitioning properties with their current interpolated values
                    for prop in &transitioning {
                        if let Some(trans_map) =
                            self.tree.animations.active_transitions.get(&node_id)
                            && let Some(transition) = trans_map.get(prop)
                            && let Some(value) = transition.value_at(current_time_ms)
                        {
                            apply_value_to_style(&mut assigned, *prop, &value);
                        }
                    }
                    assigned
                } else {
                    // No animatable diffs, or nothing rendered to animate —
                    // apply directly. This is the branch that makes a change
                    // made while hidden *land*: the hidden element takes the
                    // new value outright, so it is already there when it is
                    // shown, which is what a browser does.
                    animated_style.take().unwrap_or_else(|| new_style.clone())
                }
            } else {
                // No transitions — apply directly (current behavior)
                animated_style.take().unwrap_or_else(|| new_style.clone())
            };
            self.assign_shared_style(node_id, assigned_style);

            // Lets the read-back skip `html_align_dx` in documents that
            // never use the attribute (`OutOfFlowState::html_align_seen`).
            if self.tree.nodes[node_id].computed_style.html_align.is_some() {
                self.tree.out_of_flow.html_align_seen = true;
            }
            self.note_table_host(node_id);
            self.note_cell_height(node_id, old_table_part, old_height);

            // An inline element that casts a `text-shadow` other than its
            // parent's makes its IFC's runs cast more than one list (#1048);
            // until one does, paint skips looking for them.
            if !self.tree.paint_features.inline_text_shadows {
                self.note_inline_text_shadow(node_id);
            }
            // An inline element with an outline turns on paint's walk for
            // the outlines round inline fragments (#2973).
            if !self.tree.paint_features.inline_outlines {
                let cs = &self.tree.nodes[node_id].computed_style;
                if cs.display == crate::computed_style::DisplayValue::Inline
                    && crate::ifc::has_outline(cs)
                {
                    self.tree.paint_features.inline_outlines = true;
                }
            }
            // A filter that moves pixels anywhere turns on damage's walk for
            // the blur reach of a dirty node's ancestors (#2719).
            if self.tree.nodes[node_id].computed_style.has_raster_filter() {
                self.tree.paint_features.raster_filters = true;
            }
            // A `backdrop-filter` that changes something turns on paint's
            // backdrop-root stack and damage's growth for it (#2719).
            if self.tree.nodes[node_id]
                .computed_style
                .has_backdrop_effect()
            {
                self.tree.paint_features.backdrop_filters = true;
                if !self.tree.damage.backdrop_nodes.contains(&node_id) {
                    self.tree.damage.backdrop_nodes.push(node_id);
                }
            }
            // `font-synthesis-weight: none` anywhere turns on paint's per-run
            // look-up of it (#2296).
            if !self.tree.nodes[node_id]
                .computed_style
                .font_synthesis_weight
            {
                self.tree.paint_features.font_synthesis_weight_off = true;
            }
            // A text fill, stroke or `background-clip: text` anywhere turns
            // on paint's per-run look-up of them (#2719).
            {
                let cs = &self.tree.nodes[node_id].computed_style;
                if !cs.text_paint.is_plain() || !cs.background_clip_text.is_empty() {
                    self.tree.paint_features.text_paint_effects = true;
                }
            }

            // --- Animation logic ---
            //
            // Whether a sample this cascade writes can change how the node's
            // text is measured. The staleness checks above compare against the
            // style **before** the animation block writes its sample, so an
            // animated typography value never takes part in them; this is the
            // other half, acted on beside them below. Once per cascade and
            // never per tick: a paused sample is constant and the tick does not
            // re-measure it (#763), so without this a class that adds a paused
            // `font-size` animation leaves the text measured in the old font.
            let mut animated_text_measure = false;

            // Extract animation specs from Stylo
            let animation_specs =
                crate::animation::AnimationSpec::extract_from_stylo(&computed_values);
            self.tree.nodes[node_id].animation_specs = animation_specs;

            // **Not gated on `transitions_enabled`** (issue #762). That flag
            // arms transitions, and a transition needs a *before-change style*
            // — which the first cascade of a node does not have, so the first
            // layout runs with it off and nothing animates into existence. A
            // `@keyframes` animation has no such premise: it does not
            // interpolate from a previous style, it plays its own, and a
            // browser runs one on the very first frame the element exists.
            // Asking one `if` for both meant an animation present in the first
            // frame never started at all — a `Loader` that is the first thing
            // on screen stayed still until some later event happened to
            // re-cascade it, and an embedded `RinchContext` at a fixed size,
            // where no such event ever comes, kept a dead spinner for good.
            {
                // css-animations-1 §3: an element that is **not being
                // rendered** has no animation effect, so a `display: none`
                // element — or anything inside one — runs nothing (issue
                // #747). Asked here, where the answer can change an outcome,
                // and only for a node that either declares an `animation` or
                // has one running: a node with neither never walks its
                // ancestor chain. See [`Self::animation_is_rendered`].
                let has_active = self
                    .tree
                    .animations
                    .active_animations
                    .contains_key(&node_id)
                    || self
                        .tree
                        .animations
                        .finished_animations
                        .contains_key(&node_id);
                if !self.tree.nodes[node_id].animation_specs.is_empty() || has_active {
                    if Self::animation_is_rendered(&self.tree, node_id, new_style.display) {
                        let anim_specs = self.tree.nodes[node_id].animation_specs.clone();
                        // The cascaded style, not `computed_style`: that one
                        // holds a running transition's sample, and an
                        // animation's implicit stop is the underlying value,
                        // below transitions in the cascade (#2059).
                        let base_style = &new_style;
                        let guard = self.tree.guard.read();

                        // Extract active_animations temporarily to avoid borrow conflict
                        let mut active_animations =
                            std::mem::take(&mut self.tree.animations.active_animations);
                        let mut finished_animations =
                            std::mem::take(&mut self.tree.animations.finished_animations);
                        crate::animation::start_animations(
                            &mut active_animations,
                            &mut finished_animations,
                            node_id,
                            &anim_specs,
                            base_style,
                            &self.stylist,
                            &guard,
                            &self.tree,
                            current_time_ms,
                        );
                        self.tree.animations.active_animations = active_animations;
                        self.tree.animations.finished_animations = finished_animations;
                        drop(guard);

                        // Apply current animation values on top of computed_style.
                        // A finished animation without a fill is not in this
                        // map (it writes nothing), so it does not count as one
                        // that changes the text measure either (review of
                        // #2000, F2: a finished `font-size` one-shot made every
                        // later restyle of its node re-measure and lay out).
                        if let Some(animations) =
                            self.tree.animations.active_animations.get(&node_id)
                        {
                            animated_text_measure =
                                animations.iter().any(|a| a.changes_text_measure());
                            for anim in animations {
                                if let crate::animation::AnimationResult::Values(values) =
                                    anim.values_at(current_time_ms)
                                {
                                    for (prop, value) in &values {
                                        apply_value_to_style(
                                            self.tree.nodes[node_id].computed_style.make_mut(),
                                            *prop,
                                            value,
                                        );
                                    }
                                }
                            }
                        }
                    } else {
                        // Not rendered: nothing starts, and anything this node
                        // was already running stops. The subtree walk below
                        // catches descendants whose own cascade does not run.
                        self.tree.animations.active_animations.remove(&node_id);
                        self.tree.animations.finished_animations.remove(&node_id);
                    }
                }
            }

            // A transition or animation this pass started, or ended, on a
            // `color` / `font-size`: the cascade above did not see it, so the
            // node goes round once more (`resolve_layout`, #777, #787).
            if (!self.tree.animations.active_transitions.is_empty()
                || !self.tree.animations.active_animations.is_empty()
                || self.tree.nodes[node_id].base_style.is_some())
                && self.animated_cascade_stale(node_id, current_time_ms)
            {
                self.tree.animations.animated_recascade.push(node_id);
            }

            // An element that **stops** being rendered has its transitions
            // cancelled, and so does everything under it (css-transitions-1 §3,
            // issue #703) — and its animations with them (css-animations-1 §3,
            // issue #747). It has to descend: a descendant's own cascade need
            // not run at all when an ancestor is hidden — nothing about the
            // descendant's own style changed — so this cannot be a per-node
            // check in the gate above. Each half is guarded on its own map
            // being non-empty, which is the usual state, so an app with nothing
            // running pays nothing for either walk.
            if !matches!(old_display, crate::computed_style::DisplayValue::None)
                && matches!(new_style.display, crate::computed_style::DisplayValue::None)
            {
                if !self.tree.animations.active_transitions.is_empty() {
                    self.cancel_transitions_in_subtree(node_id);
                }
                if !self.tree.animations.active_animations.is_empty()
                    || !self.tree.animations.finished_animations.is_empty()
                {
                    self.cancel_animations_in_subtree(node_id);
                }
            }

            // Reset scroll offset when an element transitions from display:none
            // to visible. This prevents stale scroll positions from a previous
            // display cycle (e.g., a menu flyout that was scrolled while the
            // window was small, then the window grows and the flyout reopens).
            if matches!(old_display, crate::computed_style::DisplayValue::None)
                && !matches!(new_style.display, crate::computed_style::DisplayValue::None)
            {
                self.tree.nodes[node_id].scroll_offset = (0.0, 0.0);
                self.tree.nodes[node_id].scroll_remainder = (0.0, 0.0);

                // …and a subtree that starts being rendered again gets its
                // animations back, from t=0 (issue #747). This node's own were
                // restarted by the block above — the walk is for its
                // descendants, whose cascade this pass need not run at all: an
                // inline `display` write invalidates only the node it was
                // written to (`invalidate_inline_style`), so a panel un-hidden
                // that way re-cascades the panel and nothing under it. Without
                // this the drop above would be one-way and a `Loader` shown
                // again would simply never spin. See
                // [`Self::restart_animations_in_subtree`].
                //
                // Not gated on `transitions_enabled`, for the reason the
                // animation block above is not (issue #762). The flag is off for
                // every cascade before the first layout completes, and a panel
                // shown on one of those passes by an inline write would drop its
                // descendants' animations on the way out and never start them
                // again.
                if Self::ancestors_are_rendered(&self.tree, node_id, &[]) {
                    self.restart_animations_in_subtree(node_id, current_time_ms);
                }
            }

            // Mark node as styled so future changes can trigger transitions —
            // once it has been rendered (`Node::styled_unrendered`).
            if !self.tree.nodes[node_id].has_been_styled {
                self.tree.nodes[node_id].styled_unrendered = true;
                self.tree.invalidation.styled_unrendered.push(node_id);
            }
            self.tree.nodes[node_id].has_been_styled = true;

            // An out-of-flow box that was inline-level keeps its static
            // position in its line, a block-level one below it (#634) — and
            // which it was is no Taffy value: `position` blockified both to
            // the same box. The read-back places it; ask for one.
            {
                let node = &self.tree.nodes[node_id];
                if (was_inline_level != node.computed_style.inline_level_before_blockify
                    || old_position != node.computed_style.position)
                    && node.is_out_of_flow()
                {
                    self.tree.invalidation.layout_dirty = true;
                }
            }

            {
                // A restyle wrote the cascade's values back over what the
                // table's last rebuild left there, and any part's style can
                // move the table. The `vertical-align` padding went with it,
                // while the children keep their offset (`kids_shift`): the
                // cell is aligned again at the end of this layout even when
                // nothing reads it back — a colour change runs no compute,
                // and left its content at the top of the cell (#2144).
                let node = &mut self.tree.nodes[node_id];
                if let Some(c) = node.table_cell.as_mut() {
                    c.base = None;
                    c.shift = 0.0;
                    self.tree.blocks.cells_to_align.push(node_id);
                }
                // The same for a cell in an anonymous inline-table's place (#2514).
                if let Some(c) = node.anon_cell.as_mut() {
                    c.shift = 0.0;
                    self.tree.blocks.cells_to_align.push(node_id);
                }
                if self.tree.nodes[node_id].computed_style.float.is_floated() {
                    self.note_float(node_id);
                }
                let new = &self.tree.nodes[node_id].computed_style;
                if new.table_part != crate::computed_style::values::TablePart::None
                    || old_table_part != new.table_part
                {
                    let from = if new.table_part == crate::computed_style::values::TablePart::Table
                    {
                        Some(node_id)
                    } else {
                        self.tree.nodes[node_id].parent
                    };
                    if let Some(table) = from.and_then(|p| Self::table_of(&self.tree, p))
                        && self.tree.blocks.tables_owed.last() != Some(&table)
                    {
                        self.tree.blocks.tables_owed.push(table);
                    }
                }
            }

            // Drop the Parley layout the old typography was baked into, and
            // every measurement taken from it (#654, #661, #678) —
            // `invalidate_text_measure_for_node` is the one place that knows
            // what those are. Its first step, `invalidate_ifc_for_node`, is the
            // one place that knows which node actually *holds* the layout: this
            // node when it is the IFC root, its `ifc_root` when it is an
            // inline inside one, and an ancestor walk for anything else.
            //
            // **It marks Taffy twice, and both marks are load-bearing on
            // different shapes** — measured, because the obvious attribution is
            // wrong. The plain `taffy.mark_dirty(root)` is what re-measures an
            // atomic inline that shrink-wraps to its text
            // (`a_moved_inline_block_is_remeasured_in_its_new_font`); deleting
            // it alone kills that fixture and nothing else. The extra
            // `mark_ifc_measure_dirty` reaches the #466 measure leaf, which a
            // mark on the root does not, and matters only for an IFC root that
            // *has* one — a root with an out-of-flow child — on a pass that
            // recomputes Taffy without rebuilding the IFC structure, since a
            // structural pass mints the leaf fresh and dirty anyway. Deleting
            // it alone leaves every other test in the crate green and kills
            // `an_ifc_root_with_a_measure_leaf_is_remeasured_in_its_new_font`.
            //
            // Gated on a real change. **The gate is not backed by a
            // measurement**, and the honest reason it is here is mechanical
            // rather than empirical: invalidating unconditionally would re-shape
            // every restyled node's text whether or not any typography changed,
            // and a scalar comparison in place of a guaranteed invalidation
            // cannot be the slower of the two. An earlier revision of #654
            // claimed a 2-9x gap on a 500-row keyed reversal. That was measured
            // without interleaving the variants, on a host running at four times
            // its core count, and it is withdrawn: neither this PR's reviewer
            // nor a re-run with the binaries built once and alternated could
            // reproduce it. `tests/restyle_invalidation_bench.rs` is that
            // harness, `#[ignore]`d, so the next person measures rather than
            // inherits a number. Both variants are correct, so nothing
            // behavioural can tell them apart — `the_staleness_gate_lists_what_
            // an_inline_layout_is_built_from` is the only pin on the predicate's
            // contents.
            if text_layout_stale || animated_text_measure {
                self.invalidate_text_layout_for_node(
                    node_id,
                    measured_size_stale || animated_text_measure,
                );
            }
            if relative_insets_moved && !text_layout_stale {
                // The IFC holding the span's lines; one that holds none yet
                // builds them anyway.
                match self.tree.nodes[node_id].ifc_root {
                    // A split inline's offset also moves the boxes inside it
                    // (#2408), which their read-back places: a compute.
                    _ if self.tree.nodes[node_id].is_split_inline() => {
                        self.invalidate_text_layout_for_node(node_id, false);
                        self.tree.invalidation.layout_dirty = true;
                    }
                    Some(root)
                        if self
                            .tree
                            .nodes
                            .get_live(root)
                            .is_some_and(|r| r.text_layout.is_some()) =>
                    {
                        self.tree.invalidation.relative_offset_roots.insert(root);
                    }
                    _ => self.invalidate_text_layout_for_node(node_id, false),
                }
            }

            // A typography change that re-wraps the text has to re-run Taffy,
            // or the box keeps the size it was measured at in the old font
            // (issue #678). `font-family`, `font-weight`, `font-style`,
            // `line-height` (as a number), `letter-spacing`, `word-spacing`,
            // `text-transform`, `white-space` and `overflow-wrap` are not Taffy
            // properties, so the comparison further down never fires for them
            // and `layout_dirty` stayed false: `resolve_layout` took its
            // text-only branch, rebuilt the Parley layout in the new font and
            // returned without a compute, leaving a block that should have gone
            // 40 → 80 tall at 40.
            //
            // **`font-size` is on that list too, and that is not obvious.** It
            // reaches the Taffy style only through a value that *uses* it — an
            // `em` length, a `line-height` multiplier baked to px — so a box
            // sized in `px` around text sized in `px` changes no Taffy field at
            // all. The measured-inputs predicate is what catches it, and it is
            // why #661's `font-size: 16px → 32px` repro froze before this line
            // as well as after it.
            //
            // Narrower than `text_layout_stale` on purpose: a `:hover { color }`
            // must still take the cheap path, which is what the early return in
            // `resolve_layout` exists for.
            if measured_size_stale || animated_text_measure {
                self.tree.invalidation.layout_dirty = true;
            }

            // Sync display_mode from computed style (always from new_style target)
            let display_mode = match new_style.display {
                // A replaced element or form control is an atomic inline even
                // at `display: inline` (#1089) — see
                // `node::is_atomic_at_display_inline`.
                crate::computed_style::DisplayValue::Inline
                    if self.tree.nodes[node_id]
                        .tag()
                        .is_some_and(crate::node::is_atomic_at_display_inline) =>
                {
                    DisplayMode::InlineBlock
                }
                crate::computed_style::DisplayValue::Inline => DisplayMode::Inline,
                // A control or replaced element has no inner display of its
                // own (#1288): `replaced::ignores_inner_display`.
                crate::computed_style::DisplayValue::Flex
                | crate::computed_style::DisplayValue::Grid
                    if crate::replaced::ignores_inner_display(&self.tree.nodes[node_id]) =>
                {
                    DisplayMode::Block
                }
                crate::computed_style::DisplayValue::InlineFlex
                | crate::computed_style::DisplayValue::InlineGrid
                    if crate::replaced::ignores_inner_display(&self.tree.nodes[node_id]) =>
                {
                    DisplayMode::InlineBlock
                }
                crate::computed_style::DisplayValue::InlineBlock => DisplayMode::InlineBlock,
                crate::computed_style::DisplayValue::InlineFlex => DisplayMode::InlineFlex,
                crate::computed_style::DisplayValue::Block => DisplayMode::Block,
                // A block-outside `list-item` is a block box (#725); the
                // marker is drawn by `resolve_list_marker`, not by anything
                // keyed on `DisplayMode`.
                crate::computed_style::DisplayValue::ListItem => DisplayMode::Block,
                crate::computed_style::DisplayValue::Flex => DisplayMode::Flex,
                crate::computed_style::DisplayValue::Grid => DisplayMode::Block,
                crate::computed_style::DisplayValue::InlineGrid => DisplayMode::InlineGrid,
                crate::computed_style::DisplayValue::None => DisplayMode::Block,
                crate::computed_style::DisplayValue::Contents => DisplayMode::Block,
            };
            let old_display_mode =
                std::mem::replace(&mut self.tree.nodes[node_id].display_mode, display_mode);

            // **Any** change of [`DisplayMode`] re-runs the IFC pass, because
            // that enum is exactly "how the inline formatting machinery
            // classifies this box" — and the Taffy comparison below cannot be
            // trusted to notice one, for exactly the reason the `contents`
            // crossing below it cannot (#597).
            // `DisplayValue::to_taffy` is not injective: `inline`, `block` and
            // — since #592 — `inline-block` all map to `taffy::Display::Block`,
            // `flex`, `inline-flex` and `contents` all map to
            // `taffy::Display::Flex`, and `grid` and `inline-grid` both map to
            // `taffy::Display::Grid` (#607). So `inline-block → flex` — a bare
            // `<button>` handed `display: flex` by a reactive `style:` closure,
            // which is #597's own repro — compared **equal** on every Taffy
            // field and never re-ran the IFC pass at all: the button stayed
            // detached, kept its inline-block box, and kept a stale `ifc_root`
            // that made `taffy_tree_violations`' invariant `C` exempt it.
            //
            // This used to ask only whether [`DisplayMode::is_inline_level`]
            // **crossed**, which was enough while every same-side pair differed
            // in its Taffy display. #592 broke that: `inline-block` maps to
            // `taffy::Display::Block` now, so `inline ↔ inline-block` is
            // inline-level on both sides *and* equal on every Taffy field —
            // two passes' worth of work skipped on a crossing that changes
            // whether the element is split (#513) and whether it is an IFC root
            // of its own. Measured, both directions: `inline → inline-block`
            // left the element with the split's parentless Taffy node and no
            // `ifc_root` (`C orphan`), and `inline-block → inline` left its
            // block child held by a node that is itself detached
            // (`D detached`). Both are clean under the declared twin, which is
            // what says the fault was the trigger and not the passes.
            //
            // Asking about the mode rather than re-spelling a predicate keeps
            // this and the marking pass on one authority — `Node::is_inline`
            // reads the same enum — and makes a mode added later trigger by
            // default rather than by remembering to widen a `matches!`.
            if old_display_mode != display_mode {
                self.tree
                    .seed_ifc(node_id, crate::ifc_scope::IfcSeed::Subtree);
                self.tree.invalidation.layout_dirty = true;
            }

            // Whether an absolute descendant resolves against the initial
            // containing block is decided by the ancestors' `position` and
            // `transform` (`out_of_flow::out_of_flow_kind`), and such a box
            // has the viewport baked into its Taffy style. A node that starts
            // or stops being a containing block therefore owes its absolute
            // descendants a Taffy re-sync — which no cascade of theirs will
            // provide now that a restyle no longer re-cascades the subtree.
            //
            // Asked **after** `display_mode` is synced just above: whether a
            // `transform` applies depends on it (a non-atomic inline is not
            // transformable, #1080), so an `inline ↔ inline-block` flip under
            // a standing transform changes the answer with no style field of
            // the transform moving.
            if was_abs_containing_block
                != self.tree.nodes[node_id].establishes_abs_containing_block()
            {
                self.collect_absolute_descendants(node_id, &mut resync_absolutes);
            }
            // A fixed box's containing block is the nearest ancestor with a
            // `transform` (or `contain: paint`, …), else the viewport (#1372).
            // Its own answer is taken here, where its ancestors already carry
            // this pass's styles (the cascade goes parents first); a node that
            // starts or stops being such an ancestor re-answers for every
            // fixed box under it, which no cascade of theirs will.
            crate::out_of_flow::sync_fixed_containment(&mut self.tree, node_id);
            if was_fixed_containing_block
                != self.tree.nodes[node_id].establishes_fixed_containing_block()
            {
                self.resync_fixed_descendants(node_id, &mut resync_absolutes);
            }
            {
                use crate::computed_style::DisplayValue::Inline;
                let display = self.tree.nodes[node_id].computed_style.display;
                if was_styled && (old_display == Inline) != (display == Inline) {
                    crate::table_layout::inline_table_cells_under(
                        &self.tree,
                        node_id,
                        &mut resync_cells,
                    );
                }
            }

            // A node crossing into or out of `display: contents` changes the
            // *tree* — `sync_display_contents` must splice or heal — which the
            // Taffy-style comparison below cannot be trusted to notice (#520):
            // `Contents` maps to `taffy::Display::Flex`, so `flex → contents`
            // compares equal, and a spliced wrapper's Taffy style was stamped
            // `Display::None` by the sync pass, so `contents → none` compares
            // equal on the display field. Set the flags on the computed-display
            // crossing itself, independent of that comparison.
            if (old_display == crate::computed_style::DisplayValue::Contents)
                != (new_style.display == crate::computed_style::DisplayValue::Contents)
            {
                self.tree
                    .seed_ifc(node_id, crate::ifc_scope::IfcSeed::Subtree);
                self.tree.invalidation.layout_dirty = true;
            }

            // Convert to Taffy style (from current computed_style which may have transition values)
            let mut taffy_style = self.taffy_style_from_computed(node_id);

            // HTML element must fill the viewport and clip horizontal overflow
            // (mirrors browser behavior where the viewport constrains content width).
            if node_id == self.tree.html_id {
                if taffy_style.size.width == taffy::Dimension::auto() {
                    taffy_style.size.width = taffy::Dimension::percent(1.0);
                }
                if taffy_style.size.height == taffy::Dimension::auto() {
                    taffy_style.size.height = taffy::Dimension::percent(1.0);
                }
                if taffy_style.overflow.x == taffy::Overflow::Visible {
                    taffy_style.overflow.x = taffy::Overflow::Clip;
                }
            }

            // Body node needs flex_grow: 1 and height: auto to fill the viewport
            if node_id == self.tree.body_id {
                crate::node::body_taffy_overrides(&mut taffy_style);
            }

            // An out-of-flow box whose containing block is not the Taffy parent
            // — `position: fixed` (the viewport), a `position: absolute` with
            // no positioned ancestor (the initial containing block, #204) or
            // one whose positioned ancestor is further up (#386, from that
            // ancestor's last laid-out size) — is sized here, before layout,
            // so its own children lay out inside the right box.
            crate::out_of_flow::bake_at_style_site(&mut self.tree, node_id, &mut taffy_style);

            // Collapsed block (virtualized contenteditable): override height
            // to the estimated value so Taffy doesn't need a measure callback.
            if let Some(est_h) = self.tree.nodes[node_id].estimated_height {
                taffy_style.size.height = taffy::Dimension::length(est_h);
            }

            // A spliced `display: contents` wrapper's Taffy style is not built
            // from its computed values: `sync_display_contents` owns it and
            // writes `Display::None`, while `to_taffy_style` maps `contents` to
            // `Display::Flex`. Comparing those two made every restyle of every
            // wrapper — `rsx!` emits one per reactive text and per
            // if/for/match/component site, and a hover invalidates a whole
            // subtree — look like a display change, set `ifc_dirty`, and
            // re-run the whole-document structural pass. Compare like with
            // like. A real crossing into or out of `contents` is caught by the
            // computed-display check above, not by this comparison.
            if self.tree.nodes[node_id].taffy_style_owned_by_contents_splice() {
                taffy_style = crate::node::display_contents_taffy_style();
            }

            // Only call set_style if the Taffy style actually changed.
            // This avoids marking the Taffy tree dirty for paint-only changes
            // (e.g. background-color on hover) which don't affect layout.
            //
            // A `Calc` layout value is stored resolved (`resolve_layout_calcs`)
            // but rebuilt here as its length part, so it is compared resolved
            // the same way (#767; see `taffy_style_for_compare`).
            let compared = self.taffy_style_for_compare(node_id, taffy_id, &taffy_style);
            if let Ok(old_taffy_style) = self.tree.taffy.style(taffy_id) {
                if old_taffy_style != compared.as_ref().unwrap_or(&taffy_style) {
                    // Only set ifc_dirty when display or position changes —
                    // that's what affects IFC structure. Display covers
                    // inline/block mixing, display:contents and display:none;
                    // position covers in-flow ↔ out-of-flow flips (Taffy's
                    // `position` is Absolute exactly for CSS absolute/fixed),
                    // which change whether a sibling run needs an anonymous
                    // box and whether this node's parent needs a measure leaf
                    // (#466) — a runtime `static → absolute` toggle would
                    // otherwise never re-run IFC setup and the leaf decision
                    // would go stale. Other layout changes (width, padding,
                    // margin) don't need IFC rebuild.
                    if old_taffy_style.display != taffy_style.display
                        || old_taffy_style.position != taffy_style.position
                    {
                        self.tree
                            .seed_ifc(node_id, crate::ifc_scope::IfcSeed::Subtree);
                    }
                    let _ = self.tree.taffy.set_style(taffy_id, taffy_style);
                    self.tree.invalidation.layout_dirty = true;
                    // A Taffy style change reaches this node's own box through
                    // the compute — unless an atomic inline sits between it and
                    // the compute root, which is every node inside one (#661).
                    self.mark_atomic_inline_dirty(node_id);
                    taffy_style_changed_count.set(taffy_style_changed_count.get() + 1);
                }
            } else {
                let _ = self.tree.taffy.set_style(taffy_id, taffy_style);
                self.tree.invalidation.layout_dirty = true;
                self.tree
                    .seed_ifc(node_id, crate::ifc_scope::IfcSeed::Subtree);
                taffy_style_changed_count.set(taffy_style_changed_count.get() + 1);
            }

            // A text-entry control's content height is its line height times
            // its rows (#297), and the line height is no Taffy property — so the
            // measure context is re-synced from the new computed style here,
            // and a change is a layout change of its own.
            if crate::form_control::sync_form_control_measure(
                &mut self.tree,
                &mut self.font_cx,
                &mut self.layout_cx,
                node_id,
            ) {
                self.tree.invalidation.layout_dirty = true;
                self.mark_atomic_inline_dirty(node_id);
            }
            // A canvas's natural size is its `width`/`height` attributes
            // (#1173), which reach no Taffy style either.
            if crate::replaced::sync_replaced_measure(&mut self.tree, node_id) {
                self.tree.invalidation.layout_dirty = true;
                self.mark_atomic_inline_dirty(node_id);
            }
            // An `<img>` with no picture: whether it is sized, its font and
            // `--rinch-img-placeholder` are all computed style (#2309).
            self.sync_img_placeholder(node_id);
        }
        // Children restyled on this pass carry their new table part now.
        self.resolve_tables();

        let perf = &self.tree.perf;
        perf.add(
            crate::perf::Counter::TaffyStyleSyncs,
            style_dirty_count as u64,
        );
        perf.add(
            crate::perf::Counter::TaffyStyleChanges,
            u64::from(taffy_style_changed_count.get()),
        );
        perf.add_elapsed(crate::perf::Counter::TimeStyleNs, t_style);

        // Hand every running `visibility` transition's value down to the
        // descendants that inherit it (#759). Not only from the nodes this pass
        // restyled: a descendant re-cascaded on its own is reset to Stylo's
        // after-change value, and its transitioning ancestor may not be dirty.
        // Outermost first, so a nested root hands down what the outer one gave
        // it. Nothing to do — and no walk — while no such transition runs.
        if !self.tree.animations.active_transitions.is_empty() {
            visibility_roots.extend(
                self.tree
                    .animations
                    .active_transitions
                    .iter()
                    .filter(|(_, m)| m.contains_key(&TransitionProperty::Visibility))
                    .map(|(id, _)| *id),
            );
        }
        if !visibility_roots.is_empty() {
            visibility_roots.sort_unstable();
            visibility_roots.dedup();
            let depth = |tree: &crate::node::NodeTree, mut id: RawNodeId| {
                let mut d = 0usize;
                while let Some(p) = tree.nodes.get(id).and_then(|n| n.parent) {
                    d += 1;
                    id = p;
                }
                d
            };
            visibility_roots.sort_by_cached_key(|&id| depth(&self.tree, id));
            for id in visibility_roots {
                propagate_inherited_visibility(&mut self.tree, id, current_time_ms);
            }
        }

        // The restyles the last tick asked for have run (#783).
        self.tree.animations.ended_animations.clear();

        if !resync_cells.is_empty() {
            self.tree.invalidation.layout_dirty = true;
            self.tree
                .invalidation
                .style_dirty_nodes
                .extend(resync_cells);
            self.apply_stylo_styles_to_taffy();
        }
        if !resync_absolutes.is_empty() {
            // Their containing block changed, so they move — whether or not
            // the re-sync below changes a Taffy style. A box whose size does
            // not depend on its containing block (`right: 5px; width: 40px`)
            // has the same style under either, and is placed by the layout
            // read-back alone (`out_of_flow::place_absolute`).
            self.tree.invalidation.layout_dirty = true;
            self.tree
                .invalidation
                .style_dirty_nodes
                .extend(resync_absolutes);
            self.apply_stylo_styles_to_taffy();
        }
    }

    /// Re-answer [`crate::node::Node::fixed_contained`] for every `position:
    /// fixed` element under `node_id` (not the node) whose containing block
    /// `node_id` can be — none below a nearer containing block of fixed boxes
    /// — and push every one of them to `out`, for a Taffy re-sync (#1372).
    /// All of them, not only those whose flag flipped: a box that stays
    /// contained has still changed containing block when `node_id` starts or
    /// stops being one between it and an outer one (`a > b > c > fixed`, `c`
    /// losing `contain: paint`: the box moves from `c` to `b`), and its size
    /// is baked from that block.
    pub(crate) fn resync_fixed_descendants(
        &mut self,
        node_id: RawNodeId,
        out: &mut Vec<RawNodeId>,
    ) {
        let mut stack: Vec<RawNodeId> = self.tree.nodes[node_id].children.clone();
        while let Some(c) = stack.pop() {
            let Some(child) = self.tree.nodes.get(c) else {
                continue;
            };
            let below = !child.establishes_fixed_containing_block();
            if child.computed_style.position == crate::computed_style::PositionValue::Fixed {
                crate::out_of_flow::sync_fixed_containment(&mut self.tree, c);
                out.push(c);
            }
            if below {
                stack.extend(self.tree.nodes[c].children.iter().copied());
            }
        }
    }

    /// Every `position: absolute` element under `node_id` (not the node).
    pub(crate) fn collect_absolute_descendants(
        &self,
        node_id: RawNodeId,
        out: &mut Vec<RawNodeId>,
    ) {
        for &c in &self.tree.nodes[node_id].children {
            let child = &self.tree.nodes[c];
            if matches!(
                child.computed_style.position,
                crate::computed_style::PositionValue::Absolute
            ) {
                out.push(c);
            }
            // A box below a nearer containing
            // block resolves against that one whatever `node_id` does.
            if child.establishes_abs_containing_block() {
                continue;
            }
            self.collect_absolute_descendants(c, out);
        }
    }

    /// Collapse `node_id` to a fixed `height` with no text layout, or
    /// (`None`) give it its own layout back: the verb block virtualization
    /// toggles a block with (`Node::estimated_height`). Answers whether
    /// anything changed.
    ///
    /// A collapse is not a style change, so it is applied to the node's Taffy
    /// style directly (`Self::rewrite_taffy_style`) rather than through a
    /// cascade of the node: a long document collapses thousands of blocks when
    /// it opens, and each used to be cascaded again for it. A block given its
    /// layout back is still cascaded (a handful a frame): its text laid out
    /// without one had no caret geometry (the #845 tests in `rinch`). Its IFC changes
    /// (the root measures to the estimate and paints nothing while collapsed;
    /// `estimated_height` is part of its content signature) and nothing
    /// structural anywhere else, so it seeds a **scoped** structural pass
    /// over itself (`crate::ifc_scope`), not the whole-document one.
    pub fn set_estimated_height(&mut self, node_id: RawNodeId, height: Option<f32>) -> bool {
        let Some(node) = self.tree.nodes.get_mut(node_id) else {
            return false;
        };
        if node.estimated_height == height {
            return false;
        }
        node.estimated_height = height;
        self.tree
            .seed_ifc(node_id, crate::ifc_scope::IfcSeed::Children);
        if height.is_none() {
            self.tree.ifc.dirty_ifc_text_roots.insert(node_id);
            self.tree.invalidation.style_dirty_nodes.push(node_id);
            self.tree.invalidation.styles_dirty = true;
        }
        self.rewrite_taffy_style(node_id);
        // Its text appears or goes where it stands, whether or not its box
        // moved.
        self.tree.damage.paint_dirty_nodes.push(node_id);
        self.tree.invalidation.layout_dirty = true;
        true
    }

    /// Write `node_id`'s Taffy style again from its computed values, as the
    /// cascade writes it (`apply_stylo_styles_to_taffy`): the body's
    /// overrides, an out-of-flow box's containing-block size
    /// (`bake_at_style_site`), a collapsed block's estimated height. A
    /// `display: contents` wrapper's style is `sync_display_contents`'s, and is
    /// left alone. For a site that changes what an already-cascaded box's
    /// style is built from (a table's placement, a cell's height).
    pub(crate) fn rewrite_taffy_style(&mut self, node_id: RawNodeId) {
        let Some(node) = self.tree.nodes.get_live(node_id) else {
            return;
        };
        let Some(t) = node.taffy_id else {
            return;
        };
        if !node.is_element()
            || node.computed_style.display == crate::computed_style::DisplayValue::Contents
        {
            return;
        }
        let mut style = self.taffy_style_from_computed(node_id);
        if node_id == self.tree.body_id {
            crate::node::body_taffy_overrides(&mut style);
        }
        crate::out_of_flow::bake_at_style_site(&mut self.tree, node_id, &mut style);
        if let Some(est_h) = self.tree.nodes[node_id].estimated_height {
            style.size.height = taffy::Dimension::length(est_h);
        }
        let _ = self.tree.taffy.set_style(t, style);
        self.tree.invalidation.layout_dirty = true;
    }

    /// The Taffy style `node_id`'s computed values produce — the one
    /// rebuild every site that re-syncs a node's Taffy style from
    /// `computed_style` starts from (the cascade's sync and both tick
    /// re-syncs). It carries what the computed values alone cannot: a table's
    /// part's place, from its table's last rebuild (`table_layout`).
    pub(crate) fn taffy_style_from_computed(&self, node_id: RawNodeId) -> taffy::Style {
        let dd = self.default_display_for_node(node_id);
        let mut style = self.tree.nodes[node_id].computed_style.to_taffy_style(dd);
        // `justify-self: left | right` and a baseline value are resolved
        // against the alignment container — the parent box — not the box
        // itself: its `direction` (#1995) and whether it is a block container
        // (#1985). A `display: contents` parent generates no box; the one
        // above it is the container.
        let own = &self.tree.nodes[node_id].computed_style;
        // An absolutely positioned box that was inline-level before
        // `position` blockified it keeps its place in the line: in a block
        // container neither its `justify-self` nor the container's
        // `justify-items` moves it (Chrome 157, `abs_end_span` and
        // `abs_items_end_span` in `justify_direction_1995_tests.rs`), where
        // a block-level one is aligned in the container's content box (#2541).
        let inline_level_abs = own.inline_level_before_blockify
            && matches!(
                own.position,
                crate::computed_style::PositionValue::Absolute
                    | crate::computed_style::PositionValue::Fixed
            );
        if own.justify_self.is_some() || inline_level_abs {
            let mut parent = self.tree.nodes[node_id].parent;
            while let Some(p) = parent {
                let n = &self.tree.nodes[p];
                if n.is_element()
                    && n.computed_style.display == crate::computed_style::DisplayValue::Contents
                {
                    parent = n.parent;
                } else {
                    break;
                }
            }
            if let Some(p) = parent {
                let cs = &self.tree.nodes[p].computed_style;
                let rtl = !crate::ifc::css_direction_is_ltr(&self.tree.nodes, p);
                let in_block = cs.display.to_taffy() == taffy::Display::Block;
                if inline_level_abs && in_block {
                    style.justify_self = Some(taffy::JustifySelf::START);
                } else if let Some(value) = self.tree.nodes[node_id].computed_style.justify_self {
                    style.justify_self = Some(value.to_taffy(rtl, in_block));
                }
            }
        }
        // A relative `display: inline` element is moved by its span in the
        // IFC's lines (`InlineRelativeSpan`, #2346), never by Taffy, which
        // lays out no box for it (an inline member is detached from Taffy).
        // Without its insets, a change of one sets no Taffy style and so no
        // compute (#2412).
        if self.tree.nodes[node_id].display_mode == DisplayMode::Inline {
            style.inset = taffy::Rect::auto();
        }
        // A block container does not stretch a replaced element to its width
        // (CSS 2.1 §10.3.4); Taffy's block layout reads this flag (#1173, and
        // #788 for an `<img>`).
        style.item_is_replaced =
            crate::replaced::is_unstretched_replaced(&self.tree.nodes[node_id]);
        // A grid keeps a replaced element at its natural size in its area:
        // its `normal` self-alignment is `start`, not `stretch` (css-align-3
        // §6.1; #1280, #2700). Not a text control's, which stretches, nor a
        // failed image's (`replaced::normal_aligns_as_start`). Re-derived by
        // `sync_img_placeholder` when a load lands.
        style.normal_aligns_as_start =
            crate::replaced::normal_aligns_as_start(&self.tree, &self.tree.nodes[node_id]);
        // A replaced element's `aspect-ratio` is weighed against its natural
        // ratio by its measure (`AspectRatioValue::used`, #1286): Taffy, which
        // knows no natural ratio, would apply `auto <ratio>`'s even where the
        // element has its own.
        if crate::replaced::measures_aspect_ratio(&self.tree.nodes[node_id]) {
            style.aspect_ratio = None;
        }
        // An image too small to draw its placeholder box in shows its alt text
        // inline at the text's size, its own size ignored, as Chrome does
        // (#2309, review of #2313). Re-derived by `sync_img_placeholder`.
        if crate::img_placeholder::ignores_size(&self.tree, &self.tree.nodes[node_id]) {
            style.size = taffy::Size::auto();
        }
        // Nor does an internal table box take one (css-sizing-4 §5.1): a
        // cell, a row, a row group (Chrome 155: a `table-cell` 100px wide
        // with `aspect-ratio: 2` is 100x0). A caption and the table do.
        if self.tree.nodes[node_id]
            .computed_style
            .table_part
            .is_internal()
        {
            style.aspect_ratio = None;
        }
        // A box between a `-webkit-line-clamp` and its last line ends with
        // that line (#2581).
        if let Some((border_box, content_box)) = self.tree.nodes[node_id].rare_layout().clamp_height
        {
            style.size.height = taffy::Dimension::length(
                if self.tree.nodes[node_id]
                    .computed_style
                    .box_sizing_border_box
                {
                    border_box
                } else {
                    content_box
                },
            );
        }
        self.apply_table_style(node_id, &mut style);
        self.unresolve_heights_in_auto_cell(node_id, &mut style);
        self.apply_marker_line_floor(node_id, &mut style);
        // An outside list marker is `position: static` for paint, clipping and
        // stacking (it paints in its item's flow, as a `::marker` does), and
        // out of flow for layout: Taffy lays it out as an absolute child of its
        // item, and `crate::list_marker` places it (#1356).
        if self.tree.nodes[node_id].outside_marker.is_some() {
            style.position = taffy::Position::Absolute;
            style.inset = taffy::Rect {
                left: taffy::LengthPercentageAuto::auto(),
                right: taffy::LengthPercentageAuto::auto(),
                top: taffy::LengthPercentageAuto::auto(),
                bottom: taffy::LengthPercentageAuto::auto(),
            };
        }
        style
    }

    /// An `<li>` whose outside marker found no line box is at least the
    /// marker's line high (`RareLayout::marker_line_floor`, #1356): a minimum
    /// content height, raised by the box's padding and border when it sizes
    /// its border box. An `auto` height only — Chrome keeps a declared one
    /// (`<li style="height: 5px">` is 5px with its marker overflowing) — and
    /// over a `min-height` that is a length or `auto`; a percentage one is
    /// left as it is.
    fn apply_marker_line_floor(&self, node_id: RawNodeId, style: &mut taffy::Style) {
        use crate::computed_style::DimensionValue;
        let node = &self.tree.nodes[node_id];
        let Some(floor) = node.rare_layout().marker_line_floor else {
            return;
        };
        // Only while the item still has its outside marker (generated as its
        // first child): an item restyled off `list-item` or to `inside` keeps
        // the field until a marker pass sees it again, and must not keep the
        // height.
        let has_marker = node
            .children
            .first()
            .and_then(|&c| self.tree.nodes.get_live(c))
            .is_some_and(|c| c.outside_marker.is_some());
        if !has_marker {
            return;
        }
        let cs = &node.computed_style;
        if !matches!(cs.height, DimensionValue::Auto) {
            return;
        }
        let declared = match cs.min_height {
            DimensionValue::Auto => 0.0,
            DimensionValue::Length(l) => l,
            _ => return,
        };
        let mut floor = floor;
        if cs.box_sizing_border_box {
            let px = |v: crate::computed_style::LengthPercentageValue| v.resolve(0.0);
            floor += px(cs.padding_top)
                + px(cs.padding_bottom)
                + px(cs.border_top_width)
                + px(cs.border_bottom_width);
        }
        style.min_size.height = taffy::LengthPercentageAuto::length(floor.max(declared));
    }

    /// A cell whose `height` became or stopped being a fixed length, or a box
    /// that became or stopped being a cell, changes how its children's
    /// percentage heights resolve
    /// ([`Self::unresolve_heights_in_auto_cell`]), and their Taffy styles were
    /// written from the cell it was: write them again. (A child cascaded on
    /// this same pass writes its own after this.)
    fn note_cell_height(
        &mut self,
        node_id: RawNodeId,
        old_part: crate::computed_style::TablePart,
        old_height: crate::computed_style::DimensionValue,
    ) {
        use crate::computed_style::{DimensionValue, TablePart};
        let cs = &self.tree.nodes[node_id].computed_style;
        let was_cell = old_part == TablePart::Cell;
        let is_cell = cs.table_part == TablePart::Cell;
        let fixed = |h: DimensionValue| matches!(h, DimensionValue::Length(_));
        if !(was_cell || is_cell) || (was_cell == is_cell && fixed(cs.height) == fixed(old_height))
        {
            return;
        }
        let children = self.tree.nodes[node_id].children.clone();
        for c in children {
            self.rewrite_taffy_style(c);
        }
    }

    /// A percentage `height`, `min-height` or `max-height` on a child of a
    /// table cell with no fixed `height` behaves as `auto` (a cell's own
    /// percentage height is not one rinch sizes it by; CSS 2.1
    /// §10.5: its containing block's height depends on its content), as in
    /// Chrome. Resolved against the cell's laid-out height instead, an
    /// email's `min-height: 100%` blocks were each as tall as their whole
    /// cell, and the cell did not grow to hold them: everything after the
    /// first was laid out below the table and never drawn (a phone layout
    /// whose cell content carries `min-height: 100%`).
    fn unresolve_heights_in_auto_cell(&self, node_id: RawNodeId, style: &mut taffy::Style) {
        use crate::computed_style::{DimensionValue, TablePart};
        let Some(parent) = self.tree.nodes[node_id]
            .parent
            .and_then(|p| self.tree.nodes.get(p))
        else {
            return;
        };
        if parent.computed_style.table_part != TablePart::Cell
            || matches!(parent.computed_style.height, DimensionValue::Length(_))
        {
            return;
        }
        let percent = |raw: taffy::CompactLength| raw.tag() == taffy::CompactLength::PERCENT_TAG;
        if percent(style.size.height.into_raw()) {
            style.size.height = taffy::Dimension::auto();
        }
        if percent(style.min_size.height.into_raw()) {
            style.min_size.height = taffy::LengthPercentageAuto::auto();
        }
        if percent(style.max_size.height.into_raw()) {
            style.max_size.height = taffy::LengthPercentageAuto::auto();
        }
    }

    /// Set [`PaintFeatures::inline_text_shadows`](crate::PaintFeatures::inline_text_shadows) if `node_id` — just cascaded — is
    /// an element whose text an IFC root draws (a non-atomic inline, or a
    /// `display: contents` wrapper) and it casts a `text-shadow` other than
    /// its parent's (#1048). A block, and every atomic inline, is an IFC root
    /// itself, or lends its list to the anonymous box that is one; its runs
    /// cast that root's list.
    pub(crate) fn note_inline_text_shadow(&mut self, node_id: RawNodeId) {
        let tree = &mut self.tree;
        let Some(node) = tree.nodes.get(node_id) else {
            return;
        };
        let style = &node.computed_style;
        if !matches!(
            style.display,
            crate::computed_style::DisplayValue::Inline
                | crate::computed_style::DisplayValue::Contents
        ) {
            return;
        }
        let parent = node
            .parent
            .and_then(|p| tree.nodes.get_live(p))
            .map_or(&[][..], |p| p.computed_style.text_shadow.as_slice());
        if style.text_shadow.as_slice() != parent {
            tree.paint_features.inline_text_shadows = true;
        }
        // …or a text stroke reaching further than its parent's (#2719): its
        // root's ink is then walked for its members' too.
        let parent_stroke = node
            .parent
            .and_then(|p| tree.nodes.get_live(p))
            .map_or(0.0, |p| {
                crate::paint::text_stroke_reach(&p.computed_style.text_paint)
            });
        if crate::paint::text_stroke_reach(&style.text_paint) > parent_stroke {
            tree.paint_features.inline_text_shadows = true;
        }
    }

    /// Whether a transition may be **started** on `node_id` by this cascade.
    ///
    /// css-transitions-1 §3 defines a before-change style only for an element
    /// that is *being rendered*, so an element that is not being rendered has
    /// none and no transition starts for it — and its before-change style, were
    /// one needed, would be its after-change style. A `display: none` element is
    /// not being rendered, and neither is anything inside one (issue #703).
    ///
    /// Four things are asked, and each answers a case the others do not:
    ///
    /// - `old_display` — the node's own display **before** this cascade. This is
    ///   the one that says "it was hidden, and is being shown now": a single
    ///   class write can un-hide a box and retarget it at once, and at that
    ///   cascade the new display already reads `block`.
    /// - `new_display` — its display **after**. An element that is about to stop
    ///   being rendered starts nothing either; the cancel in the caller then
    ///   takes away whatever was already running.
    /// - every ancestor's current `display`, because `display` does not inherit:
    ///   a box under a hidden wrapper computes `display: block` and its own
    ///   style says nothing about whether it is rendered. rinch caches no
    ///   rendered bit — `read_layout_results` learns this by recursion, in
    ///   `zero_subtree_layout` — so the chain is walked.
    /// - `was_hidden`, the nodes this cascade has already found hidden. The
    ///   cascade pushes parents before children, so an ancestor restyled on this
    ///   same pass is carrying its *new* display by the time a descendant is
    ///   reached; without this list an ancestor shown and a descendant
    ///   retargeted by one class write would look rendered-all-along.
    ///
    /// # Cost
    ///
    /// O(depth), and only at the one site where the answer can change an
    /// outcome: after `diff_animatable` has found an animatable difference on a
    /// node that declares a `transition`. A node with neither never walks.
    ///
    /// `was_hidden` is a linear `Vec::contains` per ancestor step, so the pass
    /// as a whole is O(transitioning dirty nodes x depth x hidden dirty nodes).
    /// That product is the one shape worth naming, since "almost always none"
    /// says nothing about what happens when it is not: measured at **depth 50
    /// with 2000 hidden nodes restyled in the same pass** — 54,027,000
    /// comparisons over 27,000 ancestor steps — 6.560ms against 6.549ms with the
    /// walk stubbed out, i.e. still inside the noise. A `HashSet` would trade
    /// that for an allocation on every cascade that hides anything, which is the
    /// common case; the `Vec` is the right shape until a profile says otherwise.
    ///
    /// Two notes for anyone re-measuring. The hidden nodes must come **first in
    /// document order**, or DFS leaves `was_hidden` empty while the visible
    /// boxes are processed and the scan is never exercised at all — the numbers
    /// then look flat for the wrong reason. And the comparison has to be against
    /// the walk *stubbed*, not against `main`: deleting the gate changes which
    /// transitions start, which changes the work downstream of it.
    ///
    /// The numbers above were taken before the walk had a second caller. It is
    /// [`Self::ancestors_are_rendered`] now, shared with
    /// [`Self::animation_is_rendered`] (#747), which has its own site and its
    /// own guard — a node that declares no `animation` and has none running
    /// never walks either — so this function's own cost is unchanged; what the
    /// *pass* costs is the sum of two independently guarded sets of nodes.
    fn is_rendered_for_transition(
        tree: &NodeTree,
        node_id: RawNodeId,
        old_display: crate::computed_style::DisplayValue,
        new_display: crate::computed_style::DisplayValue,
        was_hidden: &[RawNodeId],
    ) -> bool {
        use crate::computed_style::DisplayValue;
        if matches!(old_display, DisplayValue::None) || matches!(new_display, DisplayValue::None) {
            return false;
        }
        Self::ancestors_are_rendered(tree, node_id, was_hidden)
    }

    /// Whether every ancestor of `node_id` is being rendered — the walk half of
    /// [`Self::is_rendered_for_transition`], shared with the animation gate.
    ///
    /// `display` does not inherit, so this cannot be read off one field: a box
    /// under a hidden wrapper computes `display: block` and says nothing about
    /// it. The chain is read from `computed_style`, which for an ancestor
    /// already restyled on this pass holds its **new** display (the cascade
    /// pushes parents before children).
    ///
    /// `was_hidden` names the nodes this cascade found hidden **before** the
    /// change, and it is what makes the two callers different questions rather
    /// than one. A transition asks "was this being rendered *before* the
    /// change", so an ancestor un-hidden on this same pass must still count as
    /// hidden — pass the list. An animation asks "is this being rendered
    /// *now*", which the ancestors' post-cascade `display` answers on its own —
    /// pass `&[]`, or an ancestor that has just been shown would refuse the
    /// animation it is meant to be restarting.
    fn ancestors_are_rendered(
        tree: &NodeTree,
        node_id: RawNodeId,
        was_hidden: &[RawNodeId],
    ) -> bool {
        use crate::computed_style::DisplayValue;
        let mut current = tree.nodes.get(node_id).and_then(|n| n.parent);
        while let Some(id) = current {
            let Some(node) = tree.nodes.get_live(id) else {
                break;
            };
            if matches!(node.computed_style.display, DisplayValue::None) || was_hidden.contains(&id)
            {
                return false;
            }
            current = node.parent;
        }
        true
    }

    /// Whether `node_id` may run a `@keyframes` animation after this cascade.
    ///
    /// css-animations-1 §3: "the element is not being rendered" means no
    /// animation effect — the animation does not merely stop being *visible*,
    /// it stops existing, and showing the element again starts a new one from
    /// the beginning. That is `display: none` on the element itself or on any
    /// ancestor; `visibility: hidden` is **not** it (such a box is generated,
    /// laid out and rendered, merely invisible), and neither is a box scrolled
    /// or clipped out of view.
    ///
    /// The question is asked of the state **after** the cascade — "is it
    /// rendered now" — which is why there is no `old_display` parameter and no
    /// `was_hidden` list. That is the whole difference from
    /// [`Self::is_rendered_for_transition`], whose §3 clause is about the
    /// before-change style and therefore about the state *before*.
    fn animation_is_rendered(
        tree: &NodeTree,
        node_id: RawNodeId,
        new_display: crate::computed_style::DisplayValue,
    ) -> bool {
        if matches!(new_display, crate::computed_style::DisplayValue::None) {
            return false;
        }
        Self::ancestors_are_rendered(tree, node_id, &[])
    }

    /// Cancel every transition running on `node_id` or anything below it.
    ///
    /// Iterative, like [`RinchDocument::detach_subtree_styles`] — a deep subtree
    /// must not overflow the stack. Unlike that helper this clears **only**
    /// `active_transitions`: `has_been_styled` is left alone because
    /// [`Self::is_rendered_for_transition`] is what refuses a hidden node's
    /// transitions, and `active_animations` belongs to
    /// [`Self::cancel_animations_in_subtree`], because the two are dropped
    /// under different conditions — a transition is cancelled *and never restarted*,
    /// an animation is cancelled and started afresh when the element is
    /// rendered again.
    fn cancel_transitions_in_subtree(&mut self, node_id: RawNodeId) {
        let mut stack = vec![node_id];
        while let Some(id) = stack.pop() {
            self.tree.animations.active_transitions.remove(&id);
            if let Some(node) = self.tree.nodes.get(id) {
                stack.extend(node.children.iter().copied());
            }
        }
    }

    /// Drop every animation running on `node_id` or anything below it, because
    /// the subtree has stopped being rendered (issue #747).
    ///
    /// The whole subtree, unconditionally: everything under a `display: none`
    /// box is not being rendered either, whatever its own `display` computes to.
    ///
    /// Dropping rather than parking is what the spec asks for — a hidden
    /// element has no animation effect at all, and is shown again with a *new*
    /// animation from t=0 — and it is also the only thing the desktop shell can
    /// see: `rinch/src/app/event_dispatch.rs` decides whether to schedule
    /// another frame from whether `tree.animations.active_animations` holds a running
    /// animation, so a running entry parked here would keep an app rendering
    /// at full rate with nothing on screen moving. [`Self::restart_animations_in_subtree`] is the other half.
    fn cancel_animations_in_subtree(&mut self, node_id: RawNodeId) {
        let mut stack = vec![node_id];
        while let Some(id) = stack.pop() {
            self.tree.animations.active_animations.remove(&id);
            if !self.tree.animations.finished_animations.is_empty() {
                self.tree.animations.finished_animations.remove(&id);
            }
            if let Some(node) = self.tree.nodes.get(id) {
                stack.extend(node.children.iter().copied());
            }
        }
    }

    /// Start the animations of every **descendant** of `node_id` that is being
    /// rendered again, from t=0 (issue #747).
    ///
    /// The mirror of [`Self::cancel_animations_in_subtree`], and it has to
    /// exist rather than being left to the ordinary cascade, because a node
    /// shown by an *ancestor* need not be re-cascaded at all: `set_style`'s
    /// `invalidate_inline_style` drops the cached Stylo data of the node it was
    /// written to and of nothing else, so a panel un-hidden with
    /// `set_style("display", "block")` re-cascades the panel alone. Without
    /// this the drop would be one-way — a `Loader` in a closed panel would stop
    /// spinning on the way in and never start again on the way out.
    ///
    /// `node_id` itself is deliberately **not** walked: it is being cascaded
    /// right now, and the animation block in `apply_stylo_styles_to_taffy` has
    /// already restarted it by the time this runs.
    ///
    /// Restart, not resume: `start_animations` finds no existing entry of that
    /// name (the hide dropped it) and mints one with `start_time_ms = now`,
    /// which is what a browser does. An animation that is somehow *still*
    /// running under here — a subtree hidden and shown within one cascade — is
    /// found by name and kept at its own start time rather than jerked back to
    /// zero.
    ///
    /// The walk stops at any box whose own `display` is `none`: that one is
    /// still not being rendered, and neither is anything under it. It does
    /// **descend** past the direct children, which needs saying because nothing
    /// forces it to — a version that did not passed the whole suite until
    /// `showing_a_panel_restarts_a_spinner_three_levels_down` was written for it,
    /// and every real overlay is several levels deep.
    ///
    /// # A staleness this inherits rather than introduces
    ///
    /// The walk runs on the **parent's** cascade, and the cascade pushes parents
    /// before children — so every descendant it visits is still carrying the
    /// `computed_style` it had *before* this pass. `start_animations` extracts
    /// keyframe stops from that, so an `em`, `rem` or `currentcolor` in a
    /// keyframe resolves against the stale basis. When the descendant's own
    /// cascade runs later on the same pass — a class write that un-hides its
    /// wrapper and also changes its font-size, or any full restyle — that
    /// cascade re-extracts the stops from its new style (`start_animations`
    /// refreshes a kept animation whenever its stops' inputs moved, #766), so
    /// the basis comes out right: `width: 1em` keyframes on a box whose
    /// `font-size` goes 10px → 40px give `40..400`. A descendant whose own
    /// cascade does not run keeps the basis the walk saw, which is its current
    /// style unless something else changed it in the same pass.
    ///
    /// # Cost
    ///
    /// O(subtree), on a cascade that has just changed a box from `none` to
    /// rendered — which forces a full layout and paint of that same subtree, so
    /// the walk is not the expensive half of what this change costs. There is
    /// deliberately no "does anything under here animate" guard, because there
    /// is no answer to that question cheaper than the walk itself.
    fn restart_animations_in_subtree(&mut self, node_id: RawNodeId, current_time_ms: f64) {
        use crate::computed_style::DisplayValue;

        let mut stack: Vec<RawNodeId> = match self.tree.nodes.get(node_id) {
            Some(node) => node.children.to_vec(),
            None => return,
        };
        let mut active_animations = std::mem::take(&mut self.tree.animations.active_animations);
        let mut finished_animations = std::mem::take(&mut self.tree.animations.finished_animations);
        // Nodes whose restarted sample can change their text measure. The
        // cascade of a node shown by an ancestor need not run, so its own
        // `animated_text_measure` check does not either (#763).
        //
        // An earlier revision of this comment called the loop below
        // "redundant, measured", because deleting it failed no test. That was
        // true and the reason given for it was false: the structural pass a
        // `none` → rendered crossing runs does **not** re-measure everything,
        // because an atomic inline is measured out of Taffy's cache (#784). So
        // the rule it was said to rest on did not hold at all for text inside
        // an `inline-block`. With that hole closed in `ifc.rs`, deleting this
        // loop fails `a_paused_font_size_animation_in_a_panel_shown_inline_
        // resizes_its_inline_block` — measured, 318x80 against a 159x40
        // reference — and **only** that one: the class route re-cascades the
        // span itself and never needed this loop.
        let mut remeasure = Vec::new();

        while let Some(id) = stack.pop() {
            let Some(node) = self.tree.nodes.get_live(id) else {
                continue;
            };
            if matches!(node.computed_style.display, DisplayValue::None) {
                continue;
            }
            stack.extend(node.children.iter().copied());
            if node.animation_specs.is_empty() {
                continue;
            }

            let specs = self.tree.nodes[id].animation_specs.clone();
            {
                // A second holder of the node's style, gone before the first
                // sample below writes it (so the write copies it only when
                // another node shares it).
                let base_style = self.tree.nodes[id].computed_style.clone();
                let guard = self.tree.guard.read();
                crate::animation::start_animations(
                    &mut active_animations,
                    &mut finished_animations,
                    id,
                    &specs,
                    &base_style,
                    &self.stylist,
                    &guard,
                    &self.tree,
                    current_time_ms,
                );
            }

            // The same "apply the first sample now" the per-node path does, so
            // the frame that shows the box shows it at the animation's t=0
            // rather than at its base style for one tick.
            if let Some(animations) = active_animations.get(&id) {
                if animations.iter().any(|a| a.changes_text_measure()) {
                    remeasure.push(id);
                }
                for anim in animations {
                    if let crate::animation::AnimationResult::Values(values) =
                        anim.values_at(current_time_ms)
                    {
                        for (prop, value) in &values {
                            crate::transition::apply_value_to_style(
                                self.tree.nodes[id].computed_style.make_mut(),
                                *prop,
                                value,
                            );
                        }
                    }
                }
            }
        }

        self.tree.animations.active_animations = active_animations;
        self.tree.animations.finished_animations = finished_animations;
        for id in remeasure {
            self.invalidate_text_measure_for_node(id);
            self.tree.invalidation.layout_dirty = true;
        }
    }
}

/// A `<textarea>` is a scroll container whatever the author says (#1194): a
/// `visible` overflow computes as `auto`. See the call in
/// `apply_stylo_styles_to_taffy`.
fn textarea_overflow(style: &mut ComputedStyle) {
    use crate::computed_style::OverflowValue;
    for axis in [&mut style.overflow_x, &mut style.overflow_y] {
        if *axis == OverflowValue::Visible {
            *axis = OverflowValue::Auto;
        }
    }
}
