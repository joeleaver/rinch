//! The face of the Device's default font, which a media query's `ex`, `ch`,
//! `cap`, `ic`, `lh` and their root forms read (Stylo evaluates media queries
//! against the initial style).
//!
//! A cascade that meets a font with no face yet records it and runs again
//! once it is resolved (`crate::font_metrics`), but nothing re-evaluates a
//! media query, so a query evaluated before the face was resolved kept the
//! fallback (`lh` `1.2em`, `ex`/`ch` `0.5em`; #3710). The face is resolved
//! before media queries are evaluated, once one has read it: until then a
//! document whose media queries are in other units (most of them) never
//! resolves it, unless its root's font is the same, and a font registration
//! does not re-evaluate its media queries (#3746).
//!
//! Stylo says when a media query reads the face
//! (`Device::used_media_query_font`, stylo-fork; `em` and `rem` read only
//! the initial size). The flag lives on the Device and is folded into
//! `media_font_used` when a Device is replaced, as `viewport_units_used` is.
//! The first evaluation that reads it may have read the fallback, so it is
//! asked again with the face resolved ([`RinchDocument::settle_media_font`]).

use crate::RinchDocument;
use style::stylesheets::OriginSet;

impl RinchDocument {
    /// Whether a media query evaluated so far read the default font's face,
    /// on the installed Device or an earlier one.
    pub(crate) fn media_font_used(&self) -> bool {
        self.media_font_used || self.stylist.device().used_media_query_font()
    }

    /// Resolve the face of the installed Device's default font. `true` when
    /// it was not resolved yet. The root uses the same font unless a sheet
    /// sets one, so this is usually the face `sync_root_line_height`
    /// resolves anyway.
    pub(crate) fn resolve_media_font(&mut self) -> bool {
        let font = self.stylist.device().default_computed_values().get_font();
        self.device_params
            .font_metrics
            .resolve_font(font, &mut self.font_cx)
    }

    /// [`Self::resolve_media_font`] for a Device not installed yet.
    pub(super) fn resolve_media_font_of(&mut self, device: &style::device::Device) -> bool {
        let font = device.default_computed_values().get_font();
        self.device_params
            .font_metrics
            .resolve_font(font, &mut self.font_cx)
    }

    /// After media queries were evaluated: if one read the default font's
    /// face before it was resolved, it read the fallback, so the face is
    /// resolved now and Stylo is asked which origins' answers differ. Empty
    /// otherwise (the face was already resolved, or no query read it).
    pub(super) fn settle_media_font(&mut self) -> OriginSet {
        if !self.media_font_used() || !self.resolve_media_font() {
            return OriginSet::empty();
        }
        self.media_queries_changed()
    }

    /// The origins whose media-query answers differ under the installed
    /// Device from the ones their cascade data was built with.
    pub(super) fn media_queries_changed(&self) -> OriginSet {
        use style::shared_lock::StylesheetGuards;
        let guard = self.tree.guard.read();
        let guards = StylesheetGuards::same(&guard);
        self.stylist
            .media_features_change_changed_style(&guards, self.stylist.device())
    }
}

#[cfg(test)]
#[path = "media_font_tests.rs"]
mod tests;
