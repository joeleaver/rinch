//! DomDocument implementation for rinch-dom.

use peniko::Brush;
use servo_arc::Arc as ServoArc;

// Stylo CSS engine imports
use euclid::Scale;
use style::context::QuirksMode;
use style::device::Device;
use style::media_queries::MediaType;
use style::properties::style_structs::Font as StyloFont;
use style::properties::{ComputedValues, PropertyDeclarationBlock};
use style::queries::values::PrefersColorScheme;
use style::stylist::Stylist;
// CSSPixel and DevicePixel are used via euclid::Size2D type parameters

use crate::node::NodeTree;
use crate::node::RawNodeId;

mod animations;
mod attach;
mod clear_children;
mod construct;
mod content;
mod create;
mod dirty;
mod focus;
mod image_sizes;
mod images;
mod inline_style;
mod layout;
mod longhands;
mod property_value;
mod query;
mod scroll;
mod style_no_op;
mod transitions;
mod tree;
mod ua_stylesheet;
mod window_rects;

pub use property_value::{PropertyValue, PropertyValueSource};

/// Parameters baked into the Stylo [`Device`] that must survive its rebuild.
///
/// `set_stylist_viewport` reconstructs the whole `Device` on every viewport
/// change, so any value written directly onto a `Device` is silently reset to
/// its default by the first window resize. Anything that has to persist lives
/// here instead, and [`build_device`] re-applies it on every construction
/// (issues #279, #211).
#[derive(Clone)]
pub(crate) struct DeviceParams {
    /// The computed font-size of the root (`<html>`) element in CSS px — the
    /// basis every `rem` length resolves against (#279). Kept in sync by
    /// `sync_root_font_size` whenever the root element is (re)cascaded.
    pub root_font_size: f32,
    /// The root element's line height in CSS px, `normal` resolved against
    /// its first available font: the basis every `rlh` length resolves
    /// against (#3695). Kept in sync beside `root_font_size`.
    pub root_line_height: f32,
    /// Device pixel ratio. Drives the `resolution` media features,
    /// `image-set()` candidate selection, and border-width device-pixel
    /// snapping (#211). Does not affect layout geometry: 1 CSS px stays
    /// 1 layout unit regardless.
    pub device_pixel_ratio: f32,
    /// The root (`<html>`) element's last computed style — what the
    /// root-relative font-metric units other than `rem` (`rex`, `rch`, `rcap`,
    /// `ric`) resolve against (`Device::set_root_style`). Kept in sync by
    /// `sync_root_font_size` beside `root_font_size`; `None` until `<html>` is
    /// first cascaded. A resize installs a new Device and restyles only what
    /// the size reaches, so `<html>` is usually not re-cascaded after one —
    /// without this, every later cascade would read the fresh Device's
    /// default root style (16px, the initial font).
    pub root_style: Option<ServoArc<ComputedValues>>,
    /// The document's font metrics (`ex`, `ch`, `cap`, `ic`; #2422), which
    /// every Device's provider answers from. Shared, not copied: a rebuild
    /// keeps what earlier cascades resolved. See `crate::font_metrics`.
    pub font_metrics: std::sync::Arc<crate::font_metrics::FontMetricsCache>,
    /// Whether the preferred colour scheme is dark (#3277): what
    /// `@media (prefers-color-scheme)` answers, and the scheme `light-dark()`
    /// and the system colours take where `color-scheme` allows both. Starts
    /// as the process's (`crate::color_scheme`).
    pub prefers_dark: bool,
}

impl Default for DeviceParams {
    fn default() -> Self {
        Self {
            root_font_size: 16.0,
            root_line_height: style::values::specified::font::FONT_MEDIUM_LINE_HEIGHT_PX,
            device_pixel_ratio: 1.0,
            root_style: None,
            font_metrics: Default::default(),
            prefers_dark: crate::color_scheme::prefers_dark_color_scheme(),
        }
    }
}

