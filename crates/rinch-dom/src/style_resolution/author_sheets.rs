//! Author and theme stylesheets: parsing them, the reduced-motion copies of
//! their `@media (prefers-reduced-motion)` rules, the bare-`:focus` rules,
//! and the theme sheet's stable slot.

use servo_arc::Arc as ServoArc;

use style::context::QuirksMode;

use crate::RinchDocument;

/// Where an author sheet's source comes from, kept for re-parsing it when the
/// reduced-motion preference changes (#2209).
pub(crate) enum SheetSource {
    /// Text the document was handed, kept as it was.
    Text(String),
    /// A component sheet (#3315), whose text its catalog regenerates: the
    /// document keeps no copy.
    Component(rinch_core::ComponentSheets, usize),
}

impl SheetSource {
    fn text(&self) -> std::borrow::Cow<'_, str> {
        match self {
            Self::Text(text) => std::borrow::Cow::Borrowed(text),
            Self::Component(sheets, index) => std::borrow::Cow::Owned(sheets.sheet_text(*index)),
        }
    }
}

impl RinchDocument {
    /// Parse a CSS string into an author-origin Stylo stylesheet.
    pub(super) fn parse_author_stylesheet(
        &mut self,
        css: &str,
    ) -> style::stylesheets::DocumentStyleSheet {
        self.parse_author_stylesheet_from(css, SheetSource::Text(String::new()))
    }

    /// [`Self::parse_author_stylesheet`], with where the text comes from for a
    /// later re-parse. A `SheetSource::Text` is filled with `css` only if the
    /// sheet needs re-parsing, so callers pass it empty.
    pub(super) fn parse_author_stylesheet_from(
        &mut self,
        css: &str,
        source: SheetSource,
    ) -> style::stylesheets::DocumentStyleSheet {
        use style::media_queries::MediaList;
        use style::stylesheets::{AllowImportRules, DocumentStyleSheet, Origin, Stylesheet};

        let url_data = crate::layout::BLANK_URL_DATA.clone();

        let media = ServoArc::new(self.tree.guard.wrap(MediaList::empty()));
        let kept_source = source;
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
            let kept = match kept_source {
                SheetSource::Text(_) => SheetSource::Text(source.to_string()),
                component => component,
            };
            self.motion_sheets.push((sheet.clone(), kept));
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
        let components = &self.component_sheets;
        let author = &self.author_stylesheets;
        let elements = &self.style_element_sheets;
        self.motion_sheets.retain(|(sheet, _)| {
            let is = |l: &style::stylesheets::DocumentStyleSheet| ServoArc::ptr_eq(&l.0, &sheet.0);
            theme.iter().any(is)
                || components.iter().flat_map(|c| c.installed()).any(is)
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
            let source = source.text();
            let css = self.author_sheet_text(&source);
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
    pub(super) fn recompute_bare_focus_rules(&mut self) {
        let sheets: Vec<style::stylesheets::DocumentStyleSheet> = self
            .theme_stylesheet
            .iter()
            .chain(self.component_sheets.iter().flat_map(|c| c.installed()))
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

    /// Install (or replace) the theme stylesheet: the theme's head when its
    /// component sheets come separately ([`Self::set_component_sheets`]).
    ///
    /// The theme sheet occupies a stable slot *before* every component sheet
    /// and every app stylesheet, so they always cascade over it. This mirrors rinch-web, where the theme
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

        // Re-insert ahead of the first component sheet, else the first app
        // sheet, so they keep overriding the theme. With neither yet,
        // appending puts it first anyway.
        let first_after = self
            .first_component_sheet()
            .or_else(|| self.first_app_sheet());
        match first_after {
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
}