/// Build a Stylo [`Device`] from the surviving [`DeviceParams`].
///
/// Both construction sites — [`RinchDocument::new`] and
/// `set_stylist_viewport` — must go through this, so a viewport-driven
/// rebuild cannot silently reset the root font-size or the device pixel
/// ratio back to their defaults (#279, #211).
pub(crate) fn build_device(width: f32, height: f32, params: &DeviceParams) -> Device {
    let viewport_size = euclid::Size2D::new(width, height);
    let device_pixel_ratio = Scale::new(params.device_pixel_ratio);
    let font_metrics_provider = Box::new(crate::font_metrics::RinchFontMetricsProvider {
        cache: params.font_metrics.clone(),
        device_pixel_ratio: params.device_pixel_ratio,
    });
    let default_font = StyloFont::initial_values();
    let default_computed_values = ComputedValues::initial_values_with_font_override(default_font);

    // The window is the screen a rinch document knows: `device-width` and
    // `device-height` (media features stylo 0.21 added for servo) answer the
    // viewport's size, as they do for a full-screen page.
    let device_size = viewport_size * device_pixel_ratio;
    let device = Device::new(
        MediaType::screen(),
        QuirksMode::NoQuirks,
        viewport_size,
        device_size,
        device_pixel_ratio,
        font_metrics_provider,
        default_computed_values,
        if params.prefers_dark {
            PrefersColorScheme::Dark
        } else {
            PrefersColorScheme::Light
        },
        Default::default(),
        Default::default(),
    );
    // A fresh Device starts at the 16px initial — restore the root element's
    // font-size so a rebuild doesn't erase the `rem` basis.
    device.set_root_font_size(params.root_font_size);
    device.set_root_line_height(params.root_line_height);
    // …and the root style the other root-relative units read.
    if let Some(root_style) = &params.root_style {
        device.set_root_style(root_style);
    }
    device
}

/// `at`, an instant on rinch's clock ([`rinch_core::timer::now`]), as
/// milliseconds since the UNIX epoch: the scale CSS transitions and
/// animations keep their times on (#2842).
///
/// The mapping is fixed for the process at its first use: the wall clock's
/// epoch milliseconds then, plus the time between that first instant and
/// `at`. So two readings differ by exactly the time between their instants
/// (the virtual time advanced, under the test harness), and the answer stays
/// close to `SystemTime`'s epoch milliseconds in an app. An instant from
/// before the first use (a virtual clock installed earlier) maps below it.
pub(crate) fn clock_epoch_ms(at: rinch_core::timer::Instant) -> f64 {
    use rinch_core::timer::Instant;
    use web_time::SystemTime;
    static ORIGIN: std::sync::OnceLock<(Instant, f64)> = std::sync::OnceLock::new();
    let &(origin, origin_ms) = ORIGIN.get_or_init(|| {
        let epoch_ms = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs_f64()
            * 1000.0;
        (Instant::now(), epoch_ms)
    });
    match at.checked_duration_since(origin) {
        Some(after) => origin_ms + after.as_secs_f64() * 1000.0,
        None => origin_ms - origin.duration_since(at).as_secs_f64() * 1000.0,
    }
}

/// The primary document type for rinch-dom.
///
/// Implements [`DomDocument`](rinch_core::dom::DomDocument) using a slab-allocated node tree.
/// In later phases, this will integrate Taffy for layout,
/// Parley for text, and Vello for painting.
pub struct RinchDocument {
    /// Process-unique document identity (see [`DomTree::doc_key`](rinch_core::dom::DomTree::doc_key)) — scopes
    /// per-node-id state in thread-local registries so two documents on one
    /// thread never collide (issue #134).
    pub(crate) doc_key: u64,
    /// A pinned animation clock (#2267), read in place of rinch's clock by
    /// [`Self::animation_now_ms`]. `None` — the default, and the only state
    /// the shell ever leaves it in — reads rinch's clock. See
    /// [`Self::set_animation_clock_ms`]; `resolve_frame_styles` also pins it
    /// for as long as it runs.
    pub(crate) animation_clock_ms: Option<f64>,
    /// The node tree.
    pub tree: NodeTree,
    /// Parley font context for text shaping.
    pub font_cx: parley::FontContext,
    /// Parley layout context for text measurement.
    pub layout_cx: parley::LayoutContext<Brush>,
    /// Stylo CSS engine stylist for CSS cascade and selector matching.
    pub stylist: Stylist,
    /// Device parameters that must survive the `Device` rebuild in
    /// `set_stylist_viewport` — see [`DeviceParams`].
    pub(crate) device_params: DeviceParams,
    /// The theme stylesheet, held in a stable slot before every app sheet so app
    /// CSS always cascades over it. Managed by `set_theme_css`.
    pub(crate) theme_stylesheet: Option<style::stylesheets::DocumentStyleSheet>,
    /// The theme's component sheets and which of them are installed (#3315):
    /// each sits after the theme sheet and before every app sheet, installed
    /// when an element first carries one of its classes. Managed by
    /// `set_component_sheets`.
    pub(crate) component_sheets: Option<crate::style_resolution::ComponentSheetState>,
    /// App author stylesheets (`load_css`), in insertion (source) order. They
    /// are the web's `<head>` sheets: after the theme slot, before every
    /// `<style>` element's sheet.
    pub(crate) author_stylesheets: Vec<style::stylesheets::DocumentStyleSheet>,
    /// The reduced-motion preference this document's sheets were parsed with
    /// (#2209, `crate::reduced_motion`). Starts as the process's.
    pub(crate) reduced_motion: bool,
    /// Every author sheet whose source names `prefers-reduced-motion`, with
    /// where that source comes from, so a change of preference can re-parse it. Entries for
    /// sheets that left the document are dropped when it changes.
    pub(crate) motion_sheets: Vec<(
        style::stylesheets::DocumentStyleSheet,
        crate::style_resolution::SheetSource,
    )>,
    /// Every `<style>` element created in this document (#884), so the sheets
    /// can follow them in and out of it. May hold ids since freed or reused;
    /// [`Self::sync_style_element_sheets`] drops those.
    pub(crate) style_elements: Vec<RawNodeId>,
    /// The sheets of the connected `<style>` elements, in tree order, each
    /// with the element and the CSS text it was parsed from. They cascade
    /// after `author_stylesheets`.
    pub(crate) style_element_sheets: Vec<crate::style_resolution::StyleElementSheet>,
    /// A `<style>` element may have entered or left the document, or its text
    /// changed, since `style_element_sheets` was last brought up to date.
    pub(crate) style_elements_stale: bool,
    /// A sheet was added, replaced or removed since the last stylist flush,
    /// and its invalidations are to be applied to the styled document (#884).
    pub(crate) sheet_invalidations_pending: bool,
    /// The author origin's cascade layers in cascade order, as of the last
    /// stylist flush with a sheet change (#2694): a sheet change that reorders
    /// them re-invalidates the rules of the layers that moved.
    pub(crate) author_layer_order: Vec<crate::style_resolution::LayerPath>,
    /// The author sheets whose rules declare a cascade layer, by address
    /// (`layer_order.rs`, `sheet_addr`): only these are walked for the layer
    /// order, so a document whose sheets declare none pays no walk. Set at
    /// parse, for every author sheet parsed (a reused address is overwritten).
    pub(crate) layered_sheets: std::collections::HashSet<usize>,
    /// Whether any loaded stylesheet has a rule whose rightmost compound is a
    /// bare focus pseudo-class (`:focus` / `:focus-visible` / `:focus-within`
    /// with no tag/class/id/attribute anchor) — e.g. the theme's
    /// `:focus-visible { outline: ... }`. Stylo buckets such rules into a
    /// state-gated `rare_pseudo_classes` map that is only consulted while the
    /// element ALREADY has focus state, so `focus_sensitive` can never be set
    /// on an unfocused node by them; focus changes must then invalidate
    /// unconditionally (see `node_is_focus_sensitive`). Recomputed whenever a
    /// stylesheet is loaded or the theme sheet is replaced.
    pub(crate) has_bare_focus_rules: bool,
    /// Whether any cascade so far resolved a viewport unit, on this Device or
    /// an earlier one (Stylo's `Device::used_viewport_units` resets with each
    /// Device a resize installs). Sticky: once a document has used one, every
    /// media-neutral resize scans for the elements that did
    /// ([`Node::uses_viewport_units`](crate::node::Node)); until then a resize
    /// restyles nothing.
    pub(crate) viewport_units_used: bool,
    /// Whether any cascade so far read the root's line height (an `rlh` in a
    /// descendant), on this Device or an earlier one, as `viewport_units_used`
    /// is for viewport units. Until then a change of it restyles nothing
    /// (`sync_root_font_size`).
    pub(crate) root_line_height_used: bool,
    /// Whether a media query evaluated so far read the initial font's face
    /// (Stylo's `Device::used_media_query_font`: a length in `ex`, `ch`,
    /// `cap`, `ic`, `lh` or a root form), on this Device or an earlier one,
    /// as `viewport_units_used` is for viewport units. Until then the face is
    /// not resolved for media queries (`style_resolution::media_font`, #3746).
    pub(crate) media_font_used: bool,
    /// Whether any loaded stylesheet has a `::before` rule — refreshed after
    /// every stylist flush. When it has none, no element pays a `::before`
    /// matching pass.
    pub(crate) has_before_rules: bool,
    /// The same for `::after`.
    pub(crate) has_after_rules: bool,
    /// Element snapshots taken before an attribute or state change, consumed
    /// by Stylo's invalidator at the next `resolve_styles`
    /// (`style_resolution::invalidation`).
    pub(crate) snapshots: style::selector_parser::SnapshotMap,
    /// The elements in `snapshots`, in the order they were first changed.
    pub(crate) snapshot_ids: Vec<RawNodeId>,
    /// Which of them a structural edit has run for `:has()` already.
    pub(crate) relative_pending: crate::style_resolution::relative_pending::RelativePending,
    /// What this frame's edits decided from classes that may change again.
    pub(crate) mid_frame: crate::style_resolution::mid_frame::MidFrame,
    /// The targeted style walk's roots with their depths, in walk order:
    /// `resolve_styles`' scratch, kept between frames for its room (#3527).
    pub(crate) style_root_order: Vec<(RawNodeId, usize)>,
    /// The ancestor bloom filter the style walk matches descendant
    /// combinators against. Boxed: it is a few kilobytes.
    pub(crate) style_bloom: Box<selectors::bloom::BloomFilter>,
    /// The hashes `fill_style_bloom_for` inserted for a walk's ancestor
    /// chain, so the next fill can take exactly those out again instead of
    /// zeroing the whole 4 KB filter. Zeroing it per walk root was a 4 KB
    /// memset on every hover and every insertion (#894's perf job:
    /// 800k instructions over a 200-row keyed reorder).
    pub(crate) style_bloom_filled: Vec<u32>,
    /// The styles the cascade made, for the next node that computes an equal
    /// one to share (`style_resolution::style_sharing`).
    pub(crate) style_sharing: crate::style_resolution::StyleSharingCache,
}

impl Default for RinchDocument {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for RinchDocument {
    fn drop(&mut self) {
        // A torn-down document can never drain its queued image decodes —
        // purge them so they don't strand in the process-global pending
        // queue forever (issue #137). The cache lets its pictures go first,
        // so a shared picture only this document held is dead by the purge,
        // which drops its slot and the loader it holds (#2757).
        self.tree.image_cache.clear();
        crate::image_cache::purge_pending(self.doc_key);
    }
}

/// Set the Stylo preferences rinch depends on. They are process-global
/// atomics (`stylo_static_prefs`), read while CSS is parsed, so this runs
/// before any parsing (every [`RinchDocument::new`]).
///
/// - `layout.grid.enabled` and `layout.unimplemented` turn on CSS Grid and the
///   longhands Servo marks unimplemented (`text-overflow` among them).
/// - `layout.variable_fonts.enabled` parses `font-variation-settings` and
///   `font-optical-sizing` (#3305). The first reaches the shaper as
///   variation-axis values (`ComputedStyle::font_settings`), and so does the
///   second: under `auto`, the initial value, parley sets a face's `opsz` axis
///   to the font size, and `none` leaves it at the face's default (#3380).
/// - `:has()`, `:nth-child(… of S)` / `:nth-last-child(… of S)` and `@scope`
///   (#3551), which 0.22 parses and matches behind these three gates. Their
///   restyles need the host's half of Gecko's invalidation too:
///   `style_resolution/relative_invalidation.rs` for the `:has()` anchors and
///   `style_resolution/nth_of_invalidation.rs` for the siblings an `of S`
///   counts; `@scope`'s ride Stylo's own invalidator.
/// - The rest hold every preference at the value stylo 0.11 answered, so the
///   0.11 → 0.22 upgrade changes no stylesheet's meaning (see
///   `docs/internals/dependencies.md`, "Stylo"). 0.11 read `layout.threads`
///   through `stylo_config`, which answered `0` (no style thread pool) unless
///   set; 0.22 defaults it to `-1` (a pool of up to six threads).
///   `@property` (`properties-and-values`) was off in 0.11's static table; the
///   other five gate syntax 0.11 did not parse at all, and upstream turns them
///   on by default. Turning any of them on is its own change.
pub(crate) fn set_stylo_prefs() {
    use stylo_static_prefs::set_pref;
    set_pref!("layout.grid.enabled", true);
    set_pref!("layout.unimplemented", true);
    set_pref!("layout.threads", 0);
    set_pref!("layout.variable_fonts.enabled", true);
    set_pref!("layout.css.has-selector.enabled", true);
    set_pref!("layout.css.nth-child-of.enabled", true);
    set_pref!("layout.css.at-scope.enabled", true);
    set_pref!("layout.css.properties-and-values.enabled", false);
    set_pref!("layout.css.alpha-color-function.enabled", false);
    set_pref!("layout.css.calc-typed-arithmetic.enabled", false);
    set_pref!("layout.css.color-mix-multi-color.enabled", false);
    set_pref!("layout.css.revert-rule.enabled", false);
    set_pref!("layout.css.supports.at-rule.enabled", false);
}

/// Parse an inline `style` attribute value into Stylo's declaration block the
/// way author content wants it: `about:blank`, no quirks, no error reporting.
/// One place, so `set_attribute("style")`, `set_styles` and the inset fast
/// path can't drift.
pub(crate) fn parse_inline_style(css: &str) -> PropertyDeclarationBlock {
    // `-webkit-box` and its two properties ride the cascade as declarations
    // Stylo keeps (#1703).
    style::properties::parse_style_attribute(
        &crate::webkit_box::rewrite(css, true),
        &crate::layout::BLANK_URL_DATA,
        None,
        QuirksMode::NoQuirks,
        style::stylesheets::CssRuleType::Style,
    )
}
